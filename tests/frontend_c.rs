//! The C frontend on the wordstat sample and two fixtures, and the C
//! skeleton rules on what it reads. Needs clang (`clang-18` or `clang`);
//! c2rust is used when it is installed (`docs/convert-c.md`).

use std::fs;
use std::path::{Path, PathBuf};

use rustport::frontend_c::extract_c;
use rustport::ir::{Function, Item, Module, Program, STD_FUNCTION_OUTSIDE_V1, Type};
use rustport::skeleton;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn module<'a>(program: &'a Program, file: &str) -> &'a Module {
    program
        .module(file)
        .unwrap_or_else(|| panic!("no module {file}"))
}

fn function<'a>(program: &'a Program, file: &str, name: &str) -> &'a Function {
    module(program, file)
        .items
        .iter()
        .find_map(|i| match i {
            Item::Function(f) if f.name == name => Some(f),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no function {name} in {file}"))
}

/// Issue #37: every project file a module's files include, directly or
/// through another header, in the order first reached and without the
/// module's own files, whether or not it declares anything the frontend
/// makes an item of (`common.h`: `#define`s and a prototype).
#[test]
fn a_module_lists_every_project_file_it_includes() {
    let program = extract_c(&repo().join("tests/fixtures/c/defines/src"), None).unwrap();
    let files: Vec<&str> = program.modules.iter().map(|m| m.file.as_str()).collect();
    assert_eq!(files, ["calc.c", "main.c"]);
    assert_eq!(module(&program, "calc.c").includes, ["common.h"]);
    assert_eq!(module(&program, "main.c").includes, ["calc.h", "common.h"]);
    assert!(
        program.notes.iter().all(|n| !n.contains("include하는")),
        "{:?}",
        program.notes
    );
    // wordstat: what each module's prompt showed before (direct includes).
    let program = extract_c(&repo().join("samples/c/wordstat/src"), None).unwrap();
    assert_eq!(module(&program, "main.c").includes, ["strbuf.h", "table.h"]);
    assert_eq!(module(&program, "table.c").includes, ["strbuf.h"]);
    assert!(module(&program, "strbuf.c").includes.is_empty());
}

fn byte(name: &str) -> Type {
    Type::CInt {
        bits: 8,
        signed: false,
        name: name.into(),
    }
}

fn pointer(target: Type, const_target: bool) -> Type {
    Type::CPointer {
        target: Box::new(target),
        const_target,
    }
}

fn wordstat() -> Program {
    let build: Vec<String> = [
        "cc",
        "-std=c11",
        "-O2",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-o",
        "{bin}",
        "{src}/main.c",
        "{src}/table.c",
        "{src}/strbuf.c",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    extract_c(&repo().join("samples/c/wordstat/src"), Some(&build)).unwrap()
}

#[test]
fn wordstat_reads_into_modules_structs_and_functions() {
    let program = wordstat();
    assert_eq!(program.lang, "c");
    assert!(
        program.frontend.starts_with("clang "),
        "{}",
        program.frontend
    );
    let files: Vec<&str> = program.modules.iter().map(|m| m.file.as_str()).collect();
    assert_eq!(files, ["main.c", "strbuf.c", "table.c"]);
    assert_eq!(program.entry.as_deref(), Some("main.c"));
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    assert!(
        program.notes.iter().any(|n| n.contains("qsort")),
        "{:?}",
        program.notes
    );

    // Header declarations go to the .c file of the same name, once.
    let strbuf = module(&program, "strbuf.c");
    let Some(Item::Interface(sb)) = strbuf.items.iter().find(|i| i.name() == "strbuf") else {
        panic!("{:?}", strbuf.items)
    };
    let fields: Vec<(&str, &Type)> = sb.fields.iter().map(|f| (f.name.as_str(), &f.ty)).collect();
    assert_eq!(fields[0], ("data", &pointer(byte("char"), false)));
    assert!(
        matches!(fields[1].1, Type::CInt { bits: 64, signed: false, name } if name == "size_t")
    );
    let table = module(&program, "table.c");
    let Some(Item::Interface(entry)) = table.items.iter().find(|i| i.name() == "entry") else {
        panic!("{:?}", table.items)
    };
    assert_eq!(
        entry.fields.last().map(|f| &f.ty),
        Some(&Type::CArray {
            element: Box::new(byte("char")),
            len: None
        })
    );
    assert!(matches!(&entry.fields[0].ty, Type::CPointer { target, .. }
        if matches!(target.as_ref(), Type::Named { name, file, .. } if name == "entry" && file == "table.c")));

    // Functions: definitions only, with C types and storage.
    let take = function(&program, "main.c", "take_value");
    assert!(!take.exported);
    let types: Vec<&Type> = take.params.iter().map(|p| &p.ty).collect();
    assert_eq!(types[0], &pointer(byte("char"), true));
    assert_eq!(types[4], &pointer(pointer(byte("char"), false), false));
    assert_eq!(
        types[6],
        &pointer(pointer(byte("char"), true), false),
        "const char **val"
    );
    let hash = function(&program, "table.c", "hash");
    assert!(
        matches!(&hash.returns, Type::CInt { bits: 32, signed: false, name } if name == "uint32_t")
    );
    assert!(function(&program, "strbuf.c", "sb_append").exported);
    assert!(
        function(&program, "main.c", "write_list")
            .snippet
            .source
            .starts_with("static int write_list(")
    );
    let usage = module(&program, "main.c")
        .items
        .iter()
        .find_map(|i| match i {
            Item::Const(c) if c.name == "usage_text" => Some(c),
            _ => None,
        })
        .unwrap();
    assert!(!usage.mutated);
    assert!(
        usage
            .literal
            .as_ref()
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.starts_with("usage: wordstat") && s.ends_with("standard input.\n"))
    );
    // Macros other than include guards, and the project headers a file
    // includes, with what they declare.
    assert!(
        strbuf
            .macros
            .iter()
            .any(|m| m.source.starts_with("#define STRBUF_INIT"))
    );
    assert!(!strbuf.macros.iter().any(|m| m.source.contains("STRBUF_H")));
    let imports: Vec<&str> = module(&program, "main.c")
        .imports
        .iter()
        .filter_map(|i| i.file.as_deref())
        .collect();
    assert_eq!(imports, ["strbuf.c", "table.c"]);

    // c2rust's translation, when c2rust is there, per function and for
    // `main` (`main_0` in its output).
    if program.frontend.contains("c2rust 0") {
        let t = function(&program, "main.c", "is_word_byte")
            .machine_translation
            .as_deref()
            .unwrap();
        assert!(t.contains("fn is_word_byte"), "{t}");
        let m = function(&program, "main.c", "main")
            .machine_translation
            .as_deref()
            .unwrap();
        assert!(m.contains("fn main_0"), "{m}");
    } else {
        assert!(
            program.notes.iter().any(|n| n.contains("c2rust")),
            "{:?}",
            program.notes
        );
    }
}

#[test]
fn constructs_outside_v1_are_listed() {
    let program = extract_c(&repo().join("tests/fixtures/c/outside/src"), None).unwrap();
    let constructs: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.construct.as_str())
        .collect();
    for want in [
        "bitfield",
        "union",
        "function pointer table",
        "variadic function definition",
        "inline assembly",
        "signals",
        "header outside the C standard library (<unistd.h>)",
        "file operation outside the v1 range (fopen mode r+)",
        "file operation outside the v1 range (fopen with a mode that is not a literal)",
        "file operation outside the v1 range (remove)",
        "file operation outside the v1 range (rename)",
    ] {
        assert!(constructs.contains(&want), "{want}: {constructs:?}");
    }
    let remove = program
        .unsupported
        .iter()
        .find(|u| u.construct.ends_with("(remove)"))
        .unwrap();
    assert_eq!(
        (remove.file.as_str(), remove.excerpt.as_str()),
        ("main.c", "remove(\"x\");")
    );
    assert_eq!(remove.line, 42);
}

#[test]
fn shapes_skeleton_follows_the_c_rules() {
    let program = extract_c(&repo().join("tests/fixtures/c/shapes/src"), None).unwrap();
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let shapes = module(&program, "shapes.c");
    let names: Vec<&str> = shapes.items.iter().map(|i| i.name()).collect();
    for want in [
        "point", "rect", "color", "ulong", "SIDES", "moves", "area", "move", "sum",
    ] {
        assert!(names.contains(&want), "{want}: {names:?}");
    }
    let Some(Item::Enum(color)) = shapes.items.iter().find(|i| i.name() == "color") else {
        panic!()
    };
    let values: Vec<i64> = color
        .members
        .iter()
        .map(|m| m.value.as_ref().unwrap().as_i64().unwrap())
        .collect();
    assert_eq!(values, [0, 5, 6]);

    let skeleton = skeleton::generate(&program, "shapes");
    let files = skeleton.render_alone().files;
    let shapes_rs = &files["src/shapes.rs"];
    for want in [
        "#[derive(Debug, Clone, Copy, Default, PartialEq)]\npub struct Point {\n    pub x: i32,\n    pub y: i32,\n}",
        "pub struct Rect {\n    pub a: Point,\n    pub b: Point,\n}",
        "#[repr(i32)]\npub enum Color {",
        "    Green = 5,",
        "pub type Ulong = u64;",
        "pub const SIDES: i32 = 4;",
        "pub fn area(mut r: &Rect) -> i64 {\n    todo!()\n}",
        "pub fn r#move(mut p: &mut Point, mut dx: i32) {",
        "pub fn sum(mut v: &[i32], mut n: usize) -> i32 {",
        // A changed global is the model's (shared state).
        "pub fn MOVES() {",
        // Issue #28: `int *a, int n` changes the elements.
        "pub fn reverse(mut a: &mut [i32], mut n: i32) {",
        // `'\xe9'` (clang: -23) is the byte 0xE9.
        "const MARK: u8 = 233;",
    ] {
        assert!(shapes_rs.contains(want), "{want}\n---\n{shapes_rs}");
    }
    // A `const int *` indexed with no length: the model sets it.
    let peek = skeleton.slots.iter().find(|s| s.name == "peek").unwrap();
    assert!(peek.signature.is_none(), "{peek:?}");
    assert!(
        peek.unmapped
            .as_deref()
            .is_some_and(|u| u.contains("길이 매개변수")),
        "{peek:?}"
    );
    // `char *` may be a buffer the function writes or a string it owns:
    // the model sets the signature, and the report says why.
    assert!(
        shapes_rs.contains(
            "/// Placeholder: the model writes this function and its signature.\npub fn upper() {"
        ),
        "{shapes_rs}"
    );
    let upper = skeleton.slots.iter().find(|s| s.name == "upper").unwrap();
    assert!(upper.signature.is_none(), "{upper:?}");
    assert!(
        upper
            .unmapped
            .as_deref()
            .is_some_and(|u| u.contains("char *")),
        "{upper:?}"
    );
    let main_rs = &files["src/main.rs"];
    assert!(
        main_rs.contains("mod c;\nmod main_c;\nmod shapes;\n"),
        "{main_rs}"
    );
    assert!(
        main_rs.contains("let status = main_c::main();\n    c::exit(status);"),
        "{main_rs}"
    );
    assert!(files["src/main_c.rs"].contains("pub fn main() -> i32 {"));
    assert!(files["src/main_c.rs"].contains("use crate::shapes::{"));
    assert!(files.contains_key("src/c.rs") && !files.contains_key("src/thrown.rs"));
}

/// What `unsupported` lists of a project of one file, as (line, what the
/// parentheses name), without the marks of headers.
fn outside_calls(source: &str) -> (Program, Vec<(u32, String)>) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.c"), source).unwrap();
    let program = extract_c(dir.path(), None).unwrap();
    let calls = program
        .unsupported
        .iter()
        .filter_map(|u| {
            let rest = u.construct.strip_prefix(STD_FUNCTION_OUTSIDE_V1)?;
            let name = rest.trim().strip_prefix('(')?.strip_suffix(')')?;
            Some((u.line, name.to_string()))
        })
        .collect();
    (program, calls)
}

/// Issue #184: the `scanf` formats the runtime reads as glibc does are in
/// the v1 range; each of the others is listed with what it cannot read,
/// so no program gets to the model with one.
#[test]
fn scanf_formats_the_runtime_lacks_are_outside_v1() {
    // (arguments of one sscanf, what is listed)
    let formats: &[(&str, Option<&str>)] = &[
        (r#""%d %i %u %x %X %o", &i, &i, &u, &u, &u, &u"#, None),
        (
            r#""%hhd %hd %ld %lld %zu %jd %td", p, p, p, p, p, p, p"#,
            None,
        ),
        (r#""%f %lf %e %lg %a", p, p, p, p, p"#, None),
        (
            r#""%c %5c %s %15s %[^:]:%*s %n%%", s, s, s, s, s, &i"#,
            None,
        ),
        (r#""%[]a-z] %3[^]x]", s, s"#, None),
        (r#"("%d"), &i"#, None),
        (r#""%d" "%d", &i, &i"#, None),
        (r#""%*d""#, None),
        (r#""%p", p"#, Some("sscanf with %p")),
        (r#""%d %ms", &i, p"#, Some("sscanf with %ms")),
        (r#""%Lf", p"#, Some("sscanf with %Lf")),
        (r#""%hf", p"#, Some("sscanf with %hf")),
        (r#""%ls", p"#, Some("sscanf with %ls")),
        (r#""%l[a]", p"#, Some("sscanf with %l[")),
        (r#""%C", p"#, Some("sscanf with %C")),
        (r#""%as", p"#, Some("sscanf with %as")),
        (r#""%b", p"#, Some("sscanf with %b")),
        (r#""%1$d", &i"#, Some("sscanf with %1$d")),
        (r#""%'d", &i"#, Some("sscanf with %'d")),
        (r#""%[abc", s"#, Some("sscanf with %[")),
        (r#""%[]", s"#, Some("sscanf with %[")),
        (r#""50%", s"#, Some("sscanf with %")),
        (
            r#""\u00b0%d", &i"#,
            Some("sscanf with a character outside ASCII in its format"),
        ),
        ("s, &i", Some("sscanf with a format that is not a literal")),
        (
            r#"i ? "%d" : "%x", &i"#,
            Some("sscanf with a format that is not a literal"),
        ),
    ];
    let mut source = String::from("#include <stdio.h>\n");
    for (k, (arguments, _)) in formats.iter().enumerate() {
        source += &format!(
            "void f{k}(char *s, int i, unsigned u, void *p) {{ (void)s; (void)i; (void)u; (void)p; sscanf(s, {arguments}); }}\n"
        );
    }
    let (program, calls) = outside_calls(&source);
    let wanted: Vec<(u32, String)> = (2..)
        .zip(formats)
        .filter_map(|(line, (_, why))| Some((line, (*why)?.to_string())))
        .collect();
    assert_eq!(calls, wanted);
    assert_eq!(program.library_calls, ["sscanf"]);
    let no_width = |p: &Program| {
        p.notes
            .iter()
            .filter(|n| n.contains("폭이 없습니다"))
            .count()
    };
    assert_eq!(no_width(&program), 1, "{:?}", program.notes);

    // `scanf` has its format first, `fscanf` second; with a width there is
    // no note.
    let (program, calls) = outside_calls(
        "#include <stdio.h>\nint main(void)\n{\n    char s[8];\n    scanf(\"%7s\", s);\n    fscanf(stdin, \"%*s%7[a-z]\", s);\n    fscanf(stdin, \"%p\", (void **)s);\n    return 0;\n}\n",
    );
    assert_eq!(calls, [(7, "fscanf with %p".to_string())]);
    assert_eq!(program.library_calls, ["fscanf", "scanf"]);
    assert_eq!(no_width(&program), 0, "{:?}", program.notes);
}

/// Issue #184: `rand` gives glibc's numbers for a seed the program knows.
/// Where the seed may change from run to run the call that gives it is
/// listed: `time` always, `getpid` and its kin only in a program that calls
/// `srand`. A project's own `srand` is no such program.
#[test]
fn a_seed_that_changes_from_run_to_run_is_outside_v1() {
    const LIBRARY: &str = "#include <stdlib.h>\n#include <time.h>\n";
    let named = |head: &str, body: &str| {
        let (program, calls) = outside_calls(&format!(
            "#include <stdio.h>\n#include <unistd.h>\n{head}int main(void)\n{{\n    {body}\n    return 0;\n}}\n"
        ));
        let names: Vec<String> = calls.into_iter().map(|(_, name)| name).collect();
        (program.library_calls, names)
    };
    let none: [&str; 0] = [];
    let (calls, outside) = named(LIBRARY, "srand(42); printf(\"%d\", rand());");
    assert_eq!(
        (calls, outside),
        (vec!["rand".into(), "srand".into()], vec![])
    );
    let (calls, outside) = named(LIBRARY, "printf(\"%d\", rand());");
    assert_eq!((calls, outside), (vec!["rand".into()], vec![]));
    let (_, outside) = named(LIBRARY, "srand((unsigned)time(NULL) ^ (unsigned)getpid());");
    assert_eq!(outside, ["time", "getpid"]);
    let (_, outside) = named(LIBRARY, "printf(\"%d %d\", rand(), (int)getpid());");
    assert_eq!(outside, none);
    let (calls, outside) = named(
        "static void srand(unsigned s) { (void)s; }\n",
        "srand((unsigned)getpid());",
    );
    assert_eq!((calls.len(), outside.len()), (0, 0));
}

/// Issue #28: array parameters, a header's static function, a C type
/// named `arg`, a project function named like a standard one (`clock`), and
/// a file name clang could take for a response file.
#[test]
fn review28_shapes_follow_the_c_rules() {
    let program = extract_c(&repo().join("tests/fixtures/c/review28/src"), None).unwrap();
    // `clock` is the project's; `rand` and `srand` are in the runtime
    // since issue #184.
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    assert_eq!(program.library_calls, ["rand", "srand"]);

    // The header's static function: one item, in the header's module.
    let clamps: Vec<&Function> = program
        .modules
        .iter()
        .flat_map(|m| m.items.iter())
        .filter_map(|i| match i {
            Item::Function(f) if f.name == "clamp" => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(clamps.len(), 1);
    assert_eq!(clamps[0].decorators, ["static"]);
    assert!(!clamps[0].exported);

    let indexed: Vec<(&str, bool)> = ["fill", "first", "total", "put"]
        .iter()
        .map(|name| {
            let f = function(&program, "util.c", name);
            (*name, f.params[0].indexed)
        })
        .collect();
    assert_eq!(
        indexed,
        [
            ("fill", true),
            ("first", true),
            ("total", true),
            ("put", false)
        ]
    );
    // `count--` on an `int` is not array use.
    assert!(!function(&program, "util.c", "total").params[1].indexed);
    // Momus on #28: passed on as an array (to a slice parameter, also one
    // call further, to memset, into a local pointer), or one value
    // (`*p`, `p->`, passed where one value is taken) even before a length.
    let shapes: Vec<(&str, bool, bool)> = [
        "clear_row",
        "clear_two",
        "reset",
        "walk",
        "add",
        "resize",
        "store",
        "put",
    ]
    .iter()
    .map(|name| {
        let p = &function(&program, "util.c", name).params[0];
        (*name, p.indexed, p.deref_only)
    })
    .collect();
    assert_eq!(
        shapes,
        [
            ("clear_row", true, false),
            ("clear_two", true, false),
            ("reset", true, false),
            ("walk", true, false),
            ("add", false, true),
            ("resize", false, true),
            ("store", false, true),
            ("put", false, true),
        ]
    );
    // `fill`'s `a` is indexed and assigned through `a[i]`: never one value.
    assert!(!function(&program, "util.c", "fill").params[0].deref_only);

    let skeleton = skeleton::generate(&program, "review28");
    let files = skeleton.render_alone().files;
    let util_rs = &files["src/util.rs"];
    for want in [
        // The length keeps its C type.
        "pub fn fill(mut a: &mut [i32], mut n: i32) {",
        "pub fn total(mut p: &mut [i32], mut count: i32) -> i32 {",
        "pub fn put(mut out: &mut i32, mut v: i32) {",
        "pub(crate) fn clamp(mut v: i32, mut lo: i32, mut hi: i32) -> i32 {",
        "pub struct Arg2 {",
        "pub fn clock() -> i64 {",
        // One value before a length name.
        "pub fn add(mut total: &mut i32, mut n: i32) {",
        "pub fn resize(mut r: &mut Rect, mut size: i32) {",
        "pub fn store(mut slot: &mut i32, mut n: i32) {",
    ] {
        assert!(util_rs.contains(want), "{want}\n---\n{util_rs}");
    }
    for name in ["clear_row", "clear_two", "reset", "walk"] {
        let slot = skeleton.slots.iter().find(|s| s.name == name).unwrap();
        assert!(
            slot.signature.is_none()
                && slot
                    .unmapped
                    .as_deref()
                    .is_some_and(|u| u.contains("배열을 받는 함수에 넘김")),
            "{slot:?}"
        );
    }
    assert!(!util_rs.contains("pub struct Arg {"), "{util_rs}");
    let first = skeleton.slots.iter().find(|s| s.name == "first").unwrap();
    assert!(first.signature.is_none(), "{first:?}");
    assert!(
        first
            .unmapped
            .as_deref()
            .is_some_and(|u| u.contains("길이 매개변수")),
        "{first:?}"
    );
    let main_rs = files
        .iter()
        .find(|(name, body)| name.ends_with(".rs") && body.contains("pub fn main() -> i32 {"))
        .map(|(_, body)| body)
        .unwrap();
    assert!(main_rs.contains("clamp"), "{main_rs}");
    // `-flags.c` was read as a file (bare, clang takes it for an option).
    assert!(
        program
            .modules
            .iter()
            .any(|m| m.file == "-flags.c" && m.items.iter().any(|i| i.name() == "twice")),
        "{:?}",
        program.modules.iter().map(|m| &m.file).collect::<Vec<_>>()
    );
}

/// Issue #35 (Momus on PR #34): a pointer parameter the body compares with
/// NULL (`s == NULL`, `0 != s`, `!s`, `if (s)`, `out != (void *)0`) may be
/// absent, so the model writes the signature (`Option`); one the body
/// never checks keeps the rules' reference.
#[test]
fn pointers_compared_with_null_leave_the_signature_to_the_model() {
    let program = extract_c(&repo().join("tests/fixtures/c/nullcheck/src"), None).unwrap();
    let names = [
        "len_or_zero",
        "starts",
        "blank",
        "show",
        "put",
        "plain",
        "walk",
        "pick",
    ];
    let checked: Vec<(&str, bool)> = names
        .iter()
        .map(|name| {
            (
                *name,
                function(&program, "main.c", name).params[0].null_checked,
            )
        })
        .collect();
    assert_eq!(
        checked,
        [
            ("len_or_zero", true),
            ("starts", true),
            ("blank", true),
            ("show", true),
            ("put", true),
            ("plain", false),
            ("walk", true),
            ("pick", true)
        ]
    );
    // `pick`'s `b` is only returned.
    assert!(!function(&program, "main.c", "pick").params[1].null_checked);
    // An integer compared with 0 is no pointer.
    assert!(!function(&program, "main.c", "put").params[1].null_checked);
    let skeleton = skeleton::generate(&program, "nullcheck");
    for name in ["len_or_zero", "starts", "blank", "show", "put"] {
        let slot = skeleton.slots.iter().find(|s| s.name == name).unwrap();
        assert!(
            slot.signature.is_none()
                && slot
                    .unmapped
                    .as_deref()
                    .is_some_and(|u| u.contains("본문이 NULL과 비교하므로 없을 수 있습니다")),
            "{slot:?}"
        );
    }
    let plain = skeleton.slots.iter().find(|s| s.name == "plain").unwrap();
    assert_eq!(
        plain.signature.as_deref(),
        Some("pub fn plain(mut s: &[u8]) -> i32"),
        "{plain:?}"
    );
}

/// Issue #28: a few lines of nested macros make a syntax tree of hundreds
/// of megabytes; past the cap it is a usage error, not a failure or an
/// out-of-memory kill.
#[test]
fn a_syntax_tree_past_the_cap_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut text = String::from("#define A0 (x + x)\n");
    for i in 1..=18 {
        text.push_str(&format!("#define A{i} (A{} + A{})\n", i - 1, i - 1));
    }
    text.push_str("int f(int x) { return A18; }\nint main(void) { return f(1); }\n");
    std::fs::write(dir.path().join("main.c"), text).unwrap();
    let err = extract_c(dir.path(), None).unwrap_err();
    assert_eq!(err.kind(), rustport::error::ErrorKind::Usage);
    assert!(
        err.message().contains("구문 트리가 너무 큽니다"),
        "{}",
        err.message()
    );
}

/// Issue #163: clang reads `char` with a sign whatever the machine, with
/// a build command and without one.
#[test]
fn a_character_constant_from_0x80_up_is_negative() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("main.c"),
        "static const int LIMIT = '\\xe9';\nint main(void) { return LIMIT; }\n",
    )
    .unwrap();
    let build: Vec<String> = ["cc", "-o", "{bin}", "{src}/main.c"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    for build in [None, Some(&build[..])] {
        let program = extract_c(dir.path(), build).unwrap();
        let files = skeleton::generate(&program, "limit").render_alone().files;
        let text = &files["src/main_c.rs"];
        assert!(
            text.contains("const LIMIT: i32 = -23;"),
            "{build:?}\n{text}"
        );
    }
}

#[test]
fn build_flags_must_stay_in_src() {
    let bad: Vec<String> = ["cc", "-I/usr/include/x", "{src}/main.c"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let err = extract_c(
        Path::new(&repo().join("samples/c/wordstat/src")),
        Some(&bad),
    )
    .unwrap_err();
    assert!(err.message().contains("include 경로"), "{}", err.message());
}
