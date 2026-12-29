//! The frontends that run on the JVM. Java (issue #344, `docs/ir.md`): a
//! Java program in `frontends/java` that reads a source folder with the
//! compiler of the installed JDK (`com.sun.source`) and writes the
//! intermediate representation. A frontend for another language of the JVM
//! is another [`Frontend`].
//!
//! - The frontend is compiled with the `javac` found on `PATH` the first
//!   time it is needed, and kept in rustport's cache under a key made of its
//!   source files and the JDK version (`java-frontend/<key>/extract.jar`).
//! - The build and every run go through [`exec::run`] with the clean
//!   environment and resource limits, confined when the kernel offers
//!   Landlock: the build reads the frontend's sources and the JDK, a run the
//!   source folder, the JDK and the built frontend. Each writes only its
//!   temporary folder.
//! - The frontend parses and checks the program's sources. It loads no class
//!   of the program and runs no annotation processor.
//! - A source folder that is a link is refused here, a link or other
//!   non-regular file inside it by the frontend.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::Error;
use crate::exec::{self, Env, Jail, Output, RunError, Spec, Stdin};
use crate::frontend::source_folder;
use crate::fsutil::{self, temp_dir};
use crate::ir::Program;
use crate::sandbox::{self, Isolation, Limits, Policy, Support};
use crate::text::{show_path, tail_lines};
use crate::tool_cache;

/// Time the frontend's build or one run may take.
const TIMEOUT: Duration = Duration::from_secs(300);
/// Largest intermediate representation read.
const OUTPUT_CAP: usize = 64 * 1024 * 1024;
/// Lines of build or frontend errors shown.
const LOG_LINES: usize = 40;
/// The oldest JDK whose compiler has what the frontends use.
const OLDEST_JDK: u32 = 17;
/// The options of every JVM started here, as for the samples
/// (`docs/sandbox.md`), and no optimising compiler: a run is over before it
/// pays. The heap's limit is given with each run, since the JVM would take
/// a quarter of the machine's memory.
const JVM_OPTIONS: [&str; 4] = [
    "-XX:ActiveProcessorCount=2",
    "-XX:+UseSerialGC",
    "-XX:-UsePerfData",
    "-XX:TieredStopAtLevel=1",
];

/// A frontend whose main class is `Extract`, in `Extract.java`.
struct Frontend {
    /// The language as messages name it.
    language: &'static str,
    /// The same with what it is, for the messages of the cache.
    what: &'static str,
    /// [`Program::lang`], and its folder under `frontends/`.
    lang: &'static str,
    /// Its folder in the cache.
    cache: &'static str,
    /// The variable that names another folder of its sources.
    variable: &'static str,
}

const JAVA: Frontend = Frontend {
    language: "Java",
    what: "Java 프런트엔드",
    lang: "java",
    cache: "java-frontend",
    variable: "RUSTPORT_JAVA_FRONTEND",
};

impl Frontend {
    /// Where its sources live: its variable when set (an absolute path),
    /// else its folder of this source tree.
    fn dir(&self) -> PathBuf {
        std::env::var_os(self.variable)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("frontends")
                    .join(self.lang)
            })
    }
}

/// The installed JDK: the folder above the `bin/` of the `javac` on `PATH`,
/// links resolved, and the version its `release` file names (`25.0.5.1`).
#[derive(Debug, Clone)]
pub struct Jdk {
    pub root: PathBuf,
    pub version: String,
}

/// Finds the JDK on `PATH`.
pub fn find_jdk() -> Result<Jdk, Error> {
    let path_var = sandbox::host_path();
    let missing = || {
        Error::failed(format!(
            "JDK가 PATH에 없습니다. JDK {OLDEST_JDK} 이상을 설치하고 javac가 PATH에 있게 하세요"
        ))
    };
    let found = sandbox::find_program(Some(&path_var), "javac".as_ref()).ok_or_else(missing)?;
    let program = found.canonicalize().map_err(|_| missing())?;
    let root = program
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(missing)?;
    // The JDK's own classes. A script named `javac` that starts one
    // elsewhere has none above it, and everything above it would be opened.
    if !root.join("lib/modules").is_file() {
        return Err(Error::failed(format!(
            "PATH의 javac가 JDK 안에 있지 않습니다. JDK의 bin 폴더를 PATH에 넣으세요: {}",
            show_path(&program)
        )));
    }
    let release = fs::read_to_string(root.join("release")).unwrap_or_default();
    let version = match release_version(&release) {
        Some(version) => version.to_string(),
        // The frontend looks again. The path keeps two of them apart.
        None => format!("unknown {}", root.display()),
    };
    match feature(&version) {
        Some(old) if old < OLDEST_JDK => Err(Error::failed(format!(
            "JDK {OLDEST_JDK} 이상이 필요합니다. PATH의 JDK는 {version}입니다: {}",
            show_path(&root)
        ))),
        _ => Ok(Jdk { root, version }),
    }
}

/// `25.0.5.1` of the line `JAVA_VERSION="25.0.5.1"`.
fn release_version(release: &str) -> Option<&str> {
    let line = release
        .lines()
        .find_map(|l| l.strip_prefix("JAVA_VERSION="))?;
    let version = line.trim().trim_matches('"');
    (!version.is_empty()).then_some(version)
}

/// 25 of `25.0.5.1` and of `25-ea`.
fn feature(version: &str) -> Option<u32> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// The work folder of one frontend call and its environment.
struct Work {
    dir: tempfile::TempDir,
    env: Vec<(OsString, OsString)>,
}

fn work_folder() -> Result<Work, Error> {
    let failed = |e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}"));
    let dir = temp_dir("rustport-frontend-").map_err(failed)?;
    let home = dir.path().join("home");
    let tmp = dir.path().join("tmp");
    for sub in [&home, &tmp] {
        fs::create_dir(sub).map_err(failed)?;
    }
    let env = exec::case_env(&home, &tmp, &BTreeMap::new());
    Ok(Work { dir, env })
}

/// Runs a program of the JDK's `bin/`, confined to the JDK and `read`,
/// writing `work` only.
fn run_jdk(
    jdk: &Jdk,
    work: &Work,
    program: &str,
    args: Vec<OsString>,
    read: &[&Path],
    limits: Limits,
) -> Result<Output, RunError> {
    let isolation = match sandbox::support() {
        Support::Landlock { abi } => Isolation::Confined { abi: *abi },
        // rustport's own code reading sources: without Landlock it runs
        // with the limits and the clean environment only.
        Support::Missing(_) => Isolation::Off,
    };
    let mut policy = Policy::base(Some(&sandbox::host_path()));
    policy.read_exec(&jdk.root);
    for path in read {
        policy.read(path);
    }
    let confine = Jail::new(isolation, policy)
        .confine(&[work.dir.path()])
        .map_err(|source| RunError::Spawn {
            program: program.to_string(),
            source,
        })?;
    let mut argv = vec![jdk.root.join("bin").join(program).into_os_string()];
    argv.extend(args);
    exec::run(&Spec {
        argv,
        cwd: work.dir.path().to_path_buf(),
        env: Env::Clean(work.env.clone()),
        stdin: Stdin::Null,
        timeout: TIMEOUT,
        output_cap: OUTPUT_CAP,
        limits: Some(limits),
        confine,
    })
}

/// The frontend's jar file, built into the cache when it is not there yet.
fn frontend_jar(frontend: &Frontend, jdk: &Jdk) -> Result<PathBuf, Error> {
    let what = frontend.what;
    let dir = frontend.dir();
    let names = tool_cache::sources(what, &dir, |n| n.ends_with(".java"), "Extract.java")?;
    let key = tool_cache::key(what, &dir, &names, &jdk.version)?;
    let cache = fsutil::cache_dir(frontend.cache)
        .map_err(|e| Error::failed(format!("캐시 폴더를 만들지 못했습니다: {e}")))?;
    let jar = cache.join(&key).join("extract.jar");
    if tool_cache::holds(what, &jar)? {
        return Ok(jar);
    }
    let work = work_folder()?;
    let classes = work.dir.path().join("classes");
    let built = work.dir.path().join("extract.jar");
    // Both tools run on the JVM and hand it the options after `-J`.
    let options = || {
        let all = ["-Xmx512m"].into_iter().chain(JVM_OPTIONS);
        all.map(|o| format!("-J{o}").into())
            .collect::<Vec<OsString>>()
    };
    let mut compile = options();
    compile.extend(["-proc:none", "-encoding", "UTF-8", "-d"].map(OsString::from));
    compile.push(classes.clone().into());
    compile.extend(names.iter().map(|name| dir.join(name).into()));
    let mut pack = options();
    pack.extend(["--create", "--no-manifest", "--file"].map(OsString::from));
    pack.push(built.clone().into());
    pack.extend(["-C".into(), classes.into(), ".".into()]);
    for (program, args) in [("javac", compile), ("jar", pack)] {
        let output = run_jdk(jdk, &work, program, args, &[&dir], Limits::BUILD)
            .map_err(|e| Error::failed(format!("{what} 빌드가 끝나지 않았습니다: {e}")))?;
        if !output.status.success() {
            let mut log = output.stderr;
            log.extend_from_slice(&output.stdout);
            return Err(Error::failed(format!(
                "{what}를 빌드하지 못했습니다({program}, 종료 코드 {}): {}",
                exec::describe_status(&output.status),
                show_path(&dir)
            ))
            .with_log(tail_lines(&log, LOG_LINES)));
        }
    }
    tool_cache::store(what, &built, &jar)?;
    Ok(jar)
}

/// Runs the frontend on `src` and reads what it writes.
fn extract(
    frontend: &Frontend,
    src: &Path,
    options: Vec<OsString>,
    data: u64,
) -> Result<Program, Error> {
    let src = source_folder(src)?;
    let jdk = find_jdk()?;
    let jar = frontend_jar(frontend, &jdk)?;
    let work = work_folder()?;
    let mut args: Vec<OsString> = JVM_OPTIONS.iter().map(|o| (*o).into()).collect();
    // The JVM needs memory of its own beside the heap: the compiler's
    // classes, what it compiles from them, the stacks.
    args.push(format!("-Xmx{}k", data / 2 / 1024).into());
    args.push("-cp".into());
    args.push(jar.clone().into());
    args.push("Extract".into());
    args.extend(options);
    args.push(src.clone().into());
    let limits = Limits {
        data,
        ..Limits::FRONTEND
    };
    let language = frontend.language;
    let output = run_jdk(&jdk, &work, "java", args, &[&jar, &src], limits)
        .map_err(|e| Error::failed(format!("{language} 프런트엔드가 끝나지 않았습니다: {e}")))?;
    if !output.status.success() {
        return Err(Error::failed(format!(
            "{language} 프런트엔드가 소스를 읽지 못했습니다(종료 코드 {}): {}",
            exec::describe_status(&output.status),
            show_path(&src)
        ))
        .with_log(tail_lines(&output.stderr, LOG_LINES)));
    }
    let text = String::from_utf8(output.stdout)
        .map_err(|_| Error::failed(format!("{language} 프런트엔드의 출력이 UTF-8이 아닙니다")))?;
    let program = Program::from_json(&text).map_err(|e| Error::failed(e.to_string()))?;
    if program.lang != frontend.lang {
        return Err(Error::failed(format!(
            "{language} 프런트엔드가 다른 언어의 중간 표현을 냈습니다: {}",
            program.lang
        )));
    }
    Ok(program)
}

/// Reads the Java sources in `src` into the intermediate representation. The
/// program starts from the only `main` there is, or from the one the jar
/// file's manifest in `src` names.
pub fn extract_java(src: &Path) -> Result<Program, Error> {
    extract_java_from(src, None)
}

/// [`extract_java`] with the class whose `main` the program starts from
/// (`shop.Main`), for a folder with several.
pub fn extract_java_from(src: &Path, main_class: Option<&str>) -> Result<Program, Error> {
    extract_java_within(src, main_class, Limits::FRONTEND.data)
}

/// [`extract_java_from`] with the frontend's data limit (`RLIMIT_DATA`) set
/// to `data` bytes and its heap to half of that. The tests use a smaller
/// limit to pin how much memory a large file takes.
pub fn extract_java_within(
    src: &Path,
    main_class: Option<&str>,
    data: u64,
) -> Result<Program, Error> {
    let options = match main_class {
        Some(name) => vec!["--main".into(), name.into()],
        None => Vec::new(),
    };
    extract(&JAVA, src, options, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_file_gives_the_version() {
        let temurin = "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_RUNTIME_VERSION=\"25.0.5.1+2-LTS\"\nJAVA_VERSION=\"25.0.5.1\"\n";
        assert_eq!(release_version(temurin), Some("25.0.5.1"));
        assert_eq!(release_version("JAVA_VERSION=17.0.19\r\n"), Some("17.0.19"));
        assert_eq!(release_version("JAVA_VERSION=\"\"\n"), None);
        assert_eq!(release_version("JAVA_VERSION_DATE=\"2026-10-20\"\n"), None);
        assert_eq!(release_version(""), None);
    }

    #[test]
    fn the_feature_release_is_the_first_number() {
        for (version, number) in [
            ("25.0.5.1", Some(25)),
            ("17", Some(17)),
            ("26-ea", Some(26)),
            ("16.0.2", Some(16)),
            ("1.8.0_402", Some(1)),
            ("unknown /opt/jdk-25", None),
            ("", None),
        ] {
            assert_eq!(feature(version), number, "{version}");
        }
    }
}
