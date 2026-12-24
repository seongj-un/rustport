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

/// The program of one `main.c`.
fn program_of(source: &str) -> Program {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.c"), source).unwrap();
    extract_c(dir.path(), None).unwrap()
}

/// Issue #160: `typedef enum {...} status;` is the enum `status`, as
/// `typedef struct {...} point;` is the struct `point`; a second name is an
/// alias of it. An unnamed enum no typedef names directly makes no type,
/// and the typedef after it keeps its own.
#[test]
fn an_unnamed_enum_takes_the_name_of_its_typedef() {
    let program = program_of(
        "typedef enum { OK, BAD = 5, WORSE } status, state;
struct status { int code; };
typedef enum { ON, OFF } *lamp_list, lamp;
typedef const enum { SMALL, BIG } size;
enum unit { MM, CM };
enum { LIMIT = 3 };
typedef enum unit unit_t;
typedef enum { X, Y } pair[2];
typedef enum { ONE = 1, FIRST = 1 } twice;
status check(state s) { return s == OK ? BAD : OK; }
int code(struct status s) { return s.code; }
lamp flip(lamp l) { return l == ON ? OFF : ON; }
int big(size s) { return s == BIG; }
unit_t to_cm(unit_t u) { return u == MM ? CM : u; }
int both(twice t) { return t; }
int main(void) { return check(OK) == BAD ? LIMIT : 0; }
",
    );
    let enums: Vec<(&str, Vec<i64>)> = module(&program, "main.c")
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Enum(e) => {
                let value = |m: &rustport::ir::EnumMember| m.value.as_ref().unwrap().as_i64();
                Some((
                    e.name.as_str(),
                    e.members.iter().map(|m| value(m).unwrap()).collect(),
                ))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        enums,
        [
            ("status", vec![0, 5, 6]),
            ("lamp", vec![0, 1]),
            ("size", vec![0, 1]),
            ("unit", vec![0, 1]),
            ("twice", vec![1, 1]),
        ]
    );

    let skeleton = skeleton::generate(&program, "enums");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for want in [
        "/// C `enum status`.\n#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]\n#[repr(i32)]\npub enum Status {\n    /// C `OK`.\n    Ok = 0,\n    /// C `BAD`.\n    Bad = 5,\n    /// C `WORSE`.\n    Worse = 6,\n}",
        "pub type State = Status;",
        "pub struct StatusStruct {",
        "pub type UnitT = Unit;",
        "pub fn check(mut s: State) -> Status {",
        "pub fn code(mut s: StatusStruct) -> i32 {",
        "pub fn flip(mut l: Lamp) -> Lamp {",
        "pub fn big(mut s: Size) -> i32 {",
        "pub fn to_cm(mut u: UnitT) -> UnitT {",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
    // What stays the model's, and the function it takes with it.
    assert_eq!(
        skeleton.notes,
        [
            "main.c: twice (Rust Twice)는 모델이 정합니다: 값이 겹치거나 비어 있거나 i64를 넘는 enum",
            "main.c: lamp_list (Rust LampList)는 모델이 정합니다: 규칙으로 옮기지 못하는 타입(lamp *)",
            "main.c: pair (Rust Pair)는 모델이 정합니다: 규칙으로 옮기지 못하는 타입(unnamed enum at ./main.c:8:9[2])",
            "main.c: both의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 t(twice): 모델이 정하는 타입 Twice(C twice)를 가리킵니다",
        ]
    );
}

/// PR #174 review: an enum whose values the program combines as bits is the
/// model's: a Rust enum has no `READ | WRITE`. Any other is a Rust enum.
#[test]
fn an_enum_whose_values_are_combined_is_left_to_the_model() {
    // `@` numbers the names. Its declaration, what a function does with it,
    // and whether the values are combined.
    let perm = "typedef enum { R@ = 1, W@ = 2, X@ = 4 } perm@;";
    let mode = "enum perm@ { R@ = 1 << 0, W@ = 1 << 1 };";
    let cases = [
        (perm, "return R@ | W@;", true),
        (perm, "perm@ p = 0; p |= n; return p;", true),
        (perm, "perm@ p = n; return p & 1;", true),
        (perm, "return n & W@;", true),
        (perm, "return n & ~(X@);", true),
        (perm, "return n ^ (n ? R@ : 0);", true),
        (perm, "return (int)R@ | n;", true),
        (mode, "return R@ | W@;", true),
        (mode, "enum perm@ m = R@; return m & 1;", true),
        // Compared, counted, shifted by, or combined after a comparison.
        (perm, "perm@ p = R@; return p == R@ || p == W@;", false),
        (perm, "return (n == R@) | (n == W@);", false),
        (perm, "return W@ + 1 + (1 << R@);", false),
        (mode, "enum perm@ m = n ? R@ : W@; return m;", false),
    ];
    let mut source = String::new();
    for (i, (declared, used, _)) in cases.iter().enumerate() {
        let n = i.to_string();
        source.push_str(&format!(
            "{}\nint use{i}(int n) {{ {} }}\n",
            declared.replace('@', &n),
            used.replace('@', &n)
        ));
    }
    source.push_str("int main(void) { return use0(1); }\n");
    let skeleton = skeleton::generate(&program_of(&source), "flags");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for (i, (declared, used, combined)) in cases.iter().enumerate() {
        let shown = format!("{i}: {declared} {used}\n{:#?}\n{code}", skeleton.notes);
        let enumerated = code.contains(&format!("pub enum Perm{i} {{"));
        assert_eq!(enumerated, !combined, "{shown}");
        let note = format!(
            "main.c: perm{i} (Rust Perm{i})는 모델이 정합니다: 값을 `|`, `&`, `^`, `~`로 합쳐 쓰는 enum: Rust enum에는 합친 값이 없습니다"
        );
        assert_eq!(skeleton.notes.contains(&note), *combined, "{shown}");
    }
}

/// PR #174 review: a C type named like one of Rust's hid it: `Option` in
/// the type of a table with `NULL`, `Vec` in the arguments of `main`.
#[test]
fn a_c_type_does_not_take_a_name_rust_code_uses() {
    let cases = [
        (
            r#"typedef enum { OFF, ON } option;
static const char *LIST[] = {"a", "b", NULL};
static option flip(option o) { return o == ON ? OFF : ON; }
int main(void) { return LIST[flip(ON)] == NULL; }
"#,
            vec![
                "pub enum Option2 {",
                "pub const LIST: &[Option<&[u8]>] = &[",
                "fn flip(mut o: Option2) -> Option2 {",
            ],
        ),
        (
            r#"typedef struct { double x, y; } vec;
typedef struct { char text[8]; } string;
typedef struct { int code; } result;
typedef int box;
static result len(vec v, string s, box b) { result r = {(int)v.x + s.text[0] + b}; return r; }
int main(int argc, char **argv) { vec v = {1, 2}; string s = {"a"}; return len(v, s, argc).code + argv[0][0]; }
"#,
            vec![
                "pub struct Vec2 {",
                "pub type Box2 = i32;",
                "fn len(mut v: Vec2, mut s: String2, mut b: Box2) -> Result2 {",
                "pub fn main(mut argc: i32, mut argv: &[Vec<u8>]) -> i32 {",
            ],
        ),
    ];
    for (source, wanted) in cases {
        let source = format!("#include <stddef.h>\n{source}");
        let skeleton = skeleton::generate(&program_of(&source), "names");
        let code = &skeleton.render_alone().files["src/main_c.rs"];
        for want in wanted {
            assert!(code.contains(want), "{want}\n---\n{code}");
        }
    }
}

/// PR #174 review: a value past an `i64` took the one after the constant
/// before it (`B = 6`), and so did any that is no `int`.
#[test]
fn an_enum_value_is_the_one_c_gives_or_none() {
    let program = program_of(
        "typedef enum { A = 5, B = 0xFFFFFFFFFFFFFFFFull, C = 0x8000000000000000ull, D = 7, E } past;
typedef enum { F = 5, G = 3000000000, H, I = -1 } wide;
past last(past p) { return p == E ? A : p; }
wide next(wide w) { return w == F ? G : w; }
int main(void) { return last(A) == A && next(F) == G; }
",
    );
    let values: Vec<Vec<Option<i64>>> = module(&program, "main.c")
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Enum(e) => Some(
                e.members
                    .iter()
                    .map(|m| m.value.as_ref().and_then(|v| v.as_i64()))
                    .collect(),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(
        values,
        [
            vec![Some(5), None, None, Some(7), Some(8)],
            vec![Some(5), Some(3000000000), Some(3000000001), Some(-1)],
        ]
    );
    let skeleton = skeleton::generate(&program, "wide");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    assert!(!code.contains("pub enum Past"), "{code}");
    assert!(code.contains("#[repr(i64)]\npub enum Wide {"), "{code}");
    assert!(
        skeleton.notes.iter().any(|n| n.starts_with(
            "main.c: past (Rust Past)는 모델이 정합니다: 값이 겹치거나 비어 있거나 i64를 넘는 enum"
        )),
        "{:#?}",
        skeleton.notes
    );
}

/// Issue #160: a table of string literals the program only reads is a
/// constant whether or not it is declared `const`; one the program may
/// change is shared state, and one that is more than literals the model's,
/// each with its reason.
#[test]
fn string_tables_are_constants_unless_the_program_may_change_them() {
    const CHANGED: &str = "코드가 바꾸거나 바꿀 수 있는 포인터로 넘기는 문자열 표";
    const NO_LITERALS: &str = "문자열 리터럴과 NULL로만 된 표가 아니거나, 문자열 안에 NUL이나 UTF-8이 아닌 바이트가 있거나, 너무 큰 표";
    let two = "&[&[u8]] = &[\n    b\"a\",\n    b\"bc\",\n]";
    let rows = "&[[u8; 3]] = &[\n    *b\"a\\x00\\x00\",\n    *b\"bcd\",\n]";
    // `@` is the table's name. Its declaration, what a function does with
    // it, and the constant or why there is none.
    let plain = "static const char *@[] = {\"a\", \"bc\"};";
    let grid = "static char @[2][3] = {\"a\", \"bcd\"};";
    let cases: Vec<(&str, &str, Result<&str, &str>)> = vec![
        (plain, "", Ok(two)),
        (plain, "puts(@[1]); putchar(@[0][0]);", Ok(two)),
        (plain, "puts(*@); puts(*(@ + 1)); puts((@)[1]);", Ok(two)),
        (
            plain,
            "size_t n = sizeof @ / sizeof @[0]; putchar(n);",
            Ok(two),
        ),
        (plain, "const char *const *p = @; puts(*p);", Ok(two)),
        (plain, "read_all(@); read_all(&@[1]);", Ok(two)),
        (plain, "memcpy(out, @, sizeof @);", Ok(two)),
        (plain, "const char *s = @[0]; s = @[1]; puts(s);", Ok(two)),
        // Other variables of the same name.
        (plain, "int @ = 1; @++; putchar(@);", Ok(two)),
        (
            "static char *@[] = {\"a\", \"bc\"};",
            "puts(@[1]);",
            Ok(two),
        ),
        ("const char *@[] = {\"a\", \"bc\"};", "puts(@[1]);", Ok(two)),
        (
            "static const char *const @[] = {\"a\", \"bc\"};",
            "puts(@[1]);",
            Ok(two),
        ),
        (
            "static const char *@[2] = {[1] = \"b\" \"c\", [0] = (\"a\")};",
            "puts(@[1]);",
            Ok(two),
        ),
        // NULL, written, left out at the end and between.
        (
            "static const char *@[] = {\"a\", NULL};",
            "for (int i = 0; @[i]; i++) puts(@[i]);",
            Ok("&[Option<&[u8]>] = &[\n    Some(b\"a\"),\n    None,\n]"),
        ),
        (
            "static const char *const @[4] = {[1] = \"a\", 0};",
            "puts(@[1]);",
            Ok("&[Option<&[u8]>] = &[\n    None,\n    Some(b\"a\"),\n    None,\n    None,\n]"),
        ),
        (grid, "puts(@[0]); putchar(@[1][2]);", Ok(rows)),
        // An argument with no parameter type; the buffer has one.
        (grid, "printf(\"%s\\n\", @[0]);", Ok(rows)),
        (
            grid,
            "snprintf(out, 9, \"%s\", @[0]); fprintf(stderr, \"%s\", @[1]);",
            Ok(rows),
        ),
        (
            "static const char @[][3] = {\"a\", \"bcd\"};",
            "puts(@[0]);",
            Ok(rows),
        ),
        (
            "static const char @[2][3] = {\"\\0b\"};",
            "putchar(@[0][1]);",
            Ok("&[[u8; 3]] = &[\n    *b\"\\x00b\\x00\",\n    *b\"\\x00\\x00\\x00\",\n]"),
        ),
        (plain, "@[0] = \"z\";", Err(CHANGED)),
        (plain, "@[0]++;", Err(CHANGED)),
        (plain, "*(@ + 1) = @[0];", Err(CHANGED)),
        (
            plain,
            "for (const char **p = @; p < @ + 2; p++) puts(*p);",
            Err(CHANGED),
        ),
        (plain, "const char **p = &@[1]; puts(*p);", Err(CHANGED)),
        (plain, "rotate(@);", Err(CHANGED)),
        (plain, "qsort(@, 2, sizeof *@, by_text);", Err(CHANGED)),
        (plain, "memcpy(@, out, sizeof @);", Err(CHANGED)),
        // The pointer `strchr` and the like return is into the table.
        (grid, "char *b = strchr(@[1], 'b'); *b = 'x';", Err(CHANGED)),
        (
            grid,
            "char *end; strtol(@[1], &end, 10); *end = 'x';",
            Err(CHANGED),
        ),
        (
            grid,
            "char *end; strtod(@[0], &end); *end = 'x';",
            Err(CHANGED),
        ),
        (grid, "printf(\"%ld\", strtol(@[1], NULL, 10));", Ok(rows)),
        (
            grid,
            "char *b = memchr(@, 'b', sizeof @); *b = 'x';",
            Err(CHANGED),
        ),
        (
            plain,
            "const char **hit = bsearch(out, @, 2, sizeof *@, by_text); *hit = other;",
            Err(CHANGED),
        ),
        (plain, "puts(strchr(@[1], 'c'));", Ok(two)),
        (grid, "puts(strstr(\"abcd\", @[1]));", Ok(rows)),
        (grid, "putchar(strlen(@[0]));", Ok(rows)),
        // The list clang prints apart from the other children.
        (
            plain,
            "const char **all[3] = {@}; puts(all[0][0]);",
            Err(CHANGED),
        ),
        (
            "const char *@[] = {\"a\", \"bc\"};",
            "extern const char *@[]; @[0] = \"z\";",
            Err(CHANGED),
        ),
        (
            "static const char *@[] = {\"a\", \"bc\"}; const char **@_at = @;",
            "puts(@[0]);",
            Err(CHANGED),
        ),
        (grid, "@[0][0] = 'x';", Err(CHANGED)),
        (grid, "snprintf(@[0], 3, \"%s\", @[1]);", Err(CHANGED)),
        (grid, "sprintf(@[0], \"x\");", Err(CHANGED)),
        (grid, "strcpy(@[0], \"x\");", Err(CHANGED)),
        (grid, "char *row = @[0]; row[0] = 'x';", Err(CHANGED)),
        // A pointer to other data, a NUL inside, a byte that is no UTF-8.
        (
            "static const char *const @[] = {\"a\", other};",
            "puts(@[1]);",
            Err(NO_LITERALS),
        ),
        (
            "static const char *const @[] = {\"a\\0b\"};",
            "puts(@[0]);",
            Err(NO_LITERALS),
        ),
        (
            "static const char *const @[] = {\"\\xff\"};",
            "puts(@[0]);",
            Err(NO_LITERALS),
        ),
        // Not `const` and not literals alone, and not such tables at all:
        // the reasons they had.
        (
            "static const char *@[] = {\"a\", other};",
            "puts(@[1]);",
            Err("바뀌는 전역 변수"),
        ),
        (
            "static char *@[4] = {0};",
            "@[0] = out;",
            Err("바뀌는 전역 변수"),
        ),
        (
            "static char @[2][3];",
            "@[0][0] = 'x';",
            Err("바뀌는 전역 변수"),
        ),
        (
            "static int *@[2] = {0};",
            "puts(@[0] ? \"a\" : \"b\");",
            Err("바뀌는 전역 변수"),
        ),
        (
            "static const char *const @[1][2] = {{\"a\", \"b\"}};",
            "puts(@[0][0]);",
            Err("리터럴이 아닌 초기값"),
        ),
        (
            "static const struct { const char *name; } @[] = {{\"a\"}};",
            "puts(@[0].name);",
            Err("리터럴이 아닌 초기값"),
        ),
    ];
    let mut source = String::from(
        "#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n
static char out[64];
static const char other[] = \"other\";
static void read_all(const char *const *t) { puts(t[0]); }
static void rotate(const char **t) { t[0] = t[1]; }
static int by_text(const void *a, const void *b) { return strcmp(*(char *const *)a, *(char *const *)b); }\n",
    );
    for (i, (declared, used, _)) in cases.iter().enumerate() {
        let name = format!("T{i}");
        source.push_str(&format!(
            "{}\nvoid use{i}(void) {{ {} }}\n",
            declared.replace('@', &name),
            used.replace('@', &name)
        ));
    }
    source.push_str("int main(void) { read_all(0); rotate(0); return by_text(0, 0) + out[0]; }\n");
    let program = program_of(&source);
    let skeleton = skeleton::generate(&program, "tables");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for (i, (declared, used, want)) in cases.iter().enumerate() {
        let slot = skeleton.slots.iter().find(|s| s.ts_name == format!("T{i}"));
        let shown = format!("T{i}: {declared} {used}\n{slot:?}");
        match want {
            Ok(value) => {
                assert!(slot.is_none(), "{shown}");
                let want = format!("\npub const T{i}: {value};\n");
                assert!(code.contains(&want), "{shown}\n{want}\n---\n{code}");
            }
            Err(why) => {
                let given = slot.and_then(|s| s.unmapped.as_deref()).unwrap_or("");
                assert!(given.starts_with(&format!("{why}(")), "{shown}");
                let note =
                    format!("main.c: 전역 변수 T{i}의 타입과 초기값은 모델이 정합니다: {given}");
                assert!(
                    skeleton.notes.contains(&note),
                    "{shown}\n{:?}",
                    skeleton.notes
                );
            }
        }
    }
}

/// Issue #160: `const char *T[1000000] = {"a"}` is one line of C: up to
/// 16384 entries (or bytes of rows) are written out. A row of no bytes
/// counts as one (PR #174 review): `T[50000000][0]` counted as nothing.
#[test]
fn a_string_table_past_the_limit_is_left_to_the_model() {
    let program = program_of(
        "static const char *AT[16384] = {\"a\"};
static const char *PAST[16385] = {\"a\"};
static const char ROWS_AT[4096][4] = {\"a\"};
static const char ROWS_PAST[4097][4] = {\"a\"};
static const char NO_WIDTH[65537][0] = {\"\"};
typedef char row[0];
static const row NO_WIDTH_ROWS[65537] = {\"\"};
int main(void) {
    return AT[0][0] + PAST[0][0] + ROWS_AT[0][0] + ROWS_PAST[0][0] + (int)sizeof NO_WIDTH[0]
        + (int)sizeof NO_WIDTH_ROWS[0];
}
",
    );
    let skeleton = skeleton::generate(&program, "tables");
    let left: Vec<&str> = skeleton
        .slots
        .iter()
        .map(|s| s.ts_name.as_str())
        .filter(|name| *name != "main")
        .collect();
    assert_eq!(left, ["PAST", "ROWS_PAST", "NO_WIDTH", "NO_WIDTH_ROWS"]);
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    assert_eq!(code.matches("    None,\n").count(), 16383);
    assert_eq!(code.matches("    *b\"").count(), 4096);
}

/// PR #174 review: the limit held for one table only, so 400 lines of C
/// took rustport's memory. The tables of all files count together, one of a
/// header once.
#[test]
fn string_tables_past_the_limit_of_a_program_are_left_to_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let table = |name: &str| format!("static const char *const {name}[16384] = {{\"a\"}};\n");
    for (name, source) in [
        ("names.h", format!("{}int other(void);\n", table("SHARED"))),
        (
            "a.c",
            format!(
                "#include \"names.h\"\n{}int other(void) {{ return SHARED[0][0] + A[0][0]; }}\n",
                table("A")
            ),
        ),
        (
            "main.c",
            format!(
                "#include \"names.h\"\n{}{}{}static const char *const SMALL[] = {{\"a\"}};\nint main(void) {{ return other() + SHARED[0][0] + B[0][0] + C[0][0] + D[0][0] + SMALL[0][0]; }}\n",
                table("B"),
                table("C"),
                table("D")
            ),
        ),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let skeleton = skeleton::generate(&extract_c(dir.path(), None).unwrap(), "tables");
    let left: Vec<&str> = skeleton
        .slots
        .iter()
        .filter(|s| s.unmapped.is_some())
        .map(|s| s.ts_name.as_str())
        .collect();
    assert_eq!(left, ["D", "SMALL"]);
    let files = skeleton.render_alone().files;
    let written: usize = files
        .values()
        .map(|code| code.matches("    None,\n").count())
        .sum();
    assert_eq!(written, 4 * 16383);
}

/// Issue #160: every function and global the model types is on the screen
/// and in the report with its reason, as for Python and TypeScript; one the
/// rules typed is not.
#[test]
fn the_notes_say_why_the_model_writes_a_signature() {
    let program = extract_c(&repo().join("tests/fixtures/c/shapes/src"), None).unwrap();
    let skeleton = skeleton::generate(&program, "shapes");
    assert_eq!(
        skeleton.notes,
        [
            "shapes.c: 전역 변수 moves의 타입과 초기값은 모델이 정합니다: 바뀌는 전역 변수(int)",
            "shapes.c: upper의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 s(char *): 배열처럼 쓰는(첨자, 포인터 연산, ++/--, 배열을 받는 함수에 넘김, 지역 포인터에 담음) 포인터인데 길이 매개변수가 뒤따르지 않습니다: 길이를 모델이 정합니다",
            "shapes.c: peek의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 p(const int *): 배열처럼 쓰는(첨자, 포인터 연산, ++/--, 배열을 받는 함수에 넘김, 지역 포인터에 담음) 포인터인데 길이 매개변수가 뒤따르지 않습니다: 길이를 모델이 정합니다",
        ]
    );
}
