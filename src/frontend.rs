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
//! access to an empty temporary folder), with the build resource limits and
//! a clean environment.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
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
/// linking scripts go through here (`docs/partial.md`).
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
    let spec = Spec {
        argv: argv(&src, work.path()),
        cwd: work.path().to_path_buf(),
        env: Env::Clean(exec::case_env(&home, &tmp, &BTreeMap::new())),
        stdin: Stdin::Null,
        timeout: FRONTEND_TIMEOUT,
        output_cap: FRONTEND_OUTPUT_CAP,
        // 1 GiB of data as for Go (issue #60): the server is small and
        // shared, and a frontend reads source, it builds nothing.
        limits: Some(Limits::FRONTEND),
        confine,
    };
    let output = exec::run(&spec)
        .map_err(|e| Error::failed(format!("{language} 프런트엔드가 끝나지 않았습니다: {e}")))?;
    if !output.status.success() {
        return Err(Error::failed(format!(
            "{language} 프런트엔드가 소스를 읽지 못했습니다(종료 코드 {}): {}",
            exec::describe_status(&output.status),
            show_path(&src)
        ))
        .with_log(tail_lines(&output.stderr, FRONTEND_LOG_LINES)));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| Error::failed(format!("{language} 프런트엔드의 출력이 UTF-8이 아닙니다")))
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
}
