//! The frontends that run on the JVM (`docs/ir.md`). Java (issue #344): a
//! Java program in `frontends/java` that reads a source folder with the
//! compiler of the installed JDK (`com.sun.source`) and writes the
//! intermediate representation. Kotlin (issue #345): a Java program in
//! `frontends/kotlin` that does the same with the compiler of the installed
//! `kotlinc`, whose own representation it reads as a plugin of it. It takes
//! what is no part of a language from `frontends/java`.
//!
//! - The frontend is compiled with the `javac` found on `PATH` the first
//!   time it is needed, and kept in rustport's cache under a key made of its
//!   source files and the JDK version (`java-frontend/<key>/extract.jar`),
//!   for Kotlin also the version of `kotlinc`.
//! - The build and every run go through [`exec::run`] with the clean
//!   environment and resource limits, confined when the kernel offers
//!   Landlock: the build reads the frontend's sources and the JDK, a run the
//!   source folder, the JDK and the built frontend; for Kotlin both also
//!   read the `lib` folder of `kotlinc`. Each writes only its temporary
//!   folder.
//! - The frontend parses and checks the program's sources. It loads no class
//!   of the program and runs no annotation processor.
//! - A source folder that is a link is refused here, a link or other
//!   non-regular file inside it by the frontend.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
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
/// The first JDK that warns when a program uses `sun.misc.Unsafe`, as the
/// Kotlin compiler does, and has the option that stops it.
const WARNS_OF_UNSAFE: u32 = 24;
/// The Kotlin compiler whose representation the frontend knows. It has no
/// promise from one version to the next.
const KOTLIN: &str = "2.5.0";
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
    /// The files it is built with from the folder of another frontend.
    shared: Option<(&'static Frontend, &'static [&'static str])>,
    /// It is a plugin of the Kotlin compiler: its build and its runs read
    /// the compiler's `lib` folder.
    plugin: bool,
}

const JAVA: Frontend = Frontend {
    language: "Java",
    what: "Java 프런트엔드",
    lang: "java",
    cache: "java-frontend",
    variable: "RUSTPORT_JAVA_FRONTEND",
    shared: None,
    plugin: false,
};

const KOTLIN_FRONTEND: Frontend = Frontend {
    language: "Kotlin",
    what: "Kotlin 프런트엔드",
    lang: "kotlin",
    cache: "kotlin-frontend",
    variable: "RUSTPORT_KOTLIN_FRONTEND",
    shared: Some((
        &JAVA,
        &[
            "CallGraph.java",
            "Graph.java",
            "Json.java",
            "Known.java",
            "LibraryTable.java",
            "Refused.java",
        ],
    )),
    plugin: true,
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

/// The installed Kotlin compiler: the `lib` folder beside the `bin/` of the
/// `kotlinc` on `PATH`, links resolved. It is opened to the frontend, so
/// only [`kotlinc_of`] makes one.
#[derive(Debug, Clone)]
pub struct Kotlinc {
    pub lib: PathBuf,
    pub version: String,
}

impl Kotlinc {
    /// The compiler. Its manifest names the jar files beside it.
    fn jar(&self) -> PathBuf {
        self.lib.join("kotlin-compiler.jar")
    }
}

/// Finds the Kotlin compiler on `PATH`. Another version than [`KOTLIN`] is
/// an error.
pub fn find_kotlinc() -> Result<Kotlinc, Error> {
    let path_var = sandbox::host_path();
    let missing = || {
        Error::failed(format!(
            "Kotlin 컴파일러가 PATH에 없습니다. Kotlin {KOTLIN}을 설치하고 kotlinc가 PATH에 있게 하세요"
        ))
    };
    let found = sandbox::find_program(Some(&path_var), "kotlinc".as_ref()).ok_or_else(missing)?;
    let program = found.canonicalize().map_err(|_| missing())?;
    kotlinc_of(&program)
}

/// The compiler that the script `program` starts.
fn kotlinc_of(program: &Path) -> Result<Kotlinc, Error> {
    let root = program.parent().and_then(Path::parent);
    let lib = root.map(|r| r.join("lib")).unwrap_or_default();
    // A script of another kind named `kotlinc` has no compiler beside it.
    // The folder is opened to the frontend, so one that is a link, which
    // may lead anywhere, is not taken either.
    let real = lib.canonicalize().is_ok_and(|real| real == lib);
    if !real || !lib.join("kotlin-compiler.jar").is_file() {
        return Err(Error::failed(format!(
            "PATH의 kotlinc가 Kotlin 배포본 안에 있지 않습니다. 배포본의 bin 폴더를 PATH에 넣으세요: {}",
            show_path(program)
        )));
    }
    let build = root.map(|r| r.join("build.txt")).unwrap_or_default();
    let version = fs::read_to_string(build).unwrap_or_default();
    let version = version.trim();
    if version != KOTLIN {
        let shown = if version.is_empty() {
            "알 수 없는 판"
        } else {
            version
        };
        return Err(Error::failed(format!(
            "Kotlin {KOTLIN}이 필요합니다. PATH의 kotlinc는 {shown}입니다: {}",
            show_path(program)
        )));
    }
    Ok(Kotlinc {
        lib,
        version: version.to_string(),
    })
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

/// What a program of the JDK may open besides its work folder: the system's
/// folders and those of `path`, the JDK, and `read`. A plugin of the Kotlin
/// compiler also reads the compiler's `lib` folder, and no other frontend
/// does (`docs/sandbox.md` "JVM").
fn jvm_policy(path: &OsStr, jdk: &Jdk, read: &[&Path], kotlinc: Option<&Kotlinc>) -> Policy {
    let mut policy = Policy::base(Some(path));
    policy.read_exec(&jdk.root);
    for path in read {
        policy.read(path);
    }
    if let Some(kotlinc) = kotlinc {
        policy.read(&kotlinc.lib);
    }
    policy
}

/// The tools a frontend is built and run with. `kotlinc` is there for a
/// plugin of it only.
struct Tools {
    jdk: Jdk,
    kotlinc: Option<Kotlinc>,
}

impl Tools {
    fn of(frontend: &Frontend) -> Result<Tools, Error> {
        let jdk = find_jdk()?;
        let kotlinc = frontend.plugin.then(find_kotlinc).transpose()?;
        Ok(Tools { jdk, kotlinc })
    }
}

/// Runs a program of the JDK's `bin/`, confined to [`jvm_policy`], writing
/// `work` only.
fn run_jdk(
    tools: &Tools,
    work: &Work,
    program: &str,
    args: Vec<OsString>,
    read: &[&Path],
    limits: Limits,
) -> Result<Output, RunError> {
    let Tools { jdk, kotlinc } = tools;
    let isolation = match sandbox::support() {
        Support::Landlock { abi } => Isolation::Confined { abi: *abi },
        // rustport's own code reading sources: without Landlock it runs
        // with the limits and the clean environment only.
        Support::Missing(_) => Isolation::Off,
    };
    let policy = jvm_policy(&sandbox::host_path(), jdk, read, kotlinc.as_ref());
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
fn frontend_jar(frontend: &Frontend, tools: &Tools) -> Result<PathBuf, Error> {
    let what = frontend.what;
    let dir = frontend.dir();
    let names = tool_cache::sources(what, &dir, |n| n.ends_with(".java"), "Extract.java")?;
    let mut version = tools.jdk.version.clone();
    if let Some(kotlinc) = &tools.kotlinc {
        version = format!("{version} kotlinc {}", kotlinc.version);
    }
    let mut read = vec![dir.clone()];
    let mut sources: Vec<PathBuf> = names.iter().map(|name| dir.join(name)).collect();
    if let Some((other, shared)) = frontend.shared {
        let from = other.dir();
        let shared: Vec<String> = shared.iter().map(|name| (*name).to_string()).collect();
        version = tool_cache::key(what, &from, &shared, &version)?;
        sources.extend(shared.iter().map(|name| from.join(name)));
        read.push(from);
    }
    let key = tool_cache::key(what, &dir, &names, &version)?;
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
    if let Some(kotlinc) = &tools.kotlinc {
        compile.extend(["-cp".into(), kotlinc.jar().into()]);
    }
    compile.extend(sources.into_iter().map(OsString::from));
    let mut pack = options();
    pack.extend(["--create", "--no-manifest", "--file"].map(OsString::from));
    pack.push(built.clone().into());
    pack.extend(["-C".into(), classes.into(), ".".into()]);
    let read: Vec<&Path> = read.iter().map(PathBuf::as_path).collect();
    for (program, args) in [("javac", compile), ("jar", pack)] {
        let output = run_jdk(tools, &work, program, args, &read, Limits::BUILD)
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
    let tools = Tools::of(frontend)?;
    let jar = frontend_jar(frontend, &tools)?;
    let work = work_folder()?;
    let mut args: Vec<OsString> = JVM_OPTIONS.iter().map(|o| (*o).into()).collect();
    let mut class_path = jar.clone().into_os_string();
    let read = [jar.as_path(), src.as_path()];
    if let Some(kotlinc) = &tools.kotlinc {
        if feature(&tools.jdk.version).is_some_and(|version| version >= WARNS_OF_UNSAFE) {
            args.push("--sun-misc-unsafe-memory-access=allow".into());
        }
        let mut tmp = OsString::from("-Djava.io.tmpdir=");
        tmp.push(work.dir.path().join("tmp"));
        args.push(tmp);
        class_path.push(":");
        class_path.push(kotlinc.jar());
    }
    // The JVM needs memory of its own beside the heap: the compiler's
    // classes, what it compiles from them, the stacks.
    args.push(format!("-Xmx{}k", data / 2 / 1024).into());
    args.push("-cp".into());
    args.push(class_path);
    args.push("Extract".into());
    args.extend(options);
    args.push(src.clone().into());
    let limits = Limits {
        data,
        ..Limits::FRONTEND
    };
    let language = frontend.language;
    let output = run_jdk(&tools, &work, "java", args, &read, limits)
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
    extract(&JAVA, src, main_option(main_class), data)
}

fn main_option(main_class: Option<&str>) -> Vec<OsString> {
    match main_class {
        Some(name) => vec!["--main".into(), name.into()],
        None => Vec::new(),
    }
}

/// Reads the Kotlin sources in `src` into the intermediate representation.
/// The program starts from the only `main` there is.
pub fn extract_kotlin(src: &Path) -> Result<Program, Error> {
    extract_kotlin_from(src, None)
}

/// [`extract_kotlin`] with the class whose `main` the program starts from
/// (`shop.MainKt` for the functions of `Main.kt`), for a folder with several.
pub fn extract_kotlin_from(src: &Path, main_class: Option<&str>) -> Result<Program, Error> {
    extract_kotlin_within(src, main_class, Limits::FRONTEND.data)
}

/// [`extract_kotlin_from`] with the limits of [`extract_java_within`].
pub fn extract_kotlin_within(
    src: &Path,
    main_class: Option<&str>,
    data: u64,
) -> Result<Program, Error> {
    extract(&KOTLIN_FRONTEND, src, main_option(main_class), data)
}

/// Refuses when the tables of the Kotlin frontend name a member that the
/// library of the compiler does not have. For the tests: a name with a slip
/// in it is one that no program is ever found to use.
#[doc(hidden)]
pub fn check_kotlin_table(src: &Path) -> Result<Program, Error> {
    let options = vec!["--check-table".into()];
    extract(&KOTLIN_FRONTEND, src, options, Limits::FRONTEND.data)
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
    fn only_the_kotlin_compiler_the_frontend_knows_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for sub in ["bin", "lib"] {
            fs::create_dir(root.join(sub)).unwrap();
        }
        let program = root.join("bin/kotlinc");
        fs::write(&program, "").unwrap();
        let refused = || kotlinc_of(&program).unwrap_err().to_string();
        assert!(
            refused().contains("배포본 안에 있지 않습니다"),
            "{}",
            refused()
        );

        fs::write(root.join("lib/kotlin-compiler.jar"), "").unwrap();
        assert!(refused().contains("알 수 없는 판"), "{}", refused());
        for other in ["2.4.21\n", "2.5.0-RC2\n", "2.5.01"] {
            fs::write(root.join("build.txt"), other).unwrap();
            let message = refused();
            let named = format!(
                "Kotlin 2.5.0이 필요합니다. PATH의 kotlinc는 {}입니다",
                other.trim()
            );
            assert!(message.contains(&named), "{message}");
        }

        fs::write(root.join("build.txt"), "2.5.0\n").unwrap();
        let kotlinc = kotlinc_of(&program).unwrap();
        assert_eq!(kotlinc.version, "2.5.0");
        assert_eq!(kotlinc.lib, root.join("lib"));
        assert_eq!(kotlinc.jar(), root.join("lib/kotlin-compiler.jar"));

        // The same files, reached through a link: another folder than the
        // one beside `bin/` would be opened.
        fs::rename(root.join("lib"), root.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("lib")).unwrap();
        assert!(
            refused().contains("배포본 안에 있지 않습니다"),
            "{}",
            refused()
        );
    }

    /// Issue #345: the frontend is a plugin of the Kotlin compiler, so its
    /// build and its runs read the compiler's `lib` folder. Nothing of it
    /// may be run, nothing beside it is opened, and Java gets none of it.
    #[test]
    fn only_the_kotlin_frontend_reads_the_kotlin_compiler() {
        assert_eq!((JAVA.plugin, KOTLIN_FRONTEND.plugin), (false, true));
        let jdk = Jdk {
            root: PathBuf::from("/opt/jdk"),
            version: "25.0.5.1".to_string(),
        };
        let kotlinc = Kotlinc {
            lib: PathBuf::from("/opt/kotlinc/lib"),
            version: KOTLIN.to_string(),
        };
        let read = [Path::new("/tmp/extract.jar"), Path::new("/tmp/src")];
        let path = OsStr::new("/usr/bin");
        let java = jvm_policy(path, &jdk, &read, None);
        let mut want = Policy::base(Some(path));
        want.read_exec(&jdk.root).read(read[0]).read(read[1]);
        assert_eq!(java, want);
        want.read(&kotlinc.lib);
        assert_eq!(jvm_policy(path, &jdk, &read, Some(&kotlinc)), want);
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
