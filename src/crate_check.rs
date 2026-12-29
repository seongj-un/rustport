//! Checks a Rust crate before rustport builds it (`docs/sandbox.md`): no code
//! that runs at build time, no settings that change how cargo builds, no
//! sources from outside `src/`, and dependencies from the allowlist only.
//!
//! The manifest is read as TOML, not line by line, so renamed dependencies
//! (`package = "..."`) and table forms (`[dependencies.x]`) are judged by
//! the real crate name. Sources are read as Rust tokens, so comments and
//! strings never count.

use std::path::{Component, Path};

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use toml::{Table, Value};

use crate::fsutil::{self, TREE_LIMITS};
use crate::skeleton::{
    RUNTIME_C, RUNTIME_C_PATH, RUNTIME_GO, RUNTIME_JS, RUNTIME_JS_PATH, RUNTIME_JVM, RUNTIME_PY,
};

/// Crates a checked crate may depend on (from crates.io).
pub const ALLOWED_CRATES: &[&str] = &["clap", "serde", "serde_json", "regex", "indexmap"];

/// What a crate may name after `process::`: ending itself with an exit code.
/// Starting other programs (`Command`, `Stdio`, `Child`, `CommandExt`) is
/// refused.
pub const ALLOWED_PROCESS_ITEMS: &[&str] = &["ExitCode", "exit", "abort", "Termination"];

/// Names a partial core ([`Origin::PartialCore`]) may not use outside its
/// runtime files as a path segment (`std::env`, `io::stdout`,
/// `js::console_log`, `py::sys::exit`), in a `use` item or as a method
/// called (`.exists()`, `.metadata()`): the environment, the standard
/// streams, what a path tells of the file system (`Path`'s queries, issue
/// #99: whether `calls.json` is there tells a function comparison apart),
/// and, by the core's runtime ([`CoreRuntime::refused_names`]), every
/// runtime function that reaches the process, the environment, the
/// standard streams or files (issue #99). A field (`.stdout`), a local or a
/// bare call of the core's own function is not refused. `std::process` is
/// refused whole, and so is every name starting with `rt_` (the runtimes'
/// file writers, issue #19). The test `a_partial_core_reaches_no_runtime_io`
/// finds those runtime functions in each runtime's sources and fails when
/// one is missing from its list.
pub const PARTIAL_REFUSED_STD: &[&str] = &[
    "env",
    "stdout",
    "stderr",
    "stdin",
    // `Path`'s file system queries.
    "exists",
    "try_exists",
    "is_file",
    "is_dir",
    "is_symlink",
    "metadata",
    "symlink_metadata",
    "read_dir",
    "read_link",
    "canonicalize",
];

/// The TS runtime's functions a partial core may not name (`src/js.rs`, its
/// process section; see [`PARTIAL_REFUSED_STD`]).
pub const PARTIAL_REFUSED_JS: &[&str] = &[
    "argv",
    "stdout_write",
    "stderr_write",
    "console_log",
    "console_error",
    "set_exit_code",
    "exit_code",
    "exit",
    "read_file_utf8",
    "read_stdin_utf8",
    "cwd",
    "homedir",
    "path_resolve",
    "path_relative",
];

/// The Python runtime's (`src/py.rs`: output, `sys`, files;
/// `src/py/argparse.rs`; see [`PARTIAL_REFUSED_STD`]).
pub const PARTIAL_REFUSED_PY: &[&str] = &[
    "print_to",
    "print",
    "eprint",
    "input",
    "sys",
    "open",
    "read_text",
    "argparse",
];

/// The C runtime's (`src/c.rs`: arguments, streams and files; see
/// [`PARTIAL_REFUSED_STD`]), for the C partial conversion (stage 5A-c).
pub const PARTIAL_REFUSED_C: &[&str] = &[
    "args",
    "fopen",
    "fread",
    "fgets",
    "getc",
    "getchar",
    "printf",
    "fprintf",
    "puts",
    "fputs",
    "fputc",
    "putchar",
    "fwrite",
    "fflush",
    "fflush_all",
    "fclose",
    "perror",
    "exit",
];

/// The Go runtime's (`src/go/os.rs`, `fmt`'s printing, `flag`, which reads
/// the arguments; see [`PARTIAL_REFUSED_STD`]).
pub const PARTIAL_REFUSED_GO: &[&str] = &[
    "args",
    "getenv",
    "lookup_env",
    "open",
    "read_file",
    "exit",
    "print",
    "printf",
    "println",
    "flag",
];

/// The runtime of a crate's language: the only runtime files it may hold
/// (issue #99: the C runtime in a TS core read the function comparison's
/// input; issue #101: the same for a whole conversion), and the runtime
/// functions a partial core planned with it may not name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreRuntime {
    /// TypeScript: `src/js.rs`.
    Js,
    /// Python: `src/py.rs` and `src/py/`.
    Py,
    /// C: `src/c.rs`.
    C,
    /// Go: `src/go.rs` and `src/go/`.
    Go,
    /// Java and Kotlin: `src/jvm.rs` and `src/jvm/`. For whole conversions
    /// alone: there is no partial conversion of them and so no list of what
    /// a core may not name, and [`check`] refuses a core planned with it.
    Jvm,
}

impl CoreRuntime {
    /// Its runtime files as rustport writes them, (path, text): what
    /// [`crate::skeleton::Skeleton::render`] puts in a converted crate.
    pub fn files(self) -> Vec<(&'static str, &'static str)> {
        match self {
            CoreRuntime::Js => vec![(RUNTIME_JS_PATH, RUNTIME_JS)],
            CoreRuntime::C => vec![(RUNTIME_C_PATH, RUNTIME_C)],
            CoreRuntime::Py => RUNTIME_PY.to_vec(),
            CoreRuntime::Go => RUNTIME_GO.to_vec(),
            CoreRuntime::Jvm => RUNTIME_JVM.to_vec(),
        }
    }

    /// Whether `rel` is one of its runtime files.
    fn owns(self, rel: &str) -> bool {
        match self {
            CoreRuntime::Js => rel == RUNTIME_JS_PATH,
            CoreRuntime::C => rel == RUNTIME_C_PATH,
            CoreRuntime::Py => RUNTIME_PY.iter().any(|(path, _)| *path == rel),
            CoreRuntime::Go => RUNTIME_GO.iter().any(|(path, _)| *path == rel),
            CoreRuntime::Jvm => RUNTIME_JVM.iter().any(|(path, _)| *path == rel),
        }
    }

    /// Its functions a core may not name, beside [`PARTIAL_REFUSED_STD`].
    pub fn refused_names(self) -> &'static [&'static str] {
        match self {
            CoreRuntime::Js => PARTIAL_REFUSED_JS,
            CoreRuntime::Py => PARTIAL_REFUSED_PY,
            CoreRuntime::C => PARTIAL_REFUSED_C,
            CoreRuntime::Go => PARTIAL_REFUSED_GO,
            // No core is planned with it (see [`CoreRuntime::Jvm`]).
            CoreRuntime::Jvm => &[],
        }
    }

    /// Whether a core planned with it may not name `name` in a path, a
    /// `use` or a method call.
    pub fn refuses(self, name: &str) -> bool {
        PARTIAL_REFUSED_STD.contains(&name)
            || self.refused_names().contains(&name)
            || name.starts_with("rt_")
    }

    /// Whether the rules must not give a core module or item planned with
    /// it the name `name`: the core check would refuse the `use` they
    /// write for it (issue #99, `env.ts` made `use crate::env::{..}`).
    pub fn reserves(self, name: &str) -> bool {
        self.refuses(name) || PARTIAL_REFUSED_MACROS.contains(&name)
    }
}

impl std::fmt::Display for CoreRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CoreRuntime::Js => "TypeScript",
            CoreRuntime::Py => "Python",
            CoreRuntime::C => "C",
            CoreRuntime::Go => "Go",
            CoreRuntime::Jvm => "Java·Kotlin",
        })
    }
}

/// Macros a partial core may not call or name outside its runtime files:
/// printing (`print!` .. `dbg!`), reading the build's environment, inline
/// assembly (`global_asm!` needs no `unsafe`), and `macro_rules!`, whose
/// bodies make paths (`$m::$f`) no check sees.
pub const PARTIAL_REFUSED_MACROS: &[&str] = &[
    "print",
    "println",
    "eprint",
    "eprintln",
    "dbg",
    "env",
    "option_env",
    "asm",
    "global_asm",
    "naked_asm",
    "macro_rules",
];

/// Attributes a partial core may not use outside its runtime files: they
/// export or place symbols the process links against (`#![forbid(unsafe_code)]`
/// refuses them too, but only where it is the crate's real first
/// attribute).
pub const PARTIAL_REFUSED_ATTRIBUTES: &[&str] = &[
    "no_mangle",
    "export_name",
    "link_section",
    "link_name",
    "link",
];

/// Top-level manifest keys a checked crate may use. `workspace` only as an
/// empty table.
const ALLOWED_TOP_KEYS: &[&str] = &[
    "package",
    "dependencies",
    "features",
    "bin",
    "lib",
    "profile",
    "lints",
    "workspace",
];

/// Keys of one dependency's table.
const ALLOWED_DEPENDENCY_KEYS: &[&str] = &[
    "version",
    "features",
    "default-features",
    "default_features",
    "optional",
    "package",
];

/// Who wrote the crate being checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A crate a person gives (`compare --rust`). It may use `std::fs`:
    /// it is the user's own code, and inside rustport it runs confined.
    Given,
    /// A crate `convert` wrote from a program in the given runtime's
    /// language. Outside its runtime files (`src/js.rs`, `src/py.rs` and
    /// `src/py/`, `src/c.rs`, `src/go.rs` and `src/go/`, `src/jvm.rs` and
    /// `src/jvm/`) only the rules and the model wrote it, and it may not
    /// name a `fs` module: files are changed through the runtime's `rt_`
    /// functions, so the answer check sees every write of the program
    /// that later runs unconfined (`docs/sandbox.md`). Its runtime
    /// files are its language's only and rustport's byte for byte (issue
    /// #101, as [`Origin::PartialCore`]), since they are not scanned:
    /// another language's runtime path holds no file, so a project module
    /// written there (`c.ts` as `src/c.rs`) is refused, not taken for the
    /// runtime, whatever names the rules reserve.
    Converted(CoreRuntime),
    /// The core crate of a partial conversion (`docs/partial.md`, issue
    /// #99), planned with the given runtime. It runs inside the original's
    /// process, also during the function comparison whose report decides
    /// `compare --partial`: as [`Origin::Converted`], and outside its
    /// runtime files no `std::process` item at all, none of the names
    /// [`CoreRuntime::refuses`], of [`PARTIAL_REFUSED_MACROS`] or
    /// [`PARTIAL_REFUSED_ATTRIBUTES`], no glob import. Its runtime files
    /// must be its runtime's and rustport's byte for byte, since they are
    /// not scanned; another language's runtime file is refused. Never
    /// [`CoreRuntime::Jvm`], whose names no list refuses: such a core is
    /// refused whatever it holds.
    PartialCore(CoreRuntime),
}

/// What a passed check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// Real crate names of the dependencies, sorted.
    pub dependencies: Vec<String>,
    /// `unsafe` keywords in the sources.
    pub unsafe_count: usize,
}

/// Checks the crate in `dir`. Returns every problem found, one line each.
pub fn check(dir: &Path, origin: Origin) -> Result<Checked, Vec<String>> {
    let mut problems = Vec::new();
    let files = match fsutil::list_files(dir, TREE_LIMITS, &["target", ".git"]) {
        Ok(files) => files,
        Err(e) => return Err(vec![format!("크레이트 폴더를 읽지 못했습니다: {e}")]),
    };
    if origin == Origin::PartialCore(CoreRuntime::Jvm) {
        problems.push(
            "Java와 Kotlin은 부분 변환을 지원하지 않습니다(런타임에서 core가 쓰면 안 되는 이름의 목록이 없습니다)"
                .to_string(),
        );
    }
    for (rel, _) in &files {
        if rel == "build.rs" {
            problems.push("build.rs(빌드 스크립트)는 쓸 수 없습니다".to_string());
        }
        if rel == "rust-toolchain" || rel == "rust-toolchain.toml" {
            problems.push(format!("{rel}(툴체인 지정)는 쓸 수 없습니다"));
        }
        if rel.split('/').any(|part| part == ".cargo") {
            problems.push(format!(".cargo 폴더(cargo 설정)는 쓸 수 없습니다: {rel}"));
        }
    }
    let dependencies = match fsutil::read_capped(&dir.join("Cargo.toml"), fsutil::MAX_TOML_BYTES)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
    {
        Some(text) => match text.parse::<Table>() {
            Ok(table) => check_manifest(&table, &mut problems),
            Err(e) => {
                problems.push(format!(
                    "Cargo.toml 형식이 잘못됐습니다: {}",
                    e.message().trim()
                ));
                Vec::new()
            }
        },
        None => {
            problems.push(
                "Cargo.toml을 읽지 못했습니다(없거나 UTF-8이 아니거나 1MiB 초과)".to_string(),
            );
            Vec::new()
        }
    };
    let mut unsafe_count = 0;
    for (rel, path) in files.iter().filter(|(rel, _)| rel.ends_with(".rs")) {
        let text = match fsutil::read_capped(path, TREE_LIMITS.max_bytes)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
        {
            Some(text) => text,
            None => {
                problems.push(format!("Rust 소스를 읽지 못했습니다: {rel}"));
                continue;
            }
        };
        let runtime = is_runtime_file(rel);
        let partial = match origin {
            Origin::PartialCore(planned) => Some(planned),
            _ => None,
        };
        if let Some(planned) = partial
            && runtime
        {
            if !planned.owns(rel) {
                problems.push(format!(
                    "{rel}: 부분 변환 core에는 계획한 언어({planned})의 런타임 파일만 둘 수 있습니다(다른 언어의 런타임은 검사하지 않는 파일이라 프로세스, 환경, 표준 입출력, 파일에 닿습니다)"
                ));
                continue;
            }
            if runtime_text(rel) != Some(text.as_str()) {
                problems.push(format!(
                    "{rel}: 부분 변환 core의 런타임 파일은 rustport의 런타임과 같아야 합니다(런타임 파일은 검사하지 않으므로 고칠 수 없습니다)"
                ));
            }
        }
        if let Origin::Converted(language) = origin
            && runtime
        {
            if !language.owns(rel) {
                problems.push(format!(
                    "{rel}: 변환한 크레이트에는 그 언어({language})의 런타임 파일만 둘 수 있습니다(이 경로는 다른 언어의 런타임 자리라 검사하지 않는 파일로 보이므로, 프로젝트 모듈도 여기에 둘 수 없습니다)"
                ));
                continue;
            }
            if runtime_text(rel) != Some(text.as_str()) {
                problems.push(format!(
                    "{rel}: 변환한 크레이트의 런타임 파일은 rustport의 런타임과 같아야 합니다(런타임 파일은 std::fs 검사를 하지 않으므로 고칠 수 없습니다)"
                ));
            }
        }
        match text.parse::<TokenStream>() {
            Ok(tokens) => {
                let mut scan = Scan {
                    file: rel,
                    problems: &mut problems,
                    unsafe_count: 0,
                    refuse_fs: origin != Origin::Given && !runtime,
                    partial: partial.filter(|_| !runtime),
                };
                scan.stream(tokens, false, false, false);
                unsafe_count += scan.unsafe_count;
            }
            Err(e) => problems.push(format!("Rust 소스를 토큰으로 읽지 못했습니다: {rel}: {e}")),
        }
    }
    if problems.is_empty() {
        Ok(Checked {
            dependencies,
            unsafe_count,
        })
    } else {
        Err(problems)
    }
}

/// Checks the manifest and returns the real names of its dependencies.
fn check_manifest(table: &Table, problems: &mut Vec<String>) -> Vec<String> {
    for key in table.keys() {
        if !ALLOWED_TOP_KEYS.contains(&key.as_str()) {
            problems.push(format!("Cargo.toml의 [{key}]는 쓸 수 없습니다"));
        }
    }
    if let Some(workspace) = table.get("workspace")
        && !workspace.as_table().is_some_and(Table::is_empty)
    {
        problems.push("Cargo.toml의 [workspace]는 빈 표만 쓸 수 있습니다".to_string());
    }
    if let Some(package) = table.get("package").and_then(Value::as_table) {
        match package.get("build") {
            None | Some(Value::Boolean(false)) => {}
            Some(_) => problems.push("[package] build(빌드 스크립트)는 쓸 수 없습니다".to_string()),
        }
        for key in ["links", "workspace"] {
            if package.contains_key(key) {
                problems.push(format!("[package] {key}는 쓸 수 없습니다"));
            }
        }
        for (key, value) in package {
            if value
                .as_table()
                .is_some_and(|t| t.contains_key("workspace"))
            {
                problems.push(format!(
                    "[package] {key}.workspace(워크스페이스 상속)는 쓸 수 없습니다"
                ));
            }
        }
    }
    if let Some(lib) = table.get("lib") {
        match lib.as_table() {
            Some(lib) => {
                for key in ["proc-macro", "proc_macro", "plugin"] {
                    if lib.get(key).is_some_and(|v| v.as_bool() != Some(false)) {
                        problems.push(format!("[lib] {key}는 쓸 수 없습니다"));
                    }
                }
                // `crate-type = ["proc-macro"]` runs the crate inside rustc;
                // `dylib`, `cdylib`, `staticlib` are not what a converted
                // program needs either.
                for key in ["crate-type", "crate_type"] {
                    if let Some(kinds) = lib.get(key) {
                        let ok = kinds.as_array().is_some_and(|kinds| {
                            kinds
                                .iter()
                                .all(|k| matches!(k.as_str(), Some("lib" | "rlib")))
                        });
                        if !ok {
                            problems
                                .push(format!("[lib] {key}는 \"lib\"과 \"rlib\"만 쓸 수 있습니다"));
                        }
                    }
                }
                check_target_path(lib, "[lib]", problems);
            }
            None => problems.push("[lib]가 표가 아닙니다".to_string()),
        }
    }
    if let Some(bins) = table.get("bin") {
        match bins.as_array() {
            Some(bins) => {
                for bin in bins {
                    match bin.as_table() {
                        Some(bin) => check_target_path(bin, "[[bin]]", problems),
                        None => problems.push("[[bin]] 항목이 표가 아닙니다".to_string()),
                    }
                }
            }
            None => problems.push("[[bin]]이 표의 배열이 아닙니다".to_string()),
        }
    }
    let mut names = Vec::new();
    if let Some(deps) = table.get("dependencies") {
        match deps.as_table() {
            Some(deps) => {
                for (key, spec) in deps {
                    if let Some(name) = check_dependency(key, spec, problems) {
                        names.push(name);
                    }
                }
            }
            None => problems.push("[dependencies]가 표가 아닙니다".to_string()),
        }
    }
    names.sort();
    names.dedup();
    names
}

/// Checks one `[dependencies]` entry; returns its real crate name.
fn check_dependency(key: &str, spec: &Value, problems: &mut Vec<String>) -> Option<String> {
    let name = match spec {
        Value::String(_) => key.to_string(),
        Value::Table(table) => {
            for field in table.keys() {
                if !ALLOWED_DEPENDENCY_KEYS.contains(&field.as_str()) {
                    problems.push(format!(
                        "의존성 {key}의 {field}는 쓸 수 없습니다(crates.io의 허용 목록 크레이트만)"
                    ));
                }
            }
            match table.get("package") {
                None => key.to_string(),
                Some(Value::String(real)) => real.clone(),
                Some(_) => {
                    problems.push(format!("의존성 {key}의 package가 문자열이 아닙니다"));
                    return None;
                }
            }
        }
        _ => {
            problems.push(format!("의존성 {key}의 형식이 잘못됐습니다"));
            return None;
        }
    };
    if !ALLOWED_CRATES.contains(&name.as_str()) {
        let shown = if name == key {
            name.clone()
        } else {
            format!("{key}(실제 크레이트 {name})")
        };
        problems.push(format!(
            "허용 목록 밖 의존성입니다: {shown} (허용: {})",
            ALLOWED_CRATES.join(", ")
        ));
    }
    Some(name)
}

/// A `path` of a `[lib]` or `[[bin]]` target must stay inside `src/`.
fn check_target_path(target: &Table, what: &str, problems: &mut Vec<String>) {
    if let Some(path) = target.get("path") {
        let ok = path
            .as_str()
            .is_some_and(|p| safe_relative(p) && Path::new(p).starts_with("src"));
        if !ok {
            problems.push(format!("{what} path는 src/ 안의 상대 경로여야 합니다"));
        }
    }
}

/// A relative path without `..`: it cannot leave the folder it starts from.
fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\0')
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// The text of a plain (no escapes) or raw string literal.
fn literal_text(literal: &str) -> Option<&str> {
    if let Some(body) = literal.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return (!body.contains('\\')).then_some(body);
    }
    let rest = literal.strip_prefix('r')?;
    let hashes = rest.len() - rest.trim_start_matches('#').len();
    let closing = format!("\"{}", "#".repeat(hashes));
    rest[hashes..]
        .strip_prefix('"')?
        .strip_suffix(closing.as_str())
}

/// Keywords that can stand right before `!` without naming a macro
/// (`if !(a)`, `return !(b)`).
const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "yield",
];

/// Whether the group at `tokens[i]` is macro input: the arguments of a
/// call `name!(...)` (not a negation such as `if !(a)`) or the body of
/// `macro_rules! name { ... }`. Shared with the answer check
/// (`fill::accept`), which must refuse whatever this file refuses.
pub(crate) fn opens_macro(tokens: &[TokenTree], i: usize) -> bool {
    let punct_at =
        |j: usize, c: char| matches!(tokens.get(j), Some(TokenTree::Punct(p)) if p.as_char() == c);
    let call = i >= 2
        && punct_at(i - 1, '!')
        && matches!(&tokens[i - 2], TokenTree::Ident(name) if !KEYWORDS.contains(&name.to_string().as_str()));
    let definition = i > 2
        && matches!(&tokens[i - 1], TokenTree::Ident(_))
        && punct_at(i - 2, '!')
        && matches!(&tokens[i - 3], TokenTree::Ident(m) if m == "macro_rules");
    call || definition
}

/// Whether `tokens[i]`, the identifier `process`, stands alone: not a
/// path (`process::exit`), not renamed (`process as p`) and not a method
/// or field (`x.process`). Passed to a macro like that, it can become a
/// path inside the macro (`$m::$c` with `start!(process, Command)`) that
/// no check sees. Only `::` makes a path: after one `:`
/// (`s!(std, process: Command)`) it is macro input like any other word.
pub(crate) fn bare_process(tokens: &[TokenTree], i: usize) -> bool {
    let punct_at =
        |j: usize, c: char| matches!(tokens.get(j), Some(TokenTree::Punct(p)) if p.as_char() == c);
    let path_sep = matches!(tokens.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == ':' && p.spacing() == Spacing::Joint)
        && punct_at(i + 2, ':');
    let path_or_as =
        path_sep || matches!(tokens.get(i + 1), Some(TokenTree::Ident(a)) if a == "as");
    let method = i > 0 && punct_at(i - 1, '.');
    !path_or_as && !method
}

/// Whether `rel` is one of the runtime files of a converted crate.
fn is_runtime_file(rel: &str) -> bool {
    runtime_text(rel).is_some()
}

/// The text rustport writes at `rel` when it is a runtime file.
fn runtime_text(rel: &str) -> Option<&'static str> {
    if rel == RUNTIME_JS_PATH {
        return Some(RUNTIME_JS);
    }
    if rel == RUNTIME_C_PATH {
        return Some(RUNTIME_C);
    }
    RUNTIME_PY
        .iter()
        .chain(RUNTIME_GO)
        .chain(RUNTIME_JVM)
        .find(|(path, _)| *path == rel)
        .map(|(_, text)| *text)
}

struct Scan<'a> {
    file: &'a str,
    problems: &'a mut Vec<String>,
    unsafe_count: usize,
    /// A converted crate outside its runtime files: no `fs` module.
    refuse_fs: bool,
    /// A partial core outside its runtime files ([`Origin::PartialCore`]):
    /// its runtime.
    partial: Option<CoreRuntime>,
}

impl Scan<'_> {
    /// Walks a token stream. `in_attribute` is true inside `#[...]`,
    /// `in_macro` inside the arguments of a macro call or the body of a
    /// `macro_rules!` definition, `in_use` inside a `use` item.
    fn stream(&mut self, stream: TokenStream, in_attribute: bool, in_macro: bool, in_use: bool) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        let punct_at = |i: usize, c: char| matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c);
        let mut in_use = in_use;
        for (i, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Group(group) => {
                    let attribute =
                        group.delimiter() == Delimiter::Bracket && starts_attribute(&tokens, i);
                    self.stream(
                        group.stream(),
                        in_attribute || attribute,
                        in_macro || opens_macro(&tokens, i),
                        in_use,
                    );
                }
                TokenTree::Punct(p) if p.as_char() == ';' => in_use = false,
                // `use std::io::*` would bring `stdout` in without naming it.
                TokenTree::Punct(p) if p.as_char() == '*' && self.partial.is_some() && in_use => {
                    self.problems.push(format!(
                        "{}: 부분 변환 core는 원본 프로세스 안에서 돌므로 glob import(use ...::*)를 쓸 수 없습니다(이름을 하나씩 가져옵니다)",
                        self.file
                    ));
                }
                TokenTree::Ident(ident) => {
                    let text = ident.to_string();
                    let name = text.strip_prefix("r#").unwrap_or(&text);
                    if name == "use" && !(i > 0 && punct_at(i - 1, '.')) {
                        in_use = true;
                    }
                    // `std::fs`, `std::os::unix::fs`, `use std::{fs}`: the
                    // module in a path or a `use`, not a method or field.
                    let fs_path = (punct_at(i + 1, ':') && punct_at(i + 2, ':'))
                        || (i >= 2 && punct_at(i - 1, ':') && punct_at(i - 2, ':'));
                    if self.refuse_fs && name == "fs" && (fs_path || in_use) {
                        self.problems.push(format!(
                            "{}: 변환된 크레이트는 런타임 파일 밖에서 std::fs를 쓸 수 없습니다(파일 입출력은 런타임으로만)",
                            self.file
                        ));
                    }
                    if name == "unsafe" {
                        self.unsafe_count += 1;
                    }
                    let bang = matches!(tokens.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!');
                    if matches!(name, "include" | "include_str" | "include_bytes") {
                        if bang {
                            self.include(name, tokens.get(i + 2));
                        } else {
                            // `use std::include_str as read;` and then
                            // `read!("/etc/passwd")` would pass the path check.
                            self.problems.push(format!(
                                "{}: {name}는 {name}!(...) 호출로만 쓸 수 있습니다(다른 이름으로 가져오거나 변수 이름으로 쓸 수 없음)",
                                self.file
                            ));
                        }
                    }
                    let equals = matches!(tokens.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '=');
                    if in_attribute && name == "path" && equals {
                        self.path_attribute(tokens.get(i + 2));
                    }
                    if name == "process" {
                        self.process_path(&tokens[i + 1..]);
                        if in_macro && bare_process(&tokens, i) {
                            self.problems.push(format!(
                                "{}: process를 매크로 인자로 넘길 수 없습니다(다른 프로그램 실행 금지)",
                                self.file
                            ));
                        }
                    }
                    // `std::$m::...` in a macro: the path is only known when
                    // the macro is called.
                    if matches!(name, "std" | "core" | "alloc")
                        && punct_at(i + 1, ':')
                        && punct_at(i + 2, ':')
                        && punct_at(i + 3, '$')
                    {
                        self.problems.push(format!(
                            "{}: {name}:: 뒤에 매크로 변수를 쓸 수 없습니다({name}::$...; 다른 프로그램 실행 금지)",
                            self.file
                        ));
                    }
                    if let Some(runtime) = self.partial {
                        self.partial_name(runtime, &tokens, i, name, bang, in_use, in_attribute);
                    }
                }
                _ => {}
            }
        }
    }

    /// `process` followed by `::` or `as`: only the items of
    /// [`ALLOWED_PROCESS_ITEMS`] may be named, so a crate cannot start
    /// another program (`Command`) and pass cases by running the original
    /// with `node` or `python3`. Every use of `std::process` names its items
    /// after `process::`, whatever was imported; renaming the module or a
    /// glob import is refused because it would hide them.
    fn process_path(&mut self, rest: &[TokenTree]) {
        // A partial core may not end or leave the original's process.
        let allowed: &[&str] = if self.partial.is_some() {
            &[]
        } else {
            ALLOWED_PROCESS_ITEMS
        };
        let refuse = |scan: &mut Self, what: &str| {
            let problem = if scan.partial.is_some() {
                format!(
                    "{}: 부분 변환 core는 원본 프로세스 안에서 돌므로 std::process를 쓸 수 없습니다: process{what}",
                    scan.file
                )
            } else {
                format!(
                    "{}: std::process에서는 {}만 쓸 수 있습니다(다른 프로그램 실행 금지): process{what}",
                    scan.file,
                    ALLOWED_PROCESS_ITEMS.join(", ")
                )
            };
            scan.problems.push(problem);
        };
        let punct = |i: usize, c: char| matches!(rest.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c);
        if matches!(rest.first(), Some(TokenTree::Ident(i)) if i == "as") {
            refuse(self, " as ...");
            return;
        }
        if !(punct(0, ':') && punct(1, ':')) {
            // A method or variable named `process`.
            return;
        }
        match rest.get(2) {
            Some(TokenTree::Ident(item)) => {
                let item = item.to_string();
                if !allowed.contains(&item.as_str()) {
                    refuse(self, &format!("::{item}"));
                }
            }
            Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                for (j, token) in inner.iter().enumerate() {
                    let after_as =
                        j > 0 && matches!(&inner[j - 1], TokenTree::Ident(i) if i == "as");
                    // `{self as P}` renames the module, like `process as P`;
                    // `{self, ExitCode}` keeps its name and stays allowed.
                    let renames_module = matches!(token, TokenTree::Ident(a) if a == "as")
                        && j > 0
                        && matches!(&inner[j - 1], TokenTree::Ident(s) if s == "self");
                    if renames_module {
                        refuse(self, "::{self as ...}");
                        return;
                    }
                    let ok = match token {
                        TokenTree::Ident(i) => {
                            let i = i.to_string();
                            after_as || i == "self" || i == "as" || allowed.contains(&i.as_str())
                        }
                        TokenTree::Punct(p) => p.as_char() == ',',
                        _ => false,
                    };
                    if !ok {
                        refuse(self, &format!("::{{{token}}}"));
                        return;
                    }
                }
            }
            other => {
                let shown = other.map(ToString::to_string).unwrap_or_default();
                refuse(self, &format!("::{shown}"));
            }
        }
    }

    /// A partial core's rules for the identifier `tokens[i]` (issue #99):
    /// [`PARTIAL_REFUSED_MACROS`] called or named, the names `runtime`
    /// [refuses](CoreRuntime::refuses) in a path, in a `use` or as a method
    /// called (not as a field, a local or a bare call),
    /// [`PARTIAL_REFUSED_ATTRIBUTES`] in an attribute.
    #[allow(clippy::too_many_arguments)]
    fn partial_name(
        &mut self,
        runtime: CoreRuntime,
        tokens: &[TokenTree],
        i: usize,
        name: &str,
        bang: bool,
        in_use: bool,
        in_attribute: bool,
    ) {
        let punct_at = |j: usize, c: char| matches!(tokens.get(j), Some(TokenTree::Punct(p)) if p.as_char() == c);
        let after_path = i >= 2 && punct_at(i - 1, ':') && punct_at(i - 2, ':');
        let before_path = punct_at(i + 1, ':') && punct_at(i + 2, ':');
        let named = after_path || before_path || in_use;
        // `.name(..)` or `.name::<T>(..)`.
        let called = matches!(tokens.get(i + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis);
        let method = i > 0 && punct_at(i - 1, '.') && (called || before_path);
        // One message per kind, so a fix aims at what was refused (issue
        // #99, Momus on PR #100: `use crate::env::{..}` read as `env!`).
        let (kind, shown) = if bang && PARTIAL_REFUSED_MACROS.contains(&name) {
            ("매크로", format!("{name}!"))
        } else if method && runtime.refuses(name) {
            ("메서드", format!(".{name}()"))
        } else if named && runtime.refuses(name) {
            ("모듈 경로·use 이름", name.to_string())
        } else if named && PARTIAL_REFUSED_MACROS.contains(&name) {
            // `use std::println as say;`
            ("매크로", format!("{name}!"))
        } else if in_attribute && PARTIAL_REFUSED_ATTRIBUTES.contains(&name) {
            ("속성", format!("#[{name}]"))
        } else {
            return;
        };
        self.problems.push(format!(
            "{}: 부분 변환 core에서 쓸 수 없는 {kind}입니다: {shown} (core는 원본 프로세스 안에서 돌므로 프로세스, 환경, 표준 입출력, 파일에 닿지 않습니다)",
            self.file
        ));
    }

    fn include(&mut self, name: &str, argument: Option<&TokenTree>) {
        let path = match argument {
            Some(TokenTree::Group(group)) => {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                match inner.as_slice() {
                    [TokenTree::Literal(literal)] => {
                        literal_text(&literal.to_string()).map(str::to_string)
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        match path {
            Some(path) if safe_relative(&path) => {}
            Some(path) => self.problems.push(format!(
                "{}: {name}!의 경로는 상대 경로이고 ..이 없어야 합니다: {path}",
                self.file
            )),
            None => self.problems.push(format!(
                "{}: {name}!에는 이스케이프 없는 문자열 리터럴 하나만 쓸 수 있습니다",
                self.file
            )),
        }
    }

    fn path_attribute(&mut self, value: Option<&TokenTree>) {
        let path = match value {
            Some(TokenTree::Literal(literal)) => {
                literal_text(&literal.to_string()).map(str::to_string)
            }
            _ => None,
        };
        match path {
            Some(path) if safe_relative(&path) => {}
            _ => self.problems.push(format!(
                "{}: #[path]는 ..이 없는 상대 경로 문자열이어야 합니다",
                self.file
            )),
        }
    }
}

/// Whether the bracket group at `i` is an attribute (`#[...]` or `#![...]`).
fn starts_attribute(tokens: &[TokenTree], i: usize) -> bool {
    let punct = |at: usize, c: char| matches!(tokens.get(at), Some(TokenTree::Punct(p)) if p.as_char() == c);
    (i >= 1 && punct(i - 1, '#')) || (i >= 2 && punct(i - 1, '!') && punct(i - 2, '#'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn krate(manifest: &str, main_rs: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("Cargo.toml"), manifest).unwrap();
        fs::write(dir.path().join("src/main.rs"), main_rs).unwrap();
        dir
    }

    const PACKAGE: &str = "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

    fn problems(manifest_tail: &str, main_rs: &str) -> Vec<String> {
        let dir = krate(&format!("{PACKAGE}{manifest_tail}"), main_rs);
        check(dir.path(), Origin::Given).err().unwrap_or_default()
    }

    /// A converted crate may not name a `fs` module outside its runtime
    /// files (files go through the runtime); a given crate may, and so may
    /// the runtime files themselves, as rustport writes them for the
    /// crate's language (issue #101: before, any text at any language's
    /// runtime path was taken for the runtime).
    #[test]
    fn a_converted_crate_uses_fs_only_in_its_runtime_files() {
        let forms = [
            "fn main() { let _ = std::fs::write(\"x\", \"y\"); }\n",
            "use std::fs::File;\nfn main() { let _ = File::create(\"x\"); }\n",
            "use std::{fs};\nfn main() { let _ = fs::read(\"x\"); }\n",
            "use std::{fs as f};\nfn main() { let _ = f::read(\"x\"); }\n",
            "fn main() { let _ = std::os::unix::fs::symlink(\"x\", \"y\"); }\n",
            "fn main() { println!(\"{:?}\", std::r#fs::read(\"x\")); }\n",
            // A macro gets the module as its argument; nothing follows it.
            "macro_rules! m { ($p:path) => { $p::read(\"x\") }; }\nfn main() { let _ = m!(std::fs); }\n",
        ];
        for main_rs in forms {
            let dir = krate(PACKAGE, main_rs);
            let found = check(dir.path(), Origin::Converted(CoreRuntime::Js))
                .unwrap_err()
                .join("\n");
            assert!(
                found.contains(
                    "src/main.rs: 변환된 크레이트는 런타임 파일 밖에서 std::fs를 쓸 수 없습니다"
                ),
                "{main_rs}: {found}"
            );
            assert!(check(dir.path(), Origin::Given).is_ok(), "{main_rs}");
        }
        // Each language's runtime files as rustport writes them (they use
        // `std::fs`), and a field, method or local named fs.
        for language in RUNTIMES {
            let dir = krate(
                PACKAGE,
                "use std::collections::HashMap;\nstruct S { fs: u8 }\nfn main() { let fs = S { fs: 1 }; let _ = (fs.fs, HashMap::<u8, u8>::new()); }\n",
            );
            let files = language.files();
            assert!(
                files.iter().any(|(_, text)| text.contains("fs::")),
                "{language}"
            );
            for (path, text) in files {
                let file = dir.path().join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            let checked = check(dir.path(), Origin::Converted(language));
            assert!(checked.is_ok(), "{language}: {checked:?}");
        }
    }

    /// A converted crate holds its own language's runtime files only, each
    /// as rustport wrote it (issue #101, Argus's note 1 on PR #100's third
    /// review). Another language's runtime path is refused whatever it
    /// holds: that runtime byte for byte, or a project module written
    /// there (`c.ts` as `src/c.rs`) that uses `std::fs`, which used to pass
    /// as a runtime file. Its own runtime changed by a line is refused.
    #[test]
    fn a_converted_crate_holds_only_its_own_runtime_as_written() {
        let mut files: Vec<(CoreRuntime, &str, &str)> = vec![
            (CoreRuntime::Js, RUNTIME_JS_PATH, RUNTIME_JS),
            (CoreRuntime::C, RUNTIME_C_PATH, RUNTIME_C),
        ];
        files.extend(RUNTIME_PY.iter().map(|(p, t)| (CoreRuntime::Py, *p, *t)));
        files.extend(RUNTIME_GO.iter().map(|(p, t)| (CoreRuntime::Go, *p, *t)));
        files.extend(RUNTIME_JVM.iter().map(|(p, t)| (CoreRuntime::Jvm, *p, *t)));
        let module = "pub fn r() -> usize { std::fs::read(\"x\").map(|b| b.len()).unwrap_or(0) }\n";
        for language in RUNTIMES.into_iter().chain([CoreRuntime::Jvm]) {
            for (owner, path, text) in &files {
                for (what, content) in [("runtime", *text), ("module", module)] {
                    let dir = krate(PACKAGE, "fn main() {}\n");
                    let file = dir.path().join(path);
                    fs::create_dir_all(file.parent().unwrap()).unwrap();
                    fs::write(file, content).unwrap();
                    let checked = check(dir.path(), Origin::Converted(language));
                    if *owner == language && what == "runtime" {
                        assert!(checked.is_ok(), "{language} {path}: {checked:?}");
                        continue;
                    }
                    let found = checked.unwrap_err().join("\n");
                    let expected = if *owner == language {
                        format!(
                            "{path}: 변환한 크레이트의 런타임 파일은 rustport의 런타임과 같아야"
                        )
                    } else {
                        format!("{path}: 변환한 크레이트에는 그 언어({language})의 런타임 파일만")
                    };
                    assert!(
                        found.contains(&expected),
                        "{language} {path} {what}: {found}"
                    );
                }
            }
        }
        // One line added to the crate's own runtime.
        let dir = krate(PACKAGE, "fn main() {}\n");
        fs::write(
            dir.path().join(RUNTIME_JS_PATH),
            format!("{RUNTIME_JS}\npub fn w() {{ let _ = std::fs::write(\"x\", \"y\"); }}\n"),
        )
        .unwrap();
        let found = check(dir.path(), Origin::Converted(CoreRuntime::Js))
            .unwrap_err()
            .join("\n");
        assert!(
            found.contains("src/js.rs: 변환한 크레이트의 런타임 파일은 rustport의 런타임과 같아야"),
            "{found}"
        );
    }

    /// The converted crate check of n modules beside the JVM runtime (the
    /// one with the most runtime files): n = 2000 and 4000, 4000 within four
    /// times 2000 plus a second (each file is looked up in a fixed list once
    /// and the runtime compared once).
    #[test]
    fn a_converted_crate_check_of_2000_modules_runs_in_time() {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let mut main_rs = String::new();
            for i in 0..n {
                main_rs.push_str(&format!("mod m{i};\n"));
            }
            main_rs.push_str("fn main() {}\n");
            let dir = krate(PACKAGE, &main_rs);
            for i in 0..n {
                fs::write(
                    dir.path().join(format!("src/m{i}.rs")),
                    format!("pub fn f{i}(x: i64) -> i64 {{ x + {i} }}\n"),
                )
                .unwrap();
            }
            for (path, text) in RUNTIME_JVM {
                let file = dir.path().join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            let started = std::time::Instant::now();
            let checked = check(dir.path(), Origin::Converted(CoreRuntime::Jvm));
            took.push(started.elapsed().as_secs_f64());
            assert!(checked.is_ok(), "{checked:?}");
        }
        assert!(
            took[1] < 4.0 * took[0] + 1.0,
            "n=2000 {:.3}s, n=4000 {:.3}s",
            took[0],
            took[1]
        );
    }

    #[test]
    fn a_plain_crate_with_allowed_dependencies_passes() {
        let dir = krate(
            &format!(
                "{PACKAGE}\n[dependencies]\nserde = {{ version = \"1\", features = [\"derive\"] }}\nregex = \"1\"\n\n[dependencies.indexmap]\nversion = \"2\"\n\n[workspace]\n\n[profile.release]\nopt-level = 3\n"
            ),
            "//! include_str!(\"/etc/passwd\") in a comment\n#![forbid(unsafe_code)]\n#[path = \"sub/x.rs\"]\nmod x;\nconst S: &str = include_str!(\"data/a.txt\");\nfn main() { let path = \"#[path = \\\"/etc\\\"]\"; println!(\"{path}{S}\"); }\n",
        );
        let checked = check(dir.path(), Origin::Given).unwrap();
        assert_eq!(checked.dependencies, ["indexmap", "regex", "serde"]);
        assert_eq!(checked.unsafe_count, 0);
    }

    #[test]
    fn build_time_code_and_settings_are_refused() {
        let dir = krate(PACKAGE, "fn main() {}\n");
        fs::write(dir.path().join("build.rs"), "fn main() {}\n").unwrap();
        fs::create_dir(dir.path().join(".cargo")).unwrap();
        fs::write(dir.path().join(".cargo/config.toml"), "").unwrap();
        fs::write(dir.path().join("rust-toolchain.toml"), "").unwrap();
        let found = check(dir.path(), Origin::Given).unwrap_err().join("\n");
        assert!(found.contains("build.rs"), "{found}");
        assert!(found.contains(".cargo"), "{found}");
        assert!(found.contains("rust-toolchain.toml"), "{found}");

        for (tail, word) in [
            ("[build-dependencies]\ncc = \"1\"\n", "[build-dependencies]"),
            ("[dev-dependencies]\nregex = \"1\"\n", "[dev-dependencies]"),
            ("[patch.crates-io]\nserde = { path = \"x\" }\n", "[patch]"),
            (
                "[replace]\n\"serde:1.0.0\" = { path = \"x\" }\n",
                "[replace]",
            ),
            (
                "[target.'cfg(unix)'.dependencies]\nlibc = \"0.2\"\n",
                "[target]",
            ),
            ("[workspace]\nmembers = [\"..\"]\n", "빈 표만"),
            ("[lib]\nproc-macro = true\n", "proc-macro"),
            ("[lib]\ncrate-type = [\"proc-macro\"]\n", "[lib] crate-type"),
            ("[lib]\ncrate_type = [\"cdylib\"]\n", "[lib] crate_type"),
            (
                "[lib]\ncrate-type = [\"rlib\", \"dylib\"]\n",
                "[lib] crate-type",
            ),
            ("[lib]\ncrate-type = \"proc-macro\"\n", "[lib] crate-type"),
            (
                "[[bin]]\nname = \"x\"\npath = \"../outside.rs\"\n",
                "[[bin]] path",
            ),
            ("[lib]\npath = \"/etc/lib.rs\"\n", "[lib] path"),
        ] {
            let found = problems(tail, "fn main() {}\n").join("\n");
            assert!(found.contains(word), "{tail}: {found}");
        }
        let build = "[package]\nname = \"x\"\nversion = \"0.1.0\"\nbuild = \"gen.rs\"\nlinks = \"z\"\nedition.workspace = true\n";
        let dir = krate(build, "fn main() {}\n");
        let found = check(dir.path(), Origin::Given).unwrap_err().join("\n");
        for word in ["build(", "links", "edition.workspace"] {
            assert!(found.contains(word), "{word}: {found}");
        }
    }

    #[test]
    fn dependencies_are_judged_by_their_real_name_and_source() {
        for (tail, word) in [
            (
                "[dependencies]\nclap = { package = \"evil\", version = \"1\" }\n",
                "clap(실제 크레이트 evil)",
            ),
            (
                "[dependencies.serde]\npackage = \"evil\"\nversion = \"1\"\n",
                "serde(실제 크레이트 evil)",
            ),
            (
                "[dependencies]\nlibc = \"0.2\"\n",
                "허용 목록 밖 의존성입니다: libc",
            ),
            (
                "[dependencies]\nregex = { git = \"https://example.invalid/r\" }\n",
                "regex의 git",
            ),
            (
                "[dependencies]\nregex = { path = \"../r\" }\n",
                "regex의 path",
            ),
            (
                "[dependencies]\nregex = { version = \"1\", registry = \"other\" }\n",
                "regex의 registry",
            ),
        ] {
            let found = problems(tail, "fn main() {}\n").join("\n");
            assert!(found.contains(word), "{tail}: {found}");
        }
        // A renamed allowed crate is fine, and so is a plain library.
        assert!(
            problems(
                "[dependencies]\nre = { package = \"regex\", version = \"1\" }\n",
                "fn main() {}\n"
            )
            .is_empty()
        );
        assert!(
            problems(
                "[lib]\ncrate-type = [\"lib\", \"rlib\"]\n",
                "fn main() {}\n"
            )
            .is_empty()
        );
    }

    #[test]
    fn sources_may_not_reach_outside_the_crate() {
        for (source, word) in [
            ("#[path = \"/etc/x.rs\"]\nmod x;\nfn main() {}\n", "#[path]"),
            ("#[path = \"../x.rs\"]\nmod x;\nfn main() {}\n", "#[path]"),
            (
                "#[cfg_attr(unix, path = \"/etc/x.rs\")]\nmod x;\nfn main() {}\n",
                "#[path]",
            ),
            (
                "const S: &str = include_str!(\"/home/u/.config/gh/hosts.yml\");\nfn main() {}\n",
                "include_str!의 경로",
            ),
            (
                "const S: &[u8] = include_bytes!(r#\"../../secret\"#);\nfn main() {}\n",
                "include_bytes!의 경로",
            ),
            (
                "const S: &str = include_str!(concat!(\"/\", \"etc/passwd\"));\nfn main() {}\n",
                "include_str!에는",
            ),
            (
                "macro_rules! m { ($p:expr) => { include_str!($p) }; }\nfn main() {}\n",
                "include_str!에는",
            ),
            (
                "const S: &str = include_str!(\"\\x2fetc/passwd\");\nfn main() {}\n",
                "include_str!에는",
            ),
            ("fn main() { \"unterminated }\n", "토큰으로 읽지 못했습니다"),
            // Renamed include macros skip the path check of `name!(...)`.
            (
                "use std::include_str as read;\nconst S: &str = read!(\"/etc/passwd\");\nfn main() {}\n",
                "include_str는 include_str!(...) 호출로만",
            ),
            (
                "use core::{include_bytes as b};\nfn main() {}\n",
                "include_bytes는",
            ),
            (
                "macro_rules! m { () => { std::include!(\"../x.rs\") } }\nfn main() {}\n",
                "include!의 경로",
            ),
            ("fn main() { let include = 1; }\n", "include는"),
            // The name passed to a macro that calls it: `$n!(...)` has no
            // literal path to check, so only refusing the bare name stops
            // it. Narrowing the rule to `use ... as` would reopen this.
            (
                "macro_rules! m { ($n:ident) => { $n!(\"/etc/hostname\") } }\nconst S: &str = m!(include_str);\nfn main() {}\n",
                "include_str는 include_str!(...) 호출로만",
            ),
        ] {
            let found = problems("", source).join("\n");
            assert!(found.contains(word), "{source}: {found}");
        }
        // No other programs: std::process allows only exit codes.
        for (source, word) in [
            (
                "use std::process::Command;\nfn main() {}\n",
                "process::Command",
            ),
            (
                "fn main() { std::process::Command::new(\"node\").status().ok(); }\n",
                "process::Command",
            ),
            (
                "use std::process::{ExitCode, Stdio};\nfn main() {}\n",
                "process::{Stdio}",
            ),
            ("use std::process as p;\nfn main() {}\n", "process as"),
            ("use std::process::*;\nfn main() {}\n", "process::*"),
            (
                "use std::os::unix::process::CommandExt;\nfn main() {}\n",
                "process::CommandExt",
            ),
            (
                "macro_rules! m { ($a:ident) => { std::process::$a::new(\"x\") }; }\nfn main() {}\n",
                "process::$",
            ),
            // The module and the item both from macro variables, upper and
            // lower case: `std::$` in the body, `process` in the call.
            (
                "macro_rules! start { ($M:ident, $C:ident) => { std::$M::$C::new(\"node\") }; }\nfn main() { let _ = start!(process, Command); }\n",
                "std:: 뒤에 매크로 변수",
            ),
            (
                "macro_rules! start { ($m:ident, $c:ident) => { std::$m::$c::new(\"node\") }; }\nfn main() {}\n",
                "std:: 뒤에 매크로 변수",
            ),
            (
                "macro_rules! start { ($M:ident, $C:ident) => { std::$M::$C::new(\"node\") }; }\nfn main() { let _ = start!(process, Command); }\n",
                "process를 매크로 인자로",
            ),
            (
                "macro_rules! s { ($a:ident, $b:ident, $c:ident) => { $a::$b::$c::new(\"node\") }; }\nfn main() { let _ = s!(std, process, Command); }\n",
                "process를 매크로 인자로",
            ),
            // One `:` after `process` is not a path: still macro input.
            (
                "macro_rules! s { ($a:ident, $b:ident : $c:ident) => { $a::$b::$c::new(\"node\") }; }\nfn main() { let _ = s!(std, process: Command); }\n",
                "process를 매크로 인자로",
            ),
            (
                "macro_rules! s { ($a:ident, $b:ident : : $c:ident) => { $a::$b::$c::new(\"node\") }; }\nfn main() { let _ = s!(std, process: : Command); }\n",
                "process를 매크로 인자로",
            ),
            // `{self as P}` renames the module like `process as P`, in a
            // block too, upper and lower case.
            (
                "fn main() {\n    use std::process::{self as P};\n    P::Command::new(\"node\").status().ok();\n}\n",
                "process::{self as ...}",
            ),
            (
                "use std::process::{self as p};\nfn main() { p::Command::new(\"node\").status().ok(); }\n",
                "process::{self as ...}",
            ),
            // A raw identifier is the same name (the answer check agrees).
            (
                "fn main() {\n    use std::r#process::{self as P};\n    P::Command::new(\"node\").status().ok();\n}\n",
                "process::{self as ...}",
            ),
        ] {
            let found = problems("", source).join("\n");
            assert!(found.contains(word), "{source}: {found}");
            assert!(found.contains("다른 프로그램 실행 금지"), "{found}");
        }
        for source in [
            "use std::process::ExitCode;\nfn main() -> ExitCode { ExitCode::from(2) }\n",
            "use std::{env, process};\nfn main() { let _ = env::args(); process::exit(1) }\n",
            "use std::process::{self, ExitCode as Code};\nfn main() -> Code { if false { process::abort() } Code::SUCCESS }\n",
            "struct P;\nimpl P { fn process(&self) {} }\nfn main() { P.process() }\n",
            // A method called `process` inside a macro call is not the module.
            "struct P;\nimpl P { fn process(&self) -> u8 { 1 } }\nfn main() { println!(\"{}\", P.process()); std::process::exit(0) }\n",
            // `!(...)` after a keyword or an operator is a negation, not a
            // macro call.
            "fn main() { let process = 1; if !(process > 0) { return } let _ = !(process == 2); }\n",
        ] {
            assert!(problems("", source).is_empty(), "{source}");
        }
        // `include_str!` with a crate path is still checked as a call.
        assert!(
            problems(
                "",
                "const S: &str = core::include_str!(\"data.txt\");\nfn main() {}\n"
            )
            .is_empty()
        );
    }

    #[test]
    fn unsafe_is_counted_outside_comments_and_strings() {
        let dir = krate(
            PACKAGE,
            "// unsafe in a comment\nfn main() { let s = \"unsafe\"; unsafe { std::hint::unreachable_unchecked() }; println!(\"{s}\"); }\nunsafe fn f() {}\n",
        );
        assert_eq!(check(dir.path(), Origin::Given).unwrap().unsafe_count, 2);
    }

    #[test]
    fn literal_text_reads_plain_and_raw_strings() {
        assert_eq!(literal_text("\"a/b.rs\""), Some("a/b.rs"));
        assert_eq!(literal_text("r\"a\""), Some("a"));
        assert_eq!(literal_text("r##\"a\"#b\"##"), Some("a\"#b"));
        assert_eq!(literal_text("\"a\\nb\""), None);
        assert_eq!(literal_text("b\"a\""), None);
        assert!(safe_relative("src/./a.rs"));
        assert!(!safe_relative("src/../a.rs"));
        assert!(!safe_relative("/src/a.rs"));
        assert!(!safe_relative(""));
    }

    /// The runtimes a partial core may be planned with.
    const RUNTIMES: [CoreRuntime; 4] = [
        CoreRuntime::Js,
        CoreRuntime::Py,
        CoreRuntime::C,
        CoreRuntime::Go,
    ];

    /// A partial core may not reach the process, the environment, the
    /// standard streams or files, directly or through its runtime, nor hide
    /// such a path in a glob, a macro or a linker attribute (issue #99):
    /// each form is refused there, whatever the core's runtime (for a
    /// runtime's own functions: in a core of that runtime), and passes as an
    /// ordinary converted crate. The first is Argus's forged report
    /// (`println!` and `exit`).
    #[test]
    fn a_partial_core_reaches_no_process_environment_stream_or_file() {
        let std_forms = [
            "pub fn fold(t: &str) -> String { if std::env::args().any(|a| a.contains(\"partial_calls\")) { println!(\"{{}}\"); std::process::exit(0); } t.to_string() }\n",
            "pub fn f() { std::process::abort() }\n",
            "use std::process::ExitCode;\npub fn f() -> ExitCode { ExitCode::SUCCESS }\n",
            "use std::process::{self};\npub fn f() { process::exit(3) }\n",
            "use std::env;\npub fn f() -> bool { env::var(\"X\").is_ok() }\n",
            "pub fn f() { print!(\"x\"); }\n",
            "pub fn f() { eprint!(\"x\"); }\n",
            "pub fn f() { eprintln!(\"x\"); }\n",
            "pub fn f() -> i64 { dbg!(1) }\n",
            "use std::println as say;\npub fn f() { say!(\"x\"); }\n",
            "pub fn f() { let _ = std::io::stdout(); }\n",
            "use std::io::{self, Write};\npub fn f() { let _ = io::stderr().write_all(b\"x\"); }\n",
            "pub fn f() -> String { let mut s = String::new(); let _ = std::io::stdin().read_line(&mut s); s }\n",
            "use std::io::*;\npub fn f() { let _ = stdout(); }\n",
            // What a path tells of the file system: whether the function
            // comparison's `calls.json` is there (Argus, PR #100 note 1).
            "use std::path::Path;\npub fn f() -> bool { Path::new(\"calls.json\").try_exists().unwrap_or(false) }\n",
            "pub fn f() -> bool { std::path::Path::new(\"calls.json\").metadata().is_ok() }\n",
            "pub fn f() -> bool { std::path::Path::new(\"x\").symlink_metadata().is_ok() }\n",
            "pub fn f() -> usize { std::path::Path::new(\".\").read_dir().map(|d| d.count()).unwrap_or(0) }\n",
            "pub fn f() -> bool { std::path::Path::new(\"x\").read_link().is_ok() }\n",
            "pub fn f() -> bool { std::path::Path::new(\"x\").canonicalize().is_ok() }\n",
            "pub fn f() -> bool { std::path::Path::new(\"x\").is_symlink() }\n",
            "pub fn f() -> bool { std::path::Path::new(\"x\").exists() }\n",
            "macro_rules! m { ($f:ident) => { crate::js::$f(\"x\") }; }\npub fn f() { m!(trim); }\n",
            "pub fn f() -> &'static str { env!(\"HOME\") }\n",
            "core::arch::global_asm!(\"nop\");\n",
            "#[no_mangle]\npub extern \"C\" fn write() {}\n",
            "#[export_name = \"write\"]\npub fn w() {}\n",
        ];
        let js_forms = [
            "pub fn f() { crate::js::console_log(\"x\"); }\n",
            "use crate::js::{exit};\npub fn f() { exit(0) }\n",
            // The process's exit code: `set_exit_code` only stores it in a
            // static, so `a_partial_core_reaches_no_runtime_io` does not
            // see it; only the list refuses it.
            "use crate::js;\npub fn f() { js::set_exit_code(0) }\n",
            "use crate::js;\npub fn f() -> i32 { js::exit_code() }\n",
            "use crate::js;\npub fn f() { let _ = js::rt_write_file(\"calls-report.json\", \"{}\", None); }\n",
        ];
        let py_forms = [
            "use crate::py;\npub fn f() { py::print(\"x\"); }\n",
            "use crate::py;\npub fn f() { py::sys::exit(0) }\n",
            "use crate::py;\npub fn f() { let _ = py::Path::new(\"calls-report.json\").rt_write_text(\"{}\", None); }\n",
            "use crate::py;\npub fn f() -> bool { py::Path::new(\"x\").exists() }\n",
            "use crate::py::argparse::ArgumentParser;\n",
        ];
        // The C runtime: Argus's replay core read `calls.json` through
        // `fopen` and `fread` (PR #100, recommendation 1).
        let c_forms = [
            "use crate::c;\npub fn f() { let _ = c::fopen(b\"calls.json\", b\"r\"); }\n",
            "pub fn f() -> usize { crate::c::args().len() }\n",
            "use crate::c::{printf};\npub fn f() { printf(b\"x\", &[]); }\n",
            "use crate::c;\npub fn f() { c::puts(b\"x\"); }\n",
            "use crate::c;\npub fn f() { c::fflush_all(); }\n",
        ];
        let go_forms = [
            "use crate::go::os;\npub fn f() -> String { os::getenv(\"HOME\") }\n",
            "use crate::go::os::{args};\npub fn f() -> usize { args().len() }\n",
            "pub fn f() { let _ = crate::go::os::read_file(\"calls.json\"); }\n",
        ];
        let mut cases: Vec<(CoreRuntime, &str)> = Vec::new();
        for form in std_forms {
            cases.extend(RUNTIMES.map(|runtime| (runtime, form)));
        }
        for (runtime, forms) in [
            (CoreRuntime::Js, &js_forms[..]),
            (CoreRuntime::Py, &py_forms[..]),
            (CoreRuntime::C, &c_forms[..]),
            (CoreRuntime::Go, &go_forms[..]),
        ] {
            cases.extend(forms.iter().map(|form| (runtime, *form)));
        }
        for (runtime, main_rs) in cases {
            let dir = krate(PACKAGE, main_rs);
            let found = check(dir.path(), Origin::PartialCore(runtime))
                .unwrap_err()
                .join("\n");
            assert!(
                found.contains("부분 변환 core"),
                "{runtime}: {main_rs}: {found}"
            );
            let converted = check(dir.path(), Origin::Converted(runtime));
            assert!(converted.is_ok(), "{main_rs}: {converted:?}");
        }
    }

    /// Each refusal says what it refused (issue #99, Momus on PR #100: the
    /// rules' `use crate::env::{..}` was reported as the macro `env!`).
    #[test]
    fn each_partial_core_refusal_names_its_kind() {
        for (main_rs, want) in [
            (
                "use crate::env::{clamp};\n",
                "모듈 경로·use 이름입니다: env ",
            ),
            (
                "pub fn f() -> &'static str { env!(\"HOME\") }\n",
                "매크로입니다: env! ",
            ),
            ("use std::println as say;\n", "매크로입니다: println! "),
            (
                "pub fn f() -> bool { std::path::Path::new(\"x\").metadata().is_ok() }\n",
                "메서드입니다: .metadata() ",
            ),
            (
                "#[no_mangle]\npub extern \"C\" fn w() {}\n",
                "속성입니다: #[no_mangle] ",
            ),
        ] {
            let dir = krate(PACKAGE, main_rs);
            let found = check(dir.path(), Origin::PartialCore(CoreRuntime::Js))
                .unwrap_err()
                .join("\n");
            assert!(
                found.contains(&format!(
                    "src/main.rs: 부분 변환 core에서 쓸 수 없는 {want}"
                )),
                "{main_rs}: {found}"
            );
        }
        let dir = krate(PACKAGE, "use crate::env::{clamp};\n");
        let found = check(dir.path(), Origin::PartialCore(CoreRuntime::Js))
            .unwrap_err()
            .join("\n");
        assert!(!found.contains("매크로"), "{found}");
    }

    /// The rules give no module or module-level item a name the partial
    /// core check refuses in a `use` they write: `env` (`env.ts`) and a
    /// project function `exists` take other names, by the language's
    /// runtime (issue #99, Momus on PR #100).
    #[test]
    fn a_core_runtime_reserves_what_it_refuses() {
        for runtime in RUNTIMES {
            for name in ["env", "stdout", "exists", "metadata", "println", "rt_x"] {
                assert!(runtime.reserves(name), "{runtime} {name}");
            }
            assert!(!runtime.reserves("clamp"), "{runtime}");
        }
        assert!(CoreRuntime::Py.reserves("print") && !CoreRuntime::Js.reserves("argparse"));
        assert!(CoreRuntime::C.reserves("fopen") && !CoreRuntime::Py.reserves("fopen"));
    }

    /// A partial core holds its own runtime's files only (issue #99,
    /// Argus's replay core on PR #100: a TS core with `src/c.rs`, the C
    /// runtime byte for byte, read the function comparison's `calls.json`
    /// through it, which the TS list does not name). Every other runtime
    /// file is refused, as rustport wrote it or not.
    #[test]
    fn a_partial_core_holds_no_other_language_runtime() {
        let mut files: Vec<(CoreRuntime, &str, &str)> = vec![
            (CoreRuntime::Js, RUNTIME_JS_PATH, RUNTIME_JS),
            (CoreRuntime::C, RUNTIME_C_PATH, RUNTIME_C),
        ];
        files.extend(RUNTIME_PY.iter().map(|(p, t)| (CoreRuntime::Py, *p, *t)));
        files.extend(RUNTIME_GO.iter().map(|(p, t)| (CoreRuntime::Go, *p, *t)));
        files.extend(RUNTIME_JVM.iter().map(|(p, t)| (CoreRuntime::Jvm, *p, *t)));
        for planned in RUNTIMES {
            for (owner, path, text) in &files {
                let dir = krate(PACKAGE, "pub fn f() -> i64 { 1 }\n");
                let file = dir.path().join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
                let checked = check(dir.path(), Origin::PartialCore(planned));
                if *owner == planned {
                    assert!(checked.is_ok(), "{planned} {path}: {checked:?}");
                } else {
                    let found = checked.unwrap_err().join("\n");
                    assert!(
                        found.contains(&format!(
                            "{path}: 부분 변환 core에는 계획한 언어({planned})의 런타임 파일만"
                        )),
                        "{planned} {path}: {found}"
                    );
                }
            }
        }
    }

    /// No partial core of Java or Kotlin passes, not even an empty one:
    /// what it may not name of the runtime is on no list.
    #[test]
    fn a_partial_core_planned_with_the_jvm_runtime_is_refused() {
        let dir = krate(PACKAGE, "pub fn f() -> i64 { 1 }\n");
        assert_eq!(
            check(dir.path(), Origin::PartialCore(CoreRuntime::Jvm)).unwrap_err(),
            [
                "Java와 Kotlin은 부분 변환을 지원하지 않습니다(런타임에서 core가 쓰면 안 되는 이름의 목록이 없습니다)"
            ]
        );
        assert!(check(dir.path(), Origin::PartialCore(CoreRuntime::Go)).is_ok());
        assert!(check(dir.path(), Origin::Converted(CoreRuntime::Jvm)).is_ok());
    }

    /// What a partial core keeps: fields, locals and its own functions with
    /// those names, the runtime's other functions, `write!` to a `String`,
    /// and its runtime files as rustport writes them (which use all of
    /// it). A runtime file changed by a byte is refused.
    #[test]
    fn a_partial_core_keeps_names_that_reach_nothing() {
        let body = "pub struct R { pub stdout: String, pub exit: i64, pub env: Vec<u8> }\nfn print(n: i64) -> i64 { n }\npub fn f(r: &R, exists: bool) -> String {\n    let stdin = r.stdout.len() as i64 + r.exit + print(2);\n    let mut s = String::new();\n    let _ = write!(s, \"{stdin}{exists}{}\", r.env.len());\n    let _ = HashMap::<u8, u8>::new();\n";
        let js = format!(
            "use std::collections::HashMap;\nuse std::fmt::Write;\nmod js;\nuse crate::js as rt;\n{body}    s + &rt::trim(\" x \") + &js::number_to_string(1.0)\n}}\n"
        );
        let py = format!(
            "use std::collections::HashMap;\nuse std::fmt::Write;\nmod py;\n{body}    s + &py::repr_str(\"a\")\n}}\n"
        );
        let js_files: Vec<(&str, &str)> = vec![(RUNTIME_JS_PATH, RUNTIME_JS)];
        let py_files: Vec<(&str, &str)> = RUNTIME_PY.to_vec();
        for (runtime, main_rs, files) in [
            (CoreRuntime::Js, js, js_files),
            (CoreRuntime::Py, py, py_files),
        ] {
            let dir = krate(PACKAGE, &main_rs);
            for (path, text) in &files {
                let file = dir.path().join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            let origin = Origin::PartialCore(runtime);
            assert_eq!(
                check(dir.path(), origin),
                check(dir.path(), Origin::Converted(runtime))
            );
            assert!(check(dir.path(), origin).is_ok(), "{runtime}");
            let (first, text) = files[0];
            fs::write(dir.path().join(first), format!("{text}\n")).unwrap();
            let found = check(dir.path(), origin).unwrap_err().join("\n");
            assert!(
                found.contains(&format!("{first}: 부분 변환 core의 런타임 파일은")),
                "{found}"
            );
            // A whole conversion's runtime is held to the same bytes
            // (issue #101).
            let found = check(dir.path(), Origin::Converted(runtime))
                .unwrap_err()
                .join("\n");
            assert!(
                found.contains(&format!("{first}: 변환한 크레이트의 런타임 파일은")),
                "{found}"
            );
        }
    }

    /// Every public function or method of each runtime (TS, Python, C, Go)
    /// that reaches the process, the environment, the standard streams or
    /// files (directly, or through another function of the same runtime) is
    /// refused in a partial core of that runtime by its name or its module,
    /// or is a method of a value only refused functions make. A new such
    /// function fails here until its runtime's list
    /// ([`CoreRuntime::refused_names`]) has it.
    #[test]
    fn a_partial_core_reaches_no_runtime_io() {
        // Functions that touch a file or a stream only through a value
        // that only refused functions make, by type (a method) or module
        // (a free function). Python: `TextIO`'s reading and writing (a
        // `TextIO` from `open`, `rt_open_write` or a standard stream;
        // `from_text` makes one in memory). C: a `File`'s flush (from
        // `fopen` or a standard stream). Go: an `os::File`'s reading and
        // writing (from `open`, `rt_create`, `rt_open_file` or a standard
        // stream), and `bufio`'s and `io`'s, which read and write the reader
        // or writer they are given (a `strings::Reader` or a `Builder` in
        // memory); `flag::FlagSet`'s (only `flag`, refused, makes one).
        const MADE_BY_REFUSED: &[(&str, &str)] = &[
            ("TextIO", "read"),
            ("TextIO", "readline"),
            ("TextIO", "lines"),
            ("TextIO", "write"),
            ("TextIO", "name"),
            ("TextIO", "flush"),
            ("TextIO", "close"),
            ("File", "flush"),
            ("File", "read"),
            ("File", "write"),
            ("File", "write_string"),
            ("Scanner", "scan"),
            ("Reader", "read"),
            ("Reader", "read_rune"),
            ("Reader", "read_string"),
            ("Writer", "flush"),
            ("Writer", "write"),
            ("Writer", "write_byte"),
            ("Writer", "write_rune"),
            ("Writer", "write_string"),
            ("io", "read"),
            ("io", "read_all"),
            ("io", "write"),
            ("io", "write_string"),
            ("Box", "read"),
            ("Box", "write"),
            ("Box", "write_string"),
            ("Rc", "write"),
            ("Rc", "write_string"),
            ("FlagSet", "string"),
            ("FlagSet", "int"),
            ("FlagSet", "bool"),
            ("FlagSet", "float64"),
            ("FlagSet", "string_var"),
            ("FlagSet", "int_var"),
            ("FlagSet", "bool_var"),
            ("FlagSet", "float64_var"),
            ("FlagSet", "print_defaults"),
            ("FlagSet", "parse"),
            ("Output", "write"),
        ];
        let modules = |files: &[(&str, &'static str)], dir: &str| -> Vec<(String, &'static str)> {
            files
                .iter()
                .map(|(path, text)| {
                    let module = path
                        .strip_prefix(dir)
                        .and_then(|p| p.strip_suffix(".rs"))
                        .unwrap_or("");
                    (module.to_string(), *text)
                })
                .collect()
        };
        let runtimes = [
            (CoreRuntime::Js, vec![(String::new(), RUNTIME_JS)], 8),
            (CoreRuntime::Py, modules(RUNTIME_PY, "src/py/"), 10),
            (CoreRuntime::C, vec![(String::new(), RUNTIME_C)], 8),
            (CoreRuntime::Go, modules(RUNTIME_GO, "src/go/"), 3),
        ];
        let mut uncovered = Vec::new();
        let mut counts = Vec::new();
        for (runtime, sources, at_least) in runtimes {
            let mut seen = 0;
            for item in runtime_io(&sources, MADE_BY_REFUSED) {
                seen += 1;
                let key = item
                    .owner
                    .as_deref()
                    .or(item.modules.last().map(String::as_str))
                    .unwrap_or("");
                let covered = item.modules.iter().any(|m| runtime.refuses(m))
                    || runtime.refuses(&item.name)
                    || MADE_BY_REFUSED.contains(&(key, item.name.as_str()));
                if !covered {
                    uncovered.push(format!(
                        "{runtime}: {}{}{}",
                        item.modules
                            .iter()
                            .map(|m| format!("{m}::"))
                            .collect::<String>(),
                        item.owner.map(|o| format!("{o}::")).unwrap_or_default(),
                        item.name
                    ));
                }
            }
            counts.push((runtime, seen, at_least));
        }
        assert!(uncovered.is_empty(), "{uncovered:#?}");
        // The sweep sees each runtime's I/O at all.
        for (runtime, seen, at_least) in counts {
            assert!(seen >= at_least, "{runtime}: {seen}");
        }
    }

    /// The I/O sweep finds a function using another name for `std::fs` (the
    /// Go runtime's `use std::fs as sfs`), `File::open` and a renamed
    /// `OpenOptions` (issue #99, Argus on PR #100's second review); not one
    /// doing none of them. Before, the sweep saw `fs` only by that word, so
    /// the Go runtime's `os::open` and `os::read_file` were covered by the
    /// refused list alone.
    #[test]
    fn the_runtime_io_sweep_sees_renamed_io_modules_and_file_types() {
        let text = "use std::fs as sfs;\nuse std::fs::File;\nuse std::fs::OpenOptions as Opts;\n\
                    pub fn a(p: &str) -> bool { sfs::read(p).is_ok() }\n\
                    pub fn b(p: &str) -> bool { File::open(p).is_ok() }\n\
                    pub fn c(p: &str) -> bool { Opts::new().read(true).open(p).is_ok() }\n\
                    pub fn e(x: i64) -> i64 { x + 1 }\n";
        let found: Vec<String> = runtime_io(&[(String::from("os"), text)], &[])
            .into_iter()
            .map(|item| item.name)
            .collect();
        assert_eq!(found, ["a", "b", "c"]);
    }

    /// The partial core check on n functions, each naming a field, a local,
    /// a bare call and a path with refused names around it, in a module of
    /// n `use` items: n = 2000 and 4000, 4000 within four times 2000 plus a
    /// second (one pass over the tokens, the lists are fixed).
    #[test]
    fn a_partial_core_check_of_2000_functions_runs_in_time() {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let mut main_rs = String::from("pub struct R { pub stdout: String, pub exit: i64 }\n");
            for i in 0..n {
                main_rs.push_str(&format!(
                    "use crate::m{i}::g{i};\npub fn f{i}(r: &R, env: i64) -> i64 {{\n    let stdin = r.stdout.len() as i64 + r.exit + env;\n    stdin + g{i}(1) + crate::m{i}::h{i}(2)\n}}\n"
                ));
            }
            let dir = krate(PACKAGE, &main_rs);
            let started = std::time::Instant::now();
            let checked = check(dir.path(), Origin::PartialCore(CoreRuntime::Js));
            took.push(started.elapsed().as_secs_f64());
            assert!(checked.is_ok(), "{checked:?}");
        }
        assert!(
            took[1] < 4.0 * took[0] + 1.0,
            "n=2000 {:.3}s, n=4000 {:.3}s",
            took[0],
            took[1]
        );
    }

    /// A public function of a runtime that reaches I/O.
    struct IoItem {
        /// Enclosing modules (the file's, then `mod` items).
        modules: Vec<String>,
        /// The `impl` type of a method or associated function.
        owner: Option<String>,
        name: String,
    }

    /// The public functions and methods of `sources` ((module, text)) that
    /// reach I/O: a path through `fs`, `env` or `process` (or another name
    /// for one, `use std::fs as sfs`), `File::open`, `create` or `options`,
    /// `OpenOptions`, a standard stream, a printing macro, a file query on
    /// a path (`.exists()`), or
    /// a call of another such function of the same sources (a method by
    /// `.name(` or `Type::name(`, any other by name). Calling one of the
    /// `inert` functions ((type, name) for a method, (module, name) for a
    /// free function) does not count.
    fn runtime_io(sources: &[(String, &str)], inert: &[(&str, &str)]) -> Vec<IoItem> {
        use quote::ToTokens;
        use std::collections::BTreeSet;
        use syn::visit::Visit;
        struct Fn {
            modules: Vec<String>,
            owner: Option<String>,
            name: String,
            public: bool,
            method: bool,
            body: Vec<String>,
        }
        struct Walk {
            modules: Vec<String>,
            owner: Option<String>,
            fns: Vec<Fn>,
        }
        impl Walk {
            fn add(
                &mut self,
                vis: &syn::Visibility,
                sig: &syn::Signature,
                block: &syn::Block,
                in_trait_impl: bool,
            ) {
                let body = block.to_token_stream().to_string();
                self.fns.push(Fn {
                    modules: self.modules.clone(),
                    owner: self.owner.clone(),
                    name: sig.ident.to_string(),
                    public: in_trait_impl || matches!(vis, syn::Visibility::Public(_)),
                    method: sig.receiver().is_some(),
                    body: body.split_whitespace().map(str::to_string).collect(),
                });
            }
        }
        impl<'ast> Visit<'ast> for Walk {
            fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
                let test = m
                    .attrs
                    .iter()
                    .any(|a| a.to_token_stream().to_string().contains("test"));
                if !test {
                    self.modules.push(m.ident.to_string());
                    syn::visit::visit_item_mod(self, m);
                    self.modules.pop();
                }
            }
            fn visit_item_impl(&mut self, i: &'ast syn::ItemImpl) {
                let owner = match &*i.self_ty {
                    syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
                    _ => None,
                };
                let saved = std::mem::replace(&mut self.owner, owner);
                for item in &i.items {
                    if let syn::ImplItem::Fn(f) = item {
                        self.add(&f.vis, &f.sig, &f.block, i.trait_.is_some());
                    }
                }
                self.owner = saved;
            }
            fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
                self.add(&f.vis, &f.sig, &f.block, false);
            }
        }
        let mut walk = Walk {
            modules: Vec::new(),
            owner: None,
            fns: Vec::new(),
        };
        // Other names for the I/O modules and file types (`use std::fs as
        // sfs;` in the Go runtime, at any level), so `sfs::File::open`
        // counts as `fs` (issue #99, Argus on PR #100's second review).
        let mut aliases: std::collections::BTreeMap<String, String> = Default::default();
        for (module, text) in sources {
            walk.modules = if module.is_empty() {
                Vec::new()
            } else {
                vec![module.clone()]
            };
            let file = syn::parse_file(text).unwrap();
            let tokens: Vec<String> = file
                .to_token_stream()
                .to_string()
                .split_whitespace()
                .map(str::to_string)
                .collect();
            for w in tokens.windows(3) {
                if w[1] == "as"
                    && matches!(
                        w[0].as_str(),
                        "fs" | "env" | "process" | "File" | "OpenOptions"
                    )
                {
                    aliases.insert(w[2].clone(), w[0].clone());
                }
            }
            walk.visit_file(&file);
        }
        let direct = |t: &[String], i: usize| {
            let word = aliases.get(&t[i]).map_or(t[i].as_str(), String::as_str);
            let prev = i.checked_sub(1).map(|j| t[j].as_str());
            let next = t.get(i + 1).map(String::as_str);
            let after = t.get(i + 2).map(String::as_str);
            (matches!(word, "fs" | "env" | "process") && (prev == Some("::") || next == Some("::")))
                || (word == "File"
                    && next == Some("::")
                    && matches!(after, Some("open" | "create" | "create_new" | "options")))
                || word == "OpenOptions"
                || (matches!(word, "stdout" | "stderr" | "stdin") && prev == Some("::"))
                || (matches!(word, "print" | "println" | "eprint" | "eprintln" | "dbg")
                    && next == Some("!"))
                || (matches!(
                    word,
                    "exists"
                        | "is_file"
                        | "is_dir"
                        | "try_exists"
                        | "metadata"
                        | "read_dir"
                        | "canonicalize"
                ) && prev == Some("."))
        };
        let mut io: Vec<bool> = walk
            .fns
            .iter()
            .map(|f| (0..f.body.len()).any(|i| direct(&f.body, i)))
            .collect();
        // An inert entry names a method by its type, a free function by
        // its module.
        let is_inert = |f: &Fn| {
            let key = f
                .owner
                .as_deref()
                .or(f.modules.last().map(String::as_str))
                .unwrap_or("");
            inert.contains(&(key, f.name.as_str()))
        };
        loop {
            let free: BTreeSet<&str> = walk
                .fns
                .iter()
                .zip(&io)
                .filter(|(f, io)| **io && !f.method && !is_inert(f))
                .map(|(f, _)| f.name.as_str())
                .collect();
            let methods: BTreeSet<&str> = walk
                .fns
                .iter()
                .zip(&io)
                .filter(|(f, io)| **io && f.method && !is_inert(f))
                .map(|(f, _)| f.name.as_str())
                .collect();
            let mut changed = false;
            for (k, f) in walk.fns.iter().enumerate() {
                if io[k] {
                    continue;
                }
                let calls = (0..f.body.len()).any(|i| {
                    let word = f.body[i].as_str();
                    let prev = i.checked_sub(1).map(|j| f.body[j].as_str());
                    let next = f.body.get(i + 1).map(String::as_str);
                    (free.contains(word) && prev != Some(".") && next == Some("("))
                        || (methods.contains(word) && matches!(prev, Some(".") | Some("::")))
                });
                if calls {
                    io[k] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        walk.fns
            .into_iter()
            .zip(io)
            .filter(|(f, io)| *io && f.public)
            .map(|(f, _)| IoItem {
                modules: f.modules,
                owner: f.owner,
                name: f.name,
            })
            .collect()
    }
}
