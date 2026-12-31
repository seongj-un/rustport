//! The Go frontend (`frontends/go`, stage 4) on the invstock sample and two
//! fixtures: what it reads, the file mode records (stage 4 decision 7, the
//! TypeScript rules of issues #41 to #47) and the constructs it lists as
//! unsupported. Needs Go 1.27 on `PATH`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{rustport, stderr_text, stdout_text};
use rustport::frontend_go::extract_go;
use rustport::ir::{FileMode, Function, Item, Module, Program, Type};
use rustport::skeleton::UNCOMPUTED_PACKAGE_VARIABLE;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn module<'a>(program: &'a Program, file: &str) -> &'a Module {
    program
        .module(file)
        .unwrap_or_else(|| panic!("no module {file}"))
}

fn item<'a>(program: &'a Program, file: &str, name: &str) -> &'a Item {
    module(program, file)
        .items
        .iter()
        .find(|i| i.name() == name)
        .unwrap_or_else(|| panic!("no item {name} in {file}"))
}

fn function<'a>(program: &'a Program, file: &str, name: &str) -> &'a Function {
    match item(program, file, name) {
        Item::Function(f) => f,
        other => panic!("{name} is not a function: {other:?}"),
    }
}

fn go_int(name: &str) -> Type {
    let (bits, signed) = match name {
        "int" | "int64" => (64, true),
        "uint" | "uint64" => (64, false),
        "int32" | "rune" => (32, true),
        "byte" | "uint8" => (8, false),
        other => panic!("{other}"),
    };
    Type::GoInt {
        bits,
        signed,
        name: name.into(),
    }
}

#[test]
fn the_sample_reads_into_packages_types_and_methods() {
    let program = extract_go(&repo().join("samples/go/invstock/src")).unwrap();
    assert_eq!(program.lang, "go");
    assert!(
        program.frontend.starts_with("go 1.27"),
        "{}",
        program.frontend
    );
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    assert_eq!(program.entry.as_deref(), Some("main.go"));
    let files: Vec<&str> = program.modules.iter().map(|m| m.file.as_str()).collect();
    assert_eq!(
        files,
        [
            "internal/report/report.go",
            "internal/stock/stock.go",
            "main.go"
        ]
    );
    let stock = module(&program, "internal/stock/stock.go");
    let package = stock.package.as_ref().unwrap();
    assert_eq!(
        (
            package.dir.as_str(),
            package.name.as_str(),
            package.path.as_str()
        ),
        ("internal/stock", "stock", "invstock/internal/stock")
    );
    let main = module(&program, "main.go");
    assert_eq!(main.package.as_ref().unwrap().dir, ".");
    let import = main
        .imports
        .iter()
        .find(|i| i.from == "invstock/internal/stock")
        .unwrap();
    assert_eq!(import.file.as_deref(), Some("internal/stock"));
    assert_eq!(import.names[0].alias, "stock");

    // A defined type with a value method; constants keep their values.
    let Item::TypeAlias(op) = item(&program, "internal/stock/stock.go", "Op") else {
        panic!("Op")
    };
    assert!(op.defined);
    assert_eq!(op.ty, go_int("int"));
    assert_eq!(op.methods.len(), 1);
    assert!(!op.methods[0].mutates_this);
    let Item::Const(adjust) = item(&program, "internal/stock/stock.go", "Adjust") else {
        panic!("Adjust")
    };
    assert_eq!(adjust.literal, Some(serde_json::json!(2)));
    assert!(!adjust.variable);
    // A package variable made by errors.New and never changed.
    let Item::Const(sentinel) = item(&program, "internal/stock/stock.go", "ErrInsufficient") else {
        panic!("ErrInsufficient")
    };
    assert!(sentinel.variable && !sentinel.mutated);
    assert_eq!(sentinel.ty, Type::Error);

    // Pointer receivers change their value; value receivers do not.
    let Item::Class(ledger) = item(&program, "internal/stock/stock.go", "Ledger") else {
        panic!("Ledger")
    };
    let apply = ledger
        .methods
        .iter()
        .find(|m| m.function.name == "Apply")
        .unwrap();
    assert!(apply.mutates_this);
    assert_eq!(
        apply.function.returns,
        Type::Error,
        "{:?}",
        apply.function.returns
    );
    let Item::Class(line_error) = item(&program, "internal/stock/stock.go", "LineError") else {
        panic!("LineError")
    };
    assert_eq!(line_error.fields[2].ty, Type::Error);
    // `return &Ledger{...}`: the caller owns the result.
    assert!(function(&program, "internal/stock/stock.go", "NewLedger").returns_fresh);
    assert!(!function(&program, "internal/stock/stock.go", "ParseLine").returns_fresh);
    assert_eq!(
        function(&program, "internal/stock/stock.go", "ParseLine").returns,
        Type::Tuple {
            elements: vec![
                Type::Named {
                    name: "Movement".into(),
                    file: "internal/stock/stock.go".into(),
                    args: vec![]
                },
                Type::Error
            ]
        }
    );

    // What functions do with their parameters.
    let read = function(&program, "main.go", "readSource");
    let flags: Vec<(&str, bool, bool)> = read
        .params
        .iter()
        .map(|p| (p.name.as_str(), p.mutated, p.owned))
        .collect();
    assert_eq!(
        flags,
        [
            ("name", false, true),
            ("ledger", true, false),
            ("moves", true, false)
        ]
    );
    let render = function(&program, "internal/report/report.go", "Render");
    assert!(render.params.iter().all(|p| !p.mutated && !p.owned));
    let join = function(&program, "main.go", "joinCounts");
    assert!(!join.params[0].mutated);

    // The interface lists its methods.
    let Item::Interface(formatter) = item(&program, "internal/report/report.go", "Formatter")
    else {
        panic!("Formatter")
    };
    let names: Vec<&str> = formatter
        .methods
        .iter()
        .map(|m| m.function.name.as_str())
        .collect();
    assert_eq!(names, ["Header", "Row", "Footer"]);

    // -o writes with a named constant mode.
    let run = function(&program, "main.go", "run");
    assert_eq!(run.file_modes.len(), 1);
    let mode = run.file_modes[0].mode.as_ref().unwrap();
    assert_eq!(run.file_modes[0].call, "os.WriteFile");
    assert_eq!(mode.names, ["reportPerm"]);
    assert_eq!(mode.literals, [0o644]);
}

fn modes_of<'a>(program: &'a Program, name: &str) -> &'a [FileMode] {
    &function(program, "main.go", name).file_modes
}

/// Stage 4 decision 7: "no mode" only where proven (os.Create's fixed
/// 0666), otherwise names, literals and parts, or unknown, and only calls
/// go/types resolves to the os functions.
#[test]
fn file_modes_follow_the_typescript_rules() {
    let program = extract_go(&repo().join("tests/fixtures/go/modes/src")).unwrap();
    let one = |name: &str| -> (Vec<String>, Vec<u64>, Vec<String>, Vec<String>) {
        let modes = modes_of(&program, name);
        assert_eq!(modes.len(), 1, "{name}: {modes:?}");
        let m = modes[0].mode.as_ref().unwrap_or_else(|| panic!("{name}"));
        (
            m.names.clone(),
            m.literals.clone(),
            m.parts.clone(),
            m.from.clone(),
        )
    };
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        one("literal"),
        (vec![], vec![0o755], vec![], s(&["literal"]))
    );
    assert_eq!(
        one("param"),
        (s(&["perm"]), vec![], vec![], s(&["parameter"]))
    );
    assert_eq!(
        one("local"),
        (
            s(&["perm"]),
            vec![0o644, 0o600],
            vec![],
            // Each origin once (issue #71: a local's lists are deduplicated
            // so that `m = m` repeated cannot grow them without end).
            s(&["local", "literal"])
        )
    );
    assert_eq!(
        one("member"),
        (s(&["Perm"]), vec![], vec![], s(&["member"]))
    );
    assert_eq!(
        one("global"),
        (s(&["sharedPerm"]), vec![], vec![], s(&["global"]))
    );
    // Through a conversion to the constant's name and value.
    assert_eq!(
        one("converted"),
        (s(&["dirPerm"]), vec![0o750], vec![], s(&["constant"]))
    );
    assert_eq!(
        one("expression"),
        (vec![], vec![0o666], s(&["umask"]), s(&["expression"]))
    );
    // A project function is named; a standard call gives the names it reads.
    assert_eq!(
        one("fromCall"),
        (s(&["modeFor"]), vec![], vec![], s(&["call"]))
    );
    assert_eq!(
        one("fromEnv"),
        (s(&["bits"]), vec![], vec![], s(&["local"]))
    );
    assert_eq!(
        one("openFile"),
        (vec![], vec![0o644], vec![], s(&["literal"]))
    );
    // Two calls, both named constants.
    let named = modes_of(&program, "named");
    assert_eq!(named.len(), 2);
    assert_eq!(named[0].call, "os.MkdirAll");
    assert_eq!(named[1].mode.as_ref().unwrap().names, ["filePerm"]);
    // os.Create has no permission argument: proven 0666, no mode.
    let create = modes_of(&program, "create");
    assert_eq!(
        (create[0].call.as_str(), &create[0].mode),
        ("os.Create", &None)
    );
    // Reading makes no record.
    assert!(modes_of(&program, "readOnly").is_empty());
    // The record of a helper in another package is the helper's.
    let save = function(&program, "internal/store/store.go", "Save");
    assert_eq!(save.file_modes[0].mode.as_ref().unwrap().names, ["Perm"]);
    // An index expression cannot be followed: unknown, and listed.
    let unknown = modes_of(&program, "unknownIndex");
    assert_eq!(unknown[0].mode.as_ref().unwrap().from, ["unknown"]);
    let constructs: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.construct.as_str())
        .collect();
    assert_eq!(
        constructs,
        [
            "file mode source unknown (os.WriteFile)",
            "file operation outside the v1 range (os.WriteFile as a value)"
        ]
    );
}

#[test]
fn constructs_outside_stage_4_are_listed_not_dropped() {
    let program = extract_go(&repo().join("tests/fixtures/go/unsupported/src")).unwrap();
    let constructs: Vec<String> = program
        .unsupported
        .iter()
        .map(|u| format!("{}:{} {}", u.file, u.line, u.construct))
        .collect();
    for want in [
        "go.mod:5 go.mod require (only the standard library is supported)",
        "only_windows.go:3 build constraint",
        "main.go:16 go:embed directive",
        "main.go:7 package outside the Go runtime (encoding/json)",
        "main.go:13 import from outside the module and the standard library (example.com/dep)",
        "main.go:22 struct embedding",
        "main.go:27 interface embedding",
        "main.go:32 channel type",
        "main.go:33 goroutine (go statement)",
        "main.go:33 channel send",
        "main.go:34 select",
        "main.go:35 channel receive",
        "main.go:39 builtin recover",
        "main.go:44 label outside a loop or switch",
        "main.go:47 goto",
        "main.go:49 standard library function outside the v1 runtime (json.Marshal)",
        "main.go:50 standard library function outside the v1 runtime (strings.Title)",
        "main.go:50 local time outside the v1 range (time.Now)",
        "main.go:51 file operation outside the v1 range (os.Remove)",
        "main.go:52 file operation outside the v1 range (os.WriteFile as a value)",
        "main.go:54 builtin println",
        "main.go:55 type uintptr",
    ] {
        assert!(
            constructs.iter().any(|c| c == want),
            "missing {want}: {constructs:#?}"
        );
    }
    // The file the build leaves out on linux/amd64 is not read.
    assert!(program.module("only_windows.go").is_none());
    // The import that cannot be checked is a note, not a stop.
    assert!(program.notes.iter().any(|n| n.contains("dep.Value")));
}

/// Issue #55 follow-ups: a function without a body and an assembly file
/// are listed; `import "C"` is listed before the type check (which cannot
/// import it) instead of stopping as a type error; a file whose only
/// constraint is `//go:build ignore` is skipped with a note; a package the
/// root does not import (`cmd/tool`) is not read; `sort.Sort` and
/// `sort.IsSorted` are the runtime's.
#[test]
fn bodyless_functions_cgo_ignored_files_and_unimported_packages() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    for sub in ["lib", "cmd/tool"] {
        fs::create_dir_all(src.join(sub)).unwrap();
    }
    fs::write(src.join("go.mod"), "module probe\n\ngo 1.27\n").unwrap();
    fs::write(
        src.join("main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"sort\"\n\n\t\"probe/lib\"\n)\n\ntype byLen []string\n\nfunc (b byLen) Len() int           { return len(b) }\nfunc (b byLen) Less(i, j int) bool { return len(b[i]) < len(b[j]) }\nfunc (b byLen) Swap(i, j int)      { b[i], b[j] = b[j], b[i] }\n\nfunc main() {\n\tb := byLen{\"ccc\", \"a\"}\n\tsort.Sort(b)\n\tfmt.Println(b, sort.IsSorted(b), lib.Add(1, 2))\n}\n",
    )
    .unwrap();
    fs::write(
        src.join("lib/add.go"),
        "package lib\n\nfunc Add(a, b int) int\n",
    )
    .unwrap();
    fs::write(src.join("lib/add_amd64.s"), "TEXT ·Add(SB),$0\n").unwrap();
    fs::write(
        src.join("lib/c.go"),
        "package lib\n\n// int twice(int x) { return 2 * x; }\nimport \"C\"\n\nfunc Twice(x int) int { return int(C.twice(C.int(x))) }\n",
    )
    .unwrap();
    fs::write(
        src.join("gen.go"),
        "//go:build ignore\n\npackage main\n\nfunc main() {}\n",
    )
    .unwrap();
    fs::write(
        src.join("cmd/tool/main.go"),
        "package main\n\nimport \"os\"\n\nfunc main() { go os.Exit(1) }\n",
    )
    .unwrap();
    let program = extract_go(&src).unwrap_or_else(|e| panic!("{e}"));
    let constructs: Vec<String> = program
        .unsupported
        .iter()
        .map(|u| format!("{} {}", u.file, u.construct))
        .collect();
    for want in [
        "lib/add.go function without a body (assembly or linkname)",
        "lib/add_amd64.s assembly or object file (.s)",
        "lib/c.go cgo (import \"C\")",
    ] {
        assert!(
            constructs.iter().any(|c| c == want),
            "missing {want}: {constructs:#?}"
        );
    }
    assert!(
        !constructs
            .iter()
            .any(|c| c.contains("sort.") || c.starts_with("cmd/") || c.starts_with("gen.go")),
        "{constructs:#?}"
    );
    assert!(program.module("gen.go").is_none());
    assert!(program.module("cmd/tool/main.go").is_none());
    for note in [
        "gen.go: //go:build ignore: not part of the build, not read",
        "cmd/tool: package not imported from the root package, not read",
    ] {
        assert!(
            program.notes.iter().any(|n| n == note),
            "{note}: {:?}",
            program.notes
        );
    }
}

/// A project whose `main.go` is `body`.
fn program_of(body: &str) -> Program {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("go.mod"), "module probe\n\ngo 1.27\n").unwrap();
    fs::write(src.join("main.go"), format!("package main\n\n{body}")).unwrap();
    extract_go(&src).unwrap_or_else(|e| panic!("{e}"))
}

/// The notes of a project whose `main.go` is `body`.
fn notes_of(body: &str) -> Vec<String> {
    let program = program_of(body);
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    program.notes
}

/// Issue #103: a Go string keeps bytes that are not UTF-8 and the runtime's
/// `String` cannot, so a program that turns outside bytes into text gets one
/// note naming what it uses, and one that does not gets none.
#[test]
fn reading_outside_bytes_as_text_is_noted() {
    let note = |names: &str| {
        vec![format!(
            "UTF-8이 아닌 입력이나 글자 중간에서 잘린 조각은 원본과 다르게 읽습니다({names}): 문자열이 그 바이트를 담지 못하므로 출력, 비교 결과, 파일 이름이 달라질 수 있습니다(docs/convert-go.md의 알려진 한계)"
        )]
    };
    // Named once each and sorted, however often and wherever they are used.
    assert_eq!(
        notes_of(
            "import (\n\t\"bufio\"\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc main() {\n\tsc := bufio.NewScanner(os.Stdin)\n\tfor sc.Scan() {\n\t\tfmt.Println(sc.Text(), sc.Text())\n\t}\n\tfmt.Println(os.Args[1], len(os.Args), os.Getenv(\"HOME\"))\n}\n"
        ),
        note("bufio.Scanner.Text, os.Args, os.Getenv")
    );
    assert_eq!(
        notes_of(
            "import (\n\t\"bufio\"\n\t\"flag\"\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc main() {\n\tflag.Parse()\n\tline, _ := bufio.NewReader(os.Stdin).ReadString('\\n')\n\thome, _ := os.LookupEnv(\"HOME\")\n\tfmt.Println(line, home)\n}\n"
        ),
        note("bufio.Reader.ReadString, flag.Parse, os.LookupEnv")
    );
    // Bytes made text by a conversion, to a type of the project too.
    for convert in ["string(b)", "name(b)", "(string)(b)"] {
        assert_eq!(
            notes_of(&format!(
                "import (\n\t\"fmt\"\n\t\"os\"\n)\n\ntype name string\n\nfunc main() {{\n\tb, _ := os.ReadFile(\"in\")\n\tfmt.Println({convert})\n}}\n"
            )),
            note("string([]byte)"),
            "{convert}"
        );
    }
    // Bytes that stay bytes, and conversions of text, runes and constants.
    assert_eq!(
        notes_of(
            "import (\n\t\"fmt\"\n\t\"os\"\n)\n\ntype name string\n\nfunc main() {\n\tb, _ := os.ReadFile(\"in\")\n\tos.Stdout.Write(b)\n\ts := name(\"x\")\n\tfmt.Println(string(s), string('a'), string([]rune{'b'}), []byte(\"c\"))\n}\n"
        ),
        Vec::<String>::new()
    );
}

/// Issue #166: a string constant whose bytes are not UTF-8 is another text
/// in Rust, of another length. It stops where it is written, unless only its
/// bytes are taken; the name of such a constant is not listed again.
#[test]
fn a_string_constant_that_is_not_utf8_stops() {
    // (declarations, body of `main`, what stops and its column)
    let cases: [(&str, &str, &[u32]); 9] = [
        (
            r#"const magic = "\x89PNG""#,
            "fmt.Println(len(magic), []byte(magic))",
            &[15],
        ),
        (
            r#"var t = map[string]string{"a": "\x80"}"#,
            "fmt.Println(t)",
            &[32],
        ),
        ("", r#"fmt.Printf("%s\xff\n", "x" + "\xfe")"#, &[26, 38]),
        (
            "type word string",
            r#"s := word("\xff"); fmt.Println(s == "\377")"#,
            &[20, 51],
        ),
        // Its bytes, a number, and bytes that are UTF-8 together.
        ("", r#"fmt.Println([]byte("\x89PNG"), len("\xff"))"#, &[]),
        (
            "type blob []byte",
            r#"fmt.Println(blob("\x89" + "\xff"), append([]byte{}, "\xff"...))"#,
            &[],
        ),
        (
            "",
            r#"b := make([]byte, 1); fmt.Println(copy(b, "\xff"), b)"#,
            &[],
        ),
        (
            r#"const han = "\xea\xb0\x80""#,
            r#"fmt.Println(han, "\xea" + "\xb0\x80")"#,
            &[],
        ),
        ("", r#"fmt.Println("\u00ff", '\xff', `\xff`, "\\xff")"#, &[]),
    ];
    for (decls, body, columns) in cases {
        let program = program_of(&format!(
            "import \"fmt\"\n\n{decls}\n\nfunc main() {{ {body} }}\n"
        ));
        let found: Vec<(&str, u32)> = program
            .unsupported
            .iter()
            .map(|u| (u.construct.as_str(), u.column))
            .collect();
        let want: Vec<(&str, u32)> = columns
            .iter()
            .map(|c| ("string constant that is not UTF-8", *c))
            .collect();
        assert_eq!(found, want, "{decls}\n{body}");
    }
}

/// Issue #60: a file is skipped as a generator only when Go leaves it out
/// too and every constraint line Go reads is the tag `ignore`, so a
/// generator with the old `// +build ignore` (with or without
/// `//go:build ignore`) is skipped. `//go:buildignore` is no constraint
/// for Go: the file is built, so it is read with its package, which only
/// that file's importer reaches, and what it holds outside v1 stays listed.
#[test]
fn only_what_go_leaves_out_is_skipped_as_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(src.join("hidden")).unwrap();
    fs::write(src.join("go.mod"), "module probe\n\ngo 1.27\n").unwrap();
    let files = [
        (
            "main.go",
            "package main\n\nimport \"probe/hidden\"\n\nfunc main() { hidden.Run() }\n",
        ),
        (
            "hidden/hidden.go",
            "//go:buildignore\n\npackage hidden\n\nfunc Run() { go func() {}() }\n",
        ),
        (
            "gen.go",
            "//go:build ignore\n// +build ignore\n\npackage main\n\nfunc main() { go func() {}() }\n",
        ),
        (
            "old.go",
            "// +build ignore\n\npackage main\n\nfunc main() { go func() {}() }\n",
        ),
    ];
    for (name, text) in files {
        fs::write(src.join(name), text).unwrap();
    }
    let program = extract_go(&src).unwrap_or_else(|e| panic!("{e}"));
    let files: Vec<&str> = program
        .unsupported
        .iter()
        .map(|u| u.file.as_str())
        .collect();
    assert!(
        files.contains(&"hidden/hidden.go"),
        "{:#?}",
        program.unsupported
    );
    assert!(
        !files.iter().any(|f| *f == "gen.go" || *f == "old.go"),
        "{:#?}",
        program.unsupported
    );
    assert!(program.module("hidden/hidden.go").is_some());
    for note in [
        "gen.go: //go:build ignore: not part of the build, not read",
        "old.go: //go:build ignore: not part of the build, not read",
    ] {
        assert!(
            program.notes.iter().any(|n| n == note),
            "{note}: {:?}",
            program.notes
        );
    }
}

/// Issue #55: a file of 16000 `go f()` lines (about 200 KB) reads within a
/// 256 MiB data limit. Before, every entry kept its own copy of the whole
/// file and the frontend reached 768 MiB on 128 KB. Five entries of the
/// construct are listed, the rest counted in a note.
#[test]
fn a_large_file_of_one_construct_reads_in_little_memory() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("go.mod"), "module big\n\ngo 1.27\n").unwrap();
    let mut text = String::from("package main\n\nimport \"os\"\n\nfunc f() {}\n\nfunc main() {\n");
    for _ in 0..16000 {
        text.push_str("\tgo f()\n");
    }
    for _ in 0..2000 {
        text.push_str("\t_ = os.Args\n");
    }
    text.push_str("}\n");
    fs::write(src.join("main.go"), text).unwrap();
    let program = rustport::frontend_go::extract_go_within(&src, 256 * 1024 * 1024)
        .unwrap_or_else(|e| panic!("{e}"));
    let goroutines = program
        .unsupported
        .iter()
        .filter(|u| u.construct == "goroutine (go statement)")
        .count();
    assert_eq!(goroutines, 5, "{:?}", &program.unsupported[..8]);
    assert!(
        program
            .notes
            .iter()
            .any(|n| n
                == "main.go: 15995 more of \"goroutine (go statement)\" (the first 5 are listed)"),
        "{:?}",
        program.notes
    );
}

/// Issue #231: an alias (`ys := xs`) makes the frontend look up what is
/// done with it. It kept the nodes around every use of a variable for that,
/// which is the square of a long expression: 855 MB for this one.
#[test]
fn a_long_expression_beside_an_alias_reads_in_little_memory() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("go.mod"), "module big\n\ngo 1.27\n").unwrap();
    let text = format!(
        "package main\n\nimport \"fmt\"\n\nfunc sum(xs []int, x int) int {{\n\tys := xs\n\tys[0] = 1\n\treturn ys[0]{}\n}}\n\nfunc main() {{ fmt.Println(sum([]int{{1}}, 2)) }}\n",
        " + x".repeat(10_000)
    );
    fs::write(src.join("main.go"), text).unwrap();
    let program = rustport::frontend_go::extract_go_within(&src, 256 * 1024 * 1024)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let sum = function(&program, "main.go", "sum");
    assert!(sum.params[0].mutated, "the alias writes into xs");
}

/// Issue #231: so does a map element that is taken out in a loop, and so do
/// the names of many functions: neither keeps the nodes around every one.
#[test]
fn a_long_expression_beside_a_map_element_reads_in_little_memory() {
    const HEAD: &str = "package main

import \"fmt\"

type Command interface{ Run() }

type add struct{ m map[string]int }

func (c add) Run() { c.m[\"x\"]++ }

var commands = map[string]Command{}

";
    let element = "\tg := map[string]map[string]int{\"a\": {}}
\tfor k := range g {
\t\tm := g[k]
\t\tcommands[k] = add{m}
\t}
";
    let functions: String = (0..10_000)
        .map(|n| format!("func f{n}() int {{ return {n} }}\n"))
        .collect();
    let calls: String = (0..10_000).map(|n| format!(" + f{n}()")).collect();
    for text in [
        format!(
            "{HEAD}func main() {{\n\tx := 1\n{element}\tfmt.Println(x{})\n}}\n",
            " + x".repeat(10_000)
        ),
        format!("{HEAD}{functions}\nfunc main() {{\n{element}\tfmt.Println(1{calls})\n}}\n"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("go.mod"), "module big\n\ngo 1.27\n").unwrap();
        fs::write(src.join("main.go"), text).unwrap();
        let program = rustport::frontend_go::extract_go_within(&src, 256 * 1024 * 1024)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    }
}

/// Issue #231: so do a package variable that one long expression names many
/// times, function literals in one another, values with maps of many types and
/// named results that many bare returns give back. The nodes around each use,
/// the code of each literal, the uses counted for each type and the results of
/// each return took over 500 MB.
#[test]
fn many_uses_of_a_variable_and_nested_literals_read_in_little_memory() {
    const HEAD: &str = "package main

import \"fmt\"

type Command interface{ Run() }

type add struct{ m map[string]int }

func (c add) Run() { c.m[\"x\"]++ }

var commands = map[string]Command{\"a\": add{map[string]int{}}}

var total = 1

";
    let uses = format!(
        "{HEAD}func main() {{\n\ttotal++\n\tfmt.Println(total{})\n}}\n",
        " + total".repeat(10_000)
    );
    let mut nested = format!("{HEAD}func main() {{\n");
    for n in 0..1000 {
        nested += &format!(
            "f{n} := func(m{n} map[string]int) {{\na{n} := m{n}\nfmt.Println(len(a{n}))\n"
        );
    }
    for n in (0..1000).rev() {
        nested += &format!("}}\nf{n}(map[string]int{{}})\n");
    }
    nested += "}\n";
    let mut types = format!("{HEAD}type all struct {{\n");
    let mut given = String::new();
    for n in 0..4000 {
        types += &format!("m{n} map[string][{n}]int\n");
        given += &format!("commands[\"c\"] = &c{n}{{v.m{n}}}\n");
    }
    types += "}\n\n";
    for n in 0..4000 {
        types += &format!(
            "type c{n} struct{{ m map[string][{n}]int }}\n\nfunc (c *c{n}) Run() {{ fmt.Println(len(c.m)) }}\n\n"
        );
    }
    types += &format!("func main() {{\nvar v all\n{given}}}\n");
    let results: Vec<String> = (0..2000).map(|n| format!("r{n}")).collect();
    let returns = format!(
        "{HEAD}func f() ({} map[string]int) {{\n{}}}\n\nfunc main() {{\n\tf()\n\tfmt.Println(total)\n}}\n",
        results.join(", "),
        "return\n".repeat(2000)
    );
    for text in [uses, nested, types, returns] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("go.mod"), "module big\n\ngo 1.27\n").unwrap();
        fs::write(src.join("main.go"), text).unwrap();
        let program = rustport::frontend_go::extract_go_within(&src, 256 * 1024 * 1024)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    }
}

/// Issue #231: a literal in the initial value of a package variable is in no
/// function. What the locals in it do with another package variable is known
/// all the same: a table of commands ended the frontend with a panic.
#[test]
fn a_local_of_a_literal_in_an_initial_value_is_followed() {
    let text = "package main

import (
\t\"fmt\"
\t\"os\"
)

type Command interface{ Run() }

type add struct{ m map[string]int }

func (c *add) Run() { c.m[\"x\"]++ }

type task struct{ tags []string }

var commands = map[string]Command{}

var tags = []string{\"b\", \"a\"}

var table = map[string]func(){
\t\"run\": func() {
\t\tBODY
\t},
}

func main() {
\tcommands[\"add\"] = &add{map[string]int{}}
\tcommands[\"add\"].Run()
\ttable[os.Args[1]]()
\tfmt.Println(tags)
}
";
    for (body, changed) in [
        (
            "all := tags\n\t\tall[0] = \"z\"\n\t\tfmt.Println(all)",
            true,
        ),
        ("all := tags\n\t\tfmt.Println(all)", false),
        ("t := &task{tags: tags}\n\t\tfmt.Println(t.tags)", false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("go.mod"), "module probe\n\ngo 1.27\n").unwrap();
        fs::write(src.join("main.go"), text.replace("BODY", body)).unwrap();
        let program = extract_go(&src).unwrap_or_else(|e| panic!("{body}\n{e}"));
        // The rules cannot write the type of a table of functions.
        let found: Vec<&str> = program
            .unsupported
            .iter()
            .map(|u| u.construct.as_str())
            .collect();
        assert!(
            matches!(found[..], [table] if table.starts_with(UNCOMPUTED_PACKAGE_VARIABLE)),
            "{body}\n{found:?}"
        );
        match item(&program, "main.go", "tags") {
            Item::Const(c) => assert_eq!(c.mutated, changed, "{body}"),
            other => panic!("{other:?}"),
        }
    }
}

/// Issue #231: type errors do not stop the reading of a module that uses
/// cgo, which is listed with its reason. An assignment with more values
/// than names there, and a call with more arguments than the function takes,
/// ended the frontend with a panic instead.
#[test]
fn too_many_values_in_a_module_with_cgo_leave_its_reason() {
    let text = "package main

import \"C\"

type Command interface{ Run() }

type add struct{ m map[string]int }

func (c *add) Run() { c.m[\"x\"]++ }

var commands = map[string]Command{}

BODY

func main() {}
";
    for body in [
        "func f(m, n map[string]int) {\n\tvar a map[string]int\n\ta = n, m\n\tcommands[\"a\"] = &add{a}\n}",
        "func f(m, n map[string]int) {\n\tvar a = n, m\n\tcommands[\"a\"] = &add{a}\n}",
        "func (c *add) Set() {\n\tvar d *add\n\td = nil, c\n\td.m[\"y\"]++\n}",
        "func (c *add) Set() {\n\tvar d = nil, c\n\td.Run()\n}",
        "func keep(c *add) { commands[\"a\"] = c }\n\nfunc open() *add {\n\tc := &add{}\n\tkeep(c, c)\n\treturn c\n}",
        "func open() *add {\n\tc := &add{}\n\tfunc() {}(c)\n\treturn c\n}",
        "func open() *add {\n\tc := &add{}\n\tc.Run(c)\n\tcommands[\"a\"].Run(c)\n\treturn c\n}",
        "type registry struct{ all map[string]Command }\n\nfunc (r *registry) Go() { delete(); r.all[\"a\"].Run() }\n\nvar app = struct{ r registry }{}\n\nfunc f() { app.r.Go() }",
        // A call that gives more values than there are names or results.
        "func two(c *add) (int, int, *add) { return 0, 0, c }\n\nfunc open() *add {\n\tc := &add{}\n\tvar x, y int\n\tx, y = two(c)\n\t_, _ = x, y\n\treturn c\n}",
        "func two(c *add) (int, int, *add) { return 0, 0, c }\n\nfunc open() *add {\n\tc := &add{}\n\tvar x, y = two(c)\n\t_, _ = x, y\n\treturn c\n}",
        "func two(c *add) (int, int, *add) { return 0, 0, c }\n\nfunc one(c *add) (int, int) { return two(c) }\n\nfunc open() *add {\n\tc := &add{}\n\tone(c)\n\treturn c\n}",
        "func none(c *add) { return c }\n\nfunc open() *add {\n\tc := &add{}\n\tnone(c)\n\treturn c\n}",
        // `append` and a conversion of nothing.
        "func open() *add {\n\tc := &add{}\n\tappend()[0] = c\n\treturn c\n}",
        "type list []*add\n\nfunc open() *add {\n\tc := &add{}\n\tlist()[0] = c\n\treturn c\n}",
        "func f() {\n\tall := map[string]map[string]int{}\n\tall = append()\n\tfor k := range all {\n\t\tm := all[k]\n\t\tcommands[k] = &add{m}\n\t}\n}",
        "func f() {\n\tall := map[string]map[string]int{}\n\tall[\"y\"] = append()\n\tfor k := range all {\n\t\tm := all[k]\n\t\tcommands[k] = &add{m}\n\t}\n}",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("go.mod"), "module probe\n\ngo 1.27\n").unwrap();
        fs::write(src.join("main.go"), text.replace("BODY", body)).unwrap();
        let program = extract_go(&src).unwrap_or_else(|e| panic!("{body}\n{e}"));
        let found: Vec<&str> = program
            .unsupported
            .iter()
            .map(|u| u.construct.as_str())
            // `app` of the last one has a type the rules cannot write.
            .filter(|c| !c.starts_with(UNCOMPUTED_PACKAGE_VARIABLE))
            .collect();
        let mut want = vec!["cgo (import \"C\")"];
        if body.contains("commands[k]") {
            // Two elements of what `append()` gives may be the same map.
            want.push("slice or map shared with a value that package variables hold, which one of them changes");
        }
        assert_eq!(found, want, "{body}");
    }
}

/// Issue #231: `append()` where the commands of two registries of one type
/// are told apart ended the frontend with a panic. What it gives is not
/// known, so the registries are not told apart.
#[test]
fn an_append_of_nothing_beside_two_registries_leaves_its_reason() {
    let text = "import \"C\"

type Command interface{ Run() }

type Group struct {
	cmds  map[string]Command
	list  []Command
	calls int
}

func (g *Group) Add(name string, c Command) { g.cmds[name] = c }
func (g *Group) Dispatch(name string)       { g.calls++; g.cmds[name].Run() }

var root = Group{cmds: map[string]Command{}}
var remote = Group{cmds: map[string]Command{}}

type remoteCmd struct{}

func (remoteCmd) Run() { remote.Dispatch(\"add\") }

type addCmd struct{}

func (addCmd) Run() {}

func main() {
	root.Add(\"remote\", remoteCmd{})
	remote.Add(\"add\", addCmd{})
	BODY
	root.Dispatch(\"remote\")
}
";
    for (body, stops) in [
        ("root.calls = 0", 0),
        ("root.list = append()", 1),
        ("println(append())", 1),
    ] {
        let program = program_of(&text.replace("BODY", body));
        let found: Vec<&str> = program
            .unsupported
            .iter()
            .filter(|u| {
                u.construct
                    .starts_with("registry that is not behind a pointer")
            })
            .map(|u| u.excerpt.as_str())
            .collect();
        assert_eq!(found.len(), stops, "{body}: {found:?}");
        let first = &program.unsupported[0];
        assert_eq!(first.construct, "cgo (import \"C\")", "{body}");
    }
}

/// Issue #231: `type grow[P any] struct{ next *grow[*P] }` is an error in Go,
/// for it has no end. In a module that uses cgo the errors are passed over,
/// and the frontend went on through the instances of it forever.
#[test]
fn a_generic_type_without_an_end_leaves_its_reason() {
    let text = "import \"C\"

type Command interface{ Run() }

type say struct {
	m map[string]int
	g *grow[int]
}

func (s *say) Run() { s.m[\"a\"]++ }

type grow[P any] struct {
	n    int
	next FIELD
}

var commands = map[string]Command{}

var all grow[string]

func open(g *grow[int]) *say {
	s := &say{g: g}
	commands[\"b\"] = s
	return s
}

func main() {
	var g grow[int]
	h := g
	commands[\"a\"] = &say{map[string]int{}, &h}
	open(&g).Run()
	all.next = g.next
}
";
    for field in [
        "*grow[*P]",
        "*grow[[]P]",
        "grow[*P]",
        "map[string]grow[map[string]P]",
    ] {
        let program = program_of(&text.replace("FIELD", field));
        let first = &program.unsupported[0];
        assert_eq!(first.construct, "cgo (import \"C\")", "{field}");
    }
}

/// Issue #231: a value of an outside package has no type here. Wherever it
/// is next to a pointer that is followed, the reason is the import; a method
/// that gave one to a standard function ended the frontend with a panic.
#[test]
fn values_of_an_outside_package_leave_their_reason() {
    let text = "package main

import (
	\"errors\"
	\"fmt\"
	\"os\"
	\"slices\"

	\"example.com/style\"
)

type Command interface{ Run() }

type Registry struct{ cmds []Command }

type line struct {
	r    *Registry
	hook func(*Registry)
	any  any
}

func (l line) Error() string { return \"line\" }

type App struct{ commands Registry }

var app = &App{}

var lines []line

func (r *Registry) Show() {
	l := line{r: r}
	BODY
}

func made() *Registry {
	r := &Registry{}
	l := line{r: r}
	BODY
	return r
}

func main() { app.commands.Show(); fmt.Println(made(), len(lines), errors.New(\"\"), os.Args, slices.Max([]int{1})) }
";
    for body in [
        "fmt.Println(l, style.Bold(\"x\"))",
        "fmt.Println(style.Bold(\"x\"), l)",
        "fmt.Fprintln(style.Out, l)",
        "fmt.Println(fmt.Sprint(style.Bold, l))",
        "slices.SortFunc([]line{l}, style.Less)",
        "_ = errors.Join(style.Err, l)",
        "_ = slices.Index(style.Lines, l)",
        "lines = append(lines, style.Lines...)",
        "xs := append(style.Lines, l); fmt.Println(xs)",
        "t := style.Theme{Of: r}; fmt.Println(t)",
        "t := style.New(l); t.Of = r; fmt.Println(t, l)",
        "l.any = style.Default; l.hook = style.Hook; l.hook(r)",
        "for _, x := range style.Lines { x.r = r; fmt.Println(x, l) }",
        "switch x := style.Default.(type) { case *Registry: x = r; default: fmt.Println(x, l) }",
        "f := style.Default.(func(line, int)); f(l, style.N)",
        "copy(style.Lines, []line{l})",
        "x, ok := style.Table[r]; fmt.Println(x, ok, l)",
        "defer style.Close(l); defer fmt.Println(style.N, l)",
        "func(a any, b ...any) { fmt.Println(a, l) }(style.N, l)",
        "fmt.Println(l, style.Pair[int, string]{}, [style.N]int{}, map[style.Key]*Registry{style.K: r})",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(
            src.join("go.mod"),
            "module probe\n\ngo 1.27\n\nrequire example.com/style v1.0.0\n",
        )
        .unwrap();
        fs::write(src.join("main.go"), text.replace("BODY", body)).unwrap();
        let program = extract_go(&src).unwrap_or_else(|e| panic!("{body}\n{e}"));
        let reason = "import from outside the module and the standard library (example.com/style)";
        assert!(
            program.unsupported.iter().any(|u| u.construct == reason),
            "{body}\n{:?}",
            program.unsupported
        );
    }
}

/// Issue #71: the most bits each call can give, for the runtime's cap.
/// Constants and conversions, every value a local gets, what every call
/// of a function passes for its parameter, os.Create's 0666; none for a
/// field, a package variable, a call's result, an index.
#[test]
fn file_modes_record_the_most_bits_each_call_can_give() {
    let program = extract_go(&repo().join("tests/fixtures/go/modes/src")).unwrap();
    let bound = |name: &str| -> Vec<Option<u64>> {
        modes_of(&program, name).iter().map(|m| m.bound).collect()
    };
    assert_eq!(bound("literal"), [Some(0o755)]);
    assert_eq!(bound("named"), [Some(0o750), Some(0o600)]);
    assert_eq!(bound("param"), [Some(0o644)]);
    assert_eq!(bound("local"), [Some(0o644)]);
    assert_eq!(bound("member"), [None]);
    // `var sharedPerm os.FileMode = 0o640`, which no code changes (issue
    // #72; it had none before).
    assert_eq!(bound("global"), [Some(0o640)]);
    assert_eq!(bound("converted"), [Some(0o750)]);
    assert_eq!(bound("expression"), [Some(0o666)]);
    assert_eq!(bound("fromCall"), [None]);
    assert_eq!(bound("fromEnv"), [None]);
    assert_eq!(bound("unknownIndex"), [None]);
    assert_eq!(bound("create"), [Some(0o666)]);
    assert_eq!(bound("openFile"), [Some(0o644)]);
    let save = function(&program, "internal/store/store.go", "Save");
    assert_eq!(save.file_modes[0].bound, Some(0o600));

    // The shapes the reviews of PR #70 passed a wider mode through.
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("go.mod"), "module shapes\n\ngo 1.27\n").unwrap();
    fs::write(
        src.join("main.go"),
        r#"package main

import "os"

type cfg struct{ mode os.FileMode }

func (c cfg) write(p string, perm os.FileMode) error { return os.WriteFile(p, nil, perm) }

func save(p string, perm os.FileMode) error { return os.WriteFile(p, nil, perm) }

func saveAll(p string, perm os.FileMode) error { return save(p, perm|0o040) }

func widened(p string, perm os.FileMode) error {
	if p == "" {
		perm = 0o777
	}
	return os.WriteFile(p, nil, perm)
}

func asValue(p string, perm os.FileMode) error { return os.WriteFile(p, nil, perm) }

func recursive(p string, perm os.FileMode, n int) error {
	if n > 0 {
		return recursive(p, perm|1, n-1)
	}
	return os.Mkdir(p, perm)
}

func pointer(p string) error {
	m := os.FileMode(0o600)
	bump(&m)
	return os.WriteFile(p, nil, m)
}

func bump(m *os.FileMode) { *m = 0o777 }

var unwritten os.FileMode = 0o600
var rewritten os.FileMode = 0o600
var addressed os.FileMode = 0o600
var zero os.FileMode
var pair, other = twoModes()

func twoModes() (os.FileMode, os.FileMode) { return 0o600, 0o644 }

func pkgVars(p string) error {
	rewritten |= 0o077
	bump(&addressed)
	_ = os.WriteFile(p, nil, unwritten)
	_ = os.WriteFile(p, nil, rewritten)
	_ = os.WriteFile(p, nil, addressed)
	_ = os.WriteFile(p, nil, zero)
	_ = os.WriteFile(p, nil, other)
	return os.WriteFile(p, nil, pair)
}

func masked(p string, umask os.FileMode) error {
	m := os.FileMode(0o700)
	m &^= umask
	m |= 0o040
	return os.MkdirAll(p, m)
}

func closure(p string) error {
	w := func(perm os.FileMode) error { return os.WriteFile(p, nil, perm) }
	return w(0o600)
}

func main() {
	_ = save("a", 0o600)
	_ = saveAll("b", 0o604)
	_ = widened("c", 0o600)
	f := asValue
	_ = f("d", 0o777)
	_ = recursive("e", 0o700, 2)
	_ = pointer("f")
	_ = masked("g", 0o022)
	_ = closure("h")
	_ = cfg{0o600}.write("i", 0o600)
	_ = pkgVars("j")
}
"#,
    )
    .unwrap();
    let program = extract_go(&src).unwrap();
    let bound = |name: &str| -> Vec<Option<u64>> {
        let f = function(&program, "main.go", name);
        f.file_modes.iter().map(|m| m.bound).collect()
    };
    // `save` is called with 0o600 and with saveAll's 0o604|0o040.
    assert_eq!(bound("save"), [Some(0o644)]);
    assert_eq!(bound("widened"), [Some(0o777)]);
    assert_eq!(bound("asValue"), [None]);
    assert_eq!(bound("recursive"), [None]);
    assert_eq!(bound("pointer"), [None]);
    assert_eq!(bound("masked"), [Some(0o740)]);
    assert_eq!(bound("closure"), [None]);
    // Issue #72 (Argus's review of PR #70, note 1): a package variable no
    // code changes has its initial value's bound (the zero value: 0); one
    // that is assigned, `|=`-ed or has its address taken, or shares one
    // expression with another, has none.
    assert_eq!(
        bound("pkgVars"),
        [Some(0o600), None, None, Some(0), None, None]
    );
    let method = program
        .modules
        .iter()
        .flat_map(|m| &m.items)
        .find_map(|i| match i {
            Item::Class(c) if c.name == "cfg" => {
                c.methods.iter().find(|m| m.function.name == "write")
            }
            _ => None,
        })
        .expect("cfg.write");
    assert_eq!(method.function.file_modes[0].bound, None);
}

/// Issue #71 at the worst shapes, n = 2000: a chain of functions passing
/// the mode on, one local assigned from itself again and again, one
/// function called from 2000 places. The bounds are read once per name.
#[test]
fn mode_bounds_read_in_seconds() {
    let n = 2000;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("go.mod"), "module worst\n\ngo 1.27\n").unwrap();
    let mut text = String::from(
        "package main\n\nimport \"os\"\n\nfunc f0(p string, perm os.FileMode) error { return os.WriteFile(p, nil, perm) }\n\n",
    );
    for i in 1..n {
        text.push_str(&format!(
            "func f{i}(p string, perm os.FileMode) error {{ return f{}(p, perm) }}\n",
            i - 1
        ));
    }
    // Issue #72: a chain of 2000 package variables, and one that 2000
    // calls read; each is read once.
    text.push_str("\nvar g0 os.FileMode = 0o600\n");
    for i in 1..n {
        text.push_str(&format!("var g{i} = g{}\n", i - 1));
    }
    text.push_str("var shared os.FileMode = 0o640\n\nfunc pkgChain(p string) error {\n");
    text.push_str(&format!("\t_ = os.WriteFile(p, nil, g{})\n", n - 1));
    for _ in 0..n {
        text.push_str("\t_ = os.WriteFile(p, nil, shared)\n");
    }
    text.push_str("\treturn nil\n}\n");
    text.push_str("\nfunc again(p string) error {\n\tm := os.FileMode(0o600)\n");
    // `m = m` too: the mode source lists of a local once grew with every
    // such line at every level.
    for _ in 0..n {
        text.push_str("\tm = m | 0o040\n\tm = m\n");
    }
    text.push_str("\treturn os.WriteFile(p, nil, m)\n}\n\nfunc save(p string, perm os.FileMode) error { return os.WriteFile(p, nil, perm) }\n\nfunc main() {\n");
    text.push_str(&format!(
        "\t_ = f{}(\"a\", 0o600)\n\t_ = again(\"b\")\n\t_ = pkgChain(\"d\")\n",
        n - 1
    ));
    for _ in 0..n {
        text.push_str("\t_ = save(\"c\", 0o600)\n");
    }
    text.push_str("}\n");
    fs::write(src.join("main.go"), text).unwrap();
    let started = std::time::Instant::now();
    let program = extract_go(&src).unwrap();
    let took = started.elapsed();
    assert!(took.as_secs() < 30, "{took:?}");
    let bound = |name: &str| function(&program, "main.go", name).file_modes[0].bound;
    // The chain is longer than the frontend follows: no bound.
    assert_eq!(bound("f0"), None);
    assert_eq!(bound("again"), None);
    assert_eq!(bound("save"), Some(0o600));
    let chain = &function(&program, "main.go", "pkgChain").file_modes;
    assert_eq!(chain.len(), n + 1);
    assert_eq!(chain[0].bound, None);
    assert!(chain[1..].iter().all(|m| m.bound == Some(0o640)));
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn links_type_errors_and_a_missing_go_mod_stop_the_reading() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    copy_dir(&repo().join("tests/fixtures/go/modes/src"), &src);
    // A link inside the module.
    let text = |err: rustport::error::Error| {
        format!("{} {}", err.message(), err.log().unwrap_or_default())
    };
    std::os::unix::fs::symlink("/etc/hostname", src.join("leak.go")).unwrap();
    let log = text(extract_go(&src).unwrap_err());
    assert!(log.contains("link") && log.contains("leak.go"), "{log}");
    fs::remove_file(src.join("leak.go")).unwrap();
    // A type error with nothing unsupported: the original would not build.
    fs::write(
        src.join("broken.go"),
        "package main\n\nfunc broken() int { return \"x\" }\n",
    )
    .unwrap();
    let log = text(extract_go(&src).unwrap_err());
    assert!(log.contains("type error"), "{log}");
    fs::remove_file(src.join("broken.go")).unwrap();
    // No go.mod.
    fs::remove_file(src.join("go.mod")).unwrap();
    let log = text(extract_go(&src).unwrap_err());
    assert!(log.contains("go.mod"), "{log}");
    // The source folder itself as a link.
    let link = dir.path().join("linked");
    std::os::unix::fs::symlink(&src, &link).unwrap();
    let log = text(extract_go(&link).unwrap_err());
    assert!(log.contains("링크"), "{log}");
}

/// Go stamps version control information into a binary when the module
/// is inside a repository (`-buildvcs=auto`) and runs `git status` for it.
/// Inside the build's confinement git cannot read the repository and fails
/// with 128, so a Go build in a checkout with a `.git` folder (CI) failed
/// while one in a worktree (whose `.git` file the confined Go may not read)
/// built. Every Go build runs with `-buildvcs=false`: the sample here sits
/// under a `.git` folder and must still build and match its recording.
#[test]
fn go_builds_inside_a_repository_ask_no_version_control() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("repo").join("invstock");
    let from = repo().join("samples/go/invstock");
    copy_dir(&from.join("src"), &sample.join("src"));
    copy_dir(&from.join("cases/basic"), &sample.join("cases/basic"));
    fs::copy(from.join("sample.toml"), sample.join("sample.toml")).unwrap();
    // Not a valid repository: git exits with 128 on it, as it does on a
    // repository it may not read.
    fs::create_dir(dir.path().join("repo/.git")).unwrap();
    let out = rustport()
        .arg("record")
        .arg(&sample)
        .arg("--check")
        .output()
        .unwrap();
    let (stdout, stderr) = (stdout_text(&out), stderr_text(&out));
    assert_eq!(out.status.code(), Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("1/1"), "{stdout}{stderr}");
    assert!(!stderr.contains("VCS"), "{stderr}");
}

/// Reviews of PR #138: bytes gathered in a `strings.Builder` are noted too,
/// a constant below 0x80 is not (a character by itself).
#[test]
fn bytes_gathered_in_a_builder_are_noted() {
    for (body, name) in [
        ("sb.WriteByte(b[0])", "(strings.Builder.WriteByte)"),
        ("sb.WriteByte(0x80)", "(strings.Builder.WriteByte)"),
        (
            "add := sb.WriteByte\n\tadd(b[0])",
            "(strings.Builder.WriteByte)",
        ),
        ("sb.WriteByte(' '); sb.Write(b)", "(strings.Builder.Write)"),
        ("sb.WriteByte(' '); sb.WriteByte(0x7f)", ""),
        ("sb.WriteString(\"x\"); sb.WriteRune('가')", ""),
    ] {
        let notes = notes_of(&format!(
            "import (\n\t\"fmt\"\n\t\"os\"\n\t\"strings\"\n)\n\nfunc main() {{\n\tb, _ := os.ReadFile(\"in\")\n\tvar sb strings.Builder\n\t{body}\n\tfmt.Println(sb.String(), len(b))\n}}\n"
        ));
        assert_eq!(
            notes.len(),
            usize::from(!name.is_empty()),
            "{body}: {notes:?}"
        );
        assert!(notes.iter().all(|n| n.contains(name)), "{body}: {notes:?}");
    }
}

/// Issue #312: a program that reads with `fmt.Scan` and its forms from
/// `os.Stdin`, a `*bufio.Reader` or a string converts. What they read into
/// counts as changed, at any place in the call, and so does the reader; the
/// IR names the functions, for the prompts.
#[test]
fn scanning_functions_change_what_they_read_into() {
    let program = program_of(
        r#"import (
	"bufio"
	"fmt"
	"os"
)

type level int

type raw []byte

type player struct {
	name string
	at   level
}

type table struct {
	in  *bufio.Reader
	top player
}

var total int

func number(n *int) { fmt.Scan(n) }

func ask(p *player) (int, error) { return fmt.Scanln(&p.name, &p.at) }

func each(xs []float64) {
	for i := range xs {
		fmt.Sscan("1", &xs[i])
	}
}

func two(in *bufio.Reader, format string, a, b *int) {
	fmt.Fscanf(in, format, a, b)
}

func show(format string, a *int) { fmt.Printf(format, *a) }

func (t *table) next() { fmt.Fscanln((t.in), &t.top.name) }

func (t table) copied() string {
	fmt.Sscanf("x", "%s", &t.top.name)
	return t.top.name
}

func main() {
	var n int
	var b raw
	var c byte
	var r rune
	var ok bool
	number(&n)
	fmt.Scan(&total, &b, &c, &r, &ok)
	fmt.Fscan(os.Stdin, &n)
	t := &table{in: bufio.NewReader(os.Stdin)}
	ask(&t.top)
	t.next()
	two(t.in, "%d,%d", &n, &total)
	each([]float64{0})
	show("%d", &n)
	fmt.Println(t.copied())
}
"#,
    );
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    assert_eq!(
        program.library_calls,
        [
            "fmt.Fscan",
            "fmt.Fscanf",
            "fmt.Fscanln",
            "fmt.Scan",
            "fmt.Scanln",
            "fmt.Sscan",
            "fmt.Sscanf"
        ]
    );
    for (name, changed) in [
        ("number", &["n"][..]),
        ("ask", &["p"]),
        ("each", &["xs"]),
        ("two", &["in", "a", "b"]),
        ("show", &[]),
    ] {
        let of: Vec<&str> = function(&program, "main.go", name)
            .params
            .iter()
            .filter(|p| p.mutated)
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(of, changed, "{name}");
    }
    let Item::Const(total) = item(&program, "main.go", "total") else {
        panic!("total is no variable");
    };
    assert!(total.mutated);
    let Item::Class(table) = item(&program, "main.go", "table") else {
        panic!("table is no struct");
    };
    let writes: Vec<(&str, bool)> = table
        .methods
        .iter()
        .map(|m| (m.function.name.as_str(), m.mutates_this))
        .collect();
    assert_eq!(writes, [("next", true), ("copied", false)]);
    assert!(
        program_of("import \"fmt\"\n\nfunc main() { fmt.Println(1) }\n")
            .library_calls
            .is_empty()
    );
}

/// Where a program stops at a scanning function, and why.
fn scan_stops(program: &Program) -> Vec<String> {
    program
        .unsupported
        .iter()
        .map(|u| {
            let why = u
                .construct
                .strip_prefix("standard library function outside the v1 runtime (")
                .and_then(|c| c.strip_suffix(')'))
                .unwrap_or(&u.construct);
            format!("{}:{} {why}", u.line, u.column)
        })
        .collect()
}

/// What the runtime's scanner cannot stand in for stops, with what it is:
/// another reader (what is put back there is up to the reader), a target
/// that is not the address of a bool, number, string or `[]byte`, targets
/// the call does not name, and a scanning function as a value.
#[test]
fn scans_from_other_readers_and_into_other_targets_stop() {
    let program = program_of(
        r#"import (
	"bufio"
	"fmt"
	"io"
	"os"
	"strings"
)

type point struct{ x, y int }

func from(r io.Reader, f *os.File, in *bufio.Reader, n *int) {
	fmt.Fscan(r, n)
	fmt.Fscanln(f, n)
	fmt.Fscanf(strings.NewReader("1"), "%d", n)
	fmt.Fscan(in, n)
}

func of[T int | string](v *T) { fmt.Scan(v) }

func main() {
	var p point
	var n int
	var words []string
	args := []any{&n}
	fmt.Scan(&p)
	fmt.Scan(p.x, &n)
	fmt.Scan(&words)
	fmt.Sscan("1", args...)
	fmt.Scanln(args[0])
	fmt.Scan(nil)
	fmt.Scanln()
	read := fmt.Sscan
	read("1", &n)
	from(os.Stdin, os.Stdin, bufio.NewReader(os.Stdin), &n)
	of(&n)
}
"#,
    );
    assert_eq!(
        scan_stops(&program),
        [
            "14:12 fmt.Fscan from io.Reader",
            "15:14 fmt.Fscanln from *os.File",
            "16:13 fmt.Fscanf from *strings.Reader",
            "20:42 fmt.Scan into *T",
            "27:11 fmt.Scan into *main.point",
            "28:11 fmt.Scan into int",
            "29:11 fmt.Scan into *[]string",
            "30:17 fmt.Sscan with a slice of targets",
            "31:13 fmt.Scanln into any",
            "32:11 fmt.Scan into untyped nil",
            "34:14 fmt.Sscan as a value",
        ]
    );
}

/// The reason names a long type by its outer part only: each call of a
/// function that returns a struct of two of its argument's type makes the
/// text of the type twice as long, 4 MB after 18 calls (issue #326).
#[test]
fn a_long_type_of_a_scan_target_is_cut() {
    let nested = |calls: usize| format!("{}0{}", "twice(".repeat(calls), ")".repeat(calls));
    let program = program_of(&format!(
        r#"import "fmt"

type pair[A, B any] struct {{
	a A
	b B
}}

func twice[T any](v T) struct{{ x, y T }} {{ return struct{{ x, y T }}{{v, v}} }}

func both[T any](v T) pair[T, T] {{ return pair[T, T]{{v, v}} }}

func main() {{
	short, long := {}, {}
	fmt.Scan(&short)
	fmt.Scan(&long)
	named, list := both(long), []struct{{ x, y int }}{{}}
	fmt.Scan(&named)
	fmt.Scan(&list)
	fmt.Println(short, long, named, list)
}}
"#,
        nested(2),
        nested(18)
    ));
    assert_eq!(
        scan_stops(&program),
        [
            "16:11 fmt.Scan into *struct{x struct{x int; y int}; y struct{x int; y int}}",
            "17:11 fmt.Scan into *struct{...}",
            "19:11 fmt.Scan into *main.pair[...]",
            "20:11 fmt.Scan into *[]struct{x int; y int}",
        ]
    );
}

/// Go reads into a type over a float with any verb and refuses one that is
/// no float's for `float64` itself; the runtime knows both as an `f64` and
/// refuses it (issue #326). The verb is the one of that target.
#[test]
fn a_verb_that_go_reads_a_defined_float_with_stops() {
    let stops = |call: &str| {
        scan_stops(&program_of(&format!(
            "import \"fmt\"\n\ntype temp float64\n\ntype level int\n\ntype alias = float64\n\nfunc three() (string, string, *temp) {{ return \"1\", \"%d\", new(temp) }}\n\nfunc main() {{\n\tvar t, u temp\n\tvar l level\n\tvar a alias\n\tvar f float64\n\tvar n int\n\tform := \"%d\"\n\t{call}\n\tfmt.Println(t, u, l, a, f, n, form)\n}}\n"
        )))
    };
    for (call, want) in [
        (
            "fmt.Scanf(\"%d\", &t)",
            r#"20:18 fmt.Scanf "%d" into *main.temp"#,
        ),
        (
            "fmt.Sscanf(\"1 2 3\", \"%d %%d %5g %3s\", &n, &t, &u)",
            r#"20:48 fmt.Sscanf "%s" into *main.temp"#,
        ),
    ] {
        assert_eq!(stops(call), [want], "{call}");
    }
    for call in [
        "fmt.Scanf(\"%f %5g\", &t, &u)",
        "fmt.Scanf(\"%v\", &t)",
        "fmt.Scanf(\"%d %d\", &l, &n)",
        // The same error as Go's.
        "fmt.Scanf(\"%d %d\", &a, &f)",
        "fmt.Scanf(\"%5%%v\", &t)",
        "fmt.Scanf(\"%v\", &t, &u)",
        "fmt.Scan(&t)",
        // Not known: a limit the documentation names.
        "fmt.Scanf(form, &t)",
        "fmt.Sscanf(three())",
    ] {
        assert!(stops(call).is_empty(), "{call}: {:?}", stops(call));
    }
}

/// `%x` and `%q` can make a string that is not UTF-8, which the runtime's
/// cannot hold; the other verbs read characters, U+FFFD for a bad byte, as
/// in Go. A format that is not known counts as one that may.
#[test]
fn scanning_text_from_hex_or_quotes_is_noted() {
    let noted = |call: &str| {
        let notes = notes_of(&format!(
            "import \"fmt\"\n\nfunc main() {{\n\tvar s string\n\tvar b []byte\n\tvar n int\n\tf := \"%x\"\n\t{call}\n\tfmt.Println(s, b, n, f)\n}}\n"
        ));
        notes.iter().any(|n| n.contains("(fmt.Sscanf)"))
    };
    for call in [
        "fmt.Sscanf(\"4a\", \"%x\", &s)",
        "fmt.Sscanf(\"4a\", \"%d %12X\", &n, &s)",
        "fmt.Sscanf(\"4a\", \"%q\", &b)",
        "fmt.Sscanf(\"4a\", f, &s)",
    ] {
        assert!(noted(call), "{call}");
    }
    for call in [
        "fmt.Sscanf(\"4a\", \"%x\", &n)",
        "fmt.Sscanf(\"4a\", \"%5s%%x\", &s)",
        "fmt.Sscanf(\"4a\", \"%5s%3%x\", &s)",
        "fmt.Sscanf(\"4a\", f, &n)",
        "fmt.Sscan(\"4a\", &s, &b)",
    ] {
        assert!(!noted(call), "{call}");
    }
}
