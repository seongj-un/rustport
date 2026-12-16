//! The linking code of a C partial conversion (docs/partial.md "C"): the
//! rules rewrite a copy of the program's sources, never the originals.
//!
//! - Each chosen function's definition stays, renamed `__rustport_orig_<name>`
//!   and made `static`; a prototype of the function goes before it (its own
//!   recursive calls reach the new function). At the end of its file a new
//!   definition with the original's name and C signature calls the bind
//!   library: in a run build it returns the core's value, or counts why it
//!   could not (a refused pointer or length, a panic) and returns the
//!   original's; in a comparison build it runs both on every call (the core
//!   on copies of the buffers it writes), compares them and times each.
//! - The structs that cross are asserted against the compiler's layout
//!   (`_Static_assert` of size, alignment and every field's offset), and
//!   every argument's and the return's C type against the bind's
//!   (`_Generic`).
//!
//! Every edit is at a byte offset clang gave; one pass per file.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::partial::c::facts::{CFacts, CFunction};
use crate::partial::c::profile::{plain_text, record_ok};
use crate::partial::c::shape::{CFieldTy, CPass, CRet, CStruct, Scalar};
use crate::partial::c::{CBoundFn, CPlan, PREFIX, check_name, export_name, original_name};

/// The runtime of a linked build (`link.c`).
pub const LINK_C: &str = include_str!("rt/link.c");
/// Its name in the copy.
pub const LINK_FILE: &str = "__rustport_link.c";

/// Which linked build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The core answers; a refused or panicking call goes back to the
    /// original, counted.
    Run,
    /// Every call runs the original and the core, compared and timed.
    Check,
}

/// `link.c` for `plan`: the ids, the build's mode and the record name.
pub fn link_runtime(plan: &CPlan, mode: Mode, record: &str) -> Result<String, String> {
    if !record_ok(record) {
        return Err(format!("기록 파일 이름이 이상합니다: {record}"));
    }
    let ids: Vec<String> = plan
        .functions
        .iter()
        .map(|f| {
            if plain_text(&f.id) {
                Ok(format!("\"{}\"", f.id))
            } else {
                Err(format!("함수 ID에 쓸 수 없는 글자가 있습니다: {}", f.id))
            }
        })
        .collect::<Result<_, _>>()?;
    Ok(LINK_C
        .replace("@COUNT@", &plan.functions.len().to_string())
        .replace("@CHECK@", if mode == Mode::Check { "1" } else { "0" })
        .replace("@RECORD@", record)
        .replace("@IDS@", &ids.join(", ")))
}

/// One edit: `text` in place of bytes `at..end`.
struct Edit {
    at: usize,
    end: usize,
    text: String,
}

/// `text` with `edits` made in one pass from the start (linear in the
/// file and the edits, however many there are); None when two overlap or
/// one is not on a character boundary.
fn apply(text: &str, mut edits: Vec<Edit>) -> Option<String> {
    edits.sort_by(|a, b| a.at.cmp(&b.at).then(a.end.cmp(&b.end)));
    let added: usize = edits.iter().map(|e| e.text.len()).sum();
    let mut out = String::with_capacity(text.len() + added);
    let mut at = 0;
    for e in edits {
        out.push_str(text.get(at..e.at)?);
        out.push_str(&e.text);
        at = e.end;
    }
    out.push_str(text.get(at..)?);
    Some(out)
}

fn arg(i: usize) -> String {
    format!("{PREFIX}a{i}")
}

/// `ret name(T0 a0, ...)` (`with_names`), or with the types alone.
fn declarator(f: &CBoundFn, name: &str, with_names: bool) -> String {
    let params: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if with_names {
                format!("{} {}", p.c_type, arg(i))
            } else {
                p.c_type.clone()
            }
        })
        .collect();
    let list = if params.is_empty() {
        "void".to_string()
    } else {
        params.join(", ")
    };
    format!("{} {name}({list})", f.c_returns)
}

fn args(f: &CBoundFn) -> Vec<String> {
    (0..f.params.len()).map(arg).collect()
}

/// The comparison of two values of a struct, field by field (`a`, `b`:
/// the paths to them).
fn struct_eq(structs: &[CStruct], index: usize, a: &str, b: &str, out: &mut Vec<String>) {
    for f in &structs[index].fields {
        let (fa, fb) = (format!("{a}.{}", f.c_name), format!("{b}.{}", f.c_name));
        match &f.ty {
            CFieldTy::Value { c, .. } => out.push(value_eq(*c, &fa, &fb)),
            CFieldTy::Struct { index } => struct_eq(structs, *index, &fa, &fb, out),
        }
    }
}

/// Two numbers are the same: floats by their bits (NaN, -0).
fn value_eq(c: Scalar, a: &str, b: &str) -> String {
    match c {
        Scalar::F32 | Scalar::F64 => format!("{PREFIX}eq(&{a}, &{b}, sizeof {a})"),
        _ => format!("{a} == {b}"),
    }
}

/// The C types a value of `s` may have on x86_64 Linux (`_Generic`
/// associations): the compiler checks the plan's ABI type against the
/// declaration, so a mismatch fails the build instead of the call.
fn c_types_of(s: Scalar) -> &'static [&'static str] {
    match s {
        Scalar::I8 => &["char", "signed char"],
        Scalar::U8 => &["unsigned char"],
        Scalar::I16 => &["short"],
        Scalar::U16 => &["unsigned short"],
        Scalar::I32 => &["int"],
        Scalar::U32 => &["unsigned int"],
        Scalar::I64 | Scalar::Isize => &["long", "long long"],
        Scalar::U64 | Scalar::Usize => &["unsigned long", "unsigned long long"],
        Scalar::F32 => &["float"],
        Scalar::F64 => &["double"],
        Scalar::Bool => &["_Bool"],
    }
}

/// `_Static_assert` that `expr` has one of `types`.
fn type_assert(expr: &str, types: &[&str], what: &str) -> String {
    let list: Vec<String> = types.iter().map(|t| format!("{t}: 1")).collect();
    format!(
        "    _Static_assert(_Generic(({expr}), {}, default: 0), \"rustport: {what} is not the type the bind library takes\");\n",
        list.join(", ")
    )
}

/// The asserts of every argument's type (and the return's, through
/// `ret`: a variable of the return type) of a plan function.
fn type_asserts(plan: &CPlan, f: &CBoundFn, ret: Option<&str>) -> String {
    let mut out = String::new();
    let spelled = |index: usize| plan.structs[index].c_type.clone().unwrap_or_default();
    for (i, p) in f.params.iter().enumerate() {
        let a = arg(i);
        match &p.pass {
            CPass::Value { c, .. } => out.push_str(&type_assert(&a, c_types_of(*c), &p.name)),
            CPass::Slice { c, .. } | CPass::Ref { c, .. } => {
                out.push_str(&type_assert(&format!("*{a}"), c_types_of(*c), &p.name));
            }
            CPass::Str => out.push_str(&type_assert(
                &format!("*{a}"),
                &["char", "signed char", "unsigned char"],
                &p.name,
            )),
            CPass::Struct { index } => out.push_str(&type_assert(&a, &[&spelled(*index)], &p.name)),
            CPass::StructRef { index } => {
                out.push_str(&type_assert(&format!("*{a}"), &[&spelled(*index)], &p.name));
            }
        }
    }
    if let Some(ret) = ret {
        match &f.returns {
            CRet::Void => {}
            CRet::Value { c, .. } => out.push_str(&type_assert(ret, c_types_of(*c), "the return")),
            CRet::Struct { index } => {
                out.push_str(&type_assert(ret, &[&spelled(*index)], "the return"))
            }
        }
    }
    out
}

/// The asserts of struct `index`'s layout, nested fields by their paths.
fn layout_asserts(structs: &[CStruct], index: usize, out: &mut String) {
    let s = &structs[index];
    let Some(ct) = &s.c_type else {
        return;
    };
    let _ = writeln!(
        out,
        "_Static_assert(sizeof({ct}) == {} && _Alignof({ct}) == {}, \"rustport: {ct} is laid out otherwise than the bind library expects\");",
        s.size, s.align
    );
    let mut fields = Vec::new();
    field_offsets(structs, index, "", 0, &mut fields);
    for (path, offset) in fields {
        let _ = writeln!(
            out,
            "_Static_assert(__builtin_offsetof({ct}, {path}) == {offset}, \"rustport: {ct}.{path} is not where the bind library expects\");"
        );
    }
}

fn field_offsets(
    structs: &[CStruct],
    index: usize,
    prefix: &str,
    base: u64,
    out: &mut Vec<(String, u64)>,
) {
    for f in &structs[index].fields {
        let path = format!("{prefix}{}", f.c_name);
        out.push((path.clone(), base + f.offset));
        if let CFieldTy::Struct { index } = &f.ty {
            field_offsets(structs, *index, &format!("{path}."), base + f.offset, out);
        }
    }
}

/// The new definition of plan function `index`.
fn stub(plan: &CPlan, index: usize, mode: Mode) -> String {
    let f = &plan.functions[index];
    let storage = if f.is_static { "static " } else { "" };
    let mut out = format!("\n{storage}{}\n{{\n", declarator(f, &f.name, true));
    let all = args(f);
    let orig = format!("{}({})", original_name(&f.name), all.join(", "));
    let has_value = !matches!(f.returns, CRet::Void);
    match mode {
        Mode::Run => {
            let mut call = Vec::new();
            if has_value {
                let _ = writeln!(out, "    {} {PREFIX}v;", f.c_returns);
                call.push(format!("&{PREFIX}v"));
            }
            let ret = format!("{PREFIX}v");
            out.push_str(&type_asserts(plan, f, has_value.then_some(ret.as_str())));
            call.extend(all.iter().cloned());
            let _ = writeln!(
                out,
                "    int {PREFIX}s = {}({});\n    if ({PREFIX}s == 0)\n        return{};\n    {PREFIX}back({index}, {PREFIX}s);\n    {}{orig};\n}}",
                export_name(index),
                call.join(", "),
                if has_value {
                    format!(" {PREFIX}v")
                } else {
                    String::new()
                },
                if has_value { "return " } else { "" },
            );
        }
        Mode::Check => {
            if has_value {
                let _ = writeln!(
                    out,
                    "    {} {PREFIX}w;\n    {} {PREFIX}g;",
                    f.c_returns, f.c_returns
                );
            }
            let ret = format!("{PREFIX}w");
            out.push_str(&type_asserts(plan, f, has_value.then_some(ret.as_str())));
            let _ = writeln!(
                out,
                "    unsigned long long {PREFIX}t0, {PREFIX}t1, {PREFIX}t2;\n    int {PREFIX}s = {}({});\n    if ({PREFIX}s != 0) {{\n        {PREFIX}judge({index}, {PREFIX}s, 0, 0ULL, 0ULL);\n        {}{orig};{}\n    }}",
                check_name(index),
                all.join(", "),
                if has_value { "return " } else { "" },
                if has_value { "" } else { "\n        return;" },
            );
            // The buffers the core writes: copies, so the original writes
            // the program's own.
            let mut copies = Vec::new();
            for (i, p) in f.params.iter().enumerate() {
                let bytes = match &p.pass {
                    CPass::Slice {
                        len, mutable: true, ..
                    } => format!("(__SIZE_TYPE__){} * sizeof *{}", arg(*len), arg(i)),
                    CPass::Ref { mutable: true, .. } => format!("sizeof *{}", arg(i)),
                    _ => continue,
                };
                let _ = writeln!(
                    out,
                    "    void *{PREFIX}k{i} = {PREFIX}copy({}, {bytes});",
                    arg(i)
                );
                copies.push((i, bytes));
            }
            let mut core_args = Vec::new();
            if has_value {
                core_args.push(format!("&{PREFIX}g"));
            }
            for (i, p) in f.params.iter().enumerate() {
                if copies.iter().any(|(at, _)| *at == i) {
                    core_args.push(format!("({}){PREFIX}k{i}", p.c_type));
                } else {
                    core_args.push(arg(i));
                }
            }
            let mut same = vec![format!("{PREFIX}s == 0")];
            match &f.returns {
                CRet::Void => {}
                CRet::Value { c, .. } => {
                    same.push(value_eq(*c, &format!("{PREFIX}w"), &format!("{PREFIX}g")))
                }
                CRet::Struct { index } => struct_eq(
                    &plan.structs,
                    *index,
                    &format!("{PREFIX}w"),
                    &format!("{PREFIX}g"),
                    &mut same,
                ),
            }
            for (i, bytes) in &copies {
                same.push(format!("{PREFIX}eq({}, {PREFIX}k{i}, {bytes})", arg(*i)));
            }
            let _ = writeln!(
                out,
                "    {PREFIX}t0 = {PREFIX}now();\n    {}{orig};\n    {PREFIX}t1 = {PREFIX}now();\n    {PREFIX}s = {}({});\n    {PREFIX}t2 = {PREFIX}now();\n    {PREFIX}judge({index}, {PREFIX}s, {}, {PREFIX}t1 - {PREFIX}t0, {PREFIX}t2 - {PREFIX}t1);",
                if has_value {
                    format!("{PREFIX}w = ")
                } else {
                    String::new()
                },
                export_name(index),
                core_args.join(", "),
                same.join("\n        && "),
            );
            for (i, _) in &copies {
                let _ = writeln!(out, "    {PREFIX}drop({PREFIX}k{i}, {});", arg(*i));
            }
            if has_value {
                let _ = writeln!(out, "    return {PREFIX}w;");
            }
            out.push_str("}\n");
        }
    }
    out
}

/// The linked copy's sources: each file holding a chosen function with
/// the edits above. `sources` holds every `.c` and `.h` file of `src`.
pub fn linked_sources(
    plan: &CPlan,
    facts: &CFacts,
    sources: &BTreeMap<String, String>,
    mode: Mode,
) -> Result<BTreeMap<String, String>, String> {
    for (file, text) in sources {
        if text.contains(PREFIX) {
            return Err(format!(
                "{file}에 rustport가 쓰는 이름({PREFIX}...)이 이미 있습니다"
            ));
        }
    }
    let by_id: BTreeMap<&str, &CFunction> =
        facts.functions.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut edits: BTreeMap<&str, Vec<Edit>> = BTreeMap::new();
    let mut tails: BTreeMap<&str, String> = BTreeMap::new();
    for (index, f) in plan.functions.iter().enumerate() {
        let found = by_id
            .get(f.id.as_str())
            .ok_or_else(|| format!("함수의 정의를 찾지 못했습니다: {}", f.id))?;
        let (Some((start, _)), Some(name_at)) = (found.span, found.name_at) else {
            return Err(format!(
                "{}: 매크로가 쓴 정의는 연결 코드가 고칠 수 없습니다",
                f.id
            ));
        };
        if found.file != f.file || found.storage.as_deref().is_some_and(|s| s != "static") {
            return Err(format!("{}: 연결 코드가 고칠 수 없는 정의입니다", f.id));
        }
        let list = edits.entry(f.file.as_str()).or_default();
        let prototype = format!(
            "{}{};\n{}",
            if f.is_static { "static " } else { "" },
            declarator(f, &f.name, false),
            if f.is_static { "" } else { "static " }
        );
        list.push(Edit {
            at: start,
            end: start,
            text: prototype,
        });
        list.push(Edit {
            at: name_at,
            end: name_at + f.name.len(),
            text: original_name(&f.name),
        });
        let tail = tails.entry(f.file.as_str()).or_default();
        tail.push_str(&stub(plan, index, mode));
    }
    let mut out = BTreeMap::new();
    for (file, list) in edits {
        let text = sources
            .get(file)
            .ok_or_else(|| format!("소스 파일이 없습니다: {file}"))?;
        let mut new =
            apply(text, list).ok_or_else(|| format!("{file}: 연결 코드의 편집이 겹칩니다"))?;
        if !new.ends_with('\n') {
            new.push('\n');
        }
        new.push_str(&declarations(plan, file));
        new.push_str(&tails[file]);
        out.insert(file.to_string(), new);
    }
    Ok(out)
}

/// What the new definitions in `file` use: the bind library's exports,
/// the runtime's functions and the layout asserts of their structs.
fn declarations(plan: &CPlan, file: &str) -> String {
    let mut out = format!(
        "\n/* rustport: linking code (docs/partial.md \"C\"); do not edit. */\nvoid {PREFIX}back(int fn, int status);\nvoid {PREFIX}judge(int fn, int status, int same, unsigned long long orig_ns, unsigned long long core_ns);\nunsigned long long {PREFIX}now(void);\nvoid *{PREFIX}copy(const void *p, __SIZE_TYPE__ bytes);\nvoid {PREFIX}drop(void *copy, const void *p);\nint {PREFIX}eq(const void *a, const void *b, __SIZE_TYPE__ bytes);\n"
    );
    let mut asserted = std::collections::BTreeSet::new();
    for (index, f) in plan.functions.iter().enumerate() {
        if f.file != file {
            continue;
        }
        let types: Vec<String> = f.params.iter().map(|p| p.c_type.clone()).collect();
        let mut with_out = Vec::new();
        if !matches!(f.returns, CRet::Void) {
            with_out.push(format!("{} *", f.c_returns));
        }
        with_out.extend(types.iter().cloned());
        let list = |v: &[String]| {
            if v.is_empty() {
                "void".to_string()
            } else {
                v.join(", ")
            }
        };
        let _ = writeln!(out, "int {}({});", export_name(index), list(&with_out));
        let _ = writeln!(out, "int {}({});", check_name(index), list(&types));
        let mut used = Vec::new();
        for p in &f.params {
            if let CPass::Struct { index } | CPass::StructRef { index } = &p.pass {
                used.push(*index);
            }
        }
        if let CRet::Struct { index } = &f.returns {
            used.push(*index);
        }
        for s in used {
            if asserted.insert(s) {
                layout_asserts(&plan.structs, s, &mut out);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(at: usize, end: usize, text: &str) -> Edit {
        Edit {
            at,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn edits_apply_in_one_pass_and_refuse_overlaps() {
        let text = "int f(int a) { return a; }\n";
        let out = apply(text, vec![edit(4, 5, "g"), edit(0, 0, "static ")]);
        assert_eq!(out.as_deref(), Some("static int g(int a) { return a; }\n"));
        assert_eq!(apply(text, vec![edit(0, 6, "x"), edit(4, 5, "g")]), None);
    }

    /// n edits in one file of n definitions take linear time: 4000 within
    /// three times 2000 plus a second (replacing in place from the end
    /// moved the rest of the file per edit).
    #[test]
    fn edits_of_2000_definitions_in_one_file_apply_in_time() {
        let run = |n: usize| {
            let def = "size_t f(const unsigned char *s, size_t n) { return n; }\n";
            let text = def.repeat(n);
            let edits: Vec<Edit> = (0..n)
                .flat_map(|i| {
                    let at = i * def.len();
                    [
                        edit(at, at, "static size_t f(const unsigned char *, size_t);\n"),
                        edit(at + 7, at + 8, "__rustport_orig_f"),
                    ]
                })
                .collect();
            let start = std::time::Instant::now();
            let out = apply(&text, edits).unwrap();
            assert!(out.len() > text.len());
            start.elapsed()
        };
        run(50);
        let small = run(2000).min(run(2000));
        let large = run(4000).min(run(4000));
        assert!(
            large < small * 3 + std::time::Duration::from_secs(1),
            "2000: {small:?}, 4000: {large:?}"
        );
    }
}
