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
            s(&["local", "literal", "literal"])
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
