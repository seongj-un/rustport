//! Loading and checking a sample: `sample.toml`, `cases/<name>/case.toml`.
//! The format is documented in `docs/samples.md`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::error::Error;
use crate::fsutil::{self, MAX_TOML_BYTES};
use crate::lang::Lang;
use crate::text::{escape_controls, show_path};

/// Time limit of a case without `timeout_secs`.
pub const DEFAULT_TIMEOUT_SECS: u64 = 10;
/// Largest `timeout_secs` a case may ask for.
pub const MAX_TIMEOUT_SECS: u64 = 600;

/// How a case compares stderr.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StderrMode {
    /// Byte for byte, like stdout.
    #[default]
    Exact,
    /// Not compared.
    Ignore,
}

/// A loaded and checked sample.
#[derive(Debug, Clone)]
pub struct Sample {
    /// Absolute sample folder.
    pub dir: PathBuf,
    pub name: String,
    pub lang: Lang,
    pub description: String,
    /// `[original] build`: run once per command before any case.
    pub build: Option<Vec<String>>,
    /// `[original] run`: the original program; case arguments follow it.
    pub run: Vec<String>,
    /// `[rust] bin`: binary name `cargo build --release` produces.
    pub rust_bin: String,
    /// Cases sorted by folder name.
    pub cases: Vec<Case>,
}

impl Sample {
    /// The original source folder, `{src}` in commands.
    pub fn src_dir(&self) -> PathBuf {
        self.dir.join("src")
    }
}

/// One case: arguments, stdin, extra environment and how to compare.
#[derive(Debug, Clone)]
pub struct Case {
    pub name: String,
    /// Absolute case folder.
    pub dir: PathBuf,
    pub args: Vec<String>,
    /// Absolute path of the file fed to stdin; `None` means an empty stdin.
    pub stdin: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub stderr: StderrMode,
    pub timeout: Duration,
}

impl Case {
    /// Files copied into the work folder before each run.
    pub fn input_dir(&self) -> PathBuf {
        self.dir.join("input")
    }

    /// The `input` folder when the case has one. Looked at again at every
    /// use, without following a link: an `input` that became a link after
    /// the case was loaded is `ErrorKind::InvalidInput`, not the folder it
    /// points at.
    pub fn real_input_dir(&self) -> io::Result<Option<PathBuf>> {
        let dir = self.input_dir();
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.file_type().is_symlink() => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("link: {}", dir.display()),
            )),
            Ok(meta) if meta.is_dir() => Ok(Some(dir)),
            _ => Ok(None),
        }
    }

    /// The stdin file as a `/`-separated path below the case folder, for
    /// [`fsutil::open_below`]: the file is opened without following a link
    /// each time it is read, not only when the case is loaded.
    pub fn stdin_rel(&self) -> io::Result<Option<String>> {
        let Some(path) = &self.stdin else {
            return Ok(None);
        };
        let rel = path
            .strip_prefix(&self.dir)
            .ok()
            .and_then(|rel| {
                rel.components()
                    .map(|part| match part {
                        Component::Normal(name) => name.to_str(),
                        _ => None,
                    })
                    .collect::<Option<Vec<&str>>>()
            })
            .filter(|parts| !parts.is_empty())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("not below the case folder: {}", path.display()),
                )
            })?;
        Ok(Some(rel.join("/")))
    }

    /// Where `record` stores the original's results.
    pub fn expected_dir(&self) -> PathBuf {
        self.dir.join("expected")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SampleFile {
    name: String,
    lang: String,
    description: String,
    original: OriginalSection,
    rust: RustSection,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OriginalSection {
    build: Option<Vec<String>>,
    run: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RustSection {
    bin: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseFile {
    #[serde(default)]
    args: Vec<String>,
    stdin: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    stderr: StderrMode,
    timeout_secs: Option<u64>,
}

/// Loads the sample in `dir` and every case under `dir/cases`. Any problem
/// with the folder or the TOML files is a usage error (exit code 2).
pub fn load(dir: &Path) -> Result<Sample, Error> {
    if !fs::metadata(dir).is_ok_and(|m| m.is_dir()) {
        return Err(Error::usage(format!(
            "샘플 폴더가 없습니다: {}",
            show_path(dir)
        )));
    }
    let dir = fs::canonicalize(dir).map_err(|e| {
        Error::failed(format!(
            "샘플 폴더 경로를 읽지 못했습니다: {}: {e}",
            show_path(dir)
        ))
    })?;
    // `{src}` goes into the original's sandbox as a readable path, and the
    // sandbox follows links: a linked src would let the original read
    // wherever it points. Every command that loads a sample (record,
    // compare, convert's timing and type runs) stops here.
    if fs::symlink_metadata(dir.join("src")).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(Error::usage(format!(
            "src 폴더가 링크입니다. 링크는 따라가지 않으니 진짜 폴더를 주세요: {}",
            show_path(&dir.join("src"))
        )));
    }
    let manifest = dir.join("sample.toml");
    let text = read_toml_below(&dir, "sample.toml")?;
    let file: SampleFile = parse_toml(&manifest, &text, "sample.toml")?;
    let bad = |what: String| {
        Error::usage(format!(
            "sample.toml 값이 잘못됐습니다: {}: {what}",
            show_path(&manifest)
        ))
    };

    if !is_simple_name(&file.name) {
        return Err(bad(format!(
            "name 값에는 영문, 숫자, '-', '_'만 쓸 수 있습니다: {:?}",
            file.name
        )));
    }
    let lang = Lang::parse(&file.lang).ok_or_else(|| {
        bad(format!(
            "lang 값은 {} 중 하나여야 합니다: {:?}",
            crate::lang::LANG_NAMES,
            file.lang
        ))
    })?;
    if file.original.run.is_empty() {
        return Err(bad("[original] run 값이 비어 있습니다".into()));
    }
    if file.original.build.as_ref().is_some_and(Vec::is_empty) {
        return Err(bad("[original] build 값이 비어 있습니다".into()));
    }
    let mut words = file
        .original
        .run
        .iter()
        .chain(file.original.build.iter().flatten());
    if words.any(|word| word.contains('\0')) {
        return Err(bad("[original] 명령에 NUL 문자가 있습니다".into()));
    }
    if file.original.build.is_none() && file.original.run.iter().any(|w| w.contains("{bin}")) {
        return Err(bad(
            "[original] build 없이 run에서 {bin} 자리표시자를 쓸 수 없습니다".into(),
        ));
    }
    if !is_simple_name(&file.rust.bin) {
        return Err(bad(format!(
            "[rust] bin 값에는 영문, 숫자, '-', '_'만 쓸 수 있습니다: {:?}",
            file.rust.bin
        )));
    }

    let cases = load_cases(&dir)?;
    Ok(Sample {
        dir,
        name: file.name,
        lang,
        description: file.description,
        build: file.original.build,
        run: file.original.run,
        rust_bin: file.rust.bin,
        cases,
    })
}

fn load_cases(dir: &Path) -> Result<Vec<Case>, Error> {
    let cases_dir = dir.join("cases");
    // A linked `cases` would load the folders of wherever it points as this
    // sample's cases.
    if fs::symlink_metadata(&cases_dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(Error::usage(format!(
            "cases 폴더가 링크입니다. 링크는 따라가지 않으니 진짜 폴더를 주세요: {}",
            show_path(&cases_dir)
        )));
    }
    let entries = match fs::read_dir(&cases_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(Error::usage(format!(
                "케이스 폴더가 없습니다: {}",
                show_path(&cases_dir)
            )));
        }
        Err(e) => {
            return Err(Error::failed(format!(
                "케이스 폴더를 읽지 못했습니다: {}: {e}",
                show_path(&cases_dir)
            )));
        }
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| {
            Error::failed(format!(
                "케이스 폴더를 읽지 못했습니다: {}: {e}",
                show_path(&cases_dir)
            ))
        })?;
        let file_type = entry.file_type().map_err(|e| {
            Error::failed(format!(
                "케이스 폴더를 읽지 못했습니다: {}: {e}",
                show_path(&entry.path())
            ))
        })?;
        // A link would be skipped as "not a folder" and silently drop a case.
        if file_type.is_symlink() {
            return Err(Error::usage(format!(
                "cases/ 아래에는 링크를 둘 수 없습니다: {}",
                show_path(&entry.path())
            )));
        }
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name().into_string().map_err(|name| {
            Error::usage(format!(
                "케이스 이름이 UTF-8이 아닙니다: {}",
                escape_controls(&name.to_string_lossy())
            ))
        })?;
        if name.starts_with('.') {
            continue;
        }
        if !is_case_name(&name) {
            return Err(Error::usage(format!(
                "케이스 이름에는 영문, 숫자, '-', '_', '.'만 쓸 수 있습니다: {}",
                escape_controls(&name)
            )));
        }
        names.push(name);
    }
    names.sort();
    if names.is_empty() {
        return Err(Error::usage(format!(
            "케이스가 하나도 없습니다: {}",
            show_path(&cases_dir)
        )));
    }
    names
        .into_iter()
        .map(|name| load_case(cases_dir.join(&name), name))
        .collect()
}

fn load_case(dir: PathBuf, name: String) -> Result<Case, Error> {
    let manifest = dir.join("case.toml");
    let text = read_toml_below(&dir, "case.toml")?;
    let file: CaseFile = parse_toml(&manifest, &text, "case.toml")?;
    let bad = |what: String| {
        Error::usage(format!(
            "case.toml 값이 잘못됐습니다: {}: {what}",
            show_path(&manifest)
        ))
    };

    if file.args.iter().any(|arg| arg.contains('\0')) {
        return Err(bad("args 값에 NUL 문자가 있습니다".into()));
    }
    let stdin = match file.stdin {
        None => None,
        Some(rel) => {
            let rel_path = Path::new(&rel);
            let plain = !rel.is_empty()
                && rel_path
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)));
            if !plain {
                return Err(bad(format!(
                    "stdin 값은 케이스 폴더 안의 상대 경로여야 합니다: {rel:?}"
                )));
            }
            // Every part is a plain name (checked above), so joining them
            // with `/` names the same file for `open_below`, which follows
            // no link on the way or at the end.
            let parts: Vec<&str> = rel_path
                .components()
                .filter_map(|part| part.as_os_str().to_str())
                .collect();
            match fsutil::open_below(&dir, &parts.join("/")) {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                    return Err(bad(format!(
                        "stdin 파일은 링크가 아닌 일반 파일이어야 합니다(경로 중간의 폴더도 링크 불가): {rel:?}"
                    )));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Err(bad(format!("stdin 파일이 없습니다: {rel:?}")));
                }
                Err(e) => {
                    return Err(bad(format!("stdin 파일을 열지 못했습니다: {rel:?}: {e}")));
                }
            }
            Some(dir.join(rel_path))
        }
    };
    for (key, value) in &file.env {
        if key.is_empty() || key.contains(['=', '\0']) || value.contains('\0') {
            return Err(bad(format!("env 이름이나 값이 잘못됐습니다: {key:?}")));
        }
    }
    let secs = file.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
    if !(1..=MAX_TIMEOUT_SECS).contains(&secs) {
        return Err(bad(format!(
            "timeout_secs 값은 1에서 {MAX_TIMEOUT_SECS} 사이여야 합니다: {secs}"
        )));
    }
    match fs::symlink_metadata(dir.join("input")) {
        Ok(meta) if !meta.is_dir() => {
            return Err(bad("input은 폴더여야 합니다(링크 불가)".into()));
        }
        _ => {}
    }

    Ok(Case {
        name,
        dir,
        args: file.args,
        stdin,
        env: file.env,
        stderr: file.stderr,
        timeout: Duration::from_secs(secs),
    })
}

/// Fills `{src}` and `{bin}` into every word of a command template. Other
/// braces stay as written; `{bin}` stays as written when there is no build.
pub fn expand(template: &[String], src: &Path, bin: Option<&Path>) -> Vec<OsString> {
    template
        .iter()
        .map(|word| expand_word(word, src, bin))
        .collect()
}

fn expand_word(word: &str, src: &Path, bin: Option<&Path>) -> OsString {
    let mut out = OsString::new();
    let mut rest = word;
    while let Some(pos) = rest.find('{') {
        let (before, after) = rest.split_at(pos);
        out.push(before);
        if let Some(tail) = after.strip_prefix("{src}") {
            out.push(src);
            rest = tail;
        } else if let (Some(tail), Some(bin)) = (after.strip_prefix("{bin}"), bin) {
            out.push(bin);
            rest = tail;
        } else {
            out.push("{");
            rest = &after[1..];
        }
    }
    out.push(rest);
    out
}

fn is_simple_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn is_case_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Reads the TOML file `name` directly in `dir`, as [`read_toml`] does, but
/// only when it is a regular file: a `sample.toml` or `case.toml` that is a
/// link (they come with the sample) is a usage error, not a read of what
/// the link points at.
pub(crate) fn read_toml_below(dir: &Path, name: &str) -> Result<String, Error> {
    let path = dir.join(name);
    match fsutil::read_capped_below(dir, name, MAX_TOML_BYTES) {
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => Err(Error::usage(format!(
            "{name} 파일은 링크가 아닌 일반 파일이어야 합니다: {}",
            show_path(&path)
        ))),
        read => toml_text(read, &path, name),
    }
}

/// Reads a TOML file as UTF-8 text, up to 1 MiB.
pub(crate) fn read_toml(path: &Path, what: &str) -> Result<String, Error> {
    toml_text(fsutil::read_capped(path, MAX_TOML_BYTES), path, what)
}

fn toml_text(read: io::Result<Vec<u8>>, path: &Path, what: &str) -> Result<String, Error> {
    match read {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| {
            Error::usage(format!(
                "{what} 파일이 UTF-8이 아닙니다: {}",
                show_path(path)
            ))
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Error::usage(format!(
            "{what} 파일이 없습니다: {}",
            show_path(path)
        ))),
        Err(e) if e.kind() == io::ErrorKind::FileTooLarge => Err(Error::usage(format!(
            "{what} 파일이 너무 큽니다(최대 {MAX_TOML_BYTES}바이트): {}",
            show_path(path)
        ))),
        Err(e) => Err(Error::failed(format!(
            "{what} 파일을 읽지 못했습니다: {}: {e}",
            show_path(path)
        ))),
    }
}

/// Parses TOML text; a syntax or schema error names the file and the line.
pub(crate) fn parse_toml<T: DeserializeOwned>(
    path: &Path,
    text: &str,
    what: &str,
) -> Result<T, Error> {
    toml::from_str(text).map_err(|e| {
        let message = escape_controls(e.message().trim());
        let place = match e.span().and_then(|span| text.get(..span.start)) {
            Some(before) => format!("{}번째 줄: ", before.matches('\n').count() + 1),
            None => String::new(),
        };
        Error::usage(format!(
            "{what} 형식이 잘못됐습니다: {}: {place}{message}",
            show_path(path)
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    const SAMPLE_TOML: &str = "name = \"demo\"\nlang = \"python\"\ndescription = \"d\"\n\n[original]\nrun = [\"python3\", \"{src}/main.py\"]\n\n[rust]\nbin = \"demo\"\n";

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn sample_with(sample_toml: &str, cases: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("sample.toml"), sample_toml);
        for (name, toml) in cases {
            write(&dir.path().join("cases").join(name).join("case.toml"), toml);
        }
        dir
    }

    fn usage_message(result: Result<Sample, Error>) -> String {
        let err = result.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage, "{}", err.message());
        err.message().to_string()
    }

    #[test]
    fn expand_fills_src_and_bin_and_keeps_other_braces() {
        let src = Path::new("/s");
        let bin = Path::new("/b/x");
        let words = vec![
            "{src}/main.py".to_string(),
            "-o{bin}".to_string(),
            "{src}{src}".to_string(),
            "{other}".to_string(),
            "{".to_string(),
        ];
        assert_eq!(
            expand(&words, src, Some(bin)),
            ["/s/main.py", "-o/b/x", "/s/s", "{other}", "{"].map(OsString::from)
        );
        assert_eq!(
            expand(&["{bin}".to_string()], src, None),
            [OsString::from("{bin}")]
        );
    }

    #[test]
    fn load_reads_sample_and_sorted_cases_with_defaults() {
        let dir = sample_with(
            SAMPLE_TOML,
            &[
                (
                    "b-case",
                    "args = [\"x\", \"가\"]\ntimeout_secs = 3\nstderr = \"ignore\"\n",
                ),
                ("a-case", ""),
            ],
        );
        write(&dir.path().join("cases/b-case/in.txt"), "hello");
        fs::write(
            dir.path().join("cases/b-case/case.toml"),
            "args = [\"x\", \"가\"]\ntimeout_secs = 3\nstderr = \"ignore\"\nstdin = \"in.txt\"\nenv = { MODE = \"1\" }\n",
        )
        .unwrap();
        let sample = load(dir.path()).unwrap();
        assert_eq!(sample.name, "demo");
        assert_eq!(sample.lang, Lang::Python);
        assert_eq!(sample.rust_bin, "demo");
        let names: Vec<&str> = sample.cases.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["a-case", "b-case"]);
        let a = &sample.cases[0];
        assert_eq!(a.timeout, Duration::from_secs(DEFAULT_TIMEOUT_SECS));
        assert_eq!(a.stderr, StderrMode::Exact);
        assert!(a.args.is_empty() && a.stdin.is_none());
        let b = &sample.cases[1];
        assert_eq!(b.args, ["x", "가"]);
        assert_eq!(b.timeout, Duration::from_secs(3));
        assert_eq!(b.stderr, StderrMode::Ignore);
        assert!(b.stdin.as_ref().unwrap().ends_with("cases/b-case/in.txt"));
        assert_eq!(b.env.get("MODE").map(String::as_str), Some("1"));
    }

    #[test]
    fn load_reports_unknown_fields_with_the_line() {
        let toml = SAMPLE_TOML.replace(
            "description = \"d\"\n",
            "description = \"d\"\ncolour = \"red\"\n",
        );
        let dir = sample_with(&toml, &[("a", "")]);
        let message = usage_message(load(dir.path()));
        assert!(
            message.contains("sample.toml 형식이 잘못됐습니다"),
            "{message}"
        );
        assert!(message.contains("4번째 줄"), "{message}");
        assert!(message.contains("colour"), "{message}");
    }

    #[test]
    fn load_checks_values() {
        let cases: &[(&str, &str, &str)] = &[
            ("lang = \"python\"", "lang = \"rust\"", "lang 값은"),
            ("name = \"demo\"", "name = \"de mo\"", "name 값에는"),
            ("bin = \"demo\"", "bin = \"../x\"", "[rust] bin"),
            (
                "run = [\"python3\", \"{src}/main.py\"]",
                "run = []",
                "run 값이 비어",
            ),
            (
                "run = [\"python3\", \"{src}/main.py\"]",
                "run = [\"{bin}\"]",
                "{bin}",
            ),
        ];
        for (from, to, expect) in cases {
            let dir = sample_with(&SAMPLE_TOML.replace(from, to), &[("a", "")]);
            let message = usage_message(load(dir.path()));
            assert!(message.contains(expect), "{to}: {message}");
        }
    }

    #[test]
    fn load_checks_cases() {
        let cases: &[(&str, &str)] = &[
            ("timeout_secs = 0\n", "timeout_secs 값은"),
            ("timeout_secs = 601\n", "timeout_secs 값은"),
            ("stdin = \"../secret\"\n", "stdin 값은"),
            ("stdin = \"/etc/passwd\"\n", "stdin 값은"),
            ("stdin = \"missing.txt\"\n", "stdin 파일이 없습니다"),
            ("stderr = \"loose\"\n", "case.toml 형식이 잘못됐습니다"),
            ("env = { \"A=B\" = \"1\" }\n", "env 이름이나 값이"),
            ("argv = []\n", "argv"),
        ];
        for (toml, expect) in cases {
            let dir = sample_with(SAMPLE_TOML, &[("a", toml)]);
            let message = usage_message(load(dir.path()));
            assert!(message.contains(expect), "{toml}: {message}");
        }
    }

    #[test]
    fn load_refuses_a_stdin_path_through_a_link() {
        // A folder link on the way to the stdin file would feed a file
        // outside the sample to the program, and to the prompt.
        let outside = tempfile::tempdir().unwrap();
        write(&outside.path().join("secret"), "SECRET");
        for (link, target, stdin) in [
            ("d", outside.path().to_path_buf(), "d/secret"),
            ("l", outside.path().join("secret"), "l"),
        ] {
            let toml = format!("stdin = \"{stdin}\"\n");
            let dir = sample_with(SAMPLE_TOML, &[("a", &toml)]);
            std::os::unix::fs::symlink(&target, dir.path().join("cases/a").join(link)).unwrap();
            let message = usage_message(load(dir.path()));
            assert!(
                message.contains("stdin 파일은 링크가 아닌 일반 파일이어야 합니다"),
                "{stdin}: {message}"
            );
        }
        // The same file in a real folder of the case is fine.
        let dir = sample_with(SAMPLE_TOML, &[("a", "stdin = \"d/in.txt\"\n")]);
        write(&dir.path().join("cases/a/d/in.txt"), "hello");
        let sample = load(dir.path()).unwrap();
        assert_eq!(
            sample.cases[0].stdin_rel().unwrap().as_deref(),
            Some("d/in.txt")
        );
    }

    #[test]
    fn load_refuses_missing_parts() {
        let missing = Path::new("/nonexistent/rustport-sample");
        assert!(usage_message(load(missing)).contains("샘플 폴더가 없습니다"));

        let no_cases = sample_with(SAMPLE_TOML, &[]);
        assert!(usage_message(load(no_cases.path())).contains("케이스 폴더가 없습니다"));

        let empty_cases = sample_with(SAMPLE_TOML, &[]);
        fs::create_dir(empty_cases.path().join("cases")).unwrap();
        assert!(usage_message(load(empty_cases.path())).contains("케이스가 하나도 없습니다"));

        let bad_name = sample_with(SAMPLE_TOML, &[("bad name", "")]);
        assert!(usage_message(load(bad_name.path())).contains("케이스 이름에는"));

        let no_case_toml = sample_with(SAMPLE_TOML, &[]);
        fs::create_dir_all(no_case_toml.path().join("cases/a")).unwrap();
        assert!(usage_message(load(no_case_toml.path())).contains("case.toml 파일이 없습니다"));
    }

    /// A linked src would widen the original's sandbox to the link's
    /// target (record, compare and the timing runs read `{src}`).
    #[test]
    fn load_refuses_a_linked_src_folder() {
        let dir = sample_with(SAMPLE_TOML, &[("a", "")]);
        let elsewhere = tempfile::tempdir().unwrap();
        write(&elsewhere.path().join("main.py"), "print(1)\n");
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("src")).unwrap();
        let message = usage_message(load(dir.path()));
        assert!(message.contains("src 폴더가 링크입니다"), "{message}");

        // A real src folder loads, and so does a sample without one.
        fs::remove_file(dir.path().join("src")).unwrap();
        assert_eq!(load(dir.path()).unwrap().cases.len(), 1);
        write(&dir.path().join("src/main.py"), "print(1)\n");
        assert_eq!(load(dir.path()).unwrap().cases.len(), 1);
    }

    /// A stdin file that is there but cannot be opened is reported as
    /// that, with the cause, not as missing.
    #[test]
    fn load_tells_an_unopenable_stdin_file_from_a_missing_one() {
        let dir = sample_with(SAMPLE_TOML, &[("a", "stdin = \"in.sock\"\n")]);
        let message = usage_message(load(dir.path()));
        assert!(message.contains("stdin 파일이 없습니다"), "{message}");
        // Opening a socket file fails for every user, root included.
        let _socket =
            std::os::unix::net::UnixListener::bind(dir.path().join("cases/a/in.sock")).unwrap();
        let message = usage_message(load(dir.path()));
        assert!(
            message.contains("stdin 파일을 열지 못했습니다"),
            "{message}"
        );
    }

    /// What comes with a sample is read where it is: a `sample.toml`,
    /// `case.toml`, `cases` or `input` that is a link is a usage error, not
    /// a read of what the link points at.
    #[test]
    fn load_refuses_linked_manifests_and_folders() {
        let elsewhere = tempfile::tempdir().unwrap();
        let out = elsewhere.path();
        write(&out.join("in/secret.txt"), "SECRET");

        let dir = sample_with(SAMPLE_TOML, &[("a", "")]);
        fs::rename(dir.path().join("sample.toml"), out.join("sample.toml")).unwrap();
        std::os::unix::fs::symlink(out.join("sample.toml"), dir.path().join("sample.toml"))
            .unwrap();
        let message = usage_message(load(dir.path()));
        assert!(message.contains("sample.toml"), "{message}");
        assert!(message.contains("링크"), "{message}");

        let dir = sample_with(SAMPLE_TOML, &[("a", "")]);
        let case_toml = dir.path().join("cases/a/case.toml");
        fs::rename(&case_toml, out.join("case.toml")).unwrap();
        std::os::unix::fs::symlink(out.join("case.toml"), &case_toml).unwrap();
        let message = usage_message(load(dir.path()));
        assert!(message.contains("case.toml"), "{message}");
        assert!(message.contains("링크"), "{message}");

        let dir = sample_with(SAMPLE_TOML, &[("a", "")]);
        fs::rename(dir.path().join("cases"), out.join("cases")).unwrap();
        std::os::unix::fs::symlink(out.join("cases"), dir.path().join("cases")).unwrap();
        let message = usage_message(load(dir.path()));
        assert!(message.contains("cases 폴더가 링크입니다"), "{message}");

        let dir = sample_with(SAMPLE_TOML, &[("a", "")]);
        std::os::unix::fs::symlink(out.join("in"), dir.path().join("cases/a/input")).unwrap();
        let message = usage_message(load(dir.path()));
        assert!(message.contains("input은 폴더여야 합니다"), "{message}");

        // A real input folder loads, and is the one a run copies.
        fs::remove_file(dir.path().join("cases/a/input")).unwrap();
        write(&dir.path().join("cases/a/input/in.txt"), "in");
        let sample = load(dir.path()).unwrap();
        assert_eq!(
            sample.cases[0].real_input_dir().unwrap(),
            Some(sample.cases[0].input_dir())
        );
        // Swapped for a link after the load: an error at the next use.
        fs::rename(sample.cases[0].input_dir(), out.join("moved")).unwrap();
        std::os::unix::fs::symlink(out.join("in"), sample.cases[0].input_dir()).unwrap();
        let err = sample.cases[0].real_input_dir().unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{err}");
        fs::remove_file(sample.cases[0].input_dir()).unwrap();
        assert_eq!(sample.cases[0].real_input_dir().unwrap(), None);
    }

    #[test]
    fn load_refuses_linked_case_folders() {
        let dir = sample_with(SAMPLE_TOML, &[("a", ""), ("b", "")]);
        let elsewhere = tempfile::tempdir().unwrap();
        write(&elsewhere.path().join("c/case.toml"), "");
        std::os::unix::fs::symlink(elsewhere.path().join("c"), dir.path().join("cases/c")).unwrap();
        let message = usage_message(load(dir.path()));
        assert!(message.contains("링크를 둘 수 없습니다"), "{message}");
        assert!(message.contains("cases/c"), "{message}");

        // Plain files under cases/ are still not cases.
        fs::remove_file(dir.path().join("cases/c")).unwrap();
        write(&dir.path().join("cases/README"), "notes");
        assert_eq!(load(dir.path()).unwrap().cases.len(), 2);
    }
}
