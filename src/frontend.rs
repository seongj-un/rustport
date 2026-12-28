//! Language frontends: programs that read a project's sources and write the
//! intermediate representation ([`crate::ir`]).
//!
//! - TypeScript: `frontends/ts/extract.mjs`, run with Node and the pinned
//!   TypeScript compiler (`frontends/ts/package-lock.json`).
//! - Python: `frontends/python/extract.py`, run with `python3` and only its
//!   standard library (`ast`, `symtable`). Types come from the type hints
//!   and, for a sample, from the types its cases showed while running
//!   ([`observe_py`], `frontends/python/observe.py`).
//!
//! A frontend only reads: it gets the source folder (and the observed
//! types) and nothing else, runs confined when the kernel offers Landlock
//! (read access to the source folder, the frontend and its runtime; write
//! access to an empty temporary folder), with the frontends' resource limits
//! ([`Limits::FRONTEND`]; `node` is told the heap it has under them,
//! [`node_memory_flags`]) and a clean environment.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::commands;
use crate::error::Error;
use crate::exec::{self, Env, Jail, Spec, Stdin};
use crate::fsutil::temp_dir;
use crate::ir::Program;
use crate::sample::{self, Sample};
use crate::sandbox::{self, Isolation, Limits, Policy, Support};
use crate::text::{escape_controls, show_path, tail_lines};

/// Time a frontend may take on one project.
const FRONTEND_TIMEOUT: Duration = Duration::from_secs(300);
/// Largest intermediate representation read.
const FRONTEND_OUTPUT_CAP: usize = 64 * 1024 * 1024;
/// Lines of frontend errors shown.
const FRONTEND_LOG_LINES: usize = 40;
/// Largest type record one case may leave.
const RECORD_CAP: usize = 4 * 1024 * 1024;
/// Type names kept per parameter, return or attribute after merging cases
/// (the observer keeps 16 per case).
const MAX_MERGED_NAMES: usize = 32;
const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
/// One half ("semi-space") of what V8 keeps for young objects, in MiB, as
/// `node` is told for a frontend. Left alone V8 picks it from the machine's
/// memory (64 MiB where this was measured, Node 24) and keeps both halves
/// mapped even for a small source.
const NODE_SEMI_SPACE_MIB: u64 = 16;
/// The smallest old space `node` is told, in MiB: 0 would mean no limit.
const NODE_MIN_OLD_SPACE_MIB: u64 = 64;

/// Where the TypeScript frontend lives: `RUSTPORT_TS_FRONTEND` when set (an
/// absolute path), else `frontends/ts` of this source tree.
pub fn ts_frontend_dir() -> PathBuf {
    frontend_dir("RUSTPORT_TS_FRONTEND", "frontends/ts")
}

/// Where the Python frontend and observer live: `RUSTPORT_PY_FRONTEND`
/// when set (an absolute path), else `frontends/python` of this source
/// tree.
pub fn py_frontend_dir() -> PathBuf {
    frontend_dir("RUSTPORT_PY_FRONTEND", "frontends/python")
}

fn frontend_dir(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join(default))
}

/// Reads the TypeScript project in `src` into the intermediate
/// representation.
pub fn extract_ts(src: &Path) -> Result<Program, Error> {
    let frontend = ts_frontend_dir();
    if !frontend
        .join("node_modules/typescript/package.json")
        .is_file()
    {
        return Err(Error::failed(format!(
            "TypeScript 프런트엔드가 설치되지 않았습니다. 먼저 `npm ci --prefix {}`를 실행하세요",
            show_path(&frontend)
        )));
    }
    let script = frontend.join("extract.mjs");
    run_frontend(
        "TypeScript",
        "node",
        &frontend,
        src,
        |src, _| {
            vec![
                "node".into(),
                "--disable-warning=ExperimentalWarning".into(),
                script.clone().into(),
                src.into(),
            ]
        },
        None,
    )
}

/// Reads the Python project in `src` into the intermediate representation.
/// `observed` is what [`observe_py`] recorded; without it only the type
/// hints give types.
pub fn extract_py(src: &Path, observed: Option<&Observations>) -> Result<Program, Error> {
    extract_py_from(src, observed, None)
}

/// [`extract_py`] of a program that starts from the file `entry` of `src`,
/// which says what code runs ([`crate::ir::Program::outside_uses`]).
/// Without it that is the only file with `if __name__ == "__main__":`, and
/// with none or several of those every file.
pub fn extract_py_from(
    src: &Path,
    observed: Option<&Observations>,
    entry: Option<&str>,
) -> Result<Program, Error> {
    let frontend = py_frontend_dir();
    let script = frontend.join("extract.py");
    if !script.is_file() {
        return Err(Error::failed(format!(
            "Python 프런트엔드가 없습니다: {}",
            show_path(&script)
        )));
    }
    let record = observed.map(|o| o.json.to_string());
    run_frontend(
        "Python",
        "python3",
        &frontend,
        src,
        |src, work| {
            let mut argv: Vec<OsString> = vec![
                "python3".into(),
                "-I".into(),
                "-B".into(),
                script.clone().into(),
                src.into(),
            ];
            if record.is_some() {
                argv.push("--observed".into());
                argv.push(work.join("observed.json").into());
            }
            if let Some(entry) = entry {
                argv.push("--entry".into());
                argv.push(entry.into());
            }
            argv
        },
        record.as_deref().map(|text| ("observed.json", text)),
    )
}

/// `src` as a canonical path, once it is shown to be a real folder: a
/// source folder that is itself a link is refused, as links inside it are
/// (the frontends stop on those). Following it would let the confined
/// frontend read the folder it names, and those files would go into
/// prompts and recordings.
pub fn source_folder(src: &Path) -> Result<PathBuf, Error> {
    let meta = fs::symlink_metadata(src).map_err(|e| {
        Error::usage(format!(
            "프로젝트에 src 폴더가 없습니다: {}: {e}",
            show_path(src)
        ))
    })?;
    if meta.file_type().is_symlink() {
        return Err(Error::usage(format!(
            "src 폴더가 링크입니다. 링크는 따라가지 않으니 진짜 폴더를 주세요: {}",
            show_path(src)
        )));
    }
    if !meta.is_dir() {
        return Err(Error::usage(format!(
            "프로젝트에 src 폴더가 없습니다: {}",
            show_path(src)
        )));
    }
    src.canonicalize().map_err(|e| {
        Error::usage(format!(
            "소스 폴더를 열지 못했습니다: {}: {e}",
            show_path(src)
        ))
    })
}

/// Runs a frontend on `src`, confined, and reads its output. `argv` gets
/// the canonical source folder and the run's work folder; `input` is a
/// file written into the work folder first.
fn run_frontend(
    language: &str,
    program: &str,
    frontend: &Path,
    src: &Path,
    argv: impl FnOnce(&Path, &Path) -> Vec<OsString>,
    input: Option<(&str, &str)>,
) -> Result<Program, Error> {
    let text = run_tool(language, program, frontend, src, argv, input, &[])?;
    Program::from_json(&text).map_err(|e| Error::failed(e.to_string()))
}

/// Runs one of rustport's own scripts on `src` as [`run_frontend`] does
/// (confined, reading `frontend` and `src`, writing its work folder and
/// `write`), and returns its stdout. The partial conversion's facts and
/// linking scripts go through here (`docs/partial.md`). A `node` script
/// starts with [`node_memory_flags`] for the data limit it runs under.
pub(crate) fn run_tool(
    language: &str,
    program: &str,
    frontend: &Path,
    src: &Path,
    argv: impl FnOnce(&Path, &Path) -> Vec<OsString>,
    input: Option<(&str, &str)>,
    write: &[&Path],
) -> Result<String, Error> {
    let src = source_folder(src)?;
    let isolation = match sandbox::support() {
        Support::Landlock { abi } => Isolation::Confined { abi: *abi },
        // The frontend is rustport's own code and only parses: without
        // Landlock it runs with the limits and the clean environment only.
        Support::Missing(_) => Isolation::Off,
    };
    let work = temp_dir("rustport-frontend-")
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let home = work.path().join("home");
    let tmp = work.path().join("tmp");
    for dir in [&home, &tmp] {
        fs::create_dir(dir)
            .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    }
    if let Some((name, text)) = input {
        fs::write(work.path().join(name), text)
            .map_err(|e| Error::failed(format!("임시 파일을 쓰지 못했습니다: {e}")))?;
    }
    let path_var = sandbox::host_path();
    let mut policy = Policy::base(Some(&path_var));
    policy.program(Some(&path_var), program.as_ref());
    policy.read(frontend);
    policy.read(&src);
    let mut writable: Vec<&Path> = vec![work.path()];
    writable.extend_from_slice(write);
    let confine = Jail::new(isolation, policy)
        .confine(&writable)
        .map_err(|e| Error::failed(e.to_string()))?;
    // 1 GiB of data as for Go (issue #60): the server is small and shared,
    // and a frontend reads source, it builds nothing.
    let limits = Limits::FRONTEND;
    let mut command = argv(&src, work.path());
    if program == "node" {
        command = with_node_memory(command, limits.data);
    }
    let spec = Spec {
        argv: command,
        cwd: work.path().to_path_buf(),
        env: Env::Clean(exec::case_env(&home, &tmp, &BTreeMap::new())),
        stdin: Stdin::Null,
        timeout: FRONTEND_TIMEOUT,
        output_cap: FRONTEND_OUTPUT_CAP,
        limits: Some(limits),
        confine,
    };
    let output = exec::run(&spec)
        .map_err(|e| Error::failed(format!("{language} 프런트엔드가 끝나지 않았습니다: {e}")))?;
    if !output.status.success() {
        return Err(failure(
            language,
            &output.status,
            &output.stderr,
            &src,
            limits.data,
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| Error::failed(format!("{language} 프런트엔드의 출력이 UTF-8이 아닙니다")))
}

/// What tells `node` how much memory a frontend has under a data limit of
/// `data` bytes (`RLIMIT_DATA`), as `GOMEMLIMIT` tells the Go frontend
/// (issue #364). V8 sizes its heap from the memory of the machine and does
/// not see the limit, so a frontend near it ended with `std::bad_alloc`
/// once in a while: the kernel refused an allocation of the C++ side, where
/// a heap that knew its size would have been collected.
///
/// The heap gets half of `data`: three semi-spaces of
/// [`NODE_SEMI_SPACE_MIB`] for young objects (the two halves and the large
/// young objects), the rest for old ones. The other half stays for what
/// `node` maps outside its heap and the limit counts: the stacks of its
/// threads, what its C++ side allocates and, where V8 maps it writable, the
/// region it keeps for compiled code.
/// `ts_facts_run_node_inside_the_data_limit` (`tests/partial_ts.rs`) shows
/// how much that is where the tests run.
pub fn node_memory_flags(data: u64) -> [String; 2] {
    let young = 3 * NODE_SEMI_SPACE_MIB;
    let old = (data / 2 / MIB)
        .saturating_sub(young)
        .max(NODE_MIN_OLD_SPACE_MIB);
    [
        format!("--max-semi-space-size={NODE_SEMI_SPACE_MIB}"),
        format!("--max-old-space-size={old}"),
    ]
}

/// `argv` of a `node` run with [`node_memory_flags`] right after the
/// program, where `node` takes its own options.
fn with_node_memory(mut argv: Vec<OsString>, data: u64) -> Vec<OsString> {
    let at = argv.len().min(1);
    for (i, flag) in node_memory_flags(data).into_iter().enumerate() {
        argv.insert(at + i, flag.into());
    }
    argv
}

/// The error of a frontend that ended with `status`. One a signal ended
/// after the C++ runtime, Node or V8 wrote that memory ran out
/// ([`memory_sign`]) says so and names the data limit it ran under, and its
/// log starts at that line: Node's report is longer than the lines shown
/// and ends in a native stack trace (issue #364).
fn failure(language: &str, status: &ExitStatus, stderr: &[u8], src: &Path, data: u64) -> Error {
    let code = exec::describe_status(status);
    let text = String::from_utf8_lossy(stderr);
    let Some(at) = status.signal().and_then(|_| memory_sign(&text)) else {
        return Error::failed(format!(
            "{language} 프런트엔드가 소스를 읽지 못했습니다(종료 코드 {code}): {}",
            show_path(src)
        ))
        .with_log(tail_lines(stderr, FRONTEND_LOG_LINES));
    };
    let log: Vec<&str> = text.lines().skip(at).take(FRONTEND_LOG_LINES).collect();
    Error::failed(format!(
        "{language} 프런트엔드가 메모리 부족으로 소스를 읽지 못했습니다(데이터 메모리 한도 {}, 종료 코드 {code}): {}",
        show_limit(data),
        show_path(src)
    ))
    .with_log(log.join("\n"))
}

/// The first line of a frontend's stderr that says memory ran out: the C++
/// runtime's for an allocation nobody caught (`operator new` under the data
/// limit), Node's for V8's out-of-memory callback, and V8's own where no
/// callback is set (a thread outside an isolate).
fn memory_sign(stderr: &str) -> Option<usize> {
    stderr.lines().position(|line| {
        line.starts_with("terminate called after throwing an instance of 'std::bad_alloc'")
            || ((line.starts_with("FATAL ERROR: ") || line.starts_with("# Fatal "))
                && line.contains("out of memory"))
    })
}

/// A limit as `docs/sandbox.md` writes it: `1GiB`, `768MiB`.
fn show_limit(bytes: u64) -> String {
    if bytes >= GIB && bytes.is_multiple_of(GIB) {
        format!("{}GiB", bytes / GIB)
    } else {
        format!("{}MiB", bytes / MIB)
    }
}

/// The types a Python sample's cases showed (`observe.py`), merged over
/// every case: per function (`aggregate.py:GroupStats.add`) the type names
/// of its parameters, returns and yields, and per project class the type
/// names of its attributes. Type names only; never values.
#[derive(Debug, Clone, PartialEq)]
pub struct Observations {
    /// `{"functions": {...}, "classes": {...}}`, what `extract.py
    /// --observed` reads.
    pub json: Value,
    /// The Python version that ran the cases (`3.12.3`).
    pub python: Option<String>,
    /// The `python3` that ran them, as found on `PATH`.
    pub python_path: Option<PathBuf>,
    /// Cases that left a record.
    pub cases: usize,
    /// Cases that did not, with why: one line each, whatever the original
    /// wrote to stderr (issue #146).
    pub missing: Vec<String>,
}

/// Runs every case of a Python sample once with the type observer in
/// front of the script (`python3 -B observe.py <src> <record> <src>/main.py
/// args...`): the same argument list, working folder, inputs, stdin, time
/// limit and confinement as `compare` runs the original, plus read access
/// to the observer. `sys.argv[0]` and the working folder are the
/// original's. `expected/` is never read: cases run from a copy of
/// `input/` and the stdin file.
pub fn observe_py(sample: &Sample, isolation: Isolation) -> Result<Observations, Error> {
    let observer_dir = py_frontend_dir();
    let observer = observer_dir.join("observe.py");
    if !observer.is_file() {
        return Err(Error::failed(format!(
            "Python 타입 관찰기가 없습니다: {}",
            show_path(&observer)
        )));
    }
    if sample.build.is_some() {
        return Err(Error::usage(
            "build 명령이 있는 Python 샘플은 실행 중 타입을 모을 수 없습니다",
        ));
    }
    let src = source_folder(&sample.src_dir())?;
    let argv = sample::expand(&sample.run, &src, None);
    let record = record_name();
    let full = observer_argv(&argv, &src, &observer, &record).ok_or_else(|| {
        Error::usage(format!(
            "[original] run에서 src 안의 .py 스크립트 인자를 찾지 못해 타입 관찰기를 끼울 수 없습니다: {}",
            argv.iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        ))
    })?;
    let jail = commands::original_jail(isolation, &full, &src, None, Some(&observer_dir));
    let python_path = sandbox::find_program(Some(sandbox::host_path().as_os_str()), &full[0]);
    let mut merged = Value::Object(Map::new());
    let mut python = None;
    let mut cases = 0;
    let mut missing = Vec::new();
    for case in &sample.cases {
        match exec::run_case(&full, case, &jail) {
            Ok((observed, _)) => match observed.files.get(&record) {
                Some(bytes) if bytes.len() <= RECORD_CAP => {
                    match serde_json::from_slice::<Value>(bytes) {
                        Ok(one) => {
                            if python.is_none() {
                                // The original can change `sys.version_info`.
                                python = one["python"].as_str().map(escape_controls);
                            }
                            merge_record(&mut merged, &one);
                            cases += 1;
                        }
                        Err(e) => {
                            missing.push(format!("{}: 기록을 읽지 못했습니다: {e}", case.name))
                        }
                    }
                }
                Some(bytes) => missing.push(format!(
                    "{}: 기록이 너무 큽니다({}바이트)",
                    case.name,
                    bytes.len()
                )),
                None => missing.push(format!(
                    "{}: 기록이 없습니다(종료 코드 {}): {}",
                    case.name,
                    observed.exit,
                    tail_lines(&observed.stderr, 3).replace('\n', " / ")
                )),
            },
            Err(e) => missing.push(format!("{}: {e}", case.name)),
        }
    }
    Ok(Observations {
        json: merged,
        python,
        python_path,
        cases,
        missing: missing.iter().map(|why| escape_controls(why)).collect(),
    })
}

/// A record file name no input file has.
fn record_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(".rustport-types-{}-{nanos}.json", std::process::id())
}

/// `argv` with `observe.py <src> <record>` put in front of the first
/// argument naming a `.py` file inside `src`: `python3 -B <src>/main.py`
/// becomes `python3 -B observe.py <src> <record> <src>/main.py`.
pub fn observer_argv(
    argv: &[OsString],
    src: &Path,
    observer: &Path,
    record: &str,
) -> Option<Vec<OsString>> {
    let at = argv.iter().enumerate().skip(1).find_map(|(i, arg)| {
        let path = Path::new(arg);
        let inside = path
            .canonicalize()
            .is_ok_and(|p| p.starts_with(src) && p.is_file());
        (inside && path.extension().is_some_and(|e| e == "py")).then_some(i)
    })?;
    let mut full: Vec<OsString> = argv[..at].to_vec();
    full.push(observer.into());
    full.push(src.into());
    full.push(record.into());
    full.extend(argv[at..].iter().cloned());
    Some(full)
}

/// Adds one case's record into `merged`: the union of type names per
/// parameter, return, yield and attribute.
pub fn merge_record(merged: &mut Value, one: &Value) {
    let target = merged.as_object_mut().expect("merged is an object");
    for section in ["functions", "classes"] {
        let Some(entries) = one[section].as_object() else {
            continue;
        };
        let into = target
            .entry(section)
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("sections are objects");
        for (key, value) in entries {
            let slot = into
                .entry(key.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            merge_names(slot, value);
        }
    }
}

/// Merges two objects whose leaves are lists of names (nested objects are
/// merged the same way).
fn merge_names(into: &mut Value, from: &Value) {
    match (into, from) {
        (Value::Object(a), Value::Object(b)) => {
            for (key, value) in b {
                let empty = if value.is_array() {
                    Value::Array(vec![])
                } else {
                    Value::Object(Map::new())
                };
                merge_names(a.entry(key.clone()).or_insert(empty), value);
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for name in b {
                if name.is_string() && !a.contains(name) && a.len() < MAX_MERGED_NAMES {
                    a.push(name.clone());
                }
            }
            a.sort_by(|x, y| x.as_str().cmp(&y.as_str()));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging_records_unions_the_names() {
        let mut merged = Value::Object(Map::new());
        merge_record(
            &mut merged,
            &serde_json::json!({"python": "3.12.3", "functions": {"a.py:f": {"params": {"x": ["int"]}, "returns": ["str"]}}, "classes": {}}),
        );
        merge_record(
            &mut merged,
            &serde_json::json!({"functions": {"a.py:f": {"params": {"x": ["float", "int"]}, "returns": ["None"]}, "a.py:g": {"params": {}, "returns": ["int"]}}, "classes": {"a.py:C": {"n": ["int"]}}}),
        );
        assert_eq!(
            merged,
            serde_json::json!({
                "functions": {
                    "a.py:f": {"params": {"x": ["float", "int"]}, "returns": ["None", "str"]},
                    "a.py:g": {"params": {}, "returns": ["int"]}
                },
                "classes": {"a.py:C": {"n": ["int"]}}
            })
        );
    }

    #[test]
    fn the_observer_goes_in_front_of_the_script() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().canonicalize().unwrap();
        fs::write(src.join("main.py"), "").unwrap();
        let argv: Vec<OsString> = vec![
            "python3".into(),
            "-B".into(),
            src.join("main.py").into(),
            "x.csv".into(),
        ];
        let full = observer_argv(&argv, &src, Path::new("/f/observe.py"), "r.json").unwrap();
        let shown: Vec<String> = full
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            shown,
            [
                "python3".to_string(),
                "-B".into(),
                "/f/observe.py".into(),
                src.display().to_string(),
                "r.json".into(),
                src.join("main.py").display().to_string(),
                "x.csv".into()
            ]
        );
        // No script inside src: nothing to observe.
        let other: Vec<OsString> = vec!["python3".into(), "-c".into(), "print(1)".into()];
        assert!(observer_argv(&other, &src, Path::new("/f/observe.py"), "r.json").is_none());
    }

    /// Issue #364: the heap `node` is told is half of the data limit, three
    /// semi-spaces of it for young objects, and its old space is never 0
    /// (no limit to V8).
    #[test]
    fn node_is_told_half_of_the_data_limit_as_its_heap() {
        assert_eq!(
            node_memory_flags(GIB),
            ["--max-semi-space-size=16", "--max-old-space-size=464"]
        );
        assert_eq!(
            node_memory_flags(Limits::FRONTEND.data),
            node_memory_flags(GIB)
        );
        assert_eq!(node_memory_flags(2 * GIB)[1], "--max-old-space-size=976");
        // Half of 224 MiB is the three semi-spaces and the smallest old
        // space: below it the old space stays there.
        assert_eq!(node_memory_flags(226 * MIB)[1], "--max-old-space-size=65");
        assert_eq!(node_memory_flags(224 * MIB)[1], "--max-old-space-size=64");
        assert_eq!(
            node_memory_flags(224 * MIB - 1)[1],
            "--max-old-space-size=64"
        );
        assert_eq!(node_memory_flags(0)[1], "--max-old-space-size=64");
        assert_eq!(
            node_memory_flags(u64::MAX)[1],
            "--max-old-space-size=8796093022159"
        );
        for mib in 0..=4096u64 {
            let [semi, old] = node_memory_flags(mib * MIB);
            assert_eq!(semi, "--max-semi-space-size=16");
            let old: u64 = old
                .strip_prefix("--max-old-space-size=")
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("{mib}: {old}"));
            assert!(old >= 64, "{mib}: {old}");
            if mib >= 224 {
                assert_eq!(old + 3 * 16, mib / 2, "{mib}");
            }
        }
    }

    #[test]
    fn the_memory_options_go_right_after_node() {
        let argv = [
            "node",
            "--disable-warning=ExperimentalWarning",
            "/f/extract.mjs",
            "/p/src",
        ]
        .map(OsString::from)
        .to_vec();
        assert_eq!(
            with_node_memory(argv, GIB),
            [
                "node",
                "--max-semi-space-size=16",
                "--max-old-space-size=464",
                "--disable-warning=ExperimentalWarning",
                "/f/extract.mjs",
                "/p/src",
            ]
            .map(OsString::from)
        );
        assert_eq!(with_node_memory(Vec::new(), GIB).len(), 2);
    }

    /// Issue #364: what a frontend out of memory left in CI
    /// (`std::bad_alloc`, signal 6), what Node writes when its heap is full
    /// and what V8 writes itself name the cause and the limit, and the log
    /// starts at that line.
    #[test]
    fn a_frontend_out_of_memory_names_the_cause_and_the_limit() {
        let src = Path::new("/p/src");
        let aborted = ExitStatus::from_raw(6);
        let err = failure(
            "TypeScript 부분 변환 분석",
            &aborted,
            b"terminate called after throwing an instance of 'std::bad_alloc'\n  what():  std::bad_alloc\n",
            src,
            GIB,
        );
        assert_eq!(
            err.message(),
            "TypeScript 부분 변환 분석 프런트엔드가 메모리 부족으로 소스를 읽지 못했습니다(데이터 메모리 한도 1GiB, 종료 코드 signal 6): /p/src"
        );
        assert_eq!(
            err.log(),
            Some(
                "terminate called after throwing an instance of 'std::bad_alloc'\n  what():  std::bad_alloc"
            )
        );

        // Node's report: the line, then a native stack trace longer than
        // the lines shown.
        let mut report = String::from(
            "\n<--- Last few GCs --->\n\n[7:0x1]      288 ms: Mark-Compact 494.6 (515.5) -> 494.6 (515.5) MB, pooled: 0 MB, 9.71 / 0.00 ms  (average mu = 0.083, current mu = 0.017) allocation failure; scavenge might not succeed\n\nFATAL ERROR: Ineffective mark-compacts near heap limit Allocation failed - JavaScript heap out of memory\n----- Native stack trace -----\n\n",
        );
        for i in 1..=60 {
            report.push_str(&format!("{i:2}: 0x10044c83c node::Frame{i}() [node]\n"));
        }
        let err = failure("TypeScript", &aborted, report.as_bytes(), src, 768 * MIB);
        assert_eq!(
            err.message(),
            "TypeScript 프런트엔드가 메모리 부족으로 소스를 읽지 못했습니다(데이터 메모리 한도 768MiB, 종료 코드 signal 6): /p/src"
        );
        let log: Vec<&str> = err.log().unwrap().lines().collect();
        assert_eq!(log.len(), FRONTEND_LOG_LINES);
        assert_eq!(
            log[0],
            "FATAL ERROR: Ineffective mark-compacts near heap limit Allocation failed - JavaScript heap out of memory"
        );
        assert_eq!(log[39], "37: 0x10044c83c node::Frame37() [node]");

        // V8 itself, on a thread without Node's callback, by another signal.
        let err = failure(
            "TypeScript",
            &ExitStatus::from_raw(5),
            b"\n\n#\n# Fatal process out of memory: Zone\n#\n",
            src,
            2 * GIB,
        );
        assert_eq!(
            err.message(),
            "TypeScript 프런트엔드가 메모리 부족으로 소스를 읽지 못했습니다(데이터 메모리 한도 2GiB, 종료 코드 signal 5): /p/src"
        );
        assert_eq!(err.log(), Some("# Fatal process out of memory: Zone\n#"));
        assert_eq!(show_limit(3 * GIB / 2), "1536MiB");
    }

    /// Every other end keeps its message and its last lines: an exit code
    /// with the same words (a script wrote them), a signal without them,
    /// and the words in the middle of a line.
    #[test]
    fn other_frontend_failures_keep_their_message() {
        let src = Path::new("/p/src");
        let said = b"FATAL ERROR: x Allocation failed - JavaScript heap out of memory\n";
        let err = failure("TypeScript", &ExitStatus::from_raw(1 << 8), said, src, GIB);
        assert_eq!(
            err.message(),
            "TypeScript 프런트엔드가 소스를 읽지 못했습니다(종료 코드 1): /p/src"
        );
        assert_eq!(
            err.log(),
            Some("FATAL ERROR: x Allocation failed - JavaScript heap out of memory")
        );
        for stderr in [
            "FATAL ERROR: v8::ToLocalChecked Empty MaybeLocal\n",
            "main.ts(3,1): \"FATAL ERROR: x out of memory\"\n",
            "  what():  std::bad_alloc\n",
            "",
        ] {
            let err = failure(
                "TypeScript",
                &ExitStatus::from_raw(6),
                stderr.as_bytes(),
                src,
                GIB,
            );
            assert_eq!(
                err.message(),
                "TypeScript 프런트엔드가 소스를 읽지 못했습니다(종료 코드 signal 6): /p/src",
                "{stderr}"
            );
        }
        let long: String = (1..=50).map(|i| format!("line {i}\n")).collect();
        let err = failure(
            "Python",
            &ExitStatus::from_raw(1 << 8),
            long.as_bytes(),
            src,
            GIB,
        );
        assert_eq!(
            err.message(),
            "Python 프런트엔드가 소스를 읽지 못했습니다(종료 코드 1): /p/src"
        );
        let log: Vec<&str> = err.log().unwrap().lines().collect();
        assert_eq!((log.len(), log[0], log[39]), (40, "line 11", "line 50"));
    }

    /// `body` as the `node` frontends run: a script of a frontend folder,
    /// through `run_tool`, on an empty source folder. With that folder as
    /// messages show it.
    fn run_node(body: &str) -> (Result<String, Error>, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let frontend = dir.path().join("frontend");
        let src = dir.path().join("src");
        for folder in [&frontend, &src] {
            fs::create_dir(folder).unwrap();
        }
        let script = frontend.join("script.mjs");
        fs::write(&script, body).unwrap();
        let out = run_tool(
            "시험",
            "node",
            &frontend,
            &src,
            |src, _| vec!["node".into(), script.clone().into(), src.into()],
            None,
            &[],
        );
        (out, src.canonicalize().unwrap())
    }

    /// Issue #364: a `node` frontend starts with the options for its data
    /// limit and Node takes them. Its heap limit is half of 1 GiB, not what
    /// V8 picks from the machine's memory (4288 MiB where this was
    /// written).
    #[test]
    fn node_frontends_run_with_half_of_their_data_limit_as_heap() {
        let (out, _) = run_node(
            "import { getHeapStatistics } from 'node:v8';\nconsole.log(getHeapStatistics().heap_size_limit, process.execArgv.join(' '));\n",
        );
        assert_eq!(
            out.unwrap_or_else(|e| panic!("{e:?}")).trim_end(),
            "536870912 --max-semi-space-size=16 --max-old-space-size=464"
        );
    }

    /// Issue #364: a `node` frontend that fills its heap ends by Node's own
    /// report, before the kernel refuses memory, and the error names the
    /// cause and the limit. Before, it grew to the data limit and the
    /// message was the one of any failure.
    #[test]
    fn a_node_frontend_with_a_full_heap_names_the_memory_and_the_limit() {
        let (out, src) = run_node(
            "const kept = [];\nfor (;;) kept.push(new Array(1 << 16).fill(kept.length));\n",
        );
        let err = out.unwrap_err();
        assert_eq!(
            err.message(),
            format!(
                "시험 프런트엔드가 메모리 부족으로 소스를 읽지 못했습니다(데이터 메모리 한도 1GiB, 종료 코드 signal 6): {}",
                show_path(&src)
            )
        );
        let log = err.log().unwrap_or_default();
        let first = log.lines().next().unwrap_or_default();
        assert!(
            first.starts_with("FATAL ERROR: ") && first.ends_with("JavaScript heap out of memory"),
            "{log}"
        );
    }
}
