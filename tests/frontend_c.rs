//! The C frontend on the wordstat sample and two fixtures, and the C
//! skeleton rules on what it reads. Needs clang (`clang-18` or `clang`);
//! c2rust is used when it is installed (`docs/convert-c.md`).

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::Run;
use rustport::frontend_c::extract_c;
use rustport::ir::{
    Function, FunctionName, Item, Module, Program, RUN_BY_ITSELF_OUTSIDE_V1,
    STD_FUNCTION_OUTSIDE_V1, Type,
};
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
        program
            .notes
            .iter()
            .any(|n| n.contains("같은 값끼리 원래 순서를 지키고")),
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
        // A changed global starts at its C value (issue #181).
        "pub static MOVES_STATE: std::cell::RefCell<i32> = std::cell::RefCell::new(MOVES());",
        "pub fn MOVES() -> i32 {\n    0\n}",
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

/// Issue #318: the runtime moves in a file and puts bytes back, so these
/// calls are in the v1 range and the prompt describes them; `fgetpos` is
/// not.
#[test]
fn moves_in_a_file_are_in_the_range() {
    let (program, calls) = outside_calls(
        "#define _GNU_SOURCE\n#include <stdio.h>\nint main(void)\n{\n    FILE *f = fopen(\"a\", \"rb\");\n    fseek(f, 0, SEEK_END);\n    long n = ftell(f);\n    rewind(f);\n    ungetc(getc(f), f);\n    fseeko(f, 1, SEEK_CUR);\n    n += (long)ftello(f);\n    fpos_t at;\n    fgetpos(f, &at);\n    return (int)n;\n}\n",
    );
    assert_eq!(calls, [(13, "fgetpos".to_string())]);
    assert_eq!(
        program.library_calls,
        ["fseek", "fseeko", "ftell", "ftello", "rewind", "ungetc"]
    );
}

/// Issue #219: a program that calls `bsearch` is told of the runtime's
/// (`library_calls`), one with a `bsearch` of its own is not.
#[test]
fn bsearch_is_told_to_the_programs_that_call_the_library_s() {
    let calls = |head: &str| {
        let (program, outside) = outside_calls(&format!(
            "{head}static int by_id(const void *a, const void *b)\n{{\n    return *(const int *)a - *(const int *)b;\n}}\nint main(void)\n{{\n    static const int ids[] = {{1, 2, 2, 2, 5}};\n    int key = 2;\n    const int *hit = bsearch(&key, ids, 5, sizeof *ids, by_id);\n    return hit ? (int)(hit - ids) : 9;\n}}\n"
        ));
        assert_eq!(outside, []);
        program.library_calls
    };
    assert_eq!(calls("#include <stdlib.h>\n"), ["bsearch"]);
    let own = "#include <stddef.h>\nstatic void *bsearch(const void *k, const void *t, size_t n, size_t size, int (*by)(const void *, const void *))\n{\n    return n && size && by(k, t) == 0 ? (void *)t : NULL;\n}\n";
    assert_eq!(calls(own), [""; 0]);
}

/// Issue #219: glibc's `qsort` puts the second element first only when the
/// comparison answers with a positive number, so `return a > b;` sorts there
/// and does not as an `Ordering`. The notes name the functions given to it
/// that leave an answer out.
#[test]
fn a_comparison_that_leaves_an_answer_out_is_noted() {
    let noted = |body: &str, given: &str| {
        let program = program_of(&format!(
            "#include <stdlib.h>
#include <string.h>
#define KEY(p) (*(const int *)(p))
typedef int (*compare)(const void *, const void *);
static int by_key(const void *a, const void *b) {{ {body} }}
static void sort(int *all, compare given) {{ qsort(all, 3, sizeof *all, given); }}
int main(void)
{{
    int all[] = {{3, 1, 2}};
    qsort(all, 3, sizeof *all, {given});
    sort(all, by_key);
    return all[0];
}}
"
        ));
        assert_eq!(program.unsupported, [], "{body}");
        let mut notes = program.notes.iter().filter_map(|n| {
            let (_, rest) =
                n.split_once("비교 함수가 음수, 0, 양수 가운데 하나를 돌려주지 않습니다(")?;
            Some(rest.split_once(')')?.0.to_string())
        });
        let note = notes.next();
        assert_eq!(notes.next(), None, "{body}");
        note
    };
    for (body, left_out) in [
        // The three of the public programs, the fourth and the fifth.
        ("return KEY(a) > KEY(b);", Some("음수")),
        (
            "if (KEY(a) >= KEY(b)) return 1; else return 0;",
            Some("음수"),
        ),
        ("return KEY(a) < KEY(b) ? -1 : 1;", Some("0")),
        ("return !(KEY(a) <= KEY(b));", Some("음수")),
        (
            "int less = KEY(a) < KEY(b); if (less) return (int)(0); return (KEY(a) != KEY(b));",
            Some("음수"),
        ),
        ("return -(KEY(a) < KEY(b));", Some("양수")),
        ("return KEY(a) < KEY(b) ? -1 : 0;", Some("양수")),
        // All three answers, or one that is not to be seen.
        ("return KEY(a) < KEY(b) ? -1 : KEY(a) > KEY(b);", None),
        (
            "if (KEY(a) < KEY(b)) return -1; if (KEY(a) > KEY(b)) return 1; return 0;",
            None,
        ),
        ("return (KEY(a) > KEY(b)) - (KEY(a) < KEY(b));", None),
        ("return KEY(a) - KEY(b);", None),
        ("if (a == b) return 0; return memcmp(a, b, 4);", None),
        ("int more = KEY(a) > KEY(b); return more;", None),
        // Everything is equal: both leave the array as it is.
        ("(void)a; (void)b; return 0;", None),
    ] {
        let wanted = left_out.map(|answer| format!("by_key: {answer}"));
        for given in ["by_key", "&by_key", "(compare)by_key"] {
            assert_eq!(noted(body, given), wanted, "{body} {given}");
        }
    }
}

/// The comparison is the one the call sees: a static function of the same
/// name in another file says nothing, and a program with a `qsort` of its
/// own does not sort as glibc does.
#[test]
fn the_comparison_noted_is_the_one_given_to_the_library_s_qsort() {
    let notes = |own: &str| {
        let dir = tempfile::tempdir().unwrap();
        let by = |answer: &str| {
            format!("static int by(const void *a, const void *b) {{ return {answer}; }}\n")
        };
        let more = "*(const int *)a > *(const int *)b";
        let all = "*(const int *)a - *(const int *)b";
        for (name, source) in [
            (
                "a.c",
                format!("{}int first(void) {{ return by(0, 0); }}\n", by(more)),
            ),
            (
                "b.c",
                format!(
                    "#include <stdlib.h>\n{}void second(int *v) {{ qsort(v, 2, sizeof *v, by); }}\n",
                    by(all)
                ),
            ),
            (
                "main.c",
                format!(
                    "{own}#include \"by.h\"\nint main(void)\n{{\n    int v[] = {{2, 1}};\n    qsort(v, 2, sizeof *v, by_more);\n    return v[0];\n}}\n"
                ),
            ),
            (
                "by.h",
                "int by_more(const void *a, const void *b);\n".to_string(),
            ),
            (
                "by.c",
                format!(
                    "#include \"by.h\"\nint by_more(const void *a, const void *b) {{ return {more}; }}\n"
                ),
            ),
        ] {
            fs::write(dir.path().join(name), source).unwrap();
        }
        let notes = extract_c(dir.path(), None).unwrap().notes;
        let notes = notes.into_iter().filter(|n| n.contains("비교 함수가 음수"));
        notes.collect::<Vec<_>>()
    };
    let noted = notes("#include <stdlib.h>\n");
    assert_eq!(noted.len(), 1, "{noted:?}");
    assert!(noted[0].contains("(by_more: 음수)"), "{noted:?}");
    let own = "#include <stddef.h>\nstatic void qsort(void *v, size_t n, size_t size, int (*by)(const void *, const void *)) { (void)v; (void)n; (void)size; (void)by; }\n";
    assert_eq!(notes(own), [""; 0]);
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

/// Issue #317: a call that starts or waits for a process, handles a signal
/// or jumps out of a function is listed where `main` reaches it, by a call,
/// a function handed on or the first value of a global. Elsewhere it is a
/// note, and what the model can write with `std` is neither.
#[test]
fn processes_and_signals_main_reaches_are_outside_v1() {
    const HEAD: &str = "#define _GNU_SOURCE\n#include <setjmp.h>\n#include <signal.h>\n#include <string.h>\n#include <sys/wait.h>\n#include <unistd.h>\nstatic jmp_buf env;\nstatic sigjmp_buf signal_env;\n";
    let calls = [
        ("fork()", "fork"),
        ("vfork()", "vfork"),
        ("execl(\"/bin/ls\", \"ls\", (char *)0)", "execl"),
        ("execvp(\"ls\", 0)", "execvp"),
        ("wait(0)", "wait"),
        ("waitpid(-1, 0, 0)", "waitpid"),
        ("signal(SIGINT, SIG_IGN)", "signal"),
        ("sigaction(SIGINT, 0, 0)", "sigaction"),
        ("setjmp(env)", "setjmp"),
        ("longjmp(env, 1)", "longjmp"),
        ("sigsetjmp(signal_env, 1)", "sigsetjmp"),
        ("siglongjmp(signal_env, 1)", "siglongjmp"),
    ];
    let mut source = format!("{HEAD}int main(void)\n{{\n");
    for (call, _) in calls {
        source += &format!("    {call};\n");
    }
    source += "    char text[] = \"a b\";\n    write(1, strtok(text, \" \"), 1);\n    return (int)getpid();\n}\n";
    let (program, listed) = outside_calls(&source);
    let wanted: Vec<(u32, String)> = (11..)
        .zip(calls)
        .map(|(line, (_, name))| (line, name.to_string()))
        .collect();
    assert_eq!(listed, wanted);
    let notes = |p: &Program| {
        let found = p.notes.iter().filter(|n| n.contains("닿지 않는 함수"));
        found.cloned().collect::<Vec<_>>()
    };
    assert_eq!(notes(&program), [""; 0]);

    // `start` is called through its variable, `child` handed to `run`.
    let (program, listed) = outside_calls(&format!(
        "{HEAD}static int first(void) {{ return fork(); }}\nstatic int (*const start)(void) = first;\nstatic int child(void) {{ return wait(0); }}\nstatic int run(int (*f)(void)) {{ return f(); }}\nint unused(void) {{ return setjmp(env); }}\nint main(void) {{ return start() + run(child); }}\n"
    ));
    assert_eq!(listed, [(9, "fork".to_string()), (11, "wait".to_string())]);
    let notes = notes(&program);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("(unused: setjmp)"), "{notes:?}");
}

/// Issue #316: no function names a `constructor`, a `destructor` or what a
/// `cleanup` attribute calls, but C runs them. A signal there was a note.
#[test]
fn a_function_c_runs_by_itself_is_reached() {
    const HEAD: &str =
        "#include <signal.h>\n#include <sys/wait.h>\nstatic void on(int s) { (void)s; }\n";
    const DROP: &str = "static void drop(int *p) { signal(*p, SIG_DFL); }\nstatic int run(int n) { __attribute__((cleanup(drop))) int s = n; return s; }\n";
    let main = |body: &str| format!("int main(void) {{ return {body}; }}\n");
    for (functions, body, line, name, noted) in [
        (
            "__attribute__((constructor)) static void start(void) { signal(SIGINT, on); }\n",
            "0",
            4,
            "signal",
            None,
        ),
        (
            "static void end(void) { wait(0); }\nstatic void stop(void) __attribute__((destructor));\nstatic void stop(void) { end(); }\n",
            "0",
            4,
            "wait",
            None,
        ),
        (DROP, "run(2)", 4, "signal", None),
        // Neither the variable's function nor one of another attribute runs.
        (DROP, "0", 0, "", Some("(drop: signal)")),
        (
            "__attribute__((unused)) static void idle(void) { signal(SIGHUP, on); }\n",
            "0",
            0,
            "",
            Some("(idle: signal)"),
        ),
    ] {
        let (program, listed) = outside_calls(&format!("{HEAD}{functions}{}", main(body)));
        let wanted: Vec<(u32, String)> = match noted {
            None => vec![(line, name.to_string())],
            Some(_) => Vec::new(),
        };
        assert_eq!(listed, wanted, "{functions}");
        let notes: Vec<&String> = program
            .notes
            .iter()
            .filter(|n| n.contains("닿지 않는 함수"))
            .collect();
        assert_eq!(notes.len(), noted.iter().count(), "{functions}: {notes:?}");
        for (note, want) in notes.iter().zip(noted) {
            assert!(note.contains(want), "{note}");
        }
    }
}

/// Issue #316: the runtime's `exit` calls what `atexit` was given and every
/// `destructor`, and these functions end a C program without either. Only a
/// program that has one of the two is told apart by it, so `abort` alone
/// goes on to the model.
#[test]
fn an_end_that_skips_what_runs_at_exit_is_outside_v1() {
    const HEAD: &str = "#include <signal.h>\n#include <stdlib.h>\n#include <unistd.h>\nstatic void bye(void) { }\n";
    const LAST: &str = "__attribute__((destructor)) static void last(void) { }\n";
    const ENDS: [&str; 5] = [
        "_exit(3)",
        "_Exit(3)",
        "quick_exit(3)",
        "abort()",
        "raise(SIGTERM)",
    ];
    let skips = |line: u32, name: &str| {
        let what = format!("{name}, which skips atexit functions and destructors");
        vec![(line, what)]
    };
    let listed = |functions: &str, body: &str| {
        outside_calls(&format!(
            "{HEAD}{functions}int main(void)\n{{\n    {body}\n    return 0;\n}}\n"
        ))
    };
    for end in ENDS {
        let name = end.split('(').next().unwrap();
        let (_, calls) = listed("", &format!("atexit(bye); {end};"));
        assert_eq!(calls, skips(7, name), "atexit");
        let (_, calls) = listed(LAST, &format!("{end};"));
        assert_eq!(calls, skips(8, name), "destructor");
        // Far from `main`, and only named.
        let die = format!("static void die(void) {{ {end}; }}\n");
        let (_, calls) = listed(&die, "atexit(bye); die();");
        assert_eq!(calls, skips(5, name), "die");
        let (_, calls) = listed("", &format!("atexit(bye); (void)&{name};"));
        assert_eq!(calls, skips(7, name), "&{name}");

        // Nothing runs at the end, or it is not known to.
        for (functions, body) in [
            ("", format!("(void)bye; {end};")),
            (
                "static void unused(void) { atexit(bye); }\n",
                format!("{end};"),
            ),
            (
                "static int own(void (*f)(void)) { return f != 0; }\n",
                format!("own(bye); {end};"),
            ),
        ] {
            assert_eq!(listed(functions, &body).1, [], "{functions}{body}");
        }
        // A function `main` does not reach is noted.
        let (program, calls) = listed(&die, "atexit(bye);");
        assert_eq!(calls, [], "{die}");
        let noted = format!("(die: {name})");
        let noted = program.notes.iter().filter(|n| n.contains(&noted)).count();
        assert_eq!(noted, 1, "{:?}", program.notes);
    }
    // The program's own `abort`, and its own `atexit`.
    let own = |own: &str, body: &str| {
        outside_calls(&format!(
            "static void bye(void) {{ }}\n{own}int main(void) {{ {body} return 0; }}\n"
        ))
        .1
    };
    let abort = "int atexit(void (*f)(void));\nstatic void abort(void) { }\n";
    assert_eq!(own(abort, "atexit(bye); abort();"), []);
    let atexit = "void abort(void);\nstatic int atexit(void (*f)(void)) { return f != 0; }\n";
    assert_eq!(own(atexit, "atexit(bye); abort();"), []);
}

/// Issue #316: the runtime has no list for `on_exit` and `at_quick_exit`,
/// and nothing sends or waits for a signal, whatever else the program has.
#[test]
fn other_ways_to_run_at_exit_and_signals_sent_are_outside_v1() {
    let (_, calls) = outside_calls(
        "#define _GNU_SOURCE
#include <signal.h>
#include <stdlib.h>
#include <unistd.h>
static void bye(void) { }
static void left(int status, void *all) { (void)status; (void)all; }
static void unused(void) { pause(); }
int main(void)
{
    on_exit(left, 0);
    at_quick_exit(bye);
    alarm(5);
    if (kill(1, 0)) pause();
    return 0;
}
",
    );
    let wanted = [
        (10, "on_exit"),
        (11, "at_quick_exit"),
        (12, "alarm"),
        (13, "kill"),
        (13, "pause"),
    ];
    assert_eq!(calls, wanted.map(|(line, name)| (line, name.to_string())));
}

/// Issue #316: a function outside v1 was found only as the callee of a
/// call. Code that names one to call it later went to the model, or left a
/// signal out without a word.
#[test]
fn a_function_outside_v1_is_found_where_it_is_only_named() {
    const HEAD: &str = "#include <signal.h>\n#include <sys/wait.h>\n#include <time.h>\nstatic void on(int s) { (void)s; }\n";
    let one = |line: u32, name: &str| vec![(line, name.to_string())];
    for (functions, body, wanted) in [
        ("", "(*signal)(SIGINT, on);", one(6, "signal")),
        ("", "(0, signal)(SIGINT, on);", one(6, "signal")),
        (
            "typedef void (*handler)(int);\n",
            "handler (*set)(int, handler) = signal; set(SIGINT, on);",
            one(7, "signal"),
        ),
        (
            "typedef time_t (*clock_of)(time_t *);\nstatic clock_of now = time;\n",
            "now(0);",
            one(6, "time"),
        ),
        (
            "static pid_t (*const ended)(int *) = wait;\n",
            "ended(0);",
            one(5, "wait"),
        ),
        (
            "",
            "__attribute__((cleanup(wait))) int status = 0;",
            one(6, "wait"),
        ),
        (
            "#define WAITS __attribute__((cleanup(wait)))\n",
            "WAITS int status = 0;",
            one(7, "wait"),
        ),
        ("", "char row[wait(0) + 2]; row[0] = 1;", one(6, "wait")),
        (
            "static int size(void) { return wait(0); }\n",
            "char row[size()]; row[0] = 1;",
            one(5, "wait"),
        ),
        // A name of the program's own is none of them.
        ("", "int time = 1, wait = time; (void)wait;", vec![]),
        (
            "static int waits(int wait) { return wait; }\n",
            "waits(1);",
            vec![],
        ),
    ] {
        let source = format!("{HEAD}{functions}int main(void)\n{{ {body} return 0; }}\n");
        let (_, listed) = outside_calls(&source);
        assert_eq!(listed, wanted, "{source}");
    }
    // In a function nothing calls it is a note, as a call is.
    let (program, listed) = outside_calls(&format!(
        "{HEAD}void unused(void) {{ (*signal)(SIGINT, on); }}\nint main(void) {{ return 0; }}\n"
    ));
    assert_eq!(listed, []);
    let noted = |n: &String| n.contains("닿지 않는 함수") && n.contains("(unused: signal)");
    assert!(program.notes.iter().any(noted), "{:?}", program.notes);
}

/// What each `unsupported` entry of a project of one file says of a
/// function C runs by itself, as (line, what the parentheses hold).
fn startup_marks(source: &str) -> (Program, Vec<(u32, String)>) {
    let program = program_of(source);
    let marks = program.unsupported.iter().filter_map(|u| {
        let rest = u.construct.strip_prefix(RUN_BY_ITSELF_OUTSIDE_V1)?;
        let what = rest.trim().strip_prefix('(')?.strip_suffix(')')?;
        Some((u.line, what.to_string()))
    });
    let marks = marks.collect();
    (program, marks)
}

/// Issue #316: C runs a `constructor` before `main` and a `destructor`
/// after it, by priority; the converted program ran neither and said
/// nothing. The order is the one the program itself prints, built with this
/// machine's `cc`.
#[test]
fn functions_c_runs_by_itself_are_called_in_the_order_c_runs_them() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    for (name, source) in [
        (
            "log.h",
            "#define START __attribute__((constructor))
void open_log(void) __attribute__((constructor(300)));
void close_log(void) __attribute__((destructor(300)));
void tell(const char *what);
",
        ),
        (
            "log.c",
            "#include <stdio.h>
#include \"log.h\"
void tell(const char *what) { puts(what); }
void open_log(void) { tell(\"open_log\"); }
void close_log(void) { tell(\"close_log\"); }
static void START lastInit(void) { tell(\"lastInit\"); }
static int __attribute__((__constructor__(101))) first(void) { tell(\"first\"); return 1; }
",
        ),
        ("rows.h", "int rows(void);\n"),
        (
            "rows.c",
            "#include \"log.h\"
#include \"rows.h\"
static void __attribute__((constructor(102))) first(void) { tell(\"first\"); }
int rows(void) { return 0; }
",
        ),
        (
            "main.c",
            "#include <stdlib.h>
#include \"log.h\"
#include \"rows.h\"
static void bye(void) { tell(\"bye\"); }
__attribute__((constructor( 299 ), destructor)) static void both(void) { tell(\"both\"); }
static void __attribute__((__destructor__(65534))) middle(void) { tell(\"middle\"); }
int main(void)
{
    atexit(bye);
    tell(\"main\");
    return rows();
}
",
        ),
    ] {
        fs::write(src.join(name), source).unwrap();
    }
    let program = extract_c(&src, None).unwrap();
    assert_eq!(program.unsupported, []);
    let names = |functions: &[FunctionName]| -> Vec<(String, String)> {
        let pairs = functions.iter().map(|f| (f.file.clone(), f.name.clone()));
        pairs.collect()
    };
    let named = |all: &[(&str, &str)]| -> Vec<(String, String)> {
        all.iter()
            .map(|(f, n)| (f.to_string(), n.to_string()))
            .collect()
    };
    let before = names(&program.before_main);
    let after = names(&program.at_exit);
    let wanted = [
        ("log.c", "first"),
        ("rows.c", "first"),
        ("main.c", "both"),
        ("log.c", "open_log"),
        ("log.c", "lastInit"),
    ];
    assert_eq!(before, named(&wanted));
    let wanted = [
        ("main.c", "both"),
        ("main.c", "middle"),
        ("log.c", "close_log"),
    ];
    assert_eq!(after, named(&wanted));

    let run = |program: &Path, args: &[&str]| {
        let out = Run::new(program).args(args).current_dir(&src).output();
        let out = out.unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    run(
        Path::new("cc"),
        &["-O2", "-o", "program", "log.c", "rows.c", "main.c"],
    );
    let printed = run(&src.join("program"), &[]);
    let name = |(_, name): &(String, String)| name.clone();
    let mut wanted: Vec<String> = before.iter().map(name).collect();
    wanted.extend(["main".to_string(), "bye".to_string()]);
    wanted.extend(after.iter().map(name));
    assert_eq!(printed.lines().collect::<Vec<_>>(), wanted);

    // `src/main.rs` calls them so, and may: a static function is visible in
    // the crate. An answer is told not to add the call.
    let skeleton = skeleton::generate(&program, "startup");
    let files = skeleton.render_alone().files;
    let main = "
fn main() {
    c::atexit(at_exit);
    log::first();
    rows::first();
    main_c::both();
    log::open_log();
    log::last_init();
    let status = main_c::main();
    c::exit(status);
}

/// What C runs by itself when the program ends.
fn at_exit() {
    main_c::both();
    main_c::middle();
    log::close_log();
}
";
    assert!(
        files["src/main.rs"].ends_with(main),
        "{}",
        files["src/main.rs"]
    );
    // Another file does not import it: two may have one name.
    for import in [
        "use crate::log::{close_log, open_log, tell};\n",
        "use crate::rows::{rows};\n",
    ] {
        let code = &files["src/main_c.rs"];
        assert!(code.contains(import), "{import}\n---\n{code}");
    }
    let outline = skeleton.outline(&skeleton::Filled::default());
    const CALLED: &str =
        " // src/main.rs calls it where C runs it by itself: call it only where the C code does\n";
    for (function, remark) in [
        ("pub(crate) fn first() -> i32 { ... }", CALLED),
        ("pub(crate) fn last_init() { ... }", CALLED),
        ("pub fn open_log() { ... }", CALLED),
        ("pub(crate) fn both() { ... }", CALLED),
        ("fn bye() { ... }", "\n"),
        ("pub fn main() -> i32 { ... }", "\n"),
    ] {
        let line = format!("{function}{remark}");
        assert!(outline.contains(&line), "{line}\n---\n{outline}");
    }
}

/// Issue #316: where C leaves the order open or `src/main.rs` cannot make
/// the call, the conversion stops with the reason.
#[test]
fn a_function_c_runs_by_itself_in_no_known_order_is_marked() {
    let open = |attribute: &str, name: &str, names: &str| {
        format!("{attribute} {name}: C leaves the order of {names} open")
    };
    let number =
        |name: &str| format!("constructor {name}: a priority that is not one plain number");
    for (source, wanted) in [
        // One file, no priority: gcc orders these at -O0 only.
        (
            "__attribute__((constructor)) static void a(void) { }
__attribute__((constructor(65535))) static void b(void) { }
",
            vec![
                (1, open("constructor", "a", "a, b")),
                (2, open("constructor", "b", "a, b")),
            ],
        ),
        (
            "__attribute__((destructor(200))) static void a(void) { }
__attribute__((destructor(200))) static void b(void) { }
",
            vec![
                (1, open("destructor", "a", "a, b")),
                (2, open("destructor", "b", "a, b")),
            ],
        ),
        // The same number, but one before `main` and one after it.
        (
            "__attribute__((constructor(200))) static void a(void) { }
__attribute__((destructor(200))) static void b(void) { }
",
            vec![],
        ),
        (
            "#define FIRST 101
__attribute__((constructor(FIRST))) static void a(void) { }
__attribute__((constructor(0101))) static void b(void) { }
",
            vec![(2, number("a")), (3, number("b"))],
        ),
        (
            "#define AT(n) __attribute__((constructor(n)))
AT(101) static void a(void) { }
",
            vec![(2, number("a"))],
        ),
        (
            "__attribute__((constructor)) static void a(int argc, char **argv) { (void)argc; (void)argv; }
",
            vec![(1, "constructor a: it takes arguments".to_string())],
        ),
        (
            "__attribute__((constructor)) static char *a(void) { return 0; }
",
            vec![(
                1,
                "constructor a: it returns something other than a number".to_string(),
            )],
        ),
        // A declaration alone runs nothing.
        ("void a(void) __attribute__((constructor));\n", vec![]),
    ] {
        let source = format!("{source}int main(void) {{ return 0; }}\n");
        let (program, marks) = startup_marks(&source);
        assert_eq!(marks, wanted, "{source}");
        if !marks.is_empty() {
            assert_eq!((program.before_main, program.at_exit), (vec![], vec![]));
        }
    }
    // A header's function runs once for each file that includes the header.
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "a.h",
            "static void __attribute__((constructor)) a(void) { }\n",
        ),
        ("a_user.c", "#include \"a.h\"\n"),
        ("main.c", "#include \"a.h\"\nint main(void) { return 0; }\n"),
    ] {
        fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let marks: Vec<(&str, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.file.as_str(), u.construct.as_str()))
        .collect();
    let why = format!(
        "{RUN_BY_ITSELF_OUTSIDE_V1} (constructor a: it runs once for each of the 2 files that include it)"
    );
    assert_eq!(marks, [("a.h", why.as_str())]);
}

/// Issue #317: starting a thread is listed where `main` reaches it and a
/// note elsewhere. A mutex without a second thread is neither.
#[test]
fn threads_main_starts_are_outside_v1() {
    const HEAD: &str = "#define _GNU_SOURCE\n#include <pthread.h>\n#include <threads.h>\nstatic void *work(void *arg) { return arg; }\nstatic int task(void *arg) { return arg != 0; }\n";
    let unreached = |p: &Program| {
        let found = p.notes.iter().filter(|n| n.contains("닿지 않는 함수"));
        found.cloned().collect::<Vec<_>>()
    };
    let (program, listed) = outside_calls(&format!(
        "{HEAD}static int start(pthread_t *t) {{ return pthread_create(t, 0, work, 0); }}\nint main(void) {{ pthread_t t; thrd_t u; return start(&t) + thrd_create(&u, task, 0); }}\n"
    ));
    let wanted = [
        (6, "pthread_create".to_string()),
        (7, "thrd_create".to_string()),
    ];
    assert_eq!(listed, wanted);
    assert_eq!(unreached(&program), [""; 0]);

    let (program, listed) = outside_calls(&format!(
        "{HEAD}int unused(void) {{ pthread_t t; return pthread_create(&t, 0, work, 0); }}\nint main(void) {{ pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER; pthread_mutex_lock(&lock); return pthread_mutex_unlock(&lock); }}\n"
    ));
    assert!(listed.is_empty(), "{listed:?}");
    let notes = unreached(&program);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("(unused: pthread_create)"), "{notes:?}");
}

/// Issue #317: a function the project defines is the project's; one it only
/// declares is still the library's.
#[test]
fn a_library_function_the_project_only_declares_is_outside_v1() {
    let main = "int main(void) { return fork() + (int)clock(); }\n";
    let (_, listed) = outside_calls(&format!(
        "static int fork(void) {{ return 1; }}\nlong clock(void) {{ return 2; }}\n{main}"
    ));
    assert!(listed.is_empty(), "{listed:?}");
    let (_, listed) = outside_calls(&format!("int fork(void);\nlong clock(void);\n{main}"));
    assert_eq!(listed, [(3, "fork".to_string()), (3, "clock".to_string())]);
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

/// Issues #295, #316 and #343: a macro, a language version or an include
/// folder the build command gives by another name, or hands on with `-Wp,`,
/// `-Xpreprocessor` or `-Xclang`, was left out without a word or read in
/// another order. The values are those the program itself prints, built by
/// the same clang with the same flags.
#[test]
fn a_flag_is_read_in_every_spelling_and_order_the_compiler_takes() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(src.join("inc")).unwrap();
    fs::write(src.join("inc/deep.h"), "#define DEPTH 7\n").unwrap();
    fs::write(
        src.join("main.c"),
        "#include <stdio.h>
#define LAST(a, b) b
#ifndef MODE
#define MODE 1
#endif
#if __has_include(\"deep.h\")
#include \"deep.h\"
#else
#define DEPTH 0
#endif
static const int mode = MODE;
static const int depth = DEPTH;
static const int half = 10 //**/ 2
    ;
int main(void) { printf(\"%d %d %d\\n\", mode, depth, half); return 0; }
",
    )
    .unwrap();
    let clang = rustport::frontend_c::clang_program().unwrap();
    let bin = dir.path().join("prog");
    for (flags, values) in [
        ("-O2", [1, 0, 10]),
        ("--define-macro=MODE=2", [2, 0, 10]),
        ("--define-macro MODE=2", [2, 0, 10]),
        ("-DMODE=2 --undefine-macro=MODE", [1, 0, 10]),
        ("-D MODE=2 --undefine-macro MODE", [1, 0, 10]),
        ("--include-directory={src}/inc", [1, 7, 10]),
        ("--include-directory {src}/inc", [1, 7, 10]),
        ("--std=c89", [1, 0, 5]),
        ("--std c89", [1, 0, 5]),
        ("-Wp,-DMODE=2", [2, 0, 10]),
        ("-Wp,-D,MODE=2,-I{src}/inc", [2, 7, 10]),
        ("-Wp,-MD,main.d -Wp,-DMODE=2", [2, 0, 10]),
        // What is handed on wins over the command's own macros, not over
        // its `-std`.
        ("-Wp,-DMODE=2 -DMODE=3", [2, 0, 10]),
        ("-Wp,-DMODE=2 -UMODE", [2, 0, 10]),
        ("-DMODE=2 -Wp,-UMODE", [1, 0, 10]),
        ("-std=c11 -Wp,-std=c89", [1, 0, 10]),
        ("-Xpreprocessor -DMODE=2 -UMODE", [2, 0, 10]),
        ("-Xpreprocessor -D -Xpreprocessor MODE=2", [2, 0, 10]),
        // One flag, comma and all, where `-Wp,` would make two.
        ("-Xpreprocessor -DMODE=LAST(3,4)", [4, 0, 10]),
        ("-Xclang -DMODE=2 -UMODE", [2, 0, 10]),
        ("-Xclang -D -Xclang MODE=2", [2, 0, 10]),
        ("-Xclang -DMODE=2 -Xpreprocessor -DMODE=3", [2, 0, 10]),
        ("-std=c11 -Xclang -std=c89", [1, 0, 5]),
    ] {
        let words = |flags: &str| flags.split(' ').map(String::from).collect::<Vec<_>>();
        let real = flags.replace("{src}", src.to_str().unwrap());
        let built = Run::new(&clang)
            .args(words(&real))
            .args(["-w", "-o"])
            .args([&bin, &src.join("main.c")])
            .current_dir(dir.path())
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{flags}: {errors}");
        let printed = Run::new(&bin).output().unwrap().stdout;
        let wanted = values.map(|v| v.to_string()).join(" ");
        assert_eq!(String::from_utf8_lossy(&printed).trim(), wanted, "{flags}");

        let mut build = vec!["clang".to_string()];
        build.extend(words(flags));
        build.extend(["-o", "{bin}", "{src}/main.c"].map(String::from));
        let program = extract_c(&src, Some(&build)).unwrap();
        let read = ["mode", "depth", "half"].map(|name| {
            let mut items = module(&program, "main.c").items.iter();
            items.find_map(|i| match i {
                Item::Const(c) if c.name == name => c.literal.as_ref()?.as_i64(),
                _ => None,
            })
        });
        assert_eq!(read, values.map(Some), "{flags}");
    }

    // gcc reads this macro and clang does not.
    let build = ["cc", "-Wp,-MD,main.d,-DMODE=2", "{src}/main.c"].map(String::from);
    let error = extract_c(&src, Some(&build)).unwrap_err().to_string();
    assert!(error.contains("gcc와 clang이 다르게 읽습니다"), "{error}");
}

/// Issue #316: `-fopenmp` was left out without a word. The program is read
/// as one that has no OpenMP, and the notes say so.
#[test]
fn a_build_with_openmp_is_read_without_it_and_noted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("main.c"),
        "#include <stdio.h>
#ifdef _OPENMP
static int threads(void) { return 8; }
#else
static int alone(void) { return 1; }
#endif
int main(void) {
    int sum = 0;
#pragma omp parallel for reduction(+ : sum)
    for (int i = 0; i < 4; i++) sum += i;
    printf(\"%d\\n\", sum);
    return 0;
}
",
    )
    .unwrap();
    let read = |flag: &str| {
        let build = ["cc", "-std=c11", flag, "-o", "{bin}", "{src}/main.c"].map(String::from);
        extract_c(dir.path(), Some(&build)).unwrap()
    };
    let program = read("-fopenmp");
    let noted = program
        .notes
        .iter()
        .filter(|n| n.contains("build 명령의 -fopenmp를 빼고 읽습니다"));
    assert_eq!(noted.count(), 1, "{:?}", program.notes);
    assert_eq!(program.unsupported, []);
    let items = module(&program, "main.c").items.iter();
    let names: Vec<&str> = items.map(|item| item.name()).collect();
    assert_eq!(names, ["alone", "main"]);
    let without = read("-O2");
    let noted = without.notes.iter().any(|n| n.contains("openmp"));
    assert!(!noted, "{:?}", without.notes);
}

/// Issue #160: `typedef enum {...} status;` is the enum `status`, as
/// `typedef struct {...} point;` is the struct `point`; a second name is an
/// alias of it. An unnamed enum no typedef names directly makes no type,
/// only constants (issue #181), and the typedef after it keeps its own.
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
        "pub const LIMIT: i32 = 3;",
        "pub const Y: i32 = 1;",
        "pub type Pair = [u32; 2];",
        "pub type Twice = u32;",
        "pub fn both(mut t: Twice) -> i32 {",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
    // What stays the model's.
    assert_eq!(
        skeleton.notes,
        [
            "main.c: lamp_list (Rust LampList)는 모델이 정합니다: 규칙으로 옮기지 못하는 타입(lamp *)",
        ]
    );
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
/// before it (`B = 6`), and so did any that is no `int`. The first enum is
/// an integer, which holds them (issue #181).
#[test]
fn an_enum_value_is_the_one_c_gives() {
    let program = program_of(
        "typedef enum { A = 5, B = 0xFFFFFFFFFFFFFFFFull, C = 0x8000000000000000ull, D = 7, E } past;
typedef enum { F = 5, G = 3000000000, H, I = -1 } wide;
past last(past p) { return p == E ? A : p; }
wide next(wide w) { return w == F ? G : w; }
int main(void) { return last(A) == A && next(F) == G; }
",
    );
    let skeleton = skeleton::generate(&program, "wide");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for want in [
        "pub type Past = u64;\n",
        "pub const A: u64 = 5;\n",
        "pub const B: u64 = 18446744073709551615;\n",
        "pub const C: u64 = 9223372036854775808;\n",
        "pub const E: u64 = 8;\n",
        "#[repr(i64)]\npub enum Wide {",
        "    F = 5,\n",
        "    G = 3000000000,\n",
        "    H = 3000000001,\n",
        "    I = -1,\n",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
    assert_eq!(skeleton.notes, Vec::<String>::new());
}

/// Issue #160: a table of string literals the program only reads is a
/// constant whether or not it is declared `const`; one the program may
/// change is shared state, and one that is more than literals the model's,
/// each with its reason.
#[test]
fn string_tables_are_constants_unless_the_program_may_change_them() {
    const CHANGED: &str = "코드가 바꾸거나 바꿀 수 있는 포인터로 넘기는 문자열 표";
    // Rows have a Rust type of their own: a thread-local (issue #181).
    const ROWS: &str = "pub fn";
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
        (grid, "char *b = strchr(@[1], 'b'); *b = 'x';", Err(ROWS)),
        (
            grid,
            "char *end; strtol(@[1], &end, 10); *end = 'x';",
            Err(ROWS),
        ),
        (
            grid,
            "char *end; strtod(@[0], &end); *end = 'x';",
            Err(ROWS),
        ),
        (grid, "printf(\"%ld\", strtol(@[1], NULL, 10));", Ok(rows)),
        (
            grid,
            "char *b = memchr(@, 'b', sizeof @); *b = 'x';",
            Err(ROWS),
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
        (grid, "@[0][0] = 'x';", Err(ROWS)),
        (grid, "snprintf(@[0], 3, \"%s\", @[1]);", Err(ROWS)),
        (grid, "sprintf(@[0], \"x\");", Err(ROWS)),
        (grid, "strcpy(@[0], \"x\");", Err(ROWS)),
        (grid, "char *row = @[0]; row[0] = 'x';", Err(ROWS)),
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
        ("static char @[2][3];", "@[0][0] = 'x';", Err(ROWS)),
        (
            "static int *@[2] = {0};",
            "puts(@[0] ? \"a\" : \"b\");",
            Err("바뀌는 전역 변수"),
        ),
        (
            "static const char *const @[1][2] = {{\"a\", \"b\"}};",
            "puts(@[0][0]);",
            Err("규칙이 정하지 못하는 타입의 초기값"),
        ),
        (
            "static const struct { const char *name; } @[] = {{\"a\"}};",
            "puts(@[0].name);",
            Err("규칙이 정하지 못하는 타입의 초기값"),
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
            Err(ROWS) => {
                let signature = slot.and_then(|s| s.signature.as_deref());
                let want = format!("pub fn T{i}() -> [[u8; 3]; 2]");
                assert_eq!(signature, Some(want.as_str()), "{shown}");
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
            "shapes.c: upper의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 s(char *): 배열처럼 쓰는(첨자, 포인터 연산, ++/--, 배열을 받는 함수에 넘김, 지역 포인터에 담음) 포인터인데 길이 매개변수가 뒤따르지 않습니다: 길이를 모델이 정합니다",
            "shapes.c: peek의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 매개변수 p(const int *): 배열처럼 쓰는(첨자, 포인터 연산, ++/--, 배열을 받는 함수에 넘김, 지역 포인터에 담음) 포인터인데 길이 매개변수가 뒤따르지 않습니다: 길이를 모델이 정합니다",
        ]
    );
}

/// Issue #181: the constants of an enum without a name are constants of the
/// type C gives them: `int`, or the enum's own type for all of them when a
/// value goes past `int`.
#[test]
fn constants_of_an_unnamed_enum_keep_their_c_type_and_value() {
    let program = program_of(
        "enum { MAX = 100, NEXT, HALF = MAX / 2, LETTER = 'x', MINUS = -5 };
enum { TOP = 0x80000000, AFTER };
enum { DEEP = -3000000000, ZERO = 0 };
enum { ALL = 0xFFFFFFFFFFFFFFFF, SINGLE = 1 };
enum { ON, OFF } lamp = OFF;
struct token { enum { NUM = 7, OP } kind; enum { NONE = -1 } *next; struct { enum { IN } deep; } in; };
struct plain { enum { NO, YES } answer; };
static int items[MAX];
int main(void) {
    enum { LOCAL = 3 };
    struct plain p = {YES};
    return items[LOCAL] + lamp + p.answer + (int)sizeof(struct token);
}
",
    );
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let skeleton = skeleton::generate(&program, "constants");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for want in [
        "\n/// C `MAX`.\npub const MAX: i32 = 100;\n",
        "\npub const NEXT: i32 = 101;\n",
        "\npub const HALF: i32 = 50;\n",
        "\npub const LETTER: i32 = 120;\n",
        "\npub const MINUS: i32 = -5;\n",
        "\npub const TOP: u32 = 2147483648;\n",
        "\npub const AFTER: u32 = 2147483649;\n",
        "\npub const DEEP: i64 = -3000000000;\n",
        "\npub const ZERO: i64 = 0;\n",
        "\npub const ALL: u64 = 18446744073709551615;\n",
        "\npub const SINGLE: u64 = 1;\n",
        "\npub const OFF: i32 = 1;\n",
        "\npub const NUM: i32 = 7;\n",
        "\npub const OP: i32 = 8;\n",
        "\npub const NONE: i32 = -1;\n",
        "\npub const IN: i32 = 0;\n",
        // The variable and the field are the enum's integer.
        "\npub const LAMP: u32 = 1;\n",
        "pub struct Plain {\n    pub answer: u32,\n}",
        "\npub const ITEMS: [i32; 100] = [0; 100];\n",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
    assert!(!code.contains("LOCAL"), "{code}");
}

/// Issue #181: one value past `int` gives every constant of its enum the
/// enum's type, as GCC 13 and clang 20 do. clang 18 prints `int` for the
/// others, and computed `ONE - 2` as -1. The values are what GCC 14 prints.
#[test]
fn the_type_of_an_enum_constant_does_not_depend_on_the_clang() {
    let program = program_of(
        "enum { TOP = 0x80000000, ONE = 1, TWO };
enum { NOT_ONE = ~ONE, LEAST = TOP - 0x7fffffff };
enum { LOW = -1, HIGH = 0x80000000, BELOW = LOW - 1 };
enum { PLAIN = 5, LESS = PLAIN - 6 };
enum level : unsigned char { QUIET = 1, LOUD = 1 };
static const long minus = ONE - 2;
static const int narrow = ONE - 2;
static const long cast = (int)ONE - 2;
static const long negated = -ONE;
static const long flipped = ~TWO;
static const long halved = (ONE - 2) / 2;
static const long signed_wide = LOW + 0u;
static const double real = ONE - 2;
static const unsigned both = ONE | TOP;
static const long shifted = ONE << 31;
static const long by_one = 1 << ONE;
static const long widened = 1L - TWO;
static const long usual = PLAIN - 6;
static const long letter = (char)ONE - 'c';
int main(void) {
    return minus + narrow + cast + negated + flipped + halved + signed_wide + real + both + shifted
        + by_one + widened + usual + letter + LOUD + NOT_ONE + LEAST + HIGH + BELOW + LESS > 0;
}
",
    );
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let skeleton = skeleton::generate(&program, "types");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for want in [
        "pub const TOP: u32 = 2147483648;",
        "pub const ONE: u32 = 1;",
        "pub const TWO: u32 = 2;",
        "pub const NOT_ONE: u32 = 4294967294;",
        "pub const LEAST: u32 = 1;",
        "pub const LOW: i64 = -1;",
        "pub const HIGH: i64 = 2147483648;",
        // Within its enum `LOW` is still an `int`.
        "pub const BELOW: i64 = -2;",
        "pub const PLAIN: i32 = 5;",
        "pub const LESS: i32 = -1;",
        "pub type Level = u8;",
        "pub const QUIET: u8 = 1;",
        "pub const MINUS: i64 = 4294967295;",
        "pub const NARROW: i32 = -1;",
        "pub const CAST: i64 = -1;",
        "pub const NEGATED: i64 = 4294967295;",
        "pub const FLIPPED: i64 = 4294967293;",
        "pub const HALVED: i64 = 2147483647;",
        "pub const SIGNED_WIDE: i64 = -1;",
        "pub const REAL: f64 = 4294967295.0;",
        "pub const BOTH: u32 = 2147483649;",
        "pub const SHIFTED: i64 = 2147483648;",
        "pub const BY_ONE: i64 = 2;",
        "pub const WIDENED: i64 = -1;",
        "pub const USUAL: i64 = -1;",
        "pub const LETTER: i64 = -98;",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
    // An older compiler has them as `int`: said once for each such enum.
    let said: Vec<&str> = program
        .notes
        .iter()
        .filter_map(|note| note.split_once("의 타입은 ").map(|(named, _)| named))
        .collect();
    assert_eq!(
        said,
        [
            "main.c: enum 상수 LEAST",
            "main.c: enum 상수 LOW",
            "main.c: enum 상수 ONE",
        ],
        "{:#?}",
        program.notes
    );
}

/// Issue #181: an enum constant without a value has the type of the one
/// before it, or a wider one where it does not fit, up to the end of its
/// enum. `NEXT` had the type of its value, `unsigned int`, and `TWICE` was
/// 1705032706. The values are what GCC 14 prints.
#[test]
fn an_enum_constant_without_a_value_counts_on_in_the_type_before_it() {
    let program = program_of(
        "enum { BIG = 3000000000, NEXT, TWICE = NEXT * 2 };
enum { LOW = -3000000000, UP, SUM = UP * 2 };
enum { INT_LAST = 2147483647, LONG, LONGER = LONG * 2, MINUS = -LONG };
enum { UINT_LAST = 0xFFFFFFFF, ULONG, ULONGER = ULONG * 2 };
enum { UINT = 0xFFFFFFFE, STILL, WRAPS = STILL * 2, ZERO = STILL + 1 };
enum { BIT = 1L << 31, ABOVE, BOTH = ABOVE + ABOVE };
enum { OF_LONG = NEXT * 2, OF_UINT = STILL * 2, OF_ULONG = LONG * 2 };
enum { CHOSEN = 1 ? 3000000000 : 0, AFTER, DOUBLED = AFTER * 2 };
enum { SIZED = sizeof(int) * 800000000, COUNTED, LARGER = COUNTED * 2 };
enum : unsigned { FIXED = 1, HALF = (FIXED - 2) / 2, SAME = 1 ? FIXED : 0 };
int main(void) { return 0; }
",
    );
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let skeleton = skeleton::generate(&program, "counted");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for want in [
        "pub const BIG: u64 = 3000000000;",
        "pub const NEXT: u64 = 3000000001;",
        "pub const TWICE: u64 = 6000000002;",
        "pub const LOW: i64 = -3000000000;",
        "pub const UP: i64 = -2999999999;",
        "pub const SUM: i64 = -5999999998;",
        "pub const INT_LAST: i64 = 2147483647;",
        "pub const LONG: i64 = 2147483648;",
        "pub const LONGER: i64 = 4294967296;",
        "pub const MINUS: i64 = -2147483648;",
        "pub const UINT_LAST: u64 = 4294967295;",
        "pub const ULONG: u64 = 4294967296;",
        "pub const ULONGER: u64 = 8589934592;",
        "pub const UINT: u32 = 4294967294;",
        "pub const STILL: u32 = 4294967295;",
        "pub const WRAPS: u32 = 4294967294;",
        "pub const ZERO: u32 = 0;",
        "pub const BIT: u64 = 2147483648;",
        "pub const ABOVE: u64 = 2147483649;",
        "pub const BOTH: u64 = 4294967298;",
        "pub const OF_LONG: u64 = 6000000002;",
        "pub const OF_UINT: u64 = 4294967294;",
        "pub const OF_ULONG: u64 = 4294967296;",
        "pub const CHOSEN: u64 = 3000000000;",
        "pub const AFTER: u64 = 3000000001;",
        "pub const DOUBLED: u64 = 6000000002;",
        "pub const SIZED: u64 = 3200000000;",
        "pub const COUNTED: u64 = 3200000001;",
        "pub const LARGER: u64 = 6400000002;",
        "pub const FIXED: u32 = 1;",
        "pub const HALF: u32 = 2147483647;",
        "pub const SAME: u32 = 1;",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
}

/// Issue #181: a number that only clang gives, and that it may have computed
/// with another type than C gives a constant, is not taken: the model writes
/// the constants of that enum and the notes say why.
#[test]
fn an_enum_with_an_uncertain_value_is_left_to_the_model() {
    let program = program_of(
        "enum { TOP = 0x80000000, ONE = 1 };
enum { MAYBE = 1 ? ONE - 2 : 0 };
typedef enum { PAST = 0x7fffffffffffffff, MORE, SMALL = 1 } past_t;
enum { LATER = SMALL + 1 };
typedef enum { BELOW = -1, HIGH = 0x8000000000000000 } wide_t;
static const long used = SMALL;
static const long cast = (past_t)-1;
static const wide_t both = HIGH;
int main(void) { return used + cast + both + LATER + MAYBE > 0; }
",
    );
    let skeleton = skeleton::generate(&program, "uncertain");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for name in ["PAST", "MORE", "SMALL", "LATER", "BELOW", "HIGH"] {
        let note = format!(
            "main.c: 전역 변수 {name}의 타입과 초기값은 모델이 정합니다: 리터럴이 아닌 초기값(값이나 타입을 확인할 수 없는 enum 상수)"
        );
        assert!(
            skeleton.notes.contains(&note),
            "{note}\n{:#?}",
            skeleton.notes
        );
        assert!(!code.contains(&format!("pub const {name}:")), "{code}");
    }
    for name in ["USED", "CAST"] {
        let slot = format!("pub fn {name}() -> i64 {{\n    todo!()");
        assert!(code.contains(&slot), "{slot}\n---\n{code}");
    }
    // No 64-bit type holds both values; the low bits of `HIGH` are not it.
    assert!(!code.contains("pub const BOTH"), "{code}");
    // 4294967295 with a clang that has `ONE` as an `unsigned int`, the
    // model's with an older one, which computes -1.
    assert!(!code.contains("pub const MAYBE: i32"), "{code}");
}

/// Issue #181: the model gets the whole text of such an enum with its first
/// constant only. In each of 3,000 it made 60 MB of 20 KB.
#[test]
fn the_text_of_an_uncertain_enum_is_in_the_program_once() {
    let names: String = (0..3000).map(|i| format!(", C{i}")).collect();
    let program = program_of(&format!(
        "enum {{ LOW = -1, HIGH = 0x8000000000000000{names} }};\nint main(void) {{ return 0; }}\n"
    ));
    let sources: Vec<&str> = module(&program, "main.c")
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Const(c) => Some(c.snippet.source.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(sources.len(), 3002);
    assert!(sources[0].starts_with("enum { LOW") && sources[0].contains("C2999"));
    assert_eq!(sources[1], "HIGH = 0x8000000000000000");
    assert_eq!(sources[3001], "C2999");
    let ir = serde_json::to_string(&program).unwrap();
    assert!(ir.len() < 3_000_000, "{}", ir.len());
}

/// Issue #181: the constants of an enum are items of their module, so a
/// struct of the same name takes another; it was left out.
#[test]
fn a_struct_may_have_the_name_of_an_enum_constant() {
    let program = program_of(
        "enum { limit = 6, Tag };
struct limit { int lo, hi; };
static int span(struct limit l) { return l.hi - l.lo + limit + Tag; }
int main(void) { struct limit l = {1, 2}; return span(l); }
",
    );
    let skeleton = skeleton::generate(&program, "tags");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for want in [
        "pub const LIMIT: i32 = 6;",
        "pub struct LimitStruct {\n    pub lo: i32,\n    pub hi: i32,\n}",
        "fn span(mut l: LimitStruct) -> i32 {",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
}

/// Issue #235: the refused `scanf` format went into the reason whole, once
/// for each call, so 402 KB of C gave a report of 40 MB.
#[test]
fn a_long_text_of_the_program_is_cut_in_a_reason() {
    let program = program_of(&format!(
        "#include <stdio.h>
int main(void) {{
    int n = 0;
    scanf(\"%{0}\", &n);
    return fopen(\"a\", \"r{0}\") == 0;
}}
",
        "#".repeat(4000)
    ));
    let reasons: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.construct.as_str())
        .collect();
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    for (reason, start) in reasons.iter().zip([
        "standard library function outside the v1 runtime (scanf with %###",
        "file operation outside the v1 range (fopen mode r###",
    ]) {
        assert!(reason.starts_with(start), "{reason}");
        assert!(reason.ends_with("#..."), "{reason}");
        assert_eq!(reason.len(), 303);
    }
}

/// Issue #235: a cast to an enum converts to the integer type C keeps the
/// enum in, `unsigned int` without a negative member; the value went on as
/// it was. The values are what GCC 14 prints.
#[test]
fn a_cast_to_an_enum_converts_to_its_integer_type() {
    let program = program_of(
        "#include <limits.h>
#include <stdatomic.h>
typedef enum { ONE = 1, FOUR = 4 } hue_t;
typedef hue_t shade;
enum sign { MINUS = -1, PLUS = 1 };
typedef enum { NEG = -1, TOP = 0x80000000 } both_t;
enum level : unsigned char { LOW = 1 };
enum { V = ((long long)SHRT_MIN) + ((hue_t)SCHAR_MIN) };
enum { ON, OFF } lamp = OFF;
static const long direct = (hue_t)-1;
static const long by_alias = (shade)-1;
static const long with_sign = (enum sign)-1;
static const long wide = (both_t)-1;
static const long fixed = (enum level)-1;
static const long negated = -(hue_t)1;
static const long truth = (_Bool)5 - 2;
static const double real = (hue_t)-1;
static const hue_t member = (hue_t)4;
static const long outside = (memory_order)-1;
int main(void) {
    return V + lamp + direct + by_alias + with_sign + wide + fixed + negated + truth + real + member + outside > 0;
}
",
    );
    let skeleton = skeleton::generate(&program, "casts");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for want in [
        "pub const V: u32 = 4294934400;",
        "pub const LAMP: u32 = 1;",
        "pub const DIRECT: i64 = 4294967295;",
        "pub const BY_ALIAS: i64 = 4294967295;",
        "pub const WITH_SIGN: i64 = -1;",
        "pub const WIDE: i64 = -1;",
        "pub const FIXED: i64 = 255;",
        "pub const NEGATED: i64 = 4294967295;",
        "pub const TRUTH: i64 = -1;",
        "pub const REAL: f64 = 4294967295.0;",
        "pub const MEMBER: HueT = HueT::Four;",
        // The enum of a system header: the value is the model's.
        "pub fn OUTSIDE() -> i64 {\n    todo!()",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
}

/// Issue #285: the constant after the largest `__int128` was counted past the
/// end of the number that holds it, and one past that was read as 0. No
/// 64-bit type has these values, so the model writes them; the enum after
/// them is read as ever.
#[test]
fn enum_constants_as_wide_as_an_int128_are_left_to_the_model() {
    let program = program_of(
        "enum huge { TOP = (__int128)(~(unsigned __int128)0 >> 1), NEXT };
enum last { END = (__int128)(~(unsigned __int128)0 >> 1) };
enum whole { ALL = ~(unsigned __int128)0, MORE };
enum near { LOW = 1, HIGH };
int main(void) { return LOW + HIGH; }
",
    );
    let items = &module(&program, "main.c").items;
    let known: Vec<(&str, bool)> = items
        .iter()
        .filter_map(|item| match item {
            Item::Const(c) => Some((c.name.as_str(), c.literal.is_some())),
            _ => None,
        })
        .collect();
    let unknown = ["TOP", "NEXT", "END", "ALL", "MORE"].map(|name| (name, false));
    assert_eq!(known, unknown);
    let near = items.iter().find_map(|item| match item {
        Item::Enum(e) if e.name == "near" => Some(e),
        _ => None,
    });
    let values: Vec<(&str, Option<i64>)> = near
        .expect("a Rust enum")
        .members
        .iter()
        .map(|m| (m.name.as_str(), m.value.as_ref().and_then(|v| v.as_i64())))
        .collect();
    assert_eq!(values, [("LOW", Some(1)), ("HIGH", Some(2))]);
}

/// Issue #181: a name is the one its own file declares: a `struct entry`, a
/// typedef struct, or a typedef enum of another `.c` file is another type.
#[test]
fn two_files_may_declare_a_type_of_the_same_name() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "shared.h",
            "struct list;
struct list *start(void);
typedef struct { int both; } common;
int run(int n);
",
        ),
        (
            "a.c",
            "#include \"shared.h\"
typedef enum { OK, BAD } status;
struct entry { int id; double cost; };
typedef struct { int x; } point;
struct list { int head; };
static status check(int n) { return n > 3 ? BAD : OK; }
static double cost(struct entry e) { return e.cost * e.id; }
static int px(point p) { return p.x; }
static int both(common c) { return c.both; }
int run(int n) { struct entry e = {n, 1.5}; point p = {n}; common c = {1}; return check(n) + (int)cost(e) + px(p) + both(c); }
",
        ),
        (
            "main.c",
            "#include \"shared.h\"
typedef enum { LOW = 1, HIGH } status;
struct entry { char name[4]; int n; };
typedef struct { double y; int z; } point;
static status level(int n) { return n > 3 ? HIGH : LOW; }
static int count(const struct entry *e) { return e->n; }
static double py(point p) { return p.y + p.z; }
static int both(common c) { return c.both; }
int main(void) { struct entry e = {\"b\", 7}; point p = {0.5, 2}; common c = {2}; return run(1) + level(5) + count(&e) + (int)py(p) + both(c); }
",
        ),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let skeleton = skeleton::generate(&program, "twice");
    let files = skeleton.render_alone().files;
    let (a, main) = (&files["src/a.rs"], &files["src/main_c.rs"]);
    for (code, want) in [
        (
            a,
            "pub enum Status {\n    /// C `OK`.\n    Ok = 0,\n    /// C `BAD`.\n    Bad = 1,\n}",
        ),
        (
            a,
            "pub struct Entry {\n    pub id: i32,\n    pub cost: f64,\n}",
        ),
        (a, "pub struct Point {\n    pub x: i32,\n}"),
        (a, "fn check(mut n: i32) -> Status {"),
        (a, "fn cost(mut e: Entry) -> f64 {"),
        (a, "fn px(mut p: Point) -> i32 {"),
        (
            main,
            "pub enum Status {\n    /// C `LOW`.\n    Low = 1,\n    /// C `HIGH`.\n    High = 2,\n}",
        ),
        (
            main,
            "pub struct Entry {\n    pub name: [u8; 4],\n    pub n: i32,\n}",
        ),
        (
            main,
            "pub struct Point {\n    pub y: f64,\n    pub z: i32,\n}",
        ),
        (main, "fn level(mut n: i32) -> Status {"),
        (main, "fn count(mut e: &Entry) -> i32 {"),
        (main, "fn py(mut p: Point) -> f64 {"),
        (main, "fn both(mut c: Common) -> i32 {"),
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
    // Only what a header shows comes from another module.
    let uses: Vec<&str> = main
        .lines()
        .filter(|l| l.starts_with("use crate::"))
        .collect();
    let imported = uses.join("\n");
    assert!(imported.contains("Common"), "{imported}");
    for own in ["Status", "Entry", "Point"] {
        assert!(!imported.contains(own), "{own}\n{imported}");
    }
}

/// Issue #235: a header that only names a type (`typedef struct node node;`)
/// leaves open whose it is. A file's own definition wins and is not imported
/// next to it (`E0255`), one definition in the program is the type, and a
/// file that sees none of two gets no type but the names of both files.
#[test]
fn a_type_a_header_only_names_is_the_one_the_file_defines() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "list.h",
            "typedef struct node node;
typedef struct single single;
typedef struct { int both; } common;
typedef int num;
int first(const node *n);
int make(void);
",
        ),
        (
            "tree.h",
            "typedef struct node node;
struct single;
typedef int num;
int depth(const node *n);
",
        ),
        (
            "list.c",
            "#include \"list.h\"
struct node { int value; int weight; };
struct single { int one; };
int first(const node *n) { return n->value * n->weight; }
int make(void) { node n = {2, 3}; return first(&n); }
",
        ),
        (
            "tree.c",
            "#include \"list.h\"
#include \"tree.h\"
struct node { char name[4]; double depth; };
int depth(const node *n) { return (int)n->depth; }
",
        ),
        // `main.c` reads the first of these and not the second.
        ("own.h", "struct leaf { int own; };\n"),
        (
            "leaf.c",
            "struct leaf { double other; };\ndouble other(struct leaf l) { return l.other; }\n",
        ),
        (
            "main.c",
            "#include \"list.h\"
#include \"tree.h\"
#include \"own.h\"
static int again(const node *n) { return first(n) + depth(n); }
static int pass(const struct single *s) { return s == s; }
static int leaf(struct leaf l) { return l.own; }
static num both(common c) { return c.both; }
int main(void) { struct leaf l = {1}; common c = {2}; return leaf(l) + both(c) + (make() ? 0 : again(0) + pass(0)); }
",
        ),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let skeleton = skeleton::generate(&program, "named");
    let files = skeleton.render_alone().files;
    // The types a file imports.
    let types = |file: &str| -> Vec<&str> {
        let lines = files[file].lines().filter(|l| l.starts_with("use crate::"));
        let names = lines.filter_map(|l| l.split_once('{')?.1.strip_suffix("};"));
        names
            .flat_map(|names| names.split(", "))
            .filter(|name| name.starts_with(|c: char| c.is_ascii_uppercase()))
            .collect()
    };
    let (tree, main) = (&files["src/tree.rs"], &files["src/main_c.rs"]);
    for (code, want) in [
        (
            tree,
            "pub struct Node {\n    pub name: [u8; 4],\n    pub depth: f64,\n}",
        ),
        (tree, "pub fn depth(mut n: &Node) -> i32 {"),
        (main, "fn pass(mut s: &Single) -> i32 {"),
        (main, "fn leaf(mut l: Leaf) -> i32 {"),
        (main, "fn both(mut c: Common) -> Num {"),
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
    // `tree.h` has a `Num` of its own.
    assert_eq!(types("src/tree.rs"), ["Common", "Single"]);
    // One `Num` of the two headers', and no `Node`.
    assert_eq!(types("src/main_c.rs"), ["Common", "Num", "Single", "Leaf"]);
    let again = skeleton.slots.iter().find(|s| s.ts_name == "again");
    let again = again.unwrap();
    assert_eq!(again.signature, None);
    let why = again.unmapped.as_deref().unwrap();
    assert!(
        why.contains("node(정의가 list.c, tree.c에 따로 있음)"),
        "{why}"
    );
}

/// Review of PR #264: `main.c` reads the header that names `struct node`,
/// and so does the file that defines it. A `struct node` that a third file
/// keeps to itself is another type, not a second answer.
#[test]
fn a_type_a_header_names_is_the_one_of_the_file_that_reads_the_header() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "types.h",
            "typedef struct node node;\nstruct edge;\nint first(const node *n);\nint last(const struct edge *e);\n",
        ),
        (
            "list.c",
            "#include \"types.h\"
struct node { int value; };
struct edge { int to; };
int first(const node *n) { return n->value; }
int last(const struct edge *e) { return e->to; }
",
        ),
        (
            "tree.c",
            "struct node { double depth; };
struct edge { double weight; };
double depth(struct node n, struct edge e) { return n.depth + e.weight; }
",
        ),
        (
            "main.c",
            "#include \"types.h\"
static int again(const node *n) { return first(n); }
static int twice(const struct edge *e) { return last(e); }
int main(void) { return again(0) + twice(0); }
",
        ),
    ] {
        fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let skeleton = skeleton::generate(&program, "announced");
    let files = skeleton.render_alone().files;
    let main = &files["src/main_c.rs"];
    for want in [
        "use crate::list::{Edge, Node};",
        "fn again(mut n: &Node) -> i32",
        "fn twice(mut e: &Edge) -> i32",
    ] {
        assert!(main.contains(want), "{want}\n{main}");
    }
    let tree = &files["src/tree.rs"];
    assert!(tree.contains("pub depth: f64"), "{tree}");
}

/// Issue #279: a header that is read after two others has the `num` of
/// either, and took the first. The same type twice is no question.
#[test]
fn a_name_with_two_meanings_is_left_to_the_model() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "a.h",
            "typedef int num;\ntypedef long size;\ntypedef enum { A } kind;\n",
        ),
        (
            "b.h",
            "typedef long long num;\ntypedef long size;\ntypedef enum { B } kind;\n",
        ),
        (
            "common.h",
            "static inline int one(num n) { return n > 0; }
static inline int two(size n) { return n > 0; }
static inline int three(kind k) { return k == 0; }
",
        ),
        (
            "first.c",
            "#include \"a.h\"
#include \"common.h\"
int first(num n) { return one(n) + two(1) + three(A); }
",
        ),
        (
            "main.c",
            "#include \"b.h\"
#include \"common.h\"
int first(int n);
int main(void) { return one(3) + first(2) + three(B); }
",
        ),
    ] {
        fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let skeleton = skeleton::generate(&program, "meanings");
    let why = |name: &str| {
        let slot = skeleton.slots.iter().find(|s| s.ts_name == name).unwrap();
        slot.unmapped.clone()
    };
    for (name, text) in [("one", "num"), ("three", "kind")] {
        let why = why(name).unwrap_or_default();
        let want = format!("{text}(정의가 a.h, b.h에 따로 있음)");
        assert!(why.contains(&want), "{name}: {why}");
    }
    assert_eq!((why("two"), why("first")), (None, None));
}

/// Issue #279: the reason names files, whose paths may be long, once for
/// each field.
#[test]
fn a_long_path_is_cut_in_a_reason() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, source: &str| {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    };
    let deep = vec!["d".repeat(100); 4].join("/");
    for part in ["a", "b"] {
        write(
            &format!("{deep}/{part}.c"),
            "struct node { int one; };
int own(struct node *n);
",
        );
    }
    write(
        "main.c",
        "struct node;
struct pair { struct node *left, *right; };
int main(void) { struct pair p = {0, 0}; return p.left == p.right; }
",
    );
    let program = extract_c(dir.path(), None).unwrap();
    let Some(Item::Interface(pair)) = module(&program, "main.c").items.first() else {
        panic!("{program:#?}");
    };
    for field in &pair.fields {
        let Type::CPointer { target, .. } = &field.ty else {
            panic!("{field:?}");
        };
        let Type::Other { text } = target.as_ref() else {
            panic!("{field:?}");
        };
        assert!(text.starts_with("struct node(정의가 ddd"), "{text}");
        assert_eq!((text.len(), text.ends_with("...")), (303, true), "{text}");
    }
}

/// Issue #235: two headers may each define a struct of one name; a file has
/// the one of the header it reads, and imported both (`E0252`).
#[test]
fn a_file_has_the_struct_of_the_header_it_reads() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "list.h",
            "struct node { int value; int next; };
enum { MAX = 4 };
int list_sum(void);
",
        ),
        (
            "tree.h",
            "struct node { double weight; int left, right; };
enum { MAX = 8 };
double tree_sum(void);
",
        ),
        (
            "alist.c",
            "#include \"list.h\"
static struct node pool[MAX] = {{1, 2}, {3, 4}};
int list_sum(void) { pool[0].value++; return pool[0].value + pool[1].next; }
",
        ),
        (
            "btree.c",
            "#include \"tree.h\"
static struct node pool[MAX] = {{1.5, 2, 3}, {.weight = 4}};
double tree_sum(void) { pool[0].weight++; return pool[0].weight + pool[1].left; }
",
        ),
        (
            "main.c",
            "#include \"list.h\"
double tree_sum(void);
int main(void) { return list_sum() + (int)tree_sum(); }
",
        ),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let skeleton = skeleton::generate(&program, "headers");
    let files = skeleton.render_alone().files;
    for (file, own, other, first) in [
        ("src/alist.rs", "list", "tree", "Node { value: 1, next: 2 }"),
        (
            "src/btree.rs",
            "tree",
            "list",
            "Node { weight: 1.5, left: 2, right: 3 }",
        ),
    ] {
        let code = &files[file];
        let imported = |module: &str| {
            code.lines()
                .filter(|l| l.starts_with(&format!("use crate::{module}::")))
                .any(|l| l.contains("Node"))
        };
        assert!(imported(own) && !imported(other), "{file}\n---\n{code}");
        assert!(code.contains(first), "{first}\n---\n{code}");
    }
}

/// Issue #316: C has a `struct point` and a `Point` side by side, Rust calls
/// both `Point`. A header names the type and another file has its fields:
/// the module that declares one took the other in too (`E0255`), and a file
/// that reads both headers took both (`E0252`).
#[test]
fn two_types_a_module_sees_have_two_rust_names() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "shape.h",
            "typedef struct point Point;\nint width(const Point *p);\n",
        ),
        (
            "polar.c",
            "#include \"shape.h\"
struct point { int x; int y; };
int width(const Point *p) { return p->x; }
",
        ),
        ("names.h", "typedef struct token Token;\n"),
        ("token.h", "struct token { int kind; };\n"),
        (
            "main.c",
            "#include \"names.h\"
#include \"shape.h\"
#include \"token.h\"
static int kind(Token t) { return t.kind; }
static int also(struct token t) { return t.kind; }
int main(void) { struct token t = {1}; return kind(t) + also(t) + width(0); }
",
        ),
        // A `Point` no other file sees keeps its name.
        (
            "zero.c",
            "struct point { double at; };
double at(struct point p) { return p.at; }
",
        ),
    ] {
        fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let files = skeleton::generate(&program, "named").render_alone().files;
    for (file, wants) in [
        (
            "src/shape.rs",
            ["use crate::polar::{Point};\n", "pub type Point2 = Point;\n"],
        ),
        (
            "src/polar.rs",
            [
                "pub struct Point {\n    pub x: i32,\n    pub y: i32,\n}",
                "pub fn width(mut p: &Point2) -> i32 {",
            ],
        ),
        (
            "src/main_c.rs",
            [
                "fn kind(mut t: Token) -> i32 {",
                "fn also(mut t: Token2) -> i32 {",
            ],
        ),
        (
            "src/zero.rs",
            [
                "pub struct Point {\n    pub at: f64,\n}",
                "pub fn at(mut p: Point) -> f64 {",
            ],
        ),
    ] {
        let code = &files[file];
        for want in wants {
            assert!(code.contains(want), "{file}: {want}\n---\n{code}");
        }
    }
    // One name, one type in every module.
    for (file, code) in &files {
        let mut names: Vec<&str> = Vec::new();
        for line in code.lines() {
            if let Some((_, list)) = line
                .strip_prefix("use crate::")
                .and_then(|l| l.split_once("::{"))
            {
                names.extend(list.trim_end_matches("};").split(", "));
            }
            for kind in ["pub type ", "pub struct "] {
                let rest = line.strip_prefix(kind);
                names.extend(rest.and_then(|r| r.split(' ').next()));
            }
        }
        let distinct: std::collections::BTreeSet<&&str> = names.iter().collect();
        assert_eq!(
            distinct.len(),
            names.len(),
            "{file}: {names:?}\n---\n{code}"
        );
    }
}

/// Issue #242: C tells `n` from `N` and `isEmpty` from `is_empty`, which are
/// one name in Rust. Fields of a struct (`E0124`), parameters of a function
/// (`E0415`) and what a module declares or takes from two headers (`E0252`)
/// get numbers. The one C writes as Rust does keeps its name, whatever the
/// order: the model calls what the C code calls `is_empty` by that name. A
/// file's own `twice` hides that of another file, as in C. A variable that
/// changes has its number in its thread-local: `Count` of `main.c` and
/// `count` of a header were one, with no error where a file has both.
#[test]
fn c_names_that_are_one_in_rust_get_numbers() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "left.h",
            "extern const int maxSize;\nextern int count;\nint isEmpty(int n);\n",
        ),
        (
            "left.c",
            "#include \"left.h\"
const int maxSize = 3;
int count = 7;
static int Twice(int n) { return n + n; }
int isEmpty(int n) { return Twice(n) > maxSize; }
int twice(int n) { return 2 * n; }
",
        ),
        (
            "right.h",
            "extern const int MAX_SIZE;\nint is_empty(int n);\n",
        ),
        (
            "right.c",
            "#include \"right.h\"
const int MAX_SIZE = 4;
static int total, Total;
int is_empty(int n) { total++; Total += 2; return n == total + Total; }
",
        ),
        (
            "main.c",
            "#include \"left.h\"
#include \"right.h\"
struct size { int N; int n; int type; int Type; int type2; };
static const struct size unit = {1, 2, 3, 4, 5};
static int Count = 8;
static int area(struct size s, int W, int w) { return s.n * w + s.N * W; }
static int twice(int n) { return n * 2; }
int main(int n, char **N)
{
    Count += count++;
    return area(unit, n, N[0][0]) + twice(n) + isEmpty(maxSize) + is_empty(MAX_SIZE);
}
",
        ),
    ] {
        fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let skeleton = skeleton::generate(&program, "named");
    let files = skeleton.render_alone().files;
    for (file, wants) in [
        (
            "src/main_c.rs",
            &[
                "use crate::left::{COUNT_STATE, MAX_SIZE2, is_empty2};\n",
                "use crate::right::{MAX_SIZE, is_empty};\n",
                "pub struct Size {
    /// C `N`.
    pub n2: i32,
    pub n: i32,
    pub r#type: i32,
    /// C `Type`.
    pub type3: i32,
    pub type2: i32,
}
",
                "pub const UNIT: Size = Size { n2: 1, n: 2, r#type: 3, type3: 4, type2: 5 };\n",
                "    /// `Count`, which functions change. Read it with `COUNT2_STATE.with_borrow(",
                "    pub static COUNT2_STATE: std::cell::RefCell<i32> = std::cell::RefCell::new(COUNT2());\n",
                "pub fn COUNT2() -> i32 {\n    8\n}",
                "fn area(mut s: Size, mut w2: i32, mut w: i32) -> i32 {",
                "fn twice(mut n: i32) -> i32 {",
                "pub fn main(mut n: i32, mut n2: &[Vec<u8>]) -> i32 {",
            ][..],
        ),
        (
            "src/left.rs",
            &[
                "pub const MAX_SIZE2: i32 = 3;\n",
                "    pub static COUNT_STATE: std::cell::RefCell<i32> = std::cell::RefCell::new(COUNT());\n",
                "fn twice2(mut n: i32) -> i32 {",
                "pub fn is_empty2(mut n: i32) -> i32 {",
                "pub fn twice(mut n: i32) -> i32 {",
            ],
        ),
        (
            "src/right.rs",
            &[
                "pub const MAX_SIZE: i32 = 4;\n",
                "    pub static TOTAL_STATE: std::cell::RefCell<i32> = std::cell::RefCell::new(TOTAL());\n",
                "    pub static TOTAL2_STATE: std::cell::RefCell<i32> = std::cell::RefCell::new(TOTAL2());\n",
                "pub fn is_empty(mut n: i32) -> i32 {",
            ],
        ),
    ] {
        let code = &files[file];
        for want in wants {
            assert!(code.contains(want), "{file}: {want}\n---\n{code}");
        }
    }
    // The prompts say which C function a number is for, and nothing of a
    // name without one.
    let outline = skeleton.outline(&skeleton::Filled::default());
    for want in [
        "pub fn is_empty2(mut n: i32) -> i32 { ... } // C `isEmpty`\n",
        "pub fn is_empty(mut n: i32) -> i32 { ... }\n",
    ] {
        assert!(outline.contains(want), "{want}\n---\n{outline}");
    }
}

/// Issue #316: letters without capitals. The number was put into the name of
/// a thread-local only for a function in capitals, and naming the variables
/// never ended.
#[test]
fn c_variables_without_capitals_get_numbers() {
    for (names, functions) in [
        (["값", "값_"], ["값", "값2"]),
        (["값", "_값"], ["값", "값2"]),
        (["값", "값_STATE"], ["값", "값_STATE2"]),
        (["값_STATE", "값"], ["값_STATE", "값2"]),
        (["n", "값"], ["N", "값"]),
    ] {
        let [a, b] = names;
        let dir = tempfile::tempdir().unwrap();
        let source = format!(
            "static int {a} = 1;\nstatic int {b} = 2;\nint main(void) {{ {a}++; {b} += 2; return {a} + {b}; }}\n"
        );
        fs::write(dir.path().join("main.c"), source).unwrap();
        let program = extract_c(dir.path(), None).unwrap();
        let skeleton = skeleton::generate(&program, "letters");
        let code = &skeleton.render_alone().files["src/main_c.rs"];
        for (name, function) in names.iter().zip(functions) {
            let state = format!("{function}_STATE");
            for want in [
                format!(
                    "    /// `{name}`, which functions change. Read it with `{state}.with_borrow("
                ),
                format!(
                    "    pub static {state}: std::cell::RefCell<i32> = std::cell::RefCell::new({function}());\n"
                ),
                format!("pub fn {function}() -> i32 {{\n"),
            ] {
                assert_eq!(code.matches(&want).count(), 1, "{want}\n---\n{code}");
            }
            let slot = skeleton.slot(&format!("main_c::{function}")).unwrap();
            assert_eq!(slot.state_name(), state);
        }
    }
}

/// Issue #316: a file can use a name that no header it reads itself
/// defines: one of a header's header, one whose definition is in a `.c` of
/// another name, and one it declares itself. `count` of the C code was then
/// the file's own `Count`, with no error.
#[test]
fn c_names_read_through_any_declaration_get_numbers() {
    const MAIN: &str = "static int Count = 8;
static int isEmpty(int n) { return n + 1; }
int main(void) { Count++; count += 2; return is_empty(Count) + isEmpty(count); }
";
    const LEFT: &str = "int count = 7;\nint is_empty(int n) { return n == 0; }\n";
    const DECLARED: &str = "extern int count;\nint is_empty(int n);\n";
    let main = |start: &str| format!("{start}{MAIN}");
    let own = |text: &str| text.to_string();
    for (at, files) in [
        (
            "left",
            vec![
                ("left.h", own(DECLARED)),
                ("left.c", format!("#include \"left.h\"\n{LEFT}")),
                ("all.h", own("#include \"left.h\"\n")),
                ("main.c", main("#include \"all.h\"\n")),
            ],
        ),
        (
            "defs",
            vec![
                ("all.h", own(DECLARED)),
                ("defs.c", format!("#include \"all.h\"\n{LEFT}")),
                ("main.c", main("#include \"all.h\"\n")),
            ],
        ),
        (
            "defs",
            vec![("defs.c", own(LEFT)), ("main.c", main(DECLARED))],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        for (name, source) in &files {
            fs::write(dir.path().join(name), source).unwrap();
        }
        let program = extract_c(dir.path(), None).unwrap();
        let skeleton = skeleton::generate(&program, "declared");
        let rendered = skeleton.render_alone().files;
        for (file, wants) in [
            (
                format!("src/{at}.rs"),
                [
                    "    /// `count`, which functions change. Read it with `COUNT_STATE.with_borrow(",
                    "pub fn is_empty(mut n: i32) -> i32 {",
                ],
            ),
            (
                "src/main_c.rs".to_string(),
                [
                    "    /// `Count`, which functions change. Read it with `COUNT2_STATE.with_borrow(",
                    "fn is_empty2(mut n: i32) -> i32 {",
                ],
            ),
        ] {
            for want in wants {
                let code = &rendered[&file];
                assert!(code.contains(want), "{file}: {want}\n---\n{code}");
            }
        }
        let outline = skeleton.outline(&skeleton::Filled::default());
        let want = "fn is_empty2(mut n: i32) -> i32 { ... } // C `isEmpty`\n";
        assert!(outline.contains(want), "{want}\n---\n{outline}");
    }
}

/// Issue #316: a variable of a typedef read through another header starts as
/// `PointS { .. }`, the struct behind it, which the module did not import
/// (E0422). So do a struct in a struct, and an enum.
#[test]
fn the_structs_of_a_first_value_are_imported() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "common.h",
            "enum kind { NONE, SOME };
struct inner { enum kind kind; int n[2]; };
typedef struct outer_s { struct inner inner; int x; } outer;
typedef outer again;
",
        ),
        (
            "draw.h",
            "#include \"common.h\"\nint draw(const outer *o);\n",
        ),
        (
            "draw.c",
            "#include \"draw.h\"\nint draw(const outer *o) { return o->x; }\n",
        ),
        (
            "main.c",
            "#include \"draw.h\"
static again o = {{SOME, {1, 2}}, 3};
int main(void) { o.x++; return draw(&o); }
",
        ),
    ] {
        fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let files = skeleton::generate(&program, "values").render_alone().files;
    let main = &files["src/main_c.rs"];
    for want in [
        "use crate::common::{Again, Inner, Kind, OuterS};\n",
        "    OuterS { inner: Inner { kind: Kind::Some, n: [1, 2] }, x: 3 }\n",
    ] {
        assert!(main.contains(want), "{want}\n---\n{main}");
    }
}

/// Issue #316: an `extern` declaration with a comment above it, or with an
/// attribute, was read as the definition: the variable came twice, once
/// zero, and the `use` of one of them did not build (E0252).
#[test]
fn a_documented_extern_declaration_defines_nothing() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "limits_of.h",
            "/** The most rows. */
extern const int MAX_ROWS;
/** The rows read. */
extern int rows __attribute__((aligned(16)));
",
        ),
        (
            "rows.c",
            "#include \"limits_of.h\"\nconst int MAX_ROWS = 40;\nint rows = 2;\n",
        ),
        (
            "main.c",
            "#include \"limits_of.h\"\nint main(void) { return ++rows > MAX_ROWS; }\n",
        ),
    ] {
        fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let variables: Vec<(&str, &str)> = program
        .modules
        .iter()
        .flat_map(|m| m.items.iter().map(|i| (m.file.as_str(), i)))
        .filter(|(_, i)| matches!(i, Item::Const(_)))
        .map(|(file, i)| (file, i.name()))
        .collect();
    assert_eq!(variables, [("rows.c", "MAX_ROWS"), ("rows.c", "rows")]);
}

/// Issue #181: an enum whose values the program combines as bits, or that
/// has two names for one value, is the integer it is in C, with its
/// constants; any other stays a Rust enum.
#[test]
fn an_enum_whose_values_are_combined_is_an_integer() {
    // `@` numbers the names. Its declaration, what a function does with it,
    // and whether it becomes an integer (of which type).
    let perm = "typedef enum { R@ = 1, W@ = 2, X@ = 4 } perm@;";
    let mode = "enum mode@ { T@ = 1 << 0, B@ = 1 << 1 };";
    let cases: Vec<(&str, &str, Option<&str>)> = vec![
        (perm, "perm@ p = R@ | W@; return p;", Some("u32")),
        (perm, "perm@ p = 0; p |= n; return p;", Some("u32")),
        (perm, "perm@ p = n; return p & 1;", Some("u32")),
        (
            perm,
            "perm@ p = R@, q = W@; return (p & q) == q;",
            Some("u32"),
        ),
        (perm, "return n & W@;", Some("u32")),
        (perm, "return n & ~(X@);", Some("u32")),
        (perm, "return n ^ (n ? R@ : 0);", Some("u32")),
        (perm, "return (int)R@ | n;", Some("u32")),
        (mode, "return T@ | B@;", Some("u32")),
        (mode, "enum mode@ m = T@; return m & 1;", Some("u32")),
        (
            "typedef enum { A@, B@ = 0 } same@;",
            "return A@;",
            Some("u32"),
        ),
        (
            "typedef enum { L@ = -1, M@ = 1 } sign@;",
            "return L@ | M@;",
            Some("i32"),
        ),
        (
            "typedef enum { G@ = 4294967296, H@ = 1 } wide@;",
            "return (G@ | H@) != 0;",
            Some("u64"),
        ),
        // Compared, counted, shifted, indexed with, or combined after a
        // comparison: one of the values.
        (perm, "perm@ p = R@; return p == R@ || p == W@;", None),
        (perm, "return (n == R@) | (n == W@);", None),
        (perm, "return W@ + 1 + (1 << R@);", None),
        (perm, "return !R@ && -W@ < n;", None),
        (mode, "enum mode@ m = n ? T@ : B@; return m;", None),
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
    let program = program_of(&source);
    let skeleton = skeleton::generate(&program, "flags");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for (i, (declared, used, want)) in cases.iter().enumerate() {
        let shown = format!("{i}: {declared} {used}\n{code}");
        let name = match declared {
            d if d.contains("perm@") => "Perm",
            d if d.contains("mode@") => "Mode",
            d if d.contains("same@") => "Same",
            d if d.contains("sign@") => "Sign",
            _ => "Wide",
        };
        assert_eq!(
            code.contains(&format!("pub enum {name}{i} {{")),
            want.is_none(),
            "{shown}"
        );
        if let Some(int) = want {
            assert!(
                code.contains(&format!("pub type {name}{i} = {int};\n")),
                "{shown}"
            );
        }
    }
    for want in [
        "/// C `enum perm0`, an integer as in C: a Rust enum cannot hold combined or equal values.\npub type Perm0 = u32;\n",
        "\n/// C `R0`.\npub const R0: i32 = 1;\n",
        "\npub const X0: i32 = 4;\n",
        "\npub const B8: i32 = 2;\n",
        "\npub const A10: i32 = 0;\n",
        "\npub const B10: i32 = 0;\n",
        "\npub const L11: i32 = -1;\n",
        "\npub const G12: u64 = 4294967296;\n",
        "\npub const H12: u64 = 1;\n",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
    assert!(!code.contains("pub const R13:"), "{code}");
    assert_eq!(skeleton.notes, Vec::<String>::new());
}

/// Issue #316: `typedef int bool;` makes `bool` an `int`, which keeps a 2,
/// and C puts any number in an enum of that name (`return n;`). Rust's
/// `bool` holds neither: it is for C's own `_Bool`.
#[test]
fn a_bool_of_the_programs_own_is_the_type_it_names() {
    let used = "struct lamp { bool on; bool dim : 1; };
static bool level = 2;
static bool next(bool b) { level = b + 1; return level; }
int main(void) { struct lamp l = {next(1), 1}; return l.on + l.dim; }
";
    // What names `bool`, what the skeleton declares for it, how its types
    // are written and the first value of `level`.
    let cases = [
        ("typedef int bool;", "pub type Bool = i32;\n", "Bool", "2"),
        (
            "typedef unsigned char bool;",
            "pub type Bool = u8;\n",
            "Bool",
            "2",
        ),
        (
            "typedef enum { false, true } bool;",
            "/// C `enum bool`, an integer as in C: a comparison or any other number may be put in it.\npub type Bool = u32;\n",
            "Bool",
            "2",
        ),
        // The enum has the name `Bool` already.
        (
            "typedef enum Bool { no, yes } bool;",
            "pub type Bool2 = Bool;\n",
            "Bool2",
            "2",
        ),
        ("#include <stdbool.h>", "", "bool", "true"),
        (
            "typedef _Bool bool;",
            "pub type Bool = bool;\n",
            "bool",
            "true",
        ),
        ("#define bool _Bool", "", "bool", "true"),
    ];
    for (named, declared, ty, first) in cases {
        let program = program_of(&format!("{named}\n{used}"));
        let skeleton = skeleton::generate(&program, "own");
        let code = &skeleton.render_alone().files["src/main_c.rs"];
        for want in [
            declared.to_string(),
            format!("    pub on: {ty},\n    pub dim: {ty},\n"),
            format!("fn next(mut b: {ty}) -> {ty} {{"),
            format!("pub static LEVEL_STATE: std::cell::RefCell<{ty}>"),
        ] {
            assert!(code.contains(&want), "{named}: {want}\n---\n{code}");
        }
        let level = skeleton.slots.iter().find(|s| s.ts_name == "level");
        let body = level.and_then(|s| s.rule_body.as_deref()).unwrap_or("");
        assert!(
            body.starts_with(&format!("{{\n    {first}")),
            "{named}: {body}"
        );
        assert!(!code.contains("pub enum Bool"), "{named}\n---\n{code}");
    }
}

/// Issue #316: the `bool` of one `.c` file is not that of the file beside
/// it, which reads `<stdbool.h>`; that of a header is.
#[test]
fn a_bool_of_the_programs_own_reaches_the_files_that_read_it() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("own.h", "typedef int bool;\nbool twice(bool b);\n"),
        (
            "own.c",
            "#include \"own.h\"\nbool twice(bool b) { return b * 2; }\n",
        ),
        ("run.h", "int run(int n);\n"),
        (
            "run.c",
            "#include \"own.h\"\n#include \"run.h\"\nstatic bool more(bool b) { return b + 1; }\nint run(int n) { return twice(more(n)); }\n",
        ),
        (
            "main.c",
            "#include <stdbool.h>\n#include \"run.h\"\nstatic bool some(bool b) { return !b; }\nint main(void) { return run(some(false)); }\n",
        ),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let program = extract_c(dir.path(), None).unwrap();
    let files = skeleton::generate(&program, "both").render_alone().files;
    for (file, want) in [
        ("src/own.rs", "pub type Bool = i32;\n"),
        ("src/own.rs", "pub fn twice(mut b: Bool) -> Bool {"),
        ("src/run.rs", "use crate::own::{Bool, twice};\n"),
        ("src/run.rs", "fn more(mut b: Bool) -> Bool {"),
        ("src/main_c.rs", "fn some(mut b: bool) -> bool {"),
    ] {
        let code = &files[file];
        assert!(code.contains(want), "{file}: {want}\n---\n{code}");
    }
}

/// Issue #181: clang lists the elements of a partly filled initializer
/// under another name, and what is called or indexed there was not seen.
#[test]
fn a_partly_filled_initializer_is_read_like_a_full_one() {
    let program = program_of(
        "#include <stdlib.h>
#include <time.h>
static int part(int *p) { int a[4] = {p[0], p[1]}; return a[3]; }
static int full(int *p) { int a[2] = {p[0], p[1]}; return a[1]; }
int main(void) {
    int seed[4] = {rand(), (int)clock()};
    long when[3] = {(long)time(NULL)};
    int two[2] = {1, 2};
    return seed[1] + (int)when[1] + part(two) + full(two);
}
",
    );
    let found: Vec<(&str, u32)> = program
        .unsupported
        .iter()
        .map(|u| {
            let name = u.construct.rsplit('(').next().unwrap_or("");
            (name.trim_end_matches(')'), u.line)
        })
        .collect();
    assert_eq!(found, [("clock", 6), ("time", 7)]);
    // `rand` is in the runtime since issue #184.
    assert_eq!(program.library_calls, ["rand"]);
    assert!(function(&program, "main.c", "full").params[0].indexed);
    assert!(function(&program, "main.c", "part").params[0].indexed);
}

/// What the skeleton makes of a global variable.
enum Global {
    /// `pub const T: <this>;`
    Constant(&'static str),
    /// A thread-local of the type, started with the value.
    State(&'static str, &'static str),
    /// The rules give the type, the model the value.
    Typed(&'static str),
    /// The model's, for this reason.
    Model(&'static str),
}

/// Issue #181: a global whose type the rules can write has it, and starts
/// with the value literals give; one the program never changes is a
/// constant.
#[test]
fn globals_have_their_c_type_and_first_value() {
    use Global::{Constant, Model, State, Typed};
    // `@` is the variable's name. Its declaration, what a function does
    // with it, and what it becomes.
    let cases: Vec<(&str, &str, Global)> = vec![
        // Numbers, computed as C does.
        ("static int @ = 7;", "use(@);", Constant("i32 = 7")),
        ("static int @;", "use(@);", Constant("i32 = 0")),
        ("static int @ = 7;", "@++;", State("i32", "7")),
        ("static int @;", "@ = 3;", State("i32", "0")),
        ("int @ = -(3 + 4) * 2 / 3 % 5;", "@--;", State("i32", "-4")),
        (
            "static int @ = 1 << 4 | 3;",
            "use(@);",
            Constant("i32 = 19"),
        ),
        (
            "static const int @ = LIMIT * 2;",
            "use(@);",
            Constant("i32 = 20"),
        ),
        ("static unsigned char @ = 0xff;", "@++;", State("u8", "255")),
        ("static unsigned char @ = 300;", "@++;", State("u8", "44")),
        ("static char @ = '\\xe9';", "@++;", State("u8", "233")),
        (
            "static unsigned int @ = -1;",
            "@++;",
            State("u32", "4294967295"),
        ),
        (
            "static unsigned int @ = 0u - 1;",
            "@++;",
            State("u32", "4294967295"),
        ),
        (
            "static unsigned long long @ = ~0ull;",
            "@++;",
            State("u64", "18446744073709551615"),
        ),
        (
            "static long @ = 1L << 40;",
            "@++;",
            State("i64", "1099511627776"),
        ),
        ("static size_t @ = 5;", "@++;", State("usize", "5")),
        ("static double @ = 1;", "@ += 1;", State("f64", "1.0")),
        (
            "static double @ = 1.0 / 4;",
            "@ += 1;",
            State("f64", "0.25"),
        ),
        ("static float @ = 0.1f;", "@ += 1;", State("f32", "0.1")),
        (
            "static double @ = 0.1f;",
            "@ += 1;",
            State("f64", "0.10000000149011612"),
        ),
        ("static bool @ = true;", "@ = 0;", State("bool", "true")),
        ("static bool @ = 5;", "@ = 0;", State("bool", "true")),
        (
            "static level @ = HIGH;",
            "@ = LOW;",
            State("Level", "Level::High"),
        ),
        ("static level @;", "@ = HIGH;", State("Level", "Level::Low")),
        // A tentative definition and the one with the value.
        ("static int @; static int @ = 3;", "@++;", State("i32", "3")),
        ("static int @ = 3; static int @;", "@++;", State("i32", "3")),
        // Filled by the reading functions of issue #184.
        ("static int @ = 7;", "scanf(\"%d\", &@);", State("i32", "7")),
        (
            "static char @[8];",
            "sscanf(\"ab\", \"%7s\", @);",
            State("[u8; 8]", "[0; 8]"),
        ),
        (
            "static size_t @;",
            "fscanf(stdin, \"%zu\", &@);",
            State("usize", "0"),
        ),
        // Arrays and structs.
        (
            "static int @[4] = {1, 2};",
            "use(@[0]);",
            Constant("&[i32] = &[\n    1, 2, 0, 0,\n]"),
        ),
        (
            "static const int @[] = {[2] = 5, [0] = 1};",
            "use(@[0]);",
            Constant("&[i32] = &[\n    1, 0, 5,\n]"),
        ),
        (
            "static int @[4] = {1, 2};",
            "@[0] = 1;",
            State("[i32; 4]", "[1, 2, 0, 0]"),
        ),
        (
            "static int @[64];",
            "@[0] = 1;",
            State("[i32; 64]", "[0; 64]"),
        ),
        (
            "static int @[2][3] = {{1}, {4, 5}};",
            "@[1][1] = 1;",
            State("[[i32; 3]; 2]", "[[1, 0, 0], [4, 5, 0]]"),
        ),
        (
            "static double @[2] = {1, .5};",
            "use((int)@[0]);",
            Constant("&[f64] = &[\n    1.0, 0.5,\n]"),
        ),
        (
            "static char @[8] = \"ab\";",
            "@[0] = 'x';",
            State("[u8; 8]", "*b\"ab\\x00\\x00\\x00\\x00\\x00\\x00\""),
        ),
        (
            "static char @[8];",
            "@[0] = 'x';",
            State("[u8; 8]", "[0; 8]"),
        ),
        (
            "static char @[8] = \"\";",
            "@[0] = 'x';",
            State("[u8; 8]", "[0; 8]"),
        ),
        (
            "static const job @[] = {{\"a\", 1, HIGH}, {.cost = 2 * 3}};",
            "use(@[0].cost);",
            Constant(
                "&[Job] = &[\n    Job { name: *b\"a\\x00\\x00\\x00\", cost: 1, level: Level::High },\n    Job { name: [0; 4], cost: 6, level: Level::Low },\n]",
            ),
        ),
        (
            "static const job @ = {\"a\"};",
            "use(@.cost);",
            Constant("Job = Job { name: *b\"a\\x00\\x00\\x00\", cost: 0, level: Level::Low }"),
        ),
        (
            "static job @;",
            "@.cost++;",
            State("Job", "Job { name: [0; 4], cost: 0, level: Level::Low }"),
        ),
        (
            "static job @[3];",
            "@[1].cost++;",
            State(
                "[Job; 3]",
                "[Job { name: [0; 4], cost: 0, level: Level::Low }; 3]",
            ),
        ),
        // Rows of characters, not of texts.
        (
            "static char @[2][3] = {{' ', 'x'}, {'o'}};",
            "@[1][1] = 'x';",
            State("[[u8; 3]; 2]", "[[32, 120, 0], [111, 0, 0]]"),
        ),
        (
            "static const char @[2][3] = {{' ', 'x'}, {'o'}};",
            "use(@[1][1]);",
            Constant("&[[u8; 3]] = &[\n    [32, 120, 0],\n    [111, 0, 0],\n]"),
        ),
        (
            "static char @[2][3] = {{0}};",
            "@[1][1] = 'x';",
            State("[[u8; 3]; 2]", "[[0; 3]; 2]"),
        ),
        // What reads and what may change.
        (
            "static job @ = {\"a\"};",
            "use(@.cost + @.name[0]); show(&@);",
            Constant("Job = Job { name: *b\"a\\x00\\x00\\x00\", cost: 0, level: Level::Low }"),
        ),
        (
            "static job @;",
            "change(&@);",
            State("Job", "Job { name: [0; 4], cost: 0, level: Level::Low }"),
        ),
        (
            "static int @ = 7;",
            "int *p = &@; use(*p);",
            State("i32", "7"),
        ),
        (
            "static int @ = 7;",
            "printf(\"%d\", @);",
            Constant("i32 = 7"),
        ),
        (
            "static int @ = 7;",
            "printf(\"a%n\", &@);",
            State("i32", "7"),
        ),
        // The type is the rules', the value the model's.
        ("static size_t @ = sizeof(job);", "@++;", Typed("usize")),
        (
            "static const int @[2] = {sizeof(int)};",
            "use(@[1]);",
            Typed("[i32; 2]"),
        ),
        (
            "static int @[1025] = {1};",
            "@[0] = 2;",
            Typed("[i32; 1025]"),
        ),
        (
            "static int @[1000] = {1};",
            "@[0] = 2;",
            State("[i32; 1000]", "[1, 0, 0,"),
        ),
        // The model's.
        (
            "static bool @[65536];",
            "@[0] = 1;",
            State("[bool; 65536]", "[false; 65536]"),
        ),
        (
            "static level @[16384];",
            "@[0] = HIGH;",
            State("[Level; 16384]", "[Level::Low; 16384]"),
        ),
        (
            "static char @[65536];",
            "@[0] = 'x';",
            State("[u8; 65536]", "[0; 65536]"),
        ),
        (
            "static char @[65537];",
            "@[0] = 'x';",
            Model("64KiB가 넘어 모델이 타입을 정하는 전역 변수(char[65537])"),
        ),
        // An element of no bytes counts as one.
        (
            "static const int @[65536][0];",
            "use(sizeof @);",
            Constant("[[i32; 0]; 65536] = [[0; 0]; 65536]"),
        ),
        (
            "static const int @[65537][0];",
            "use(sizeof @);",
            Model("64KiB가 넘어 모델이 타입을 정하는 전역 변수("),
        ),
        (
            "static const char *@ = \"a.txt\";",
            "@ = \"b\";",
            Model("바뀌는 전역 변수(const char *)"),
        ),
        (
            "static int *@;",
            "use(@ == 0); @ = &other;",
            Model("바뀌는 전역 변수(int *)"),
        ),
        (
            "static struct { int x; } @;",
            "@.x = 1;",
            Model("바뀌는 전역 변수("),
        ),
    ];
    let mut source = String::from(
        "#include <stdbool.h>\n#include <stdio.h>\n#include <stdlib.h>\n
enum { LIMIT = 10 };
typedef enum { LOW, HIGH } level;
typedef struct { char name[4]; int cost; level level; } job;
static int other;
static void use(int n) { other += n; }
static void show(const job *j) { use(j->cost); }
static void change(job *j) { j->cost++; }\n",
    );
    for (i, (declared, used, _)) in cases.iter().enumerate() {
        let name = format!("G{i}");
        source.push_str(&format!(
            "{}\nvoid use{i}(void) {{ {} }}\n",
            declared.replace('@', &name),
            used.replace('@', &name)
        ));
    }
    source.push_str("int main(void) { job j = {\"a\"}; show(&j); change(&j); return 0; }\n");
    let program = program_of(&source);
    let skeleton = skeleton::generate(&program, "globals");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for (i, (declared, used, want)) in cases.iter().enumerate() {
        let slot = skeleton.slots.iter().find(|s| s.ts_name == format!("G{i}"));
        let shown = format!("G{i}: {declared} {used}\n{slot:?}");
        let (signature, body) = slot.map_or((None, None), |s| {
            (s.signature.as_deref(), s.rule_body.as_deref())
        });
        let state = |ty: &str| {
            format!(
                "pub static G{i}_STATE: std::cell::RefCell<{ty}> = std::cell::RefCell::new(G{i}());"
            )
        };
        match want {
            Constant(value) => {
                assert!(slot.is_none(), "{shown}");
                let want = format!("\npub const G{i}: {value};\n");
                assert!(code.contains(&want), "{shown}\n{want}\n---\n{code}");
            }
            State(ty, value) => {
                let want = format!("pub fn G{i}() -> {ty}");
                assert_eq!(signature, Some(want.as_str()), "{shown}");
                let body = body.unwrap_or_else(|| panic!("{shown}"));
                assert!(body.starts_with(&format!("{{\n    {value}")), "{shown}");
                assert!(code.contains(&state(ty)), "{shown}\n---\n{code}");
            }
            Typed(ty) => {
                let want = format!("pub fn G{i}() -> {ty}");
                assert_eq!((signature, body), (Some(want.as_str()), None), "{shown}");
            }
            Model(why) => {
                assert_eq!((signature, body), (None, None), "{shown}");
                let given = slot.and_then(|s| s.unmapped.as_deref()).unwrap_or("");
                assert!(given.starts_with(why), "{shown}");
            }
        }
    }
}

/// Issue #235: a bit field keeps the low bits of its initial value. The
/// values are what GCC 14 prints.
#[test]
fn a_bit_field_starts_with_the_bits_it_holds() {
    let program = program_of(
        "#include <stdbool.h>
typedef enum { OFF, SLOW, FAST, FULL } speed;
struct flags { unsigned mode : 3; int on : 1; int : 4; int plain; signed char low : 4; bool set : 1; };
typedef struct flags alias;
typedef struct { struct flags base; unsigned long long wide : 40; } outer;
typedef struct { speed at : 2; } lamp;
static const struct flags one = {9, 1, 300, 0x18, true};
static const alias two[2] = {{.on = 0, .plain = 7}, {7, -1, 9, 7}};
static const outer deep = {{8, 2}, 0x10000000001};
static const lamp dim = {SLOW};
static const lamp lit = {FULL};
int main(void) { return one.mode + two[1].on + deep.base.mode + dim.at + lit.at; }
",
    );
    let skeleton = skeleton::generate(&program, "bits");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for want in [
        "pub const ONE: Flags = Flags { mode: 1, on: -1, plain: 300, low: -8, set: true };",
        "    Flags { mode: 0, on: 0, plain: 7, low: 0, set: false },\n",
        "    Flags { mode: 7, on: -1, plain: 9, low: 7, set: false },\n",
        "pub const DEEP: Outer = Outer { base: Flags { mode: 0, on: 0, plain: 0, low: 0, set: false }, wide: 1 };",
        "pub const DIM: Lamp = Lamp { at: Speed::Slow };",
        // 3 is -1 where the compiler takes the enum as signed.
        "pub fn LIT() -> Lamp {",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
}

/// Issue #279: a struct without a name has its place in the list of values,
/// so the bit fields after it are cut to their own widths. `big` was cut to
/// the three bits of `low` and the whole struct became zero. GCC 14 prints
/// 8 and 0 for `first`, 0, 8 and 1 for `second`.
#[test]
fn a_member_without_a_name_keeps_the_widths_of_the_others_in_place() {
    let program = program_of(
        "struct early { struct { int p; }; int big; unsigned low : 3; };
struct later { int big; unsigned low : 3; int : 4; union { int q; char r; }; int last; };
struct plain { struct { int p; }; int big; };
static const struct early first = {.big = 8, .low = 0};
static const struct later second = {.low = 8, .last = 8, .q = 1};
static const struct plain third = {.big = 8};
int main(void) { return first.big + second.last + third.big; }
",
    );
    let skeleton = skeleton::generate(&program, "unnamed");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    // The rules have no field for the member, so the model writes the values.
    for (name, signature) in [
        ("first", "pub fn FIRST() -> Early"),
        ("second", "pub fn SECOND() -> Later"),
        ("third", "pub fn THIRD() -> Plain"),
    ] {
        let slot = skeleton.slots.iter().find(|s| s.ts_name == name);
        let slot = slot.unwrap_or_else(|| panic!("{name} has a value\n{code}"));
        assert_eq!(slot.signature.as_deref(), Some(signature));
        assert_eq!(slot.rule_body, None, "{name}");
    }
}

/// Issue #181: a line of C is a kilobyte of Rust (`int T[1000] = {1};`), and
/// a struct of two of the one before it doubles forty times: the values of a
/// program have a limit too, and a size is looked up, not added up again.
#[test]
fn short_declarations_do_not_grow_without_a_limit() {
    let mut source = String::from("struct s0 { int x; };\n");
    for i in 1..=40 {
        source.push_str(&format!("struct s{i} {{ struct s{} a, b; }};\n", i - 1));
    }
    source.push_str("static struct s40 huge;\nstatic struct s12 big;\nstatic struct s3 small;\n");
    // 1001 values each, of 65536.
    for i in 0..66 {
        source.push_str(&format!("static int t{i}[1000] = {{1}};\n"));
    }
    source.push_str("int main(void) {\n");
    for i in 0..66 {
        source.push_str(&format!("    t{i}[0]++;\n"));
    }
    source.push_str("    small.a.b.a.x++; big.a.a.a.a.a.a.a.a.a.a.a.a.x++;\n    huge.a = huge.b;\n    return 0;\n}\n");
    let skeleton = skeleton::generate(&program_of(&source), "limits");
    let slot = |name: &str| skeleton.slots.iter().find(|s| s.ts_name == name).unwrap();
    assert!(slot("small").rule_body.is_some());
    let why = slot("huge").unmapped.as_deref().unwrap();
    assert!(why.starts_with("64KiB가 넘어"), "{why}");
    // 16 KiB: its type, but too many values.
    assert_eq!(
        slot("big").signature.as_deref(),
        Some("pub fn BIG() -> S12")
    );
    assert_eq!(slot("big").rule_body, None);
    let left: Vec<String> = (0..66)
        .map(|i| format!("t{i}"))
        .filter(|name| slot(name).rule_body.is_none())
        .collect();
    assert_eq!(left, ["t65"]);
    assert_eq!(
        slot("t65").signature.as_deref(),
        Some("pub fn T65() -> [i32; 1000]")
    );
}

/// Issue #181: a pointer to a function has the type of the functions it can
/// point to, when they agree; else the model writes what uses it.
#[test]
fn a_function_pointer_has_the_type_of_its_functions() {
    let program = program_of(
        "#include <stdio.h>
#include <stdlib.h>
typedef struct { char name[8]; int cost; } job;
typedef int (*by)(const job *, const job *);
typedef struct { job items[4]; int n; by order; } heap;
typedef void (*visit)(const int *, int);
typedef int (*any)();
typedef int (*print)(const char *, ...);
typedef void (*drop)(void *);
typedef int (*level0)(int);
typedef level0 (*level1)(level0, level0);
typedef level1 (*level2)(level1, level1);
struct list { struct list *next; int (*same)(const struct list *); };
static int by_cost(const job *a, const job *b) { return a->cost - b->cost; }
static int total(const int *v, int n) { int s = 0; for (int i = 0; i < n; i++) s += v[i]; return s; }
static void each(const int *v, int n) { for (int i = 0; i < n; i++) printf(\"%d\\n\", v[i]); }
static int apply(int (*op)(int, int), int a, int b) { return op(a, b); }
static int add(int a, int b) { return a + b; }
static int maybe(int (*op)(int, int), int a) { return op ? op(a, a) : a; }
static int fold(int (*f)(const int *, int), const int *v, int n) { return f(v, n); }
static void push(heap *h, job j) { h->items[h->n++] = j; }
static by pick(int n) { return n ? by_cost : 0; }
static void on_each(visit v) { int one = 1; v(&one, 1); }
static int call(any a) { return a(); }
static int say(print p) { return p(\"x\"); }
static int clean(drop d) { d(0); return 0; }
static int twice(double (*f)(double)) { return (int)f(2); }
static double half(double x) { return x / 2; }
int main(void) {
    int two[2] = {1, 2};
    heap h = {.order = by_cost};
    job j = {\"a\", 1};
    push(&h, j);
    on_each(each);
    return h.order(&j, &j) + apply(add, 1, 2) + maybe(add, 1) + fold(total, two, 2) + (pick(0) == 0) + twice(half);
}
",
    );
    let skeleton = skeleton::generate(&program, "pointers");
    let code = &skeleton.render_alone().files["src/main_c.rs"];
    for want in [
        "/// C `typedef by`.\npub type By = Option<fn(&Job, &Job) -> i32>;\n",
        "    pub order: By,\n",
        "fn apply(mut op: fn(i32, i32) -> i32, mut a: i32, mut b: i32) -> i32 {",
        "fn push(mut h: &mut Heap, mut j: Job) {",
        "fn pick(mut n: i32) -> By {",
        "fn twice(mut f: fn(f64) -> f64) -> i32 {",
    ] {
        assert!(code.contains(want), "{want}\n---\n{code}");
    }
    for (start, why) in [
        ("main.c: visit (", "void (*)(const int *, int)"),
        ("main.c: any (", "variadic function"),
        ("main.c: print (", "variadic function"),
        ("main.c: drop (", "void (*)(void *)"),
        ("main.c: level1 (", "규칙으로 옮기지 못하는 타입"),
        ("main.c: level2 (", "규칙으로 옮기지 못하는 타입"),
        ("main.c: maybe의", "NULL과 비교하므로"),
        (
            "main.c: fold의",
            "타입이 같은 함수 total의 매개변수가 fn(&i32, i32) -> i32와 맞지 않습니다",
        ),
    ] {
        assert!(
            skeleton
                .notes
                .iter()
                .any(|n| n.starts_with(start) && n.contains(why)),
            "{start} {why}\n{:#?}",
            skeleton.notes
        );
    }
}

/// Issue #195: a function or variable of an included file that is neither
/// `.c` nor `.h` was left out without a word, and a table only that
/// function changes became a constant. The conversion stops and says where.
#[test]
fn a_declaration_of_an_included_file_that_is_not_read_stops() {
    const MAIN: &str = "static char names[2][4] = {\"ab\", \"cd\"};
#include \"parts/edit.inc\"
int main(void) { edit(); return names[0][0]; }
";
    let stop = |files: &[(&str, &str)]| -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        for (name, source) in files {
            let path = dir.path().join("src").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        }
        let input = rustport::convert::read_input(dir.path(), Some(rustport::lang::Lang::C));
        input.err().map(|error| {
            assert_eq!(error.kind(), rustport::error::ErrorKind::Usage);
            error.to_string()
        })
    };
    let edit = "/* one */\n\nstatic void edit(void) { names[0][0] = 'X'; }\nstatic int more;\n";
    let error = stop(&[("main.c", MAIN), ("parts/edit.inc", edit)]).unwrap();
    assert!(
        error.contains("parts/edit.inc:3: static void edit(void) { names[0][0] = 'X'; }"),
        "{error}"
    );
    // One line for each file.
    assert_eq!(error.matches("edit.inc:").count(), 1, "{error}");
    // Whatever kind of declaration it is, in a file of any name, read by a
    // header.
    for (declaration, line) in [
        ("unsigned char logo[] = {1, 2};", 1),
        ("extern int size;\nint size = 3;", 2),
        ("struct edge { int from; };", 1),
        ("struct edge;\nenum { LIMIT = 4 };", 2),
        ("typedef int number;", 1),
        ("#define F(n) int n(void) { return 1; }\nF(one)", 2),
    ] {
        let error = stop(&[
            ("main.c", "#include \"a.h\"\nint main(void) { return 0; }\n"),
            ("a.h", "#include \"data\"\n"),
            ("data", declaration),
        ]);
        let place = format!("data:{line}: {}", declaration.lines().last().unwrap());
        assert!(
            error.as_ref().is_some_and(|e| e.contains(&place)),
            "{declaration}: {error:?}"
        );
    }
    // Nothing of the program is lost with macros, prototypes, and the
    // values of a table the rules read.
    for (main, part) in [
        (
            "#include \"part.inc\"\nint main(void) { return LIMIT; }\n",
            "#define LIMIT 3\nint far(int n);\nextern int size;\nstruct edge;\n;\n",
        ),
        (
            "static const int table[] = {\n#include \"part.inc\"\n};\nint main(void) { return table[0]; }\n",
            "1, 2, 3\n",
        ),
    ] {
        assert_eq!(stop(&[("main.c", main), ("part.inc", part)]), None);
    }
}
