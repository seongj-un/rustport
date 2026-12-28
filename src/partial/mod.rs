//! Partial conversion (stage 5, `docs/partial.md`): the user picks some
//! functions of a project, rustport moves those (and the project functions
//! they call) to Rust, and the rest of the original calls them.
//!
//! - [`suggest`]: which functions to move, with a score from a confined
//!   profile of the sample's cases and the reasons for every function left
//!   out. The judging is the same for every language; the facts come from a
//!   language's own script (Python: `frontends/python/partial_facts.py`).
//! - `convert --partial`: the `core` crate (the skeleton of the chosen
//!   functions; the model fills it under the stage 1-4 rules, forbidding
//!   `unsafe`), the `bind` crate the rules write ([`bind_py`]) and a copy of
//!   the original whose chosen functions call into Rust.
//! - `compare --partial`: the cases on the linked program, the chosen
//!   functions on the arguments the cases gave them, and the timings.

pub mod bind_py;
pub mod c;
pub mod compare;
pub mod convert;
pub mod core_crate;
pub mod fill;
pub mod records;
pub mod suggest;
pub mod ts;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::frontend;
use crate::lang::Lang;
use crate::text::{escape_controls, show_path};

/// The selection file `convert --partial` takes and writes.
pub const SELECTION_FILE: &str = "rustport-partial.toml";
/// What `convert --partial` decided, which `compare --partial` rebuilds
/// the bind crate from and checks.
pub const PLAN_FILE: &str = "rustport-partial.json";
/// `suggest`'s answer.
pub const SUGGEST_FILE: &str = "rustport-suggest.json";
/// `compare --partial`'s report, in the partial folder.
pub const REPORT_FILE: &str = "rustport-partial-report.json";
/// What the fill of `convert --partial` did (stage 5B): the conditions of
/// acceptance, each function, the model calls and the speed.
pub const FILL_REPORT_FILE: &str = "rustport-partial-fill.json";

/// Whether `s` is a name as the rules write it in Rust: a keyword is raw
/// (`r#type`, `r#match`).
fn rust_ident(s: &str) -> bool {
    let s = s.strip_prefix("r#").unwrap_or(s);
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// What `partial_facts.py` (and, in the same shape, `partial_facts.mjs`)
/// says about a project.
#[derive(Debug, Clone, Deserialize)]
pub struct Facts {
    pub python: String,
    pub modules: Vec<String>,
    /// Per module (`main.py`), the first line that runs code when it is
    /// imported, outside `if __name__ == "__main__":`.
    #[serde(default)]
    pub runs_at_import: BTreeMap<String, u32>,
    pub functions: Vec<FunctionFacts>,
    /// Every module-level class.
    #[serde(default)]
    pub classes: Vec<ClassFacts>,
    /// The names module-level code binds on a project class
    /// (`Cls.name = f`, `setattr(Cls, "name", f)`): methods put on it from
    /// outside its body, what they do not known (Argus's second review of
    /// PR #97).
    #[serde(default)]
    pub attached_methods: Vec<String>,
    /// What the bodies of classes hold besides fields and methods, by class
    /// id: once for the class, its methods name it
    /// ([`FunctionFacts::class_values`]; issue #108). Facts without the
    /// table are of another version and are refused: read as empty, every
    /// such class would hold nothing. TypeScript's is always empty.
    pub class_values: BTreeMap<String, ClassValues>,
    pub errors: Vec<String>,
}

/// What the bodies of a class and of the project classes it derives from
/// hold besides fields, methods, class-level constants and docstrings
/// (`d = Desc()`, `EMIT = print`), and what runs when their objects are
/// read or changed (`__getattr__` and its like, a class decorator but
/// `dataclass`; issue #108). Reading, changing or calling through the
/// object runs code no fact names (Argus's fourth review of PR #97).
#[derive(Debug, Clone, Deserialize)]
pub struct ClassValues {
    /// The first few by line, (line, `rel:Class.name`, `rel:Class
    /// @decorator`); `*` when the bases were too many to walk.
    pub first: Vec<(u32, String)>,
    /// How many there are, those in `first` included.
    pub count: usize,
}

/// One module-level class, as `partial_facts.py` reads it: whether its
/// instances are their fields alone (a dataclass or a NamedTuple the
/// boundary can make again from them).
#[derive(Debug, Clone, Deserialize)]
pub struct ClassFacts {
    /// `geom.py:Point`.
    pub id: String,
    pub file: String,
    pub name: String,
    pub line: u32,
    /// `dataclass`, `named_tuple` or `class`.
    pub kind: String,
    /// The `@dataclass(...)` options (`frozen`, `slots`, ...).
    #[serde(default)]
    pub options: BTreeMap<String, serde_json::Value>,
    /// The fields, in order (dataclass fields, NamedTuple fields).
    pub fields: Vec<String>,
    /// Why its instances are not their fields alone; empty for a record.
    pub why_not: Vec<String>,
}

impl ClassFacts {
    /// A dataclass or NamedTuple with nothing against it (its fields'
    /// types are checked against the core struct: `records`).
    pub fn is_record(&self) -> bool {
        matches!(self.kind.as_str(), "dataclass" | "named_tuple") && self.why_not.is_empty()
    }
}

/// One function, as `partial_facts.py` reads it.
#[derive(Debug, Clone, Deserialize)]
pub struct FunctionFacts {
    /// `textcore.py:near_pairs`, `minifw.py:App.handle`.
    pub id: String,
    pub file: String,
    pub name: String,
    pub qualname: String,
    pub line: u32,
    /// The first line of the definition, decorators included (cProfile's
    /// line of the function).
    pub code_line: u32,
    pub end_line: u32,
    pub lines: u32,
    pub decorators: Vec<String>,
    pub params: Vec<ParamFacts>,
    pub method: bool,
    pub is_async: bool,
    pub generator: bool,
    pub nested: bool,
    pub one_line: bool,
    pub loop_depth: u32,
    /// Project functions it calls, by id.
    pub calls: Vec<String>,
    /// Project classes it names.
    pub classes: Vec<String>,
    /// Outside modules it names, by top-level name.
    pub external: Vec<String>,
    pub builtins: Vec<String>,
    pub reads_state: Vec<String>,
    /// The module-level names and classes it uses whose value has a string
    /// no Rust `String` holds (Python's `"\ud800"`), in it or through
    /// another such name (issue #135).
    #[serde(default)]
    pub surrogates: Vec<String>,
    pub writes_state: Vec<String>,
    pub mutated_params: Vec<String>,
    /// The module state it reads that some code changes.
    pub reads_changing_state: Vec<String>,
    /// What it returns that crosses back as another kind (`tuple[T,
    /// ...]`, `frozenset`).
    #[serde(default)]
    pub return_shapes: Vec<String>,
    /// A method's class (`geom.py:Point`); None for a module-level
    /// function.
    #[serde(default)]
    pub owner: Option<String>,
    /// A method's kind: `method`, `static`, `class`, `property` or
    /// `setter` (a property's setter or deleter).
    #[serde(default)]
    pub method_kind: Option<String>,
    /// A method name Python mangles (`__x`).
    #[serde(default)]
    pub mangled: bool,
    /// Its class defines the name twice (a property and its setter).
    #[serde(default)]
    pub duplicate: bool,
    /// The method changes its own object (`self.x = ..`).
    #[serde(default)]
    pub mutates_self: bool,
    /// The methods it calls could not all be told (`calls` may miss some).
    #[serde(default)]
    pub methods_unresolved: bool,
    /// Uses of a method name a builtin value has on an object no static
    /// fact settles (`entry.get(k)`): (end line, end column, name, a call
    /// rather than the name taken), judged by what the cases called there
    /// (`suggest::deferred_reasons`).
    #[serde(default)]
    pub deferred: Vec<(u32, u32, String, bool)>,
    /// The module-level names it reads that a call made whose callee no
    /// static fact settles (`X = (lambda: f)()`): what reading them uses
    /// is not known. A name an outside module's, a builtin's or a project
    /// function's call made adds that module, builtin or call to the
    /// lists above (Momus's second review of PR #97).
    #[serde(default)]
    pub made_unknown: Vec<String>,
    /// Calls of what no static fact settles, (line, callee text): a
    /// parameter or other local called by its bare name (`out(k)`, with a
    /// default `print`), a call's result, an item or a lambda (`fs[0](k)`),
    /// a name nothing binds. What they call is not known (Argus's third
    /// review of PR #97).
    #[serde(default)]
    pub unknown_calls: Vec<(u32, String)>,
    /// The project functions making the classes it makes runs (`Tally()`:
    /// `__new__`, `__init__`, `__post_init__` of the class and its project
    /// bases), by id; `*` when the bases were too many to walk (Argus's
    /// third review of PR #97).
    #[serde(default)]
    pub makes: Vec<String>,
    /// For a method of a class in [`Facts::class_values`]: that class's id,
    /// else null. Without the key the facts are refused (serde alone reads
    /// a missing `Option` as `None`): the method would lose its class's
    /// values unseen (security review of PR #130).
    #[serde(deserialize_with = "Option::deserialize")]
    pub class_values: Option<String>,
}

/// A parameter: `positional`, `keyword_only`, `var_positional` or
/// `var_keyword`.
#[derive(Debug, Clone, Deserialize)]
pub struct ParamFacts {
    pub name: String,
    pub kind: String,
    pub default: bool,
}

/// Runs `partial_facts.py` on `src`, confined.
pub fn read_facts(src: &Path) -> Result<Facts, Error> {
    let dir = frontend::py_frontend_dir();
    let script = dir.join("partial_facts.py");
    if !script.is_file() {
        return Err(Error::failed(format!(
            "부분 변환 분석 스크립트가 없습니다: {}",
            show_path(&script)
        )));
    }
    let text = frontend::run_tool(
        "Python 부분 변환 분석",
        "python3",
        &dir,
        src,
        |src, _| {
            vec![
                "python3".into(),
                "-I".into(),
                "-B".into(),
                script.clone().into(),
                src.into(),
            ]
        },
        None,
        &[],
    )?;
    serde_json::from_str(&text)
        .map_err(|e| Error::failed(format!("부분 변환 분석 결과를 읽지 못했습니다: {e}")))
}

/// Stops a partial conversion of a language it does not take, before the
/// project is read.
pub fn check_lang(lang: Lang) -> Result<(), Error> {
    match lang {
        Lang::Ts | Lang::Python | Lang::C => Ok(()),
        Lang::Go | Lang::Java | Lang::Kotlin => Err(Error::usage(format!(
            "부분 변환(suggest, convert --partial, compare --partial)은 TypeScript, Python, C만 받습니다: {lang}"
        ))),
    }
}

/// The functions a `--partial` value names: a `rustport-partial.toml`
/// (`functions = ["file.py:name", ...]`) or ids separated by commas.
pub fn read_selection(value: &str) -> Result<Vec<String>, Error> {
    let path = PathBuf::from(value);
    let ids: Vec<String> = if value.ends_with(".toml") || path.is_file() {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Selection {
            functions: Vec<String>,
        }
        let text = crate::sample::read_toml(&path, SELECTION_FILE)?;
        let parsed: Selection = crate::sample::parse_toml(&path, &text, SELECTION_FILE)?;
        parsed.functions
    } else {
        value
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    if ids.is_empty() {
        return Err(Error::usage(
            "--partial에 고른 함수가 없습니다(suggest가 준 ID를 쉼표로 잇거나 rustport-partial.toml을 주세요)",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for id in &ids {
        let valid = id.split_once(':').is_some_and(|(file, name)| {
            (file.ends_with(".py") || ts::ts_file(file) || c::c_file(file))
                && !name.is_empty()
                && !file.starts_with('/')
        }) && id.len() <= 300
            && !id.chars().any(char::is_control);
        if !valid {
            return Err(Error::usage(format!(
                "--partial의 ID 형식이 아닙니다(파일.py:함수, 파일.py:클래스.메서드, 파일.ts:함수, 파일.c:함수): {}",
                escape_controls(id)
            )));
        }
        if !seen.insert(id.clone()) {
            return Err(Error::usage(format!(
                "--partial에 같은 함수를 두 번 줬습니다: {}",
                escape_controls(id)
            )));
        }
    }
    Ok(ids)
}

/// `rustport-partial.toml` for `ids`.
pub fn selection_toml(ids: &[String], bundle: &[String]) -> String {
    let mut text = String::from(
        "# The functions a partial conversion moves to Rust (docs/partial.md).\n# Give this file to `rustport convert --partial`.\n",
    );
    if !bundle.is_empty() {
        text.push_str("# Moved with them (they call these):");
        for id in bundle {
            text.push_str("\n#   ");
            text.push_str(id);
        }
        text.push('\n');
    }
    text.push_str("functions = [\n");
    for id in ids {
        text.push_str(&format!("    {},\n", toml::Value::String(id.clone())));
    }
    text.push_str("]\n");
    text
}

/// What `convert --partial` decided: the functions the bind crate wraps
/// and the modules the linking code rewrites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub schema_version: u32,
    pub lang: String,
    pub selected: Vec<String>,
    /// Every function the core crate holds (the selection and what it
    /// calls), by id.
    pub bundle: Vec<String>,
    pub functions: Vec<bind_py::BoundFn>,
    /// The records the bind crate converts: every record of the program
    /// (the core keeps each one's struct, so a function's types and a
    /// record's fields find it).
    #[serde(default)]
    pub records: Vec<bind_py::BoundRecord>,
}

/// One module of the linking plan `partial_link.py` reads.
#[derive(Debug, Clone, Serialize)]
pub struct LinkModule {
    pub file: String,
    /// The extension module it imports; none when it only defines records.
    pub extension: Option<String>,
    pub functions: Vec<LinkFunction>,
    /// The records this file defines: the linking code registers each
    /// class right after its class statement (`sys._rustport_classes`).
    pub records: Vec<LinkRecord>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LinkFunction {
    pub id: String,
    pub name: String,
    /// Every parameter, in the function's order (a method's `self` or
    /// `cls` first).
    pub params: Vec<String>,
    /// The keyword-only ones, the last of `params`.
    pub keyword_only: Vec<String>,
    /// A method's class (`Point`).
    pub class: Option<String>,
    pub kind: bind_py::FnKind,
    /// Its name in the extension module.
    pub ext_name: String,
    /// The module global the original Python function is kept under.
    pub original: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LinkRecord {
    pub id: String,
    /// The class name.
    pub name: String,
    /// Its fields' Python names, in order (the int walk of the linking
    /// code reads them).
    pub fields: Vec<String>,
}

impl Plan {
    /// `partial_link.py`'s plan: per file, its functions in plan order and
    /// the records it defines.
    pub fn link_modules(&self) -> Vec<LinkModule> {
        let mut modules: Vec<LinkModule> = Vec::new();
        let mut index: BTreeMap<String, usize> = BTreeMap::new();
        let mut module = |file: &str, modules: &mut Vec<LinkModule>| -> usize {
            *index.entry(file.to_string()).or_insert_with(|| {
                modules.push(LinkModule {
                    file: file.to_string(),
                    extension: None,
                    functions: Vec::new(),
                    records: Vec::new(),
                });
                modules.len() - 1
            })
        };
        for f in &self.functions {
            let i = module(&f.file, &mut modules);
            modules[i].extension = Some(f.extension.clone());
            modules[i].functions.push(LinkFunction {
                id: f.id.clone(),
                name: f.name.clone(),
                params: f.params.iter().map(|p| p.name.clone()).collect(),
                keyword_only: f.keyword_only(),
                class: f.class_name().map(str::to_string),
                kind: f.kind,
                ext_name: f.ext_name(),
                original: f.original_name(),
            });
        }
        for r in &self.records {
            let i = module(&r.file, &mut modules);
            modules[i].records.push(LinkRecord {
                id: r.id.clone(),
                name: r.name.clone(),
                fields: r.fields.iter().map(|f| f.name.clone()).collect(),
            });
        }
        modules
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selections_read_from_ids_and_files() {
        assert_eq!(
            read_selection("a.py:f, pkg/b.py:g").unwrap(),
            vec!["a.py:f".to_string(), "pkg/b.py:g".to_string()]
        );
        for bad in ["", "f", "a.py:", "/etc/a.py:f", "a.txt:f", "a.py:f,a.py:f"] {
            assert!(read_selection(bad).is_err(), "{bad}");
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(SELECTION_FILE);
        let ids = vec![
            "textcore.py:near_pairs".to_string(),
            "x.py:\"q\"".to_string(),
        ];
        std::fs::write(
            &file,
            selection_toml(&ids, &["textcore.py:normalize".to_string()]),
        )
        .unwrap();
        assert_eq!(read_selection(&file.to_string_lossy()).unwrap(), ids);
    }
}
