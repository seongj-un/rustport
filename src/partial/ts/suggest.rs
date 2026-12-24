//! `rustport suggest` for TypeScript (docs/partial.md "TypeScript"): each
//! function's own reasons from `partial_facts.mjs`'s facts and the
//! program's types, then the judging every language shares
//! ([`suggest::finish`]). On a sample, the cases run twice, confined as
//! `compare` runs the original: once under `node --cpu-prof` (the time in
//! each function and below it), once on a copy whose candidates call
//! `partial_hooks.mjs` (their calls, the shapes of their arguments and the
//! arguments a call changed).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::Path;

use serde_json::Value;

use crate::commands;
use crate::convert::{self, Input};
use crate::error::Error;
use crate::exec;
use crate::frontend;
use crate::fsutil::{self, TREE_LIMITS};
use crate::ir::{self, Item, Program};
use crate::lang::{self, Lang};
use crate::partial::records::Records;
use crate::partial::suggest::{
    self, Analysis, ArgTypes, BoundaryCost, Judged, Measured, Reason, SuggestOptions, finish,
    progress, record_name,
};
use crate::partial::ts::shape::{self, Boundary, Reader};
use crate::partial::ts::{self as tsp, TsFacts};
use crate::partial::{FunctionFacts, SUGGEST_FILE};
use crate::sample::{self, Sample};
use crate::skeleton::{self, Skeleton, SlotKind};
use crate::text::{escape_controls, show_path};

/// One crossing's cost: a call through the linking code's stub into the
/// addon and back with a number, measured with `compare --partial`'s
/// `boundary_us` on this project's sample (docs/partial.md).
pub const TS_BOUNDARY_SECONDS: f64 = 0.6e-6;

/// Each value a call's arguments and result hold (an item, a field, a key,
/// the array, object or Map itself), read and checked by the addon or
/// made by it (issue #94). Measured through namematch's `summarize` core
/// export: each more Map key holding an empty array (two values) costs
/// 0.48-0.52 µs, about 0.25 µs a value, taken up as the crossing is.
pub const TS_VALUE_SECONDS: f64 = 0.3e-6;

/// Each property of a plain object on top of its value: the addon checks
/// the object's prototype, keys and descriptors or sets each property.
/// Measured the same way: each more `Match` (an object of three
/// properties, four values) costs 4.7-6.1 µs, so (6.1 - 4 x 0.25) / 3,
/// about 1.7 µs a property.
pub const TS_FIELD_SECONDS: f64 = 1.7e-6;

/// Each UTF-16 unit of a string or property name crossing, on top of its
/// value: the addon transcodes a string whole (issue #99, Momus's note 1: a
/// 1 MiB text counted as one value). Measured through namematch's `rank`
/// core export with an empty catalog (it reads and folds the query), the
/// difference between 1 KiB and 1 MiB of ASCII text: 5.5-6.0 ns a unit, the
/// fold included; with `matchAll` writing the query back too, 6.8-7.2 ns
/// for both ways. Hangul (three UTF-8 bytes a unit) costs 14.5-15.8 ns one
/// way and 32-34 ns both, so this undercounts text outside ASCII.
pub const TS_UNIT_SECONDS: f64 = 6e-9;

/// Version of `rustport-suggest.json` for TypeScript.
pub const TS_SCHEMA_VERSION: u32 = 1;

/// Node's modules that read or write outside the program.
const IO_MODULES: &[&str] = &[
    "fs",
    "fs/promises",
    "net",
    "http",
    "https",
    "http2",
    "child_process",
    "dgram",
    "dns",
    "tls",
    "readline",
    "stream",
    "worker_threads",
    "cluster",
    "process",
    "inspector",
    "os",
    "tty",
];
/// Node's modules whose answers change from run to run.
const NONDETERMINISTIC_MODULES: &[&str] = &["crypto", "perf_hooks", "timers", "timers/promises"];
/// Node's modules that run or load code by name.
const DYNAMIC_MODULES: &[&str] = &["vm", "module", "v8", "async_hooks"];
/// Globals that reach outside the program.
const IO_GLOBALS: &[&str] = &[
    "console",
    "process",
    "require",
    "fetch",
    "Buffer",
    "setTimeout",
    "setInterval",
    "setImmediate",
    "queueMicrotask",
    "__dirname",
    "__filename",
    "module",
    "exports",
    "XMLHttpRequest",
    "WebSocket",
];
/// Globals and methods whose answers change from run to run or with the
/// locale.
const NONDETERMINISTIC_GLOBALS: &[&str] = &[
    "Math.random",
    "Date",
    "performance",
    "crypto",
    "Intl",
    "localeCompare",
    "toLocaleString",
    "toLocaleUpperCase",
    "toLocaleLowerCase",
    "toLocaleDateString",
    "toLocaleTimeString",
];
/// Globals that find names, objects or code while it runs.
const DYNAMIC_GLOBALS: &[&str] = &[
    "eval",
    "Function",
    "globalThis",
    "Proxy",
    "Reflect",
    "import()",
    "import.meta",
    "arguments",
    "this",
    "WeakRef",
    "FinalizationRegistry",
];

/// The language of `project` as `convert` decides it, when partial
/// conversion takes it.
pub fn project_lang(project: &Path, lang: Option<Lang>) -> Result<Lang, Error> {
    let lang = match lang {
        Some(lang) => lang,
        None if project.join("sample.toml").is_file() => sample::load(project)?.lang,
        None => lang::detect(project)?,
    };
    crate::partial::check_lang(lang)?;
    Ok(lang)
}

/// Reads a TypeScript project for `suggest` and `convert --partial`: the
/// input, the facts and the skeleton of the whole program.
pub fn read_ts(
    project: &Path,
    lang: Option<Lang>,
    stdout_is_json: bool,
) -> Result<(Input, TsFacts, Skeleton), Error> {
    let input = convert::read_input_with(project, lang, stdout_is_json)?;
    if input.program.lang != "typescript" {
        return Err(Error::usage(format!(
            "TypeScript 프로젝트가 아닙니다: {}",
            escape_controls(&input.program.lang)
        )));
    }
    let facts = tsp::read_facts(&project.join("src"))?;
    for error in &facts.facts.errors {
        progress(
            stdout_is_json,
            &format!("  분석  {}", escape_controls(error)),
        );
    }
    let skeleton = skeleton::generate_partial(&input.program, &input.package);
    Ok((input, facts, skeleton))
}

/// The sample's entry file (`main.ts`), relative to its `src/`.
pub fn entry_file(sample: &Sample) -> Option<String> {
    let src = frontend::source_folder(&sample.src_dir())
        .ok()?
        .canonicalize()
        .ok()?;
    let argv = sample::expand(&sample.run, &src, None);
    argv.iter().skip(1).find_map(|arg| {
        let path = Path::new(arg).canonicalize().ok()?;
        let rel = path.strip_prefix(&src).ok()?;
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let rel = parts.join("/");
        (path.is_file() && tsp::ts_file(&rel)).then_some(rel)
    })
}

/// The boundary of each module-level function, by id: its shapes, or why
/// none.
pub fn boundaries(
    program: &Program,
    skeleton: &Skeleton,
) -> BTreeMap<String, Result<(String, Boundary), String>> {
    let rendered = skeleton.render_alone().files;
    let structs = shape::structs_of(&rendered);
    let modules: BTreeMap<String, String> = skeleton
        .modules
        .iter()
        .map(|m| (m.ts_file.clone(), m.name.clone()))
        .collect();
    let reader = Reader::new(program, &modules, &structs);
    let mut functions: BTreeMap<(&str, &str), &ir::Function> = BTreeMap::new();
    for module in &program.modules {
        for item in &module.items {
            if let Item::Function(f) = item {
                functions.insert((module.file.as_str(), f.name.as_str()), f);
            }
        }
    }
    let mut out = BTreeMap::new();
    for slot in &skeleton.slots {
        if slot.kind != SlotKind::Function || slot.owner.is_some() {
            continue;
        }
        let id = format!("{}:{}", slot.ts_file, slot.ts_name);
        let found = match (
            &slot.signature,
            functions.get(&(slot.ts_file.as_str(), slot.ts_name.as_str())),
        ) {
            (None, _) => Err(format!(
                "규칙이 시그니처를 정하지 못했습니다: {}",
                slot.unmapped.as_deref().unwrap_or("타입이 없습니다")
            )),
            (Some(_), None) => Err("프로그램에서 이 함수의 선언을 찾지 못했습니다".to_string()),
            (Some(signature), Some(function)) => reader
                .boundary(function, &slot.module, signature)
                .map(|b| (signature.clone(), b))
                .map_err(|why| format!("경계를 넘을 수 없는 타입입니다: {why}")),
        };
        out.insert(id, found);
    }
    out
}

/// The outside module's name as `partial_facts.mjs` reports it, without
/// `node:`.
fn module_name(name: &str) -> &str {
    name.strip_prefix("node:").unwrap_or(name)
}

/// Whether a global the function names (`Math.random`, `console.log`,
/// `this`) is one of `list` (a name or its object).
fn names_any(list: &[&str], used: &str) -> bool {
    list.contains(&used)
        || used
            .split_once('.')
            .is_some_and(|(object, _)| list.contains(&object))
}

/// The reasons of one function that are its own.
fn own_reasons(
    f: &FunctionFacts,
    errors: &BTreeSet<String>,
    unsupported: &[(u32, String)],
    boundary: Option<&Result<(String, Boundary), String>>,
    shared: &BTreeSet<String>,
) -> Vec<Reason> {
    let mut reasons = Vec::new();
    let pick = |list: &[&str], used: &[String]| -> Vec<String> {
        used.iter()
            .filter(|u| names_any(list, u))
            .cloned()
            .collect()
    };
    let modules_in = |list: &[&str]| -> Vec<String> {
        f.external
            .iter()
            .filter(|m| list.contains(&module_name(m)))
            .cloned()
            .collect()
    };
    let io: Vec<String> = pick(IO_GLOBALS, &f.builtins)
        .into_iter()
        .chain(modules_in(IO_MODULES))
        .collect();
    if !io.is_empty() {
        reasons.push(Reason::new(
            "io",
            format!("파일·입출력에 닿습니다: {}", io.join(", ")),
        ));
    }
    let nondeterministic: Vec<String> = pick(NONDETERMINISTIC_GLOBALS, &f.builtins)
        .into_iter()
        .chain(modules_in(NONDETERMINISTIC_MODULES))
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
    let dynamic: Vec<String> = pick(DYNAMIC_GLOBALS, &f.builtins)
        .into_iter()
        .chain(modules_in(DYNAMIC_MODULES))
        .collect();
    if !dynamic.is_empty() {
        reasons.push(Reason::new(
            "dynamic",
            format!(
                "이름이나 객체를 실행 중에 찾거나 코드를 실행합니다: {}",
                dynamic.join(", ")
            ),
        ));
    }
    let known: Vec<&str> = IO_MODULES
        .iter()
        .chain(NONDETERMINISTIC_MODULES)
        .chain(DYNAMIC_MODULES)
        .copied()
        .collect();
    let framework: Vec<String> = f
        .external
        .iter()
        .filter(|m| !known.contains(&module_name(m)))
        .cloned()
        .collect();
    if !framework.is_empty() {
        reasons.push(Reason::new(
            "framework",
            format!(
                "프로젝트 밖 모듈을 씁니다(프레임워크·라이브러리는 core로 옮기지 않습니다): {}",
                framework.join(", ")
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
    let classes: Vec<&str> = f
        .classes
        .iter()
        .filter(|c| !errors.contains(*c))
        .map(String::as_str)
        .collect();
    if !classes.is_empty() {
        reasons.push(Reason::new(
            "project_class",
            format!(
                "프로젝트 클래스를 씁니다(5A-ts는 클래스 인스턴스를 경계로 넘기지 않습니다. Error를 잇는 클래스는 이름과 메시지로 넘깁니다): {}",
                classes.join(", ")
            ),
        ));
    }
    // `unsupported` is sorted by line: only the function's own lines.
    let from = unsupported.partition_point(|(line, _)| *line < f.code_line);
    for (line, construct) in unsupported[from..]
        .iter()
        .take_while(|(line, _)| *line <= f.end_line)
    {
        reasons.push(Reason::new(
            "unsupported",
            format!("변환 범위 밖 구문입니다({line}행): {construct}"),
        ));
    }
    if f.method {
        reasons.push(Reason::new(
            "method",
            "메서드입니다(5A-ts는 모듈 수준 함수와 const 화살표 함수만 옮깁니다)",
        ));
    }
    if f.is_async {
        reasons.push(Reason::new("async", "async 함수입니다"));
    }
    if f.generator {
        reasons.push(Reason::new("generator", "제너레이터입니다"));
    }
    let rest: Vec<&str> = f
        .params
        .iter()
        .filter(|p| p.kind == "var_positional")
        .map(|p| p.name.as_str())
        .collect();
    if !rest.is_empty() {
        reasons.push(Reason::new(
            "variadic",
            format!("...나머지 매개변수가 있습니다: {}", rest.join(", ")),
        ));
    }
    if f.params.iter().any(|p| p.kind == "pattern") {
        reasons.push(Reason::new(
            "variadic",
            "구조 분해 매개변수가 있습니다(연결 코드가 인자를 그대로 넘길 수 없습니다)",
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
    if !f.method {
        match boundary {
            Some(Ok(_)) => {}
            Some(Err(why)) => reasons.push(Reason::new("boundary", why.clone())),
            None => reasons.push(Reason::new("boundary", "뼈대에 이 함수의 자리가 없습니다")),
        }
    }
    reasons
}

/// Why no call the cases made to `f` would cross, or None when one would
/// or a call's shapes were not written.
fn no_call_crosses(boundary: &Boundary, f: &FunctionFacts, types: &ArgTypes) -> Option<String> {
    if types.calls == 0 || types.written != types.calls {
        return None;
    }
    let mut first: Option<(usize, Value)> = None;
    for text in &types.combos {
        let combo: Vec<Value> = serde_json::from_str(text).ok()?;
        if combo.len() != boundary.params.len() {
            return None;
        }
        let i = combo
            .iter()
            .zip(&boundary.params)
            .position(|(observed, (_, expected, _))| !shape::accepts(expected, observed))?;
        if first.is_none() {
            first = Some((i, combo[i].clone()));
        }
    }
    let (i, observed) = first?;
    let name = f.params.get(i).map_or("?", |p| p.name.as_str());
    Some(format!(
        "케이스의 호출 {}번 모두 인자가 경계 타입과 맞지 않아 원본으로 되돌아갑니다. 예: 매개변수 {} (경계 {}, 케이스의 값 {})",
        types.calls,
        escape_controls(name),
        boundary.params[i].1.ts(),
        escape_controls(&shape::shape_text(&observed))
    ))
}

/// Judges every function of `facts`.
pub fn analyze(
    program: &Program,
    facts: &TsFacts,
    skeleton: &Skeleton,
    measured: Option<Measured>,
    entry: Option<&str>,
) -> Analysis {
    let facts_ = &facts.facts;
    let mut errors = BTreeSet::new();
    let mut shared = BTreeSet::new();
    for module in &program.modules {
        for item in &module.items {
            match item {
                Item::Class(c) if !c.error_chain.is_empty() => {
                    errors.insert(format!("{}:{}", module.file, c.name));
                }
                Item::Const(c) if c.mutated => {
                    shared.insert(format!("{}:{}", module.file, c.name));
                }
                _ => {}
            }
        }
    }
    let boundaries = boundaries(program, skeleton);
    let mut unsupported: BTreeMap<&str, Vec<(u32, String)>> = BTreeMap::new();
    for u in &program.unsupported {
        unsupported
            .entry(u.file.as_str())
            .or_default()
            .push((u.line, u.construct.clone()));
    }
    for list in unsupported.values_mut() {
        list.sort();
    }
    let index: BTreeMap<&str, usize> = facts_
        .functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.id.as_str(), i))
        .collect();
    let callees: Vec<Vec<usize>> = facts_
        .functions
        .iter()
        .map(|f| {
            f.calls
                .iter()
                .filter_map(|c| index.get(c.as_str()).copied())
                .collect()
        })
        .collect();
    let mut judged = Vec::with_capacity(facts_.functions.len());
    for f in &facts_.functions {
        let boundary = boundaries.get(&f.id);
        let mut reasons = own_reasons(
            f,
            &errors,
            unsupported.get(f.file.as_str()).map_or(&[], Vec::as_slice),
            boundary,
            &shared,
        );
        let key = (f.file.clone(), f.code_line);
        if let Some(ran) = measured.as_ref().and_then(|m| m.mutated.get(&key)) {
            let names: Vec<&str> = ran
                .iter()
                .map(String::as_str)
                .filter(|n| !f.mutated_params.iter().any(|m| m == n))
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
        if let Some(Ok((_, b))) = boundary
            && let Some(types) = measured.as_ref().and_then(|m| m.types.get(&key))
            && let Some(detail) = no_call_crosses(b, f, types)
        {
            reasons.push(Reason::new("arg_types", detail));
        }
        // A returned object the arguments reach: the core hands back a new
        // one, so `===` with it fails and a caller changing it no longer
        // changes its argument (issue #94, as Python's issue #92).
        if measured.as_ref().is_some_and(|m| m.aliased.contains(&key)) {
            reasons.push(Reason::new(
                "returns_argument",
                "케이스를 실행해 보니 인자에서 닿는 객체(배열, 객체, Map)를 그대로 돌려줍니다. 경계를 넘으면 새 객체가 되어, 돌려받은 값이 인자 안의 객체와 같지 않고(===), 호출한 쪽이 그 값을 바꿔도 인자는 바뀌지 않습니다",
            ));
        } else if measured
            .as_ref()
            .is_some_and(|m| m.alias_unchecked.contains(&key))
        {
            // Not checked is not judged (issue #99, Momus's review of PR
            // #98: `firstLate`, called after the run's limit, returned
            // `rows[0]` and stayed first).
            reasons.push(Reason::new(
                "returns_unchecked",
                "케이스의 호출 가운데 돌려준 값이 인자에서 닿는 객체인지 끝까지 확인하지 못한 호출이 있습니다(인자나 돌려준 값이 값 10만 개를 넘었거나, 실행의 확인 한도에 닿음). 확인하지 못한 함수는 뺍니다",
            ));
        }
        // A crossing cost not known is not judged (issue #99: calls past
        // the run's limit counted no values, so the same function scored
        // -435 ms or +14 ms by where it was called). Calls counted before
        // stand for the others, as the first MAX_CALLS do for the rest
        // (Momus on PR #100: `hot`, counted 50 times and called 250 more
        // past the limit, was left out).
        if measured.as_ref().is_some_and(|m| {
            m.values_unchecked.contains(&key) && m.values.get(&key).is_none_or(|v| v.calls == 0)
        }) {
            reasons.push(Reason::new(
                "cost_unchecked",
                "케이스의 호출 가운데 경계를 넘는 값의 수를 센 호출이 하나도 없습니다(모두 실행의 확인 한도에 닿은 뒤 배열·객체·Map을 주고받음). 경계 비용을 모르므로 뺍니다",
            ));
        }
        if entry == Some(f.file.as_str())
            && let Some(line) = facts_.runs_at_import.get(&f.file)
        {
            reasons.push(Reason::new(
                "entry_script",
                format!(
                    "진입 파일이 import될 때 코드를 실행합니다({}:{line}). 함수 대조가 이 파일을 import하면 프로그램이 돌아가므로 뺍니다. 함수를 다른 모듈로 옮겨 주세요",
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
            signature: boundary
                .and_then(|b| b.as_ref().ok())
                .map(|(s, _)| s.clone()),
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
    let keys: Vec<(String, u32)> = facts_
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
            call_seconds: TS_BOUNDARY_SECONDS,
            value_seconds: TS_VALUE_SECONDS,
            field_seconds: TS_FIELD_SECONDS,
            unit_seconds: TS_UNIT_SECONDS,
        },
        Records::default(),
    )
}

/// The time of one `.cpuprofile` added to `measured.profile`, per
/// function (`by_prof`: V8's (file, line, column) to the function's
/// profile key). A function's total is the time of its outermost frames
/// and everything below them (a recursive call is not counted twice).
fn add_profile(
    measured: &mut Measured,
    profile: &Value,
    src: &Path,
    by_prof: &BTreeMap<(String, u32, u32), (String, u32)>,
) -> Option<()> {
    let nodes = profile["nodes"].as_array()?;
    let samples = profile["samples"].as_array()?;
    let deltas = profile["timeDeltas"].as_array()?;
    let mut at: BTreeMap<u64, usize> = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate() {
        at.insert(node["id"].as_u64()?, i);
    }
    let n = nodes.len();
    let mut keys: Vec<Option<(String, u32)>> = Vec::with_capacity(n);
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut has_parent = vec![false; n];
    let src_text = src.to_string_lossy();
    for (i, node) in nodes.iter().enumerate() {
        let frame = &node["callFrame"];
        let key = frame["url"]
            .as_str()
            .and_then(tsp::url_path)
            .and_then(|p| p.strip_prefix(&format!("{src_text}/")).map(str::to_string))
            .and_then(|rel| {
                let line = frame["lineNumber"].as_u64()? as u32;
                let column = frame["columnNumber"].as_u64()? as u32;
                by_prof.get(&(rel, line, column)).cloned()
            });
        keys.push(key);
        for child in node["children"].as_array().into_iter().flatten() {
            let c = *at.get(&child.as_u64()?)?;
            children[i].push(c);
            has_parent[c] = true;
        }
    }
    let mut own = vec![0.0f64; n];
    for (i, sample) in samples.iter().enumerate() {
        let node = *at.get(&sample.as_u64()?)?;
        // The time until the next sample belongs to this one.
        let dt = deltas
            .get(i + 1)
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0)
            / 1e6;
        own[node] += dt;
    }
    let wall = (profile["endTime"].as_f64()? - profile["startTime"].as_f64()?).max(0.0) / 1e6;
    measured.wall_s += wall;
    // Subtree times, children before parents (an explicit stack: deep
    // recursion makes deep trees).
    let roots: Vec<usize> = (0..n).filter(|&i| !has_parent[i]).collect();
    let mut order = Vec::with_capacity(n);
    let mut stack = roots.clone();
    let mut seen = vec![false; n];
    while let Some(v) = stack.pop() {
        if std::mem::replace(&mut seen[v], true) {
            continue;
        }
        order.push(v);
        stack.extend(children[v].iter().copied());
    }
    let mut subtree = own.clone();
    for &v in order.iter().rev() {
        let below: f64 = children[v].iter().map(|&c| subtree[c]).sum();
        subtree[v] += below;
    }
    let mut active: BTreeMap<(String, u32), usize> = BTreeMap::new();
    let mut walk: Vec<(usize, bool)> = roots.iter().map(|&r| (r, false)).collect();
    let mut entered = vec![false; n];
    while let Some((v, leaving)) = walk.pop() {
        if leaving {
            if let Some(key) = &keys[v]
                && let Some(count) = active.get_mut(key)
            {
                *count -= 1;
            }
            continue;
        }
        if std::mem::replace(&mut entered[v], true) {
            continue;
        }
        if let Some(key) = &keys[v] {
            let count = active.entry(key.clone()).or_insert(0);
            let entry = measured.profile.entry(key.clone()).or_default();
            if *count == 0 {
                entry.total_s += subtree[v];
            }
            entry.own_s += own[v];
            *count += 1;
        }
        walk.push((v, true));
        walk.extend(children[v].iter().map(|&c| (c, false)));
    }
    Some(())
}

/// Runs every case of a TypeScript sample twice, confined as `compare`
/// runs the original: under `--cpu-prof`, then on a copy whose functions
/// in `watch` report their calls (`partial_hooks.mjs observe`).
pub fn measure(
    sample: &Sample,
    facts: &TsFacts,
    watch: &[&FunctionFacts],
    isolation: crate::sandbox::Isolation,
) -> Result<Measured, Error> {
    let src = frontend::source_folder(&sample.src_dir())?
        .canonicalize()
        .map_err(|e| Error::failed(format!("src 폴더를 열지 못했습니다: {e}")))?;
    let argv = sample::expand(&sample.run, &src, None);
    let not_node = || {
        Error::usage(
            "TypeScript 부분 변환은 [original] run이 node로 시작해야 합니다(프로파일러와 연결 코드의 기록은 Node 옵션입니다)",
        )
    };
    let mut by_prof = BTreeMap::new();
    let mut by_id: BTreeMap<&str, (String, u32)> = BTreeMap::new();
    for f in &facts.facts.functions {
        by_id.insert(f.id.as_str(), (f.file.clone(), f.code_line));
        if let Some(p) = facts.positions.get(&f.id) {
            by_prof.insert(
                (f.file.clone(), p.prof.0, p.prof.1),
                (f.file.clone(), f.code_line),
            );
        }
    }
    let mut measured = Measured::default();
    // The profile, on the original.
    let folder = record_name("cpu-prof")
        .trim_end_matches(".json")
        .to_string();
    let flags: Vec<OsString> = vec![
        "--cpu-prof".into(),
        format!("--cpu-prof-dir={folder}").into(),
        "--cpu-prof-interval=100".into(),
    ];
    let full = tsp::node_argv(&argv, &flags).ok_or_else(not_node)?;
    let jail = commands::original_jail(isolation, &full, &src, None, None);
    for case in &sample.cases {
        match exec::run_case(&full, case, &jail) {
            Ok((observed, _)) => {
                let mut found = 0;
                for (path, bytes) in &observed.files {
                    if !path.starts_with(&format!("{folder}/")) || !path.ends_with(".cpuprofile") {
                        continue;
                    }
                    let added = serde_json::from_slice::<Value>(bytes)
                        .ok()
                        .and_then(|p| add_profile(&mut measured, &p, &src, &by_prof));
                    if added.is_some() {
                        found += 1;
                    }
                }
                if found == 0 {
                    measured
                        .missing
                        .push(format!("{} (profile): 기록이 없습니다", case.name));
                } else {
                    measured.cases += 1;
                }
            }
            Err(e) => measured
                .missing
                .push(format!("{} (profile): {e}", case.name)),
        }
    }
    if watch.is_empty() {
        return Ok(measured);
    }
    // The calls, on a copy whose candidates report them.
    let dir = fsutil::temp_dir("rustport-watch-")
        .map_err(|e| Error::failed(format!("임시 폴더를 만들지 못했습니다: {e}")))?;
    let copy = dir.path().join("src");
    fsutil::copy_tree(&src, &copy, TREE_LIMITS, &[])
        .map_err(|e| Error::failed(format!("원본 소스를 복사하지 못했습니다: {e}")))?;
    tsp::link(
        &copy,
        &tsp::link_json(
            "watch",
            watch
                .iter()
                .map(|f| (f.id.as_str(), f.file.as_str(), f.name.as_str(), None)),
        ),
    )?;
    let copy = copy
        .canonicalize()
        .map_err(|e| Error::failed(format!("복사본을 열지 못했습니다: {e}")))?;
    let argv = sample::expand(&sample.run, &copy, None);
    let record = record_name("observe");
    let full =
        tsp::node_argv(&argv, &[tsp::hooks_flag("observe", &record)]).ok_or_else(not_node)?;
    let hooks_dir = frontend::ts_frontend_dir();
    let jail = commands::original_jail(isolation, &full, &copy, None, Some(&hooks_dir));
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
                        .push(format!("{} (observe): 기록이 없습니다", case.name));
                    continue;
                }
            },
            Err(e) => {
                measured
                    .missing
                    .push(format!("{} (observe): {e}", case.name));
                continue;
            }
        };
        if one["stopped"].as_bool() == Some(true) {
            measured.partly_checked.push(case.name.clone());
        }
        for (id, seen) in one["types"].as_object().into_iter().flatten() {
            let Some(key) = by_id.get(id.as_str()) else {
                continue;
            };
            let calls = seen["calls"].as_u64().unwrap_or(u64::MAX);
            measured.profile.entry(key.clone()).or_default().calls +=
                seen["calls"].as_u64().unwrap_or(0);
            let counted = measured.values.entry(key.clone()).or_default();
            counted.calls = counted
                .calls
                .saturating_add(seen["counted"].as_u64().unwrap_or(0));
            counted.values = counted
                .values
                .saturating_add(seen["values"].as_u64().unwrap_or(0));
            counted.fields = counted
                .fields
                .saturating_add(seen["fields"].as_u64().unwrap_or(0));
            counted.units = counted
                .units
                .saturating_add(seen["units"].as_u64().unwrap_or(0));
            // Not known is not judged: a record without the flag is not
            // trusted either.
            if seen["uncounted"].as_bool() != Some(false) {
                measured.values_unchecked.insert(key.clone());
            }
            let entry = measured.types.entry(key.clone()).or_default();
            entry.calls = entry.calls.saturating_add(calls);
            entry.written = entry
                .written
                .saturating_add(seen["written"].as_u64().unwrap_or(0));
            for combo in seen["combos"].as_array().into_iter().flatten() {
                entry.combos.insert(combo.to_string());
            }
        }
        for (id, names) in one["mutated"].as_object().into_iter().flatten() {
            let Some(key) = by_id.get(id.as_str()) else {
                continue;
            };
            measured.mutated.entry(key.clone()).or_default().extend(
                names
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|n| n.as_str().map(str::to_string)),
            );
        }
        for id in one["aliased"].as_array().into_iter().flatten() {
            if let Some(key) = id.as_str().and_then(|id| by_id.get(id)) {
                measured.aliased.insert(key.clone());
            }
        }
        for id in one["alias_unchecked"].as_array().into_iter().flatten() {
            if let Some(key) = id.as_str().and_then(|id| by_id.get(id)) {
                measured.alias_unchecked.insert(key.clone());
            }
        }
    }
    Ok(measured)
}

/// `rustport suggest` on a TypeScript project.
pub fn suggest(options: &SuggestOptions) -> Result<bool, Error> {
    let isolation = convert::isolation()?;
    let (input, facts, skeleton) = read_ts(&options.project, options.lang, options.json)?;
    let entry = input.sample.as_ref().and_then(entry_file);
    let measured = match &input.sample {
        Some(sample) => {
            // Only the functions nothing else leaves out report their
            // calls (the copy's other functions run as they are).
            let first = analyze(&input.program, &facts, &skeleton, None, entry.as_deref());
            let watch: Vec<&FunctionFacts> = facts
                .facts
                .functions
                .iter()
                .filter(|f| first.get(&f.id).is_some_and(|j| j.reasons.is_empty()))
                .collect();
            let measured = measure(sample, &facts, &watch, isolation)?;
            for why in &measured.missing {
                progress(
                    options.json,
                    &format!("  프로파일 없음  {}", escape_controls(why)),
                );
            }
            for case in &measured.partly_checked {
                progress(
                    options.json,
                    &format!(
                        "  일부만 확인  {}: 값을 너무 많이 살펴 뒤의 호출은 인자 변경, 인자 모양, 돌려준 인자, 경계를 넘는 값의 수를 보지 않았습니다. 돌려준 인자나 값의 수를 확인하지 못한 함수는 뺍니다(returns_unchecked, cost_unchecked). 인자 변경은 고른 함수를 compare가 다시 확인합니다",
                        escape_controls(case)
                    ),
                );
            }
            Some(measured)
        }
        None => None,
    };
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
    let out = options
        .out
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from(SUGGEST_FILE));
    std::fs::write(&out, format!("{text}\n"))
        .map_err(|e| Error::failed(format!("파일을 쓰지 못했습니다: {}: {e}", show_path(&out))))?;
    if options.json {
        say!("{text}");
    } else {
        suggest::print_table(&analysis, TS_BOUNDARY_SECONDS * 1e6);
        say!("결과 파일: {}", show_path(&out));
    }
    Ok(true)
}

/// `rustport-suggest.json` for TypeScript.
pub fn report_json(analysis: &Analysis, facts: &TsFacts) -> Value {
    let (candidates, excluded): (Vec<&Judged>, Vec<&Judged>) =
        analysis.judged.iter().partition(|j| j.reasons.is_empty());
    serde_json::json!({
        "schema_version": TS_SCHEMA_VERSION,
        "lang": "ts",
        "node": facts.node,
        "boundary_cost_us": TS_BOUNDARY_SECONDS * 1e6,
        "profiled_cases": analysis.measured.as_ref().map(|m| m.cases),
        "partly_checked_cases": analysis.measured.as_ref().map(|m| &m.partly_checked),
        "wall_s": analysis.measured.as_ref().map(|m| m.wall_s),
        "candidates": candidates,
        "excluded": excluded,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A recursive function's time counts once; a caller's total holds
    /// its callees'.
    #[test]
    fn profile_totals_count_recursion_once() {
        let src = Path::new("/p/src");
        let frame =
            |line: u32| json!({"url": "file:///p/src/a.ts", "lineNumber": line, "columnNumber": 4});
        // root(1) -> f(2) -> f(3) -> g(4); samples: f, f(inner), g, g.
        let profile = json!({
            "nodes": [
                {"id": 1, "callFrame": {"url": "", "lineNumber": -1, "columnNumber": -1}, "children": [2]},
                {"id": 2, "callFrame": frame(0), "children": [3]},
                {"id": 3, "callFrame": frame(0), "children": [4]},
                {"id": 4, "callFrame": frame(9), "children": []},
            ],
            "samples": [2, 3, 4, 4],
            "timeDeltas": [0, 1000, 1000, 1000],
            "startTime": 0,
            "endTime": 4000,
        });
        let by_prof = BTreeMap::from([
            (("a.ts".to_string(), 0, 4), ("a.ts".to_string(), 1)),
            (("a.ts".to_string(), 9, 4), ("a.ts".to_string(), 10)),
        ]);
        let mut m = Measured::default();
        add_profile(&mut m, &profile, src, &by_prof).unwrap();
        let f = m.profile[&("a.ts".to_string(), 1)];
        let g = m.profile[&("a.ts".to_string(), 10)];
        // f: own 2ms (samples 0 and 1), total 3ms (the last sample's time
        // is not known); g: 1ms.
        assert!((f.own_s - 0.002).abs() < 1e-9, "{f:?}");
        assert!((f.total_s - 0.003).abs() < 1e-9, "{f:?}");
        assert!((g.total_s - 0.001).abs() < 1e-9, "{g:?}");
        assert!((m.wall_s - 0.004).abs() < 1e-9);
    }

    #[test]
    fn globals_match_by_name_or_object() {
        assert!(names_any(IO_GLOBALS, "console.log"));
        assert!(names_any(NONDETERMINISTIC_GLOBALS, "Math.random"));
        assert!(!names_any(NONDETERMINISTIC_GLOBALS, "Math.max"));
        assert!(names_any(DYNAMIC_GLOBALS, "Reflect.apply"));
    }

    /// A recursion 20000 deep (two functions calling each other) is walked
    /// without the stack, in linear time: each function's total is its
    /// outermost frame's.
    #[test]
    fn deep_profiles_are_walked_in_linear_time() {
        let src = Path::new("/p/src");
        let by_prof = BTreeMap::from([
            (("a.ts".to_string(), 0, 4), ("a.ts".to_string(), 1)),
            (("a.ts".to_string(), 9, 4), ("a.ts".to_string(), 10)),
        ]);
        let mut took = Vec::new();
        for n in [20_000u64, 40_000] {
            let mut nodes = vec![
                json!({"id": 1, "callFrame": {"url": "", "lineNumber": -1, "columnNumber": -1}, "children": [2]}),
            ];
            for id in 2..=n + 1 {
                let line = if id % 2 == 0 { 0 } else { 9 };
                let children = if id <= n { json!([id + 1]) } else { json!([]) };
                nodes.push(json!({
                    "id": id,
                    "callFrame": {"url": "file:///p/src/a.ts", "lineNumber": line, "columnNumber": 4},
                    "children": children,
                }));
            }
            // One sample at the bottom of the recursion, one at the top.
            let profile = json!({
                "nodes": nodes,
                "samples": [n + 1, 2],
                "timeDeltas": [0, 1000],
                "startTime": 0,
                "endTime": 2000,
            });
            let started = std::time::Instant::now();
            let mut m = Measured::default();
            add_profile(&mut m, &profile, src, &by_prof).unwrap();
            took.push(started.elapsed().as_secs_f64());
            let f = m.profile[&("a.ts".to_string(), 1)];
            let g = m.profile[&("a.ts".to_string(), 10)];
            assert!((f.total_s - 0.001).abs() < 1e-9, "{f:?}");
            assert!((g.total_s - 0.001).abs() < 1e-9, "{g:?}");
        }
        assert!(took[0] < 5.0, "{took:?}");
        // Twice the depth: about twice the time (four times would be
        // quadratic).
        assert!(took[1] < 3.0 * took[0] + 0.5, "{took:?}");
    }
}
