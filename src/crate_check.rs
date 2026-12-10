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
use crate::skeleton::{RUNTIME_C_PATH, RUNTIME_GO, RUNTIME_JS_PATH, RUNTIME_PY};

/// Crates a checked crate may depend on (from crates.io).
pub const ALLOWED_CRATES: &[&str] = &["clap", "serde", "serde_json", "regex", "indexmap"];

/// What a crate may name after `process::`: ending itself with an exit code.
/// Starting other programs (`Command`, `Stdio`, `Child`, `CommandExt`) is
/// refused.
pub const ALLOWED_PROCESS_ITEMS: &[&str] = &["ExitCode", "exit", "abort", "Termination"];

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
    /// A crate `convert` wrote. Outside its runtime files (`src/js.rs`,
    /// `src/py.rs`, `src/py/`) only the rules and the model wrote it, and
    /// it may not name a `fs` module: files go through the runtime, so
    /// the answer check sees every write of the program that later runs
    /// unconfined (`docs/sandbox.md`).
    Converted,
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
        match text.parse::<TokenStream>() {
            Ok(tokens) => {
                let mut scan = Scan {
                    file: rel,
                    problems: &mut problems,
                    unsafe_count: 0,
                    refuse_fs: origin == Origin::Converted && !is_runtime_file(rel),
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
    rel == RUNTIME_JS_PATH
        || rel == RUNTIME_C_PATH
        || RUNTIME_PY.iter().any(|(path, _)| *path == rel)
        || RUNTIME_GO.iter().any(|(path, _)| *path == rel)
}

struct Scan<'a> {
    file: &'a str,
    problems: &'a mut Vec<String>,
    unsafe_count: usize,
    /// A converted crate outside its runtime files: no `fs` module.
    refuse_fs: bool,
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
        let refuse = |scan: &mut Self, what: &str| {
            scan.problems.push(format!(
                "{}: std::process에서는 {}만 쓸 수 있습니다(다른 프로그램 실행 금지): process{what}",
                scan.file,
                ALLOWED_PROCESS_ITEMS.join(", ")
            ));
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
                if !ALLOWED_PROCESS_ITEMS.contains(&item.as_str()) {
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
                            after_as
                                || i == "self"
                                || i == "as"
                                || ALLOWED_PROCESS_ITEMS.contains(&i.as_str())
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
    /// the runtime files themselves.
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
            let found = check(dir.path(), Origin::Converted).unwrap_err().join("\n");
            assert!(
                found.contains(
                    "src/main.rs: 변환된 크레이트는 런타임 파일 밖에서 std::fs를 쓸 수 없습니다"
                ),
                "{main_rs}: {found}"
            );
            assert!(check(dir.path(), Origin::Given).is_ok(), "{main_rs}");
        }
        // The runtime files, and a field, method or local named fs.
        let dir = krate(
            PACKAGE,
            "use std::collections::HashMap;\nmod py;\nmod js;\nstruct S { fs: u8 }\nfn main() { let fs = S { fs: 1 }; let _ = (fs.fs, HashMap::<u8, u8>::new()); }\n",
        );
        fs::write(
            dir.path().join("src/js.rs"),
            "pub fn r() { let _ = std::fs::read(\"x\"); }\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("src/py.rs"),
            "pub mod csv;\npub fn r() { let _ = std::fs::read(\"x\"); }\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src/py")).unwrap();
        fs::write(
            dir.path().join("src/py/csv.rs"),
            "use std::fs::File;\npub fn r() { let _ = File::open(\"x\"); }\n",
        )
        .unwrap();
        assert_eq!(
            check(dir.path(), Origin::Converted),
            Ok(Checked {
                dependencies: vec![],
                unsafe_count: 0
            })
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
}
