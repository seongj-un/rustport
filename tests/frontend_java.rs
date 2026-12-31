//! The Java frontend (`frontends/java`, issue #344) on the fixtures of
//! `tests/fixtures/java`: classes, records, enums, interfaces and nested
//! classes with what the skeleton rules need to know of them (where null can
//! be, what a call can end in, what changes, what is written), the constructs
//! it lists as unsupported and the folders it refuses. Needs a JDK of 17 or
//! later on `PATH`; what a JDK writes does not depend on its version, but
//! for the syntax of `modern`, which needs 21.

use std::collections::BTreeSet;
use std::fmt::Write as _;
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
    assert_eq!(literal("Main", "NONE"), Some("NaN".into()));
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

/// A class that keeps a function for later does not fail when it is
/// initialised, one that runs it does.
#[test]
fn only_a_lambda_that_runs_makes_its_class_fail() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.function.IntBinaryOperator;
import java.util.function.IntSupplier;

enum Op {
    DIV((a, b) -> a / b);
    final IntBinaryOperator f;
    Op(IntBinaryOperator f) { this.f = f; }
}

class Ran {
    static int zero = 0;
    static final int N = made(() -> 1 / zero);
    static int made(IntSupplier f) { return f.getAsInt(); }
}

public class Main {
    static int ran() { return Ran.N; }

    public static void main(String[] args) {
        System.out.println(Op.DIV.f.applyAsInt(1, 1));
        System.out.println(ran());
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    assert_eq!(jvm(&program, "Op").static_raises, Vec::<String>::new());
    let ran = &jvm(&program, "Ran").static_raises;
    assert_eq!(*ran, ["java.lang.ArithmeticException"]);
    let traps = facts(&function(&program, "Main", "ran()")).traps.clone();
    assert_eq!(traps, ["java.lang.ExceptionInInitializerError"]);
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

/// The fields of a type, each with its type on one line.
fn held(program: &Program, class: &str) -> Vec<String> {
    let all = fields(program, class).iter();
    all.map(|f| format!("{}: {}", f.name, shown(&f.ty)))
        .collect()
}

#[test]
fn what_java_adds_to_a_record_stands_for_what_it_implements() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.HashMap;
import java.util.Map;
import java.util.function.Supplier;

public class Main {
    enum Color { RED, BLUE }

    interface Rule {
        Map<Color, Integer> weights();
        String note();
        default String title() { return note(); }
    }

    record Fixed(Map<Color, Integer> weights, String note) implements Rule {}

    interface Named { String name(); int ordinal(); }

    enum Level implements Named { LOW, HIGH }

    record Lazy(String get) implements Supplier<String> {}

    interface Reason { String getMessage(); String getLocalizedMessage(); }

    static final class Bad extends RuntimeException implements Reason {}

    interface Told { String toString(); int hashCode(); }

    static final class Plain implements Told {}

    record Pair(Bad left) implements Told {}

    static String ask(Supplier<String> from) { return from.get(); }

    static String why(Reason reason) { return reason.getMessage(); }

    static void tell(Told told) {
        System.out.println(told.toString());
        System.out.println(told.hashCode());
    }

    public static void main(String[] args) {
        Map<Color, Integer> weights = new HashMap<>();
        weights.put(Color.RED, 1);
        Rule rule = new Fixed(weights, null);
        System.out.println(rule.note() + rule.title());
        for (Color color : rule.weights().keySet()) {
            System.out.println(color);
        }
        Named level = Level.LOW;
        System.out.println(level.name() + level.ordinal() + ask(new Lazy(null)) + why(new Bad()));
        tell(new Plain());
        tell(new Pair(new Bad()));
    }
}
"#,
    )]);
    let result = |class: &str, signature: &str| header(&function(&program, class, signature));
    assert_eq!(result("Main.Rule", "note()"), "() -> String?");
    assert_eq!(result("Main.Rule", "title()"), "() -> String?");
    assert_eq!(result("Main.Named", "name()"), "() -> String");
    assert_eq!(result("Main.Reason", "getMessage()"), "() -> String?");
    assert_eq!(
        result("Main", "ask(java.util.function.Supplier)"),
        "(java.util.function.Supplier<String?>) -> String?"
    );
    assert_eq!(
        result("Main", "why(Main.Reason)"),
        "(Main.Reason) -> String?"
    );
    // A method Java adds is not an item of its own.
    assert_eq!(methods(&program, "Main.Fixed"), []);
    let stands = |class: &str| -> Vec<(String, bool)> {
        let all = methods(&program, class);
        all.iter()
            .map(|m| (m.name.clone(), facts(m).overridden))
            .collect()
    };
    let row = |name: &str, overridden: bool| (name.to_string(), overridden);
    assert_eq!(
        stands("Main.Rule"),
        [row("weights", true), row("note", true), row("title", false)]
    );
    assert_eq!(
        stands("Main.Named"),
        [row("name", true), row("ordinal", true)]
    );
    assert_eq!(
        stands("Main.Reason"),
        [row("getMessage", true), row("getLocalizedMessage", true)]
    );
    for used in ["Enum.name()", "Enum.ordinal()", "Throwable.getMessage()"] {
        let used = format!("java.lang.{used}");
        assert!(program.library_calls.contains(&used), "{used}");
    }
    assert_eq!(
        unsupported(&program),
        [
            (
                37,
                "text that differs from run to run (toString of Main.Plain)"
            ),
            (
                38,
                "hash code that differs from run to run (hashCode of Main.Plain)"
            ),
            (
                46,
                "order that differs from run to run (HashMap by the enum Main.Color)"
            ),
        ]
    );
}

#[test]
fn a_method_that_calls_itself_notices_what_it_catches() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    static int depth(int n, int[] a) {
        if (n > 0) {
            try {
                return depth(n - 1, a);
            } catch (ArrayIndexOutOfBoundsException e) {
                return -n;
            }
        }
        return a[a.length + n];
    }

    static int plain(int n, int[] a) { return n > 0 ? plain(n - 1, a) : a[a.length + n]; }

    static int closing(int n, int[] a) {
        if (n == 0) { return a[a.length]; }
        try { return closing(n - 1, a); } finally { System.out.println(n); }
    }

    static final class Node {
        final int depth;

        Node(int n, int[] a) {
            int below = 0;
            if (n > 0) {
                try { below = new Node(n - 1, a).depth; } catch (IndexOutOfBoundsException e) { below = -1; }
            } else {
                below = a[a.length];
            }
            depth = below + 1;
        }
    }

    public static void main(String[] args) {
        System.out.println(depth(3, new int[2]) + new Node(3, new int[2]).depth);
        System.out.println(plain(3, new int[2]) + closing(3, new int[2]));
    }
}
"#,
    )]);
    let ends = |class: &str, signature: &str| {
        let function = function(&program, class, signature);
        (function.raises.clone(), facts(&function).traps.clone())
    };
    let out = vec!["java.lang.ArrayIndexOutOfBoundsException".to_string()];
    let noticed = (out.clone(), vec![]);
    assert_eq!(ends("Main", "depth(int,int[])"), noticed);
    assert_eq!(ends("Main.Node", "Node(int,int[])"), noticed);
    assert_eq!(ends("Main", "closing(int,int[])"), noticed);
    // Nothing on the way catches it: the program ends there.
    assert_eq!(ends("Main", "plain(int,int[])"), (vec![], out));
}

#[test]
fn a_field_is_set_only_when_every_way_through_the_constructor_sets_it() {
    let classes = [
        // (name, body, whether `name` can be null)
        (
            "Early",
            "Early(boolean s) { if (s) return; name = \"x\"; }",
            true,
        ),
        (
            "Both",
            "Both(boolean s) { if (s) { name = \"y\"; return; } name = \"x\"; }",
            false,
        ),
        (
            "Thrown",
            "Thrown(boolean s) { if (s) throw new IllegalStateException(); name = \"x\"; }",
            false,
        ),
        (
            "Left",
            "Left(int n) { while (true) { if (n > 3) break; name = \"x\"; n++; } }",
            true,
        ),
        (
            "After",
            "After(int n) { while (true) { name = \"x\"; if (n > 3) break; n++; } }",
            false,
        ),
        (
            "Never",
            "Never(int n) { for (;;) { if (n++ > 3) return; } }",
            true,
        ),
        (
            "Labelled",
            "Labelled(boolean s) { out: { if (s) break out; name = \"x\"; } }",
            true,
        ),
        (
            "Outer",
            "Outer(int n) { out: for (;;) { for (;;) { if (n++ > 3) break out; name = \"x\"; } } }",
            true,
        ),
        (
            "Once",
            "Once(int n) { for (int i = 0; i < n; i++) { name = \"x\"; } }",
            true,
        ),
        (
            "Each",
            "Each(String[] all) { for (String s : all) { name = s; } }",
            true,
        ),
        (
            "Skipped",
            "Skipped(int n) { do { if (n > 0) continue; name = \"x\"; } while (n++ < 0); }",
            true,
        ),
        (
            "Done",
            "Done(int n) { do { name = \"x\"; if (n > 0) continue; n++; } while (n++ < 0); }",
            false,
        ),
        (
            "Caught",
            "Caught(String t) { try { Integer.parseInt(t); name = \"x\"; } catch (NumberFormatException e) { t = \"\"; } }",
            true,
        ),
        (
            "Handled",
            "Handled(String t) { try { Integer.parseInt(t); name = \"x\"; } catch (NumberFormatException e) { name = t; } }",
            false,
        ),
        (
            "Lastly",
            "Lastly(boolean s) { try { if (s) return; } finally { name = \"x\"; } }",
            false,
        ),
        (
            "LastlyNot",
            "LastlyNot(boolean s) { try { if (s) return; name = \"x\"; } finally { s = false; } }",
            true,
        ),
        (
            "Swallowed",
            "Swallowed(boolean s) { for (;;) { try { if (s) return; name = \"x\"; return; } finally { break; } } }",
            true,
        ),
        (
            "Case",
            "Case(int n) { switch (n) { case 0: name = \"a\"; break; case 1: break; default: name = \"c\"; } }",
            true,
        ),
        (
            "Cases",
            "Cases(int n) { switch (n) { case 0: case 1: name = \"a\"; break; default: name = \"c\"; } }",
            false,
        ),
        (
            "Arrow",
            "Arrow(int n) { switch (n) { case 0 -> name = \"a\"; case 1 -> throw new IllegalStateException(); default -> name = \"c\"; } }",
            false,
        ),
        (
            "Some",
            "Some(int n) { switch (n) { case 0 -> name = \"a\"; } }",
            true,
        ),
        (
            "Yielded",
            "Yielded(int n) { int m = switch (n) { case 0 -> { name = \"a\"; yield 1; } default -> { if (n > 3) { yield 2; } name = \"b\"; yield 3; } }; }",
            true,
        ),
        (
            "Short",
            "Short(boolean s) { boolean b = s && (name = \"x\") != null; }",
            true,
        ),
        (
            "Condition",
            "Condition(boolean s) { if ((name = \"x\") != null && s) return; }",
            false,
        ),
        (
            "Known",
            "Known(boolean s) { if (!(s && (name = \"x\") != null)) { name = \"y\"; } }",
            false,
        ),
        (
            "Choice",
            "Choice(boolean s) { String t = s ? (name = \"x\") : \"y\"; }",
            true,
        ),
        (
            "Function",
            "Function() { Runnable r = () -> { name = \"x\"; }; }",
            true,
        ),
        ("Block", "{ name = \"x\"; } Block() { }", false),
        (
            "Shared",
            "Shared(boolean s) { this(); if (s) return; name = \"y\"; } Shared() { name = \"x\"; }",
            false,
        ),
        (
            "Reads",
            "String copied; Reads() { copied = this.name; name = \"x\"; }",
            true,
        ),
        (
            "Plain",
            "String copied; Plain() { copied = name; name = \"x\"; }",
            true,
        ),
        (
            "Later",
            "String copied; Later() { name = \"x\"; copied = name; }",
            false,
        ),
        ("Adds", "Adds() { name += \"x\"; }", true),
        (
            "Asks",
            "String copied; Asks() { copied = give(); name = \"x\"; } String give() { return name; }",
            true,
        ),
        (
            "Said",
            "Said() { name = \"x\"; copied = give(); } String copied; String give() { return name; }",
            false,
        ),
        (
            "Argument",
            "String copied; Argument() { copied = give(this, name = \"x\"); } static String give(Argument a, String s) { return a.name; }",
            true,
        ),
        (
            "Setting",
            "Setting() { name = give(this); } static String give(Setting a) { return a.name + \"x\"; }",
            true,
        ),
    ];
    let mut text = String::from("public class Main {\n");
    for (name, body, _) in &classes {
        text.push_str(&format!(
            "    static class {name} {{ String name; {body} }}\n"
        ));
    }
    text.push_str(
        "    static class First { String copied = this.name; String name = \"x\"; }
    record Range(String lo, String hi) { Range { check(); } void check() { System.out.println(lo); } }
    record Whole(String lo, String hi) { Whole { lo = lo.trim(); } }
    static class Under { void show() { tell(); } void tell() { } }
    static class Above extends Under { String name; Above() { super.show(); name = \"x\"; } void tell() { System.out.println(name); } }
    static class Up { Up() { show(); } void show() { } }
    static class Down extends Up { String name = \"x\"; void show() { System.out.println(name); } }
    static class Calm extends After { String own = \"x\"; Calm() { super(1); } }
    public static void main(String[] args) { new Range(\"a\", \"b\"); new Whole(\"a\", \"b\"); }
}
",
    );
    let program = read_files(&[("Main.java", &text)]);
    assert_eq!(unsupported(&program), []);
    for (name, body, expected) in &classes {
        let shown = shown(&field(&program, &format!("Main.{name}"), "name").ty);
        let wanted = if *expected { "String?" } else { "String" };
        assert_eq!(shown, wanted, "{name}: {body}");
    }
    let copied = |class: &str| shown(&field(&program, class, "copied").ty);
    assert_eq!(copied("Main.Reads"), "String?");
    assert_eq!(copied("Main.Plain"), "String?");
    assert_eq!(copied("Main.Later"), "String");
    assert_eq!(
        held(&program, "Main.First"),
        ["copied: String?", "name: String?"]
    );
    assert_eq!(held(&program, "Main.Range"), ["lo: String?", "hi: String?"]);
    assert_eq!(held(&program, "Main.Whole"), ["lo: String", "hi: String"]);
    assert_eq!(held(&program, "Main.Above"), ["name: String?"]);
    assert_eq!(held(&program, "Main.Down"), ["name: String?"]);
    assert_eq!(held(&program, "Main.Calm"), ["own: String"]);
}

/// An object of an inner class has the one around it without a word, also
/// when a class above declares the inner one or a lambda makes it.
#[test]
fn a_constructor_that_makes_an_inner_object_gives_its_own_out() {
    let classes = [
        // (name, what is before the braces, body, whether `name` can be null)
        (
            "Direct",
            "",
            "Direct() { new In(); name = \"x\"; } class In { }",
            true,
        ),
        (
            "Below",
            "extends Base",
            "Below() { new Mine(); name = \"x\"; } String tell() { return name; }",
            true,
        ),
        (
            "Referred",
            "extends Base",
            "Referred() { Supplier<Mine> made = Mine::new; made.get(); name = \"x\"; }",
            true,
        ),
        (
            "Lazy",
            "",
            "Lazy() { Supplier<In> made = () -> new In(); made.get(); name = \"x\"; } class In { }",
            true,
        ),
        (
            "Lent",
            "extends Base",
            "Lent() { Supplier<Object> made = () -> { Supplier<Mine> all = Mine::new; return all.get(); }; made.get(); name = \"x\"; }",
            true,
        ),
        (
            "Named",
            "",
            "Named() { Supplier<Named> self = () -> Named.this; self.get(); name = \"x\"; }",
            true,
        ),
        (
            "Late",
            "",
            "Late() { name = \"x\"; new In(); } class In { }",
            false,
        ),
        (
            "Local",
            "",
            "Local() { class Here { String tell() { return name; } } new Here().tell(); name = \"x\"; }",
            true,
        ),
        // The object itself, by every way there is.
        (
            "Held",
            "",
            "Held() { new Keeps(this); name = \"x\"; } record Keeps(Held of) { Keeps { System.out.println(of.name); } }",
            true,
        ),
        (
            "Nested",
            "",
            "Nested() { new Part(this); name = \"x\"; } static class Part { Part(Nested of) { System.out.println(of.name); } }",
            true,
        ),
        (
            "Unnamed",
            "",
            "Unnamed() { new Object() { void tell() { System.out.println(name); } }.tell(); name = \"x\"; }",
            true,
        ),
        (
            "Listed",
            "",
            "static final List<Listed> ALL = new ArrayList<>(); Listed() { ALL.add(this); name = \"x\"; }",
            true,
        ),
        (
            "Last",
            "",
            "static Last last; Last() { last = this; name = \"x\"; }",
            true,
        ),
        (
            "Shown",
            "",
            "Shown() { Runnable show = this::show; show.run(); name = \"x\"; } void show() { System.out.println(name); }",
            true,
        ),
        // The same in what runs before the constructor.
        (
            "First",
            "",
            "Object first = new In(); { name = \"x\"; } class In { }",
            true,
        ),
        (
            "FirstLazy",
            "extends Base",
            "Supplier<Mine> first = () -> new Mine(); { name = \"x\"; }",
            true,
        ),
        (
            "FirstListed",
            "",
            "static final List<FirstListed> ALL = new ArrayList<>(); { ALL.add(this); } { name = \"x\"; }",
            true,
        ),
        (
            "FirstShown",
            "",
            "Runnable show = this::show; { name = \"x\"; } void show() { System.out.println(name); }",
            true,
        ),
        (
            "FirstNested",
            "",
            "Part part = new Part(this); FirstNested() { name = \"x\"; } static class Part { Part(FirstNested of) { System.out.println(of.name); } }",
            true,
        ),
        (
            "FirstSet",
            "",
            "{ name = \"x\"; } Object in = new In(); Runnable show = this::show; FirstSet() { } void show() { } class In { }",
            false,
        ),
        // Objects that have none around them, or another one.
        (
            "Apart",
            "",
            "Apart() { new On(); name = \"x\"; } static class On { }",
            false,
        ),
        (
            "Free",
            "",
            "Free() { Supplier<On> made = () -> new On(); made.get(); name = \"x\"; } static class On { }",
            false,
        ),
        (
            "Around",
            "",
            "Around() { name = \"x\"; } class Side { } class Own { String own; Own() { new Side(); Supplier<Side> s = () -> new Side(); Supplier<Around> a = () -> Around.this; own = \"y\"; } }",
            false,
        ),
    ];
    let mut text = String::from(
        "import java.util.ArrayList;\nimport java.util.List;\nimport java.util.function.Supplier;\n\npublic class Main {\n    static class Base { class Mine { Mine() { tell(); } } String tell() { return \"\"; } }\n",
    );
    for (name, above, body, _) in &classes {
        text.push_str(&format!(
            "    static class {name} {above} {{ String name; {body} }}\n"
        ));
    }
    text.push_str("    public static void main(String[] args) { }\n}\n");
    let program = read_files(&[("Main.java", &text)]);
    assert_eq!(unsupported(&program), []);
    for (name, _, body, expected) in &classes {
        let shown = shown(&field(&program, &format!("Main.{name}"), "name").ty);
        let wanted = if *expected { "String?" } else { "String" };
        assert_eq!(shown, wanted, "{name}: {body}");
    }
    assert_eq!(held(&program, "Main.Around.Own"), ["own: String"]);
}

/// The types a class names after `extends` and `implements`.
fn above(program: &Program, name: &str) -> Vec<String> {
    let extends = match item(program, name) {
        Item::Class(c) => c.extends.as_ref(),
        _ => None,
    };
    let implements = &jvm(program, name).implements;
    extends.into_iter().chain(implements).map(shown).collect()
}

/// A null that a class gives for its type argument is in what it names, by
/// whatever way it gets there: a result, a parameter, a field, `super(..)`.
#[test]
fn a_type_argument_above_says_whether_null_can_be_there() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.function.Supplier;

public class Main {
    interface Visitor<R> { R visit(int n); }
    static class Eval implements Visitor<String> { public String visit(int n) { return n > 0 ? "n" : null; } }
    static class Show implements Visitor<String> { public String visit(int n) { return "s" + n; } }
    static class Base<T> {
        T held;
        Base(T held) { this.held = held; }
        T get() { return held; }
        void put(T t) { held = t; }
    }
    static class Sub extends Base<String> { Sub() { super(null); } }
    static class Full extends Base<String> { Full() { super("x"); } }
    static class Mid extends Base<String> { Mid(String s) { super(s); } }
    static class Leaf extends Mid { Leaf() { super(null); } }
    static class Clears extends Base<String> { Clears() { super("x"); } void clear() { this.held = null; } }
    static class Handed<T> extends Base<T> { Handed(T t) { super(t); } void clear() { put(null); } }
    static class Outside extends Base<String> { Outside() { super("x"); } }
    record Point(int x) implements Supplier<String> { public String get() { return x > 0 ? "p" : null; } }
    enum Color implements Supplier<String> { RED; public String get() { return null; } }
    interface Named extends Supplier<String> { }
    interface Sure extends Supplier<String> { }

    static <B extends Base<String>> String take(B b) { return b.get(); }
    static <B extends Visitor<String>> String ask(B b) { return b.visit(1); }

    public static void main(String[] args) {
        new Outside().put(args.length > 9 ? "x" : null);
        Named named = () -> null;
        Sure sure = () -> "x";
        Base<String> anonymous = new Base<String>(null) { };
        Base<String> whole = new Base<String>("x") { };
        System.out.println(named.get() + sure.get() + anonymous.get() + whole.get() + take(new Sub()) + ask(new Show()));
        System.out.println(new Leaf().get() + new Eval().visit(0));
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    for (class, expected) in [
        ("Main.Eval", "Main.Visitor<String?>"),
        ("Main.Show", "Main.Visitor<String>"),
        ("Main.Sub", "Main.Base<String?>"),
        ("Main.Full", "Main.Base<String>"),
        ("Main.Mid", "Main.Base<String?>"),
        ("Main.Leaf", "Main.Mid"),
        ("Main.Clears", "Main.Base<String?>"),
        ("Main.Handed", "Main.Base<T?>"),
        ("Main.Outside", "Main.Base<String?>"),
        ("Main.Point", "java.util.function.Supplier<String?>"),
        ("Main.Color", "java.util.function.Supplier<String?>"),
        ("Main.Named", "java.util.function.Supplier<String?>"),
        ("Main.Sure", "java.util.function.Supplier<String>"),
        ("Main.1", "Main.Base<String?>"),
        ("Main.2", "Main.Base<String>"),
    ] {
        assert_eq!(above(&program, class), [expected], "{class}");
    }
    let bound = |signature: &str| {
        let method = function(&program, "Main", signature);
        let bounds = types(&facts(&method).type_bounds[0].bounds);
        (bounds, header(&method))
    };
    assert_eq!(
        bound("take(Main.Base)"),
        (vec!["Main.Base<String?>".into()], "(B) -> String?".into())
    );
    assert_eq!(
        bound("ask(Main.Visitor)"),
        (vec!["Main.Visitor<String>".into()], "(B) -> String".into())
    );
    let made = function(&program, "Main.1", "(java.lang.String)");
    assert_eq!(header(&made), "(String?) -> void");
}

/// `R` of a method and of the one it overrides are one, and `T` in a class
/// inside a generic one is the `T` around it.
#[test]
fn a_type_parameter_means_the_same_where_a_method_is_overridden() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.Comparator;
import java.util.Iterator;
import java.util.List;
import java.util.function.Supplier;

public class Main {
    interface Visitor<R> { R num(Num n); }
    interface Expr { <R> R accept(Visitor<R> v); }
    record Num(int value) implements Expr { public <A> A accept(Visitor<A> v) { return v.num(this); } }
    interface Maybe { <R> R accept(Visitor<R> v); }
    record Odd(int value) implements Maybe {
        public <R> R accept(Visitor<R> v) { return value > 1 ? v.num(new Num(value)) : null; }
    }
    static class Show implements Visitor<String> { public String num(Num n) { return "" + n.value(); } }
    interface Tell { <R> String of(R value); }
    static class Loud implements Tell { public <R> String of(R value) { return value.toString(); } }
    static class Sure implements Tell { public <R> String of(R value) { return "" + value; } }

    static class Chain<T> implements Iterable<T> {
        class Node { T value; Node next; Node(T value) { this.value = value; } }
        Node head;
        void add(T v) { Node n = new Node(v); n.next = head; head = n; }
        public Iterator<T> iterator() {
            return new Iterator<T>() {
                private Node at = head;
                public boolean hasNext() { return at != null; }
                public T next() { T value = at.value; at = at.next; return value; }
            };
        }
        class First implements Supplier<T> { public T get() { return head.value; } }
    }
    static class Holes<T> implements Iterable<T> {
        public Iterator<T> iterator() {
            return new Iterator<T>() {
                private int n = 0;
                public boolean hasNext() { return n < 1; }
                public T next() { n++; return null; }
            };
        }
    }
    static <T> void sort(List<T> all, Comparator<T> by) {
        class By implements Comparator<T> { public int compare(T a, T b) { return by.compare(a, b); } }
        all.sort(new By());
    }

    static String said(Expr e) { return e.accept(new Show()); }
    static String maybe(Maybe e) { return e.accept(new Show()); }
    static String each(Chain<String> c) { String last = "x"; for (String s : c) { last = s; } return last; }
    static String hole(Holes<String> c) { String last = "x"; for (String s : c) { last = s; } return last; }

    public static void main(String[] args) {
        Chain<String> c = new Chain<>();
        c.add("a");
        Tell tell = args.length > 3 ? new Loud() : new Sure();
        String none = args.length > 5 ? "x" : null;
        System.out.println(said(new Num(1)) + maybe(new Odd(1)) + each(c) + hole(new Holes<>()) + tell.of(none));
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    for (class, signature, expected) in [
        (
            "Main.Expr",
            "accept(Main.Visitor)",
            "(Main.Visitor<R>) -> R",
        ),
        ("Main.Num", "accept(Main.Visitor)", "(Main.Visitor<A>) -> A"),
        (
            "Main.Maybe",
            "accept(Main.Visitor)",
            "(Main.Visitor<R>) -> R?",
        ),
        (
            "Main.Odd",
            "accept(Main.Visitor)",
            "(Main.Visitor<R>) -> R?",
        ),
        ("Main", "said(Main.Expr)", "(Main.Expr) -> String"),
        ("Main", "maybe(Main.Maybe)", "(Main.Maybe) -> String?"),
        ("Main.Loud", "of(java.lang.Object)", "(R) -> String"),
        ("Main.Chain.1", "next()", "() -> T"),
        ("Main.Chain.First", "get()", "() -> T"),
        ("Main.Holes.1", "next()", "() -> T?"),
        ("Main", "each(Main.Chain)", "(Main.Chain<String>) -> String"),
        (
            "Main",
            "hole(Main.Holes)",
            "(Main.Holes<String?>) -> String?",
        ),
        (
            "Main.1By",
            "compare(java.lang.Object,java.lang.Object)",
            "(T, T) -> i32",
        ),
    ] {
        let found = header(&function(&program, class, signature));
        assert_eq!(found, expected, "{class}.{signature}");
    }
    assert_eq!(
        above(&program, "Main.Holes"),
        ["java.lang.Iterable<T?>"],
        "what the iterator gives"
    );
    // A null that a call gives for the `R` above reaches the code below.
    let loud = function(&program, "Main.Loud", "of(java.lang.Object)");
    assert_eq!(facts(&loud).traps, ["java.lang.NullPointerException"]);
    let sure = function(&program, "Main.Sure", "of(java.lang.Object)");
    assert_eq!(facts(&sure).traps, Vec::<String>::new());
}

/// A value goes into a generic class by one way and comes out by another.
/// Each pair is there twice: with null for `$V` the result can be null, with
/// the value it had before it cannot.
#[test]
fn a_null_is_followed_through_a_generic_class_by_every_way() {
    let set = "void set(T t) { held = t; }";
    let inner = "class In { T kept; In(T k) { this.kept = k; } }";
    let put = "void put(T seed) { held = $V; }";
    let ways = [
        // (name, members, what is done with an object `b` of the class)
        (
            "Own",
            "void put(T seed) { this.held = $V; }".to_string(),
            "return b.held;",
        ),
        (
            "Set",
            format!("{set} void put(T seed) {{ this.set($V); }}"),
            "return b.get();",
        ),
        (
            "Alias",
            "void put(T seed) { $C<T> me = this; me.held = $V; }".to_string(),
            "return b.get();",
        ),
        (
            "Handed",
            "static <Z> void give($C<Z> b, Z z) { b.held = z; } void put(T seed) { give(this, $V); }".to_string(),
            "return b.get();",
        ),
        (
            "Listed",
            "List<T> all = new ArrayList<>(); void put(T seed) { this.all.add($V); }".to_string(),
            "return b.all.get(0);",
        ),
        (
            "Reference",
            format!("{set} void put(T seed) {{ Consumer<T> c = this::set; c.accept($V); }}"),
            "Supplier<String> s = b::get; return s.get();",
        ),
        (
            "Inner",
            format!("{inner} void put(T seed) {{ held = new In($V).kept; }}"),
            "return b.get();",
        ),
        (
            "Around",
            "class In { void go(T seed) { $C.this.held = $V; } } void put(T seed) { new In().go(seed); }".to_string(),
            "return b.get();",
        ),
        (
            "Unnamed",
            "void put(T seed) { held = new Supplier<T>() { public T get() { return $V; } }.get(); }".to_string(),
            "return b.get();",
        ),
        (
            "Cursor",
            format!("class Cur implements Supplier<T> {{ public T get() {{ return held; }} }} Cur cur() {{ return new Cur(); }} {put}"),
            "Supplier<String> s = b.cur(); return s.get();",
        ),
        (
            "Other",
            format!("{inner} In in() {{ return new In(held); }} T of($C<T> o) {{ return o.in().kept; }} {put}"),
            "return b.of(b);",
        ),
        // Inside the class, but of an object with a type of its own.
        (
            "Fixed",
            format!("{inner} In in() {{ return new In(held); }} static String of($C<String> o) {{ return o.in().kept; }} void put(T seed) {{ }}"),
            "b.held = $V; return $C.of(b);",
        ),
        (
            "Outside",
            format!("{inner} void put(T seed) {{ }}"),
            "$C<String>.In in = b.new In(\"x\"); in.kept = $V; return in.kept;",
        ),
        (
            "Bound",
            format!("{set} static <Z, B extends $C<Z>> void low(B b, Z z) {{ b.set(z); }} void put(T seed) {{ }}"),
            "$C.<String, $C<String>>low(b, $V); return b.get();",
        ),
    ];
    let mut text = String::from(
        "import java.util.ArrayList;\nimport java.util.List;\nimport java.util.function.Consumer;\nimport java.util.function.Supplier;\n\npublic class Main {\n",
    );
    for (name, members, does) in &ways {
        for (kind, value) in [("Null", "null"), ("Full", "seed")] {
            let class = format!("{name}{kind}");
            let of = |t: &str| t.replace("$C", &class).replace("$V", value);
            text.push_str(&format!(
                "    static class {class}<T> {{ T held; {class}(T seed) {{ held = seed; }} T get() {{ return held; }} {} }}\n    static String read{class}() {{ String seed = \"x\"; {class}<String> b = new {class}<>(seed); b.put(seed); {} }}\n",
                of(members),
                of(does)
            ));
        }
    }
    text.push_str("    public static void main(String[] args) { }\n}\n");
    let program = read_files(&[("Main.java", &text)]);
    assert_eq!(unsupported(&program), []);
    for (name, members, does) in &ways {
        for (kind, expected) in [("Null", "() -> String?"), ("Full", "() -> String")] {
            let found = header(&function(&program, "Main", &format!("read{name}{kind}()")));
            assert_eq!(found, expected, "{name}{kind}: {members} {does}");
        }
    }
    // Where the IR says it: the field of a class that does so by itself.
    let own = |class: &str, name: &str| shown(&field(&program, class, name).ty);
    assert_eq!(own("Main.OwnNull", "held"), "T?");
    assert_eq!(own("Main.OwnFull", "held"), "T");
    // The IR names no argument of an inner class, so its field has it.
    assert_eq!(own("Main.OutsideNull.In", "kept"), "T?");
    assert_eq!(own("Main.OutsideFull.In", "kept"), "T");
}

/// What a type parameter stands for in one use is no matter of another: the
/// numbers have an order though the pairs have none.
#[test]
fn a_type_that_has_no_order_leaves_the_other_uses_of_a_generic_class_alone() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

public class Main {
    static class Pair implements Comparable<Pair> {
        final int n;
        Pair(int n) { this.n = n; }
        @Override public int compareTo(Pair o) { return Integer.compare(n, o.n); }
    }
    static class Box<T> { T held; Box(T t) { held = t; } T get() { return held; } }

    public static void main(String[] args) {
        List<Pair> pairs = new ArrayList<>(List.of(new Pair(2), new Pair(1)));
        Collections.sort(pairs);
        List<Integer> all = new ArrayList<>(List.of(2, 1));
        Collections.sort(all);
        for (int n : new HashSet<>(all)) { System.out.println(n); }
        Box<Pair> one = new Box<>(pairs.get(0));
        Box<Integer> two = new Box<>(3);
        Set<Integer> boxed = new HashSet<>();
        boxed.add(two.get());
        for (int n : boxed) { System.out.println(n + one.get().n); }
        Set<Pair> odd = new HashSet<>();
        odd.add(one.get());
        for (Pair p : odd) { System.out.println(p.n); }
        System.out.println("" + two.get());
        System.out.println("" + one.get());
    }
}
"#,
    )]);
    assert_eq!(
        unsupported(&program),
        [
            (
                28,
                "order that differs from run to run (HashSet by the hashCode of Main.Pair)"
            ),
            (
                30,
                "text that differs from run to run (toString of Main.Pair)"
            ),
        ]
    );
}

/// Null, a text and an order that differ from run to run go the same ways:
/// into a parameter below another one, into an object of an inner class, and
/// along with a value whose type does not say what it holds until one does
/// again. Each way is there with such a value for `$V` and with another one.
#[test]
fn a_null_a_text_and_an_order_go_through_every_type_that_holds_them() {
    let boxed = "static class Box<T> { T v; Box(T v) { this.v = v; } <U extends T> void with(U u) { v = u; } }";
    let chain = "static class Chain<T> { Node first; Chain(T t) { first = new Node(t); } class Node { T v; Node(T v) { this.v = v; } void set(T t) { v = t; } } }";
    let one = "static <T> List<T> one(T t) { List<T> l = new ArrayList<>(); l.add(t); return l; }";
    // (name, classes, type of the result, whether it is known not to be null
    // with `$G`, what sets the result)
    let ways: &[(&str, &str, &str, bool, &str)] = &[
        (
            "With",
            boxed,
            "$X",
            true,
            "Box<$X> b = new Box<>($G); b.with($V); r = b.v;",
        ),
        (
            "Up",
            "static <T, U extends T, W extends U> T up(W w) { return w; }",
            "$X",
            true,
            "r = Up.<$X, $X, $X>up($V);",
        ),
        (
            "Two",
            "static class Pair<T, U extends T> { T t; U u; Pair(T t, U u) { this.t = t; this.u = u; } void mix() { t = u; } }",
            "$X",
            true,
            "Pair<$X, $X> p = new Pair<>($G, $V); p.mix(); r = p.t;",
        ),
        (
            "Of",
            "record P<T>(T v) { static <T, U extends T> P<T> of(U u) { return new P<>(u); } }",
            "$X",
            true,
            "r = P.<$X, $X>of($V).v();",
        ),
        (
            "Made",
            "static class Hold<T> { T h; <U extends T> Hold(U u) { h = u; } }",
            "$X",
            true,
            "r = new Hold<$X>($V).h;",
        ),
        // The type of an inner object does not say what the outer one is made
        // with, so a null put into one is said of all.
        (
            "Inner",
            chain,
            "$X",
            false,
            "Chain<$X>.Node n = new Chain<$X>($G).new Node($V); r = n.v;",
        ),
        (
            "Field",
            chain,
            "$X",
            false,
            "Chain<$X> c = new Chain<>($G); c.first.set($V); r = c.first.v;",
        ),
        (
            "Built",
            "static class L<T> { class B { List<T> v = new ArrayList<>(); B with(T t) { v.add(t); return this; } List<T> build() { return v; } } B b() { return new B(); } }",
            "$X",
            false,
            "for ($X s : new L<$X>().b().with($V).build()) { r = s; }",
        ),
        (
            "Fill",
            "static <T, C extends Collection<T>> C fill(C c, T t) { c.add(t); return c; }",
            "$X",
            true,
            "r = Fill.<$X, List<$X>>fill(new ArrayList<>(), $V).get(0);",
        ),
        (
            "Many",
            "@SafeVarargs static <T> List<T> many(T... all) { return Arrays.asList(all); }",
            "$X",
            true,
            "r = Many.<$X>many($G, $V).get(1);",
        ),
        (
            "Same",
            &format!("{one} static <T> T same(T t) {{ return t; }}"),
            "$X",
            true,
            "Function<List<$X>, List<$X>> f = Same::same; r = f.apply(one($V)).get(0);",
        ),
        (
            "Open",
            "static <T> Object Low(T t) { return t; } static <T> Object Own(T t) { return t; }",
            "Object",
            true,
            "r = Open.<$X>$C($V);",
        ),
        // Nothing is known of what the value holds, so it can be null.
        (
            "Found",
            boxed,
            "Object",
            false,
            "Object o = new Box<$X>($V); if (o instanceof Box<?> b) { r = b.v; }",
        ),
        (
            "Cast",
            boxed,
            "Object",
            false,
            "Object o = $G; o = new Box<$X>($V); r = ((Box<?>) o).v;",
        ),
        (
            "Some",
            "interface Shape { } record Full<T>(T v) implements Shape { }",
            "Object",
            false,
            "for (Shape s : List.of(new Full<$X>($V))) { if (s instanceof Full<?> f) { r = f.v(); } }",
        ),
        (
            "Named",
            "interface Opt<T> { } record Pair<N, T>(N n, T v) implements Opt<T> { }",
            "Object",
            false,
            "Opt<Integer> o = new Pair<$X, Integer>($V, 1); if (o instanceof Pair<?, Integer> p) { r = p.n(); }",
        ),
        (
            "Below",
            &format!(
                "{boxed} static class Low extends Box<$X> {{ Low($X x) {{ super(x); }} }} static class Own extends Box<$X> {{ Own($X x) {{ super(x); }} }}"
            ),
            "Object",
            false,
            "Object o = new $C($V); if (o instanceof Box<?> b) { r = b.v; }",
        ),
        (
            "Listed",
            one,
            "Object",
            false,
            "Object o = one($V); if (o instanceof List<?> l) { r = l.get(0); }",
        ),
        (
            "Entries",
            "",
            "Object",
            false,
            "Map<String, $X> m = new HashMap<>(); m.put(\"k\", $V); Object o = m; for (Map.Entry<?, ?> e : ((Map<?, ?>) o).entrySet()) { r = e.getValue(); }",
        ),
    ];
    let marks = [
        ("Null", "String", "null", "\"x\""),
        ("Text", "Val", "new Odd()", "new Sure()"),
        (
            "Order",
            "Collection<Color>",
            "new HashSet<>(List.of(Color.RED, Color.GREEN))",
            "new ArrayList<>(List.of(Color.RED, Color.GREEN))",
        ),
    ];
    let mut files = vec![(
        "Main.java".to_string(),
        "interface Val { }\nclass Odd implements Val { }\nclass Sure implements Val { @Override public String toString() { return \"sure\"; } }\nenum Color { RED, GREEN }\npublic class Main { public static void main(String[] args) { } }\n".to_string(),
    )];
    for (name, classes, result, _, does) in ways {
        for (mark, ty, odd, sure) in marks {
            let of = |value: &str| {
                let does = does.replace("$V", value).replace("$G", sure);
                // A class that is not generic has one place for all its objects,
                // a method that gives an Object one for all its calls.
                let does = does.replace("$C", if value == sure { "Own" } else { "Low" });
                let start = if *result == "Object" { "\"x\"" } else { sure };
                let (gives, end) = if mark == "Null" {
                    (*result, "return r;")
                } else {
                    ("void", "System.out.println(r);")
                };
                (
                    gives.to_string(),
                    format!("{result} r = {start}; {does} {end}"),
                )
            };
            let ((gives, marked), (_, plain)) = (of(odd), of(sure));
            let text = format!(
                "import java.util.*;\nimport java.util.function.*;\nclass {name}{mark} {{\n    {classes}\n    static {gives} marked() {{ {marked} }}\n    static {gives} plain() {{ {plain} }}\n}}\n"
            );
            let text = text
                .replace("$X", ty)
                .replace(&format!("{name}."), &format!("{name}{mark}."))
                .replace(&format!("{name}::"), &format!("{name}{mark}::"));
            files.push((format!("{name}{mark}.java"), text));
        }
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let program = read_files(&files);
    let mut expected = Vec::new();
    for (name, ..) in ways {
        for (mark, what) in [
            (
                "Order",
                "order that differs from run to run (HashSet by the enum Color)",
            ),
            (
                "Text",
                "text that differs from run to run (toString of Odd)",
            ),
        ] {
            expected.push((format!("{name}{mark}.java"), 5, what.to_string()));
        }
    }
    expected.sort();
    let mut found: Vec<_> = program
        .unsupported
        .iter()
        .map(|u| (u.file.clone(), u.line, u.construct.clone()))
        .collect();
    found.sort();
    assert_eq!(found, expected);
    for (name, _, result, known, does) in ways {
        let ty = result
            .replace("$X", "String")
            .replace("Object", "java.lang.Object");
        let of = |method: &str| header(&function(&program, &format!("{name}Null"), method));
        assert_eq!(of("marked()"), format!("() -> {ty}?"), "{name}: {does}");
        let plain = if *known { ty } else { format!("{ty}?") };
        assert_eq!(of("plain()"), format!("() -> {plain}"), "{name}: {does}");
    }
}

/// Programs with a file for each way, once with a value whose text or order
/// differs from run to run and once with a sure one: `$X` is the type of the
/// value and `$V` the value. Only the first may be listed.
fn assert_only_what_differs_is_listed(ways: &[(&str, &str, &str)]) {
    let mut files = vec![(
        "Main.java".to_string(),
        r#"interface Val { }
class Odd implements Val { }
class Sure implements Val { @Override public String toString() { return "sure"; } }
enum Color { RED, GREEN }
class Box<T> { T v; Box(T v) { this.v = v; } @Override public String toString() { return "box"; } }
class Base<T> { T self; }
public class Main { public static void main(String[] args) { } }
"#
        .to_string(),
    )];
    let mut expected = Vec::new();
    for (name, classes, shows) in ways {
        for (mark, ty, odd, sure, what) in [
            (
                "Order",
                "Collection<Color>",
                "new HashSet<>(List.of(Color.RED, Color.GREEN))",
                "new ArrayList<>(List.of(Color.RED, Color.GREEN))",
                "order that differs from run to run (HashSet by the enum Color)",
            ),
            (
                "Text",
                "Val",
                "new Odd()",
                "new Sure()",
                "text that differs from run to run (toString of Odd)",
            ),
        ] {
            for (kind, value) in [("", odd), ("Sure", sure)] {
                let file = format!("{name}{mark}{kind}");
                let text = format!(
                    "import java.util.*;\nimport java.util.function.*;\nclass {file} {{\n    {classes}\n    static void run() {{ {shows} }}\n}}\n"
                );
                let text = text.replace("$X", ty).replace("$V", value);
                files.push((format!("{file}.java"), text));
            }
            expected.push((format!("{name}{mark}.java"), 5, what.to_string()));
        }
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let program = read_files(&files);
    let mut found: Vec<_> = program
        .unsupported
        .iter()
        .map(|u| (u.file.clone(), u.line, u.construct.clone()))
        .collect();
    found.sort();
    expected.sort();
    assert_eq!(found, expected);
}

/// `Comparable<Row>` asks what a Row holds while its supertypes are read: what
/// is written after it counts all the same.
#[test]
fn a_class_that_names_itself_first_holds_what_is_written_after() {
    let row = |head: &str| {
        format!(
            "{head} {{ @Override public $X get() {{ return $V; }} public int compareTo(Row o) {{ return 0; }} }}"
        )
    };
    let first = row("static class Row implements Comparable<Row>, Supplier<$X>");
    let found = |made: &str| {
        format!(
            "Object o = {made}; if (o instanceof Supplier<?> h) {{ System.out.println(h.get()); }}"
        )
    };
    let ways = [
        ("First", first.clone(), found("new Row()")),
        (
            "Last",
            row("static class Row implements Supplier<$X>, Comparable<Row>"),
            found("new Row()"),
        ),
        (
            "Above",
            row("static class Row extends Base<Row> implements Supplier<$X>"),
            found("new Row()"),
        ),
        (
            "Below",
            format!(
                "{first} static class Mid extends Row {{ }} static class Low extends Mid {{ }}"
            ),
            found("new Low()"),
        ),
        (
            "Between",
            format!(
                "interface Both extends Comparable<Row>, Supplier<$X> {{ }} {}",
                row("static class Row implements Both")
            ),
            found("new Row()"),
        ),
        (
            "Other",
            format!(
                "{} static class Low implements Comparable<Row>, Supplier<$X> {{ @Override public $X get() {{ return $V; }} @Override public int compareTo(Row o) {{ return 0; }} }}",
                "static class Row implements Comparable<Low>, Supplier<$X> { @Override public $X get() { return $V; } @Override public int compareTo(Low o) { return 0; } }"
            ),
            found("new Low()"),
        ),
        (
            "Constant",
            "enum Row implements Supplier<$X> { ONE; @Override public $X get() { return $V; } }"
                .into(),
            found("Row.ONE"),
        ),
        (
            "Cast",
            first,
            "Object o = new Row(); System.out.println(((Supplier<?>) o).get());".into(),
        ),
    ];
    let ways: Vec<_> = ways
        .iter()
        .map(|(n, c, s)| (*n, c.as_str(), s.as_str()))
        .collect();
    assert_only_what_differs_is_listed(&ways);
}

/// A `List<Low>` does not name what a Low holds: it goes along when the list
/// goes on as an `Object`, however deep the Low is in it.
#[test]
fn what_a_class_holds_by_its_declaration_goes_along_in_what_holds_it() {
    let low = "static class Low extends Box<$X> { Low() { super($V); } }";
    let found = |object: &str, comes: &str| {
        format!(
            "Object o = {object}; if (o instanceof {comes} instanceof Box<?> b) {{ System.out.println(b.v); }}"
        )
    };
    let ways = [
        ("Listed", low.to_string(), found("List.of(new Low())", "List<?> l && l.get(0)")),
        ("Mapped", low.into(), found("Map.of(\"k\", new Low())", "Map<?, ?> m && m.get(\"k\")")),
        ("Kept", low.into(), found("Optional.of(new Low())", "Optional<?> l && l.get()")),
        ("Array", low.into(), found("new Low[] {new Low()}", "Object[] l && l[0]")),
        (
            "Fielded",
            format!("{low} record Full<T>(T f) {{ }}"),
            found("new Full<>(new Low())", "Full<?> l && l.f()"),
        ),
        (
            "Deeper",
            low.into(),
            found("List.of(List.of(new Low()))", "List<?> l && l.get(0) instanceof List<?> k && k.get(0)"),
        ),
        (
            "Lower",
            format!("{low} static class Lower extends Low {{ }}"),
            found("List.of(new Lower())", "List<?> l && l.get(0)"),
        ),
        (
            "Declared",
            format!("{low} static class Deep extends Box<List<Low>> {{ Deep() {{ super(List.of(new Low())); }} }}"),
            found("new Deep()", "Box<?> l && l.v instanceof List<?> k && k.get(0)"),
        ),
        (
            "Given",
            format!("{low} static void put(List<? super Low> l) {{ l.add(new Low()); }}"),
            "List<Object> l = new ArrayList<>(); put(l); if (l.get(0) instanceof Box<?> b) { System.out.println(b.v); }".into(),
        ),
        (
            "Taken",
            format!("{low} static void put(List<? super Low> l) {{ l.add(new Low()); }}"),
            "List<Box<? extends Object>> l = new ArrayList<>(); put(l); System.out.println(l.get(0).v);".into(),
        ),
        (
            "Offered",
            format!("{low} static void put(List<? super Low> l) {{ l.add(new Low()); }}"),
            "List<Box<$X>> l = new ArrayList<>(); put(l); System.out.println(l.get(0).v);".into(),
        ),
        // The type is still there.
        ("Typed", low.into(), "List<Low> l = List.of(new Low()); System.out.println(l.get(0).v);".into()),
    ];
    let ways: Vec<_> = ways
        .iter()
        .map(|(n, c, s)| (*n, c.as_str(), s.as_str()))
        .collect();
    assert_only_what_differs_is_listed(&ways);
}

/// A `Box<?>[]` is an `Object[]` too: what goes in there comes out of it.
#[test]
fn an_array_gives_what_was_put_in_it_by_a_wider_type() {
    let low = "static class Low extends Box<$X> { Low() { super($V); } }";
    let two =
        "static class Two<A, B> extends Box<B> { A a; Two(A a, B b) { super(b); this.a = a; } }";
    let ways = [
        (
            "Wider",
            low.to_string(),
            "Box<?>[] own = new Box<?>[1]; Object[] all = own; all[0] = new Low(); System.out.println(own[0].v);",
        ),
        (
            "Above",
            two.into(),
            "Two<?, ?>[] own = new Two<?, ?>[1]; Box<?>[] all = own; all[0] = new Two<>($V, \"x\"); System.out.println(own[0].a);",
        ),
        (
            "Nested",
            low.into(),
            "Box<?>[][] own = new Box<?>[1][1]; Object[] all = own; all[0] = new Low[] {new Low()}; System.out.println(own[0][0].v);",
        ),
        (
            "Passed",
            format!("{low} static void put(Object[] all) {{ all[0] = new Low(); }}"),
            "Box<?>[] own = new Box<?>[1]; put(own); System.out.println(own[0].v);",
        ),
        (
            "Narrowed",
            low.into(),
            "Object[] all = new Box<?>[1]; Box<?>[] own = (Box<?>[]) all; all[0] = new Low(); System.out.println(own[0].v);",
        ),
    ];
    let ways: Vec<_> = ways.iter().map(|(n, c, s)| (*n, c.as_str(), *s)).collect();
    assert_only_what_differs_is_listed(&ways);
}

/// A null put in an array by a wider type is in it by every name; where none
/// is put in, there is none.
#[test]
fn an_array_holds_a_null_only_where_one_is_put_in_by_some_name() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    static class Box<T> { T v; Box(T v) { this.v = v; } }
    static class Two<A, B> extends Box<B> { A a; Two(A a, B b) { super(b); this.a = a; } }

    static String same(Box<String>[] own) { Box<String>[] all = own; return all[0].v; }
    static String above(Two<Integer, String>[] own) { Box<String>[] all = own; return all[0].v; }
    static String put(Two<Integer, String>[] own) {
        Object[] all = own;
        all[0] = new Two<>(1, "a");
        return own[0].v;
    }
    static String held(Two<Integer, String>[] own) {
        Object[] all = own;
        all[0] = new Two<Integer, String>(null, "a");
        return own[0].v;
    }

    @SuppressWarnings("unchecked")
    public static void main(String[] args) {
        System.out.println(same(new Box[] {new Box<>("a")}));
        System.out.println(above(new Two[] {new Two<>(1, "a")}));
        System.out.println(put(new Two[] {new Two<>(1, "a")}));
        System.out.println(held(new Two[] {new Two<>(1, "a")}));
    }
}
"#,
    )]);
    let of = |signature: &str| header(&function(&program, "Main", signature));
    assert_eq!(of("same(Main.Box[])"), "(Main.Box<String>[]) -> String");
    assert_eq!(
        of("above(Main.Two[])"),
        "(Main.Two<Box(i32), String>[]) -> String"
    );
    assert_eq!(
        of("put(Main.Two[])"),
        "(Main.Two<Box(i32), String>[]) -> String"
    );
    assert_eq!(
        of("held(Main.Two[])"),
        "(Main.Two<Box(i32)?, String>[]) -> String"
    );
}

/// The methods of `Main` without parameters that can end in `exception`.
fn ending_in(program: &Program, exception: &str) -> Vec<String> {
    let name = format!("java.lang.{exception}");
    methods(program, "Main")
        .iter()
        .filter(|m| m.params.is_empty())
        .filter(|m| m.raises.contains(&name) || facts(m).traps.contains(&name))
        .map(|m| m.name.clone())
        .collect()
}

/// A place of a container has as many names as there are types for it: what
/// goes in by one of them comes out by the others. Of these each fails on a
/// JDK but the last four.
#[test]
fn a_null_put_in_by_one_name_comes_out_by_the_others() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.*;
import java.util.function.*;

public class Main {
    static class Box<T> { T v; Box(T v) { this.v = v; } void set(T n) { v = n; } T get() { return v; } }
    interface Named { String name(); }
    record N(String name) implements Named { }
    static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } Object[] raw() { return all; } T at(int i) { return all[i]; } }
    static class Hold { Object o; void go() { if (o instanceof List<?> l) { l.set(0, null); } } }
    static Object[] kept;

    static <T> void put(T[] all) { Object[] a = all; a[0] = null; }
    static <T> void putBox(T[] all) { Object[] a = all; a[0] = new Box<String>(null); }
    static void putWide(Object[] a) { a[0] = new Box<String>(null); }
    static <T> void putOn(T[] all) { putWide(all); }
    static void found(Object o) { if (o instanceof Object[] a) { a[0] = null; } }
    static void foundBox(Object o) { ((Object[]) o)[0] = new Box<String>(null); }
    static void cast(Object o) { ((List<?>) o).add(null); }
    static void listed(Object o) { if (o instanceof List<?> l) { l.add(null); } }
    static void keyed(Object o) { if (o instanceof Map<?, ?> m) { m.put(null, null); } }
    static void given(List<?> l) { l.add(null); }
    static void set(Object o) { ((Box<?>) o).set(null); }
    static void field(Object o) { ((Box<?>) o).v = null; }
    @SuppressWarnings("unchecked") static Box<String>[] boxes() { return new Box[] {new Box<>("x")}; }
    static <T> T first(T[] all) { Object[] raw = all; System.out.println(raw[0]); return all[0]; }

    static int param() { String[] a = {"x"}; put(a); return a[0].length(); }
    static int paramBox() { Box<String>[] a = boxes(); putBox(a); return a[0].v.length(); }
    static int paramOn() { Box<String>[] a = boxes(); putOn(a); return a[0].v.length(); }
    static int back() { String[] a = {"x"}; new Pool<>(a).raw()[0] = null; return a[0].length(); }
    static int backAgain() { String[] a = {"x"}; Pool<String> p = new Pool<>(a); p.raw()[0] = null; return p.at(0).length(); }
    static int inField() { String[] a = {"x"}; kept = a; kept[0] = null; return a[0].length(); }
    static int filled() { String[] a = {"x"}; Object[] b = a; Arrays.fill(b, null); return a[0].length(); }
    static int copied() { String[] a = {"x"}; Object[] b = a; Object[] c = {null}; System.arraycopy(c, 0, b, 0, 1); return a[0].length(); }
    static int listedIn() { String[] a = {"x"}; List<String> l = new ArrayList<>(); l.add(null); l.toArray(a); return a[0].length(); }
    static int listedShort() { String[] a = {"x", "y"}; List<String> l = new ArrayList<>(); l.add("z"); l.toArray(a); return a[1].length(); }
    static int deep() { String[][] a = {{"x"}}; Object[] b = a; ((Object[]) b[0])[0] = null; return a[0][0].length(); }
    static int row() { String[][] a = {{"x"}}; Object[] b = a; b[0] = new String[] {null}; return a[0][0].length(); }
    static int above() { N[] a = {new N("x")}; Named[] b = a; b[0] = null; return a[0].name().length(); }
    static int called() { String[] a = {"x"}; Consumer<Object[]> c = x -> x[0] = null; c.accept(a); return a[0].length(); }
    static int inList() { String[] a = {"x"}; List<Object[]> l = new ArrayList<>(); l.add(a); l.get(0)[0] = null; return a[0].length(); }
    static int asObject() { String[] a = {"x"}; found(a); return a[0].length(); }
    static int asObjectBox() { Box<String>[] a = boxes(); foundBox(a); return a[0].v.length(); }
    static int listCast() { List<String> a = new ArrayList<>(); cast(a); return a.get(0).length(); }
    static int listFound() { List<String> a = new ArrayList<>(); listed(a); return a.get(0).length(); }
    static int mapFound() { Map<String, String> a = new HashMap<>(); keyed(a); return a.keySet().iterator().next().length(); }
    static int listGiven() { List<String> a = new ArrayList<>(); given(a); return a.get(0).length(); }
    static int boxSet() { Box<String> a = new Box<>("x"); set(a); return a.get().length(); }
    static int boxField() { Box<String> a = new Box<>("x"); field(a); return a.get().length(); }
    static int inMap() { List<String> a = new ArrayList<>(); a.add("x"); Map<String, Object> m = new HashMap<>(); m.put("k", a); ((List<?>) m.get("k")).set(0, null); return a.get(0).length(); }
    static int kept() { Hold h = new Hold(); List<String> a = new ArrayList<>(); a.add("x"); h.o = a; h.go(); return a.get(0).length(); }

    static int shownOnly() { String[] a = {"x"}; Object[] b = a; System.out.println(b[0]); return a[0].length(); }
    static int shownParam() { String[] a = {"x"}; return first(a).length(); }
    static int shownList() { List<String> a = new ArrayList<>(); a.add("x"); Object o = a; System.out.println(o); return a.get(0).length(); }
    static int shownCopy() { List<String> a = new ArrayList<>(); a.add("x"); String[] b = a.toArray(new String[a.size()]); return b[0].length(); }

    public static void main(String[] args) { }
}
"#,
    )]);
    let read = methods(&program, "Main");
    let mut all: Vec<_> = read
        .iter()
        .filter(|m| m.params.is_empty() && facts(m).signature != "boxes()")
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(
        all.split_off(all.len() - 4),
        ["shownOnly", "shownParam", "shownList", "shownCopy"]
    );
    assert_eq!(all.len(), 25);
    assert_eq!(ending_in(&program, "NullPointerException"), all);
}

/// Ways to put `$N` in an array that is a `Box<..>[] a` by another of its
/// names. On each line the class, what else it has, and the way.
const BY_ANOTHER_NAME: &str = r#"ByDirect |  | Object[] o = a; o[0] = $N;
ByWider |  | Box<?>[] o = a; o[0] = $N;
ByObjectParam | static void put(Object[] b, Object t) { b[0] = t; } | put(a, $N);
ByGeneric | static <T> void put(T[] b, T t) { b[0] = t; } | Object[] o = a; put(o, $N);
ByExplicit | static <T> void put(T[] b, T t) { b[0] = t; } | ByExplicit.<Object>put(a, $N);
ByTwice | static <T> void put(T[] b, T t) { b[0] = t; } static <T> void on(T[] b, T t) { put(b, t); } | Object[] o = a; on(o, $N);
ByVarargs | @SafeVarargs static <T> void put(T[] b, T... s) { b[0] = s[0]; } | Object[] o = a; put(o, $N, "y");
ByAsList |  | Object[] o = a; Arrays.asList(o).set(0, $N);
ByInner | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } class Slot { void set(T t) { all[0] = t; } } } | new Pool<Object>(a).new Slot().set($N);
ByPool | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } void set(T t) { all[0] = t; } } | new Pool<Object>(a).set($N);
ByFill |  | Object[] o = a; Arrays.fill(o, $N);
ByCopied |  | Object[] o = a; Object[] c = {$N}; System.arraycopy(c, 0, o, 0, 1);
ByCopiedAny | static void copy(Object from, Object to) { System.arraycopy(from, 0, to, 0, 1); } | copy(new Object[] {$N}, a);
ByToArray |  | List<Object> l = new ArrayList<>(); l.add($N); l.toArray(a);
BySetAll |  | Object[] o = a; Arrays.setAll(o, i -> $N);
ByLambda |  | Consumer<Object[]> c = x -> x[0] = $N; c.accept(a);
ByLambdaTwo |  | BiConsumer<Object[], Object> c = (x, y) -> x[0] = y; c.accept(a, $N);
ByReference | static void put(Object[] b, Object t) { b[0] = t; } | BiConsumer<Object[], Object> c = ByReference::put; c.accept(a, $N);
ByGenericReference | static <T> void put(T[] b, T t) { b[0] = t; } | BiConsumer<Object[], Object> c = ByGenericReference::put; c.accept(a, $N);
ByField | static Object[] kept; | kept = a; kept[0] = $N;
ByRecord | record Held(Object[] all) { } | new Held(a).all()[0] = $N;
ByGenericRecord | record Held<T>(T[] all) { } | new Held<Object>(a).all()[0] = $N;
ByList |  | List<Object[]> l = new ArrayList<>(); l.add(a); l.get(0)[0] = $N;
ByMap |  | Map<String, Object[]> m = new HashMap<>(); m.put("k", a); m.get("k")[0] = $N;
ByAsObject |  | Object o = a; ((Object[]) o)[0] = $N;
ByPattern |  | Object o = a; if (o instanceof Object[] b) { b[0] = $N; }
ByReturned | static Object[] wide(Object[] b) { return b; } | wide(a)[0] = $N;
BySame | static <T> T same(T t) { return t; } | Object[] o = same(a); o[0] = $N;
ByTernary |  | Object[] o = a.length > 0 ? a : new Object[1]; o[0] = $N;
ByEach |  | for (Object[] o : List.<Object[]>of(a)) { o[0] = $N; }
ByOptional |  | Optional.<Object[]>of(a).get()[0] = $N;
ByReplaceAll |  | Object[] o = a; Arrays.asList(o).replaceAll(x -> $N);
ByListFill |  | Object[] o = a; Collections.fill(Arrays.asList(o), $N);
ByAnonymous |  | new Object() { void go(Object[] b) { b[0] = $N; } }.go(a);
ByNested |  | Object[] all = {a}; ((Object[]) all[0])[0] = $N;
ByOwnFunction | interface Put<T> { void put(T[] b, T t); } | Put<Object> p = (b, t) -> b[0] = t; p.put(a, $N);
BySubclass | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } void set(T t) { all[0] = t; } } static class Low extends Pool<Object> { Low(Object[] a) { super(a); } } | new Low(a).set($N);
BySubclassWithin | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } } static class Low extends Pool<Object> { Low(Object[] a) { super(a); } void set(Object t) { all[0] = t; } } | new Low(a).set($N);
BySwapped | static <T> void swap(T[] b, T[] c) { T t = b[0]; b[0] = c[0]; c[0] = t; } | Object[] o = a; swap(o, new Object[] {$N});
BySupplied | static <T> void put(T[] b, Supplier<T> s) { b[0] = s.get(); } | Object[] o = a; put(o, () -> $N);
ByFromList | static <T> void put(T[] b, List<T> s) { b[0] = s.get(0); } | Object[] o = a; List<Object> l = new ArrayList<>(); l.add($N); put(o, l);
ByFromAny | static <T> void put(T[] b, List<? extends T> s) { b[0] = s.get(0); } | Object[] o = a; List<Object> l = new ArrayList<>(); l.add($N); put(o, l);
ByBounded | static <T, U extends T> void put(T[] b, U t) { b[0] = t; } | Object[] o = a; put(o, $N);
ByVarargsOnly | static <T> T[] all(T... t) { return t; } static void put(Object[] b, Object t) { b[0] = t; } | put(all(a), 0 == 1 ? "" : $N); Object[] o = a; o = all(o); o[0] = $N;
ByInnerThis | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } class Slot { void set(T t) { Pool.this.all[0] = t; } } } | Pool<Object> p = new Pool<>(a); Pool<Object>.Slot s = p.new Slot(); s.set($N);
ByInnerField | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } class Slot { T held; void put() { all[0] = held; } } } | Pool<Object>.Slot s = new Pool<Object>(a).new Slot(); s.held = $N; s.put();
ByInnerMade | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } class Slot { Slot(T t) { all[0] = t; } } } | new Pool<Object>(a).new Slot($N);
ByInnerGiven | static class Pool<T> { T one; class Slot { final T[] all; Slot(T[] all) { this.all = all; } void set(T t) { all[0] = t; } } } | new Pool<Object>().new Slot(a).set($N);
ByInnerDeep | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } class Mid { class Slot { void set(T t) { all[0] = t; } } } } | new Pool<Object>(a).new Mid().new Slot().set($N);
ByInnerMethod | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } Slot slot() { return new Slot(); } class Slot { void set(T t) { all[0] = t; } } } | new Pool<Object>(a).slot().set($N);
ByLocalClass | static <T> void put(T[] b, T t) { class In { void go(T s) { b[0] = s; } } new In().go(t); } | Object[] o = a; put(o, $N);
ByLambdaWithin | static <T> void put(T[] b, T t) { Runnable r = () -> b[0] = t; r.run(); } | Object[] o = a; put(o, $N);
ByTwoGeneric | static class Pool<T> { <U extends T> void put(T[] b, U t) { b[0] = t; } } | new Pool<Object>().put(a, $N);
ByConstructor | static class Put { <T> Put(T[] b, T t) { b[0] = t; } } | Object[] o = a; new Put(o, $N);
BySuperCall | static class Pool<T> { Pool(T[] b, T t) { b[0] = t; } } static class Low extends Pool<Object> { Low(Object[] b, Object t) { super(b, t); } } | new Low(a, $N);
ByInterfaceAbove | interface Put<T> { void put(T[] b, T t); } static class One implements Put<Object> { public void put(Object[] b, Object t) { b[0] = t; } } | Put<Object> p = new One(); p.put(a, $N);
ByGenericAbove | interface Put { <T> void put(T[] b, T t); } static class One implements Put { public <T> void put(T[] b, T t) { b[0] = t; } } | Put p = new One(); Object[] o = a; p.put(o, $N);
ByListOfAsList | static <T> void put(List<T> b, T t) { b.set(0, t); } | Object[] o = a; put(Arrays.asList(o), $N);
ByCastUp | static <T> void put(T[] b, T t) { b[0] = t; } | put((Object[]) a, $N);
ByRecursive | static <T> void put(T[] b, T t, int n) { if (n == 0) { b[0] = t; } else { put(b, t, n - 1); } } | Object[] o = a; put(o, $N, 3);
ByInnerSuper | static class Base<U> { void set(U[] b, U u) { b[0] = u; } } static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } class Slot extends Base<T> { void go(T t) { set(all, t); } } } | new Pool<Object>(a).new Slot().go($N);
ByInnerIterator | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } class At { int i; void set(T t) { all[i] = t; } } At at() { return new At(); } } | Pool<Object> p = new Pool<>(a); p.at().set($N);
ByHolderParam | static class Hold<T> { T[] all; Hold(T[] all) { this.all = all; } } static <T> void put(Hold<T> h, T t) { h.all[0] = t; } | put(new Hold<Object>(a), $N);
ByTemplate | static abstract class Fill<T> { abstract T make(); void go(T[] b) { b[0] = make(); } } | Object[] o = a; new Fill<Object>() { Object make() { return $N; } }.go(o);
ByVarargsGeneric | @SafeVarargs static <T> void put(T t, T... b) { b[0] = t; } | Object[] o = a; put($N, o);
ByRowOf | static <T> T[] row(T[][] b) { return b[0]; } | Object[][] all = {a}; row(all)[0] = $N;
ByListRow | static <T> void put(List<T[]> l, T t) { l.get(0)[0] = t; } | List<Object[]> l = new ArrayList<>(); l.add(a); put(l, $N);
ByReturnBack | static <T> T[] put(T[] b, T t) { b[0] = t; return b; } | Object[] o = put((Object[]) a, $N);"#;

const BOX: &str = "static class Box<T> { T v; Box(T v) { this.v = v; } void set(T n) { v = n; } T get() { return v; } @Override public String toString() { return \"box\"; } }";

fn ways(text: &'static str) -> Vec<Vec<&'static str>> {
    text.lines().map(|way| way.split(" | ").collect()).collect()
}

/// A class with a file for each way, and all that is in it is its own: `go`
/// puts in, and `read` uses it.
fn a_file_for_each(classes: impl Iterator<Item = (String, String)>) -> Program {
    let main = "class Odd { }\npublic class Main { public static void main(String[] args) { } }\n";
    let mut files = vec![("Main.java".to_string(), main.to_string())];
    for (name, members) in classes {
        let text = format!(
            "import java.util.*;\nimport java.util.function.*;\nimport java.util.stream.*;\n\nclass {name} {{\n    {BOX}\n{members}}}\n"
        );
        files.push((format!("{name}.java"), text));
    }
    let files: Vec<_> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    read_files(&files)
}

fn put_by_another_name(ty: &str, value: &str, reads: &str) -> Program {
    a_file_for_each(ways(BY_ANOTHER_NAME).iter().map(|way| {
        let [name, more, put] = way[..] else {
            panic!("{way:?}")
        };
        let members = format!(
            "    {more}\n    @SuppressWarnings(\"unchecked\") static Box<{ty}>[] a = new Box[] {{new Box<{ty}>(\"x\")}};\n    static void go() {{ {put} }}\n    static void read() {{ {reads} }}\n"
        );
        (name.to_string(), members.replace("$N", value))
    }))
}

/// The `read` of each class can end in a `NullPointerException`.
fn assert_each_reads_a_null(program: &Program, ways: &[Vec<&str>]) {
    assert_eq!(unsupported(program), []);
    let null = "java.lang.NullPointerException".to_string();
    let reads = |name: &str| {
        facts(&function(program, name, "read()"))
            .traps
            .contains(&null)
    };
    let without: Vec<_> = ways
        .iter()
        .map(|way| way[0])
        .filter(|name| !reads(name))
        .collect();
    assert_eq!(without, [""; 0]);
}

/// What goes in an array by an `Object[]`, a `T[]` or a list of it is in it by
/// its own name too: each of these ends in a `NullPointerException` on a JDK.
#[test]
fn what_goes_in_an_array_by_any_way_comes_out_by_its_own_type() {
    let read = "System.out.println(a[0].v.length());";
    let program = put_by_another_name("String", "new Box<String>(null)", read);
    assert_each_reads_a_null(&program, &ways(BY_ANOTHER_NAME));

    // The same ways with a text that differs from run to run.
    let read = "System.out.println(a[0].v);";
    let program = put_by_another_name("Object", "new Box<Object>(new Odd())", read);
    let listed: BTreeSet<_> = program
        .unsupported
        .iter()
        .map(|u| (u.file.clone(), u.construct.as_str()))
        .collect();
    let why = "text that differs from run to run (toString of Odd)";
    let ways = ways(BY_ANOTHER_NAME);
    let all = ways.iter().map(|way| (format!("{}.java", way[0]), why));
    assert_eq!(listed, all.collect());
}

/// Ways for a null into a container that the program has by a type that does
/// not say what it holds. On each line the class, what else it has, the
/// container, the way, and what is null then.
const FOUND_AGAIN: &str = r#"InBoxInto | static <T> void into(Box<T> b, T t) { b.v = t; } | Box<String> c = new Box<>("x") | Object o = c; into((Box<?>) o, null); | c.v
InBoxSet | static <T> void into(Box<T> b, T t) { b.set(t); } | Box<String> c = new Box<>("x") | Object o = c; into((Box<?>) o, null); | c.v
InBoxPattern | static <T> void into(Box<T> b, T t) { b.set(t); } | Box<String> c = new Box<>("x") | Object o = c; if (o instanceof Box<?> b) { into(b, null); } | c.v
InBoxWithin | static <T> void into(Box<T> b) { b.set(null); } | Box<String> c = new Box<>("x") | Object o = c; into((Box<?>) o); | c.v
InBoxPlain | static <T> void into(Box<T> b, T t) { b.set(t); } | Box<String> c = new Box<>("x") | Box<?> o = c; into(o, null); | c.v
InListFill |  | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; Collections.fill((List<?>) o, null); | c.get(0)
InListAddAll |  | List<String> c = new ArrayList<>() | Object o = c; Collections.addAll((List<?>) o, null, null); | c.get(0)
InListReplace |  | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; ((List<?>) o).replaceAll(x -> null); | c.get(0)
InListSet |  | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; ((List<?>) o).set(0, null); | c.get(0)
InListGeneric | static <T> void add(List<T> l) { l.add(0, null); } | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; add((List<?>) o); | c.get(0)
InListGenericTwo | static <T> void add(List<T> l, T t) { l.add(0, t); } | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; add((List<?>) o, null); | c.get(0)
InListSuper | static <T> void add(List<? super T> l, T t) { l.add(0, t); } | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; add((List<?>) o, null); | c.get(0)
InListAdder | static class Adder<T> { final List<T> l; Adder(List<T> l) { this.l = l; } void go() { l.add(0, null); } } | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; new Adder<>((List<?>) o).go(); | c.get(0)
InListAdderTwo | static class Adder<T> { final List<T> l; Adder(List<T> l) { this.l = l; } void go(T t) { l.add(0, t); } } | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; new Adder<>((List<?>) o).go(null); | c.get(0)
InListInner | static class Adder<T> { final List<T> l; Adder(List<T> l) { this.l = l; } class In { void go(T t) { l.add(0, t); } } } | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; Adder<?> r = new Adder<>((List<?>) o); r.new In().go(null); | c.get(0)
InSubList |  | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; ((List<?>) o).subList(0, 1).set(0, null); | c.get(0)
InMapPut |  | Map<String, String> c = new HashMap<>() | Object o = c; ((Map<?, ?>) o).put(null, null); | c.keySet().iterator().next()
InMapReplace |  | Map<String, String> c = new HashMap<>(Map.of("k", "v")) | Object o = c; ((Map<?, ?>) o).replaceAll((k, v) -> null); | c.values().iterator().next()
InMapGeneric | static <K, V> void add(Map<K, V> m, K k, V v) { m.put(k, v); } | Map<String, String> c = new HashMap<>() | Object o = c; add((Map<?, ?>) o, null, null); | c.values().iterator().next()
InMapEntry |  | Map<String, String> c = new HashMap<>(Map.of("k", "v")) | Object o = c; for (Map.Entry<?, ?> e : ((Map<?, ?>) o).entrySet()) { e.setValue(null); } | c.get("k")
InSetAdd | static <T> void add(Collection<T> l, T t) { l.add(t); } | Set<String> c = new HashSet<>() | Object o = c; add((Set<?>) o, null); | c.iterator().next()
InQueueOffer | static <T> void add(Collection<T> l, T t) { l.add(t); } | LinkedList<String> c = new LinkedList<>() | Object o = c; add((Deque<?>) o, null); | c.getFirst()
InCopyObject | static void copy(Object from, Object to) { System.arraycopy(from, 0, to, 0, 1); } | String[] c = {"x"} | copy(new String[1], c); | c[0]
InCopyObjectFrom | static void copy(Object from, String[] to) { System.arraycopy(from, 0, to, 0, 1); } | String[] c = {"x"} | copy(new String[1], c); | c[0]
InCopyObjectTo | static void copy(String[] from, Object to) { System.arraycopy(from, 0, to, 0, 1); } | String[] c = {"x"} | copy(new String[1], c); | c[0]
InCopyRows | static void copy(Object from, Object to) { System.arraycopy(from, 0, to, 0, 1); } | String[][] c = {{"x"}} | copy(new String[][] {{null}}, c); | c[0][0]
InCopyGeneric | static <T> void copy(T from, T to) { System.arraycopy(from, 0, to, 0, 1); } | String[] c = {"x"} | copy(new String[1], c); | c[0]
InUpperBound | static <A extends List<String>, B extends A> void add(B c) { c.add(null); } | List<String> c = new ArrayList<>() | add(c); | c.get(0)
InUpperBoundTwo | static <E, A extends List<E>, B extends A> void add(B c, E e) { c.add(e); } | List<String> c = new ArrayList<>() | add(c, null); | c.get(0)
InUpperBoundOne | static <A extends List<String>> void add(A c) { c.add(null); } | List<String> c = new ArrayList<>() | add(c); | c.get(0)
InUpperBoundReturn | static <A extends List<String>> A make() { return null; } | List<String> c = make() |  | c.get(0)
InSameTypeInner | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } class Slot { void set(T t) { all[0] = t; } } } | String[] c = {"x"} | new Pool<>(c).new Slot().set(null); | c[0]
InSameTypeInnerList | static class Pool<T> { final List<T> all; Pool(List<T> all) { this.all = all; } class Slot { void set(T t) { all.set(0, t); } } } | List<String> c = new ArrayList<>(List.of("x")) | new Pool<>(c).new Slot().set(null); | c.get(0)
InClearT | static <T> void clear(T[] b) { b[0] = null; } | String[] c = {"x"} | Object[] o = c; clear(o); | c[0]
InClearTwice | static <T> void clear(T[] b) { b[0] = null; } static <T> void on(T[] b) { clear(b); } | String[] c = {"x"} | Object[] o = c; on(o); | c[0]
InClearPool | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } void clear() { all[0] = null; } } | String[] c = {"x"} | new Pool<Object>(c).clear(); | c[0]
InClearInner | static class Pool<T> { final T[] all; Pool(T[] all) { this.all = all; } class Slot { void clear() { all[0] = null; } } } | String[] c = {"x"} | new Pool<Object>(c).new Slot().clear(); | c[0]
InClearField | static class Pool<T> { T one; void put(T[] b) { b[0] = one; } } | String[] c = {"x"} | new Pool<Object>().put(c); | c[0]
InClearList | static <T> void clear(List<T> b) { b.set(0, null); } | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; clear((List<?>) o); | c.get(0)
InClearListField | static class Pool<T> { final List<T> all; Pool(List<T> all) { this.all = all; } void clear() { all.set(0, null); } } | List<String> c = new ArrayList<>(List.of("x")) | Object o = c; new Pool<>((List<?>) o).clear(); | c.get(0)
InClearSub | static abstract class Pool<T> { abstract T[] all(); void clear() { all()[0] = null; } } static class Low extends Pool<Object> { final Object[] o; Low(Object[] o) { this.o = o; } Object[] all() { return o; } } | String[] c = {"x"} | new Low(c).clear(); | c[0]
InClearLambda | static <T> void clear(T[] b) { Runnable r = () -> b[0] = null; r.run(); } | String[] c = {"x"} | Object[] o = c; clear(o); | c[0]
InNoneT | static <T> T none() { return null; } | String[] c = {"x"} | Object[] o = c; o[0] = none(); | c[0]
InPutNull | static <T> void put(T[] b, T t) { b[0] = t; } | String[] c = {"x"} | Object[] o = c; put(o, null); | c[0]
InLastRow | static <T> void cut(T[] b, int n) { for (int i = n; i < b.length; i++) { b[i] = null; } } | String[] c = {"x", "y"} | Object[] o = c; cut(o, 1); | c[1]
InSwapNull | static <T> void swap(T[] b, int i, int j) { T t = b[i]; b[i] = b[j]; b[j] = t; } | String[] c = {"x", "y"} | Object[] o = c; Object[] n = {null, "z"}; swap(n, 0, 1); System.arraycopy(n, 0, o, 0, 2); | c[1]
InNestedBox |  | Box<List<String>> c = new Box<>(new ArrayList<>(List.of("x"))) | Object o = c; ((List<?>) ((Box<?>) o).get()).set(0, null); | c.get().get(0)
InNestedBoxTwo | static void set(Object l) { ((List<?>) l).set(0, null); } | Box<List<String>> c = new Box<>(new ArrayList<>(List.of("x"))) | Object o = c; set(((Box<?>) o).get()); | c.get().get(0)
InCollectionAdd | static <T> void add(Collection<T> l, T t) { l.add(t); } | List<String> c = new ArrayList<>() | Object o = c; if (o instanceof Collection<?> k) { add(k, null); } | c.get(0)
InEntryGeneric | static <K, V> void cut(Map<K, V> m) { for (Map.Entry<K, V> e : m.entrySet()) { e.setValue(null); } } | Map<String, String> c = new HashMap<>(Map.of("k", "v")) | Object o = c; cut((Map<?, ?>) o); | c.values().iterator().next()
InMapKeys | static <K, V> void cut(Map<K, V> m) { for (K k : m.keySet()) { m.put(k, null); } } | Map<String, String> c = new HashMap<>(Map.of("k", "v")) | Object o = c; cut((Map<?, ?>) o); | c.values().iterator().next()
InBoundThree | static <A extends List<String>, B extends A, C extends B> void add(C c) { c.set(0, null); } | List<String> c = new ArrayList<>(List.of("x")) | add(c); | c.get(0)
InBoundInner | static <A extends Box<String>, B extends A> void add(List<B> l) { l.get(0).set(null); } | List<Box<String>> c = new ArrayList<>(List.of(new Box<>("x"))) | add(c); | c.get(0).get()
InBoundLater | static <B extends A, A extends List<String>> void add(B c) { c.set(0, null); } | List<String> c = new ArrayList<>(List.of("x")) | add(c); | c.get(0)
InBoundSeveral | static <A extends Object & List<String>, B extends A> void add(B c) { c.set(0, null); } | List<String> c = new ArrayList<>(List.of("x")) | add(c); | c.get(0)
InBoundSeveralLow | static <A extends Object & List<String>, B extends A, C extends B> void add(C c) { c.set(0, null); } | List<String> c = new ArrayList<>(List.of("x")) | add(c); | c.get(0)
InCopyList | static void copy(Object from, Object to) { System.arraycopy(from, 0, to, 0, 1); } @SuppressWarnings("unchecked") static List<String>[] lists() { return new List[] {new ArrayList<>(List.of("x"))}; } | List<String>[] c = lists() | List<String> n = new ArrayList<>(); n.add(null); copy(new List<?>[] {n}, c); | c[0].get(0)
InCopyField | static Object kept; | String[] c = {"x"} | kept = c; System.arraycopy(new String[1], 0, kept, 0, 1); | c[0]"#;

/// The same where a class names what the container holds, and the type of the
/// value does not.
const NAMED_ABOVE: &str = r#"InDeclaredBox | static class Named extends Box<String> { Named(String s) { super(s); } } | Named c = new Named("x") | Object o = c; if (o instanceof Box<?> b) { b.set(null); } | c.get()
InDeclaredCast | static class Named extends Box<String> { Named(String s) { super(s); } } | Named c = new Named("x") | Object o = c; ((Box<?>) o).set(null); | c.get()
InDeclaredField | static class Named extends Box<String> { Named(String s) { super(s); } } | Named c = new Named("x") | Object o = c; ((Box<?>) o).v = null; | c.get()
InDeclaredParam | static class Named extends Box<String> { Named(String s) { super(s); } } static void set(Object o) { ((Box<?>) o).set(null); } | Named c = new Named("x") | set(c); | c.get()
InDeclaredTwice | static class Two<A, B> extends Box<B> { A a; Two(A a, B b) { super(b); this.a = a; } } static class Low extends Two<Integer, String> { Low(String s) { super(1, s); } } | Low c = new Low("x") | Object o = c; ((Box<?>) o).set(null); | c.get()
InDeclaredTwiceA | static class Two<A, B> extends Box<B> { A a; Two(A a, B b) { super(b); this.a = a; } } static class Low extends Two<String, Integer> { Low(String s) { super(s, 1); } } | Low c = new Low("x") | Object o = c; ((Two<?, ?>) o).a = null; | c.a
InDeclaredInterface | interface Holder<T> { void hold(T t); T held(); } static class Own implements Holder<String> { String s = "x"; public void hold(String t) { s = t; } public String held() { return s; } } | Own c = new Own() | Object o = c; ((Holder<?>) o).hold(null); | c.held()
InDeclaredInArray | static class Named extends Box<String> { Named(String s) { super(s); } } | Named c = new Named("x") | Object[] o = {c}; ((Box<?>) o[0]).set(null); | c.get()
InDeclaredGeneric | static class Named extends Box<String> { Named(String s) { super(s); } } static <T> void set(T o) { if (o instanceof Box<?> b) { b.set(null); } } | Named c = new Named("x") | set(c); | c.get()
InDeclaredWithin | static class Named extends Box<List<String>> { Named(List<String> s) { super(s); } } | Named c = new Named(new ArrayList<>(List.of("x"))) | Object o = c; ((List<?>) ((Box<?>) o).get()).set(0, null); | c.get().get(0)
InDeclaredWithinHidden | static class Named extends Box<List<String>> { Named(List<String> s) { super(s); } } static void set(Object l) { ((List<?>) l).set(0, null); } | Named c = new Named(new ArrayList<>(List.of("x"))) | Object o = c; if (o instanceof Box<?> b) { set(b.get()); } | c.get().get(0)
InDeclaredHolder | static class Hold<T> { final List<T> l = new ArrayList<>(); } static class Named extends Hold<String> { } | Named c = new Named() | c.l.add("x"); Object o = c; ((Hold<?>) o).l.set(0, null); | c.l.get(0)
InDeclaredInto | static class Named extends Box<String> { Named(String s) { super(s); } } static <T> void into(Box<T> b, T t) { b.set(t); } | Named c = new Named("x") | Object o = c; into((Box<?>) o, null); | c.get()
InDeclaredPlain | static class Named extends Box<String> { Named(String s) { super(s); } } | Named c = new Named("x") | Box<?> o = c; o.set(null); | c.get()
InDeclaredConsumer | static class Eat implements Consumer<String> { String s = "x"; public void accept(String t) { s = t; } } | Eat c = new Eat() | Object o = c; ((Consumer<?>) o).accept(null); | c.s
InDeclaredInterfaceTwo | interface Holder<T> { void hold(T t); T held(); } interface Text extends Holder<String> { } static class Own implements Text { String s = "x"; public void hold(String t) { s = t; } public String held() { return s; } } | Own c = new Own() | Object o = c; ((Holder<?>) o).hold(null); | c.held()
InDeclaredRecord | interface Holder<T> { List<T> held(); } record Own(List<String> held) implements Holder<String> { } | Own c = new Own(new ArrayList<>(List.of("x"))) | Object o = c; ((Holder<?>) o).held().set(0, null); | c.held().get(0)
InDeclaredEnum | interface Holder<T> { void hold(T t); } enum Own implements Holder<String> { ONE; String s = "x"; public void hold(String t) { s = t; } } | Own c = Own.ONE | Object o = c; ((Holder<?>) o).hold(null); | c.s
InDeclaredAnonymous |  | Box<String> c = new Box<String>("x") { } | Object o = c; ((Box<?>) o).set(null); | c.get()
InDeclaredRow | static class Named extends Box<String[]> { Named(String[] s) { super(s); } } | Named c = new Named(new String[] {"x"}) | Object o = c; if (((Box<?>) o).get() instanceof Object[] b) { b[0] = null; } | c.get()[0]
InDeclaredAbove | static class Named extends Box<String> { Named(String s) { super(s); } } static class Lower extends Named { Lower(String s) { super(s); } } | Lower c = new Lower("x") | Named n = c; Object o = n; ((Box<?>) o).set(null); | c.get()
InDeclaredList | static class Named extends Box<String> { Named(String s) { super(s); } } | List<Named> c = new ArrayList<>(List.of(new Named("x"))) | Object o = c; for (Object e : (List<?>) o) { ((Box<?>) e).set(null); } | c.get(0).get()
InDeclaredT | static class Named<T> extends Box<List<T>> { Named(List<T> s) { super(s); } } | Named<String> c = new Named<>(new ArrayList<>(List.of("x"))) | Object o = c; if (((Box<?>) o).get() instanceof List<?> l) { l.set(0, null); } | c.get().get(0)
InDeclaredOwnT | static class Named<T> extends Box<T> { Named(T s) { super(s); } } | Named<String> c = new Named<>("x") | Object o = c; ((Box<?>) o).set(null); | c.get()
InDeclaredBound | static class Named extends Box<String> { Named(String s) { super(s); } } static <A extends Box<?>, B extends A> void cut(B b) { b.set(null); } | Named c = new Named("x") | cut(c); | c.get()
InDeclaredInner | static class Named extends Box<String> { Named(String s) { super(s); } } static class Any<T> { T v; Any(T v) { this.v = v; } class In { void cut() { if (v instanceof Box<?> b) { b.set(null); } } } } | Named c = new Named("x") | new Any<>(c).new In().cut(); | c.get()"#;

fn put_in_what_is_found_again(ways: &[Vec<&str>]) -> Program {
    a_file_for_each(ways.iter().map(|way| {
        let [name, more, made, put, read] = way[..] else {
            panic!("{way:?}")
        };
        let members = format!(
            "    {more}\n    static {made};\n    static void go() {{ {put} }}\n    static void read() {{ System.out.println({read}.length()); }}\n"
        );
        (name.to_string(), members)
    }))
}

/// Each ends in a `NullPointerException` on a JDK.
#[test]
fn a_null_put_in_what_came_out_of_an_object_is_in_it_by_its_own_type() {
    let ways = ways(FOUND_AGAIN);
    assert_each_reads_a_null(&put_in_what_is_found_again(&ways), &ways);
}

/// Each ends in a `NullPointerException` on a JDK.
#[test]
fn a_null_put_in_what_a_class_names_above_it_is_in_the_class() {
    let ways = ways(NAMED_ABOVE);
    assert_each_reads_a_null(&put_in_what_is_found_again(&ways), &ways);
}

/// A `new Box[] {c}` says nothing of what its boxes hold: where it is given
/// as a `B[]`, the bound of `B` does.
const GIVEN_RAW: &str = r#"InRaw | static <B extends Box<String>> void put(B[] b) { b[0].set(null); } | Box<String> c = new Box<>("x") | put(new Box[] {c}); | c.get()
InRawTwice | static <A extends Box<String>, B extends A> void put(B[] b) { b[0].set(null); } | Box<String> c = new Box<>("x") | put(new Box[] {c}); | c.get()
InRawGiven | static <T, B extends Box<T>> void put(B[] b, T t) { b[0].set(t); } | Box<String> c = new Box<>("x") | put(new Box[] {c}, null); | c.get()
InRawBelow | static class Low<T> extends Box<T> { Low(T v) { super(v); } } static <B extends Box<String>> void put(B[] b) { b[0].set(null); } | Low<String> c = new Low<>("x") | put(new Low[] {c}); | c.get()
InRawVarargs | static <B extends Box<String>> void put(B... b) { b[0].set(null); } | Box<String> c = new Box<>("x") | put(new Box[] {c}); | c.get()
InRawListed | static <B extends Box<String>> void put(List<B[]> b) { b.get(0)[0].set(null); } | Box<String> c = new Box<>("x") | put(List.of(new Box[] {c}, new Box[] {c})); | c.get()"#;

/// Each ends in a `NullPointerException` on a JDK. Where the method only reads,
/// there is no null.
#[test]
fn a_null_put_in_by_the_bound_of_a_type_parameter_is_in_what_a_raw_array_holds() {
    let given = ways(GIVEN_RAW);
    assert_each_reads_a_null(&put_in_what_is_found_again(&given), &given);
    let none = ways(
        "InRawRead | static <B extends Box<String>> int size(B[] b) { return b[0].v.length(); } | Box<String> c = new Box<>(\"x\") | size(new Box[] {c}); | c.get()",
    );
    let program = put_in_what_is_found_again(&none);
    let read = function(&program, "InRawRead", "read()");
    assert_eq!(facts(&read).traps, [""; 0]);
    assert_eq!(
        shown(&field(&program, "InRawRead", "c").ty),
        "InRawRead.Box<String>"
    );
}

/// The array that a function gives to `toArray` is the one that is filled:
/// each ends in a `NullPointerException` on a JDK.
const MADE_FOR: &str = r#"InMade | static String none(int i) { return null; } | String[] c = {"x", "y"} | List.of(1, 2).stream().map(i -> none(i)).toArray(n -> c); | c[1]
InMadeBlock | static String none(int i) { return null; } static String[] same(String[] all) { return all; } | String[] c = {"x", "y"} | List.of(1, 2).stream().map(i -> none(i)).toArray(n -> { return same(c); }); | c[1]
InMadeBefore | static String none(int i) { return null; } | String[] c = {"x", "y"} | IntFunction<String[]> f = n -> c; List.of(1, 2).stream().map(i -> none(i)).toArray(f); | c[1]
InMadeByClass | static String none(int i) { return null; } static class Give implements IntFunction<String[]> { String[] all = {"x", "y"}; public String[] apply(int n) { return all; } } | Give c = new Give() | List.of(1, 2).stream().map(i -> none(i)).toArray(c); | c.all[1]
InMadeList |  | String[] c = {"x", "y", "z"} | List.of("a").toArray(n -> c); | c[1]
InMadeLonger |  | List<String[]> c = new ArrayList<>() | c.add(Stream.of("a", "b").filter(s -> s.length() > 0).toArray(n -> new String[n + 1])); | c.get(0)[2]"#;

#[test]
fn a_null_put_in_the_array_that_a_function_gives_is_in_it() {
    let made = ways(MADE_FOR);
    assert_each_reads_a_null(&put_in_what_is_found_again(&made), &made);
    // These make one that is as long as what goes in, and nothing else has it.
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.*;
import java.util.stream.*;

public class Main {
    static String[] reference() { return Stream.of("a").toArray(String[]::new); }
    static String[] lambda() { return Stream.of("a").toArray(n -> new String[n]); }
    static String[] list() { return List.of("a").toArray(String[]::new); }
    static String[] longer() { return List.of("a").toArray(n -> new String[n + 1]); }
    public static void main(String[] args) { }
}
"#,
    )]);
    let result = |name: &str| header(&function(&program, "Main", name));
    assert_eq!(result("reference()"), "() -> String[]");
    assert_eq!(result("lambda()"), "() -> String[]");
    assert_eq!(result("list()"), "() -> String[]");
    assert_eq!(result("longer()"), "() -> String?[]");
}

/// An array that many methods get and many fill gives each value to each name
/// once; where no two types are the same, that has an end.
#[test]
fn what_goes_in_a_shared_array_is_read_in_proportion() {
    let text = |fills: usize, types: usize| {
        let all = |n: usize, line: &dyn Fn(usize) -> String| (0..n).map(line).collect::<String>();
        format!(
            "public class Main {{\n{}    static void put(Object[] all) {{\n{}    }}\n{}    public static void main(String[] args) {{ }}\n}}\n",
            all(types, &|i| format!("    static class B{i}<T> {{ }}\n")),
            all(fills, &|i| format!(
                "        all[0] = new B{}<String>();\n",
                i % types
            )),
            all(fills, &|i| format!(
                "    static void f{i}(B{}<String>[] a) {{ put(a); }}\n",
                i % types
            )),
        )
    };
    let program = assert_in_proportion(500, |n| text(n, 1));
    assert_eq!(unsupported(&program), []);

    let program = read_files(&[("Main.java", &text(1100, 1100))]);
    let why = "too many values in containers that have several types";
    assert_eq!(unsupported(&program), [(0, why)]);
}

/// So many values for so many names that their product is more than an `int`
/// holds: what is left out is said also then.
#[test]
fn a_shared_array_with_far_too_many_values_is_listed_too() {
    let (kinds, all) = (216, 46_400);
    let mut text = String::from(
        "public class Main {\n    static class P<A, B> { }\n    static class Q<T> { }\n",
    );
    for i in 0..kinds {
        writeln!(text, "    static class B{i} {{ }}").unwrap();
    }
    // A method has no more than 64 KB.
    for part in 0..all / 1000 + 1 {
        writeln!(text, "    static void put{part}(Object[] all) {{").unwrap();
        for i in (part * 1000..all).take(1000) {
            writeln!(
                text,
                "        all[0] = new P<B{}, B{}>();",
                i / kinds,
                i % kinds
            )
            .unwrap();
        }
        writeln!(text, "    }}").unwrap();
    }
    text.push_str("    static void put(Object[] all) {\n");
    for part in 0..all / 1000 + 1 {
        writeln!(text, "        put{part}(all);").unwrap();
    }
    text.push_str("    }\n");
    for i in 0..all {
        writeln!(text, "    static void f{i}(Q<String>[] a) {{ put(a); }}").unwrap();
    }
    text.push_str("    public static void main(String[] args) { }\n}\n");
    let program = read_files(&[("Main.java", &text)]);
    let why = "too many values in containers that have several types";
    assert_eq!(unsupported(&program), [(0, why)]);
}

/// So is one with fewer values whose types have many arguments: each of those
/// goes to each name too.
#[test]
fn a_shared_array_with_values_of_large_types_is_listed_too() {
    let mut text = String::from(
        "public class Main {\n    static class P<A, B> { }\n    static void put(Object[] all) { }\n",
    );
    for i in 0..450 {
        let ty = (0..5).fold(format!("B{i}"), |ty, _| format!("P<{ty}, {ty}>"));
        writeln!(
            text,
            "    static class B{i} {{ }}\n    static void f{i}({ty}[] a, {ty} v) {{ a[0] = v; put(a); }}"
        )
        .unwrap();
    }
    text.push_str("    public static void main(String[] args) { }\n}\n");
    let program = read_files(&[("Main.java", &text)]);
    let why = "too many values in containers that have several types";
    assert_eq!(unsupported(&program), [(0, why)]);
}

/// Its own text is not made of what it holds, and nothing comes out of a
/// `Comparable<Person>`: a printer of any value is no stop for them.
#[test]
fn a_class_with_its_own_text_or_order_is_no_stop() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Map;

public class Main {
    static class Item { }
    static class Box<T> { T v; Box(T v) { this.v = v; } }
    static class Low extends Box<Item> {
        Low() { super(new Item()); }
        @Override public String toString() { return "low"; }
    }
    static class Person implements Comparable<Person> {
        final String name;
        Person(String name) { this.name = name; }
        @Override public int compareTo(Person o) { return name.compareTo(o.name); }
    }
    enum By implements Comparator<Person> {
        NAME;
        @Override public int compare(Person a, Person b) { return b.compareTo(a); }
    }

    static void show(Object o) {
        if (o instanceof List<?> l) {
            for (Object e : l) { System.out.println(e); }
        } else if (o instanceof Map<?, ?> m) {
            System.out.println(m.get("k"));
        } else if (o instanceof Person p) {
            System.out.println(p.name);
        }
    }

    public static void main(String[] args) {
        List<Low> all = List.of(new Low());
        System.out.println(all);
        System.out.println(all.get(0));
        Object list = all;
        System.out.println(list);
        Object low = new Low();
        System.out.println(low);
        List<Person> people = new ArrayList<>(List.of(new Person("b"), new Person("a")));
        Collections.sort(people);
        show(people.get(0));
        people.sort(By.NAME);
        show(people.get(0));
        show(By.NAME);
        show(List.of("x", 1));
        show(Map.of("k", 2));
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
}

/// A pattern of a record says what the record holds, also where the value was
/// given as a type above it.
#[test]
fn a_record_pattern_hands_on_what_the_record_holds() {
    let old = read_files(&[("A.java", MAIN)]);
    if jdk(&old) < 21 {
        return;
    }
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.HashSet;
import java.util.List;
import java.util.Set;

public class Main {
    enum Color { RED, GREEN }
    static class Item { }
    static class Sure { @Override public String toString() { return "sure"; } }
    sealed interface Opt<T> permits Full, Some, Named { }
    record Full<T>(T v) implements Opt<T> { }
    record Some<T>(T v) implements Opt<T> { }
    record Named<N, T>(N n, T v) implements Opt<T> { }

    static String kept(Opt<String> o) { return o instanceof Some<String>(String s) ? s : "x"; }

    public static void main(String[] args) {
        Opt<Set<Color>> p = new Full<>(new HashSet<>(List.of(Color.RED, Color.GREEN)));
        if (p instanceof Full<Set<Color>>(Set<Color> s)) { for (Color c : s) { System.out.println(c); } }
        Opt<Item> q = new Some<>(new Item());
        System.out.println(switch (q) { case Full<Item>(var v) -> v; case Some<Item>(var v) -> v; case Named<?, Item>(var n, var v) -> v; });
        Object o = new Some<>(new Some<>(new Item()));
        if (o instanceof Some<?>(Some<?>(var v))) { System.out.println(v); }
        Opt<Integer> h = new Named<>(new Item(), 1);
        if (h instanceof Named<?, Integer>(var n, var v)) { System.out.println(v); System.out.println(n); }
        Opt<Sure> r = new Some<>(new Sure());
        if (r instanceof Some<Sure>(Sure s)) { System.out.println(s); }
        System.out.println(kept(new Some<>(args.length > 0 ? null : "a")));
    }
}
"#,
    )]);
    let item = "text that differs from run to run (toString of Main.Item)";
    assert_eq!(
        unsupported(&program),
        [
            (
                18,
                "order that differs from run to run (HashSet by the enum Main.Color)"
            ),
            (20, item),
            (22, item),
            (24, item),
        ]
    );
    let kept = function(&program, "Main", "kept(Main.Opt)");
    assert_eq!(header(&kept), "(Main.Opt<String?>) -> String?");
}

/// The type parameters of a class whose bounds name them again, and its type
/// with a `?` for each: that `?` has a bound without an end.
const BOUNDED_BY_ITSELF: &str = "One | T extends Comparable<T> | X<?>
Above | T extends Comparable<? super T> | X<?>
Both | T extends Comparable<T>, U extends Comparable<U> | X<?, ?>
First | T extends Comparable<T>, U | X<?, ?>
Last | U, T extends Comparable<T> | X<?, ?>
Crossed | T extends Comparable<U>, U extends Comparable<T> | X<?, ?>
Several | T extends Object & Comparable<T> | X<?>
Itself | T extends X<T> | X<?>
Constant | T extends Enum<T> | X<?>";

/// The ways an `equals` gets at the other object.
const COMPARED: &str = "Class | if (o == null || getClass() != o.getClass()) { return false; } $X x = ($X) o; return v.equals(x.v);
Instance | if (!(o instanceof X)) { return false; } $X x = ($X) o; return v.equals(x.v);
Field | return o instanceof X && (($X) o).v.equals(v);
Pattern | return o instanceof $X x && v.equals(x.v);";

/// Other places that give such a `?` another name.
const NAMED_AGAIN: &str = r#"Record | record X<T extends Comparable<T>>(T v, T w) { @Override public boolean equals(Object o) { return o instanceof X && ((X<?>) o).v().equals(v) && ((X<?>) o).w.equals(w); } @Override public int hashCode() { return 1; } } | new X<>("a", "b").equals(new X<>("a", "b"))
Low | static class X<T extends Comparable<T>, U> { T v; U w; X(T v, U w) { this.v = v; this.w = w; } } static class Low extends X<String, String> { Low() { super("a", "b"); } } static boolean is(Object o) { X<?, ?> x = (X<?, ?>) o; return x.v.equals("a") && x.w.equals("b"); } | is(new Low())
LowPlain | static class X<T, U> { T v; U w; X(T v, U w) { this.v = v; this.w = w; } } static class Low extends X<String, String> { Low() { super("a", "b"); } } static boolean is(Object o) { X<?, ?> x = (X<?, ?>) o; return x.v.equals("a") && x.w.equals("b"); } | is(new Low())
Own | static class X<T extends Comparable<T>> { T v; X(T v) { this.v = v; } } static class Low implements Comparable<Low> { public int compareTo(Low o) { return 0; } } static boolean is(Object o) { return ((X<?>) o).v.equals("a"); } | is(new X<>(new Low()))
Row | static class X<T extends Comparable<T>> { T v; } static int count(Object[] all) { return all.length; } | count(new X<?>[] {new X<String>()}) == 1
RowPut | static class X<T extends Comparable<T>> { T v; } static X<?> made() { return new X<String>(); } static int count(Object[] all) { return all.length; } | count(new X<?>[] {made()}) == 1
RowCast | static class X<T extends Comparable<T>> { T v; } static int count(Object o) { X<?>[] all = (X<?>[]) o; Object[] same = all; return same.length; } | count(new X<?>[1]) == 1
Inner | static class X<T extends Comparable<T>> { class In { T v; } } static boolean is(Object o) { X<?>.In x = (X<?>.In) o; return x.v == null; } | is(new X<String>().new In())
Each | static class X<T extends Comparable<T>> { T v; } static int count(List<X<?>> all) { int n = 0; for (Object o : all) { n += ((X<?>) o).v.hashCode(); } return n; } | count(List.of()) == 0"#;

/// A class whose type parameter has a bound that names it is read where its
/// `equals` takes the other object by wildcards, and to read what came out of
/// an `Object` puts no null in it.
#[test]
fn a_type_whose_bound_names_it_again_is_known_by_its_wildcards() {
    let mut classes = Vec::new();
    for bounded in ways(BOUNDED_BY_ITSELF) {
        for way in ways(COMPARED) {
            let params = bounded[1];
            let equals = way[1].replace("$X", bounded[2]);
            classes.push((
                format!("{}By{}", bounded[0], way[0]),
                format!("    static class X<{params}> {{ T v; @Override public boolean equals(Object o) {{ {equals} }} @Override public int hashCode() {{ return 1; }} }}\n"),
            ));
        }
    }
    let equal = classes.len();
    for way in ways(NAMED_AGAIN) {
        let [name, more, read] = way[..] else {
            panic!("{way:?}")
        };
        classes.push((
            format!("In{name}"),
            format!("    {more}\n    static boolean read() {{ return {read}; }}\n"),
        ));
    }
    let program = a_file_for_each(classes.iter().cloned());
    assert_eq!(unsupported(&program), []);
    for (name, _) in &classes[..equal] {
        let equals = function(&program, &format!("{name}.X"), "equals(java.lang.Object)");
        assert_eq!(header(&equals), "(java.lang.Object?) -> boolean", "{name}");
        assert_eq!(
            facts(&equals).traps,
            ["java.lang.NullPointerException"],
            "{name}"
        );
    }
    assert_eq!(above(&program, "InLow.Low"), ["InLow.X<String, String>"]);
    assert_eq!(
        above(&program, "InLowPlain.Low"),
        ["InLowPlain.X<String, String>"]
    );
    assert_eq!(
        above(&program, "InOwn.Low"),
        ["java.lang.Comparable<InOwn.Low>"]
    );
}

/// Where a null does go in by such a wildcard, the class has it. Each ends in
/// a `NullPointerException` on a JDK.
#[test]
fn a_null_put_in_by_a_type_whose_bound_names_it_again_is_there() {
    let ways = ways(
        r#"InBounded | static class X<T extends Comparable<T>> { T v; X(T v) { this.v = v; } } static class Low extends X<String> { Low() { super("a"); } } static <T extends Comparable<T>> void cut(X<T> x) { x.v = null; } | Low c = new Low() | Object o = c; cut((X<?>) o); | c.v
InBoundedAbove | static class X<T extends Comparable<? super T>> { T v; X(T v) { this.v = v; } } static class Low extends X<String> { Low() { super("a"); } } static <T extends Comparable<? super T>> void cut(X<T> x) { x.v = null; } | Low c = new Low() | Object o = c; cut((X<?>) o); | c.v
InBoundedSecond | static class X<T extends Comparable<T>, U> { T v; U w; X(T v, U w) { this.v = v; this.w = w; } } static class Low extends X<String, String> { Low() { super("a", "b"); } } static <T extends Comparable<T>, U> void cut(X<T, U> x) { x.w = null; } | Low c = new Low() | Object o = c; cut((X<?, ?>) o); | c.w
InBoundedUse | static class X<T extends Comparable<T>> { T v; X(T v) { this.v = v; } } static <T extends Comparable<T>> void cut(X<T> x) { x.v = null; } | X<String> c = new X<>("a") | Object o = c; cut((X<?>) o); | c.v
InBoundedRow | static class X<T extends Comparable<T>> { T v; X(T v) { this.v = v; } @Override public String toString() { return "x"; } } static void cut(Object[] all) { all[0] = null; } | X<?>[] c = {new X<>("a")} | cut(c); | c[0].toString()"#,
    );
    assert_each_reads_a_null(&put_in_what_is_found_again(&ways), &ways);
    // What a method gets that is called by the bound is in its class.
    let members = r#"    static class Low implements Comparable<Low> { final String s = "a"; public int compareTo(Low o) { return s.compareTo(o.s); } }
    static class X<T extends Comparable<T>> { T v; X(T v) { this.v = v; } int with(T o) { return v.compareTo(o); } }
    static <T extends Comparable<T>> int none(X<T> x) { return x.with(null); }
    static int cut(Object o) { return none((X<?>) o); }
    static int read() { return cut(new X<>(new Low())); }
"#;
    let program = a_file_for_each([("Order".to_string(), members.to_string())].into_iter());
    assert_eq!(unsupported(&program), []);
    let compared = function(&program, "Order.Low", "compareTo(Order.Low)");
    assert_eq!(header(&compared), "(Order.Low?) -> i32");
    assert_eq!(facts(&compared).traps, ["java.lang.NullPointerException"]);
}

/// `Node<?, ?>` names the types of its two parameters by each other without an
/// end. What is read there far out is still what the object holds.
#[test]
fn what_types_that_name_each_other_hold_is_followed_through_their_wildcards() {
    let own = "@Override public String toString() { return \"own\"; }";
    let top = format!(
        "static class Top<N extends Top<N, T>, T> {{ N next; N[] all; T held; }} static class Low extends Top<Low, $X> {{ {own} }} static final Low c = new Low(); static {{ c.next = c; c.all = new Low[] {{c}}; c.held = $V; }}"
    );
    let two = format!(
        "static class Node<N extends Node<N, E, T>, E extends Edge<N, E, T>, T> {{ N next; E edge; T held; }} static class Edge<N extends Node<N, E, T>, E extends Edge<N, E, T>, T> {{ N from; }} static class City extends Node<City, Road, $X> {{ {own} }} static class Road extends Edge<City, Road, $X> {{ {own} }} static final City c = new City(); static {{ c.next = c; c.edge = new Road(); c.edge.from = c; c.held = $V; }}"
    );
    let ways = [
        (
            "Field",
            &top,
            "Object o = c; Top<?, ?> n = (Top<?, ?>) o; System.out.println(n.next.next.held);",
        ),
        (
            "Element",
            &top,
            "Object o = c; Top<?, ?> n = (Top<?, ?>) o; System.out.println(n.all[0].all[0].held);",
        ),
        (
            "Given",
            &top,
            "new Object() { void show(Top<?, ?> n) { System.out.println(n.next.next.next.held); } }.show(c);",
        ),
        (
            "Crossed",
            &two,
            "Object o = c; System.out.println(((Node<?, ?, ?>) o).next.edge.from.next.held);",
        ),
        (
            "CrossedFar",
            &two,
            "Object o = c; Node<?, ?, ?> n = (Node<?, ?, ?>) o; System.out.println(n.edge.from.edge.from.next.edge.from.held);",
        ),
    ];
    assert_only_what_differs_is_listed(&ways.map(|(n, c, s)| (n, c.as_str(), s)));

    let classes = "static class Node<N extends Node<N, E>, E extends Edge<N, E>> { N next; E edge; List<N> all = new ArrayList<>(); } static class Edge<N extends Node<N, E>, E extends Edge<N, E>> { N from; } static class City extends Node<City, Road> { String name() { return \"c\"; } } static class Road extends Edge<City, Road> { } static City made() { City c = new City(); c.next = c; c.edge = new Road(); c.edge.from = c; return c; }";
    let clear = "static <N extends Node<N, E>, E extends Edge<N, E>> void clear(Node<N, E> n) { n.next.edge.from.all.add(null); }";
    let more = format!("{classes} {clear}");
    let program = put_in_what_is_found_again(&[vec![
        "InCrossed",
        &more,
        "City c = made()",
        "Object o = c; clear((Node<?, ?>) o);",
        "c.all.get(0).name()",
    ]]);
    let read = function(&program, "InCrossed", "read()");
    assert_eq!(
        facts(&read).traps,
        [
            "java.lang.IndexOutOfBoundsException",
            "java.lang.NullPointerException"
        ]
    );
}

/// Each parameter more once took as many times the memory for every level that
/// the bounds were followed: one such cast was too much.
#[test]
fn types_that_name_each_other_are_read_in_little_memory() {
    let mut text = String::new();
    for name in ["G", "H", "I"] {
        writeln!(
            text,
            "class {name}<N extends G<N, E, X>, E extends H<N, E, X>, X extends I<N, E, X>> {{ N n; E e; X x; }}"
        )
        .unwrap();
    }
    text.push_str("public class Main {\n");
    for i in 0..100 {
        writeln!(
            text,
            "    static Object f{i}(Object o) {{ G<?, ?, ?> g = (G<?, ?, ?>) o; return g.n.e.x; }}"
        )
        .unwrap();
    }
    text.push_str("    public static void main(String[] args) { }\n}\n");
    let program = read_files(&[("Main.java", &text)]);
    assert_eq!(unsupported(&program), []);
    let last = function(&program, "Main", "f99(java.lang.Object)");
    assert_eq!(header(&last), "(java.lang.Object) -> java.lang.Object?");
}

/// The parameter of a lambda that is given what a `Bag<?>` holds has the type
/// behind the `?`. Where its bound names it again there is a `?`.
#[test]
fn a_type_whose_bound_names_it_again_has_an_end_where_it_is_written() {
    let ways = ways(
        "Any | T | java.lang.Object
Bound | T extends List<String> | java.util.List<String>
One | T extends Comparable<T> | java.lang.Comparable<?>
Above | T extends Comparable<? super T> | java.lang.Comparable<?>
Below | T extends List<? extends T> | java.util.List<?>
Within | T extends Comparable<List<T>> | java.lang.Comparable<java.util.List<?>>
Crossed | T extends Comparable<U>, U extends List<T> | java.lang.Comparable<java.util.List<?>>
Chained | T extends Comparable<U>, U extends T | java.lang.Comparable<?>",
    );
    let program = a_file_for_each(ways.iter().map(|way| {
        let params = way[1];
        let any = if params.contains(", ") { "?, ?" } else { "?" };
        let members = format!(
            "    static class Bag<{params}> {{ final List<T> all = new ArrayList<>(); }}\n    static void each(Bag<{any}> bag) {{ bag.all.forEach(x -> {{ Runnable r = new Runnable() {{ public void run() {{ System.out.println(x == null); }} }}; r.run(); }}); }}\n"
        );
        (way[0].to_string(), members)
    }));
    for way in ways {
        let taken = &jvm(&program, &format!("{}.1", way[0])).captures;
        assert_eq!(taken.len(), 1, "{}", way[0]);
        assert_eq!(shown(&taken[0].ty), way[2], "{}", way[0]);
    }
}

/// `(Box<?>) o` asks for nothing the JVM does not look at; javac warns of the
/// others.
#[test]
fn a_cast_to_a_type_with_only_wildcards_is_checked() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayList;
import java.util.List;
import java.util.Map;

public class Main {
    static class Box<T> {
        T v;
        class In { }
        @Override public boolean equals(Object o) {
            if (!(o instanceof Box)) { return false; }
            Box<?> other = (Box<?>) o;
            return v == null ? other.v == null : v.equals(other.v);
        }
        @Override public int hashCode() { return 1; }
    }
    static int sure(Object o, List<String> l) {
        Map<?, ?>[] all = (Map<?, ?>[]) o;
        ArrayList<String> same = (ArrayList<String>) l;
        Box<?>.In in = (Box<?>.In) o;
        return ((List<?>) (o)).size() + all.length + same.size() + (in == null ? 1 : 0);
    }
    static void not(Object o) {
        Box<String> a = (Box<String>) o;
        Box<? extends Number> b = (Box<? extends Number>) o;
        Map<String, ?> c = (Map<String, ?>) o;
        Box<String>.In d = (Box<String>.In) o;
    }
    public static void main(String[] args) { }
}
"#,
    )]);
    assert_eq!(
        unsupported(&program),
        [
            (
                23,
                "cast that Java does not check (Main.Box<java.lang.String>)"
            ),
            (
                24,
                "cast that Java does not check (Main.Box<? extends java.lang.Number>)"
            ),
            (
                25,
                "cast that Java does not check (java.util.Map<java.lang.String,?>)"
            ),
            (
                26,
                "cast that Java does not check (Main.Box<java.lang.String>.In)"
            ),
        ]
    );
}

/// `(Opens & Serializable) FileWriter::new`: no one interface says what the
/// reference is called with, so it may add to the file.
#[test]
fn a_write_by_a_reference_cast_to_several_types_is_listed() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.io.FileWriter;
import java.io.IOException;
import java.io.Serializable;

public class Main {
    interface Opens { FileWriter open(String name, boolean more) throws IOException; }

    public static void main(String[] args) throws IOException {
        Opens opens = (Opens & Serializable) FileWriter::new;
        opens.open("a", args.length > 0).close();
    }
}
"#,
    )]);
    let listed = unsupported(&program);
    assert!(listed.contains(&(9, "cast to several types")), "{listed:?}");
    let main = function(&program, "Main", "main(java.lang.String[])");
    let options: Vec<_> = main.file_modes.into_iter().map(|m| m.options).collect();
    assert_eq!(options, [Some("FileWriter::new".to_string())]);
}

/// The value before a `::` is made where the reference is, and a null fails
/// there: `make()::size` runs `make`, and no `static_plain` may hide it.
#[test]
fn a_method_reference_makes_the_value_before_it() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.IntFunction;
import java.util.function.IntSupplier;
import java.util.function.Supplier;

public class Main {
    static List<String> make() { System.out.println("made"); return List.of("a"); }
    static class Item { int n() { return 1; } }

    static class Runs { static final IntSupplier SIZE = make()::size; }
    static class Within { static final IntSupplier SIZE = List.of(make())::size; }
    static class Other { static final IntSupplier SIZE = Runs.SIZE::getAsInt; }
    static class Null { static final String S = null; static final IntSupplier SIZE = S::length; }
    static class Unset { static final IntSupplier SIZE = System.getenv("UNSET")::length; }
    static class Early {
        static final Consumer<String> ADD = Early.ALL::add;
        static final List<String> ALL = new ArrayList<>();
    }
    static class Given {
        static final Given ONE = new Given(null);
        final IntSupplier size;
        Given(String s) { size = s::length; }
    }

    static class Out { static final Consumer<String> OUT = System.out::println; }
    static class Typed {
        static final Function<String, Integer> SIZE = String::length;
        static final Supplier<List<String>> NEW = ArrayList::new;
        static final IntFunction<int[]> NUMBERS = int[]::new;
        static final Function<List<String>, Integer> ALL = List<String>::size;
    }
    static class Text {
        static final String S = "ab";
        static final IntSupplier ONE = "abc"::length;
        static final IntSupplier TWO = S::length;
    }
    static class Own {
        static final List<String> ALL = new ArrayList<>();
        static final Consumer<String> ADD = ALL::add;
    }
    static class Made { static final IntSupplier N = (new Item())::n; }
    static class Listed { static final IntSupplier SIZE = List.of(1, 2)::size; }
    static class Self {
        static final Self ONE = new Self();
        final IntSupplier n = this::n;
        int n() { return 1; }
    }

    public static void main(String[] args) { }
}
"#,
    )]);
    let plain = |name: &&&str| jvm(&program, &format!("Main.{name}")).static_plain;
    let not = ["Runs", "Within", "Other", "Null", "Unset", "Early", "Given"];
    assert_eq!(not.iter().filter(plain).collect::<Vec<_>>(), [&""; 0]);
    let all = ["Out", "Typed", "Text", "Own", "Made", "Listed", "Self"];
    assert_eq!(all.iter().filter(plain).count(), all.len());
}

#[test]
fn a_static_field_read_before_its_step_is_not_set_yet() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayList;
import java.util.List;
import java.util.function.Supplier;

public class Main {
    static final Main ONE = new Main();
    static final String WORD = "w".trim();
    static final String CONSTANT = "c";
    static final int COUNT = "ab".length();
    static final String LAST = "l".trim();
    final String copied = WORD;
    final int count = COUNT;
    final String constant = CONSTANT;

    static class Forward {
        static final String FIRST = give();
        static final String SECOND = "s".trim();
        static final String THIRD = give();
        static String give() { return SECOND; }
    }

    static class Ordered {
        static final String FIRST = "f".trim();
        static final String SECOND = FIRST + "s";
        static final List<String> ALL = new ArrayList<>();
        static { ALL.add(both()); }
        static final Supplier<String> LATER = () -> Ordered.AFTER;
        static final String AFTER = "a".trim();
        static String both() { return FIRST + SECOND; }
    }

    static class Itself {
        static final String COPY = Itself.LATER;
        static final String LATER = "l".trim();
    }

    static class Runs {
        static final Supplier<String> READ = () -> Runs.AFTER;
        static final String NOW = READ.get();
        static final String AFTER = "a".trim();
    }

    enum Kind {
        A, B;
        static final List<String> NAMES = new ArrayList<>();
        final boolean known;
        Kind() { known = names() != null; }
        static List<String> names() { return NAMES; }
    }

    static class Blocks {
        static final String BEFORE;
        static final String NAME;
        static {
            say();
            NAME = "n".trim();
            BEFORE = "b".trim();
        }
        static final String SAID = NAME + BEFORE;
        static void say() { System.out.println(NAME); }
    }

    static class Set {
        static final List<String> ALL;
        static {
            ALL = new ArrayList<>();
            fill();
        }
        static void fill() { ALL.add("x"); }
    }

    static class Up {
        static final String SEEN = Down.NAME;
        static final String NAME = "u".trim();
    }

    static class Down extends Up {
        static final String NAME = "d".trim() + SEEN;
    }

    static class Here {
        static final String NAME = There.NAME + "h";
        static final String OTHER = "o".trim();
    }

    static class There {
        static final String NAME = Here.OTHER + "t";
    }

    static class Quiet {
        static final Quiet ONE = new Quiet("q");
        static final List<String> AFTER = List.of("a");
        final String name;
        Quiet(String name) { this.name = name; }
    }

    interface Limits {
        String LOW = low();
        String HIGH = "h".trim();
        static String low() { return HIGH; }
    }

    public static void main(String[] args) {
        System.out.println(ONE.copied + ONE.count + WORD + LAST);
        System.out.println(Forward.FIRST + Ordered.both() + Itself.COPY + Runs.NOW + Kind.A.known);
        System.out.println(Blocks.SAID + Set.ALL + new Down() + Here.NAME + Quiet.ONE.name + Limits.LOW);
    }
}
"#,
    )]);
    let of = |class: &str| held(&program, class);
    assert_eq!(
        of("Main"),
        [
            "ONE: Main",
            "WORD: String?",
            "CONSTANT: String",
            "COUNT: i32",
            "LAST: String",
            "copied: String?",
            "count: i32",
            "constant: String",
        ]
    );
    assert_eq!(
        of("Main.Forward"),
        ["FIRST: String?", "SECOND: String?", "THIRD: String?"]
    );
    // What runs only later reads it when it is there.
    assert_eq!(
        of("Main.Ordered"),
        [
            "FIRST: String",
            "SECOND: String",
            "ALL: java.util.List<String>",
            "LATER: java.util.function.Supplier<String>",
            "AFTER: String",
        ]
    );
    assert_eq!(of("Main.Itself"), ["COPY: String?", "LATER: String?"]);
    assert_eq!(of("Main.Runs")[1..], ["NOW: String?", "AFTER: String?"]);
    assert_eq!(
        of("Main.Kind"),
        ["NAMES: java.util.List<String>?", "known: boolean"]
    );
    assert_eq!(
        of("Main.Blocks"),
        ["BEFORE: String", "NAME: String?", "SAID: String"]
    );
    assert_eq!(of("Main.Set"), ["ALL: java.util.List<String>"]);
    // The class above starts first, and asks for what is not there.
    assert_eq!(of("Main.Up"), ["SEEN: String?", "NAME: String"]);
    assert_eq!(of("Main.Down"), ["NAME: String?"]);
    // Whichever of the two is used first starts the other in the middle.
    assert_eq!(of("Main.Here"), ["NAME: String", "OTHER: String?"]);
    assert_eq!(of("Main.There"), ["NAME: String?"]);
    assert_eq!(
        of("Main.Quiet"),
        [
            "ONE: Main.Quiet",
            "AFTER: java.util.List<String>",
            "name: String"
        ]
    );
    assert_eq!(of("Main.Limits"), ["LOW: String?", "HIGH: String?"]);

    // Read when it is 0 or null, and later with its value: it changes.
    let changing = |class: &str| -> Vec<&str> {
        let all = fields(&program, class).iter().filter(|f| f.mutated);
        all.map(|f| f.name.as_str()).collect()
    };
    assert_eq!(changing("Main"), ["WORD", "COUNT"]);
    assert_eq!(changing("Main.Forward"), ["SECOND"]);
    assert_eq!(changing("Main.Ordered"), [""; 0]);
    // It matters when the steps of the first run, not those of the second.
    assert!(!jvm(&program, "Main").static_plain);
    assert!(jvm(&program, "Main.Quiet").static_plain);
}

/// A method of a superclass takes the place of a default method also where only
/// the erased types of the parameters are the same: `javac` does not say so,
/// and the JVM calls it.
#[test]
fn a_method_of_a_superclass_that_only_runs_for_an_interface_is_listed() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    interface Greeter<T> { default String greet(T t) { return "greeter " + t; } }
    static class Base { public String greet(Object o) { return "base " + o; } }
    static class Hello extends Base implements Greeter<String> { }

    interface Plain { default String hi(String s) { return "plain " + s; } }
    static class Named { public String hi(String s) { return "named " + s; } }
    static class Hi extends Named implements Plain { }
    static class Own extends Base implements Greeter<Object> { }

    interface Area { double area(); }
    static abstract class Shape { public abstract double area(); }
    static abstract class Flat extends Shape implements Area { }
    static class Square extends Flat { public double area() { return 4; } }
    static class Low extends Square implements Area { }

    interface Held<T> { T get(); void set(T t); default T both(T t) { return t; } }
    interface More<T> extends Held<T> { void set(T t); }
    static class Box<T> {
        T held;
        public T get() { return held; }
        public void set(T t) { held = t; }
        public T both(T t) { return held; }
    }
    static class Text extends Box<String> implements More<String> { }
    static abstract class Any<T> extends Box<T> implements More<T> { }
    static class Num extends Any<Integer> implements Held<Integer> { }

    public static void main(String[] args) {
        Greeter<String> greeter = new Hello();
        System.out.println(greeter.greet("x"));
        Plain plain = new Hi();
        System.out.println(plain.hi("y"));
        Greeter<Object> own = new Own();
        System.out.println(own.greet(1));
        Area area = new Low();
        Held<Integer> num = new Num();
        num.set(3);
        System.out.println(area.area() + " " + new Text().get() + " " + num.both(1));
    }
}
"#,
    )]);
    let why = "a method of a superclass that takes the place of one of an interface only when it runs (Main.Base.greet(java.lang.Object) for Main.Greeter.greet(java.lang.Object))";
    assert_eq!(unsupported(&program), [(4, why)]);
}

/// A class has a method also by the erased type of each that it overrides: the
/// JVM calls that one for a default method of the same erased type.
#[test]
fn a_bridge_of_a_superclass_that_only_runs_for_an_interface_is_listed() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    interface Greeter<T> { default String greet(T t) { return "greeter " + t; } }
    interface Fn<T> { String greet(T t); }

    static class Base implements Fn<CharSequence> { public String greet(CharSequence s) { return "base " + s; } }
    static class Hello extends Base implements Greeter<String> { }
    static class Mid extends Base { }
    static class Two extends Mid implements Greeter<String> { }
    static abstract class Up<T> { public abstract String greet(T t); }
    static class Low extends Up<Integer> { public String greet(Integer i) { return "low " + i; } }
    static class Three extends Low implements Greeter<String> { }
    static class Plain { public String greet(CharSequence s) { return "plain " + s; } }
    static class Between extends Plain implements Fn<CharSequence> { }
    static class Five extends Between implements Greeter<String> { }

    static class Same extends Base implements Greeter<CharSequence> { }
    static class Apart extends Plain implements Greeter<String> { }
    static class Item implements Comparable<Item> { public int compareTo(Item o) { return 0; } }
    static class Sub extends Item implements Greeter<String> { }
    interface Source<T> { T get(); }
    interface Always<T> { default Object get() { return "always"; } }
    static class Gives implements Source<String> { public String get() { return "gives"; } }
    static class Six extends Gives implements Always<String> { }

    public static void main(String[] args) { }
}
"#,
    )]);
    let why = |taken: &str| {
        format!(
            "a method of a superclass that takes the place of one of an interface only when it runs (Main.{taken} for Main.Greeter.greet(java.lang.Object))"
        )
    };
    let all = [
        (6, why("Base.greet(java.lang.CharSequence)")),
        (8, why("Base.greet(java.lang.CharSequence)")),
        (11, why("Low.greet(java.lang.Integer)")),
        (14, why("Plain.greet(java.lang.CharSequence)")),
    ];
    let all: Vec<_> = all
        .iter()
        .map(|(line, why)| (*line, why.as_str()))
        .collect();
    assert_eq!(unsupported(&program), all);
}

/// The class of a file that has only members has them as its source.
#[test]
fn a_file_without_a_class_has_its_members_as_source() {
    let old = read_files(&[("A.java", MAIN)]);
    if jdk(&old) < 25 {
        return;
    }
    let program = read_files(&[(
        "Main.java",
        "import java.util.*;\n\nstatic int count = 3;\nstatic boolean ask(Object o) { return o instanceof ArrayDeque; }\npublic static void main(String[] args) { System.out.println(ask(\"x\") + \" \" + count); }\n",
    )]);
    assert_eq!(unsupported(&program), []);
    let Item::Class(main) = item(&program, "Main") else {
        panic!("no class");
    };
    let snippet = &main.snippet;
    assert_eq!(snippet.span.line, 3);
    assert!(
        snippet
            .source
            .starts_with("static int count = 3;\nstatic boolean ask("),
        "{}",
        snippet.source
    );
    assert!(
        snippet.source.ends_with("+ count); }"),
        "{}",
        snippet.source
    );
}

#[test]
fn what_the_jdk_runs_of_the_program_counts_as_called() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.TreeSet;
import java.util.function.Consumer;

public class Main {
    static final class Count implements Iterable<String> {
        @Override public Iterator<String> iterator() { throw new IllegalStateException("iterator"); }
    }

    static final class Quick implements Iterable<String> {
        @Override public Iterator<String> iterator() { return new Step(); }
    }

    static final class Step implements Iterator<String> {
        int at;
        @Override public boolean hasNext() { return at < 3; }
        @Override public String next() {
            if (at == 2) { throw new UnsupportedOperationException("next"); }
            return "s" + at++;
        }
    }

    static final class Bad implements Comparable<Bad> {
        @Override public int compareTo(Bad other) { throw new ArithmeticException("compareTo"); }
        @Override public boolean equals(Object other) { throw new IllegalArgumentException("equals"); }
        @Override public int hashCode() { throw new IllegalArgumentException("hashCode"); }
        @Override public String toString() { throw new NumberFormatException("toString"); }
    }

    static final class Quiet extends RuntimeException {
        @Override public String getMessage() { throw new NegativeArraySizeException("getMessage"); }
    }

    static final class Out implements AutoCloseable {
        @Override public void close() { throw new IllegalStateException("close"); }
    }

    static final class Taker implements Consumer<String> {
        @Override public void accept(String s) { throw new ArithmeticException(s); }
    }

    static void each(Count all) { all.forEach(s -> System.out.println(s)); }
    static void quick(Quick all) { all.forEach(s -> System.out.println(s)); }
    static void any(Iterable<String> all) { all.forEach(s -> System.out.println(s)); }
    static void list(List<String> all) { all.forEach(s -> System.out.println(s)); }
    static void loop(Iterable<String> all) { for (String s : all) { System.out.println(s); } }
    static String joined(Count all) { return String.join(",", all); }
    static void written(Path to, Count all) throws IOException { Files.write(to, all); }
    static void sorted(List<Bad> all) { all.sort(null); }
    static void tree(TreeSet<Bad> all, Bad one) { all.add(one); }
    static boolean has(List<Bad> all, Bad one) { return all.contains(one); }
    static String text(List<Bad> all) { return all.toString(); }
    static String shown(Quiet quiet) { return quiet.toString(); }
    static String told(RuntimeException any) { return "told " + any; }
    static void closes() { try (Out out = new Out()) { System.out.println("in"); } }
    static void takes(List<String> all, Taker taker) { all.forEach(taker); }

    public static void main(String[] args) throws IOException {
        each(new Count());
        quick(new Quick());
        Iterable<String> made = () -> { throw new ClassCastException("made"); };
        any(made);
        loop(made);
        list(new ArrayList<>());
        System.out.println(joined(new Count()));
        written(Path.of("out"), new Count());
        sorted(new ArrayList<>());
        tree(new TreeSet<>(), new Bad());
        System.out.println(has(new ArrayList<>(), new Bad()) + text(new ArrayList<>()));
        System.out.println(shown(new Quiet()) + told(new Quiet()));
        closes();
        takes(List.of("a"), new Taker());
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let raises = |signature: &str| -> Vec<String> {
        let all = function(&program, "Main", signature).raises;
        all.iter()
            .map(|e| e.trim_start_matches("java.lang.").to_string())
            .collect()
    };
    let (iterator, next) = ("IllegalStateException", "UnsupportedOperationException");
    // The iterator a class gives may be any of the program.
    assert_eq!(raises("each(Main.Count)"), [iterator, next]);
    assert_eq!(raises("quick(Main.Quick)"), [next]);
    let any = ["ClassCastException", iterator, next];
    assert_eq!(raises("any(java.lang.Iterable)"), any);
    assert_eq!(raises("loop(java.lang.Iterable)"), any);
    assert_eq!(raises("list(java.util.List)"), [""; 0]);
    assert_eq!(raises("joined(Main.Count)"), [iterator, next]);
    assert_eq!(
        raises("written(java.nio.file.Path,Main.Count)"),
        ["java.io.IOException", iterator, next]
    );
    assert_eq!(raises("sorted(java.util.List)"), ["ArithmeticException"]);
    assert_eq!(
        raises("tree(java.util.TreeSet,Main.Bad)"),
        ["ArithmeticException"]
    );
    assert_eq!(
        raises("has(java.util.List,Main.Bad)"),
        ["IllegalArgumentException"]
    );
    assert_eq!(raises("text(java.util.List)"), ["NumberFormatException"]);
    assert_eq!(raises("shown(Main.Quiet)"), ["NegativeArraySizeException"]);
    // Its text may be the one of any class of the program.
    assert_eq!(
        raises("told(java.lang.RuntimeException)"),
        ["NegativeArraySizeException", "NumberFormatException"]
    );
    assert_eq!(raises("closes()"), [iterator]);
    assert_eq!(
        raises("takes(java.util.List,Main.Taker)"),
        ["ArithmeticException"]
    );
}

/// What a field held is not known any more once other code of the program
/// ran, also when the JDK runs it.
#[test]
fn code_that_the_jdk_runs_may_set_a_field() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.Iterator;
import java.util.List;
import java.util.function.Consumer;

public class Main {
    private String name = "x";

    final class Clearing implements Iterable<String>, Iterator<String>, AutoCloseable {
        @Override public Iterator<String> iterator() { name = null; return this; }
        @Override public boolean hasNext() { return name != null; }
        @Override public String next() { name = null; return "n"; }
        @Override public void close() { name = null; }
        @Override public String toString() { name = null; return "t"; }
    }

    final class Taking implements Consumer<String> {
        @Override public void accept(String s) { name = null; }
    }

    String each(Clearing all) { name = "a"; all.forEach(s -> { }); return name; }
    String joined(Clearing all) { name = "a"; String.join(",", all); return name; }
    String next(Iterator<String> all) { name = "a"; all.next(); return name; }
    String closed() { name = "a"; try (Clearing c = new Clearing()) { name = "b"; } return name; }
    String told(Clearing all) { name = "a"; String text = "t" + all; return name; }
    String given(Taking to) { name = "a"; List.of("x").forEach(to); return name; }
    String kept(List<String> all) { name = "a"; all.size(); return name; }

    public static void main(String[] args) {
        Main main = new Main();
        Clearing all = main.new Clearing();
        System.out.println(main.each(all) + main.joined(all) + main.next(all) + main.closed());
        System.out.println(main.told(all) + main.given(main.new Taking()) + main.kept(List.of()));
    }
}
"#,
    )]);
    let result = |signature: &str| shown(&function(&program, "Main", signature).returns);
    assert_eq!(result("each(Main.Clearing)"), "String?");
    assert_eq!(result("joined(Main.Clearing)"), "String?");
    assert_eq!(result("next(java.util.Iterator)"), "String?");
    assert_eq!(result("closed()"), "String?");
    assert_eq!(result("told(Main.Clearing)"), "String?");
    assert_eq!(result("given(Main.Taking)"), "String?");
    assert_eq!(result("kept(java.util.List)"), "String");
}

#[test]
fn a_record_may_write_what_java_would_add() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.HashSet;
import java.util.Set;

public class Main {
    record Money(int cents) {
        @Override public String toString() { return cents + "c"; }
    }

    record Name(String text) {
        @Override public boolean equals(Object o) {
            return o instanceof Name other && other.text.equalsIgnoreCase(text);
        }
        @Override public int hashCode() { return text.toLowerCase().hashCode(); }
    }

    record Price(Money money, Name name) {}

    public static void main(String[] args) {
        Set<Name> seen = new HashSet<>();
        System.out.println(seen.add(new Name("A")) + " " + seen.add(new Name("a")));
        System.out.println(new Price(new Money(3), new Name("x")));
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let written = |class: &str| -> Vec<(String, Vec<String>)> {
        let all = methods(&program, class);
        all.iter()
            .map(|m| (facts(m).signature.clone(), facts(m).overrides.clone()))
            .collect()
    };
    let over = |signature: &str, name: &str| {
        let of = |class: &str| format!("java.lang.{class}.{name}");
        (signature.to_string(), vec![of("Object"), of("Record")])
    };
    assert_eq!(written("Main.Money"), [over("toString()", "toString()")]);
    assert_eq!(
        written("Main.Name"),
        [
            over("equals(java.lang.Object)", "equals(Object)"),
            over("hashCode()", "hashCode()")
        ]
    );
    assert_eq!(written("Main.Price"), []);
}

/// What a call can end in, also in the lambdas it is given.
#[test]
fn a_change_of_a_collection_while_it_is_gone_over_is_an_end() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;

public class Main {
    private final List<String> list = new ArrayList<>(List.of("", "a", "b"));
    private final Map<String, Integer> map = new HashMap<>();

    static void each(List<String> l) { l.forEach(s -> { if (s.isEmpty()) { l.remove(s); } }); }
    static void given(List<String> l) { l.forEach(l::remove); }
    static void walked(List<String> l) {
        Iterator<String> i = l.iterator();
        while (i.hasNext()) { if (i.next().isEmpty()) { l.remove(""); } }
    }
    static void itself(List<String> l) {
        Iterator<String> i = l.iterator();
        while (i.hasNext()) { if (i.next().isEmpty()) { i.remove(); } }
    }
    void named() { for (String s : list) { if (s.isEmpty()) { this.list.remove(s); } } }
    void turned() { for (String s : this.list) { if (s.isEmpty()) { list.clear(); } } }
    void entries() { for (Map.Entry<String, Integer> e : map.entrySet()) { this.map.remove(e.getKey()); } }
    void piped() { map.keySet().stream().filter(k -> k.isEmpty()).forEach(k -> map.remove(k)); }
    void computed(String s) { map.computeIfAbsent(s, k -> { map.put("b", 1); return 2; }); }
    void after(List<String> to) { for (String s : list) { to.add(s); } list.clear(); }
    void copied() { map.forEach((k, v) -> list.add(k)); map.clear(); }
    static void filled(List<String> l) { l.removeIf(s -> s.isEmpty()); l.add("x"); }
    static void divided(List<Integer> l) { l.forEach(n -> System.out.println(1 / n)); }
    static Runnable later(List<Integer> l) { return () -> System.out.println(1 / l.size()); }

    static boolean run(Runnable task) {
        try { task.run(); return true; } catch (UnsupportedOperationException e) { return false; }
    }

    public static void main(String[] args) {
        Main main = new Main();
        each(main.list); given(main.list); walked(main.list); itself(main.list);
        main.named(); main.turned(); main.entries(); main.piped(); main.computed("a");
        main.after(new ArrayList<>()); main.copied(); filled(new ArrayList<>());
        divided(List.of(1));
        System.out.println(run(later(List.of(1))));
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let traps = |signature: &str| facts(&function(&program, "Main", signature)).traps.clone();
    let changed = "java.util.ConcurrentModificationException";
    let end = "java.util.NoSuchElementException";
    let state = "java.lang.IllegalStateException";
    for (signature, ends) in [
        ("each(java.util.List)", vec![changed]),
        ("given(java.util.List)", vec![changed]),
        ("walked(java.util.List)", vec![changed, end]),
        ("itself(java.util.List)", vec![state, end]),
        ("named()", vec![changed]),
        ("turned()", vec![changed]),
        ("entries()", vec![changed]),
        ("piped()", vec![changed]),
        ("computed(java.lang.String)", vec![changed]),
        // Another collection, and one that nothing goes over any more.
        ("after(java.util.List)", vec![]),
        ("copied()", vec![]),
        ("filled(java.util.List)", vec![]),
        (
            "divided(java.util.List)",
            vec!["java.lang.ArithmeticException"],
        ),
        (
            "later(java.util.List)",
            vec!["java.lang.ArithmeticException"],
        ),
    ] {
        assert_eq!(traps(signature), ends, "{signature}");
    }
}

/// `List.of`, a `TreeMap` or an `ArrayDeque` fails on a null, an `ArrayList`
/// and a `HashMap` do not.
#[test]
fn a_null_for_a_collection_that_takes_none_is_an_end() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.TreeMap;
import java.util.stream.Collectors;

public class Main {
    static final List<String> NAMES = List.of("a");

    static boolean listed(String s) { return NAMES.contains(s); }
    static boolean held(List<String> l, String s) { return l.contains(s); }
    static boolean keyed(String s) { return Map.of("a", 1).containsKey(s); }
    static void push(Deque<String> d, String s) { d.push(s); }
    static void looped(Deque<String> d) {
        String last = "a";
        for (int i = 0; i < 2; i++) { d.offer(last); last = null; }
    }
    static void put(Map<String, String> m, String s) { m.put(s, "v"); }
    static void value(Map<String, String> m, String s) { m.put("k", s); }
    static void hashed(Map<String, String> m, String s) { m.put(s, s); }
    static void turned(Map<String, String> m, String s) { m.keySet().remove(s); }
    static List<String> holes(String s) { List<String> all = new ArrayList<>(); all.add(s); all.add("x"); return all; }
    static List<String> frozen(List<String> l) { return List.copyOf(l); }
    static List<String> again(List<String> l) { return new ArrayList<>(l); }
    static void added(Deque<String> d, List<String> l) { d.addAll(l); }
    static Map<String, String> fixed(Map<String, String> m) { return Map.copyOf(m); }
    static Map<String, String> tree(Map<String, String> m) { return new TreeMap<>(m); }
    static Optional<String> first(List<String> l) { return l.stream().findFirst(); }
    static Map<String, String> mapped(Map<String, String> m) {
        return List.of("a").stream().collect(Collectors.toMap(x -> x, x -> m.get(x), (a, b) -> a));
    }
    static Map<String, List<String>> grouped(Map<String, String> m) {
        return List.of("a").stream().collect(Collectors.groupingBy(x -> m.get(x)));
    }

    public static void main(String[] args) {
        String s = args.length > 0 ? args[0] : null;
        System.out.println(listed(s) || held(new ArrayList<>(), s) || keyed(s));
        push(new ArrayDeque<>(), s);
        looped(new ArrayDeque<>());
        put(new TreeMap<>(), s);
        value(new TreeMap<>(), s);
        hashed(new HashMap<>(), s);
        turned(new TreeMap<>(), s);
        added(new ArrayDeque<>(), holes(s));
        Map<String, String> known = new HashMap<>();
        known.put("k", s);
        System.out.println(frozen(holes(s)).size() + again(holes(s)).size() + first(holes(s)).orElse("n"));
        System.out.println(fixed(known).size() + tree(known).size() + mapped(known).size() + grouped(known).size());
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let fails: Vec<String> = methods(&program, "Main")
        .into_iter()
        .filter(|f| {
            assert!(f.raises.is_empty(), "{}: {:?}", f.name, f.raises);
            let traps = &facts(f).traps;
            traps.contains(&"java.lang.NullPointerException".to_string())
        })
        .map(|f| f.name)
        .collect();
    assert_eq!(
        fails,
        [
            "listed", "keyed", "push", "looped", "put", "turned", "frozen", "added", "fixed",
            "first", "mapped", "grouped"
        ]
    );
}

/// The calls of the JDK that fail on a null, and those that do not.
#[test]
fn a_null_for_a_call_that_takes_none_is_an_end() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.EnumSet;
import java.util.List;
import java.util.Objects;
import java.util.Optional;
import java.util.function.Function;

public class Main {
    enum Color { RED }

    static void sorts(String[] a) { Arrays.sort(a); }
    static void sortsNumbers(int[] a) { Arrays.sort(a); }
    static void sortsList(List<String> l) { Collections.sort(l); }
    static void listed(String[] a) { Arrays.asList(a); }
    static void frozen(String[] a) { List.of(a); }
    static void added(List<String> l, String[] a) { Collections.addAll(l, a); }
    static void joined(String[] a) { String.join(",", a); }
    static void colors(Color c) { EnumSet.of(c); }
    static void compared(Color c) { Color.RED.compareTo(c); }
    static <T extends Comparable<T>> void ordered(T a, T b) { a.compareTo(b); }
    static void flat(Function<String, Optional<String>> f) { Optional.of("a").flatMap(f); }
    static void mapped(Function<String, String> f) { Optional.of("a").map(f); }
    static void natural(List<String> l) { l.sort(null); }
    static void shown(String[] a) { Arrays.toString(a); }
    static void hashed(Object[] a) { Objects.hash(a); }
    static void equal(String[] a) { Arrays.equals(a, null); }
    static void element(String s) { Arrays.asList("a", s); }

    public static void main(String[] args) {
        sorts(null); sortsNumbers(null); sortsList(null); listed(null); frozen(null);
        added(new ArrayList<>(), null); joined(null); colors(null); compared(null); ordered("a", null);
        flat(x -> null); mapped(x -> null); natural(new ArrayList<>()); shown(null); hashed(null); equal(null); element(null);
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let fails: Vec<String> = methods(&program, "Main")
        .into_iter()
        .filter(|f| {
            let traps = &facts(f).traps;
            traps.contains(&"java.lang.NullPointerException".to_string())
        })
        .map(|f| f.name)
        .collect();
    assert_eq!(
        fails,
        [
            "sorts",
            "sortsNumbers",
            "sortsList",
            "listed",
            "frozen",
            "added",
            "joined",
            "colors",
            "compared",
            "ordered",
            "flat"
        ]
    );
}

/// The natural order fails on a null, and so do the comparators that the JDK
/// makes of it, those that keep one of them and those that compare a key that
/// is null.
#[test]
fn a_null_that_is_compared_is_an_end() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.*;
import java.util.stream.*;

public class Main {
    record P(String name, String nick) { }
    static List<String> bad() { return new ArrayList<>(Arrays.asList("b", null, "a", null)); }
    static List<String> good() { return new ArrayList<>(Arrays.asList("b", "a")); }
    static Map<String, String> bads() { Map<String, String> a = new HashMap<>(); a.put("b", null); a.put(null, "x"); a.put("c", null); return a; }
    static List<P> people() { return new ArrayList<>(List.of(new P("a", null), new P("a", "x"))); }
    static final Comparator<P> BY = Comparator.comparing(P::nick);
    static Stream<String> later(List<String> a) { return a.stream().sorted(); }
    static void by(Comparator<String> c) { bad().sort(c); }

    static void set() { new TreeSet<>(bad()); }
    static void queue() { new PriorityQueue<>(bad()); }
    static void map() { new TreeMap<>(bads()); }
    static void sort() { bad().sort(null); }
    static void sortNatural() { bad().sort(Comparator.naturalOrder()); }
    static void sortReversed() { bad().sort(Comparator.<String>naturalOrder().reversed()); }
    static void sortGiven() { by(null); }
    static void sortAll() { Collections.sort(bad()); }
    static void sortTurned() { Collections.sort(bad(), Collections.reverseOrder()); }
    static void sortTurnedNull() { Collections.sort(bad(), Collections.reverseOrder(null)); }
    static void sorted() { bad().stream().sorted().collect(Collectors.toList()); }
    static void sortedBy() { bad().stream().sorted(Comparator.reverseOrder()).collect(Collectors.toList()); }
    static void sortedLater() { Stream<String> s = later(bad()); s.collect(Collectors.toList()); }
    static void max() { Collections.max(bad()); }
    static void min() { Collections.min(bad(), Comparator.reverseOrder()); }
    static void array() { String[] a = {"b", null, "a"}; Arrays.sort(a); }
    static void arrayPart() { String[] a = {"b", null, "a"}; Arrays.sort(a, 0, 3); }
    static void search() { Collections.binarySearch(bad(), "a"); }
    static void compare() { Comparator.<String>naturalOrder().compare("a", null); }
    static void compareBy() { Objects.compare("a", null, Comparator.naturalOrder()); }
    static void collect() { bad().stream().collect(Collectors.toCollection(TreeSet::new)); }
    static void collectMap() { bad().stream().collect(Collectors.toMap(s -> s, s -> 1, (a, b) -> a, TreeMap::new)); }
    static void collectMax() { bad().stream().collect(Collectors.maxBy(Comparator.naturalOrder())); }
    static void byKey() { new ArrayList<>(bads().entrySet()).sort(Map.Entry.comparingByKey()); }
    static void byValue() { new ArrayList<>(bads().entrySet()).sort(Map.Entry.comparingByValue()); }
    static void byNick() { people().sort(Comparator.comparing(P::nick)); }
    static void byNickThen() { people().sort(Comparator.comparing(P::name).thenComparing(P::nick)); }
    static void byNickNested() { people().sort(Comparator.nullsFirst(Comparator.comparing(P::nick))); }
    static void byNickField() { people().sort(BY); }

    static void sureSet() { new TreeSet<>(good()); new PriorityQueue<>(good()); new HashSet<>(bad()); }
    static void sureSort() { good().sort(null); Collections.sort(good()); good().sort(Comparator.reverseOrder()); }
    static void sureNulls() { bad().sort(Comparator.nullsFirst(Comparator.naturalOrder())); }
    static void sureStream() { good().stream().sorted().collect(Collectors.toCollection(TreeSet::new)); }
    static void sureName() { people().sort(Comparator.comparing(P::name)); }
    static void sureNick() { people().sort(Comparator.comparing(P::nick, Comparator.nullsFirst(Comparator.naturalOrder()))); }
    static void sureValue() { new ArrayList<>(bads().entrySet()).sort(Map.Entry.comparingByValue(Comparator.nullsFirst(Comparator.naturalOrder()))); }

    public static void main(String[] args) {
        try {
            set(); queue(); map(); sort(); sortNatural(); sortReversed(); sortGiven(); sortAll(); sortTurned(); sortTurnedNull(); sorted(); sortedBy(); sortedLater(); max(); min(); array(); arrayPart(); search(); compare(); compareBy(); collect(); collectMap(); collectMax(); byKey(); byValue(); byNick(); byNickThen(); byNickNested(); byNickField(); sureSet(); sureSort(); sureNulls(); sureStream(); sureName(); sureNick(); sureValue();
        } catch (RuntimeException e) {
            System.out.println("fails");
        }
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let read = methods(&program, "Main");
    let mut all: Vec<_> = read
        .iter()
        .filter(|m| m.params.is_empty() && matches!(m.returns, Type::Void))
        .map(|m| m.name.as_str())
        .collect();
    let sure = all.split_off(all.len() - 7);
    assert!(sure.iter().all(|name| name.starts_with("sure")), "{sure:?}");
    assert_eq!(all.len(), 29);
    assert_eq!(ending_in(&program, "NullPointerException"), all);
}

/// A comparator that fails on a null key fails later too, where a collection
/// that keeps it compares by it.
#[test]
fn a_kept_comparator_fails_where_it_is_used() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.*;

public class Main {
    record P(String name, String nick) { }

    static void fails() {
        Set<P> all = new TreeSet<>(Comparator.comparing(P::nick));
        all.add(new P("a", null));
    }

    public static void main(String[] args) { fails(); }
}
"#,
    )]);
    assert_eq!(ending_in(&program, "NullPointerException"), ["fails"]);
}

/// A `C extends Collection<T>` may be a collection that cannot be changed, or
/// one that takes no null.
#[test]
fn a_collection_of_any_type_is_what_was_given() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.*;

public class Main {
    static class Hold<C extends Collection<String>> { C c; Hold(C c) { this.c = c; } void add() { c.add("x"); } Collection<String> get() { return c; } }
    static <T, C extends Collection<T>> void add(C c, T t) { c.add(t); }
    static <M extends Map<String, String>> void drop(M m) { m.keySet().clear(); }
    static <C extends Collection<String>> void on(C c) { change(c); }
    static void change(Collection<String> c) { c.clear(); }
    static <C extends Collection<String>> boolean asks(C c, String t) { return c.contains(t); }

    static void given() { add(List.of("a"), "b"); }
    static void view() { drop(Map.of("a", "b")); }
    static void passed() { on(List.of("a")); }
    static void held() { new Hold<>(List.of("a")).add(); }
    static void got() { new Hold<>(List.of("a")).get().clear(); }
    static void asked() { asks(List.of("a"), null); }

    public static void main(String[] args) {
        try {
            given(); view(); passed(); held(); got(); asked();
        } catch (RuntimeException e) {
            System.out.println("fails");
        }
    }
}
"#,
    )]);
    assert_eq!(
        ending_in(&program, "UnsupportedOperationException"),
        ["given", "view", "passed", "held", "got"]
    );
    assert_eq!(ending_in(&program, "NullPointerException"), ["asked"]);

    let sure = read_files(&[(
        "Main.java",
        r#"import java.util.*;

public class Main {
    static <T, C extends Collection<T>> void add(C c, T t) { c.add(t); }
    static void given() { add(new ArrayList<>(List.of("a")), "b"); }
    public static void main(String[] args) { }
}
"#,
    )]);
    assert_eq!(ending_in(&sure, "UnsupportedOperationException"), [""; 0]);
}

/// A type parameter is what its bound says also where its values are taken out
/// or compared: they come in the order of the set that was given.
#[test]
fn a_collection_of_any_type_keeps_its_order_and_compares() {
    let ways = [
        (
            "Next",
            "static <C extends Collection<Color>> void show(C c) { System.out.println(c.iterator().next()); }",
        ),
        (
            "Copy",
            "static <C extends Collection<Color>> void show(C c) { System.out.println(new ArrayList<>(c)); }",
        ),
        (
            "Add",
            "static <C extends Collection<Color>> void show(C c) { List<Color> l = new ArrayList<>(); l.addAll(c); System.out.println(l); }",
        ),
        (
            "Each",
            "static <C extends Collection<Color>> void show(C c) { c.forEach(v -> System.out.println(v)); }",
        ),
        (
            "Stream",
            "static <C extends Collection<Color>> void show(C c) { System.out.println(c.stream().map(Color::name).collect(java.util.stream.Collectors.joining())); }",
        ),
        (
            "Twice",
            "static <T extends Collection<Color>, C extends T> void show(C c) { System.out.println(c.iterator().next()); }",
        ),
        (
            "Held",
            "static class Hold<C extends Collection<Color>> { C c; Hold(C c) { this.c = c; } Color first() { return c.iterator().next(); } }\n    static void show(Collection<Color> c) { System.out.println(new Hold<>(c).first()); }",
        ),
    ];
    let mut files = vec![(
        "Main.java".to_string(),
        "enum Color { RED, GREEN }\npublic class Main { public static void main(String[] args) { } }\n".to_string(),
    )];
    for (name, show) in ways {
        for (kind, made) in [("", "HashSet"), ("Sure", "ArrayList")] {
            let text = format!(
                "import java.util.*;\nclass {name}{kind} {{\n    {show}\n    static void run() {{ show(new {made}<>(List.of(Color.RED, Color.GREEN))); }}\n}}\n"
            );
            files.push((format!("{name}{kind}.java"), text));
        }
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let program = read_files(&files);
    let mut found: Vec<_> = program
        .unsupported
        .iter()
        .map(|u| u.file.as_str())
        .collect();
    found.dedup();
    let mut expected: Vec<_> = ways
        .iter()
        .map(|(name, _)| format!("{name}.java"))
        .collect();
    expected.sort();
    assert_eq!(found, expected);
    let what = "order that differs from run to run (HashSet by the enum Color)";
    assert!(
        program.unsupported.iter().all(|u| u.construct == what),
        "{:?}",
        program.unsupported
    );

    let program = read_files(&[(
        "Main.java",
        r#"import java.util.*;

public class Main {
    static List<String> bad() { return new ArrayList<>(Arrays.asList("b", null)); }
    static <C extends Collection<String>> void set(C c) { new TreeSet<>(c); }
    static <C extends List<String>> void sort(C c) { Collections.sort(c); }
    static <K extends Comparator<String>> void by(K k) { bad().sort(k); }

    static void inSet() { set(bad()); }
    static void sorted() { sort(bad()); }
    static void sortedBy() { by(Comparator.naturalOrder()); }

    public static void main(String[] args) {
        try {
            inSet(); sorted(); sortedBy();
        } catch (RuntimeException e) {
            System.out.println("fails");
        }
    }
}
"#,
    )]);
    let fails = ending_in(&program, "NullPointerException");
    assert_eq!(fails, ["inSet", "sorted", "sortedBy"]);
}

/// Two objects of a class are told apart when the JDK compares them, in
/// whatever set or map they come to be, and when the class asks `Object`.
#[test]
fn a_class_in_a_set_or_a_key_is_told_apart() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.stream.Collectors;
import java.util.stream.Stream;

public class Main {
    static class Unit {
        @Override public boolean equals(Object o) { return super.equals(o); }
        @Override public int hashCode() { return 7; }
    }
    static class Below extends Unit {}
    static class Collected {}
    static class Part {}
    record Pair(Part part) {}
    static class Grouped {}
    static class Value {}
    static class Unique {}
    static class Copied {}
    static class Given {}
    static class Keyed {}
    static class Held {}
    static class Listed {}
    static class Kept {}
    static class Referred {}
    static class Own {
        int n;
        @Override public boolean equals(Object o) { return o instanceof Own p && p.n == n; }
        @Override public int hashCode() { return n; }
    }
    static class Based extends Own {
        @Override public boolean equals(Object o) { return super.equals(o); }
        @Override public int hashCode() { return super.hashCode(); }
    }

    public static void main(String[] args) {
        System.out.println(new Unit().equals(new Below()));
        System.out.println(List.of(new Collected()).stream().collect(Collectors.toSet()).size());
        System.out.println(Stream.of(new Pair(new Part())).collect(Collectors.toSet()).size());
        System.out.println(Stream.of(1)
            .collect(Collectors.groupingBy(x -> new Grouped(), Collectors.mapping(x -> new Value(), Collectors.toList())))
            .size());
        System.out.println(Stream.of(new Unique()).distinct().count());
        System.out.println(Set.copyOf(List.of(new Copied())).size() + Set.of(new Given()).size());
        System.out.println(Map.of(new Keyed(), new Held()).size() + List.copyOf(List.of(new Listed())).size());
        System.out.println(Stream.of(1).map(x -> new Kept()).collect(Collectors.toList()).size());
        Set<Referred> to = new HashSet<>();
        List.of(new Referred()).forEach(to::add);
        System.out.println(to.size() + " " + new Based().equals(new Own()));
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let items = program.modules[0].items.iter();
    let apart: Vec<&str> = items
        .filter(|i| i.jvm().unwrap().identity)
        .map(|i| i.name().trim_start_matches("Main."))
        .collect();
    assert_eq!(
        apart,
        [
            "Unit",
            "Below",
            "Collected",
            "Part",
            "Grouped",
            "Unique",
            "Copied",
            "Given",
            "Keyed",
            "Referred"
        ]
    );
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
                Some("true"),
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

/// Each member of `library_calls` with its first places: the line with the
/// name, not the one where the expression starts.
#[test]
fn a_use_of_the_jdk_has_its_places() {
    let program = read_files(&[
        (
            "Main.java",
            r#"import java.util.ArrayList;
import java.util.List;

public class Main {
    public static void main(String[] args) {
        List<String> all = new ArrayList<>();
        all.add("a");
        all.add("b"); all.add("c");
        all.forEach(System.out::println);
        System.out.println(all
            .get(0)
            .trim()
            .length());
        all.add("d");
        all.add("e");
        System.out.println(Other.size(all) + args.clone().length);
    }
}
"#,
        ),
        (
            "Other.java",
            "import java.util.List;\n\nclass Other {\n    static int size(List<String> all) {\n        return all.get(0).trim().length();\n    }\n}\n",
        ),
    ]);
    assert_eq!(unsupported(&program), []);
    let used: Vec<(&str, &str, u32)> = program
        .library_uses
        .iter()
        .map(|u| {
            let name = u.member.strip_prefix("java.").unwrap_or(&u.member);
            (name, u.file.as_str(), u.line)
        })
        .collect();
    let (main, other) = ("Main.java", "Other.java");
    assert_eq!(
        used,
        [
            ("array.clone()", main, 16),
            ("io.PrintStream.println(String)", main, 9),
            ("io.PrintStream.println(int)", main, 10),
            ("io.PrintStream.println(int)", main, 16),
            ("lang.Iterable.forEach(Consumer)", main, 9),
            ("lang.String.length()", main, 13),
            ("lang.String.length()", other, 5),
            ("lang.String.trim()", main, 12),
            ("lang.String.trim()", other, 5),
            ("lang.System.out", main, 9),
            ("lang.System.out", main, 10),
            ("lang.System.out", main, 16),
            ("util.ArrayList.new()", main, 6),
            // Two on one line are one place, and three are enough.
            ("util.List.add(Object)", main, 7),
            ("util.List.add(Object)", main, 8),
            ("util.List.add(Object)", main, 14),
            ("util.List.get(int)", main, 11),
            ("util.List.get(int)", other, 5),
        ]
    );
    let mut members: Vec<&str> = program
        .library_uses
        .iter()
        .map(|u| u.member.as_str())
        .collect();
    members.dedup();
    assert_eq!(members, program.library_calls);
}

/// Every regular expression the program gives a method, by its value,
/// however many places come before it.
#[test]
fn a_regular_expression_is_there_by_its_value() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    static final String COMMA = "," + "\\s*";

    public static void main(String[] args) {
        String text = args[0];
        System.out.println(text.split("\\s+").length);
        System.out.println(text.split(" ").length + text.split(" ").length);
        System.out.println(text.split(" ").length);
        System.out.println(text.split(" ").length);
        System.out.println(text.split(" ").length);
        System.out.println(text.split(COMMA).length + text.split("", 2).length);
        System.out.println(text.replaceAll("[a-z]", "x").matches("x*"));
        System.out.println(text.replace("a", "b"));
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let given: Vec<(&str, u32, &str)> = program
        .library_uses
        .iter()
        .filter_map(|u| {
            let name = u.member.strip_prefix("java.lang.String.").unwrap_or("");
            Some((name, u.line, u.regex.as_deref()?))
        })
        .collect();
    assert_eq!(
        given,
        [
            ("matches(String)", 12, "x*"),
            ("replaceAll(String,String)", 12, "[a-z]"),
            ("split(String)", 7, " "),
            ("split(String)", 8, " "),
            ("split(String)", 9, " "),
            ("split(String)", 11, ",\\s*"),
            ("split(String)", 6, "\\s+"),
            ("split(String,int)", 11, ""),
        ]
    );
    let split = "java.lang.String.split(String)".to_string();
    let calls = program.library_calls.iter().filter(|c| **c == split);
    assert_eq!(calls.count(), 1);

    let unknown = read_files(&[(
        "Main.java",
        "class Main { public static void main(String[] args) { System.out.println(\"a\".split(args[0]).length); } }\n",
    )]);
    assert_eq!(
        unsupported(&unknown),
        [(
            1,
            "regular expression outside the v1 range: made at run time"
        )]
    );
}

/// A program that stops for one it does not know still lists the empty one
/// as its own.
#[test]
fn an_empty_regular_expression_is_not_an_unknown_one() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    public static void main(String[] args) {
        System.out.println("a".split(args[0]).length);
        System.out.println("a".split("").length);
    }
}
"#,
    )]);
    let split = "java.lang.String.split(String)";
    let given: Vec<(u32, Option<&str>)> = program
        .library_uses
        .iter()
        .filter(|u| u.member == split)
        .map(|u| (u.line, u.regex.as_deref()))
        .collect();
    assert_eq!(given, [(3, None), (4, Some(""))]);
}

/// It is written at every place that uses it, so there is an end to its
/// length: a longer one stops the program and is written nowhere.
#[test]
fn a_regular_expression_has_an_end_to_its_length() {
    let read = |length: usize| {
        let text = "a".repeat(length);
        read_files(&[(
            "Main.java",
            &format!(
                "public class Main {{\n    static final String LONG = \"{text}\";\n    public static void main(String[] args) {{\n        System.out.println(args[0].split(LONG).length);\n        System.out.println(args[0].matches(LONG));\n    }}\n}}\n"
            ),
        )])
    };
    let given = |program: &Program| -> Vec<usize> {
        let all = program.library_uses.iter();
        all.filter_map(|u| Some(u.regex.as_ref()?.len())).collect()
    };
    let longest = read(1000);
    assert_eq!(unsupported(&longest), []);
    assert_eq!(given(&longest), [1000, 1000]);
    let longer = read(1001);
    let why = "regular expression outside the v1 range: longer than 1000 characters";
    assert_eq!(unsupported(&longer), [(4, why), (5, why)]);
    assert_eq!(given(&longer), [0; 0]);
}

/// All of them have an end too, each counted once: 100 of 1000 characters
/// are read however often they are used, and one more is not.
#[test]
fn all_regular_expressions_have_an_end_to_their_length() {
    let read = |count: usize| {
        let line =
            |i: usize| format!("        System.out.println(args[0].matches(LONG + \"{i:03}\"));\n");
        let lines = [0, 1, 2].iter().copied().chain(0..count).map(line);
        read_files(&[(
            "Main.java",
            &format!(
                "public class Main {{\n    static final String LONG = \"{}\";\n    public static void main(String[] args) {{\n{}    }}\n}}\n",
                "a".repeat(997),
                lines.collect::<String>()
            ),
        )])
    };
    let given = |program: &Program| -> usize {
        let all = program.library_uses.iter().filter_map(|u| u.regex.clone());
        all.collect::<std::collections::BTreeSet<_>>().len()
    };
    let most = read(100);
    assert_eq!(unsupported(&most), []);
    assert_eq!(given(&most), 100);
    let more = read(101);
    let why = "regular expression outside the v1 range: more than 100000 characters in all of them";
    assert_eq!(unsupported(&more), [(107, why)]);
    assert_eq!(given(&more), 100);
}

/// What stands before the `::` is a value unless it names a type: it is what
/// the method is called on, and not the first argument.
#[test]
fn a_method_reference_is_called_on_any_value_before_it() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.List;
import java.util.function.Function;
import java.util.function.IntFunction;
import java.util.function.IntSupplier;
import java.util.function.Supplier;
import java.util.function.UnaryOperator;

public class Main {
    interface Size { int get(); }
    static class Item { }
    static class Box<T> {
        T v;
        Box(T v) { this.v = v; }
        T get() { return v; }
        T swap(T next) { T old = v; v = next; return old; }
    }

    static int sizes(Object o, String[] all, boolean first) {
        Size literal = "abc"::length;
        Size sum = ("abc" + o)::length;
        Size cast = ((String) o)::length;
        Size chosen = (first ? "a" : "bc")::length;
        String text;
        Size set = (text = "abcd")::length;
        Size switched = (switch (all.length) { case 1 -> "one"; default -> "other"; })::length;
        IntSupplier element = all[0]::length;
        return literal.get() + sum.get() + cast.get() + chosen.get() + set.get() + switched.get()
                + element.getAsInt() + text.length();
    }

    static int types() {
        Function<List<String>, Integer> size = List<String>::size;
        IntFunction<int[]> numbers = int[]::new;
        IntFunction<List<?>[]> lists = List<?>[]::new;
        Function<String, Integer> length = String::length;
        return size.apply(List.of("a")) + numbers.apply(2).length + lists.apply(3).length + length.apply("abcd");
    }

    static void texts(Box<Item> item, boolean first) {
        Supplier<Item> get = (first ? item : item)::get;
        System.out.println(get.get());
        UnaryOperator<Item> swap = (first ? item : item)::swap;
        System.out.println(swap.apply(new Item()));
    }

    public static void main(String[] args) {
        System.out.println(sizes("xy", new String[] {"abc"}, args.length > 0) + types());
        texts(new Box<>(new Item()), args.length > 0);
    }
}
"#,
    )]);
    let text = "text that differs from run to run (toString of Main.Item)";
    assert_eq!(unsupported(&program), [(41, text), (43, text)]);
}

/// `outer.super(..)` is the call of a constructor, as `super(..)` is.
#[test]
fn a_constructor_of_an_inner_class_is_called_on_the_object_around_it() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    static class Outer {
        class In {
            int k;
            In() { throw new IllegalStateException(); }
            In(int k) { this.k = k; }
        }
    }
    static class Far extends Outer.In {
        final int n = 1;
        Far(Outer o) { o.super(); }
        Far(Outer o, int k) { o.super(k); }
    }

    public static void main(String[] args) { }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let raises = |signature: &str| function(&program, "Main.Far", signature).raises;
    let state = "java.lang.IllegalStateException";
    assert_eq!(raises("Far(Main.Outer)"), [state]);
    assert_eq!(raises("Far(Main.Outer,int)"), [""; 0]);

    // What the constructor gets goes to the fields of this object, and to
    // those of the object around it.
    let kept = read_files(&[(
        "Main.java",
        r#"public class Main {
    interface Val { }
    static class Odd implements Val { }
    static class Sure implements Val { @Override public String toString() { return "sure"; } }
    static class Out { class In<T> { T held; In(T t) { held = t; } } }
    static class Far extends Out.In<Val> { Far(Out o) { o.super(new Odd()); } }
    static class Plain { class In<T> { T held; In(T t) { held = t; } } }
    static class Near extends Plain.In<Val> { Near(Plain o) { o.super(new Sure()); } }
    static class Around<T> { T first; class In { T held; In(T t) { first = t; held = t; } } }
    static class Low extends Around<Val>.In { Low(Around<Val> o) { o.super(new Odd()); } }

    public static void main(String[] args) {
        System.out.println(new Far(new Out()).held);
        System.out.println(new Near(new Plain()).held);
        Around<Val> around = new Around<>();
        System.out.println(new Low(around).held);
        System.out.println(around.first);
    }
}
"#,
    )]);
    let text = "text that differs from run to run (toString of Main.Odd)";
    assert_eq!(unsupported(&kept), [(13, text), (16, text), (17, text)]);

    if jdk(&program) >= 25 {
        let late = read_files(&[(
            "Main.java",
            "public class Main {\n    class In { }\n    static class Far extends Main.In {\n        Far(Main o) { int n = 1; o.super(); }\n    }\n    public static void main(String[] args) { }\n}\n",
        )]);
        let why = "statements before super(..) or this(..)";
        assert_eq!(unsupported(&late), [(4, why)]);
    }
}

/// The class of `new In<>(..) { }` has a constructor that gets the arguments
/// as they are written, with the object around it before them.
#[test]
fn a_class_without_a_name_gives_its_arguments_to_the_class_above() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    static class Odd { }
    static class Sure { @Override public String toString() { return "sure"; } }
    static class Out {
        class In<T> { T held; In(T t) { held = t; } @SafeVarargs In(String n, T... all) { held = all[1]; } }
    }
    static class Many<T> { T held; @SafeVarargs Many(T... all) { held = all[0]; } }
    enum Kind {
        A("a", null) { }, B("b", "x") { };
        final String text;
        Kind(String name, String... more) { text = more == null ? null : more[0]; }
    }

    static int around() { Out.In<String> a = new Out().new In<String>(null) { }; return a.held.length(); }
    static int aroundMany() { Out.In<String> a = new Out().new In<String>("n", "x", null) { }; return a.held.length(); }
    static int many() { Many<String> a = new Many<String>(null, "x") { }; return a.held.length(); }
    static int constant() { return Kind.A.text.length(); }
    static int sure() { Out.In<String> a = new Out().new In<String>("x") { }; return a.held.length(); }
    static int sureMany() { Many<String> a = new Many<String>("x", "y") { }; return a.held.length(); }

    static <T> Out.In<T> in(T t) { return new Out().new In<T>(t) { }; }

    public static void main(String[] args) {
        System.out.println(new Out().new In<Sure>(new Sure()) { }.held);
        System.out.println(new Many<Sure>(new Sure()) { }.held);
        System.out.println(new Out().new In<Odd>(new Odd()) { }.held);
        System.out.println(new Out().new In<>(new Odd()) { }.held);
        System.out.println(new Out().new In<Odd>("n", new Odd(), new Odd()) { }.held);
        System.out.println(new Many<Odd>(new Odd(), new Odd()) { }.held);
        System.out.println(in(new Odd()).held);
    }
}
"#,
    )]);
    assert_eq!(
        ending_in(&program, "NullPointerException"),
        ["around", "aroundMany", "many", "constant"]
    );
    let text = "text that differs from run to run (toString of Main.Odd)";
    let lines: Vec<_> = (26..31).map(|line| (line, text)).collect();
    assert_eq!(unsupported(&program), lines);
}

#[test]
fn an_interface_says_whether_a_lambda_is_one() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.function.Supplier;

public class Main {
    interface Local { int run(int a); }
    interface Above { int run(int a); }
    interface Below extends Above { }
    interface Referred<T> { boolean is(T t); }
    interface Made { List<String> make(); }
    interface Held { void go(); }
    interface Fixed { void go(); }
    interface Given { int get(); }
    interface Passed { int get(); }
    interface Within { String get(); }
    interface Chosen { int get(); }
    interface Listed { int get(); }
    interface Sorted extends Comparator<String> { }
    interface Written { int get(); }
    interface Unnamed { int get(); }
    interface Unused { int get(); }

    static class Whole implements Written {
        final Held held = () -> { };
        static final Fixed FIXED = () -> { };
        public int get() { return 1; }
    }

    static Given give() { return () -> 1; }
    static int take(Passed p) { return p.get(); }
    static boolean empty(String s) { return s.isEmpty(); }

    public static void main(String[] args) {
        Local local = a -> a + 1;
        Below below = a -> a;
        Referred<String> referred = Main::empty;
        Made made = ArrayList::new;
        Supplier<Within> within = () -> () -> "x";
        Chosen chosen = args.length > 0 ? () -> 1 : () -> 2;
        Listed[] listed = { () -> 1 };
        List<String> all = made.make();
        all.sort((Sorted) (a, b) -> a.compareTo(b));
        Unnamed unnamed = new Unnamed() { public int get() { return 2; } };
        System.out.println(local.run(1) + below.run(2) + take(() -> 3) + give().get() + chosen.get());
        System.out.println(within.get().get() + referred.is("") + listed[0].get() + unnamed.get());
        System.out.println(new Whole().get());
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let lambdas: Vec<&str> = program.modules[0]
        .items
        .iter()
        .filter(|i| jvm(&program, i.name()).lambda)
        .map(|i| i.name().trim_start_matches("Main."))
        .collect();
    assert_eq!(
        lambdas,
        [
            "Local", "Below", "Referred", "Made", "Held", "Fixed", "Given", "Passed", "Within",
            "Chosen", "Listed", "Sorted"
        ]
    );
}

#[test]
fn a_constructor_says_whether_it_gives_the_object_out() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.ArrayList;
import java.util.List;

public class Main {
    static final List<Object> ALL = new ArrayList<>();

    static int next(Object of) { ALL.add(of); return ALL.size(); }

    static class Quiet {
        int n; int m;
        Quiet(int n) { this.n = n; m = this.n + n; m += Math.max(n, twice(m)); }
        static int twice(int n) { return n * 2; }
    }
    static class Two {
        String name = "x";
        Two() { }
        Two(int n) { show(); }
        Two(String s) { this(1); }
        Two(boolean b) { this(); }
        private void show() { System.out.println(name); }
    }
    static class Below extends Two {
        Below() { super(true); }
        Below(int n) { super(n); }
    }
    static class Plain { int n = 1; }
    static class Counted { final int id = next(this); }
    static class Above extends Counted { }
    static class Lazy {
        Runnable show; int n;
        Lazy() { show = () -> System.out.println(n); }
        Lazy(int n) { show = () -> System.out.println("x"); }
    }
    static class Whole {
        class Part { }
        Whole() { new Part(); }
    }
    record Range(int lo, int hi) {
        Range { if (lo > hi) throw new IllegalArgumentException(); }
        Range(int n) { this(n, n); }
    }
    enum Color {
        RED, BLUE("b");
        final String text;
        Color() { text = name(); }
        Color(String text) { this.text = text; }
    }
    static class Outer {
        class In { In() { next(this); } In(int n) { } }
    }
    static class Far extends Outer.In {
        Far(Outer o) { o.super(); }
        Far(Outer o, int n) { o.super(n); }
        Far(Outer o, String s) { o.super(1); next(this); }
    }
    static class Block {
        { show(); }
        void show() { }
    }
    static class Unnamed {
        final Object it = new Object() { @Override public String toString() { return "it"; } };
    }
    static class Referred {
        final Runnable show = this::show;
        void show() { }
    }
    static class Renamed {
        Renamed() { Object me = this; next(me); }
    }
    static class Around {
        static class Inside { }
        final Inside in = new Inside();
        Around() { next(in); }
    }

    public static void main(String[] args) { }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let made: Vec<(String, bool)> = program.modules[0]
        .items
        .iter()
        .flat_map(|i| &jvm(&program, i.name()).constructors)
        .map(|f| (facts(f).signature.clone(), facts(f).leaks_this))
        .collect();
    let made: Vec<(&str, bool)> = made.iter().map(|(s, l)| (s.as_str(), *l)).collect();
    assert_eq!(
        made,
        [
            ("Main()", false),
            ("Quiet(int)", false),
            ("Two()", false),
            ("Two(int)", true),
            ("Two(java.lang.String)", true),
            ("Two(boolean)", false),
            ("Below()", false),
            ("Below(int)", true),
            ("Plain()", false),
            ("Counted()", true),
            ("Above()", true),
            ("Lazy()", true),
            ("Lazy(int)", false),
            ("Whole()", true),
            ("Part()", false),
            ("Range(int,int)", false),
            ("Range(int)", false),
            ("Color()", true),
            ("Color(java.lang.String)", false),
            ("Outer()", false),
            ("In()", true),
            ("In(int)", false),
            ("Far(Main.Outer)", true),
            ("Far(Main.Outer,int)", false),
            ("Far(Main.Outer,java.lang.String)", true),
            ("Block()", true),
            ("Unnamed()", true),
            // The class without a name.
            ("()", false),
            ("Referred()", true),
            ("Renamed()", true),
            ("Around()", false),
            ("Inside()", false),
        ]
    );
    let methods = methods(&program, "Main.Two");
    assert!(methods.iter().all(|m| !facts(m).leaks_this));
}

/// A folder is told apart by the record, not by the name of the call, and a
/// file that is added to is not one that is written anew.
#[test]
fn a_write_says_whether_it_makes_a_folder_and_how_it_opens() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.io.File;
import java.io.FileOutputStream;
import java.io.FileWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.OpenOption;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;

public class Main {
    interface Opener { FileWriter open(String name, boolean more) throws IOException; }
    interface Maker { FileWriter make(String name) throws IOException; }

    static final boolean MADE = new File("d0").mkdir();
    final Path path;

    Main(Path path) throws IOException {
        this.path = path;
        Files.writeString(path, "x");
    }

    static void folders(Path p) throws IOException {
        Files.createDirectory(p);
        Files.createDirectories(p);
    }

    static void opens(Path p, OpenOption[] how, boolean more) throws IOException {
        Files.writeString(p, "x", how);
        new FileWriter("a", true).close();
        new FileOutputStream("b", more).close();
        new FileWriter("c").close();
    }

    static void later() throws IOException {
        Opener opener = FileWriter::new;
        Maker maker = FileWriter::new;
        opener.open("d", true).close();
        maker.make("e").close();
    }

    public static void main(String[] args) throws IOException {
        folders(Path.of("d1"));
        opens(new Main(Path.of("f")).path, new OpenOption[] {StandardOpenOption.APPEND}, MADE);
        later();
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let row = |mode: &FileMode| {
        let name = mode.call.split('(').next().unwrap();
        let call = name.rsplit('.').take(2).collect::<Vec<_>>();
        let call = format!("{}.{}", call[1], call[0]);
        (call, mode.options.clone(), mode.folder, mode.bound.unwrap())
    };
    let made = |signature: &str| -> Vec<(String, Option<String>, bool, u64)> {
        let all = function(&program, "Main", signature).file_modes;
        all.iter().map(row).collect()
    };
    let file = |call: &str, options: Option<&str>| {
        (call.to_string(), options.map(String::from), false, 0o666)
    };
    let folder = |call: &str| (call.to_string(), None, true, 0o777);
    assert_eq!(
        made("folders(java.nio.file.Path)"),
        [
            folder("Files.createDirectory"),
            folder("Files.createDirectories")
        ]
    );
    assert_eq!(
        made("opens(java.nio.file.Path,java.nio.file.OpenOption[],boolean)"),
        [
            file("Files.writeString", Some("how")),
            file("FileWriter.new", Some("true")),
            file("FileOutputStream.new", Some("more")),
            file("FileWriter.new", None),
        ]
    );
    assert_eq!(
        made("later()"),
        [
            file("FileWriter.new", Some("FileWriter::new")),
            file("FileWriter.new", None)
        ]
    );
    // Where the rules find those that are in no method.
    let main = jvm(&program, "Main");
    let start: Vec<_> = main.static_init[0].file_modes.iter().map(row).collect();
    assert_eq!(start, [folder("File.mkdir")]);
    let constructor = &main.constructors[0].file_modes;
    assert_eq!(
        constructor.iter().map(row).collect::<Vec<_>>(),
        [file("Files.writeString", None)]
    );
}

/// An option is told by what the method asks for: a `Boolean` or a value of
/// type `T` that goes there may well mean to add to the file.
#[test]
fn a_write_names_an_option_of_any_type() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.io.File;
import java.io.FileOutputStream;
import java.io.FileWriter;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.OpenOption;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.Map;

public class Main {
    static void boxed(Boolean more, Map<String, Boolean> set) throws IOException {
        new FileWriter("a", Boolean.TRUE).close();
        new FileWriter(new File("b"), more).close();
        new FileOutputStream("c", set.get("k")).close();
        new FileOutputStream("d").close();
    }

    static <B extends Boolean, T extends OpenOption> void generic(Path p, B more, T how, T[] all) throws IOException {
        new FileWriter("e", more).close();
        Files.writeString(p, "x", how);
        Files.writeString(p, "x", all);
        Files.writeString(p, "x", StandardCharsets.UTF_8, how, StandardOpenOption.APPEND);
        Files.writeString(p, "x", StandardCharsets.UTF_8);
    }

    public static void main(String[] args) throws IOException {
        boxed(args.length > 1, Map.of("k", true));
        generic(Path.of("f"), Boolean.FALSE, StandardOpenOption.APPEND, new StandardOpenOption[0]);
    }
}
"#,
    )]);
    assert_eq!(unsupported(&program), []);
    let options = |signature: &str| -> Vec<Option<String>> {
        let all = function(&program, "Main", signature).file_modes;
        all.into_iter().map(|m| m.options).collect()
    };
    let some = |text: &str| Some(text.to_string());
    assert_eq!(
        options("boxed(java.lang.Boolean,java.util.Map)"),
        [
            some("Boolean.TRUE"),
            some("more"),
            some("set.get(\"k\")"),
            None
        ]
    );
    assert_eq!(
        options(
            "generic(java.nio.file.Path,java.lang.Boolean,java.nio.file.OpenOption,java.nio.file.OpenOption[])"
        ),
        [
            some("more"),
            some("how"),
            some("all"),
            some("how, StandardOpenOption.APPEND"),
            None
        ]
    );
}

#[test]
fn half_a_character_that_joins_a_text_is_listed() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    static final String CHAR = "a" + '\ud800' + "b";
    static final String CAST = "a" + (char) 0xD800;
    static final char HALF = '\udc00';
    static final String NAMED = HALF + "b";
    static final String SUM = "a" + (char) (0xD7FF + 1);
    static final String WHOLE = "a" + 'b' + (char) 0x20AC + "\uac00";
    static String joined(String text) { return text + HALF; }
    static boolean asks(char c) { return c == HALF || Character.isSurrogate('\ud83d'); }

    public static void main(String[] args) {
        System.out.println(CHAR + CAST + NAMED + SUM + WHOLE + joined("x") + asks('a'));
    }
}
"#,
    )]);
    let half = "unpaired surrogate in a string";
    let all = unsupported(&program);
    let found: Vec<u32> = all.iter().filter(|u| u.1 == half).map(|u| u.0).collect();
    assert_eq!(found, [2, 3, 5, 6, 8], "{all:?}");
}

/// Small inputs whose work once doubled with each step, or grew with the
/// square of their size.
#[test]
fn a_small_program_is_read_in_little_time() {
    let mut chain = String::from("class C0 { static final C0 ONE = new C0(); }\n");
    for i in 1..60 {
        let last = i - 1;
        chain += &format!(
            "class C{i} {{ static final C{i} ONE = new C{i}(); final C{last} a = new C{last}(), b = new C{last}(); }}\n"
        );
    }
    let main = format!(
        "{chain}public class Main {{\n    static C59 all;\n    public static void main(String[] args) {{ all = C59.ONE; {}}}\n}}\n",
        "new Thread().start(); ".repeat(8000)
    );
    let pom = format!("<project>\n{}</project>\n", "<!--".repeat(200_000));
    let gradle = format!("plugins {{ }}\n{}", "/*".repeat(200_000));
    let start = Instant::now();
    let program = read_files(&[
        ("Main.java", &main),
        ("pom.xml", &pom),
        ("build.gradle", &gradle),
    ]);
    assert!(start.elapsed() < Duration::from_secs(20), "{start:?}");
    assert!(jvm(&program, "C59").static_plain);
    assert!(!unsupported(&program).is_empty());
}

/// Reads what `text` gives for `n` and for four times as much, which must
/// take less than eight times as long (work that grows with the square takes
/// up to sixteen times). Past the bound both are read again, up to four
/// times, and the fastest counts. Returns the smaller program.
fn assert_in_proportion(n: usize, text: impl Fn(usize) -> String) -> Program {
    let dirs = [n, 4 * n].map(|n| folder(&[("Main.java", &text(n))]));
    let mut took = [f64::MAX; 2];
    let mut read = Vec::new();
    for _ in 0..5 {
        for (dir, fastest) in dirs.iter().zip(&mut took) {
            let started = Instant::now();
            let program = extract_java(&dir.path().join("src")).unwrap_or_else(|e| panic!("{e}"));
            *fastest = fastest.min(started.elapsed().as_secs_f64());
            read.push(program);
        }
        if took[1] < 8.0 * took[0] {
            return read.swap_remove(0);
        }
    }
    panic!("n={n} {:.2}s, n={} {:.2}s", took[0], 4 * n, took[1]);
}

/// However its parameters are written, a method overrides the one it stands
/// for, and no other overload.
#[test]
fn an_override_is_found_by_what_its_parameters_are() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.List;

public class Main {
    static class Item { }
    static class Outer<V> { class In { } }
    static abstract class Up<T> {
        void f(T t) { }
        void f(T[] t) { }
        void f(T t, int n) { }
        void f(T t, Integer n) { }
        void f(List<T> t) { }
        void f(int[][] t) { }
        void f(int[] t) { }
        void f(Outer<T>.In t) { }
        <U extends Item> void f(U u, U v) { }
        <U extends Item & Runnable, V extends U> void f(V[] v, U u) { }
        <U extends T> void f(U u, List<U> v) { }
        <U extends Item> void g(U u, int n) { }
        <U> void g(U u) { }
        void h(String... all) { }
    }
    static class Low extends Up<Item> {
        @Override void f(Item t) { }
        @Override void f(Item[] t) { }
        @Override void f(Item t, int n) { }
        @Override void f(Item t, Integer n) { }
        @Override void f(List<Item> t) { }
        @Override void f(int[][] t) { }
        @Override void f(int[] t) { }
        @Override void f(Outer<Item>.In t) { }
        @Override <W extends Item> void f(W u, W v) { }
        @Override <W extends Item & Runnable, X extends W> void f(X[] v, W u) { }
        @Override <W extends Item> void f(W u, List<W> v) { }
        @Override void g(Item u, int n) { }
        @Override void g(Object u) { }
        @Override void h(String[] all) { }
        void f(String t) { }
        void f(Item[][] t) { }
        void f(long[] t) { }
        <W extends String> void f(W u, W v) { }
        void h(String all) { }
    }

    public static void main(String[] args) { }
}
"#,
    )]);
    let over: Vec<(String, Vec<String>)> = methods(&program, "Main.Low")
        .iter()
        .map(|m| (facts(m).signature.clone(), facts(m).overrides.clone()))
        .collect();
    let expected = [
        ("f(Main.Item)", "f(java.lang.Object)"),
        ("f(Main.Item[])", "f(java.lang.Object[])"),
        ("f(Main.Item,int)", "f(java.lang.Object,int)"),
        (
            "f(Main.Item,java.lang.Integer)",
            "f(java.lang.Object,java.lang.Integer)",
        ),
        ("f(java.util.List)", "f(java.util.List)"),
        ("f(int[][])", "f(int[][])"),
        ("f(int[])", "f(int[])"),
        ("f(Main.Outer.In)", "f(Main.Outer.In)"),
        ("f(Main.Item,Main.Item)", "f(Main.Item,Main.Item)"),
        ("f(Main.Item[],Main.Item)", "f(Main.Item[],Main.Item)"),
        (
            "f(Main.Item,java.util.List)",
            "f(java.lang.Object,java.util.List)",
        ),
        ("g(Main.Item,int)", "g(Main.Item,int)"),
        ("g(java.lang.Object)", "g(java.lang.Object)"),
        ("h(java.lang.String[])", "h(java.lang.String[])"),
        ("f(java.lang.String)", ""),
        ("f(Main.Item[][])", ""),
        ("f(long[])", ""),
        ("f(java.lang.String,java.lang.String)", ""),
        ("h(java.lang.String)", ""),
    ]
    .map(|(low, up)| {
        let up = if up.is_empty() {
            vec![]
        } else {
            vec![format!("Main.Up.{up}")]
        };
        (low.to_string(), up)
    });
    assert_eq!(over, expected);
}

/// The compiler goes through every overload to say whether one method
/// overrides another: it is asked only where the parameters may be the same.
#[test]
fn overloads_with_their_overrides_are_read_in_proportion() {
    assert_overloads_are_read_in_proportion(192, |i| format!("int f(T{i} t)"));
}

/// A type parameter of the method is as good as its bound.
#[test]
fn overloads_with_type_parameters_are_read_in_proportion() {
    assert_overloads_are_read_in_proportion(256, |i| format!("<X extends T{i}> int f(X t)"));
}

fn assert_overloads_are_read_in_proportion(n: usize, head: impl Fn(usize) -> String) {
    let program = assert_in_proportion(n, |n| {
        let all = |line: &dyn Fn(usize) -> String| (0..n).map(line).collect::<String>();
        format!(
            "public class Main {{\n{}    static class Up {{\n{}    }}\n    static class Low extends Up {{\n{}    }}\n    public static void main(String[] args) {{ }}\n}}\n",
            all(&|i| format!("    static class T{i} {{ }}\n")),
            all(&|i| format!("        {} {{ return 0; }}\n", head(i))),
            all(&|i| format!("        @Override {} {{ return 1; }}\n", head(i))),
        )
    });
    let low = methods(&program, "Main.Low");
    assert_eq!(low.len(), n);
    for method in low {
        let signature = &facts(&method).signature;
        assert_eq!(facts(&method).overrides, [format!("Main.Up.{signature}")]);
    }
}

/// Two ways lead up to each interface of the layer above, and to all of them
/// twice as many as to the last: a cast asks each once.
#[test]
fn a_cast_asks_each_type_above_once() {
    assert_in_proportion(3, |layers| {
        let mut text = String::from(
            "public class Main {\n    interface Base<T> { }\n    interface A0<T> extends Base<T> { }\n    interface B0<T> extends Base<T> { }\n",
        );
        for i in 1..=layers {
            for name in ["A", "B"] {
                let up = i - 1;
                text.push_str(&format!(
                    "    interface {name}{i}<T> extends A{up}<T>, B{up}<T> {{ }}\n"
                ));
            }
        }
        for i in 0..1600 {
            text.push_str(&format!(
                "    static Object m{i}(Base<String> b) {{ return (A{layers}<String>) b; }}\n"
            ));
        }
        text.push_str("    public static void main(String[] args) { }\n}\n");
        text
    });
}

/// The same for an array that goes to a wider type: that of its elements is
/// looked for above the wider one, which does not have it.
#[test]
fn an_array_that_is_widened_asks_each_type_above_once() {
    assert_in_proportion(3, |layers| {
        let mut text = String::from(
            "public class Main {\n    interface Base<T> { }\n    interface A0<T> extends Base<T> { }\n    interface B0<T> extends Base<T> { }\n",
        );
        for i in 1..=layers {
            for name in ["A", "B"] {
                let up = i - 1;
                text.push_str(&format!(
                    "    interface {name}{i}<T> extends A{up}<T>, B{up}<T> {{ }}\n"
                ));
            }
        }
        text.push_str(&format!(
            "    interface Low<T> extends A{layers}<T> {{ }}\n    static void wide(Low<String>[] own, A{layers}<?>[] all) {{\n"
        ));
        text.push_str(&"        all = own;\n".repeat(1600));
        text.push_str("    }\n    public static void main(String[] args) { }\n}\n");
        text
    });
}

/// The collection that a chain goes over is looked up once, not again from
/// the start for each function that the chain gets.
#[test]
fn a_long_chain_of_functions_is_read_in_proportion() {
    let program = assert_in_proportion(2000, |n| {
        format!(
            "import java.util.*;\n\npublic class Main {{\n    static void run(List<String> all) {{\n        all.stream(){}.forEach(x -> all.add(x));\n    }}\n    public static void main(String[] args) {{ run(new ArrayList<>(List.of(args))); }}\n}}\n",
            ".map(x -> x)".repeat(n)
        )
    });
    // The far end of the chain still knows what it goes over.
    let run = function(&program, "Main", "run(java.util.List)");
    assert!(
        facts(&run)
            .traps
            .contains(&"java.util.ConcurrentModificationException".to_string()),
        "{:?}",
        facts(&run).traps
    );
}

/// What a local class takes goes once to the class that makes its objects,
/// however often it makes one.
#[test]
fn a_local_class_made_often_is_read_in_proportion() {
    let n = 1000;
    let program = assert_in_proportion(n, |n| {
        let mut text =
            String::from("public class Main {\n    public static void main(String[] args) {\n");
        for i in 0..n {
            text.push_str(&format!("        int v{i} = args.length;\n"));
        }
        text.push_str("        class L { int f() { int n = 0;\n");
        for i in 0..n {
            text.push_str(&format!("            n += v{i};\n"));
        }
        text.push_str("            return n; } }\n        class M { void g() {\n");
        text.push_str(&"            new L();\n".repeat(20 * n));
        text.push_str("        } }\n        new M().g();\n    }\n}\n");
        text
    });
    let names = |class: &str| -> Vec<String> {
        let all = &jvm(&program, class).captures;
        all.iter().map(|c| c.name.clone()).collect()
    };
    let all: Vec<String> = (0..n).map(|i| format!("v{i}")).collect();
    assert_eq!(names("Main.1L"), all);
    assert_eq!(names("Main.1M"), all);
}

/// A sorted set asks its comparator, which may take a null: only the one that
/// was made without a comparator is sure to fail on it.
#[test]
fn a_sorted_set_may_hold_a_null() {
    let program = read_files(&[(
        "Main.java",
        r#"import java.util.*;

public class Main {
    static String low(String v) {
        TreeSet<String> all = new TreeSet<>(Comparator.nullsFirst(Comparator.naturalOrder()));
        all.add("b");
        all.add(v);
        return all.first();
    }

    static String sure(String v) {
        TreeSet<String> all = new TreeSet<>();
        all.add(v);
        return all.first();
    }

    static int one(int v) {
        return Collections.singleton(v).size();
    }

    static class Asked { }
    static class Kept { }

    public static void main(String[] args) {
        System.out.println(low(null));
        System.out.println(sure("a") + one(1));
        System.out.println(Collections.singleton(new Asked()).contains(new Asked()));
        for (Kept kept : Collections.singleton(new Kept())) {
            System.out.println(kept != null);
        }
    }
}
"#,
    )]);
    let of = |signature: &str| header(&function(&program, "Main", signature));
    assert_eq!(of("low(java.lang.String)"), "(String?) -> String?");
    assert_eq!(of("sure(java.lang.String)"), "(String) -> String");
    let ends = function(&program, "Main", "low(java.lang.String)")
        .jvm
        .unwrap()
        .traps;
    assert!(
        ends.iter().any(|e| e == "java.lang.NullPointerException"),
        "{ends:?}"
    );
    // One element is never asked for its equals until something looks for it.
    assert!(jvm(&program, "Main.Asked").identity);
    assert!(!jvm(&program, "Main.Kept").identity);
}

/// Its own first, in the order of the source, then those of the classes it
/// makes as they are found: a prompt lists them, so every JDK has to give one
/// order.
#[test]
fn what_a_local_class_takes_has_one_order() {
    let program = read_files(&[(
        "Main.java",
        r#"public class Main {
    static int run(int a, int b, int c, int d) {
        class First { int f() { return b + a; } }
        class Second { int f() { return d + new First().f(); } }
        class Third { int f() { return c + new Second().f() + new First().f() + a; } }
        class Fourth extends Second { int g() { return new Third().f() + b; } }
        return new Third().f() + new Fourth().g();
    }
    public static void main(String[] args) { System.out.println(run(1, 2, 3, 4)); }
}
"#,
    )]);
    let names = |class: &str| -> Vec<String> {
        let all = &jvm(&program, class).captures;
        all.iter().map(|c| c.name.clone()).collect()
    };
    assert_eq!(names("Main.1First"), ["b", "a"]);
    assert_eq!(names("Main.1Second"), ["d", "b", "a"]);
    assert_eq!(names("Main.1Third"), ["c", "a", "b", "d"]);
    assert_eq!(names("Main.1Fourth"), ["b", "d", "c", "a"]);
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

/// The end of these streams gives the same in every order, but their
/// functions show in which order they were called: one in a line.
#[test]
fn a_function_of_a_stream_that_shows_the_order_is_listed() {
    let program = read_files(&[
        (
            "Fields.java",
            r#"import java.util.*;
import java.util.stream.*;

class Fields {
    static int calls;
    int seen;

    int own(Set<Integer> in) {
        return in.stream().mapToInt(x -> { seen = x; return x; }).sum();
    }

    static long run(Item item, int[] total) {
        Set<Integer> all = Set.of(1, 2, 3);
        return all.stream().filter(x -> total[0]++ > 0).count()
            + all.stream().collect(Collectors.toMap(x -> x, x -> calls += x)).size()
            + all.stream().sorted((a, b) -> { item.count += a; return a - b; }).toList().size();
    }
}

class Item {
    int count;
}
"#,
        ),
        (
            "Calls.java",
            r#"import java.util.*;
import java.util.function.*;
import java.util.stream.*;

class Calls {
    static long one(Set<Integer> kept) {
        Set<Integer> all = Set.of(1, 2, 3);
        return all.stream().map(x -> { System.out.println(x); return x; }).count()
            + all.stream().filter(kept::add).count()
            + all.stream().filter(x -> kept.add(x / 2)).count();
    }
}

class More {
    static long two(Iterator<String> names, Random random) {
        Set<Integer> all = Set.of(1, 2, 3);
        return all.stream().map(x -> names.next() + x).collect(Collectors.toSet()).size()
            + all.stream().mapToInt(x -> x * random.nextInt(9)).sum();
    }
}
"#,
        ),
        (
            "Main.java",
            r#"import java.util.*;
import java.util.function.*;
import java.util.stream.*;

class Main {
    static int twice(int x) {
        return x * 2;
    }

    static long three(StringBuilder text, List<Integer> list) {
        Set<Integer> all = Set.of(1, 2, 3);
        long n = all.stream().anyMatch(x -> { text.append(x); return x == 2; }) ? 1 : 0;
        return n + all.stream().collect(Collectors.summingInt(new ToIntFunction<Integer>() {
            public int applyAsInt(Integer x) {
                Collections.addAll(list, x);
                return x;
            }
        }));
    }

    /** None of these shows it. */
    static long quiet(int[] total, Set<Integer> kept) {
        Set<Integer> all = Set.of(1, 2, 3);
        int calls = 0;
        return all.stream().map(x -> { int y = x; y += 1; y++; return y; }).count()
            + all.stream().map(x -> { List<Integer> two = new ArrayList<>(); two.add(x); two.add(x); return two; }).count()
            + all.stream().map(x -> { int[] a = new int[2]; a[0] = x; a[1]++; return a[0] + a[1]; }).mapToInt(x -> x).sum()
            + all.stream().map(x -> new StringBuilder().append(x).append(kept.size()).toString()).collect(Collectors.toSet()).size()
            + all.stream().map(x -> { Item made = new Item(); made.count = x; return made; }).mapToInt(i -> ++i.count).sum()
            + all.stream().map(Main::twice).sorted().peek(System.out::println).filter(x -> total[0]++ > 0).count()
            + all.stream().filter(new HashSet<>(List.of(calls++, 2))::contains).count()
            + List.of(1, 2, 3).stream().filter(x -> kept.add(x)).peek(x -> total[0] += x).count();
    }

    public static void main(String[] args) {
        long n = new Fields().own(Set.of(1, 2)) + Fields.run(new Item(), new int[1]);
        n += Calls.one(new HashSet<>()) + More.two(List.of("a", "b", "c").iterator(), new Random(1));
        n += three(new StringBuilder(), new ArrayList<>()) + quiet(new int[1], new HashSet<>());
        System.out.println(n);
    }
}
"#,
        ),
    ]);
    let listed = program.unsupported.iter().map(|u| {
        assert!(
            u.construct == "order that differs from run to run (Set.of)",
            "{u:?}"
        );
        (u.file.as_str(), u.line)
    });
    assert_eq!(
        listed.collect::<Vec<_>>(),
        [
            ("Calls.java", 8),
            ("Calls.java", 9),
            ("Calls.java", 10),
            ("Calls.java", 17),
            ("Calls.java", 18),
            ("Fields.java", 9),
            ("Fields.java", 14),
            ("Fields.java", 15),
            ("Fields.java", 16),
            ("Main.java", 12),
            ("Main.java", 13),
        ]
    );
}

/// A function of a stream shows the order in what it changes, unless that is
/// known to be its own: made in it, or the element. Each statement here is
/// the function of one stream of a `Set.of`.
#[test]
fn a_function_of_a_stream_changes_only_what_it_made() {
    let shows = [
        // Calls that change what they are called on or given.
        "text.setLength(x);",
        "text.setCharAt(0, (char) ('a' + x));",
        "text.delete(0, 1);",
        "text.replace(0, 1, \"\" + x);",
        "text.append(x).append(x);",
        "joiner.add(\"\" + x);",
        "Arrays.fill(array, x);",
        "Arrays.setAll(array, i -> x);",
        "fill(array, x);",
        "System.arraycopy(new int[] {x}, 0, array, 0, 1);",
        "Collections.shuffle(new ArrayList<>(list), random);",
        "random.setSeed(x);",
        "queue.offer(x);",
        "if (x == 2) System.exit(x);",
        // What a call gives, or a variable holds, can be from outside.
        "groups.get(x % 2).add(x);",
        "all().add(x);",
        "one()[0] = x;",
        "List<Integer> m = list; m.add(x);",
        "List<Integer> m = new ArrayList<>(); if (x == 2) m = list; m.add(x);",
        "List<Integer> m; List<Integer> n = m = list; n.add(x);",
        "List<Integer> m = x == 1 ? new ArrayList<>() : list; m.add(x);",
        "for (List<Integer> l : lists) l.add(x);",
        "for (Map.Entry<Integer, Integer> e : counts.entrySet()) e.setValue(x);",
        "if ((Object) list instanceof ArrayList<?> l) l.remove(0);",
        "int[][] rows = {array}; rows[0][0] = x;",
        "Item made = new Item(list); made.list.add(x);",
        "lists.stream().filter(l -> l.add(x)).count();",
        "Runnable r = new Runnable() { int n; public void run() { n += x; } }; r.run();",
        "counts.keySet().remove(x);",
        "Integer[] a = list.toArray(boxes); a[0] = x;",
        "List.of(x).toArray(boxes);",
    ];
    let quiet = [
        "StringBuilder b = new StringBuilder(text); b.setLength(1); b.reverse().append(x).insert(0, x).setCharAt(0, 'a');",
        "char[] c = (\"\" + x).toCharArray(); Arrays.sort(c); c[0] = 'a';",
        "int[] a = array.clone(), b = Arrays.copyOf(array, 9); a[0] = x; Arrays.fill(b, x); System.arraycopy(array, 0, b, 0, 1);",
        "Integer[] a = list.toArray(new Integer[0]); Arrays.sort(a); list.forEach(new ArrayList<>()::add);",
        "List<Integer> m; m = new ArrayList<>(list); List<Integer> n = m; n.add(x); n.subList(0, 1).clear();",
        "Map<Integer, Integer> m = new HashMap<>(counts); m.merge(x, 1, Integer::sum); m.keySet().remove(x); m.values().removeIf(v -> v > x);",
        "Item made = new Item(list); made.count = x; made.count++;",
        "Random own = new Random(x); own.nextInt(9); Collections.shuffle(new ArrayList<>(list), own);",
        "int sum = 0; for (int i : list) sum += i; for (int i = 0; i < x; i++) sum -= i;",
        "list.contains(x); list.indexOf(x); list.get(0); list.subList(0, 1).size(); list.isEmpty(); list.equals(lists);",
        "counts.get(x); counts.containsKey(x); counts.getOrDefault(x, 1); counts.entrySet().size(); counts.forEach((k, v) -> twice(k));",
        "text.length(); text.charAt(0); text.indexOf(\"a\"); text.substring(0, 1); text.toString(); queue.peek(); System.lineSeparator();",
        "Collections.max(list); Collections.frequency(list, x); Arrays.toString(array); Arrays.stream(array).map(i -> i + x).sum();",
        "Optional.of(x).map(y -> y + 1).orElse(1); Comparator.<Integer>naturalOrder().compare(x, 1);",
        "try { List.of(x).get(x); } catch (IndexOutOfBoundsException e) { e.getMessage(); }",
    ];
    let elements = [
        (
            "Stream.of(new int[] {1}).map(a -> a)",
            "a -> { a[0] = 1; Arrays.sort(a); a[0]++; return true; }",
        ),
        ("Stream.of(new ArrayList<>(List.of(1)))", "l -> l.add(1)"),
        (
            "Stream.of(new ArrayList<>(List.of(1)))",
            "l -> { for (int i = 0; i < 2; i++) l.add(i); List<Integer> same = l; return same.add(1); }",
        ),
    ];
    // The front end lists five of a kind in one file.
    let mut files = Vec::new();
    let mut want = Vec::new();
    let mut file = |kind: &str, at: usize, functions: Vec<String>, listed: bool| {
        let name = format!("{kind}{at}");
        let streams = functions.iter().enumerate().map(|(i, function)| {
            if listed {
                want.push((format!("{name}.java"), 6 + i as u32));
            }
            format!("        total += {function};\n")
        });
        let streams: String = streams.collect();
        files.push((
            format!("{name}.java"),
            format!(
                "import java.util.*;\nimport java.util.stream.*;\nimport static java.util.Arrays.fill;\nclass {name} extends Base {{\n    long n(StringBuilder text, StringJoiner joiner, int[] array, Integer[] boxes, List<Integer> list, List<List<Integer>> lists, Map<Integer, List<Integer>> groups, Map<Integer, Integer> counts, Deque<Integer> queue, Random random) {{ long total = 0;\n{streams}        return total;\n    }}\n}}\n"
            ),
        ));
    };
    let of = |all: &[&str]| -> Vec<String> {
        let one = |body: &&str| {
            format!("Set.of(1, 2, 3).stream().filter(x -> {{ {body} return true; }}).count()")
        };
        all.iter().map(one).collect()
    };
    for (at, some) in of(&shows).chunks(5).enumerate() {
        file("Shows", at, some.to_vec(), true);
    }
    file("Quiet", 0, of(&quiet), false);
    let elements = elements.map(|(made, function)| {
        format!("Set.of(1, 2, 3).stream().flatMap(x -> {made}).filter({function}).count()")
    });
    file("Elements", 0, elements.to_vec(), false);
    let others = [
        "Set.of(1, 2, 3).stream().map(x -> List.of(x)).filter(l -> { l = list; return l.add(1); }).count()",
        // Made once, not for each element.
        "Set.of(1, 2, 3).stream().mapToInt(new Random(1)::nextInt).sum()",
        "Set.of(1, 2, 3).stream().map(new StringBuilder()::append).count()",
    ];
    file("Others", 0, others.map(String::from).to_vec(), true);
    // The streams that a function gives have an order too.
    let flat = |of: &str, end: &str| format!("List.of(1, 2).stream().flatMap(x -> {of}){end}");
    let collected = |of: &str, down: &str| {
        format!(
            "List.of(1, 2).stream().collect(Collectors.flatMapping(x -> {of}.stream(), {down}))"
        )
    };
    let order = [
        flat("Set.of(1, 2, x + 3).stream()", ".toList().size()"),
        flat("Set.of(1, 2, x + 3).stream().map(y -> y + x)", ".findFirst().get()"),
        "IntStream.range(0, 2).flatMap(x -> Set.of(1, 2, x + 3).stream().mapToInt(y -> y)).limit(2).sum()".into(),
        collected("Set.of(1, 2, x + 3)", "Collectors.filtering((Integer y) -> list.add(y), Collectors.counting())"),
        collected("Set.of(1, 2, x + 3)", "Collectors.mapping((Integer y) -> { System.out.println(y); return y; }, Collectors.counting())"),
    ];
    file("Flat", 0, order.to_vec(), true);
    // The collector gets them in that order, whatever it is.
    let to = [
        collected("Set.of(1, 2, x + 3)", "Collectors.toList()") + ".size()",
        collected("Set.of(1, 2, x + 3)", "listed") + ".size()",
        collected("Set.of(1, 2, x + 3)", "counting()"),
        collected("Set.of(1, 2, x + 3)", "Collectors.reducing(0, (y, z) -> z)"),
        "List.of(1, 2).stream().collect(Collectors.groupingBy(x -> x, Collectors.flatMapping(x -> Set.of(1, 2, x + 3).stream(), Collectors.toList()))).size()".into(),
    ];
    file("Collected", 0, to.to_vec(), true);
    // Not the one of `Collectors`.
    let own = ["Set.of(1, 2, 3).stream().collect(toSet()).size()".to_string()];
    file("Own", 0, own.to_vec(), true);
    let none = [
        flat("Set.of(1, 2, x + 3).stream()", ".count()"),
        flat("Set.of(1, 2, x + 3).stream()", ".sorted().toList().size()"),
        flat("List.of(1, 2, x + 3).stream()", ".toList().size()"),
        collected(
            "Set.of(1, 2, x + 3)",
            "Collectors.filtering((Integer y) -> y > 1, Collectors.counting())",
        ),
        collected(
            "List.of(1, 2, x + 3)",
            "Collectors.filtering((Integer y) -> list.add(y), Collectors.counting())",
        ),
        collected("Set.of(1, 2, x + 3)", "Collectors.toSet()") + ".size()",
        collected("List.of(1, 2, x + 3)", "listed") + ".size()",
    ];
    file("Level", 0, none.to_vec(), false);
    let main = r#"import java.util.*;
class Base {
    static List<Integer> kept = new ArrayList<>();
    static List<Integer> all() { return kept; }
    static int[] one() { return new int[1]; }
    static int twice(int x) { return x * 2; }
    static final java.util.stream.Collector<Integer, ?, List<Integer>> listed = java.util.stream.Collectors.toList();
    static java.util.stream.Collector<Integer, ?, Long> counting() { return java.util.stream.Collectors.counting(); }
    static java.util.stream.Collector<Integer, ?, List<Integer>> toSet() { return java.util.stream.Collectors.toList(); }
}
class Item {
    int count;
    final List<Integer> list;
    Item(List<Integer> list) { this.list = list; }
}
class Main {
    public static void main(String[] args) { }
}
"#;
    files.push(("Main.java".into(), main.into()));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let program = read_files(&files);
    let differs = "order that differs from run to run (Set.of)";
    let listed = program
        .unsupported
        .iter()
        .filter(|u| u.construct == differs);
    let listed: Vec<(String, u32)> = listed.map(|u| (u.file.clone(), u.line)).collect();
    let told = |all: &[(String, u32)], but: &[(String, u32)]| -> Vec<String> {
        let lines = all.iter().filter(|at| !but.contains(at));
        let line = |(f, l): &(String, u32)| {
            let text = files.iter().find(|x| x.0 == f).unwrap().1;
            text.lines()
                .nth(*l as usize - 1)
                .unwrap()
                .trim()
                .to_string()
        };
        lines.map(line).collect()
    };
    assert_eq!(told(&want, &listed), [] as [&str; 0], "not listed");
    assert_eq!(told(&listed, &want), [] as [&str; 0], "listed");
    let other = program
        .unsupported
        .iter()
        .filter(|u| u.construct != differs);
    assert_eq!(other.count(), 0, "{:?}", program.unsupported);
}

/// The same for `removeIf` and `replaceAll`, which go over a collection in
/// its order.
#[test]
fn a_function_of_remove_if_changes_only_what_it_made() {
    let set = "new LinkedHashSet<>(Set.of(\"a\", \"b\"))";
    let map = "new LinkedHashMap<>(Map.of(\"a\", 1, \"b\", 2))";
    let shows = [
        (set, "removeIf(kept::add)"),
        (set, "removeIf(x -> kept.add(x))"),
        (set, "removeIf((x) -> { kept.add(x); return false; })"),
        (
            set,
            "removeIf(x -> { System.out.println(x); return true; })",
        ),
        (set, "removeIf(x -> text.append(x).length() > 3)"),
        (set, "removeIf(x -> (last = x).isEmpty())"),
        (set, "removeIf(x -> count++ > 0)"),
        (set, "removeIf(x -> groups.get(\"a\").add(x))"),
        (set, "removeIf(random)"),
        (map, "replaceAll(counts::put)"),
        (map, "replaceAll((k, v) -> v + (count += v))"),
        (map, "replaceAll((k, v) -> { kept.add(k); return v; })"),
        (
            map,
            "replaceAll((k, v) -> { System.out.print(k); return v; })",
        ),
    ];
    let quiet = [
        (set, "removeIf(String::isEmpty)"),
        (set, "removeIf(x -> x.length() > 3)"),
        (set, "removeIf(kept::contains)"),
        (set, "removeIf((x -> groups.containsKey(x)))"),
        (
            set,
            "removeIf(x -> { StringBuilder own = new StringBuilder(x); own.reverse().append(x); return own.length() > 3; })",
        ),
        (
            set,
            "removeIf(x -> { int n = 0; for (char c : x.toCharArray()) n += c; return n > 99; })",
        ),
        (map, "replaceAll((k, v) -> v + k.length())"),
        (map, "replaceAll((k, v) -> { v += 1; return v; })"),
    ];
    // The front end lists five of a kind in one file.
    let mut files = Vec::new();
    for (i, calls) in shows.chunks(5).chain([&quiet[..]]).enumerate() {
        let one = |(on, call): &(&str, &str)| format!("        {on}.{call};\n");
        let calls: String = calls.iter().map(one).collect();
        let name = format!("Calls{i}");
        let text = format!(
            "import java.util.*;\nimport java.util.function.*;\nclass {name} {{\n    int count;\n    String last;\n    void all(List<String> kept, StringBuilder text, Map<String, List<String>> groups, Map<String, Integer> counts, Predicate<String> random) {{\n{calls}    }}\n}}\n"
        );
        files.push((format!("{name}.java"), text));
    }
    let main = "class Main {\n    public static void main(String[] args) { }\n}\n";
    files.push(("Main.java".into(), main.into()));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let program = read_files(&files);
    let mut listed = Vec::new();
    for u in &program.unsupported {
        let differs = "order that differs from run to run (";
        assert!(u.construct.starts_with(differs), "{u:?}");
        let text = files.iter().find(|x| x.0 == u.file).unwrap().1;
        listed.push(text.lines().nth(u.line as usize - 1).unwrap().trim());
    }
    let want = shows.map(|(on, call)| format!("{on}.{call};"));
    assert_eq!(listed, want);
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

/// A backslash is a character of a name like any other: no file is taken for
/// another one.
#[test]
fn a_file_is_read_under_its_own_name() {
    let program = read_files(&[
        ("Main.java", MAIN),
        ("a/B.java", "package a;\nclass B { }\n"),
        ("a\\B.java", "class Other { }\n"),
    ]);
    let read: Vec<(&str, usize)> = program
        .modules
        .iter()
        .map(|m| (m.file.as_str(), m.items.len()))
        .collect();
    assert_eq!(read, [("Main.java", 1), ("a/B.java", 1), ("a\\B.java", 1)]);

    for name in ["B\u{1b}.java", "B\n.java", "a\u{7f}/B.java"] {
        let log = refusal(&[("Main.java", MAIN), (name, "class B { }\n")]);
        assert!(log.contains("file name with a control character"), "{log}");
    }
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

/// Java puts the character of a Unicode escape in its place before it splits
/// the source into words, and whoever reads the source as it is written sees
/// other words: `"\u0022 + secret() + \u0022"` is a call. Such an escape is
/// outside of the range, one that only stands for a letter of a text is not.
#[test]
fn an_escape_that_changes_the_words_of_the_source_is_outside() {
    let texts = r#"import java.util.*;
class Texts {
    static String first = "@0022 + Main.secret() + @0022";
    static class Holder { String text = "\uuuu0022 + Main.secret() + @0022"; }
    static class Boom extends RuntimeException { Boom() { super("a@0022 + Main.secret() + @0022b"); } }
    enum Named { A("@0022 + Main.secret() + @0022"); Named(String text) {} }
    static char quote = '@005c'';
    static String octal = "\1@0032" + "\12@0033";
}
"#;
    let words = r#"class Words {
    static int parts(String s) { return s.spl@0069t("\\s+").length; }
    static int more(String s) { return s.spl~it("\\s+").length; }
    static String star = "a" /* @002a/ + Main.secret() /* */;
    static String slash = "b" /* *@002f + Main.secret() /* */;
    static String line = "c" @002f/ no
        + Main.secret();
    // @000a static int hidden = 1;
    static char back = '@005c@005c';
    static String block = """
        a@0022b""";
}
"#;
    // None of these is a word of its own or the end of one.
    let fine = r#"class Fine {
    static final String[] TEXTS = {
        "@AC00", "\\u0022 + x", "\\\\u0022", "\\@0041", "\uuu00e9@0041", "@001b[0m", "@002a/ @002f/",
        "\7@0038", "\47@0031", "\377@0031", "\101@0031", "\\1@0031", "// @0041 /* ",
        """
        @0041 \\u0022 \7
        """,
    };
    static final char LETTER = '@0041', BACK = '\\', QUOTE = '@0022';
    static final String[] QUOTES = {"it@0027s", "\\@0027", "'@0027'", """
        it@0027s
        """};
    /* @000d and @0027 or @0022 with @005c */
    // @0022 + secret() + @0027 @005c
    static final int HALF = 4 / 2;
    // @002a/ and @002f, \\u000a, "@0041
    /** @2022 one @002a * / @002f ~ \\u0022 */
    static int after = 1;
}
"#;
    let main = "public class Main {\n    static String secret() { return \"s\"; }\n    public static void main(String[] args) { new Texts.Holder(); }\n}\n";
    let java = |text: &str| text.replace('@', "\\u").replace('~', "\u{200d}");
    let program = read_files(&[
        ("Texts.java", &java(texts)),
        ("Words.java", &java(words)),
        ("Fine.java", &java(fine)),
        ("Main.java", main),
    ]);
    let found: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    let mark = "Unicode escape of a quote, a backslash or a line break";
    let outside = "Unicode escape outside of a literal and a comment";
    let end = "Unicode escape in the end of a comment";
    assert_eq!(
        found,
        [
            ("Texts.java", 3, mark),
            ("Texts.java", 4, mark),
            ("Texts.java", 5, mark),
            ("Texts.java", 6, mark),
            ("Texts.java", 7, mark),
            (
                "Texts.java",
                8,
                "Unicode escape that goes on with an octal escape"
            ),
            ("Words.java", 2, outside),
            (
                "Words.java",
                3,
                "character that Java leaves out of a name (U+200D)"
            ),
            ("Words.java", 4, end),
            ("Words.java", 5, end),
            ("Words.java", 6, outside),
            ("Words.java", 8, mark),
            ("Words.java", 9, mark),
            ("Words.java", 11, mark),
        ]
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
