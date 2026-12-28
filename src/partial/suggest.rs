//! `rustport suggest` (`docs/partial.md`): which functions are worth
//! moving to Rust, and why every other one is left out.
//!
//! The judging is language-independent: a language supplies the facts of
//! each function (Python: `partial_facts.py`), the skeleton's signature
//! (whether its types can cross the boundary) and, for a sample, a confined
//! profile of the cases. A function is a candidate when nothing below
//! leaves it out; its score is the time the cases spent in it (with what
//! it calls) less the boundary's cost for each call.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;

use crate::commands;
use crate::convert::{self, Input};
use crate::error::Error;
use crate::exec;
use crate::frontend;
use crate::fsutil;
use crate::ir::{Item, Program};
use crate::lang::Lang;
use crate::partial::records::{self, Records};
use crate::partial::{ClassValues, Facts, FunctionFacts, SUGGEST_FILE, bind_py, read_facts};
use crate::sample::{self, Sample};
use crate::skeleton::{self, Skeleton, SlotKind};
use crate::text::{escape_controls, show_path};

/// Seconds one call across the Python boundary costs: the linking code,
/// the argument checks, the call and the status tuple. Measured with
/// `compare --partial` on dupfind's reference conversion (docs/partial.md
/// "경계 비용"): its function timing gives `normalize` (one short string in,
/// one out, little work) 0.7 µs per call through the linked function,
/// which is the boundary plus the Rust work, so an upper bound (the Python
/// original: 0.5 µs; python3 3.14.9, 2 vCPU server, the 94 recorded calls
/// repeated for 0.3 s). Rounded up to 1 µs.
pub const PY_BOUNDARY_SECONDS: f64 = 1.0e-6;

/// A function whose boundary cost is at least this share of its time is
/// marked a loss (small and called often).
pub const COSTLY_SHARE: f64 = 0.5;

/// Bundle members listed per function in the JSON (the count is always
/// there): a chain of 2000 calls would otherwise write 2000² ids.
pub const BUNDLE_SHOWN: usize = 50;

/// The most bundle members `suggest` counts per function. Each
/// candidate's bundle is its own walk down the calls, so a chain of n
/// functions would cost n² without a cap; past it the bundle is marked
/// incomplete (such a function is a poor partial conversion anyway).
/// `convert --partial` walks the whole bundle once.
pub const BUNDLE_WALK: usize = 500;

/// Version of `rustport-suggest.json`.
pub const SCHEMA_VERSION: u32 = 1;

/// Python modules a moved function may not name, by the reason.
const IO_MODULES: &[&str] = &[
    "os",
    "sys",
    "io",
    "pathlib",
    "shutil",
    "tempfile",
    "glob",
    "fnmatch",
    "subprocess",
    "logging",
    "fileinput",
    "pickle",
    "shelve",
    "sqlite3",
    "csv",
    "zipfile",
    "tarfile",
    "gzip",
    "bz2",
    "lzma",
    "mmap",
    "signal",
    "threading",
    "multiprocessing",
    "concurrent",
    "atexit",
];
const FRAMEWORK_MODULES: &[&str] = &[
    "fastapi",
    "flask",
    "django",
    "starlette",
    "aiohttp",
    "tornado",
    "bottle",
    "pyramid",
    "falcon",
    "sanic",
    "quart",
    "sqlalchemy",
    "psycopg",
    "psycopg2",
    "pymysql",
    "mysql",
    "redis",
    "pymongo",
    "peewee",
    "tortoise",
    "requests",
    "httpx",
    "urllib",
    "urllib3",
    "http",
    "socket",
    "ssl",
    "smtplib",
    "ftplib",
    "asyncio",
    "grpc",
    "boto3",
    "pydantic",
];
const NONDETERMINISTIC_MODULES: &[&str] = &[
    "random", "secrets", "time", "datetime", "locale", "uuid", "zoneinfo", "calendar",
];
const IO_BUILTINS: &[&str] = &[
    "open",
    "print",
    "input",
    "breakpoint",
    "exit",
    "quit",
    "help",
];
const DYNAMIC_BUILTINS: &[&str] = &[
    "exec",
    "eval",
    "compile",
    "__import__",
    "globals",
    "locals",
    "vars",
    "setattr",
    "delattr",
];
const NONDETERMINISTIC_BUILTINS: &[&str] = &["id", "hash"];

/// `rustport suggest` options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestOptions {
    pub project: PathBuf,
    pub lang: Option<Lang>,
    /// Where the JSON goes (default `rustport-suggest.json` in the working
    /// folder).
    pub out: Option<PathBuf>,
    /// The JSON on stdout instead of the table.
    pub json: bool,
}

/// Why a function is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reason {
    /// `io`, `framework`, `nondeterministic`, `dynamic`, `state`,
    /// `project_class`, `unsupported`, `method`, `mutates_self`,
    /// `method_calls`, `async`, `generator`, `variadic`, `one_line`,
    /// `mutates_args`, `boundary`, `int_range`, `arg_types`,
    /// `return_types`, `returns_argument`, `returns_unchecked`,
    /// `cost_unchecked`, `entry_script`, `unmeasured`, `bundle`.
    pub code: &'static str,
    pub detail: String,
}

impl Reason {
    pub fn new(code: &'static str, detail: impl Into<String>) -> Reason {
        Reason {
            code,
            detail: detail.into(),
        }
    }

    /// Whether a function calling one with this reason is left out too: it
    /// would move with it.
    fn spreads(&self) -> bool {
        matches!(
            self.code,
            "io" | "framework"
                | "nondeterministic"
                | "dynamic"
                | "state"
                | "project_class"
                | "unsupported"
                | "async"
                | "generator"
                | "method"
                // A caller may hand it its own argument (Momus's second
                // review of PR #84: `heap_helper(h, 5)`). Also when it
                // hands a local list, which would be fine: kept simple.
                | "mutates_args"
                // `c.add(p)` in a caller changes the caller's argument.
                | "mutates_self"
                // Its bundle is not known, so neither is a caller's.
                | "method_calls"
        )
    }
}

/// What the cases measured for one function, summed over the cases.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Profile {
    pub calls: u64,
    /// Seconds in the function itself.
    pub own_s: f64,
    /// Seconds with what it calls.
    pub total_s: f64,
}

/// The argument types of one function's calls over the cases.
#[derive(Debug, Clone, Default)]
pub struct ArgTypes {
    /// Calls the cases made.
    pub calls: u64,
    /// Calls whose argument types were written: all of them, unless one
    /// could not be (too large, past the hooks' limit), after which that
    /// case writes no more for the function.
    pub written: u64,
    /// The distinct combinations of those types (one shape per parameter,
    /// as JSON text; [`bind_py::accepts`] reads them).
    pub combos: BTreeSet<String>,
}

/// The values the counted calls of one function passed and returned, and
/// how many of them were properties of objects.
#[derive(Debug, Clone, Copy, Default)]
pub struct CrossingValues {
    pub calls: u64,
    pub values: u64,
    pub fields: u64,
    /// UTF-16 units of the strings and property names (issue #99).
    pub units: u64,
}

/// The cost of one crossing, of each value that crosses it, of each
/// object property and each string unit on top, by language.
#[derive(Debug, Clone, Copy)]
pub struct BoundaryCost {
    pub call_seconds: f64,
    pub value_seconds: f64,
    pub field_seconds: f64,
    pub unit_seconds: f64,
}

/// What the sample's cases showed: cProfile per (file, first line), the
/// functions that saw an `int` beyond i64, the cases' wall time.
#[derive(Debug, Clone, Default)]
pub struct Measured {
    pub profile: BTreeMap<(String, u32), Profile>,
    pub wide_ints: BTreeSet<(String, u32)>,
    /// Per function, the parameters whose argument a call changed in place
    /// (the argument compared before and after the call).
    pub mutated: BTreeMap<(String, u32), BTreeSet<String>>,
    /// Cases whose run reached the hooks' limit of checked values: their
    /// later calls were not checked for wide ints or changed arguments.
    pub partly_checked: Vec<String>,
    /// Per function, the argument types of the cases' calls.
    pub types: BTreeMap<(String, u32), ArgTypes>,
    /// The calls between project functions the cases made, (caller,
    /// callee) by (file, first line): added to the static calls, so a
    /// method reached through a field's field, a local record or an
    /// unannotated argument is in the bundle and its reasons spread
    /// (issue #92).
    pub edges: BTreeSet<((String, u32), (String, u32))>,
    /// Per function, the shapes of what the cases' calls returned (one
    /// per combination).
    pub returns: BTreeMap<(String, u32), ArgTypes>,
    /// The functions that returned an object their arguments reach and
    /// the caller could change.
    pub aliased: BTreeSet<(String, u32)>,
    /// The functions for which a call's check of that could not finish
    /// (its argument or value too large, the run's limit reached).
    pub alias_unchecked: BTreeSet<(String, u32)>,
    /// Per file, the call sites of project code the cases reached, by
    /// where the call ends (line, column).
    pub sites: BTreeMap<String, BTreeSet<(u32, u32)>>,
    /// Cases whose `ints` run left no record (timed out, failed): nothing
    /// the run checks is known, so no function is judged.
    pub ints_missing: Vec<String>,
    /// Per function, the calls whose values were counted and the values
    /// their arguments and results held (each item, field and key one):
    /// what crosses the boundary, for its cost (TypeScript, issue #94).
    pub values: BTreeMap<(String, u32), CrossingValues>,
    /// The functions with a call whose values the run's limit left unknown
    /// (TypeScript, issue #99): with no call counted in [`Self::values`],
    /// their crossing cost is not known.
    pub values_unchecked: BTreeSet<(String, u32)>,
    pub wall_s: f64,
    pub cases: usize,
    pub missing: Vec<String>,
}

/// One function, judged.
#[derive(Debug, Clone, Serialize)]
pub struct Judged {
    pub id: String,
    pub file: String,
    pub name: String,
    pub line: u32,
    pub lines: u32,
    /// Empty for a candidate.
    pub reasons: Vec<Reason>,
    /// The project functions moved with it (what it calls, directly or
    /// not), up to [`BUNDLE_SHOWN`].
    pub bundle: Vec<String>,
    /// At most [`BUNDLE_WALK`].
    pub bundle_size: usize,
    /// False when the walk stopped at [`BUNDLE_WALK`] members.
    pub bundle_complete: bool,
    /// Its lines and its bundle's (as far as counted).
    pub bundle_lines: u64,
    /// The core function's signature the rules wrote.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<Profile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_share: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_call_us: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boundary_s: Option<f64>,
    /// The boundary costs at least [`COSTLY_SHARE`] of its time.
    pub costly: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<usize>,
    /// The loop nesting depth (the order without a profile).
    pub loop_depth: u32,
    /// C: the safety score (docs/partial.md "C"), its own and, for a
    /// candidate, its bundle's; ranks C candidates before the time does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safety: Option<Safety>,
}

/// What a C function gains in memory safety when it moves to Rust.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Safety {
    /// [`SafetyCounts::points`] of `counts`.
    pub points: u32,
    /// Its own and its bundle's counts.
    pub counts: SafetyCounts,
    /// Its own.
    #[serde(skip)]
    pub own: SafetyCounts,
}

/// What the safety score counts in one C function (docs/partial.md "C").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SafetyCounts {
    /// `p + n`, `p - q`, `p++`, `p += n` on pointers.
    pub pointer_arith: u32,
    /// `p[i]` on a pointer (not an array), `*p`, `p->field`.
    pub pointer_access: u32,
    /// `memcpy`, `memmove`, `memset`, `strcpy`, `strcat`, `sprintf` ...
    pub buffer_copies: u32,
    /// `malloc`, `calloc`, `realloc`, `free` ...
    pub memory: u32,
}

impl SafetyCounts {
    /// Points per kind, each kind counted up to [`SAFETY_CAP`] times:
    /// buffer copies and memory management 3, pointer arithmetic 2, a read
    /// or write through a pointer 1.
    pub fn points(&self) -> u32 {
        let c = |n: u32| n.min(SAFETY_CAP);
        3 * c(self.buffer_copies)
            + 3 * c(self.memory)
            + 2 * c(self.pointer_arith)
            + c(self.pointer_access)
    }

    pub fn add(&mut self, other: &SafetyCounts) {
        self.pointer_arith = self.pointer_arith.saturating_add(other.pointer_arith);
        self.pointer_access = self.pointer_access.saturating_add(other.pointer_access);
        self.buffer_copies = self.buffer_copies.saturating_add(other.buffer_copies);
        self.memory = self.memory.saturating_add(other.memory);
    }
}

/// How many of one kind the score counts in a function.
pub const SAFETY_CAP: u32 = 20;

/// Every function judged, candidates first by rank.
#[derive(Debug, Clone)]
pub struct Analysis {
    pub judged: Vec<Judged>,
    pub measured: Option<Measured>,
    /// The program's records, and why each other class is not one.
    pub records: Records,
}

impl Analysis {
    pub fn get(&self, id: &str) -> Option<&Judged> {
        self.judged.iter().find(|j| j.id == id)
    }
}

/// Project classes that are exceptions (`raise AppError(..)` crosses as
/// the class name and message), by id.
fn error_classes(program: &Program) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for module in &program.modules {
        for item in &module.items {
            if let Item::Class(class) = item
                && !class.error_chain.is_empty()
            {
                out.insert(format!("{}:{}", module.file, class.name));
            }
        }
    }
    out
}

/// A core signature, or why the rules wrote none, with the Rust module
/// and the struct of a method.
#[derive(Debug, Clone)]
pub struct Sig {
    pub found: Result<String, String>,
    pub module: String,
    pub owner: Option<String>,
}

impl Sig {
    /// Its parameter and return types across the boundary.
    pub fn boundary(&self, records: &Records) -> Option<Result<bind_py::Boundary, String>> {
        let signature = self.found.as_ref().ok()?;
        Some(bind_py::boundary_of(
            signature,
            &records.resolver(&self.module, self.owner.as_deref()),
        ))
    }
}

/// The core signature of each module-level function and method, by id
/// (`geom.py:Point.dist2` for a method).
fn signatures(skeleton: &Skeleton) -> BTreeMap<String, Sig> {
    let mut out = BTreeMap::new();
    for slot in &skeleton.slots {
        let wanted = match slot.kind {
            SlotKind::Function => slot.owner.is_none(),
            SlotKind::Method => true,
            _ => false,
        };
        if !wanted {
            continue;
        }
        let id = format!("{}:{}", slot.ts_file, slot.ts_name);
        let found = match &slot.signature {
            Some(signature) => Ok(signature.clone()),
            None => Err(slot
                .unmapped
                .clone()
                .unwrap_or_else(|| "타입 힌트도 관찰도 없습니다".to_string())),
        };
        out.insert(
            id,
            Sig {
                found,
                module: slot.module.clone(),
                owner: slot.owner.clone(),
            },
        );
    }
    out
}

/// The module constants (`file.py:NAME`) the full conversion's analysis
/// finds changed in place (`Const::mutated`, the skeleton's `NAME_STATE`),
/// also through another name (`table = REGISTRY; table[k] = v`), which
/// `partial_facts.py` does not follow.
fn shared_state(program: &Program) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for module in &program.modules {
        for item in &module.items {
            if let crate::ir::Item::Const(c) = item
                && c.mutated
            {
                out.insert(format!("{}:{}", module.file, c.name));
            }
        }
    }
    out
}

/// The reasons of one function that are its own. `shared`: see
/// [`shared_state`]; `class_values`: [`Facts::class_values`].
#[allow(clippy::too_many_arguments)]
fn own_reasons(
    f: &FunctionFacts,
    errors: &BTreeSet<String>,
    unsupported: &[(u32, String)],
    signature: Option<&Sig>,
    wide: bool,
    shared: &BTreeSet<String>,
    class_values: &BTreeMap<String, ClassValues>,
    records: &Records,
) -> Vec<Reason> {
    let mut reasons = Vec::new();
    let named = |list: &[&str], used: &[String]| -> Vec<String> {
        used.iter()
            .filter(|u| list.contains(&u.as_str()))
            .cloned()
            .collect()
    };
    let io: Vec<String> = named(IO_BUILTINS, &f.builtins)
        .into_iter()
        .map(|b| format!("{b}()"))
        .chain(named(IO_MODULES, &f.external))
        .collect();
    if !io.is_empty() {
        reasons.push(Reason::new(
            "io",
            format!("파일·입출력에 닿습니다: {}", io.join(", ")),
        ));
    }
    let framework = named(FRAMEWORK_MODULES, &f.external);
    if !framework.is_empty() {
        reasons.push(Reason::new(
            "framework",
            format!(
                "프레임워크·DB·네트워크 모듈을 씁니다: {}",
                framework.join(", ")
            ),
        ));
    }
    let nondeterministic: Vec<String> = named(NONDETERMINISTIC_MODULES, &f.external)
        .into_iter()
        .chain(named(NONDETERMINISTIC_BUILTINS, &f.builtins))
        .collect();
    if !nondeterministic.is_empty() {
        reasons.push(Reason::new(
            "nondeterministic",
            format!(
                "시각·난수·로캘처럼 실행마다 다른 값에 닿습니다: {}",
                nondeterministic.join(", ")
            ),
        ));
    }
    let dynamic = named(DYNAMIC_BUILTINS, &f.builtins);
    if !dynamic.is_empty() {
        reasons.push(Reason::new(
            "dynamic",
            format!(
                "이름을 실행 중에 찾거나 코드를 실행합니다: {}",
                dynamic.join(", ")
            ),
        ));
    }
    if let Some(class) = &f.class_values {
        let mut shown: Vec<String> = Vec::new();
        match class_values.get(class) {
            Some(values) => {
                shown.extend(values.first.iter().map(|(line, name)| {
                    if name == "*" {
                        "기반 클래스가 64개를 넘어 다 보지 못함".to_string()
                    } else {
                        format!("{} ({line}행)", escape_controls(name))
                    }
                }));
                if values.count > values.first.len() {
                    shown.push(format!("외 {}개", values.count - values.first.len()));
                }
            }
            // Not in the table: what it holds is not known either.
            None => shown.push(escape_controls(class)),
        }
        reasons.push(Reason::new(
            "dynamic",
            format!(
                "클래스나 그 기반 클래스에 필드·메서드·상수가 아닌 값, 속성을 읽거나 바꿀 때 도는 메서드(__getattr__ 등), dataclass가 아닌 데코레이터가 있습니다: {}. 객체를 읽거나 바꾸거나 부를 때 무엇이 도는지 알 수 없어 뺍니다",
                shown.join(", ")
            ),
        ));
    }
    if !f.made_unknown.is_empty() {
        let names: Vec<String> = f.made_unknown.iter().map(|n| escape_controls(n)).collect();
        reasons.push(Reason::new(
            "dynamic",
            format!(
                "무엇이 만들었는지 정할 수 없는 모듈 수준 이름을 읽습니다: {}. 그 객체가 무엇에 닿는지 알 수 없어 뺍니다",
                names.join(", ")
            ),
        ));
    }
    if !f.unknown_calls.is_empty() {
        let mut shown: Vec<String> = f
            .unknown_calls
            .iter()
            .take(MAX_SHOWN_CALLS)
            .map(|(line, callee)| format!("{line}행 {}(..)", escape_controls(callee)))
            .collect();
        if f.unknown_calls.len() > MAX_SHOWN_CALLS {
            shown.push(format!("외 {}개", f.unknown_calls.len() - MAX_SHOWN_CALLS));
        }
        reasons.push(Reason::new(
            "dynamic",
            format!(
                "무엇을 부르는지 정할 수 없는 호출이 있습니다(매개변수나 지역 이름, 프로젝트 함수나 builtin이 아닌 값을 담은 모듈 수준 이름, 호출 결과, 항목, 람다를 부르거나, 인자를 부르는 builtin(map, sorted의 key 등)에 그런 값이나 자기 객체를 넘김): {}. 부르는 것이 무엇을 하는지 알 수 없어 뺍니다",
                shown.join(", ")
            ),
        ));
    }
    let state: BTreeSet<&String> = f
        .reads_changing_state
        .iter()
        .chain(&f.writes_state)
        .chain(f.reads_state.iter().filter(|s| shared.contains(*s)))
        .collect();
    if !state.is_empty() {
        let state: Vec<&str> = state.into_iter().map(String::as_str).collect();
        reasons.push(Reason::new(
            "state",
            format!("바뀌는 모듈 상태를 읽거나 씁니다: {}", state.join(", ")),
        ));
    }
    // A record (a dataclass or NamedTuple of boundary fields) moves with
    // its struct; any other project class stays in Python.
    let classes: Vec<String> = f
        .classes
        .iter()
        .filter(|c| !errors.contains(*c) && !records.records.contains_key(*c))
        .map(|c| match records.not.get(c) {
            Some(why) if !why.is_empty() => format!("{c} ({why})"),
            _ => c.clone(),
        })
        .collect();
    if !classes.is_empty() {
        reasons.push(Reason::new(
            "project_class",
            format!(
                "레코드가 아닌 프로젝트 클래스를 씁니다(경계를 넘는 클래스는 필드가 경계 타입인 dataclass·NamedTuple뿐입니다): {}",
                classes.join(", ")
            ),
        ));
    }
    for (line, construct) in unsupported {
        if (f.code_line..=f.end_line).contains(line) {
            reasons.push(Reason::new(
                "unsupported",
                format!("변환 범위 밖 구문입니다({line}행): {construct}"),
            ));
        }
    }
    if !f.surrogates.is_empty() {
        reasons.push(Reason::new(
            "unsupported",
            format!(
                "짝 없는 서러게이트가 든 문자열(Rust String에 담을 수 없음)로 만든 모듈 수준 이름을 씁니다: {}",
                f.surrogates.join(", ")
            ),
        ));
    }
    if f.method {
        let owner = f.owner.as_deref().unwrap_or_default();
        if !records.records.contains_key(owner) {
            let why = records
                .not
                .get(owner)
                .filter(|why| !why.is_empty())
                .map_or(String::new(), |why| format!(": {why}"));
            reasons.push(Reason::new(
                "method",
                format!(
                    "레코드(필드가 경계 타입인 dataclass·NamedTuple)가 아닌 클래스의 메서드입니다({owner}{why})"
                ),
            ));
        }
        if f.method_kind.as_deref() == Some("setter") {
            reasons.push(Reason::new(
                "method",
                "프로퍼티의 setter나 deleter입니다(자기 객체를 바꿉니다)",
            ));
        }
        if f.mangled {
            reasons.push(Reason::new(
                "method",
                "이름이 바뀌는(__로 시작하는) 메서드입니다",
            ));
        }
        if f.duplicate {
            reasons.push(Reason::new(
                "method",
                "클래스가 같은 이름을 두 번 정의합니다(프로퍼티와 setter 등)",
            ));
        }
        if f.mutates_self {
            reasons.push(Reason::new(
                "mutates_self",
                "자기 객체를 바꿉니다(경계를 넘으면 사본이 바뀝니다)",
            ));
        }
    }
    if f.methods_unresolved {
        reasons.push(Reason::new(
            "method_calls",
            "부를 수 있는 메서드를 모두 정하지 못했습니다(쓰는 이름이 자기 클래스, 매개변수·반환 힌트의 클래스와 그 필드의 클래스 밖에서도 메서드 이름이거나, 같은 이름의 메서드를 가진 클래스가 너무 많습니다)",
        ));
    }
    if f.is_async {
        reasons.push(Reason::new("async", "async 함수입니다"));
    }
    if f.generator {
        reasons.push(Reason::new("generator", "제너레이터입니다"));
    }
    let variadic: Vec<&str> = f
        .params
        .iter()
        .filter(|p| p.kind == "var_positional" || p.kind == "var_keyword")
        .map(|p| p.name.as_str())
        .collect();
    if !variadic.is_empty() {
        reasons.push(Reason::new(
            "variadic",
            format!("*args나 **kwargs가 있습니다: {}", variadic.join(", ")),
        ));
    }
    if f.one_line {
        reasons.push(Reason::new(
            "one_line",
            "def와 본문이 한 줄에 있어 연결 코드를 넣을 수 없습니다",
        ));
    }
    if !f.mutated_params.is_empty() {
        reasons.push(Reason::new(
            "mutates_args",
            format!(
                "인자를 제자리에서 바꿉니다(경계를 넘으면 사본이 바뀝니다): {}",
                f.mutated_params.join(", ")
            ),
        ));
    }
    if !f.return_shapes.is_empty() {
        reasons.push(Reason::new(
            "boundary",
            format!(
                "반환값이 경계를 넘으면 다른 종류가 됩니다(tuple[T, ...]는 list, frozenset은 set으로 돌아옵니다): {}",
                f.return_shapes.join(", ")
            ),
        ));
    }
    // A method of a class that is no record already says so.
    let own_record = !f.method
        || records
            .records
            .contains_key(f.owner.as_deref().unwrap_or(""));
    if own_record {
        match signature {
            Some(sig) => match sig.boundary(records) {
                Some(Ok(_)) => {}
                // A project class that is no record names its type
                // (`r: &Request`).
                Some(Err(why)) => reasons.push(Reason::new(
                    "boundary",
                    format!("경계를 넘을 수 없는 타입입니다: {why}"),
                )),
                None => reasons.push(Reason::new(
                    "boundary",
                    format!(
                        "규칙이 시그니처를 정하지 못했습니다: {}",
                        sig.found.as_ref().err().map_or("", String::as_str)
                    ),
                )),
            },
            None => reasons.push(Reason::new("boundary", "뼈대에 이 함수의 자리가 없습니다")),
        }
    }
    if wide {
        reasons.push(Reason::new(
            "int_range",
            "케이스에서 i64 밖 int를 주고받았습니다",
        ));
    }
    reasons
}

/// The sample's entry script (`main.py`), relative to its `src/`: the
/// first `.py` argument of `[original] run` inside `src/`, as the hooks
/// find it.
pub fn entry_script(sample: &Sample) -> Option<String> {
    let src = frontend::source_folder(&sample.src_dir())
        .ok()?
        .canonicalize()
        .ok()?;
    let argv = sample::expand(&sample.run, &src, None);
    argv.iter().skip(1).find_map(|arg| {
        let path = Path::new(arg).canonicalize().ok()?;
        if !path.is_file() || path.extension().is_none_or(|e| e != "py") {
            return None;
        }
        let rel = path.strip_prefix(&src).ok()?;
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        Some(parts.join("/"))
    })
}

/// Why no call the cases made to `f` would cross into its core function,
/// or None when one would, a call's types were not written (issue #87:
/// only every call can say none crosses) or a combination does not fit
/// the parameters (not known, so not left out).
fn no_call_crosses(
    boundary: &bind_py::Boundary,
    f: &crate::partial::FunctionFacts,
    types: &ArgTypes,
    records: &BTreeMap<String, bind_py::BoundRecord>,
) -> Option<String> {
    if types.calls == 0 || types.written != types.calls {
        return None;
    }
    // Per Python parameter, the owned type it crosses as: a method's
    // `self` the record; a class method's `cls` is not checked here (the
    // bind crate checks it is the class itself).
    let mut owned: Vec<Option<&str>> = Vec::new();
    match (f.method_kind.as_deref(), &boundary.receiver) {
        (Some("method" | "property"), Some((record, _))) => owned.push(Some(record)),
        (Some("class"), None) => owned.push(None),
        (Some("method" | "property" | "class"), _) => return None,
        _ => {}
    }
    owned.extend(boundary.params.iter().map(|(t, _)| Some(t.as_str())));
    let calls = types.calls;
    let mut first: Option<(usize, Value)> = None;
    for text in &types.combos {
        let combo: Vec<Value> = serde_json::from_str(text).ok()?;
        if combo.len() != owned.len() {
            return None;
        }
        // A combination that crosses: the function uses its core.
        let i = combo.iter().zip(&owned).position(|(shape, owned)| {
            owned.is_some_and(|owned| !bind_py::accepts(owned, shape, records))
        })?;
        if first.is_none() {
            first = Some((i, combo[i].clone()));
        }
    }
    let (i, shape) = first?;
    let name = f.params.get(i).map_or("?", |p| p.name.as_str());
    Some(format!(
        "케이스의 호출 {calls}번 모두 인자 타입이 core 시그니처와 정확히 맞지 않아 원본으로 되돌아갑니다(경계는 타입이 정확히 같은 값만 넘깁니다). 예: 매개변수 {} (core {}, 케이스의 값 {}). 힌트를 실제 값에 맞추거나, 부르는 쪽에서 그 타입으로 넘겨 주세요",
        escape_controls(name),
        owned[i].unwrap_or("?"),
        escape_controls(&bind_py::shape_text(&shape))
    ))
}

/// Why no call of the cases could pass through the core, when every
/// returned value the cases saw has a type the core's return type does not
/// take (`()` takes only None); None when one has, a returned value was
/// not written or none returned.
fn no_return_fits(
    boundary: &bind_py::Boundary,
    returned: &ArgTypes,
    records: &BTreeMap<String, bind_py::BoundRecord>,
) -> Option<String> {
    if returned.calls == 0 || returned.written != returned.calls {
        return None;
    }
    let mut first: Option<Value> = None;
    for text in &returned.combos {
        let combo: Vec<Value> = serde_json::from_str(text).ok()?;
        let [shape] = combo.as_slice() else {
            return None;
        };
        let fits = if boundary.returns == "()" {
            shape == "none"
        } else {
            bind_py::accepts(&boundary.returns, shape, records)
        };
        if fits {
            return None;
        }
        first.get_or_insert_with(|| shape.clone());
    }
    let shape = first?;
    Some(format!(
        "케이스의 호출 {}번 모두 돌려준 값의 타입이 core 반환 타입과 정확히 맞지 않습니다(core {}, 케이스의 값 {}). core는 자기 타입으로 돌려주므로 함수 대조에서 모두 다릅니다. 힌트를 실제 값에 맞추거나, 그 타입으로 돌려주게 해 주세요",
        returned.calls,
        boundary.returns,
        escape_controls(&bind_py::shape_text(&shape))
    ))
}

/// Judges every function of `facts`. `measured` is the sample's profile,
/// when there is one; `entry` its entry script ([`entry_script`]).
pub fn analyze(
    program: &Program,
    facts: &Facts,
    skeleton: &Skeleton,
    measured: Option<Measured>,
    entry: Option<&str>,
) -> Analysis {
    let errors = error_classes(program);
    let shared = shared_state(program);
    let signatures = signatures(skeleton);
    let records = records::records(facts, skeleton);
    let by_path = records.by_path();
    let mut unsupported: BTreeMap<&str, Vec<(u32, String)>> = BTreeMap::new();
    for u in &program.unsupported {
        unsupported
            .entry(u.file.as_str())
            .or_default()
            .push((u.line, u.construct.clone()));
    }
    let index: BTreeMap<&str, usize> = facts
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.id.as_str(), i))
        .collect();
    let n = facts.functions.len();
    let mut callees: Vec<Vec<usize>> = facts
        .functions
        .iter()
        .map(|f| {
            f.calls
                .iter()
                .filter_map(|c| index.get(c.as_str()).copied())
                .collect()
        })
        .collect();
    // The calls the cases made, which no static fact may show (issue
    // #92), by each function's first line as the hooks key it.
    if let Some(m) = &measured {
        let by_line: BTreeMap<(&str, u32), usize> = facts
            .functions
            .iter()
            .enumerate()
            .map(|(i, f)| ((f.file.as_str(), f.code_line), i))
            .collect();
        let mut present: BTreeSet<(usize, usize)> = callees
            .iter()
            .enumerate()
            .flat_map(|(i, list)| list.iter().map(move |&c| (i, c)))
            .collect();
        for ((from_file, from_line), (to_file, to_line)) in &m.edges {
            if let (Some(&from), Some(&to)) = (
                by_line.get(&(from_file.as_str(), *from_line)),
                by_line.get(&(to_file.as_str(), *to_line)),
            ) && from != to
                && present.insert((from, to))
            {
                callees[from].push(to);
            }
        }
    }
    let mut judged: Vec<Judged> = Vec::with_capacity(n);
    for f in &facts.functions {
        let wide = measured
            .as_ref()
            .is_some_and(|m| m.wide_ints.contains(&(f.file.clone(), f.code_line)));
        let mut reasons = own_reasons(
            f,
            &errors,
            unsupported.get(f.file.as_str()).map_or(&[], Vec::as_slice),
            signatures.get(&f.id),
            wide,
            &shared,
            &facts.class_values,
            &records,
        );
        // An argument the cases saw changed by a call, where the static
        // facts did not (through another name, a helper, a library): the
        // value is checked, not the shape of the code (review round 2). A
        // method's own object too: the core works on a copy of it.
        if let Some(ran) = measured
            .as_ref()
            .and_then(|m| m.mutated.get(&(f.file.clone(), f.code_line)))
        {
            let own_object = f
                .params
                .first()
                .filter(|_| {
                    matches!(
                        f.method_kind.as_deref(),
                        Some("method" | "property" | "setter")
                    )
                })
                .map(|p| p.name.as_str());
            if let Some(own) = own_object
                && ran.iter().any(|n| n == own)
                && !f.mutates_self
            {
                reasons.push(Reason::new(
                    "mutates_self",
                    format!(
                        "케이스를 실행해 보니 호출 전후로 자기 객체({})가 달라졌습니다(경계를 넘으면 사본이 바뀝니다)",
                        escape_controls(own)
                    ),
                ));
            }
            let names: Vec<&str> = ran
                .iter()
                .map(String::as_str)
                .filter(|n| Some(*n) != own_object && !f.mutated_params.iter().any(|m| m == n))
                .collect();
            if !names.is_empty() {
                reasons.push(Reason::new(
                    "mutates_args",
                    format!(
                        "케이스를 실행해 보니 호출 전후로 인자가 달라졌습니다(경계를 넘으면 사본이 바뀝니다): {}",
                        names.join(", ")
                    ),
                ));
            }
        }
        // No call of the cases whose arguments would cross: every call goes
        // back to the original for a value of another type, a boundary
        // mismatch no core can fix (Momus's third review of PR #84: a
        // `float` parameter given `int`s, as JSON's `50` reads).
        let key = (f.file.clone(), f.code_line);
        let boundary = signatures
            .get(&f.id)
            .and_then(|sig| sig.boundary(&records))
            .and_then(Result::ok);
        let mut no_args_cross = false;
        if let Some(boundary) = &boundary
            && let Some(types) = measured.as_ref().and_then(|m| m.types.get(&key))
            && let Some(detail) = no_call_crosses(boundary, f, types, &by_path)
        {
            reasons.push(Reason::new("arg_types", detail));
            no_args_cross = true;
        }
        // No call of the cases returned a value of the core's return type:
        // the core hands back its own, so every call differs (Argus's
        // review of PR #90, issue #92: `Point.origin` returns `cls(0, 0)`
        // where the fields are `float`, and the core's f64 fields give
        // `0.0`). Not said again when no call crosses at all.
        if !no_args_cross
            && let Some(boundary) = &boundary
            && let Some(returned) = measured.as_ref().and_then(|m| m.returns.get(&key))
            && let Some(detail) = no_return_fits(boundary, returned, &by_path)
        {
            reasons.push(Reason::new("return_types", detail));
        }
        // A returned object the arguments reach: the core hands back a new
        // one, so a caller changing it no longer changes its argument
        // (Argus's review of PR #90, issue #92: `return self.items`).
        if measured.as_ref().is_some_and(|m| m.aliased.contains(&key)) {
            reasons.push(Reason::new(
                "returns_argument",
                "케이스를 실행해 보니 인자에서 닿는 객체(list, dict, set, frozen이 아닌 레코드)를 그대로 돌려줍니다. 경계를 넘으면 새 객체가 되어, 호출한 쪽이 돌려받은 값을 바꿔도 인자는 바뀌지 않습니다",
            ));
        } else if measured
            .as_ref()
            .is_some_and(|m| m.alias_unchecked.contains(&key))
        {
            // Not checked is not judged (Momus's review of PR #95, issue
            // #96: a large argument skipped the check without a word).
            reasons.push(Reason::new(
                "returns_unchecked",
                "케이스의 호출 가운데 돌려준 값이 인자에서 닿는 객체인지 끝까지 확인하지 못한 호출이 있습니다(인자나 돌려준 값이 값 10만 개나 깊이 32를 넘었거나, 실행의 확인 한도에 닿음). 확인하지 못한 함수는 뺍니다",
            ));
        }
        // The function comparison imports the module of a chosen function;
        // an entry script that runs code at import would run the program
        // there (Momus's second review of PR #84).
        if entry == Some(f.file.as_str())
            && let Some(line) = facts.runs_at_import.get(&f.file)
        {
            reasons.push(Reason::new(
                "entry_script",
                format!(
                    "진입 스크립트가 import될 때 코드를 실행합니다({}:{line}, `if __name__ == \"__main__\":` 밖). 함수 대조가 이 파일을 import하면 프로그램이 돌아가므로 뺍니다. 함수를 다른 모듈로 옮기거나 그 코드를 가드 안에 넣어 주세요",
                    escape_controls(&f.file)
                ),
            ));
        }
        judged.push(Judged {
            id: f.id.clone(),
            file: f.file.clone(),
            name: f.name.clone(),
            line: f.line,
            lines: f.lines,
            reasons,
            bundle: Vec::new(),
            bundle_size: 0,
            bundle_complete: true,
            bundle_lines: u64::from(f.lines),
            signature: signatures.get(&f.id).and_then(|s| s.found.clone().ok()),
            profile: None,
            score_s: None,
            cpu_share: None,
            per_call_us: None,
            boundary_s: None,
            costly: false,
            rank: None,
            loop_depth: f.loop_depth,
            safety: None,
        });
    }
    deferred_reasons(
        &mut judged,
        &facts.functions,
        &facts.attached_methods,
        &callees,
        measured.as_ref(),
    );
    // A case whose `ints` run left no record: what that run checks
    // (changed arguments, returned arguments, the calls each site made) is
    // not known for any function, so none is judged (Momus's review of PR
    // #97: a run that timed out left every function a candidate).
    if let Some(m) = &measured
        && !m.ints_missing.is_empty()
    {
        let cases = m
            .ints_missing
            .iter()
            .map(|c| escape_controls(c))
            .collect::<Vec<_>>()
            .join(", ");
        for j in &mut judged {
            j.reasons.push(Reason::new(
                "unmeasured",
                format!(
                    "케이스의 기록 실행이 기록 없이 끝나(시간 초과나 실패) 인자 변경, 돌려준 값, 호출 자리를 판정하지 못했습니다: {cases}"
                ),
            ));
        }
    }
    let keys: Vec<(String, u32)> = facts
        .functions
        .iter()
        .map(|f| (f.file.clone(), f.code_line))
        .collect();
    finish(
        judged,
        &callees,
        &keys,
        measured,
        BoundaryCost {
            call_seconds: PY_BOUNDARY_SECONDS,
            value_seconds: 0.0,
            field_seconds: 0.0,
            unit_seconds: 0.0,
        },
        records,
    )
}

/// Own reasons proven to say only how a method's values or shape cross
/// the boundary, never what calling it does: a project method of a
/// deferred name with no other reason is free of effects, and a call site
/// the cases never reached may stay unjudged beside it. Each one names
/// the signature or the observed values (`boundary`, `arg_types`,
/// `return_types`, `int_range`), the kind of method (`method`: of a class
/// that is no record, a setter, which only an assignment runs, a mangled
/// or doubled name) or of definition (`one_line`, `variadic`); whatever
/// the body does is in the facts beside it, calls of what no static fact
/// settles included (`dynamic`, Argus's third review of PR #97: a
/// parameter's default `print` called as `out(k)`, `self.sink(k)`), and
/// so are the constructors of what it makes (`makes`). Every other reason
/// counts as an effect, or one not known: `project_class` (a class that is
/// no record may do anything when made or used: Argus's third review, a
/// constructor appending to a module list), `unsupported` (what the facts
/// do not read, a decorator's wrapper: Argus's second review),
/// `method_calls`, `async`, `generator`, a returned argument and what a
/// new code may mean (an allow list fails closed).
const NO_EFFECT_CODES: &[&str] = &[
    "boundary",
    "method",
    "arg_types",
    "return_types",
    "int_range",
    "one_line",
    "variadic",
];

/// Unknown calls a `dynamic` reason lists before "외 N개".
const MAX_SHOWN_CALLS: usize = 5;

/// Whether `reasons` (a method's own) say it may have an effect.
fn has_effect(reasons: &[Reason]) -> bool {
    reasons.iter().any(|r| !NO_EFFECT_CODES.contains(&r.code))
}

/// `method_calls` for each use of a method name a builtin value has, on
/// an object no static fact settles (`FunctionFacts::deferred`), that a
/// project method with an effect also has (its own, or one of a function
/// it calls, `callees` with the cases' calls) and the cases never reached
/// as a call (a name taken without a call is never reached): nothing says
/// whether that call is the builtin's or the method's (PR #97 review: a
/// branch the cases do not take hid `STORE.get` printing). A site the
/// cases reached is judged by what it called: a project method is in the
/// bundle through the cases' calls, a builtin's is no project call.
/// Without a sample nothing is reached, so `convert --partial` refuses
/// such a function. A method is free of effects only when its own
/// reasons, those of what it calls and those of the constructor hooks of
/// what it makes (`makes`) are all [`NO_EFFECT_CODES`]; calling what its
/// object holds (`self.sink(k)`, `self.log.info(..)`) is `dynamic`
/// (Argus's third review of PR #97), and so are calling a module-level
/// name that holds no project function or builtin (`HOOK(k)`), handing
/// the own object or what it holds to a builtin that calls it
/// (`map(self.emit, ..)`) and a method of a class whose body holds more
/// than fields, methods and constants (`d = Desc()`, `class_values`;
/// Argus's fourth review) or that runs code when its object is touched
/// (`__getattr__`, a decorator but `dataclass`; issue #108). A name put on
/// a project class from outside its body (`attached`) is a method whose
/// effects are not known.
fn deferred_reasons(
    judged: &mut [Judged],
    functions: &[FunctionFacts],
    attached: &[String],
    callees: &[Vec<usize>],
    measured: Option<&Measured>,
) {
    if functions.iter().all(|f| f.deferred.is_empty()) {
        return;
    }
    let n = judged.len();
    let mut callers: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, list) in callees.iter().enumerate() {
        for &c in list {
            callers[c].push(i);
        }
    }
    // Making a class runs its constructor hooks (`makes`): an edge for
    // this judging only. Making an error class, which crosses the
    // boundary, is no `project_class`; its hooks still run (Argus's third
    // review of PR #97). A hook no function is (`*`, too many bases) is
    // an effect not known. An id defined twice in one class is both
    // definitions.
    let mut index: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, f) in functions.iter().enumerate() {
        index.entry(f.id.as_str()).or_default().push(i);
    }
    let mut makes_unknown = vec![false; n];
    for (i, f) in functions.iter().enumerate() {
        for hook in &f.makes {
            match index.get(hook.as_str()) {
                Some(hooks) => hooks.iter().for_each(|&h| callers[h].push(i)),
                None => makes_unknown[i] = true,
            }
        }
    }
    let mut effect = vec![false; n];
    let mut queue: Vec<usize> = (0..n)
        .filter(|&i| has_effect(&judged[i].reasons) || makes_unknown[i])
        .collect();
    for &i in &queue {
        effect[i] = true;
    }
    while let Some(i) = queue.pop() {
        for &c in &callers[i] {
            if !effect[c] {
                effect[c] = true;
                queue.push(c);
            }
        }
    }
    let names: BTreeSet<&str> = functions
        .iter()
        .zip(&effect)
        .filter(|(f, e)| f.method && **e)
        .map(|(f, _)| f.name.as_str())
        .chain(attached.iter().map(String::as_str))
        .collect();
    for (i, f) in functions.iter().enumerate() {
        let reached = measured.and_then(|m| m.sites.get(&f.file));
        let open: Vec<String> = f
            .deferred
            .iter()
            .filter(|(line, col, name, call)| {
                names.contains(name.as_str())
                    && !(*call && reached.is_some_and(|r| r.contains(&(*line, *col))))
            })
            .map(|(line, _, name, call)| {
                let name = escape_controls(name);
                if *call {
                    format!("{line}행 .{name}()")
                } else {
                    format!("{line}행 .{name}(호출하지 않고 꺼냄)")
                }
            })
            .collect();
        if !open.is_empty() {
            judged[i].reasons.push(Reason::new(
                "method_calls",
                format!(
                    "케이스가 지나지 않은 호출: {}. 클래스를 정할 수 없는 객체에 쓴 이름이고, 같은 이름의 프로젝트 메서드가 입출력·상태 변경 같은 효과를 내거나 효과를 알 수 없습니다(데코레이터, 클래스 밖에서 붙인 메서드). 케이스가 그 호출을 지나야 무엇을 불렀는지 알 수 있어 뺍니다",
                    open.join(", ")
                ),
            ));
        }
    }
}

/// The judging every language shares, once each function has its own
/// reasons: the reasons that spread to the callers, each candidate's
/// bundle, the score from the profile (`keys[i]` is function `i`'s
/// profile key; `cost`: a function's calls times one crossing's cost and,
/// where its values were counted, times the cost of the values and object
/// properties of an average counted call), the ranking.
/// `callees[i]`: the functions `i` calls, by index into `judged`.
pub fn finish(
    mut judged: Vec<Judged>,
    callees: &[Vec<usize>],
    keys: &[(String, u32)],
    measured: Option<Measured>,
    cost: BoundaryCost,
    records: Records,
) -> Analysis {
    let n = judged.len();
    // A reason that spreads reaches every function that calls the one
    // with it, directly or not: one walk up the callers from each source
    // (linear in the calls).
    let mut callers: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, list) in callees.iter().enumerate() {
        for &c in list {
            callers[c].push(i);
        }
    }
    let mut spread: Vec<Option<String>> = vec![None; n];
    for source in 0..n {
        let Some(reason) = judged[source].reasons.iter().find(|r| r.spreads()) else {
            continue;
        };
        let text = format!("함께 바뀔 함수 {}: {}", judged[source].id, reason.detail);
        let mut queue: VecDeque<usize> = callers[source].iter().copied().collect();
        while let Some(i) = queue.pop_front() {
            if i == source || spread[i].is_some() {
                continue;
            }
            spread[i] = Some(text.clone());
            queue.extend(callers[i].iter().copied());
        }
    }
    for (i, text) in spread.into_iter().enumerate() {
        if let Some(text) = text
            && judged[i].reasons.iter().all(|r| !r.spreads())
        {
            judged[i].reasons.push(Reason::new("bundle", text));
        }
    }
    // Bundles: what each candidate calls, directly or not, up to
    // BUNDLE_WALK members. `mark[c] == i + 1` is "seen in i's walk", so no
    // walk clears a table of n.
    let mut mark: Vec<usize> = vec![0; n];
    for i in 0..n {
        if !judged[i].reasons.is_empty() {
            continue;
        }
        let round = i + 1;
        mark[i] = round;
        let mut queue: VecDeque<usize> = callees[i].iter().copied().collect();
        let mut members = Vec::new();
        while let Some(c) = queue.pop_front() {
            if mark[c] == round {
                continue;
            }
            if members.len() == BUNDLE_WALK {
                judged[i].bundle_complete = false;
                break;
            }
            mark[c] = round;
            members.push(c);
            queue.extend(callees[c].iter().copied());
        }
        members.sort_unstable();
        let lines = members
            .iter()
            .map(|&c| u64::from(judged[c].lines))
            .sum::<u64>();
        if let Some(mut safety) = judged[i].safety {
            let mut counts = safety.own;
            for &c in &members {
                if let Some(other) = judged[c].safety {
                    counts.add(&other.own);
                }
            }
            safety.counts = counts;
            safety.points = counts.points();
            judged[i].safety = Some(safety);
        }
        let shown = members
            .iter()
            .take(BUNDLE_SHOWN)
            .map(|&c| judged[c].id.clone())
            .collect();
        judged[i].bundle_size = members.len();
        judged[i].bundle_lines += lines;
        judged[i].bundle = shown;
    }
    if let Some(m) = &measured {
        for (j, key) in judged.iter_mut().zip(keys) {
            let profile = m.profile.get(key).copied().unwrap_or_default();
            let per_call = m.values.get(key).filter(|v| v.calls > 0).map_or(0.0, |v| {
                (v.values as f64 * cost.value_seconds
                    + v.fields as f64 * cost.field_seconds
                    + v.units as f64 * cost.unit_seconds)
                    / v.calls as f64
            });
            let boundary = profile.calls as f64 * (cost.call_seconds + per_call);
            j.profile = Some(profile);
            j.boundary_s = Some(boundary);
            j.score_s = Some(profile.total_s - boundary);
            j.costly = profile.calls > 0 && boundary >= profile.total_s * COSTLY_SHARE;
            if m.wall_s > 0.0 {
                j.cpu_share = Some(profile.total_s / m.wall_s);
            }
            if profile.calls > 0 {
                j.per_call_us = Some(profile.total_s / profile.calls as f64 * 1e6);
            }
        }
    }
    let mut order: Vec<usize> = (0..n).filter(|&i| judged[i].reasons.is_empty()).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (&judged[a], &judged[b]);
        // C: memory safety first, the time only to see that it does not
        // get slower (a costly boundary goes last).
        let safety = match (x.safety, y.safety) {
            (Some(p), Some(q)) => x.costly.cmp(&y.costly).then(q.points.cmp(&p.points)),
            _ => std::cmp::Ordering::Equal,
        };
        safety
            .then_with(|| match (x.score_s, y.score_s) {
                (Some(p), Some(q)) => q.total_cmp(&p),
                _ => y
                    .loop_depth
                    .cmp(&x.loop_depth)
                    .then(y.bundle_lines.cmp(&x.bundle_lines)),
            })
            .then_with(|| x.id.cmp(&y.id))
    });
    for (rank, &i) in order.iter().enumerate() {
        judged[i].rank = Some(rank + 1);
    }
    let rest: Vec<usize> = (0..n).filter(|&i| !judged[i].reasons.is_empty()).collect();
    let mut sorted = Vec::with_capacity(n);
    for i in order.into_iter().chain(rest) {
        sorted.push(judged[i].clone());
    }
    Analysis {
        judged: sorted,
        measured,
        records,
    }
}

/// A record file name no input file has.
pub fn record_name(kind: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(".rustport-{kind}-{}-{nanos}.json", std::process::id())
}

/// `argv` with `partial_hooks.py <mode> <src> <record> <ids>` in front of
/// the script, as [`frontend::observer_argv`] puts the type observer.
pub fn hooks_argv(
    argv: &[OsString],
    src: &Path,
    mode: &str,
    record: &str,
    ids: &str,
) -> Option<Vec<OsString>> {
    let hooks = frontend::py_frontend_dir().join("partial_hooks.py");
    let mut full = frontend::observer_argv(argv, src, &hooks, record)?;
    let at = full.iter().position(|a| Path::new(a) == hooks)?;
    full.insert(at + 1, mode.into());
    full.insert(at + 4, ids.into());
    Some(full)
}

/// Runs every case of a Python sample twice with `partial_hooks.py`
/// (profile, then ints), confined as `compare` runs the original.
pub fn measure(sample: &Sample, isolation: crate::sandbox::Isolation) -> Result<Measured, Error> {
    let src = frontend::source_folder(&sample.src_dir())?;
    let argv = sample::expand(&sample.run, &src, None);
    let dir = frontend::py_frontend_dir();
    let mut measured = Measured::default();
    for mode in ["profile", "ints"] {
        let record = record_name(mode);
        let full = hooks_argv(&argv, &src, mode, &record, "-").ok_or_else(|| {
            Error::usage(
                "[original] run에서 src 안의 .py 스크립트 인자를 찾지 못해 프로파일러를 끼울 수 없습니다",
            )
        })?;
        let jail = commands::original_jail(isolation, &full, &src, None, Some(&dir));
        for case in &sample.cases {
            let one: Value = match exec::run_case(&full, case, &jail) {
                Ok((observed, _)) => match observed
                    .files
                    .get(&record)
                    .and_then(|bytes| serde_json::from_slice(bytes).ok())
                {
                    Some(value) => value,
                    None => {
                        measured
                            .missing
                            .push(format!("{} ({mode}): 기록이 없습니다", case.name));
                        if mode == "ints" {
                            measured.ints_missing.push(case.name.clone());
                        }
                        continue;
                    }
                },
                Err(e) => {
                    measured
                        .missing
                        .push(format!("{} ({mode}): {e}", case.name));
                    if mode == "ints" {
                        measured.ints_missing.push(case.name.clone());
                    }
                    continue;
                }
            };
            if mode == "profile" {
                measured.cases += 1;
                measured.wall_s += one["wall"].as_f64().unwrap_or(0.0);
                for f in one["functions"].as_array().into_iter().flatten() {
                    let (Some(file), Some(line)) = (f["file"].as_str(), f["line"].as_u64()) else {
                        continue;
                    };
                    let entry = measured
                        .profile
                        .entry((file.to_string(), line as u32))
                        .or_default();
                    entry.calls += f["calls"].as_u64().unwrap_or(0);
                    entry.own_s += f["own"].as_f64().unwrap_or(0.0);
                    entry.total_s += f["total"].as_f64().unwrap_or(0.0);
                }
            } else {
                for key in one["wide"].as_array().into_iter().flatten() {
                    if let Some((file, line)) = key.as_str().and_then(|k| k.rsplit_once(':'))
                        && let Ok(line) = line.parse()
                    {
                        measured.wide_ints.insert((file.to_string(), line));
                    }
                }
                if one["stopped"].as_bool() == Some(true) {
                    measured.partly_checked.push(case.name.clone());
                }
                for (field, store) in [
                    ("types", &mut measured.types),
                    ("returns", &mut measured.returns),
                ] {
                    for (key, seen) in one[field].as_object().into_iter().flatten() {
                        if let Some((file, line)) = key.rsplit_once(':')
                            && let Ok(line) = line.parse()
                        {
                            let entry = store.entry((file.to_string(), line)).or_default();
                            // A record without the numbers is not judged
                            // (written stays below calls).
                            entry.calls = entry
                                .calls
                                .saturating_add(seen["calls"].as_u64().unwrap_or(u64::MAX));
                            entry.written = entry
                                .written
                                .saturating_add(seen["written"].as_u64().unwrap_or(0));
                            for combo in seen["combos"].as_array().into_iter().flatten() {
                                entry.combos.insert(combo.to_string());
                            }
                        }
                    }
                }
                let key_of = |v: &Value| -> Option<(String, u32)> {
                    let (file, line) = v.as_str()?.rsplit_once(':')?;
                    Some((file.to_string(), line.parse().ok()?))
                };
                for key in one["aliased"].as_array().into_iter().flatten() {
                    if let Some(key) = key_of(key) {
                        measured.aliased.insert(key);
                    }
                }
                for key in one["alias_unchecked"].as_array().into_iter().flatten() {
                    if let Some(key) = key_of(key) {
                        measured.alias_unchecked.insert(key);
                    }
                }
                for pair in one["edges"].as_array().into_iter().flatten() {
                    if let Some(pair) = pair.as_array()
                        && let [from, to] = pair.as_slice()
                        && let (Some(from), Some(to)) = (key_of(from), key_of(to))
                    {
                        measured.edges.insert((from, to));
                    }
                }
                for (file, rows) in one["sites"].as_object().into_iter().flatten() {
                    let reached = measured.sites.entry(file.clone()).or_default();
                    for row in rows.as_array().into_iter().flatten() {
                        if let (Some(line), Some(col)) = (row[0].as_u64(), row[1].as_u64())
                            && let (Ok(line), Ok(col)) = (u32::try_from(line), u32::try_from(col))
                        {
                            reached.insert((line, col));
                        }
                    }
                }
                for (key, names) in one["mutated"].as_object().into_iter().flatten() {
                    if let Some((file, line)) = key.rsplit_once(':')
                        && let Ok(line) = line.parse()
                    {
                        measured
                            .mutated
                            .entry((file.to_string(), line))
                            .or_default()
                            .extend(
                                names
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|n| n.as_str().map(str::to_string)),
                            );
                    }
                }
            }
        }
    }
    Ok(measured)
}

/// Reads a Python project for `suggest` and `convert --partial`: the
/// input (types observed on a sample's cases), the facts and the
/// skeleton of the whole program. Progress lines go to stderr when
/// `stdout_is_json`.
pub fn read_python(
    project: &Path,
    lang: Option<Lang>,
    stdout_is_json: bool,
) -> Result<(Input, Facts, Skeleton), Error> {
    let input = convert::read_input_with(project, lang, stdout_is_json)?;
    if input.program.lang != "python" {
        return Err(Error::usage(format!(
            "Python 프로젝트가 아닙니다: {}",
            escape_controls(&input.program.lang)
        )));
    }
    // The program has the last definition of a name only, the facts have
    // both: a function chosen by its name would be the first one with the
    // signature of the last (review of PR #370).
    let twice: Vec<String> = (input.program.unsupported.iter())
        .filter(|u| u.construct.starts_with(crate::ir::NAME_DEFINED_TWICE))
        .map(convert::listed_line)
        .collect();
    if !twice.is_empty() {
        let why = "한 파일이 같은 이름의 함수, 클래스, 값을 두 번 정해 멈췄습니다(부분 변환은 함수를 이름으로 골라 어느 것인지 알 수 없습니다. 하나의 이름을 바꾸거나 지우세요, docs/partial.md)";
        return Err(Error::failed(why).with_log(twice.join("\n")));
    }
    let facts = read_facts(&project.join("src"))?;
    for error in &facts.errors {
        progress(
            stdout_is_json,
            &format!("  분석  {}", escape_controls(error)),
        );
    }
    let skeleton = skeleton::generate_partial(&input.program, &input.package);
    Ok((input, facts, skeleton))
}

/// One progress line: stdout, or stderr when stdout is one JSON document.
pub fn progress(stdout_is_json: bool, line: &str) {
    if stdout_is_json {
        note!("{line}");
    } else {
        say!("{line}");
    }
}

/// `rustport suggest`.
pub fn suggest(options: &SuggestOptions) -> Result<bool, Error> {
    let lang = crate::partial::ts::suggest::project_lang(&options.project, options.lang)?;
    if lang == Lang::C {
        return crate::partial::c::suggest::suggest(options);
    }
    if lang == Lang::Ts {
        return crate::partial::ts::suggest::suggest(options);
    }
    let isolation = convert::isolation()?;
    let (input, facts, skeleton) = read_python(&options.project, options.lang, options.json)?;
    let measured = match &input.sample {
        Some(sample) => {
            let measured = measure(sample, isolation)?;
            for why in &measured.missing {
                progress(
                    options.json,
                    &format!("  프로파일 없음  {}", escape_controls(why)),
                );
            }
            if !measured.ints_missing.is_empty() {
                progress(
                    options.json,
                    &format!(
                        "  판정 안 됨  기록 실행이 기록 없이 끝난 케이스가 있어 어느 함수도 후보로 두지 않습니다: {}",
                        measured
                            .ints_missing
                            .iter()
                            .map(|c| escape_controls(c))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
            }
            for case in &measured.partly_checked {
                progress(
                    options.json,
                    &format!(
                        "  일부만 확인  {}: 값 400만 개를 넘게 살펴 뒤의 호출은 i64 밖 int와 인자 변경을 보지 않았습니다(고른 함수는 compare가 다시 확인합니다)",
                        escape_controls(case)
                    ),
                );
            }
            Some(measured)
        }
        None => None,
    };
    let entry = input.sample.as_ref().and_then(entry_script);
    let analysis = analyze(
        &input.program,
        &facts,
        &skeleton,
        measured,
        entry.as_deref(),
    );
    let json = report_json(&analysis, &facts);
    let text = serde_json::to_string_pretty(&json)
        .map_err(|e| Error::failed(format!("JSON을 만들지 못했습니다: {e}")))?;
    let out = write_answer(options.out.as_deref(), &text)?;
    if options.json {
        say!("{text}");
    } else {
        print_table(&analysis, PY_BOUNDARY_SECONDS * 1e6);
        say!("결과 파일: {}", show_path(&out));
    }
    Ok(true)
}

/// Writes the answer to `out` (`--out`), as it is given: a link or
/// `/dev/stdout` may be meant. Without it, as [`SUGGEST_FILE`] into the
/// working folder, which may be someone else's repository: a link under
/// that name is replaced by the file, and what it names stays as it was
/// (issue #330).
pub(crate) fn write_answer(out: Option<&Path>, text: &str) -> Result<PathBuf, Error> {
    let text = format!("{text}\n");
    let (path, written) = match out {
        Some(path) => (path, std::fs::write(path, text)),
        None => {
            let path = Path::new(SUGGEST_FILE);
            (path, fsutil::replace_file(path, text.as_bytes()))
        }
    };
    written
        .map_err(|e| Error::failed(format!("파일을 쓰지 못했습니다: {}: {e}", show_path(path))))?;
    Ok(path.to_path_buf())
}

/// `rustport-suggest.json`.
pub fn report_json(analysis: &Analysis, facts: &Facts) -> Value {
    let (candidates, excluded): (Vec<&Judged>, Vec<&Judged>) =
        analysis.judged.iter().partition(|j| j.reasons.is_empty());
    serde_json::json!({
        "schema_version": SCHEMA_VERSION,
        "lang": "python",
        "python": facts.python,
        "boundary_cost_us": PY_BOUNDARY_SECONDS * 1e6,
        "profiled_cases": analysis.measured.as_ref().map(|m| m.cases),
        "partly_checked_cases": analysis.measured.as_ref().map(|m| &m.partly_checked),
        "unmeasured_cases": analysis.measured.as_ref().map(|m| &m.ints_missing),
        "wall_s": analysis.measured.as_ref().map(|m| m.wall_s),
        "candidates": candidates,
        "excluded": excluded,
    })
}

/// The candidates and the functions left out, as a table; `boundary_us`
/// is one crossing's cost the score takes off.
pub fn print_table(analysis: &Analysis, boundary_us: f64) {
    let measured = analysis.measured.as_ref();
    match measured {
        Some(m) => say!(
            "후보(점수 순: 케이스 {}개에서 함수와 그 아래 호출에 쓴 시간 - 호출 수 x 경계 1회 {:.1}µs):",
            m.cases,
            boundary_us
        ),
        None => say!("후보(샘플이 아니라 프로파일 없이 반복문 깊이와 묶음 크기 순):"),
    }
    say!(
        "  {:<4} {:<36} {:>10} {:>6} {:>8} {:>10}  묶음",
        "순위",
        "ID",
        "점수",
        "CPU",
        "호출",
        "호출당"
    );
    for j in analysis.judged.iter().filter(|j| j.reasons.is_empty()) {
        let score = j
            .score_s
            .map_or("-".to_string(), |s| format!("{:.1}ms", s * 1e3));
        let share = j
            .cpu_share
            .map_or("-".to_string(), |s| format!("{:.0}%", s * 100.0));
        let calls = j.profile.map_or("-".to_string(), |p| p.calls.to_string());
        let per_call = j
            .per_call_us
            .map_or("-".to_string(), |u| format!("{u:.1}µs"));
        let mut bundle = if j.bundle_complete {
            format!("{}개 함수, {}줄", j.bundle_size + 1, j.bundle_lines)
        } else {
            format!("{}개 넘는 함수", j.bundle_size + 1)
        };
        if j.costly {
            bundle.push_str("  손해: 호출이 잦고 짧아 경계 비용이 큽니다");
        } else if j.profile.is_some_and(|p| p.calls == 0) {
            bundle.push_str("  케이스에서 불리지 않았습니다");
        }
        say!(
            "  {:<4} {:<36} {:>10} {:>6} {:>8} {:>10}  {bundle}",
            j.rank.unwrap_or(0),
            escape_controls(&j.id),
            score,
            share,
            calls,
            per_call
        );
    }
    say!("제외:");
    for j in analysis.judged.iter().filter(|j| !j.reasons.is_empty()) {
        let reasons: Vec<String> = j
            .reasons
            .iter()
            .map(|r| escape_controls(&r.detail))
            .collect();
        say!("  {:<36} {}", escape_controls(&j.id), reasons.join("; "));
    }
}
