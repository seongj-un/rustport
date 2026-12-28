//! What one run produced ([`Observed`]), its stored form under `expected/`,
//! and the comparison of two results.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::PathBuf;

use crate::error::Error;
use crate::exec::MAX_OUTPUT_BYTES;
use crate::fsutil::{self, TREE_LIMITS};
use crate::sample::{Case, StderrMode};
use crate::text::{escape_controls, excerpt, show_path};

/// Characters of a line shown in a report.
const EXCERPT_CHARS: usize = 200;

/// Everything a case run is judged on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Observed {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// `0`, `2`, ... or `signal 9` when a signal ended the program.
    pub exit: String,
    /// Files the run created or changed in its work folder, by
    /// `/`-separated relative path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// Input files the run removed.
    pub deleted: BTreeSet<String>,
    /// The permission bits (umask 0o022 applied) of what the run made or
    /// changed (issue #71): every file of `files`, every folder it made in
    /// the work folder (`out/`), and what it left in `HOME` and `TMPDIR`
    /// (`/HOME/..`, `/TMPDIR/..`). `None` for an `expected/` recorded
    /// before modes were (no `modes.json`): then they are not compared.
    pub modes: Option<BTreeMap<String, u32>>,
}

/// Which part of a result differs. The names are the JSON `field` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Stdout,
    Stderr,
    ExitCode,
    File,
}

impl Field {
    pub fn as_str(self) -> &'static str {
        match self {
            Field::Stdout => "stdout",
            Field::Stderr => "stderr",
            Field::ExitCode => "exit_code",
            Field::File => "file",
        }
    }
}

/// How a file differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileProblem {
    /// Only the expected side created or changed it.
    Missing,
    /// Only the actual side created or changed it.
    Unexpected,
    /// Both sides wrote it with different contents.
    Differs,
    /// The expected side removed it, the actual side kept it.
    NotDeleted,
    /// The actual side removed it, the expected side kept it.
    WronglyDeleted,
    /// Both sides made or changed it with different permission bits (or
    /// only one side changed its bits).
    Mode,
}

impl FileProblem {
    /// The JSON `kind` value.
    pub fn as_str(self) -> &'static str {
        match self {
            FileProblem::Missing => "missing",
            FileProblem::Unexpected => "unexpected",
            FileProblem::Differs => "content",
            FileProblem::NotDeleted => "not_deleted",
            FileProblem::WronglyDeleted => "wrongly_deleted",
            FileProblem::Mode => "mode",
        }
    }
}

/// Permission bits as a report shows them (`0644`).
pub fn show_mode(mode: u32) -> String {
    format!("{mode:04o}")
}

/// One difference between two results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    pub field: Field,
    /// For [`Field::File`]: the relative path.
    pub path: Option<String>,
    /// 1-based number of the first differing line (stdout, stderr, file contents).
    pub first_diff_line: Option<usize>,
    /// For [`Field::File`]: how the file differs.
    pub problem: Option<FileProblem>,
    /// The first differing line (or the exit code) on the expected side, ready
    /// to show; `None` when that side has no such line.
    pub expected: Option<String>,
    pub actual: Option<String>,
}

/// Compares `actual` against `expected`: stdout, stderr (unless ignored), exit
/// code, then files created, changed or removed, sorted by path.
pub fn compare(expected: &Observed, actual: &Observed, stderr: StderrMode) -> Vec<Mismatch> {
    let mut out = Vec::new();
    if let Some(m) = text_mismatch(Field::Stdout, None, &expected.stdout, &actual.stdout) {
        out.push(m);
    }
    if stderr == StderrMode::Exact
        && let Some(m) = text_mismatch(Field::Stderr, None, &expected.stderr, &actual.stderr)
    {
        out.push(m);
    }
    if expected.exit != actual.exit {
        out.push(Mismatch {
            field: Field::ExitCode,
            path: None,
            first_diff_line: None,
            problem: None,
            expected: Some(expected.exit.clone()),
            actual: Some(actual.exit.clone()),
        });
    }
    let paths: BTreeSet<&String> = expected
        .files
        .keys()
        .chain(actual.files.keys())
        .chain(&expected.deleted)
        .chain(&actual.deleted)
        .collect();
    for path in paths {
        let problem = match (expected.files.get(path), actual.files.get(path)) {
            (Some(want), Some(got)) => {
                if let Some(m) = text_mismatch(Field::File, Some(path), want, got) {
                    out.push(m);
                }
                continue;
            }
            (Some(_), None) => FileProblem::Missing,
            (None, Some(_)) => FileProblem::Unexpected,
            (None, None) => match (
                expected.deleted.contains(path),
                actual.deleted.contains(path),
            ) {
                (true, false) => FileProblem::NotDeleted,
                (false, true) => FileProblem::WronglyDeleted,
                _ => continue,
            },
        };
        out.push(Mismatch {
            field: Field::File,
            path: Some(path.clone()),
            first_diff_line: None,
            problem: Some(problem),
            expected: None,
            actual: None,
        });
    }
    if let (Some(want), Some(got)) = (&expected.modes, &actual.modes) {
        out.extend(mode_mismatches(expected, actual, want, got));
    }
    out
}

/// Issue #71: what differs in the permission bits of what the two runs
/// made, and in the folders they made in the work folder and what they
/// left in `HOME` and `TMPDIR` (files of the work folder that only one
/// side made are already reported as missing or unexpected).
fn mode_mismatches(
    expected: &Observed,
    actual: &Observed,
    want: &BTreeMap<String, u32>,
    got: &BTreeMap<String, u32>,
) -> Vec<Mismatch> {
    let mut out = Vec::new();
    let paths: BTreeSet<&String> = want.keys().chain(got.keys()).collect();
    for path in paths {
        let (a, b) = (want.get(path), got.get(path));
        if a == b {
            continue;
        }
        if expected.files.contains_key(path) != actual.files.contains_key(path) {
            continue;
        }
        // A file of the work folder listed on one side only exists on both
        // (an input, or a file both wrote): its bits changed on one side.
        let work_file = !path.ends_with('/') && !path.starts_with('/');
        let problem = match (a, b) {
            (Some(_), Some(_)) => FileProblem::Mode,
            _ if work_file => FileProblem::Mode,
            (Some(_), None) => FileProblem::Missing,
            (None, Some(_)) => FileProblem::Unexpected,
            (None, None) => continue,
        };
        out.push(Mismatch {
            field: Field::File,
            path: Some(path.clone()),
            first_diff_line: None,
            problem: Some(problem),
            expected: a.map(|m| show_mode(*m)),
            actual: b.map(|m| show_mode(*m)),
        });
    }
    out
}

fn text_mismatch(
    field: Field,
    path: Option<&String>,
    expected: &[u8],
    actual: &[u8],
) -> Option<Mismatch> {
    let (line, want, got) = first_diff_line(expected, actual)?;
    Some(Mismatch {
        field,
        path: path.cloned(),
        first_diff_line: Some(line),
        problem: path.map(|_| FileProblem::Differs),
        expected: want.map(|l| excerpt(l, EXCERPT_CHARS)),
        actual: got.map(|l| excerpt(l, EXCERPT_CHARS)),
    })
}

type LineDiff<'a> = (usize, Option<&'a [u8]>, Option<&'a [u8]>);

/// The 1-based number of the first line that differs, with that line from
/// each side (`None` where a side has fewer lines). Lines keep their `\n`, so
/// a missing final newline is a difference on the last line.
pub fn first_diff_line<'a>(expected: &'a [u8], actual: &'a [u8]) -> Option<LineDiff<'a>> {
    if expected == actual {
        return None;
    }
    let mut want = expected.split_inclusive(|&b| b == b'\n');
    let mut got = actual.split_inclusive(|&b| b == b'\n');
    let mut line = 1;
    loop {
        match (want.next(), got.next()) {
            (None, None) => return None,
            (a, b) if a != b => return Some((line, a, b)),
            _ => line += 1,
        }
    }
}

/// Why stored expected results could not be used.
#[derive(Debug)]
pub enum ExpectedError {
    Missing(PathBuf),
    Invalid(String),
}

impl fmt::Display for ExpectedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExpectedError::Missing(dir) => write!(
                f,
                "기대 결과가 없습니다. rustport record로 먼저 기록하세요: {}",
                show_path(dir)
            ),
            ExpectedError::Invalid(message) => write!(f, "기대 결과를 읽지 못했습니다: {message}"),
        }
    }
}

impl std::error::Error for ExpectedError {}

/// Reads `expected/` of a case: `stdout`, `stderr`, `exit_code`, `files/`
/// (optional) and `deleted` (optional, one path per line).
pub fn read_expected(case: &Case) -> Result<Observed, ExpectedError> {
    let dir = case.expected_dir();
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(ExpectedError::Invalid(format!(
                "폴더가 아닙니다: {}",
                show_path(&dir)
            )));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(ExpectedError::Missing(dir)),
        Err(e) => return Err(ExpectedError::Invalid(format!("{}: {e}", show_path(&dir)))),
    }
    let read = |name: &str| {
        read_expected_file(case, name)
            .map_err(|e| ExpectedError::Invalid(format!("{}: {e}", show_path(&dir.join(name)))))
    };
    let stdout = read("stdout")?;
    let stderr = read("stderr")?;
    let exit = String::from_utf8(read("exit_code")?)
        .ok()
        .and_then(|text| text.strip_suffix('\n').map(str::to_string))
        .filter(|text| is_exit_text(text))
        .ok_or_else(|| {
            ExpectedError::Invalid(format!(
                "exit_code 형식이 잘못됐습니다: {}",
                show_path(&dir.join("exit_code"))
            ))
        })?;
    let files_dir = dir.join("files");
    let files = if fs::symlink_metadata(&files_dir).is_ok_and(|m| m.is_dir()) {
        fsutil::read_tree(&files_dir, TREE_LIMITS)
            .map_err(|e| ExpectedError::Invalid(format!("{}: {e}", show_path(&files_dir))))?
    } else {
        BTreeMap::new()
    };
    let deleted_path = dir.join("deleted");
    let deleted = match read_expected_file(case, "deleted") {
        Ok(bytes) => String::from_utf8(bytes)
            .map_err(|_| {
                ExpectedError::Invalid(format!("UTF-8이 아닙니다: {}", show_path(&deleted_path)))
            })?
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeSet::new(),
        Err(e) => {
            return Err(ExpectedError::Invalid(format!(
                "{}: {e}",
                show_path(&deleted_path)
            )));
        }
    };
    let modes = read_modes(case, MODES_FILE)?;
    Ok(Observed {
        stdout,
        stderr,
        exit,
        files,
        deleted,
        modes,
    })
}

/// One file directly in a case's `expected/`, read from the case folder
/// down without following a link: `expected/` comes with the sample, and a
/// `stdout` there that is a link to a file outside it would be quoted in
/// the report and in the prompt.
fn read_expected_file(case: &Case, name: &str) -> io::Result<Vec<u8>> {
    fsutil::read_capped_below(
        &case.dir,
        &format!("expected/{name}"),
        MAX_OUTPUT_BYTES as u64,
    )
}

/// The file of `expected/` that holds [`Observed::modes`]: a JSON object
/// from path to permission bits in octal (`{"out.txt": "0644"}`).
pub const MODES_FILE: &str = "modes.json";

/// The file of `expected/` that holds the permission bits the original
/// asked for (review of PR #74): what each case makes when run once more
/// with umask 0, in [`MODES_FILE`]'s form. Only the caps' safety net reads
/// it (`convert`); compare and `record --check` compare [`MODES_FILE`],
/// made under the case umask, and `record --check` this one too.
pub const REQUESTED_MODES_FILE: &str = "requested_modes.json";

/// A case's [`REQUESTED_MODES_FILE`], `None` when there is none (recorded
/// before it was).
pub fn read_requested_modes(case: &Case) -> Result<Option<BTreeMap<String, u32>>, ExpectedError> {
    read_modes(case, REQUESTED_MODES_FILE)
}

/// Modes as [`MODES_FILE`] holds them: pretty JSON, octal strings.
fn modes_text(modes: &BTreeMap<String, u32>) -> String {
    let shown: BTreeMap<&String, String> = modes
        .iter()
        .map(|(path, mode)| (path, show_mode(*mode)))
        .collect();
    let mut text = serde_json::to_string_pretty(&shown).unwrap_or_default();
    text.push('\n');
    text
}

/// [`MODES_FILE`], `None` when there is none (recorded before modes were).
fn read_modes(case: &Case, name: &str) -> Result<Option<BTreeMap<String, u32>>, ExpectedError> {
    let path = case.expected_dir().join(name);
    let invalid = |why: &dyn fmt::Display| {
        let why = escape_controls(&why.to_string());
        ExpectedError::Invalid(format!("{}: {why}", show_path(&path)))
    };
    let bytes = match read_expected_file(case, name) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(invalid(&e)),
    };
    let raw: BTreeMap<String, String> = serde_json::from_slice(&bytes).map_err(|e| invalid(&e))?;
    let mut modes = BTreeMap::new();
    for (key, text) in raw {
        let mode = (text.len() == 4)
            .then(|| u32::from_str_radix(&text, 8).ok())
            .flatten()
            .ok_or_else(|| invalid(&format!("권한은 0644처럼 8진수 네 자리로 씁니다: {key}")))?;
        modes.insert(key, mode);
    }
    Ok(Some(modes))
}

fn is_exit_text(text: &str) -> bool {
    text.parse::<i32>().is_ok()
        || text
            .strip_prefix("signal ")
            .is_some_and(|n| n.parse::<i32>().is_ok())
}

/// Replaces `expected/` of a case with `observed`, and `requested` (the
/// bits the original asked for) as [`REQUESTED_MODES_FILE`]. The new
/// folder is written next to it first and moved into place at the end.
pub fn write_expected(
    case: &Case,
    observed: &Observed,
    requested: Option<&BTreeMap<String, u32>>,
) -> Result<(), Error> {
    let target = case.expected_dir();
    let fail = |e: &dyn fmt::Display| {
        Error::failed(format!(
            "기대 결과를 쓰지 못했습니다: {}: {e}",
            show_path(&target)
        ))
    };
    let staging = tempfile::Builder::new()
        .prefix(".expected-")
        .tempdir_in(&case.dir)
        .map_err(|e| fail(&e))?;
    let root = staging.path();
    fs::write(root.join("stdout"), &observed.stdout).map_err(|e| fail(&e))?;
    fs::write(root.join("stderr"), &observed.stderr).map_err(|e| fail(&e))?;
    fs::write(root.join("exit_code"), format!("{}\n", observed.exit)).map_err(|e| fail(&e))?;
    for (path, content) in &observed.files {
        let file = root.join("files").join(path);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).map_err(|e| fail(&e))?;
        }
        fs::write(&file, content).map_err(|e| fail(&e))?;
    }
    if !observed.deleted.is_empty() {
        let mut list = String::new();
        for path in &observed.deleted {
            list.push_str(path);
            list.push('\n');
        }
        fs::write(root.join("deleted"), list).map_err(|e| fail(&e))?;
    }
    for (file, modes) in [
        (MODES_FILE, observed.modes.as_ref()),
        (REQUESTED_MODES_FILE, requested),
    ] {
        let Some(modes) = modes else {
            continue;
        };
        fs::write(root.join(file), modes_text(modes)).map_err(|e| fail(&e))?;
    }
    match fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(&target).map_err(|e| fail(&e))?,
        Ok(_) => fs::remove_file(&target).map_err(|e| fail(&e))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(fail(&e)),
    }
    let staged = staging.keep();
    fs::rename(&staged, &target).map_err(|e| fail(&e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn observed(stdout: &str, exit: &str) -> Observed {
        Observed {
            stdout: stdout.as_bytes().to_vec(),
            stderr: b"warn\n".to_vec(),
            exit: exit.to_string(),
            ..Observed::default()
        }
    }

    #[test]
    fn first_diff_line_counts_lines_with_their_endings() {
        assert_eq!(first_diff_line(b"a\nb\n", b"a\nb\n"), None);
        assert_eq!(
            first_diff_line(b"a\nb\nc\n", b"a\nx\nc\n"),
            Some((2, Some(&b"b\n"[..]), Some(&b"x\n"[..])))
        );
        assert_eq!(
            first_diff_line(b"a\nb\n", b"a\n"),
            Some((2, Some(&b"b\n"[..]), None))
        );
        assert_eq!(
            first_diff_line(b"a\n", b"a"),
            Some((1, Some(&b"a\n"[..]), Some(&b"a"[..])))
        );
        assert_eq!(first_diff_line(b"", b"x"), Some((1, None, Some(&b"x"[..]))));
    }

    #[test]
    fn compare_reports_fields_in_order() {
        let want = observed("one\ntwo\n", "0");
        let mut got = observed("one\n2\n", "1");
        got.stderr = b"other\n".to_vec();
        let found = compare(&want, &got, StderrMode::Exact);
        let fields: Vec<&str> = found.iter().map(|m| m.field.as_str()).collect();
        assert_eq!(fields, ["stdout", "stderr", "exit_code"]);
        assert_eq!(found[0].first_diff_line, Some(2));
        assert_eq!(found[0].expected.as_deref(), Some("\"two\""));
        assert_eq!(found[0].actual.as_deref(), Some("\"2\""));
        assert_eq!(found[2].expected.as_deref(), Some("0"));

        let ignored = compare(&want, &got, StderrMode::Ignore);
        let fields: Vec<&str> = ignored.iter().map(|m| m.field.as_str()).collect();
        assert_eq!(fields, ["stdout", "exit_code"]);
        assert!(compare(&want, &want, StderrMode::Exact).is_empty());
    }

    #[test]
    fn compare_reports_each_file_problem() {
        let mut want = observed("", "0");
        want.files.insert("same.txt".into(), b"s\n".to_vec());
        want.files.insert("diff.txt".into(), b"a\nb\n".to_vec());
        want.files.insert("missing.txt".into(), b"m\n".to_vec());
        want.deleted.insert("gone.txt".into());
        let mut got = observed("", "0");
        got.files.insert("same.txt".into(), b"s\n".to_vec());
        got.files.insert("diff.txt".into(), b"a\nc\n".to_vec());
        got.files.insert("extra.txt".into(), b"e\n".to_vec());
        got.deleted.insert("kept.txt".into());
        let found = compare(&want, &got, StderrMode::Exact);
        let summary: Vec<(&str, Option<FileProblem>, Option<usize>)> = found
            .iter()
            .map(|m| (m.path.as_deref().unwrap(), m.problem, m.first_diff_line))
            .collect();
        assert_eq!(
            summary,
            [
                ("diff.txt", Some(FileProblem::Differs), Some(2)),
                ("extra.txt", Some(FileProblem::Unexpected), None),
                ("gone.txt", Some(FileProblem::NotDeleted), None),
                ("kept.txt", Some(FileProblem::WronglyDeleted), None),
                ("missing.txt", Some(FileProblem::Missing), None),
            ]
        );
        assert!(found.iter().all(|m| m.field == Field::File));
    }

    /// Issue #71: a file made with other permission bits, a folder made on
    /// one side only, a file left in `TMPDIR`, an input whose bits only one
    /// side changed; a file only one side made is reported once, as
    /// unexpected. Without modes on the expected side nothing is compared.
    #[test]
    fn compare_reports_permission_bits_and_folders() {
        let mut want = observed("", "0");
        let mut got = observed("", "0");
        for side in [&mut want, &mut got] {
            side.files.insert("out.txt".into(), b"o\n".to_vec());
        }
        got.files.insert("extra.txt".into(), b"e\n".to_vec());
        want.modes = Some(BTreeMap::from([
            ("out.txt".into(), 0o600),
            ("out/".into(), 0o700),
            ("in.txt".into(), 0o600),
            ("same/".into(), 0o755),
        ]));
        got.modes = Some(BTreeMap::from([
            ("out.txt".into(), 0o644),
            ("extra.txt".into(), 0o644),
            ("/TMPDIR/spill".into(), 0o644),
            ("same/".into(), 0o755),
        ]));
        let found = compare(&want, &got, StderrMode::Exact);
        type Row<'a> = (
            &'a str,
            Option<FileProblem>,
            Option<&'a str>,
            Option<&'a str>,
        );
        let summary: Vec<Row<'_>> = found
            .iter()
            .map(|m| {
                (
                    m.path.as_deref().unwrap(),
                    m.problem,
                    m.expected.as_deref(),
                    m.actual.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("extra.txt", Some(FileProblem::Unexpected), None, None),
                (
                    "/TMPDIR/spill",
                    Some(FileProblem::Unexpected),
                    None,
                    Some("0644")
                ),
                ("in.txt", Some(FileProblem::Mode), Some("0600"), None),
                (
                    "out.txt",
                    Some(FileProblem::Mode),
                    Some("0600"),
                    Some("0644")
                ),
                ("out/", Some(FileProblem::Missing), Some("0700"), None),
            ]
        );
        want.modes = None;
        let found = compare(&want, &got, StderrMode::Exact);
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn expected_round_trips_through_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let case = Case {
            name: "c".into(),
            dir: dir.path().to_path_buf(),
            args: vec![],
            stdin: None,
            env: BTreeMap::new(),
            stderr: StderrMode::Exact,
            timeout: Duration::from_secs(1),
        };
        assert!(matches!(
            read_expected(&case),
            Err(ExpectedError::Missing(_))
        ));

        let mut value = observed("가나\n", "signal 9");
        value.files.insert("out/결과.json".into(), b"{}\n".to_vec());
        value.deleted.insert("a.txt".into());
        value.deleted.insert("b/c.txt".into());
        value.modes = Some(BTreeMap::from([
            ("out/".into(), 0o755),
            ("out/결과.json".into(), 0o600),
            ("/HOME/.cache/".into(), 0o700),
        ]));
        let requested = BTreeMap::from([("out/".into(), 0o775), ("out/결과.json".into(), 0o664)]);
        write_expected(&case, &value, Some(&requested)).unwrap();
        assert_eq!(read_expected(&case).unwrap(), value);
        assert_eq!(read_requested_modes(&case).unwrap(), Some(requested));
        assert_eq!(
            fs::read_to_string(dir.path().join("expected/requested_modes.json")).unwrap(),
            "{\n  \"out/\": \"0775\",\n  \"out/결과.json\": \"0664\"\n}\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("expected/deleted")).unwrap(),
            "a.txt\nb/c.txt\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("expected/modes.json")).unwrap(),
            "{\n  \"/HOME/.cache/\": \"0700\",\n  \"out/\": \"0755\",\n  \"out/결과.json\": \"0600\"\n}\n"
        );

        // Writing again replaces the folder: no stale files or `deleted` list remain.
        let plain = observed("x\n", "0");
        write_expected(&case, &plain, None).unwrap();
        assert_eq!(read_expected(&case).unwrap(), plain);
        assert!(!dir.path().join("expected/files").exists());
        assert_eq!(read_requested_modes(&case).unwrap(), None);
        // An `expected/` from before modes were recorded reads as none.
        assert!(!dir.path().join("expected/modes.json").exists());
        assert_eq!(read_expected(&case).unwrap().modes, None);
        for bad in ["{\"a\": \"644\"}", "{\"a\": \"0648\"}", "{\"a\": 420}"] {
            fs::write(dir.path().join("expected/modes.json"), bad).unwrap();
            assert!(
                matches!(read_expected(&case), Err(ExpectedError::Invalid(_))),
                "{bad}"
            );
        }
        fs::remove_file(dir.path().join("expected/modes.json")).unwrap();
        // Issue #206: the path a wrong value has comes with the sample.
        let requested = dir.path().join("expected").join(REQUESTED_MODES_FILE);
        fs::write(&requested, "{\"a\\nb\\u001b[2J\\u202ec\": \"644\"}").unwrap();
        let message = read_requested_modes(&case).unwrap_err().to_string();
        assert!(
            message.ends_with("8진수 네 자리로 씁니다: a\\nb\\u{1b}[2J\\u{202e}c"),
            "{message:?}"
        );
        fs::remove_file(&requested).unwrap();
        // A file of `expected/` that is a link is not followed: its target
        // would end up in the report and in the prompt.
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret"), "SECRET\n").unwrap();
        for name in [
            "stdout",
            "stderr",
            "exit_code",
            "deleted",
            MODES_FILE,
            REQUESTED_MODES_FILE,
        ] {
            let path = dir.path().join("expected").join(name);
            let kept = fs::read(&path).ok();
            let _ = fs::remove_file(&path);
            std::os::unix::fs::symlink(outside.path().join("secret"), &path).unwrap();
            let message = match (name, read_expected(&case), read_requested_modes(&case)) {
                (REQUESTED_MODES_FILE, _, Err(ExpectedError::Invalid(message)))
                | (_, Err(ExpectedError::Invalid(message)), _) => message,
                (_, expected, requested) => {
                    panic!("{name}: a link was read: {expected:?} {requested:?}")
                }
            };
            assert!(message.contains("link: "), "{name}: {message}");
            assert!(!message.contains("SECRET"), "{name}: {message}");
            fs::remove_file(&path).unwrap();
            if let Some(bytes) = kept {
                fs::write(&path, bytes).unwrap();
            }
        }
        assert_eq!(read_expected(&case).unwrap(), plain);
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, ["expected"]);

        fs::write(dir.path().join("expected/exit_code"), "zero\n").unwrap();
        assert!(matches!(
            read_expected(&case),
            Err(ExpectedError::Invalid(_))
        ));
    }
}
