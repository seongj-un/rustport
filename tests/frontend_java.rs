//! The Java frontend (`frontends/java`, issue #344) on the fixtures of
//! `tests/fixtures/java`: classes, records, enums, interfaces and nested
//! classes with what the skeleton rules need to know of them (where null can
//! be, what a call can end in, what changes, what is written), the constructs
//! it lists as unsupported and the folders it refuses. Needs a JDK of 17 or
//! later on `PATH`; what a JDK writes does not depend on its version, but
//! for the syntax of `modern`, which needs 21.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustport::frontend_jvm::{extract_java, extract_java_from, extract_java_within};
use rustport::ir::{
    ClassField, FileMode, Function, InitStep, Item, JvmFunction, JvmKind, JvmType, Program, Type,
    WildcardBound,
};

const MIB: u64 = 1024 * 1024;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/java")
        .join(name)
}

fn read(name: &str) -> Program {
    extract_java(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A source folder with these files.
fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = dir.path().join("src").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

fn read_files(files: &[(&str, &str)]) -> Program {
    let dir = folder(files);
    extract_java(&dir.path().join("src")).unwrap_or_else(|e| panic!("{e}"))
}

/// The frontend's own words for why it does not read a folder.
fn refusal(files: &[(&str, &str)]) -> String {
    refused(&folder(files).path().join("src"))
}

fn refused(src: &Path) -> String {
    let error = extract_java(src).expect_err("the folder is refused");
    error.log().expect("the frontend says why").to_string()
}

/// The JDK that read the program: 25 of `javac 25.0.5.1`.
fn jdk(program: &Program) -> u32 {
    let version = program.frontend.strip_prefix("javac ").unwrap();
    version.split('.').next().unwrap().parse().unwrap()
}

/// Fixtures name no type twice, so an item is found without its file.
fn item<'a>(program: &'a Program, name: &str) -> &'a Item {
    let mut items = program.modules.iter().flat_map(|m| &m.items);
    items
        .find(|i| i.name() == name)
        .unwrap_or_else(|| panic!("no item {name}"))
}

fn jvm<'a>(program: &'a Program, name: &str) -> &'a JvmType {
    item(program, name).jvm().unwrap()
}

fn fields<'a>(program: &'a Program, name: &str) -> &'a [ClassField] {
    match item(program, name) {
        Item::Class(c) => &c.fields,
        Item::Interface(i) => &i.jvm.as_ref().unwrap().fields,
        other => panic!("{other:?}"),
    }
}

fn field<'a>(program: &'a Program, class: &str, name: &str) -> &'a ClassField {
    let mut all = fields(program, class).iter();
    all.find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no field {class}.{name}"))
}

fn methods(program: &Program, class: &str) -> Vec<Function> {
    match item(program, class) {
        Item::Class(c) => c.methods.iter().map(|m| m.function.clone()).collect(),
        Item::Interface(i) => i.methods.iter().map(|m| m.function.clone()).collect(),
        other => panic!("{other:?}"),
    }
}

fn facts(function: &Function) -> &JvmFunction {
    function.jvm.as_ref().unwrap()
}

/// A method or constructor by its signature.
fn function(program: &Program, class: &str, signature: &str) -> Function {
    let made = jvm(program, class).constructors.iter().cloned();
    made.chain(methods(program, class))
        .find(|f| facts(f).signature == signature)
        .unwrap_or_else(|| panic!("no {class}.{signature}"))
}

/// A type on one line: `?` behind what may be null.
fn shown(ty: &Type) -> String {
    let all = |types: &[Type]| types.iter().map(shown).collect::<Vec<_>>().join(", ");
    match ty {
        Type::Void => "void".into(),
        Type::Boolean => "boolean".into(),
        Type::String => "String".into(),
        Type::JvmInt { bits } => format!("i{bits}"),
        Type::JvmFloat { bits } => format!("f{bits}"),
        Type::JvmChar => "char".into(),
        Type::JvmBoxed { of } => format!("Box({})", shown(of)),
        Type::JvmArray { element } => format!("{}[]", shown(element)),
        Type::JvmNullable { target } => format!("{}?", shown(target)),
        Type::JvmWildcard { bound, target } => match (bound, target) {
            (WildcardBound::None, None) => "?".into(),
            (WildcardBound::Extends, Some(t)) => format!("? extends {}", shown(t)),
            (WildcardBound::Super, Some(t)) => format!("? super {}", shown(t)),
            other => panic!("{other:?}"),
        },
        Type::TypeParam { name } => name.clone(),
        Type::Named { name, args, .. } | Type::Runtime { name, args } if args.is_empty() => {
            name.clone()
        }
        Type::Named { name, args, .. } | Type::Runtime { name, args } => {
            format!("{name}<{}>", all(args))
        }
        other => panic!("{other:?}"),
    }
}

/// The parameters and the result: `(String?, i32) -> i32`.
fn header(function: &Function) -> String {
    let params: Vec<String> = function.params.iter().map(|p| shown(&p.ty)).collect();
    format!("({}) -> {}", params.join(", "), shown(&function.returns))
}

fn types(all: &[Type]) -> Vec<String> {
    all.iter().map(shown).collect()
}

/// The field or `{}` of each step, with its line.
fn steps(all: &[InitStep]) -> Vec<(&str, u32)> {
    all.iter()
        .map(|s| (s.field.as_deref().unwrap_or("{}"), s.snippet.span.line))
        .collect()
}

fn unsupported(program: &Program) -> Vec<(u32, &str)> {
    let all = program.unsupported.iter();
    all.map(|u| (u.line, u.construct.as_str())).collect()
}

#[test]
fn a_program_reads_into_packages_with_their_types() {
    let program = read("shapes");
    assert_eq!(program.lang, "java");
    assert!(jdk(&program) >= 17, "{}", program.frontend);
    assert_eq!(unsupported(&program), []);
    assert_eq!(program.entry.as_deref(), Some("shop/Main.java"));
    let main = program.main_class.as_ref().unwrap();
    assert_eq!(
        (main.name.as_str(), main.file.as_str()),
        ("Main", "shop/Main.java")
    );
    let read: Vec<(&str, Vec<&str>)> = program
        .modules
        .iter()
        .map(|m| (m.file.as_str(), m.items.iter().map(Item::name).collect()))
        .collect();
    assert_eq!(
        read,
        [
            (
                "shop/Main.java",
                vec![
                    "Main",
                    "Main.Counter",
                    "Main.Idle",
                    "Main.Pair",
                    "Main.Rule",
                    "Main.1Longest",
                    "Main.1"
                ]
            ),
            ("shop/model/Free.java", vec!["Free"]),
            ("shop/model/Money.java", vec!["Money"]),
            ("shop/model/Price.java", vec!["Price"]),
            ("shop/model/Unit.java", vec!["Unit", "Unit.1"]),
        ]
    );
    let package = program.modules[1].package.as_ref().unwrap();
    assert_eq!(
        (
            package.dir.as_str(),
            package.name.as_str(),
            package.path.as_str()
        ),
        ("shop/model", "model", "shop.model")
    );
    let imports: Vec<(&str, Option<&str>)> = program.modules[0]
        .imports
        .iter()
        .map(|i| (i.from.as_str(), i.file.as_deref()))
        .collect();
    assert_eq!(
        imports[0],
        ("shop.model.Money", Some("shop/model/Money.java"))
    );
    assert_eq!(imports[1], ("java.util.ArrayList", None));
    assert_eq!(imports.len(), 7);
    assert_eq!(program.modules[0].imports[0].names[0].name, "zero");

    let kinds: Vec<(&str, JvmKind, &str, String)> =
        ["Main", "Main.Rule", "Money", "Unit", "Unit.1"]
            .into_iter()
            .map(|name| {
                let j = jvm(&program, name);
                (name, j.kind, j.binary_name.as_str(), j.modifiers.join(" "))
            })
            .collect();
    assert_eq!(
        kinds,
        [
            ("Main", JvmKind::Class, "shop.Main", "public".into()),
            (
                "Main.Rule",
                JvmKind::Interface,
                "shop.Main$Rule",
                "abstract static".into()
            ),
            (
                "Money",
                JvmKind::Record,
                "shop.model.Money",
                "public final".into()
            ),
            (
                "Unit",
                JvmKind::Enum,
                "shop.model.Unit",
                "public sealed".into()
            ),
            (
                "Unit.1",
                JvmKind::Class,
                "shop.model.Unit$1",
                "final".into()
            ),
        ]
    );
    assert_eq!(types(&jvm(&program, "Price").permits), ["Money", "Free"]);
    assert_eq!(types(&jvm(&program, "Money").implements), ["Price"]);

    // What the document holds is what the structs hold.
    let text = serde_json::to_string(&program).unwrap();
    assert_eq!(Program::from_json(&text).unwrap(), program);
}

#[test]
fn a_nested_class_says_what_it_takes_from_around_it() {
    let program = read("shapes");
    let outer = |name: &str| {
        let j = jvm(&program, name);
        let outer = j.outer.as_ref().map(|o| o.name.as_str());
        (outer, j.holds_outer, j.local.as_deref(), j.anonymous)
    };
    assert_eq!(outer("Main"), (None, false, None, false));
    // It sets a field of the outer object; the next one has no use for it.
    assert_eq!(outer("Main.Counter"), (Some("Main"), true, None, false));
    assert_eq!(outer("Main.Idle"), (Some("Main"), false, None, false));
    assert_eq!(outer("Main.Pair"), (Some("Main"), false, None, false));
    assert_eq!(
        outer("Main.1Longest"),
        (Some("Main"), true, Some("limit(int)"), false)
    );
    assert_eq!(
        outer("Main.1"),
        (
            Some("Main"),
            false,
            Some("starting(java.lang.String)"),
            true
        )
    );
    let captures = |name: &str| -> Vec<(String, String)> {
        let all = jvm(&program, name).captures.iter();
        all.map(|c| (c.name.clone(), shown(&c.ty))).collect()
    };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        captures("Main.1Longest"),
        [pair("most", "i32"), pair("spare", "i32")]
    );
    assert_eq!(captures("Main.1"), [pair("prefix", "String")]);
    assert_eq!(captures("Main.Counter"), []);
}

#[test]
fn fields_have_their_constants_and_run_in_order() {
    let program = read("shapes");
    let shown_field = |class: &str, name: &str| {
        let f = field(&program, class, name);
        (shown(&f.ty), f.readonly, f.is_static, f.mutated)
    };
    assert_eq!(
        shown_field("Main", "LIMIT"),
        ("i32".into(), true, true, false)
    );
    assert_eq!(
        shown_field("Main", "id"),
        ("i64".into(), true, false, false)
    );
    assert_eq!(
        shown_field("Main", "made"),
        ("i32".into(), false, true, true)
    );
    assert_eq!(
        shown_field("Main", "NAMES"),
        ("java.util.List<String>".into(), true, true, false)
    );
    let small: Vec<String> = fields(&program, "Main.Idle")
        .iter()
        .map(|f| shown(&f.ty))
        .collect();
    assert_eq!(small, ["i8", "i16", "f32"]);

    let literal = |class: &str, name: &str| field(&program, class, name).literal.clone();
    assert_eq!(literal("Main", "LIMIT"), Some(4096.into()));
    assert_eq!(
        field(&program, "Main", "LIMIT").initializer.as_deref(),
        Some("4 * 1024")
    );
    assert_eq!(literal("Main", "GREETING"), Some("안녕 4096".into()));
    assert!(field(&program, "Main", "GREETING").private);
    assert_eq!(literal("Main", "MARK"), Some(120.into()));
    // No JSON number is NaN; what is computed is no constant.
    assert_eq!(literal("Main", "NONE"), None);
    assert_eq!(literal("Main", "made"), None);
    assert_eq!(literal("Main.Rule", "DEPTH"), Some(3.into()));

    let main = jvm(&program, "Main");
    assert_eq!(
        steps(&main.static_init),
        [("made", 18), ("NAMES", 19), ("{}", 21)]
    );
    assert!(main.static_init[2].snippet.source.starts_with("static {"));
    // `SQUARES[1] = made` may be out of bounds as far as anybody looked.
    assert!(!main.static_plain);
    assert_eq!(
        main.static_raises,
        ["java.lang.ArrayIndexOutOfBoundsException"]
    );
    assert_eq!(steps(&main.instance_init), [("id", 26), ("{}", 29)]);

    let unit = jvm(&program, "Unit");
    assert_eq!(steps(&unit.static_init), [("PIECE", 4), ("KILO", 5)]);
    assert!(unit.static_plain);
    let constants: Vec<(&str, u32, Option<&str>)> = unit
        .constants
        .iter()
        .map(|c| (c.name.as_str(), c.line, c.body.as_deref()))
        .collect();
    assert_eq!(constants, [("PIECE", 4, None), ("KILO", 5, Some("Unit.1"))]);
    assert_eq!(unit.constants[0].source, "PIECE(\"pc\", 1)");
}

#[test]
fn methods_have_a_signature_their_generics_and_what_they_override() {
    let program = read("shapes");
    let largest = function(
        &program,
        "Main",
        "largest(java.util.List,java.util.function.Function,java.lang.Comparable)",
    );
    assert_eq!(
        header(&largest),
        "(java.util.List<? extends T>, java.util.function.Function<? super T, String>, T) -> T"
    );
    assert_eq!(largest.type_params, ["T"]);
    let bounds = &facts(&largest).type_bounds;
    assert_eq!(bounds[0].name, "T");
    assert_eq!(types(&bounds[0].bounds), ["java.lang.Comparable<T>"]);
    assert_eq!(facts(&largest).modifiers, ["static"]);

    let total = function(&program, "Main", "total(Price[])");
    assert!(total.params[0].rest);
    assert_eq!(header(&total), "(Price[]) -> i64");

    let pair = item(&program, "Main.Pair");
    let Item::Class(class) = pair else {
        panic!("{pair:?}")
    };
    assert_eq!(class.type_params, ["A", "B"]);
    assert_eq!(jvm(&program, "Main.Pair").type_bounds.len(), 1);
    assert_eq!(
        header(&function(&program, "Main.Pair", "with(java.lang.Object)")),
        "(C) -> Main.Pair<A, C>"
    );

    // Two constructors, one that Java adds, and the short one of a record.
    let made: Vec<(&str, bool, bool)> = ["Main", "Main.Counter", "Money"]
        .into_iter()
        .flat_map(|name| &jvm(&program, name).constructors)
        .map(facts)
        .map(|f| (f.signature.as_str(), f.implicit, f.compact))
        .collect();
    assert_eq!(
        made,
        [
            ("Main()", false, false),
            ("Main(java.lang.String)", false, false),
            ("Counter()", true, false),
            ("Money(long)", false, true),
            ("Money(java.lang.String)", false, false),
        ]
    );
    let implicit = function(&program, "Main.Counter", "Counter()");
    assert_eq!(implicit.snippet.source, "");
    let Item::Class(class) = item(&program, "Main") else {
        panic!()
    };
    assert_eq!(class.constructor, None);

    let over = |class: &str, signature: &str| {
        let f = function(&program, class, signature);
        (facts(&f).overrides.clone(), facts(&f).overridden)
    };
    assert_eq!(
        over("Main.Rule", "allows(java.lang.String)"),
        (vec![], true)
    );
    assert_eq!(
        over("Main.1", "allows(java.lang.String)"),
        (vec!["Main.Rule.allows(java.lang.String)".into()], false)
    );
    assert_eq!(over("Unit", "factor(int)"), (vec![], true));
    assert_eq!(
        over("Unit", "toString()"),
        (
            vec![
                "java.lang.Enum.toString()".into(),
                "java.lang.Object.toString()".into()
            ],
            false
        )
    );
    // A method of the interface with code of its own is no less a method.
    let both = function(
        &program,
        "Main.Rule",
        "both(java.lang.String,java.lang.String)",
    );
    assert_eq!(facts(&both).modifiers, ["public", "default"]);

    assert!(
        program
            .library_calls
            .contains(&"java.lang.Math.max(int,int)".to_string()),
        "{:?}",
        program.library_calls
    );
    assert!(program.library_calls.is_sorted());
}

#[test]
fn a_type_says_whether_null_can_be_there() {
    let program = read("nulls");
    assert_eq!(unsupported(&program), []);
    let ty = |class: &str, name: &str| shown(&field(&program, class, name).ty);
    assert_eq!(ty("Main", "cached"), "String?");
    assert_eq!(ty("Main", "title"), "String");
    assert_eq!(ty("Main", "COUNTS"), "java.util.Map<String, Box(i32)>");
    // Never set by the constructor.
    assert_eq!(ty("Main.Node", "next"), "Main.Node?");
    assert_eq!(ty("Main.Node", "label"), "String");
    assert_eq!(ty("Main.Entry", "name"), "String");
    assert_eq!(ty("Main.Entry", "note"), "String?");

    let expected = [
        ("Main", "count(java.lang.String)", "(String) -> i32"),
        (
            "Main",
            "made(java.util.Map,java.lang.String)",
            "(java.util.Map<String, Main.Node>, String) -> Main.Node",
        ),
        ("Main", "early(java.lang.String)", "(String?) -> String"),
        ("Main", "upper(java.lang.String)", "(String) -> String"),
        // Called with a null too: that is in the type `T` stands for there.
        ("Main", "same(java.lang.Object)", "(T) -> T"),
        (
            "Main",
            "maybe(java.lang.String)",
            "(String?) -> java.util.Optional<String>",
        ),
        (
            "Main",
            "through(java.util.function.Function,java.lang.String)",
            "(java.util.function.Function<String, String?>, String) -> String?",
        ),
        ("Main", "holes()", "() -> java.util.List<String?>"),
        ("Main", "slots(int)", "(i32) -> String?[]"),
        ("Main", "parts(java.lang.String)", "(String) -> String[]"),
        ("Main", "day(java.lang.String)", "(String) -> String?"),
        ("Main", "sorted(java.lang.String)", "(String?) -> i32"),
        ("Main.Node", "last()", "() -> Main.Node"),
        ("Main.Node", "find(int)", "(i32) -> Main.Node?"),
    ];
    for (class, signature, wanted) in expected {
        let found = header(&function(&program, class, signature));
        assert_eq!(found, wanted, "{class}.{signature}");
    }

    // Where a null ends the program, and nowhere else.
    let mut fail = Vec::new();
    for class in ["Main", "Main.Node", "Main.Entry"] {
        for f in methods(&program, class) {
            assert!(f.raises.is_empty(), "{class}.{}: {:?}", f.name, f.raises);
            if facts(&f)
                .traps
                .contains(&"java.lang.NullPointerException".to_string())
            {
                fail.push(f.name);
            }
        }
    }
    assert_eq!(fail, ["unboxed", "sorted", "unsafe"]);
}

#[test]
fn a_method_says_what_a_call_can_end_in() {
    let program = read("raises");
    assert_eq!(unsupported(&program), []);
    let expected: &[(&str, &[&str], &[&str])] = &[
        // Nothing on the way out notices: the program ends there.
        (
            "unnoticed(int[],int)",
            &[],
            &["java.lang.ArrayIndexOutOfBoundsException"],
        ),
        // A caller catches it, or runs a `finally`.
        (
            "noticed(int[],int)",
            &["java.lang.ArrayIndexOutOfBoundsException"],
            &[],
        ),
        ("catching(int[],int)", &[], &[]),
        (
            "underFinally(int,int)",
            &["java.lang.ArithmeticException"],
            &[],
        ),
        ("between(int,int)", &["java.lang.ArithmeticException"], &[]),
        ("cleaning()", &["java.lang.ArithmeticException"], &[]),
        // A divisor that is a constant, and no whole numbers.
        ("divided(int)", &[], &[]),
        ("real(double)", &[], &[]),
        ("parsed(java.lang.String)", &["Main$Bad"], &[]),
        ("summed(java.util.List)", &["Main$Bad"], &[]),
        ("referred(java.util.List)", &["Main$Bad"], &[]),
        ("stepped(Main.Step,int)", &["Main$Checked"], &[]),
        ("rethrown(java.lang.String)", &["Main$Bad"], &[]),
        ("read(java.nio.file.Path)", &["java.io.IOException"], &[]),
        ("missing(java.nio.file.Path)", &[], &[]),
        ("swallowed()", &[], &[]),
        // What the JDK calls back: `compareTo` and `toString`.
        ("ordered(java.util.List)", &["Main$Bad"], &[]),
        ("shown(Main.Row)", &["Main$Worse"], &[]),
        (
            "asText(java.lang.Object)",
            &[],
            &["java.lang.ClassCastException"],
        ),
        ("checkedText(java.lang.Object)", &[], &[]),
        ("fixed()", &[], &["java.lang.UnsupportedOperationException"]),
        (
            "removing(java.util.List)",
            &[],
            &["java.util.ConcurrentModificationException"],
        ),
        ("needed(java.util.Optional)", &["Main$Bad"], &[]),
        ("down(int)", &["Main$Bad"], &[]),
        ("loaded()", &[], &["java.lang.ExceptionInInitializerError"]),
    ];
    for (signature, raises, traps) in expected {
        let f = function(&program, "Main", signature);
        assert_eq!(f.raises, *raises, "{signature}");
        assert_eq!(facts(&f).traps, *traps, "{signature}");
        assert_eq!(f.throws, !raises.is_empty(), "{signature}");
        assert_eq!(f.throws_because.is_empty(), raises.is_empty());
    }
    let read = function(&program, "Main", "read(java.nio.file.Path)");
    assert_eq!(facts(&read).declared_throws, ["java.io.IOException"]);
    assert_eq!(
        read.throws_because,
        [
            "Files.newBufferedReader raises java.io.IOException (line 142)",
            "BufferedReader.close raises java.io.IOException (line 142)",
            "BufferedReader.readLine raises java.io.IOException (line 143)",
        ]
    );
    // A method without code ends as those that override it.
    let step = function(&program, "Main.Step", "run(int)");
    assert_eq!(step.raises, ["Main$Checked"]);
    assert_eq!(step.throws_because, ["calls Main.Failing.run(int)"]);

    let table = jvm(&program, "Main.Table");
    assert_eq!(table.static_raises, ["java.lang.NumberFormatException"]);
    let chain = |name: &str| match item(&program, name) {
        Item::Class(c) => c.error_chain.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        chain("Main.Worse"),
        [
            "Main$Bad",
            "java.lang.RuntimeException",
            "java.lang.Exception",
            "java.lang.Throwable"
        ]
    );
    assert!(chain("Main.Row").is_empty());
}

#[test]
fn a_class_says_what_changes_and_whether_two_are_told_apart() {
    let program = read("changes");
    assert_eq!(unsupported(&program), []);
    let because = |name: &str| {
        let j = jvm(&program, name);
        assert_eq!(j.changed, !j.changed_because.is_empty(), "{name}");
        j.changed_because.clone()
    };
    // Set by the constructor, or nothing but a collection of its own.
    for name in [
        "Main",
        "Main.Point",
        "Main.Bag",
        "Main.Builder",
        "Main.Token",
        "Main.Holder",
        "Main.Mode",
    ] {
        assert!(because(name).is_empty(), "{name}: {:?}", because(name));
    }
    assert_eq!(
        because("Main.Moved"),
        ["sets x in Main.Moved.move (line 24)"]
    );
    assert_eq!(because("Main.Open"), ["sets width in Main.main (line 140)"]);
    // Others hold the object before its constructor has set the field.
    assert_eq!(
        because("Main.Leaking"),
        ["sets number in Main.Leaking.new (line 69)"]
    );
    // One object may be used by the class above and below it.
    for name in ["Main.Base", "Main.Derived", "Main.Beside"] {
        assert_eq!(
            because(name),
            ["sets level in Main.Derived.raise (line 79)"],
            "{name}"
        );
    }

    let changing: Vec<String> = ["Main.Moved", "Main.Open", "Main.Bag", "Main.Point"]
        .into_iter()
        .filter_map(|name| match item(&program, name) {
            Item::Class(c) => Some(&c.methods),
            _ => None,
        })
        .flatten()
        .filter(|m| m.mutates_this)
        .map(|m| m.function.name.clone())
        .collect();
    assert_eq!(changing, ["move", "twice"]);
    assert!(field(&program, "Main", "total").mutated);
    assert!(!field(&program, "Main", "untouched").mutated);
    assert!(!field(&program, "Main.Builder", "size").mutated);

    let all = ["Token", "Key", "Item", "Same", "Holder", "Mode", "Point"];
    let apart: Vec<&str> = all
        .into_iter()
        .filter(|name| jvm(&program, &format!("Main.{name}")).identity)
        .collect();
    // `==`; `contains` and the `equals` of a record on a class without one.
    assert_eq!(apart, ["Token", "Key", "Item", "Same"]);
}

/// Through what it calls on its own object, and what overrides it.
#[test]
fn a_method_that_changes_its_object_is_known_by_its_calls() {
    let program = read_files(&[(
        "A.java",
        r#"class A {
    int n;

    static class Base {
        int level;
        void up() { level++; }
        void both() { up(); }
        void hook() { }
        void none() { new Base().up(); }
    }

    static class Sub extends Base {
        void more() { super.up(); }
        void inherited() { level = 3; }
        void hook() { this.more(); }
    }

    class In {
        int own;
        void outer() { n++; }
        void around() { bump(); }
        void later() { Runnable r = () -> own++; r.run(); }
    }

    void bump() { n++; }
    void other(A a) { a.bump(); }
    void loop(int i) { if (i > 0) back(i - 1); }
    void back(int i) { loop(i); }

    public static void main(String[] args) { new A().new In().around(); }
}
"#,
    )]);
    let changing = |class: &str| -> Vec<String> {
        let Item::Class(class) = item(&program, class) else {
            panic!("{class}")
        };
        let all = class.methods.iter().filter(|m| m.mutates_this);
        all.map(|m| m.function.name.clone()).collect()
    };
    assert_eq!(changing("A"), ["bump"]);
    assert_eq!(changing("A.Base"), ["up", "both", "hook"]);
    assert_eq!(changing("A.Sub"), ["more", "inherited", "hook"]);
    assert_eq!(changing("A.In"), ["later"]);
}

#[test]
fn a_write_has_its_path_and_the_bits_of_a_new_file() {
    let program = read("writes");
    assert_eq!(unsupported(&program), []);
    let shown = |all: &[FileMode]| -> Vec<(String, u32, Option<String>, u64, String)> {
        all.iter()
            .map(|m| {
                assert_eq!(m.mode, None);
                let bound = m.bound.unwrap();
                let target = m.target.clone().unwrap();
                (m.call.clone(), m.line, m.options.clone(), bound, target)
            })
            .collect()
    };
    let row = |call: &str, line: u32, options: Option<&str>, bound: u64, target: &str| {
        (
            call.to_string(),
            line,
            options.map(String::from),
            bound,
            target.to_string(),
        )
    };
    let save = function(
        &program,
        "Main",
        "save(java.nio.file.Path,java.lang.String)",
    );
    assert_eq!(
        shown(&save.file_modes),
        [
            row(
                "java.nio.file.Files.writeString(Path,CharSequence,OpenOption[])",
                26,
                Some("StandardOpenOption.CREATE, StandardOpenOption.APPEND"),
                0o666,
                "out"
            ),
            row(
                "java.nio.file.Files.createDirectories(Path,FileAttribute[])",
                27,
                None,
                0o777,
                "out.resolve(\"a\") .resolve(\"b\")"
            ),
            row(
                "java.nio.file.Files.newBufferedWriter(Path,Charset,OpenOption[])",
                29,
                None,
                0o666,
                "out"
            ),
            row(
                "java.io.File.mkdirs()",
                32,
                None,
                0o777,
                "new File(\"made\")"
            ),
            row(
                "java.io.FileOutputStream.new(File,boolean)",
                33,
                None,
                0o666,
                "new File(\"bytes\")"
            ),
        ]
    );
    assert!(save.file_modes.iter().all(|m| !m.in_function_literal));
    let each = function(&program, "Main", "each(java.util.List)");
    assert_eq!(
        shown(&each.file_modes),
        [row(
            "java.io.FileWriter.new(String)",
            38,
            None,
            0o666,
            "name + \".txt\""
        )]
    );
    assert!(each.file_modes[0].in_function_literal);
    // `new PrintWriter(System.out)` and a read make no file.
    let unread = function(&program, "Main", "unread(java.nio.file.Path)");
    assert!(unread.file_modes.is_empty());
    let start = &jvm(&program, "Main").static_init[0];
    assert_eq!(
        shown(&start.file_modes),
        [row(
            "java.io.PrintWriter.new(String)",
            19,
            None,
            0o666,
            "\"log.txt\""
        )]
    );
}

#[test]
fn what_is_outside_the_range_is_listed_with_its_place() {
    let program = read("outside");
    assert_eq!(
        unsupported(&program),
        [
            (13, "annotation type"),
            (16, "annotation (Mark)"),
            (16, "volatile field"),
            (19, "synchronized method"),
            (22, "native method"),
            (25, "synchronized block"),
            (31, "threads and the running JVM (java.lang.Thread)"),
            (32, "threads and the running JVM (java.lang.Runtime)"),
            (36, "package outside the Java range (java.lang.reflect)"),
            (36, "reflection (java.lang.Class)"),
            (36, "reflection (java.lang.Object.getClass())"),
            (37, "reflection (class literal)"),
            (40, "raw type (java.util.List)"),
            (
                41,
                "cast that Java does not check (java.util.List<java.lang.String>)"
            ),
            (
                46,
                "local time outside the v1 range (java.lang.System.currentTimeMillis())"
            ),
            (
                50,
                "file operation outside the v1 range (java.nio.file.Files.delete(Path))"
            ),
            (
                51,
                "file operation outside the v1 range (java.io.File.renameTo(File))"
            ),
            // A seed makes the numbers the same in every run.
            (
                55,
                "standard library function outside the v1 runtime (java.util.Random.new())"
            ),
            (
                58,
                "package outside the Java range (java.util.concurrent.atomic)"
            ),
            (59, "package outside the Java range (java.net)"),
            // Not `c == e`, `a == null` and `"x" == "x"` on the same line.
            (
                62,
                "== on objects that are not of a class of the program (java.lang.String, java.lang.String)"
            ),
            (
                62,
                "== on objects that are not of a class of the program (java.lang.Integer, java.lang.Integer)"
            ),
            (66, "format string made at run time"),
            (
                66,
                "format outside the Java range (%d for java.lang.String)"
            ),
            (67, "format outside the Java range (%tY)"),
            (
                71,
                "regular expression outside the v1 range: made at run time"
            ),
            (
                71,
                "regular expression outside the v1 range: not a regular expression"
            ),
            (75, "unpaired surrogate in a string"),
            (
                78,
                "a type of the Java runtime the program may not extend (java.util.ArrayList)"
            ),
            (
                81,
                "standard library function outside the v1 runtime (java.lang.Cloneable)"
            ),
            (
                82,
                "a method of the Java runtime overridden (java.lang.Object.clone())"
            ),
            (
                83,
                "standard library function outside the v1 runtime (java.lang.CloneNotSupportedException)"
            ),
            (84, "copy by Object.clone (java.lang.Object.clone())"),
            (
                90,
                "standard library function outside the v1 runtime (java.lang.Throwable.printStackTrace())"
            ),
            // Five of each in a file, with the one of line 19.
            (94, "synchronized method"),
            (95, "synchronized method"),
            (96, "synchronized method"),
            (97, "synchronized method"),
        ]
    );
    let first = &program.unsupported[6];
    assert_eq!((first.file.as_str(), first.column), ("Main.java", 9));
    assert_eq!(first.excerpt, "new Thread(() -> flag = 2).start();");
    let notes = &program.notes;
    assert!(
        notes.contains(
            &"Main.java: 2 more of \"synchronized method\" (the first 5 are listed)".to_string()
        ),
        "{notes:?}"
    );
    assert!(
        notes.contains(
            &"Main.java:89: assert is not run, as java runs a program without -ea".to_string()
        ),
        "{notes:?}"
    );
    // The rest is read all the same.
    assert_eq!(program.modules[0].items.len(), 5);
}

/// The compiler numbers what a `?` stands for by chance (`capture#199 of ?`).
#[test]
fn the_type_behind_a_wildcard_has_one_name_in_every_run() {
    let program = read_files(&[(
        "A.java",
        r#"import java.util.List;

class A {
    static void show(List<? extends Integer> all) {
        System.out.println(String.format("%d", all.get(0)));
        System.out.println(all.get(0) == all.get(1));
        System.out.println(String.format("%.1f", all.get(0)));
    }

    public static void main(String[] args) {
        show(List.of(1, 2));
    }
}
"#,
    )]);
    assert_eq!(
        unsupported(&program),
        [
            (
                6,
                "== on objects that are not of a class of the program (java.lang.Integer, java.lang.Integer)"
            ),
            (
                7,
                "format outside the Java range (%.1f for java.lang.Integer)"
            ),
        ]
    );
}

#[test]
fn what_differs_from_run_to_run_is_listed_and_nothing_else() {
    let program = read("order");
    let colors = "order that differs from run to run (HashMap by the enum Main.Color)";
    let plain = "text that differs from run to run (toString of Main.Plain)";
    assert_eq!(
        unsupported(&program),
        [
            (56, "order that differs from run to run (Set.of)"),
            (59, colors),
            (62, colors),
            (63, colors),
            (64, colors),
            // A record is hashed by its parts.
            (
                65,
                "order that differs from run to run (HashSet by the enum Main.Color)"
            ),
            (68, "order that differs from run to run (Map.of)"),
            (69, colors),
            // Known by what reaches the `T value`.
            (123, plain),
            (134, plain),
            (135, plain),
            (136, plain),
            (
                137,
                "text that differs from run to run (toString of an array)"
            ),
            (
                138,
                "text that differs from run to run (toString of a lambda)"
            ),
            (139, plain),
            (
                141,
                "hash code that differs from run to run (hashCode of Main.Plain)"
            ),
            (
                142,
                "hash code that differs from run to run (enum Main.Color)"
            ),
        ]
    );
}

#[test]
fn patterns_in_a_switch_are_read_where_the_jdk_has_them() {
    let read = extract_java(&fixture("modern"));
    let program = match read {
        Ok(program) => program,
        Err(e) => {
            let log = e.log().unwrap_or_default();
            assert!(log.contains("the program does not compile"), "{e} {log}");
            let old = read_files(&[("A.java", MAIN)]);
            assert!(jdk(&old) < 21, "{}: {log}", old.frontend);
            return;
        }
    };
    assert_eq!(
        unsupported(&program),
        [(
            58,
            "record pattern on a record with an accessor of its own (Main.Named)"
        )]
    );
    let expected: &[(&str, &str, &[&str])] = &[
        ("area(Main.Shape)", "(Main.Shape) -> f64", &[]),
        // `case null` takes it; without one the switch fails.
        (
            "text(java.lang.Object)",
            "(java.lang.Object?) -> String",
            &[],
        ),
        (
            "strict(java.lang.Object)",
            "(java.lang.Object?) -> String",
            &["java.lang.NullPointerException"],
        ),
        (
            "ends(java.util.List)",
            "(java.util.List<Box(i32)>) -> i32",
            &["java.util.NoSuchElementException"],
        ),
    ];
    for (signature, wanted, traps) in expected {
        let f = function(&program, "Main", signature);
        assert_eq!(header(&f), *wanted, "{signature}");
        assert_eq!(facts(&f).traps, *traps, "{signature}");
    }
}

const MAIN: &str = "class A { public static void main(String[] args) { } }\n";

/// Reading a program runs none of it: this one would never end, and its
/// processor is no part of the compilation.
#[test]
fn no_code_of_the_program_runs() {
    let program = read_files(&[
        (
            "A.java",
            "class A { static { while (true) { if (1 > 2) { break; } } } public static void main(String[] args) { } }\n",
        ),
        (
            "META-INF/services/javax.annotation.processing.Processor",
            "Absent\n",
        ),
    ]);
    assert_eq!(unsupported(&program), []);
    assert_eq!(steps(&jvm(&program, "A").static_init), [("{}", 1)]);
}

#[test]
fn the_main_method_is_found_or_the_folder_refused() {
    let none = refusal(&[("A.java", "class A { }\n")]);
    assert!(
        none.contains("no public static void main(String[]) in the source folder"),
        "{none}"
    );
    let other = refusal(&[(
        "A.java",
        "class A {\n    static void main(String[] args) { }\n    public void main() { }\n}\n",
    )]);
    assert!(
        other.contains("a main method in another form is not started: A.java:2, A.java:3"),
        "{other}"
    );

    let second = "package b;\npublic class B { static class In { public static void main(String... args) { } } }\n";
    let two = [("A.java", MAIN), ("b/B.java", second)];
    let several = refusal(&two);
    assert!(
        several.contains("more than one class has a main method, name one of them: A, b.B$In"),
        "{several}"
    );
    let dir = folder(&two);
    let src = dir.path().join("src");
    // By the name `java` takes, or as the source writes it.
    for name in ["b.B$In", "b.B.In"] {
        let program = extract_java_from(&src, Some(name)).unwrap_or_else(|e| panic!("{e}"));
        let main = program.main_class.unwrap();
        assert_eq!(
            (main.name.as_str(), main.file.as_str()),
            ("B.In", "b/B.java")
        );
        assert_eq!(program.entry.as_deref(), Some("b/B.java"));
    }
    let error = extract_java_from(&src, Some("b.B")).unwrap_err();
    let log = error.log().unwrap();
    assert!(
        log.contains(
            "no public static void main(String[]) in the class b.B; there is one in A, b.B$In"
        ),
        "{log}"
    );

    let manifest = "Manifest-Version: 1.0\r\nMain-Class: A\r\n";
    let named = read_files(&[two[0], two[1], ("META-INF/MANIFEST.MF", manifest)]);
    assert_eq!(named.main_class.unwrap().name, "A");
}

#[test]
fn a_program_that_does_not_compile_is_refused_with_its_errors() {
    let log = refusal(&[(
        "a/A.java",
        "package a;\nclass A {\n    int f() { return \"x\"; }\n    public static void main(String[] args) { b(); }\n}\n",
    )]);
    assert!(
        log.contains("a/A.java:3: incompatible types: java.lang.String cannot be converted to int"),
        "{log}"
    );
    assert!(log.contains("a/A.java:4: cannot find symbol"), "{log}");
    // A library the program has not got is a name nobody knows.
    let log = refusal(&[(
        "A.java",
        "import org.example.Tool;\nclass A { public static void main(String[] args) { } }\n",
    )]);
    assert!(
        log.contains("A.java:1: package org.example does not exist"),
        "{log}"
    );
    let log = refusal(&[("A.java", "class A { void f( }\n")]);
    assert!(log.contains("the program does not compile"), "{log}");
}

#[test]
fn a_build_file_that_names_a_dependency_is_refused() {
    let refused = |name: &str, text: &str| refusal(&[("A.java", MAIN), (name, text)]);
    let pom = "<project>\n<!-- <dependency/> -->\n<dependencies>\n<dependency>\n</dependency>\n</dependencies>\n</project>\n";
    let log = refused("pom.xml", pom);
    assert!(log.contains("a build file names dependencies"), "{log}");
    assert!(log.contains("pom.xml:4"), "{log}");
    let gradle =
        "plugins { id 'java' }\ndependencies {\n    // none\n    implementation 'a:b:1'\n}\n";
    assert!(refused("app/build.gradle", gradle).contains("app/build.gradle:4"));
    assert!(refused("lib/tool.jar", "x").contains("lib/tool.jar"));
    let manifest = "Class-Path: tool.jar\n";
    assert!(refused("MANIFEST.MF", manifest).contains("MANIFEST.MF (Class-Path)"));

    let program = read_files(&[
        ("A.java", MAIN),
        (
            "pom.xml",
            "<project>\n<!-- <dependency> -->\n<dependencies></dependencies>\n</project>\n",
        ),
        (
            "build.gradle.kts",
            "plugins { java }\ndependencies {\n    // implementation(\"a:b:1\")\n}\n",
        ),
        ("settings.gradle.kts", "rootProject.name = \"a\"\n"),
    ]);
    assert_eq!(unsupported(&program), []);
}

#[test]
fn a_link_and_what_is_no_file_are_refused() {
    let dir = folder(&[("A.java", MAIN)]);
    let src = dir.path().join("src");
    let elsewhere = dir.path().join("B.java");
    fs::write(&elsewhere, "class B { }\n").unwrap();
    let link = src.join("B.java");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    let log = refused(&src);
    assert!(
        log.contains("link in the source folder (links are not followed): B.java"),
        "{log}"
    );
    fs::remove_file(&link).unwrap();

    std::os::unix::fs::symlink(dir.path(), src.join("sub")).unwrap();
    let log = refused(&src);
    assert!(log.contains("link in the source folder"), "{log}");
    fs::remove_file(src.join("sub")).unwrap();

    let socket = std::os::unix::net::UnixListener::bind(src.join("C.java")).unwrap();
    let log = refused(&src);
    assert!(log.contains("not a regular file: C.java"), "{log}");
    drop(socket);
    fs::remove_file(src.join("C.java")).unwrap();

    fs::write(src.join("D.java"), b"class D { } // \xff\n").unwrap();
    let log = refused(&src);
    assert!(log.contains("not a UTF-8 text: D.java"), "{log}");
    fs::remove_file(src.join("D.java")).unwrap();

    std::os::unix::fs::symlink(&src, dir.path().join("linked")).unwrap();
    let error = extract_java(&dir.path().join("linked")).unwrap_err();
    assert!(
        error.to_string().contains("src 폴더가 링크입니다"),
        "{error}"
    );
    let program = extract_java(&src).unwrap();
    assert_eq!(program.modules.len(), 1);
}

#[test]
fn only_the_java_sources_of_the_program_are_read() {
    let nothing = read_files(&[("notes.txt", "x")]);
    assert_eq!(nothing.modules, []);
    assert_eq!(nothing.main_class, None);
    assert_eq!(nothing.entry, None);

    let program = read_files(&[
        ("main/java/A.java", MAIN),
        ("test/java/ATest.java", "import org.junit.Test;\n"),
        (".idea/B.java", "not java"),
        ("main/java/module-info.java", "module a { }\n"),
        ("main/kotlin/K.kt", "fun main() { }\n"),
    ]);
    assert_eq!(program.modules.len(), 1);
    let outside: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    assert_eq!(
        outside,
        [
            (
                "main/java/module-info.java",
                0,
                "module declaration (module-info.java)"
            ),
            (
                "main/kotlin/K.kt",
                0,
                "source file of another language (Kotlin)"
            ),
        ]
    );
    assert!(
        program
            .notes
            .contains(&"test/java: tests of the project, not read".to_string()),
        "{:?}",
        program.notes
    );
}

/// A file of 2.3 MB and 2000 classes in half of the frontend's memory, and
/// far from its time limit: what the frontend keeps and does grows with the
/// source, not faster. The classes share an interface, a map and the
/// exceptions of their methods, so that everything is connected.
#[test]
fn a_large_program_is_read_in_little_memory() {
    let mut text = String::from(
        "import java.util.*;\n\npublic class Main {\n    interface Shape { double area(); }\n    static final Map<String, Integer> SEEN = new HashMap<>();\n",
    );
    let count = 2000;
    for i in 0..count {
        text.push_str(&format!(
            r#"    static final class C{i} implements Shape {{
        private final double side;
        private String name;
        int hits;
        C{i}(double side) {{ this.side = side; }}
        @Override public double area() {{ hits++; return side * {i} + (name == null ? 0 : name.length()); }}
        String label(List<String> parts) {{
            StringBuilder out = new StringBuilder();
            for (String part : parts) {{
                if (part == null || part.isEmpty()) {{ continue; }}
                out.append(part).append(':').append(SEEN.getOrDefault(part, {i}));
            }}
            name = out.toString();
            return SEEN.containsKey(name) ? name : null;
        }}
        static int parse{i}(String text) {{
            try {{ return Integer.parseInt(text) / {i}; }} catch (NumberFormatException e) {{ throw new IllegalArgumentException("bad " + text); }}
        }}
    }}
"#
        ));
    }
    text.push_str("    public static void main(String[] args) {\n        List<Shape> all = new ArrayList<>();\n");
    text.push_str("        for (String arg : args) { all.add(new C1(C0.parse0(arg))); }\n");
    text.push_str(
        "        for (Shape s : all) { System.out.println(s.area()); }\n        new Thread();\n",
    );
    text.push_str(&"        System.nanoTime();\n".repeat(20_000));
    text.push_str("    }\n}\n");
    let dir = folder(&[("Main.java", &text)]);
    let started = Instant::now();
    let program = extract_java_within(&dir.path().join("src"), None, 512 * MIB)
        .unwrap_or_else(|e| panic!("{e}"));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(120), "{took:?}");
    assert_eq!(program.modules[0].items.len(), count + 2);
    assert_eq!(
        function(&program, "Main.C7", "parse7(java.lang.String)").raises,
        ["java.lang.IllegalArgumentException"]
    );
    assert_eq!(program.unsupported.len(), 6, "{:?}", program.unsupported);
    assert!(
        program
            .notes
            .iter()
            .any(|n| n.starts_with("Main.java: 19995 more of \"local time")),
        "{:?}",
        program.notes
    );
}
