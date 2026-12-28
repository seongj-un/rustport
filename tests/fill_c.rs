//! Filling a C skeleton (stage 3B) without a model: the prompts on the
//! wordstat sample and the C rules of the answer check. Needs clang
//! (`clang-18` or `clang`), as `tests/frontend_c.rs` does; c2rust is not
//! needed (the machine translation is put in by hand where a test needs
//! one).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use rustport::fill::accept::{Answer, Ask, read};
use rustport::fill::prompt;
use rustport::frontend_c::extract_c;
use rustport::skeleton::{self, Filled, Skeleton};

fn wordstat() -> (Skeleton, BTreeMap<String, String>) {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples/c/wordstat/src");
    let program = extract_c(&src, None).unwrap();
    let skeleton = skeleton::generate(&program, "wordstat");
    assert!(skeleton.is_c());
    let mut sources = BTreeMap::new();
    for name in ["main.c", "strbuf.c", "table.c", "strbuf.h", "table.h"] {
        sources.insert(
            name.to_string(),
            std::fs::read_to_string(src.join(name)).unwrap(),
        );
    }
    (skeleton, sources)
}

/// The answer to one slot: its own signature when the skeleton has one,
/// else `signature`, with `body`.
fn answer(s: &Skeleton, id: &str, signature: &str, body: &str) -> Answer {
    let slot = s.slots.iter().find(|slot| slot.id == id).unwrap();
    let signature = slot.signature.as_deref().unwrap_or(signature);
    let module = id.split("::").next().unwrap();
    let wanted: BTreeSet<String> = [id.to_string()].into();
    read(
        &Ask {
            skeleton: s,
            default_module: Some(module),
            wanted: &wanted,
            require_all: true,
        },
        &format!("```rust\n{signature} {{\n    {body}\n}}\n```\n"),
    )
}

fn messages(answer: &Answer) -> String {
    answer
        .problems
        .iter()
        .map(|p| p.message.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn c_prompts_hold_the_rules_the_runtime_and_the_source() {
    let (s, sources) = wordstat();
    let system = prompt::system(&s);
    assert_eq!(system, prompt::SYSTEM_C);
    // #28's decisions, and the machine translation as a reference only.
    for needle in [
        "b as i8 as i32",
        "stop at the first NUL",
        "never closed is \\\nstill written out at exit",
        "a reference only. Never copy it",
        "c::rt_fopen_write",
        "No std::fs",
        "no unsafe",
    ] {
        let needle = needle.replace("\\\n", "");
        assert!(system.contains(&needle), "{needle}");
    }
    // Fixed rules only (decision 9): no path, no source.
    assert!(!system.contains("/home/") && !system.contains("sb_append"));
    const HEADER: &str = "c2rust's machine translation of these functions";
    let slots: Vec<_> = s.module_slots("strbuf");
    // c2rust is on the server, not on the CI runner.
    let mut without = s.clone();
    without.references.clear();
    let text = prompt::fill(
        &without,
        &Filled::default(),
        "strbuf",
        &sources,
        &slots,
        &[],
    );
    // The runtime's signatures, the crate outline and the C source.
    assert!(text.contains("pub fn printf("), "{text}");
    assert!(text.contains("pub fn rt_fopen_write("));
    assert!(text.contains("// ===== src/strbuf.rs (from strbuf.c) ====="));
    assert!(text.contains("```c\n"));
    assert!(text.contains("void sb_append(struct strbuf *sb, const char *s, size_t n)"));
    // The module's header, with the struct's fields.
    assert!(text.contains("C `strbuf.h`:\n\n```c\n"));
    assert!(!text.contains("C `table.h`"));
    // The type the rules leave to the model is asked for by name.
    assert!(text.contains("- type `Strbuf` (C `struct strbuf`): define it in this answer"));
    assert!(!text.contains(HEADER));
    if let Some(code) = s.references.get("strbuf::sb_append") {
        // c2rust ran: its translation is in the prompt as given.
        let text = prompt::fill(&s, &Filled::default(), "strbuf", &sources, &slots, &[]);
        assert!(text.contains(HEADER));
        assert!(text.contains(code.as_str()));
    }
    // With c2rust's translation of a function: shown, marked as such.
    let mut with = without.clone();
    with.references.insert(
        "strbuf::sb_reset".into(),
        "pub unsafe extern \"C\" fn sb_reset(mut sb: *mut strbuf) { (*sb).len = 0; }".into(),
    );
    let text = prompt::fill(&with, &Filled::default(), "strbuf", &sources, &slots, &[]);
    assert!(text.contains("for reference only: it is unsafe Rust that must not be copied"));
    assert!(text.contains("`sb_reset` (C `sb_reset`):\n\n```rust\npub unsafe extern"));
    // Only the asked functions' translations.
    let one: Vec<_> = slots
        .iter()
        .copied()
        .filter(|slot| slot.name == "sb_append")
        .collect();
    let text = prompt::fill(&with, &Filled::default(), "strbuf", &sources, &one, &[]);
    assert!(!text.contains(HEADER));
}

/// Issue #184: the runtime functions added after the first recordings are
/// described only to a program that calls the C function they are for; the
/// prompts of every other program stay as they were (`tests/replay` finds
/// its answers by them).
#[test]
fn runtime_functions_on_use_are_described_only_to_programs_that_call_them() {
    let outline = |calls: &[&str]| {
        let program = extract_c(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples/c/wordstat/src"),
            None,
        );
        let mut program = program.unwrap();
        assert!(program.library_calls.is_empty());
        program.library_calls = calls.iter().map(|c| c.to_string()).collect();
        prompt::runtime_outline_c(&skeleton::generate(&program, "wordstat"))
    };
    let shown = |text: &str, name: &str| {
        [
            "pub fn NAME(",
            "pub fn NAME<",
            "pub enum NAME<",
            "pub const NAME:",
        ]
        .iter()
        .any(|item| text.contains(&item.replace("NAME", name)))
    };
    let before = outline(&[]);
    assert!(shown(&before, "getc") && shown(&before, "strtol"));
    for (item, functions) in skeleton::RUNTIME_C_ON_USE {
        assert!(!shown(&before, item), "{item}");
        for function in *functions {
            let text = outline(&[function]);
            assert!(shown(&text, item), "{function}: {item}\n{text}");
        }
    }
    assert!(!before.contains("crate::c::stdin"), "{before}");
    let text = outline(&["getline"]);
    assert!(text.contains("getline(") && !shown(&text, "In") && !shown(&text, "scanf"));
    let text = outline(&["scanf", "sscanf"]);
    assert!(shown(&text, "In") && !shown(&text, "fscanf") && !shown(&text, "getline"));
    // Issue #219: which of the equal elements `bsearch` finds.
    let text = outline(&["bsearch"]);
    let wanted =
        "pub fn bsearch_by<T>(base: &[T], compare: impl FnMut(&T) -> i32) -> Option<usize>;";
    assert!(text.contains(wanted), "{text}");
    assert!(
        text.contains("so do not use `binary_search_by` for it."),
        "{text}"
    );
    assert!(!before.contains("bsearch") && !before.contains("binary_search"));
    // Nothing but the new items differs: without them the text is the same.
    let kept: Vec<&str> = before.lines().collect();
    let all = outline(&["sscanf"]);
    let mut rest = kept.iter();
    let mut next = rest.next();
    for line in all.lines() {
        if next == Some(&line) {
            next = rest.next();
        }
    }
    assert_eq!(next, None, "a line of the old outline is missing");
}

/// C leaves the order of a call's arguments open, and Rust's is not that of
/// gcc on x86-64: a prompt says so where the program calls `rand` or a
/// reading function of issue #184, and no other prompt changes.
#[test]
fn the_order_of_a_calls_arguments_is_told_to_programs_with_rand_or_reads() {
    let outline = |calls: &[&str]| {
        let mut program = extract_c(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples/c/wordstat/src"),
            None,
        )
        .unwrap();
        program.library_calls = calls.iter().map(|c| c.to_string()).collect();
        let text = prompt::runtime_outline_c(&skeleton::generate(&program, "wordstat"));
        let words: Vec<&str> = text.split_whitespace().filter(|w| *w != "///").collect();
        words.join(" ")
    };
    for (calls, sentence) in [
        (
            &["rand", "srand"][..],
            "gcc on x86-64 computes the last argument first, gcc on AArch64 and clang the first one, \
             as Rust does. Take the values into locals before the call",
        ),
        (
            &["scanf", "fscanf", "getline"],
            "gcc on x86-64 does the last argument first, gcc on AArch64 and clang the first one, \
             as Rust does. Do them before the call, into locals",
        ),
    ] {
        for call in calls {
            let text = outline(&[call]);
            assert_eq!(text.matches(sentence).count(), 1, "{call}: {text}");
        }
    }
    for calls in [&[][..], &["sscanf", "strtoul", "atof"]] {
        let text = outline(calls);
        assert!(!text.contains("last argument"), "{calls:?}: {text}");
    }
}

/// stdout is buffered by the runtime as glibc does, so output past it
/// (a printing macro, std::io's streams) would interleave with stderr
/// otherwise than the original; std::process and std::fs are refused as
/// in Python; `rt_fopen_write` only where the C function opens a file to
/// write.
#[test]
fn c_answers_reach_streams_processes_and_files_only_through_the_runtime() {
    let (s, _) = wordstat();
    let id = "main_c::is_word_byte";
    let streams = "표준 입출력을 런타임으로만 씁니다";
    for (body, expected) in [
        ("println!(\"{}\", c); 0", streams),
        ("print!(\"x\"); 0", streams),
        ("eprintln!(\"x\"); 0", streams),
        ("eprint!(\"x\"); 0", streams),
        ("dbg!(c); 0", streams),
        ("let _ = std::io::stdout(); 0", streams),
        ("let _ = ::std::io::stderr().lock(); 0", streams),
        ("use std::io::{Write, stdout}; let _ = stdout(); 0", streams),
        ("use std::io::*; 0", streams),
        ("use std::io::stdin as input; let _ = input(); 0", streams),
        ("use std::io as sio; 0", "std::io 모듈을 다른 이름으로"),
        (
            "use std::{io::{self as sio}}; 0",
            "std::io 모듈을 다른 이름으로",
        ),
        (
            "std::process::exit(1)",
            "C 변환에서는 std::process를 쓸 수 없습니다",
        ),
        (
            "use std::process; process::exit(1)",
            "C 변환에서는 std::process를 쓸 수 없습니다",
        ),
        (
            "let _ = std::fs::read(\"x\"); 0",
            "c::rt_fopen_write(w, wb, a, ab)",
        ),
        (
            "let _ = c::rt_fopen_write(b\"x\", b\"w\"); 0",
            "원본 C 함수가 파일을 바꾸지 않으므로",
        ),
        ("unsafe { 0 }", "unsafe를 쓸 수 없습니다"),
        ("todo!()", "todo!로 남긴 본문은 받지 않습니다"),
    ] {
        let got = answer(&s, id, "", body);
        assert!(
            messages(&got).contains(expected),
            "{body}: {}",
            messages(&got)
        );
        assert!(got.functions.is_empty(), "{body}");
    }
    for body in [
        "c::printf(b\"%d\\n\", &[Arg::Int(i64::from(c))]); let _ = c::stdout(); i32::from(c == b'a')",
        "use std::io::Write; let mut v: Vec<u8> = Vec::new(); let _ = v.write_all(b\"x\"); 0",
        "c::exit(1)",
        "let stdout = c::stdout(); c::fputs(b\"x\", &stdout); 0",
    ] {
        let got = answer(&s, id, "", body);
        assert!(got.problems.is_empty(), "{body}: {}", messages(&got));
        assert_eq!(got.functions.len(), 1, "{body}");
    }
    // write_list opens its file with fopen(path, "w").
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id == "main_c::write_list")
        .unwrap();
    assert!(slot.writes_files);
    let got = answer(
        &s,
        "main_c::write_list",
        "pub fn write_list(path: &[u8], list: &[usize], n: usize) -> i32",
        "let f = c::rt_fopen_write(path, b\"w\"); 0",
    );
    assert!(got.problems.is_empty(), "{}", messages(&got));
}

/// A function whose signature the skeleton leaves to the model: any
/// signature is taken, and later prompts show it (and the type the
/// model defines with the module's functions) to the functions that call
/// it.
#[test]
fn a_signature_the_model_writes_reaches_the_modules_that_call_it() {
    let (s, sources) = wordstat();
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id == "strbuf::sb_append")
        .unwrap();
    assert!(slot.signature.is_none(), "{:?}", slot.signature);
    let wanted: BTreeSet<String> = ["strbuf::sb_append".to_string()].into();
    let got = read(
        &Ask {
            skeleton: &s,
            default_module: Some("strbuf"),
            wanted: &wanted,
            require_all: true,
        },
        "```rust\n#[derive(Debug, Default)]\npub struct Strbuf {\n    pub data: Vec<u8>,\n}\n\npub fn sb_append(sb: &mut Strbuf, s: &[u8], n: usize) {\n    sb.data.extend_from_slice(&s[..n]);\n}\n```\n",
    );
    assert!(got.problems.is_empty(), "{}", messages(&got));
    let mut filled = Filled::default();
    got.apply(&mut filled);
    let outline = s.outline(&filled);
    assert!(
        outline.contains("pub fn sb_append(sb: &mut Strbuf, s: &[u8], n: usize) { ... }"),
        "{outline}"
    );
    assert!(outline.contains("pub struct Strbuf"), "{outline}");
    // Not written yet: named as such.
    assert!(outline.contains("sb_reset (C `sb_reset`): signature not written yet"));
    let slots = s.module_slots("table");
    let text = prompt::fill(&s, &filled, "table", &sources, &slots, &[]);
    assert!(text.contains("pub fn sb_append(sb: &mut Strbuf, s: &[u8], n: usize) { ... }"));
    assert!(text.contains("- type `Entry` (C `struct entry`)"));
    assert!(text.contains("- type `Table` (C `struct table`)"));
    // Once written, a type is not asked for again.
    let rest: Vec<_> = s
        .module_slots("strbuf")
        .into_iter()
        .filter(|slot| slot.name != "sb_append")
        .collect();
    let text = prompt::fill(&s, &filled, "strbuf", &sources, &rest, &[]);
    assert!(!text.contains("- type `Strbuf`"), "{text}");
}

/// `tests/fixtures/c/headers` as convert reads it: `types.h` has no `.c`
/// of its name and holds a struct with a pointer field.
fn headers() -> (Skeleton, BTreeMap<String, String>) {
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c/headers");
    let input = rustport::convert::read_input(&project, Some(rustport::lang::Lang::C)).unwrap();
    let skeleton = skeleton::generate(&input.program, "headers");
    (skeleton, input.sources)
}

/// A type the rules leave to the model in a header with no functions
/// (issue #35, Momus on PR #34): its module has no slot, so it is asked
/// for in a prompt of its own, which comes before the modules that include
/// the header. Every module's prompt shows the project headers it
/// includes.
#[test]
fn a_type_in_a_header_alone_is_asked_for_in_its_own_prompt() {
    let (s, sources) = headers();
    let files: Vec<&str> = sources.keys().map(String::as_str).collect();
    assert_eq!(files, ["main.c", "parse.c", "parse.h", "types.h"]);
    let order: Vec<&str> = s.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(order, ["types", "parse", "main_c"]);
    assert!(s.module_slots("types").is_empty());
    assert_eq!(
        prompt::missing_model_types(&s, &Filled::default(), "types"),
        [("struct record".to_string(), "Record".to_string())]
    );
    let text = prompt::fill(&s, &Filled::default(), "types", &sources, &[], &[]);
    assert!(
        text.contains("Write these types of src/types.rs, converted from `types.h`:\n- type `Record` (C `struct record`): define it in this answer"),
        "{text}"
    );
    assert!(text.contains("C `types.h`:\n\n```c\n"));
    assert!(text.contains("holding these types, plus any `impl` blocks"));
    // The modules that include it: their own header and every included
    // project header, once each.
    let slots = s.module_slots("parse");
    let text = prompt::fill(&s, &Filled::default(), "parse", &sources, &slots, &[]);
    for file in ["parse.c", "parse.h", "types.h"] {
        assert_eq!(text.matches(&format!("C `{file}`:\n")).count(), 1, "{file}");
    }
    // The header's `#define` value and struct fields reach the function
    // that uses them (Cassandra on issue #35: `LIMIT 480` was only a name).
    assert!(text.contains("#define MAX_RECORDS 8"), "{text}");
    assert!(text.contains("    char *name;\n    int hours;"), "{text}");
    let slots = s.module_slots("main_c");
    let text = prompt::fill(&s, &Filled::default(), "main_c", &sources, &slots, &[]);
    for file in ["main.c", "parse.h", "types.h"] {
        assert_eq!(text.matches(&format!("C `{file}`:\n")).count(), 1, "{file}");
    }
    assert!(text.contains("#define MAX_RECORDS 8"), "{text}");
    assert!(!text.contains("- type `Record`"));
    // Once the type is written, nothing is missing and later prompts show
    // it in the crate outline.
    let wanted = BTreeSet::new();
    let got = read(
        &Ask {
            skeleton: &s,
            default_module: Some("types"),
            wanted: &wanted,
            require_all: true,
        },
        "```rust\n#[derive(Debug, Clone, Default)]\npub struct Record {\n    pub name: Vec<u8>,\n    pub hours: i32,\n}\n```\n",
    );
    assert!(got.problems.is_empty(), "{}", messages(&got));
    let mut filled = Filled::default();
    got.apply(&mut filled);
    assert!(prompt::missing_model_types(&s, &filled, "types").is_empty());
    let text = prompt::fill(
        &s,
        &filled,
        "parse",
        &sources,
        &s.module_slots("parse"),
        &[],
    );
    assert!(text.contains("pub struct Record"), "{text}");
}

/// Issue #37 (Momus on PR #36): `common.h` holds only `#define`s and a
/// prototype, so the frontend makes no module of it; `calc.c` includes it
/// directly and `main.c` only through `calc.h`. Both prompts still show
/// it, with its values, once.
#[test]
fn a_header_of_defines_and_prototypes_reaches_every_includer() {
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c/defines");
    let input = rustport::convert::read_input(&project, Some(rustport::lang::Lang::C)).unwrap();
    let s = skeleton::generate(&input.program, "defines");
    let sources = input.sources;
    // `common.h` is no module, and convert reads it for the prompts.
    let files: Vec<&str> = sources.keys().map(String::as_str).collect();
    assert_eq!(files, ["calc.c", "calc.h", "common.h", "main.c"]);
    let order: Vec<&str> = s.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(order, ["calc", "main_c"]);
    for (module, files) in [
        ("calc", ["calc.c", "calc.h", "common.h"]),
        ("main_c", ["main.c", "calc.h", "common.h"]),
    ] {
        let slots = s.module_slots(module);
        assert!(!slots.is_empty(), "{module}");
        let text = prompt::fill(&s, &Filled::default(), module, &sources, &slots, &[]);
        for file in files {
            assert_eq!(
                text.matches(&format!("C `{file}`:\n")).count(),
                1,
                "{module} {file}: {text}"
            );
        }
        assert!(
            text.contains("#define OVERTIME_MIN 480"),
            "{module}: {text}"
        );
        assert!(text.contains("#define LABEL \"over\""), "{module}: {text}");
        // The compile fix prompt shows the same sources.
        let errors = [(
            "error[E0425]: cannot find value `OVERTIME_MIN`".to_string(),
            Vec::new(),
        )];
        let fixed = prompt::compile_fix(
            &s,
            &Filled::default(),
            module,
            "pub fn f() {}\n",
            &sources,
            &errors,
            &[],
        );
        for file in files {
            assert_eq!(
                fixed.matches(&format!("C `{file}`:\n")).count(),
                1,
                "{module} {file}: {fixed}"
            );
        }
    }
}
