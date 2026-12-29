//! The Kotlin frontend (`frontends/kotlin`, issue #345). The skeleton rules
//! are those of Java, so what means the same has to have the same facts: the
//! twins below are a Java and a Kotlin program that do the same, and their
//! outlines are one text. The rest is what only Kotlin has, the constructs
//! it lists as unsupported and the folders it refuses. Needs `kotlinc` 2.5.0
//! and a JDK of 17 or later on `PATH`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustport::frontend_jvm::{
    check_kotlin_table, extract_java, extract_kotlin, extract_kotlin_from, extract_kotlin_within,
};
use rustport::ir::{
    Accessor, ClassField, Function, InitStep, Item, JvmKind, JvmType, Method, Program, Type,
    WildcardBound,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/kotlin")
        .join(name)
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
    extract_kotlin(&dir.path().join("src"))
        .unwrap_or_else(|e| panic!("{e}\n{}", e.log().unwrap_or_default()))
}

/// A program of one file, `Main.kt`.
fn read(text: &str) -> Program {
    read_files(&[("Main.kt", text)])
}

/// The frontend's own words for why it does not read a folder.
fn refusal(files: &[(&str, &str)]) -> String {
    refused(&folder(files).path().join("src"))
}

fn refused(src: &Path) -> String {
    let error = extract_kotlin(src).expect_err("the folder is refused");
    error.log().expect("the frontend says why").to_string()
}

fn unsupported(program: &Program) -> Vec<(u32, &str)> {
    let all = program.unsupported.iter();
    all.map(|u| (u.line, u.construct.as_str())).collect()
}

/// A type on one line: `?` behind what may be null.
fn shown(ty: &Type) -> String {
    let all = |types: &[Type]| types.iter().map(shown).collect::<Vec<_>>().join(", ");
    match ty {
        Type::Void => "void".into(),
        Type::Never => "never".into(),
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
            short(name)
        }
        Type::Named { name, args, .. } | Type::Runtime { name, args } => {
            format!("{}<{}>", short(name), all(args))
        }
        other => panic!("{other:?}"),
    }
}

/// `List` for `java.util.List`: the outlines name the packages of Kotlin
/// only, and the tests of signatures all.
fn short(name: &str) -> String {
    let rest = [
        "java.lang.",
        "java.util.function.",
        "java.util.",
        "java.io.",
    ];
    let rest = rest.iter().find_map(|p| name.strip_prefix(p));
    rest.filter(|r| !r.contains('.')).unwrap_or(name).into()
}

fn join(all: &[String]) -> String {
    let all: Vec<String> = all.iter().map(|n| short(n)).collect();
    all.join(" ")
}

/// Everything the rules know of a program beside its text, a line for each
/// type, field, step and function.
fn outline(program: &Program) -> String {
    let mut text = String::new();
    for item in program.modules.iter().flat_map(|m| &m.items) {
        outline_of(item, &mut text);
    }
    text
}

fn outline_of(item: &Item, text: &mut String) {
    let jvm = item.jvm().expect("a type of the JVM");
    let kind = match jvm.kind {
        JvmKind::Class => "class",
        JvmKind::Record => "record",
        JvmKind::Data => "data",
        JvmKind::Enum => "enum",
        JvmKind::Interface => "interface",
    };
    let _ = write!(text, "{kind} {}", item.name());
    let above = match item {
        Item::Class(c) => c.extends.iter().chain(&jvm.implements),
        _ => None.iter().chain(&jvm.implements),
    };
    let above: Vec<String> = above.map(shown).collect();
    if !above.is_empty() {
        let _ = write!(text, " : {}", above.join(", "));
    }
    flags(
        text,
        &[
            (jvm.file, "file"),
            (jvm.object, "object"),
            (jvm.changed, "changed"),
            (jvm.identity, "identity"),
            (jvm.lambda, "lambda"),
            (jvm.holds_outer, "holds_outer"),
            (jvm.anonymous, "anonymous"),
        ],
    );
    words(text, "of", &jvm.components);
    for taken in &jvm.captures {
        let set = if taken.changed { " changed" } else { "" };
        let _ = write!(text, " takes {}: {}{set}", taken.name, shown(&taken.ty));
    }
    text.push('\n');
    let fields = match item {
        Item::Class(c) => &c.fields,
        _ => &jvm.fields,
    };
    fields.iter().for_each(|f| field_line(f, text));
    for each in &jvm.constants {
        let source = each.source.lines().next().unwrap();
        let _ = writeln!(text, "  = {} {source}", each.name);
    }
    step_line(text, "static", &jvm.static_init);
    if !jvm.static_init.is_empty() {
        text.pop();
        flags(text, &[(jvm.static_plain, "plain")]);
        words(text, "raises", &jvm.static_raises);
        text.push('\n');
    }
    step_line(text, "each", &jvm.instance_init);
    jvm.constructors.iter().for_each(|f| function_line(f, text));
    match item {
        Item::Class(c) => c.methods.iter().for_each(|m| method_line(m, text)),
        Item::Interface(i) => i.methods.iter().for_each(|m| method_line(m, text)),
        other => panic!("{other:?}"),
    }
}

fn method_line(method: &Method, text: &mut String) {
    function_line(&method.function, text);
    if method.mutates_this {
        text.pop();
        text.push_str(" mutates\n");
    }
}

fn flags(text: &mut String, all: &[(bool, &str)]) {
    for (_, name) in all.iter().filter(|(is, _)| *is) {
        let _ = write!(text, " {name}");
    }
}

fn words(text: &mut String, name: &str, all: &[String]) {
    if !all.is_empty() {
        let _ = write!(text, " {name} {}", join(all));
    }
}

fn field_line(field: &ClassField, text: &mut String) {
    let _ = write!(text, "  .{}: {}", field.name, shown(&field.ty));
    if let Some(value) = &field.literal {
        let _ = write!(text, " = {value}");
    }
    flags(
        text,
        &[(field.is_static, "static"), (field.mutated, "mutated")],
    );
    text.push('\n');
}

fn step_line(text: &mut String, name: &str, all: &[InitStep]) {
    if !all.is_empty() {
        let fields = all.iter().map(|s| s.field.as_deref().unwrap_or("{}"));
        let _ = writeln!(text, "  {name}: {}", fields.collect::<Vec<_>>().join(" "));
    }
}

fn function_line(function: &Function, text: &mut String) {
    let jvm = function.jvm.as_ref().expect("a method of the JVM");
    let name = jvm.signature.split('(').next().unwrap();
    let params = function.params.iter();
    let params: Vec<String> = params
        .map(|p| format!("{}: {}", p.name, shown(&p.ty)))
        .collect();
    let returns = shown(&function.returns);
    let _ = write!(text, "  {name}({}) {returns}", params.join(", "));
    words(text, "raises", &function.raises);
    words(text, "traps", &jvm.traps);
    if let Some(property) = &jvm.property {
        let what = match property.kind {
            Accessor::Get => "gets",
            Accessor::Set => "sets",
        };
        let _ = write!(text, " {what} {}", property.name);
    }
    words(text, "fills", &jvm.sets);
    flags(
        text,
        &[
            (jvm.leaks_this, "leaks"),
            (jvm.implicit, "implicit"),
            (jvm.extension, "extension"),
            (jvm.overridden, "overridden"),
        ],
    );
    text.push('\n');
}

/// The type of this name; no test has two.
fn item<'a>(program: &'a Program, name: &str) -> &'a Item {
    let mut items = program.modules.iter().flat_map(|m| &m.items);
    items
        .find(|i| i.name() == name)
        .unwrap_or_else(|| panic!("no item {name}"))
}

fn jvm<'a>(program: &'a Program, name: &str) -> &'a JvmType {
    item(program, name).jvm().unwrap()
}

/// The lines of one type.
fn part(program: &Program, name: &str) -> String {
    let mut text = String::new();
    outline_of(item(program, name), &mut text);
    text
}

/// Reads `tests/fixtures/twins/<name>/java` and `../kotlin`. Each type has
/// to have the same outline but for the lines in `differ`, which are those
/// of Java and what Kotlin has in their place.
fn assert_twins(name: &str, differ: &[(&str, &str, &str)]) -> (Program, Program) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/twins")
        .join(name);
    let java = extract_java(&dir.join("java")).unwrap_or_else(|e| panic!("{name}: {e}"));
    let kotlin = extract_kotlin(&dir.join("kotlin")).unwrap_or_else(|e| panic!("{name}: {e}"));
    let names = |program: &Program| -> Vec<String> {
        let items = program.modules.iter().flat_map(|m| &m.items);
        let mut all: Vec<String> = items.map(|i| i.name().replace("MainKt", "Main")).collect();
        all.sort();
        all
    };
    assert_eq!(names(&java), names(&kotlin), "{name}");
    let mut left: Vec<_> = differ.iter().collect();
    for each in names(&java) {
        let of_java = part(&java, &each);
        // A file is a class without a constructor.
        let of_java = of_java
            .replace("class Main\n", "class Main file\n")
            .replace("  Main() void implicit\n", "");
        let of_kotlin = part(
            &kotlin,
            if each == "Main" {
                "MainKt"
            } else {
                each.as_str()
            },
        );
        let mut expected = String::new();
        for line in of_java.lines() {
            let at = left
                .iter()
                .position(|(of, java, _)| *of == each && *java == line);
            let line = at.map_or(line, |at| left.remove(at).2);
            expected.push_str(line);
            if !line.is_empty() {
                expected.push('\n');
            }
        }
        assert_eq!(
            of_kotlin.replace("MainKt", "Main"),
            expected,
            "{name}: {each}"
        );
    }
    assert!(left.is_empty(), "not there any more: {left:?}");
    (java, kotlin)
}

/// A primary constructor sets its properties itself, which Java writes out.
macro_rules! fills {
    ($class:literal, $param:literal, $name:literal) => {
        (
            $class,
            concat!("  ", $class, "(", $param, ") void"),
            concat!("  ", $class, "(", $param, ") void fills ", $name),
        )
    };
}

#[test]
fn a_call_ends_in_the_same_as_in_java() {
    let (_, kotlin) = assert_twins("ends", &[fills!("Row", "rank: i32", "rank")]);
    assert_eq!(unsupported(&kotlin), []);
    // Two of them by their own values: both frontends could be wrong alike.
    let main = part(&kotlin, "MainKt");
    for line in [
        "  unnoticed(all: i32[], i: i32) i32 traps ArrayIndexOutOfBoundsException",
        "  noticed(all: i32[], i: i32) i32 raises ArrayIndexOutOfBoundsException",
        "  parsed(text: String) i32 raises Bad",
        "  swallowed() void",
        "  ordered(rows: List<Row>) void raises Bad",
        "  removing(all: List<Box(i32)>) void traps ConcurrentModificationException",
    ] {
        assert!(main.lines().any(|l| l == line), "{line}\n{main}");
    }
}

#[test]
fn null_is_where_java_has_it() {
    let (_, kotlin) = assert_twins(
        "nulls",
        &[
            fills!("Fixed", "note: String?", "note"),
            fills!("Box", "held: T", "held"),
        ],
    );
    assert_eq!(unsupported(&kotlin), []);
    let shown = part(&kotlin, "NoText") + &part(&kotlin, "Early");
    assert_eq!(
        shown,
        "\
class NoText : Box<String?>
  NoText() void
class Early changed
  .before: String? mutated
  .name: String? mutated
  each: before name
  Early() void leaks implicit
  text() String?
"
    );
}

#[test]
fn what_changes_and_is_told_apart_is_the_same_as_in_java() {
    let (_, kotlin) = assert_twins(
        "state",
        &[
            fills!("InSet", "n: i32", "n"),
            fills!("Compared", "n: i32", "n"),
            fills!("Plain", "n: i32", "n"),
            fills!("Level", "weight: i32", "weight"),
            fills!("Square", "side: f64", "side"),
            // The body of a constructor is an `init` block, a step of its own.
            ("Built", "  .size: i32", "  .size: i32\n  each: {}"),
            ("Leaking", "  .ALL: List<Leaking> static", ""),
            (
                "Leaking",
                "  .name: String? mutated",
                "  .name: String? mutated\n  .ALL: List<Leaking> static",
            ),
            (
                "Leaking",
                "  Leaking() void leaks",
                "  each: {}\n  Leaking() void leaks implicit",
            ),
        ],
    );
    assert_eq!(unsupported(&kotlin), []);
}

/// The constructors of a program that give their object out, and those that
/// do not.
fn leaks(program: &Program) -> (Vec<&str>, Vec<&str>) {
    let items = program.modules.iter().flat_map(|m| &m.items);
    let all = items.flat_map(|i| &i.jvm().unwrap().constructors);
    let (mut out, mut kept) = (Vec::new(), Vec::new());
    for each in all.map(|f| f.jvm.as_ref().unwrap()) {
        let to = if each.leaks_this { &mut out } else { &mut kept };
        to.push(each.signature.as_str());
    }
    (out, kept)
}

/// It calls a method of its own, hands itself on, or the constructor it
/// calls first does.
#[test]
fn a_constructor_gives_the_object_out_where_java_does() {
    let (java, kotlin) = assert_twins(
        "leaks",
        &[
            // The value that a property is declared with is a step of its own.
            (
                "Later",
                "  .read: IntSupplier? mutated",
                "  .read: IntSupplier? mutated\n  each: n",
            ),
        ],
    );
    assert_eq!(unsupported(&java), []);
    assert_eq!(unsupported(&kotlin), []);
    let (out, kept) = leaks(&kotlin);
    assert_eq!(
        out,
        [
            "Two(int)",
            "Two(java.lang.String)",
            "Mid(int)",
            "Below(int)",
            "Idle(int)",
            "Upper()",
            "Later(int)",
            "Whole()",
        ]
    );
    assert_eq!(
        kept,
        [
            "Quiet(int)",
            "Two()",
            "Two(boolean)",
            "Mid(boolean)",
            "Below()",
            "Later(java.lang.String)",
            "Part()",
            "Linked(Linked)",
        ]
    );
}

/// To read a property is to call a method when it has code of its own, and
/// a `by lazy` runs its function where it is read first.
#[test]
fn a_kotlin_constructor_says_whether_it_gives_the_object_out() {
    let program = extract_kotlin(&fixture("given")).unwrap();
    assert_eq!(unsupported(&program), []);
    let (out, kept) = leaks(&program);
    assert_eq!(
        out,
        [
            "LazyRead(int)",
            "LazyBelow()",
            "Extended(int)",
            "Computed(int)",
            "Asked()",
            "Answered()",
            "Shown(int)",
            "Referred(int)",
            "ScopedCall(int)",
            "Applied(int)",
            "LocalCall(int)",
            "UnnamedWith(int)",
            "Named()",
            "Hashed(int)",
        ]
    );
    assert_eq!(
        kept,
        [
            "LazyUnread(int)",
            "LazyAlone(int)",
            "LazyAbove(int)",
            "Stored(int)",
            "Scoped(int)",
            "Local(int)",
            "Unnamed(int)",
            // The two classes without a name.
            "()",
            "()",
            "Shared(int)",
            "Color(int)",
            "Point(int,int)",
        ]
    );
}

/// The regular expressions of a program: the line and what is known of each.
fn regexes(program: &Program) -> Vec<(u32, Option<&str>)> {
    let makes = [
        "kotlin.text.Regex.new(String)",
        "kotlin.text.toRegex(String)",
    ];
    let all = program.library_uses.iter();
    all.filter(|u| makes.contains(&u.member.as_str()))
        .map(|u| (u.line, u.regex.as_deref()))
        .collect()
}

/// A program that stops for one it does not know still lists the empty one
/// as its own.
#[test]
fn an_empty_regular_expression_is_not_an_unknown_one() {
    let program = read(
        r#"fun main(args: Array<String>) {
    println(Regex(args[0]).containsMatchIn("a"))
    println(Regex("").containsMatchIn("a"))
}
"#,
    );
    let why = "regular expression outside the v1 range: made at run time";
    assert_eq!(unsupported(&program), [(2, why)]);
    assert_eq!(regexes(&program), [(2, None), (3, Some(""))]);
}

/// As in Java, a longer one stops the program and is written nowhere.
#[test]
fn a_regular_expression_has_an_end_to_its_length() {
    let read_long = |length: usize| {
        let text = "a".repeat(length);
        read(&format!(
            "const val LONG = \"{text}\"\n\nfun main(args: Array<String>) {{\n    println(Regex(LONG).matches(args[0]))\n    println(args[0].contains(LONG.toRegex()))\n    println(args[0].contains(LONG))\n}}\n"
        ))
    };
    let longest = read_long(1000);
    let text = "a".repeat(1000);
    assert_eq!(unsupported(&longest), []);
    assert_eq!(
        regexes(&longest),
        [(4, Some(text.as_str())), (5, Some(text.as_str()))]
    );
    let longer = read_long(1001);
    let why = "regular expression outside the v1 range: longer than 1000 characters";
    assert_eq!(unsupported(&longer), [(4, why), (5, why)]);
    assert_eq!(regexes(&longer), [(4, None), (5, None)]);
}

#[test]
fn what_differs_from_run_to_run_stops_as_in_java() {
    let (java, kotlin) = assert_twins(
        "stops",
        &[
            fills!("Keyed", "n: i32", "n"),
            // `final int n = 1` is a constant in Java, a `val` in no class of Kotlin.
            ("Bare", "  .n: i32 = 1", "  .n: i32"),
        ],
    );
    let why = |program: &Program| -> Vec<String> {
        let all = program.unsupported.iter();
        all.map(|u| u.construct.clone()).collect()
    };
    assert_eq!(why(&kotlin), why(&java));
    assert_eq!(
        unsupported(&kotlin),
        [
            (16, "text that differs from run to run (toString of Bare)"),
            (
                24,
                "hash code that differs from run to run (hashCode of Bare)"
            ),
            (
                28,
                "order that differs from run to run (HashSet by the hashCode of Bare)"
            ),
            (
                36,
                "order that differs from run to run (HashMap by the enum Color)"
            ),
            (44, "order that differs from run to run (Set.of)"),
            (
                47,
                "local time outside the v1 range (java.lang.System.currentTimeMillis())"
            ),
            (50, "threads and the running JVM (java.lang.Thread)"),
        ]
    );
}

/// A text and an order that differ from run to run go with a value into a
/// type parameter below another one, into an object of an inner class, and
/// along with an object whose type is not known until `is Box<*>`, `as
/// Box<*>` or a declaration with parts names it again. Each way has a class
/// of its own.
#[test]
fn a_text_and_an_order_go_through_every_type_that_holds_them_as_in_java() {
    let (java, kotlin) = assert_twins(
        "shown",
        &[
            fills!("Box", "v: T", "v"),
            (
                "Chain",
                "  .first: Chain.Node? mutated",
                "  .first: Chain.Node? mutated\n  each: first",
            ),
            (
                "Chain.Node",
                "  Node(v: T) void",
                "  Node(v: T) void fills v",
            ),
            fills!("Base", "v: T", "v"),
            fills!("Case", "v: T", "v"),
            fills!("Shelf", "v: T", "v"),
            fills!("Plain", "v: T", "v"),
            ("Full", "record Full", "data Full of held"),
            (
                "Full",
                "  Full(held: T) void implicit",
                "  Full(held: T) void fills held",
            ),
            // Nobody has an object of the class of a file.
            ("Main", "class Main identity", "class Main file"),
            // `Map.of` refuses a key it has already, `mapOf` does not.
            (
                "Main",
                "  sure() void traps IllegalArgumentException IndexOutOfBoundsException",
                "  sure() void traps IndexOutOfBoundsException",
            ),
        ],
    );
    let text = |of: &str| format!("text that differs from run to run (toString of {of})");
    let order = "order that differs from run to run (HashSet by the enum Color)";
    let ways = [
        text("InWith"),
        text("InNode"),
        text("InLow"),
        text("InCast"),
        text("InList"),
        text("InDeep"),
        text("InFull"),
        text("InMap"),
        order.to_string(),
        text("InUp"),
    ];
    let why = |program: &Program| -> Vec<String> {
        let all = program.unsupported.iter();
        all.map(|u| u.construct.clone()).collect()
    };
    assert_eq!(why(&java), ways);
    assert_eq!(why(&kotlin), ways);
}

/// What a function writes: the call, the path, the options and the bits.
fn writes(program: &Program, class: &str) -> Vec<String> {
    let Item::Class(class) = item(program, class) else {
        panic!("{class} is no class");
    };
    let functions = class.methods.iter().map(|m| &m.function);
    functions
        .flat_map(|f| {
            f.file_modes.iter().map(|w| {
                let options = w.options.as_deref().unwrap_or("-");
                let folder = if w.folder { " folder" } else { "" };
                let target = w.target.as_deref().unwrap_or("-");
                format!("{}: {} {target} {options}{folder}", f.name, w.call)
            })
        })
        .collect()
}

#[test]
fn a_write_has_the_same_call_path_and_options_as_in_java() {
    let (java, kotlin) = assert_twins("writes", &[]);
    assert_eq!(unsupported(&kotlin), []);
    assert_eq!(writes(&kotlin, "MainKt"), writes(&java, "Main"));
    assert_eq!(
        writes(&kotlin, "MainKt"),
        [
            "text: java.nio.file.Files.writeString(Path,CharSequence,OpenOption[]) path -",
            "added: java.nio.file.Files.writeString(Path,CharSequence,OpenOption[]) path StandardOpenOption.APPEND",
            "writer: java.io.FileWriter.new(File,boolean) file more",
            "folder: java.io.File.mkdirs() file - folder",
            "folders: java.nio.file.Files.createDirectories(Path,FileAttribute[]) path - folder",
        ]
    );
}

/// What fails in the library or an array is raised where a `catch` can see
/// it, through a call of itself, a lambda, an iterator and an alias.
#[test]
fn a_call_that_is_caught_says_so_through_every_way() {
    let program = extract_kotlin(&fixture("ends")).unwrap();
    assert_eq!(unsupported(&program), []);
    assert_eq!(
        outline(&program),
        r#"class DepthKt file
  depth(n: i32, a: i32[]) i32 raises ArrayIndexOutOfBoundsException
  menu(lines: Iterator<String>) i32 raises NumberFormatException traps NoSuchElementException
  undo(d: i32, a: i32[]) i32 raises ArrayIndexOutOfBoundsException
  start() void raises ArrayIndexOutOfBoundsException NumberFormatException
class Node changed
  .next: Node? mutated
  .own: i32[]
  each: next own
  Node() void implicit
  last() i32 raises ArrayIndexOutOfBoundsException
class MainKt file
  main() void
class MenuKt file
  menu() void raises kotlin.io.ReadAfterEOFException
  start() void raises kotlin.io.ReadAfterEOFException
class RefusingKt file
  .NAMES: List<String?> static
  static: NAMES plain
  listed(s: String?) boolean raises NullPointerException
  keyed(s: String?) boolean raises NullPointerException traps IllegalArgumentException
  push(d: Deque<String?>, s: String?) void raises NullPointerException
  put(m: Map<String?, Box(i32)>, s: String?) void raises NullPointerException
  t(r: kotlin.Function0<kotlin.Unit>) void
  start(args: String[]) void
class RemovingKt file
  each(l: List<String>) void raises ConcurrentModificationException
  iterator(l: List<String>) void raises ConcurrentModificationException traps NoSuchElementException
  added(l: List<String>) void raises ConcurrentModificationException
  t(r: kotlin.Function0<kotlin.Unit>) void
  start() void
class Main
  .list: List<String>
  each: list
  Main() void implicit
  named() void raises ConcurrentModificationException
"#
    );
}

/// A data class shows its components, a property without code has an accessor
/// nobody wrote, `@file:JvmName` names the class of a file.
#[test]
fn data_classes_sealed_types_and_file_names_are_read() {
    let program = extract_kotlin(&fixture("shapes")).unwrap();
    assert_eq!(unsupported(&program), []);
    assert_eq!(
        outline(&program),
        r#"class MainKt file
  main() void raises IndexOutOfBoundsException
data Point : Comparable<Point> of x y
  .x: i32
  .y: i32
  .DIMS: i32 = 2 static
  .ZERO: Point static
  static: ZERO plain
  Point(x: i32, y: i32) void fills x y
  plus(other: Point) Point
  get(i: i32) i32 raises IndexOutOfBoundsException
  dist(o: Point) f64
  compareTo(other: Point) i32
  of(text: String) Point traps IndexOutOfBoundsException NumberFormatException
class Shapes file
  total(this: List<Shape>) f64 extension
interface Shape
  getArea() f64 gets area implicit overridden
  label() String overridden
data Circle : Shape of r
  .r: f64
  Circle(r: f64) void fills r
  getArea() f64 gets area
class Square : Shape
  .side: f64
  .area: f64
  each: area
  Square(side: f64) void fills side
  getArea() f64 gets area implicit
  label() String
data Nowhere : Shape object
  .INSTANCE: Nowhere static
  static: INSTANCE plain
  Nowhere() void implicit
  getArea() f64 gets area
"#
    );
}

/// An object is its static members until somebody asks for it as a value: then
/// it is one, in `INSTANCE` (`Polite`, `Named.Factory`, but not `Registry`).
#[test]
fn classes_and_objects_are_read() {
    let program = extract_kotlin(&fixture("classes")).unwrap();
    assert_eq!(unsupported(&program), []);
    assert_eq!(
        outline(&program),
        r#"class MainKt file
  .LIMIT: i32 = 10 static
  .names: List<String> static
  .count: i32 static mutated
  static: names count plain
  greet(greeter: Greeter) String
  main() void raises IllegalArgumentException traps kotlin.UninitializedPropertyAccessException
class Counter changed identity
  .step: i32
  .value: i32 mutated
  .limit: i32 mutated
  .words: kotlin.Lazy<String>
  .note: String? mutated
  each: value limit words
  Counter(start: i32, step: i32) void fills step
  Counter(text: String) void traps NumberFormatException
  setLimit(value: i32) void raises IllegalArgumentException sets limit mutates
  getLeft() i32 gets left
  next() i32 mutates
enum Op
  .sign: char
  = PLUS PLUS('+') {
  = MINUS MINUS('-') {
  static: PLUS MINUS
  Op(sign: char) void fills sign
  apply(a: i32, b: i32) i32 overridden
  of(c: char) Op?
class Op.PLUS : Op anonymous
  PLUS() void implicit
  apply(a: i32, b: i32) i32
class Op.MINUS : Op anonymous
  MINUS() void implicit
  apply(a: i32, b: i32) i32
class Registry
  .all: Map<String, Box(i32)> static
  static: all plain
  add(name: String, n: i32) void
interface Greeter identity
  greet(name: String) String overridden
class Polite : Greeter object identity
  .INSTANCE: Polite static
  static: INSTANCE plain
  Polite() void implicit
  greet(name: String) String
class Named identity
  .name: String
  Named(name: String) void fills name
class Named.Factory : Greeter object identity
  .INSTANCE: Named.Factory static
  static: INSTANCE plain
  Factory() void implicit
  greet(name: String) String
interface Scorer identity lambda
  score(name: String) i32
data Meters of v
  .v: f64
  Meters(v: f64) void fills v
  km() f64
class Repo identity
  .items: Map<K, V>
  each: items
  Repo() void implicit
  put(key: K, value: V) void overridden
  find(key: K) V?
class Names : Repo<String, Box(i32)> identity
  Names() void
  put(key: String, value: i32) void
class Outer changed identity
  .name: String
  .seen: i32 mutated
  each: seen
  Outer(name: String) void fills name
class Outer.Row identity holds_outer
  .n: i32
  Row(n: i32) void fills n
  text() String
class Outer.Apart identity
  .n: i32
  Apart(n: i32) void fills n
class MainKt.1 : Runnable identity anonymous takes runs: i32 changed
  () void implicit
  run() void
"#
    );
}

/// `require`, `check`, `error` and `throw` are meant and `raises` has them; a
/// `!!`, a cast and an index are `traps` until somebody catches them.
#[test]
fn functions_say_how_they_fail() {
    let program = extract_kotlin(&fixture("functions")).unwrap();
    assert_eq!(unsupported(&program), []);
    assert_eq!(
        outline(&program),
        r#"class MainKt file
  shout(text: String, times: i32, more: String[]) String traps IllegalArgumentException
  twice(this: String) String extension
  orDash(this: String?) String extension
  getInitial(this: String) char traps StringIndexOutOfBoundsException gets initial extension
  biggest(all: List<T>) T traps NoSuchElementException
  pipe(this: T, f: kotlin.Function1<T, R>) R extension
  each(all: List<Box(i32)>, act: kotlin.Function1<Box(i32), kotlin.Unit>) void
  fail(why: String) never raises IllegalStateException
  kind(any: Object?) String raises IllegalStateException
  needed(text: String?) i32 traps NullPointerException
  wanted(text: String?) i32 raises IllegalArgumentException
  cast(any: Object) i32 traps ClassCastException
  tried(any: Object) Box(i32)?
  picked(all: List<Box(i32)>) i32 traps NoSuchElementException
  guarded(text: String) i32
  read(path: String) List<String> raises IOException
  missing(path: String) i32
  checked(n: i32) i32 raises IllegalArgumentException IllegalStateException
  parsed(text: String) kotlin.Result<Box(i32)>
  main() void raises IllegalArgumentException IllegalStateException
"#
    );
}

fn field(program: &Program, class: &str, name: &str) -> String {
    let Item::Class(of) = item(program, class) else {
        panic!("{class} is no class");
    };
    let field = of.fields.iter().find(|f| f.name == name);
    shown(
        &field
            .unwrap_or_else(|| panic!("no field {class}.{name}"))
            .ty,
    )
}

/// A `val` that is not null is null all the same to who reads it before the
/// constructor has set it.
#[test]
fn a_property_that_is_read_before_it_is_set_can_be_null() {
    let program = extract_kotlin(&fixture("early")).unwrap();
    assert_eq!(unsupported(&program), []);
    for (class, name, expected) in [
        // The constructor returns first.
        ("Early", "name", "String?"),
        ("ReadFirst", "before", "String?"),
        ("ReadFirst", "name", "String?"),
        // The static parts of a file and of an object, in their order.
        ("Copied", "copied", "String?"),
        ("StaticsKt", "WORD", "String?"),
        ("Later", "FIRST", "String?"),
        // The constructor above calls what a class below overrides.
        ("Sub", "word", "String?"),
        ("Lower", "a", "String?"),
        // Somebody else has the object before.
        ("Direct", "name", "String?"),
        ("Below", "name", "String?"),
        ("Referred", "name", "String?"),
        ("LazyOne", "name", "String?"),
        ("Named", "name", "String?"),
        ("Local", "name", "String?"),
        ("Held", "name", "String?"),
        ("Unnamed", "name", "String?"),
        ("Listed", "name", "String?"),
        ("Viewed", "name", "String?"),
        ("Method", "name", "String?"),
        ("Bound", "name", "String?"),
        ("Shown", "name", "String?"),
        ("Applied", "name", "String?"),
        ("Read", "name", "String?"),
        ("Late", "name", "String"),
        ("Safe", "name", "String"),
        // On one of the ways the object is read before.
        ("Branch", "a", "String?"),
        ("Looped", "b", "String?"),
        ("Tried", "a", "String?"),
        ("Elvis", "a", "String?"),
        ("Second", "a", "String?"),
        ("Each", "b", "String?"),
        ("Filled", "a", "String?"),
        ("Both", "a", "String"),
        ("Opt", "a", "String"),
        ("Given", "a", "String"),
        ("Maybe", "a", "String"),
        ("Maybe", "b", "String"),
        ("Ends", "a", "String"),
        ("Closed", "a", "String"),
    ] {
        assert_eq!(field(&program, class, name), expected, "{class}.{name}");
    }
    // A number is never null, but what asks a null for its length fails.
    assert_eq!(field(&program, "Read", "first"), "i32");
    assert!(
        part(&program, "Read").contains("  told() i32 traps NullPointerException\n"),
        "{}",
        part(&program, "Read")
    );
    // Both are classes in an `init` block, whose name is that of the JVM.
    assert_eq!(jvm(&program, "Unnamed.1").binary_name, "handed.Unnamed$1");
    assert_eq!(
        jvm(&program, "Local.1Here").binary_name,
        "handed.Local$Here"
    );
}

/// The `?` of the source is in what a class gives for the type parameter
/// above it, and an accessor has the type of the one it overrides.
#[test]
fn a_type_argument_says_where_null_can_be() {
    let program = extract_kotlin(&fixture("above")).unwrap();
    assert_eq!(unsupported(&program), []);
    for (class, line) in [
        ("Rule", "  getNote() String? gets note implicit overridden"),
        (
            "RulesKt",
            "  length(rule: Rule) i32 raises NullPointerException",
        ),
        // `getMessage` of `Throwable` stands for the one of the interface.
        (
            "Coded",
            "  getMessage() String? gets message implicit overridden",
        ),
        (
            "ThrownKt",
            "  length(c: Coded) i32 raises NullPointerException",
        ),
        ("ThrownKt", "  name(n: Named) String"),
        ("Eval", "class Eval : Visitor<String?>"),
        ("Eval", "  visit(n: i32) String?"),
        ("Show", "class Show : Visitor<String>"),
        ("Visitor", "  visit(n: i32) R overridden"),
        ("Sub", "class Sub : Base<String?>"),
        ("Full", "class Full : Base<String>"),
        ("Base", "  get() T"),
        ("Expr", "  accept(v: Asked<R>) R overridden"),
        ("Num", "  accept(v: Asked<R>) R"),
        ("Linked", "  top() T traps NullPointerException"),
        ("Linked.Node", "  .value: T"),
        (
            "Linked.Walk",
            "  next() T traps NullPointerException mutates",
        ),
    ] {
        let found = part(&program, class);
        assert!(found.lines().any(|l| l == line), "{line}\n{found}");
    }
}

/// Two objects are told apart by `===`, and by the `equals` a class has from
/// `Any`: in a set, as a key, in `distinct`.
#[test]
fn a_class_without_equals_is_compared_by_identity() {
    let program = extract_kotlin(&fixture("same")).unwrap();
    assert_eq!(unsupported(&program), []);
    let types = program.modules.iter().flat_map(|m| &m.items);
    let compared: Vec<&str> = types
        .filter(|i| i.jvm().unwrap().identity)
        .map(Item::name)
        .collect();
    // `V`, which is in a set too, is a data class.
    assert_eq!(compared, ["W", "Unit2", "P", "Q", "R", "T", "U"]);
}

/// Each with its line: nothing of a program is left out without a word.
#[test]
fn what_the_range_leaves_out_is_listed_with_its_line() {
    let program = extract_kotlin(&fixture("stops")).unwrap();
    assert_eq!(
        unsupported(&program),
        [
            (11, "class delegation (by)"),
            (14, "delegated property (only by lazy is supported)"),
            (21, "coroutine (suspend)"),
            (
                23,
                "standard library function outside the v1 runtime (kotlin.sequences.sequence(SuspendFunction1))"
            ),
            (23, "coroutine (suspend)"),
            (
                23,
                "standard library function outside the v1 runtime (kotlin.sequences.SequenceScope)"
            ),
            (
                24,
                "standard library function outside the v1 runtime (kotlin.sequences.SequenceScope)"
            ),
            (27, "reified type parameter (T)"),
            (
                29,
                "local time outside the v1 range (java.lang.System.currentTimeMillis())"
            ),
            (31, "local time outside the v1 range (java.time.LocalDate)"),
            (
                33,
                "standard library function outside the v1 runtime (java.util.Date)"
            ),
            (
                35,
                "local time outside the v1 range (kotlin.system.measureTimeMillis(Function0))"
            ),
            (
                37,
                "random numbers without a seed (kotlin.random.Random.Default)"
            ),
            (
                39,
                "random numbers without a seed (kotlin.ranges.random(IntRange))"
            ),
            (
                41,
                "random numbers without a seed (kotlin.collections.shuffled(Iterable))"
            ),
            (43, "threads and the running JVM (java.lang.Thread)"),
            (
                43,
                "threads and the running JVM (kotlin.concurrent.thread(boolean,boolean,ClassLoader,String,int,Function0))"
            ),
            (
                45,
                "threads and the running JVM (kotlin.synchronized(Object,Function0))"
            ),
            (47, "reflection (class literal)"),
            (47, "reflection (kotlin.reflect.KClass.getMembers())"),
            (49, "reflection (kotlin.jvm.getJavaClass(Object))"),
            (49, "reflection (java.lang.Class)"),
            (
                51,
                "file operation outside the v1 range (java.io.File.listFiles())"
            ),
            (
                53,
                "standard library function outside the v1 runtime (java.lang.Process)"
            ),
            (53, "threads and the running JVM (java.lang.Runtime)"),
            (55, "text that differs from run to run (toString of Plain)"),
            (
                57,
                "hash code that differs from run to run (hashCode of Plain)"
            ),
            (
                59,
                "text that differs from run to run (toString of an array)"
            ),
            (
                62,
                "order that differs from run to run (HashSet by the hashCode of Plain)"
            ),
            (
                66,
                "order that differs from run to run (hashMapOf by the enum Color)"
            ),
            (
                69,
                "regular expression outside the v1 range: made at run time"
            ),
            (71, "format string made at run time"),
            (
                73,
                "standard library function outside the v1 runtime (kotlin.assert(boolean))"
            ),
            (
                75,
                "cast that the JVM does not check (java.util.List<java.lang.String>)"
            ),
        ]
    );
}

/// What stands for a type parameter is not known where it is a key.
#[test]
fn a_key_of_any_type_is_compared_by_identity_as_in_java() {
    let (_, kotlin) = assert_twins(
        "same",
        &[
            fills!("Plain", "n: i32", "n"),
            // Nobody has an object of the class of a file.
            ("Main", "class Main identity", "class Main file"),
        ],
    );
    assert_eq!(unsupported(&kotlin), []);
    assert!(jvm(&kotlin, "Plain").identity);
}

/// Java follows the values and Kotlin has a `?` in its text: both say of the
/// same places that null can be there.
#[test]
fn a_type_argument_has_null_where_java_finds_it() {
    let (_, kotlin) = assert_twins(
        "generic",
        &[
            fills!("Num", "n: i32", "n"),
            fills!("Base", "held: T", "held"),
            (
                "Chain.Node",
                "  Node(value: T) void",
                "  Node(value: T) void fills value",
            ),
        ],
    );
    assert_eq!(unsupported(&kotlin), []);
    for (class, line) in [
        ("Leaf", "class Leaf : Mid changed"),
        ("Mid", "class Mid : Base<String?> changed"),
        ("Handed", "class Handed : Base<T?> changed"),
        ("Outside", "class Outside : Base<String?> changed"),
        ("Chain", "  .head: Chain.Node? mutated"),
        ("Chain.1", "  next() T traps NullPointerException mutates"),
        ("MainKt", "  take(base: B) String?"),
        ("MainKt", "  ask(visitor: V) String"),
    ] {
        let found = part(&kotlin, class);
        assert!(found.lines().any(|l| l == line), "{line}\n{found}");
    }
}

/// A value goes from where it is made to where its text or its order is used
/// by every way in `ways.txt`: `$V` is the value, `$X` its type and `$G`
/// another one that is there before it.
#[test]
fn a_text_and_an_order_are_followed_by_every_way() {
    let kinds = [
        // (name, type, value, another, what is found: none for the last two)
        (
            "text",
            "Item",
            "Item()",
            "Item()",
            "text that differs from run to run (toString of ",
        ),
        (
            "order",
            "Set<Color>",
            "HashSet(listOf(Color.RED, Color.GREEN))",
            "setOf<Color>()",
            "order that differs from run to run (HashSet by the enum ",
        ),
        ("word", "String", "\"a\"", "\"b\"", ""),
        (
            "list",
            "List<Color>",
            "listOf(Color.RED)",
            "listOf<Color>()",
            "",
        ),
        ("fails", "Bad", "Bad()", "Bad()", ""),
    ];
    let mut ways = Vec::new();
    for way in include_str!("fixtures/kotlin/ways.txt")
        .split("## ")
        .skip(1)
    {
        let (name, rest) = way.split_once('\n').unwrap();
        let (declared, body) = match rest.strip_prefix("-- ") {
            Some(body) => ("", body),
            None => rest.split_once("\n-- ").unwrap(),
        };
        ways.push((name, declared, body.trim_end()));
    }
    let mut files = vec![(
        "Base.kt".to_string(),
        "package base\n\nclass Item(val n: Int = 1)\n\nenum class Color { RED, GREEN }\n\nclass Bad(val n: Int = 1) {\n    override fun toString(): String = if (n > 0) throw IllegalStateException(\"t\") else \"a\"\n}\n".to_string(),
    )];
    let mut main = String::from("fun main() {\n");
    for (kind, ty, value, other, _) in &kinds {
        for (name, declared, body) in &ways {
            let of = |t: &str| {
                t.replace("$X", ty)
                    .replace("$V", value)
                    .replace("$G", other)
            };
            let text = format!(
                "package {kind}.{name}\n\nimport base.*\n\n{}\n\nfun go() {{ {} }}\n",
                of(declared),
                of(body)
            );
            files.push((format!("{kind}/{name}.kt"), text));
            main.push_str(&format!(
                "    try {{ {kind}.{name}.go() }} catch (e: IllegalStateException) {{ }}\n"
            ));
        }
    }
    files.push(("Main.kt".to_string(), main + "}\n"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let program = read_files(&files);
    for (kind, _, _, _, expected) in &kinds {
        for (name, declared, body) in &ways {
            let file = format!("{kind}/{name}.kt");
            let found: Vec<&str> = program
                .unsupported
                .iter()
                .filter(|u| u.file == file)
                .map(|u| u.construct.as_str())
                .collect();
            let is_right = match *expected {
                "" => found.is_empty(),
                start => !found.is_empty() && found.iter().all(|f| f.starts_with(start)),
            };
            assert!(is_right, "{file}: {found:?}\n{declared}\n{body}");
        }
    }
    // What a text needs to run is run on every way too.
    for module in &program.modules {
        let functions = module.items.iter().filter_map(|i| match i {
            Item::Class(c) if i.jvm().unwrap().file => {
                c.methods.iter().find(|m| m.function.name == "go")
            }
            _ => None,
        });
        for method in functions.filter(|_| module.file.starts_with("fails/")) {
            // `requireNotNull` has one of its own.
            let raises = &method.function.raises;
            let is_there = raises
                .iter()
                .any(|r| r == "java.lang.IllegalStateException");
            assert!(is_there, "{}: {raises:?}", module.file);
        }
    }
}

/// What a type parameter stands for is apart in each use of generic code: a
/// value put into a list that came out of a generic field or function is in
/// the list it was before (`Box(list).v.add(x)`), and what one use holds
/// does not stop another. Each line of `generic.txt` is a program of its
/// own, with a function where a text or an order differs from run to run and
/// one of the same code where nothing does. A `*` is behind the names where
/// both share a place that has no type parameter, so both stop.
#[test]
fn generic_code_keeps_what_each_use_holds() {
    let colors = "listOf(Color.RED, Color.GREEN)";
    let sets = [format!("HashSet({colors})"), format!("ArrayList({colors})")];
    let mut files = vec![(
        "Base.kt".to_string(),
        "package base\n\ninterface Val\n\nclass Odd : Val\n\nclass Sure : Val {\n    override fun toString(): String = \"sure\"\n}\n\nenum class Color { RED, GREEN }\n\nclass Key\n".to_string(),
    )];
    let mut main = String::from("fun main() {\n");
    let mut ways = Vec::new();
    for line in include_str!("fixtures/kotlin/generic.txt").lines() {
        let (name, code) = line.split_once(": ").unwrap();
        let (declared, body) = code.split_once(" -- ").unwrap_or(("", code));
        let (name, is_shared) = match name.strip_suffix('*') {
            Some(name) => (name, true),
            None => (name, false),
        };
        // $V: a value, $H: a collection, $K: a key and $Q its type, $A: anything.
        let of = |value: &str, set: &str, key: &str, ty: &str, any: &str| {
            let body = body.replace("$V", value).replace("$H", set);
            let body = body.replace("$K", key).replace("$Q", ty);
            body.replace("$A", any)
        };
        let differs = of("Odd()", &sets[0], "Key()", "Key", "Odd()");
        let same = of("Sure()", &sets[1], "1", "Int", "\"x\"");
        files.push((
            format!("{name}.kt"),
            format!("package g_{name}\n\nimport base.*\n\n{declared}\nfun differs() {{ {differs} }}\nfun same() {{ {same} }}\n"),
        ));
        main.push_str(&format!("    g_{name}.differs()\n    g_{name}.same()\n"));
        ways.push((format!("{name}.kt"), is_shared, code));
    }
    files.push(("Main.kt".to_string(), main + "}\n"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let program = read_files(&files);
    assert_eq!(ways.len(), 276);
    let (mut missed, mut wrong) = (Vec::new(), Vec::new());
    for (file, is_shared, code) in &ways {
        let stops = program.unsupported.iter().filter(|u| u.file == *file);
        let stops: Vec<(u32, &str)> = stops.map(|u| (u.line, u.construct.as_str())).collect();
        let is_known = |why: &str| {
            why.starts_with("text that differs from run to run (")
                || why.starts_with("order that differs from run to run (")
                || why.starts_with("hash code that differs from run to run (")
        };
        if stops.is_empty() {
            missed.push(format!("{file}: {code}"));
        }
        // Line 5 has what is declared, 6 what differs and 7 what does not.
        let is_same_stopped = stops.iter().any(|(line, _)| *line == 7);
        if stops.iter().any(|(_, why)| !is_known(why)) || is_same_stopped != *is_shared {
            wrong.push(format!("{file}: {stops:?}\n{code}"));
        }
    }
    assert!(missed.is_empty(), "not found:\n{}", missed.join("\n"));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Behind a cast that the JVM does not check, nothing says that the list is
/// the one from before: the cast stops.
#[test]
fn a_value_put_in_behind_an_unchecked_cast_stops_at_the_cast() {
    let program = read(
        r#"class Odd

class Box<T>(var v: T)

fun main() {
    val b = Box(mutableListOf<Odd>())
    val o: Any = b
    (o as Box<MutableList<Odd>>).v.add(Odd())
    println(b.v.size)
    val l = mutableListOf<Odd>()
    val p: Any = l
    if (p is MutableList<*>) (p as MutableList<Odd>).add(Odd())
    println(l.size)
}
"#,
    );
    assert_eq!(
        unsupported(&program),
        [
            (
                8,
                "cast that the JVM does not check (Box<java.util.List<Odd>>)"
            ),
            (12, "cast that the JVM does not check (java.util.List<Odd>)"),
        ]
    );
}

const MAIN: &str = "fun main() {}\n";

/// Every member in the tables is one the library has, by its name and the
/// types of its parameters.
#[test]
fn the_tables_name_only_what_the_library_has() {
    let dir = folder(&[("Main.kt", MAIN)]);
    let checked = check_kotlin_table(&dir.path().join("src"));
    checked.unwrap_or_else(|e| panic!("{e}\n{}", e.log().unwrap_or_default()));
}

/// The sample is a program like those people write: nothing in it stops, and
/// its main function is found in a package.
#[test]
fn the_sample_is_read_whole() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/kotlin/stride/src");
    let program = extract_kotlin(&src).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(unsupported(&program), []);
    assert_eq!(
        (program.lang.as_str(), program.frontend.as_str()),
        ("kotlin", "kotlinc 2.5.0")
    );
    let mut files: Vec<String> = Vec::new();
    for entry in walk(&src) {
        let name = entry.strip_prefix(&src).unwrap().to_str().unwrap();
        files.extend(name.ends_with(".kt").then(|| name.to_string()));
    }
    let mut read: Vec<String> = program.modules.iter().map(|m| m.file.clone()).collect();
    files.sort();
    read.sort();
    assert_eq!(read, files);
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(walk(&path));
        } else {
            all.push(path);
        }
    }
    all
}

#[test]
fn the_main_function_is_found_or_the_folder_refused() {
    let none = refusal(&[("A.kt", "class A\n")]);
    assert!(
        none.contains("no fun main() in the source folder"),
        "{none}"
    );
    let other = refusal(&[(
        "A.kt",
        "class A {\n    fun main() {}\n}\n\nfun main(n: Int) {}\n",
    )]);
    assert!(
        other.contains("a main function in another form is not started: A.kt:5, A.kt:2"),
        "{other}"
    );

    let second =
        "package b\n\nobject In {\n    @JvmStatic\n    fun main(args: Array<String>) {}\n}\n";
    let two = [("a.kt", MAIN), ("b/B.kt", second)];
    let several = refusal(&two);
    assert!(
        several.contains("more than one class has a main function, name one of them: AKt, b.In"),
        "{several}"
    );
    let dir = folder(&two);
    let src = dir.path().join("src");
    let program = extract_kotlin_from(&src, Some("b.In")).unwrap_or_else(|e| panic!("{e}"));
    let main = program.main_class.unwrap();
    assert_eq!((main.name.as_str(), main.file.as_str()), ("In", "b/B.kt"));
    assert_eq!(program.entry.as_deref(), Some("b/B.kt"));
    let error = extract_kotlin_from(&src, Some("b.B")).unwrap_err();
    let log = error.log().unwrap();
    assert!(
        log.contains("no fun main() in the class b.B; there is one in AKt, b.In"),
        "{log}"
    );
    // Of two in one file the one with the arguments is started.
    let both = read("fun main() {}\n\nfun main(args: Array<String>) {}\n");
    assert_eq!(both.main_class.unwrap().name, "MainKt");
}

#[test]
fn a_program_that_does_not_compile_is_refused_with_its_errors() {
    let log = refusal(&[(
        "a/A.kt",
        "package a\n\nfun f(): Int = \"x\"\n\nfun main() {\n    b()\n}\n",
    )]);
    assert!(log.contains("a/A.kt:3: "), "{log}");
    assert!(log.contains("'String'") && log.contains("'Int'"), "{log}");
    assert!(log.contains("a/A.kt:6: Unresolved reference 'b'."), "{log}");
    let log = refusal(&[("A.kt", "import org.example.Tool\n\nfun main() {}\n")]);
    assert!(log.contains("A.kt:1: Unresolved reference"), "{log}");
    let log = refusal(&[("A.kt", "fun main( {\n")]);
    assert!(log.contains("the program does not compile"), "{log}");
}

#[test]
fn a_build_file_that_names_a_dependency_is_refused() {
    let refused = |name: &str, text: &str| refusal(&[("A.kt", MAIN), (name, text)]);
    let gradle = "plugins { kotlin(\"jvm\") }\ndependencies {\n    // none\n    implementation(\"a:b:1\")\n}\n";
    let log = refused("app/build.gradle.kts", gradle);
    assert!(log.contains("a build file names dependencies"), "{log}");
    assert!(log.contains("app/build.gradle.kts:4"), "{log}");
    let pom = "<project>\n<!-- <dependency/> -->\n<dependencies>\n<dependency>\n<artifactId>tool</artifactId>\n</dependency>\n</dependencies>\n</project>\n";
    assert!(refused("pom.xml", pom).contains("pom.xml:4"));
    assert!(refused("lib/tool.jar", "x").contains("lib/tool.jar"));

    // The library of the language itself is none.
    let program = read_files(&[
        ("A.kt", MAIN),
        (
            "build.gradle.kts",
            "plugins { kotlin(\"jvm\") }\ndependencies {\n    implementation(kotlin(\"stdlib\"))\n    testImplementation(kotlin(\"test\"))\n}\n",
        ),
        ("settings.gradle.kts", "rootProject.name = \"a\"\n"),
    ]);
    assert_eq!(unsupported(&program), []);
}

#[test]
fn a_link_and_what_is_no_file_are_refused() {
    let dir = folder(&[("A.kt", MAIN)]);
    let src = dir.path().join("src");
    let elsewhere = dir.path().join("B.kt");
    fs::write(&elsewhere, "class B\n").unwrap();
    let link = src.join("B.kt");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    let log = refused(&src);
    assert!(
        log.contains("link in the source folder (links are not followed): B.kt"),
        "{log}"
    );
    fs::remove_file(&link).unwrap();

    let socket = std::os::unix::net::UnixListener::bind(src.join("C.kt")).unwrap();
    let log = refused(&src);
    assert!(log.contains("not a regular file: C.kt"), "{log}");
    drop(socket);
    fs::remove_file(src.join("C.kt")).unwrap();

    fs::write(src.join("D.kt"), b"class D // \xff\n").unwrap();
    let log = refused(&src);
    assert!(log.contains("not a UTF-8 text: D.kt"), "{log}");
}

/// Two files that make one class of the JVM, and a name that a log or an
/// address could be made of.
#[test]
fn a_file_is_read_under_its_own_name() {
    let two = refusal(&[("Main.kt", MAIN), ("sub/main.kt", "val x = 1\n")]);
    assert!(two.contains("make one class of the JVM: MainKt"), "{two}");
    for name in ["B\u{1b}.kt", "B\n.kt", "a\u{7f}/B.kt"] {
        let log = refusal(&[("Main.kt", MAIN), (name, "class B\n")]);
        assert!(log.contains("file name with a control character"), "{log}");
    }
    let program = read_files(&[
        ("my-tool.main.kt", MAIN),
        ("a/B.kt", "package a\n\nclass B\n"),
    ]);
    let read: Vec<(&str, &str)> = program
        .modules
        .iter()
        .map(|m| (m.file.as_str(), m.items[0].name()))
        .collect();
    assert_eq!(
        read,
        [("a/B.kt", "B"), ("my-tool.main.kt", "My_tool_mainKt")]
    );
}

#[test]
fn only_the_kotlin_sources_of_the_program_are_read() {
    let program = read_files(&[
        ("main/kotlin/A.kt", MAIN),
        ("test/kotlin/ATest.kt", "import org.junit.Test\n"),
        (".idea/B.kt", "not kotlin"),
        ("main/java/K.java", "class K { }\n"),
        ("tool.kts", "println(1)\n"),
    ]);
    let read: Vec<&str> = program.modules.iter().map(|m| m.file.as_str()).collect();
    assert_eq!(read, ["main/kotlin/A.kt"]);
    let outside: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    assert_eq!(
        outside,
        [
            (
                "main/java/K.java",
                0,
                "source file of another language (Java)"
            ),
            ("tool.kts", 0, "script (.kts)"),
        ]
    );
    let note = "test/kotlin: tests of the project, not read";
    assert!(
        program.notes.iter().any(|n| n == note),
        "{:?}",
        program.notes
    );
}

/// A byte order mark is no part of the text, and a line that ends in `\r\n`
/// is one line.
#[test]
fn a_text_from_windows_is_read_as_its_lines() {
    let text = "\u{feff}import kotlin.random.Random\r\n\r\nfun dice(): Int = Random.nextInt(6)\r\n\r\nfun text() = \"\"\"a\r\nb\"\"\"\r\n\r\nfun main() {\r\n    println(dice())\r\n}\r\n";
    let program = read(text);
    assert_eq!(
        unsupported(&program),
        [(
            3,
            "random numbers without a seed (kotlin.random.Random.Default)"
        )]
    );
    let Item::Class(main) = item(&program, "MainKt") else {
        panic!("a file is a class");
    };
    let spans: Vec<(u32, u32)> = main
        .methods
        .iter()
        .map(|m| {
            (
                m.function.snippet.span.line,
                m.function.snippet.span.end_line,
            )
        })
        .collect();
    assert_eq!(spans, [(3, 3), (5, 6), (8, 10)]);
}

/// What the rules take from the IR of a member by its fields: the names the
/// JVM has, and the property or the extension it is in the source.
#[test]
fn a_member_has_the_name_and_the_signature_of_the_jvm() {
    let program = extract_kotlin(&fixture("functions")).unwrap();
    let Item::Class(main) = item(&program, "MainKt") else {
        panic!("a file is a class");
    };
    let facts = |name: &str| {
        let method = main.methods.iter().find(|m| m.function.name == name);
        method
            .unwrap_or_else(|| panic!("no {name}"))
            .function
            .jvm
            .clone()
            .unwrap()
    };
    let shout = facts("shout");
    assert_eq!(
        shout.signature,
        "shout(java.lang.String,int,java.lang.String[])"
    );
    assert_eq!(shout.modifiers, ["public", "static", "final"]);
    let initial = facts("getInitial");
    assert_eq!(initial.signature, "getInitial(java.lang.String)");
    assert_eq!(initial.property.unwrap().name, "initial");
    assert!(initial.extension);
    assert_eq!(facts("biggest").signature, "biggest(java.util.List)");
    assert_eq!(facts("biggest").type_bounds[0].name, "T");
    assert_eq!(facts("kind").signature, "kind(java.lang.Object)");
    let defaults: Vec<Option<&str>> = main
        .methods
        .iter()
        .find(|m| m.function.name == "shout")
        .unwrap()
        .function
        .params
        .iter()
        .map(|p| p.default.as_deref())
        .collect();
    assert_eq!(defaults, [None, Some("1"), None]);

    let uses: Vec<(&str, u32)> = program
        .library_uses
        .iter()
        .filter(|u| u.member.starts_with("kotlin.text.toInt"))
        .map(|u| (u.member.as_str(), u.line))
        .collect();
    assert_eq!(
        uses,
        [
            ("kotlin.text.toInt(String)", 40),
            ("kotlin.text.toInt(String)", 61)
        ]
    );
}

/// Small inputs whose work could double with each step, or grow with the
/// square of their size.
#[test]
fn a_small_program_is_read_in_little_time() {
    let mut chain = String::from("class C0 { companion object { val ONE = C0() } }\n");
    for i in 1..60 {
        let last = i - 1;
        chain += &format!(
            "class C{i} {{ companion object {{ val ONE = C{i}() }}\n    val a = C{last}()\n    val b = C{last}()\n}}\n"
        );
    }
    let calls = "    Thread {}.start()\n".repeat(4000);
    let steps = format!("listOf(1){}", ".map { it + 1 }".repeat(300));
    let main =
        format!("{chain}fun main() {{\n    println(C59.ONE.a)\n    println({steps})\n{calls}}}\n");
    let gradle = format!("plugins {{ }}\n{}", "/*".repeat(200_000));
    let start = Instant::now();
    let program = read_files(&[("Main.kt", &main), ("build.gradle.kts", &gradle)]);
    assert!(start.elapsed() < Duration::from_secs(30), "{start:?}");
    assert!(jvm(&program, "C59").static_plain);
    assert!(!unsupported(&program).is_empty());
}

/// A thousand classes in half of the frontend's memory, and far from its
/// time limit: they share an interface, a map and the exceptions of their
/// methods, so that everything is connected.
#[test]
fn a_large_program_is_read_in_little_memory() {
    let mut text = String::from(
        "interface Shape {\n    fun area(): Double\n}\n\nval SEEN = HashMap<String, Int>()\n\n",
    );
    let count = 1000;
    for i in 0..count {
        let _ = write!(
            text,
            r#"class C{i}(private val side: Double) : Shape {{
    private var name: String? = null
    var hits = 0
    override fun area(): Double {{
        hits++
        return side * {i} + (name?.length ?: 0)
    }}
    fun label(parts: List<String?>): String? {{
        val out = StringBuilder()
        for (part in parts) {{
            if (part.isNullOrEmpty()) continue
            out.append(part).append(':').append(SEEN.getOrDefault(part, {i}))
        }}
        name = out.toString()
        return if (name in SEEN) name else null
    }}
    companion object {{
        fun parse{i}(text: String): Int = try {{
            text.toInt() / {i}
        }} catch (e: NumberFormatException) {{
            throw IllegalArgumentException("bad $text")
        }}
    }}
}}

"#
        );
    }
    text.push_str("fun main(args: Array<String>) {\n    val all = mutableListOf<Shape>()\n");
    text.push_str("    for (arg in args) all.add(C1(C0.parse0(arg).toDouble()))\n");
    text.push_str("    for (shape in all) println(shape.area())\n}\n");
    let dir = folder(&[("Main.kt", &text)]);
    let started = Instant::now();
    let program = extract_kotlin_within(&dir.path().join("src"), None, 512 << 20)
        .unwrap_or_else(|e| panic!("{e}\n{}", e.log().unwrap_or_default()));
    let took = started.elapsed();
    assert!(took < Duration::from_secs(120), "{took:?}");
    assert_eq!(program.modules[0].items.len(), count + 2);
    let seventh = part(&program, "C7");
    assert!(
        seventh.contains("  parse7(text: String) i32 raises IllegalArgumentException\n"),
        "{seventh}"
    );
}

/// Whoever runs a function, an operator, a getter or a comparison ends in
/// what that ends in: `bad` of `runs_base.kt` throws, and each line of
/// `runs.txt` gets there in its own way.
#[test]
fn an_exception_comes_through_everything_that_runs_code() {
    let base = include_str!("fixtures/kotlin/runs_base.kt");
    let mut files = vec![("Base.kt".to_string(), base.to_string())];
    let mut main = String::from("fun main() {\n");
    let mut ways = Vec::new();
    for line in include_str!("fixtures/kotlin/runs.txt").lines() {
        let (name, body) = line.split_once(": ").unwrap();
        files.push((
            format!("{name}.kt"),
            format!("package h_{name}\n\nimport base.*\n\nfun go() {{ {body} }}\n"),
        ));
        main.push_str(&format!(
            "    try {{ h_{name}.go() }} catch (e: IllegalStateException) {{ }}\n"
        ));
        ways.push((format!("{name}.kt"), body));
    }
    files.push(("Main.kt".to_string(), main + "}\n"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let program = read_files(&files);
    assert_eq!(unsupported(&program), []);
    for (file, body) in ways {
        let module = program.modules.iter().find(|m| m.file == file).unwrap();
        let raises = module.items.iter().find_map(|i| match i {
            Item::Class(c) if i.jvm().unwrap().file => {
                c.methods.iter().find(|m| m.function.name == "go")
            }
            _ => None,
        });
        let raises = &raises.unwrap().function.raises;
        assert!(
            raises
                .iter()
                .any(|r| r == "java.lang.IllegalStateException"),
            "{body}: {raises:?}"
        );
    }
}

/// A function that is given to another one may be kept, handed back or put
/// into a collection before someone runs it. Each line of `held.txt` does
/// that in its own way, with an exception of its own that comes out where
/// the function is run at last.
#[test]
fn a_function_that_is_kept_ends_where_it_is_run() {
    let mut files = Vec::new();
    let mut main = String::from("fun main() {\n");
    let mut ways = Vec::new();
    for line in include_str!("fixtures/kotlin/held.txt").lines() {
        let (name, code) = line.split_once(": ").unwrap();
        let (declared, body) = code.split_once(" => ").unwrap();
        files.push((
            format!("{name}.kt"),
            format!(
                "package w_{name}\n\nclass Bad : RuntimeException()\nfun bad(): Int {{ throw Bad() }}\n{declared}\nfun go(): Int {{ {body} }}\n"
            ),
        ));
        main.push_str(&format!(
            "    try {{ w_{name}.go() }} catch (e: w_{name}.Bad) {{ }}\n"
        ));
        ways.push((name, code));
    }
    files.push(("Main.kt".to_string(), main + "}\n"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let program = read_files(&files);
    assert_eq!(unsupported(&program), []);
    let missed: Vec<_> = ways
        .iter()
        .filter(|(name, _)| {
            let file = format!("{name}.kt");
            let module = program.modules.iter().find(|m| m.file == file).unwrap();
            let go = module.items.iter().find_map(|i| match i {
                Item::Class(c) if i.jvm().unwrap().file => {
                    c.methods.iter().find(|m| m.function.name == "go")
                }
                _ => None,
            });
            let raises = &go.unwrap().function.raises;
            !raises.contains(&format!("w_{name}.Bad"))
        })
        .collect();
    assert_eq!(missed, Vec::<&(&str, &str)>::new());
}

/// A class that keeps a function for later does not fail when it is
/// initialised, one that runs it does.
#[test]
fn only_a_function_that_runs_makes_its_class_fail() {
    let program = read(
        r#"enum class Op(val sign: String, val f: (Int, Int) -> Int) {
    DIV("/", { a, b -> a / b })
}

object Ran {
    var zero = 0
    val n = made { 1 / zero }
    fun made(f: () -> Int): Int = f()
}

fun divided(op: Op): Int = op.f(1, 0)

fun ran(): Int = Ran.n

fun main() {
    println(divided(Op.DIV))
    println(ran())
}
"#,
    );
    assert_eq!(unsupported(&program), []);
    assert_eq!(jvm(&program, "Op").static_raises, Vec::<String>::new());
    assert_eq!(
        jvm(&program, "Ran").static_raises,
        ["java.lang.ArithmeticException"]
    );
    let main = part(&program, "MainKt");
    for line in [
        "  divided(op: Op) i32",
        "  ran() i32 traps ExceptionInInitializerError",
        "  main() void",
    ] {
        assert!(main.lines().any(|l| l == line), "{line}\n{main}");
    }
}

/// Nobody can tell when a class of the ways with `yes` in `starts.txt` is
/// initialised: they only make a value. The others run code, read or write,
/// or ask what another class has now.
#[test]
fn a_class_that_does_something_when_it_starts_says_so() {
    let mut files = vec![(
        "Other.kt".to_string(),
        "package other\n\nvar count = 1\n".to_string(),
    )];
    let mut main = String::from("fun main() {\n");
    let mut expected = Vec::new();
    for line in include_str!("fixtures/kotlin/starts.txt").lines() {
        let (head, code) = line.split_once(": ").unwrap();
        let (plain, name) = head.split_once(' ').unwrap();
        files.push((
            format!("{name}.kt"),
            format!("package s_{name}\n\nimport other.count\n\n{code}\nfun touch() {{ }}\n"),
        ));
        main.push_str(&format!("    s_{name}.touch()\n"));
        expected.push((name, plain == "yes"));
    }
    files.push(("Main.kt".to_string(), main + "}\n"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let program = read_files(&files);
    assert_eq!(unsupported(&program), []);
    let found: Vec<_> = expected
        .iter()
        .map(|(name, _)| {
            let file = format!("{name}.kt");
            let module = program.modules.iter().find(|m| m.file == file).unwrap();
            let mut types = module.items.iter().map(|i| i.jvm().unwrap());
            (*name, types.find(|t| t.file).unwrap().static_plain)
        })
        .collect();
    assert_eq!(found, expected);
}

/// The compiler looks at a null of the JDK where it goes to a place that has
/// none, but not when it becomes the type argument of something. In
/// `nulls.txt` it gets through, in `checked.txt` it ends in an exception or
/// the program has asked. Each `out()` has its type and whether it can end
/// in that exception, which `main` looks at.
#[test]
fn a_null_of_the_jdk_is_followed_into_what_holds_it() {
    let ways = [
        include_str!("fixtures/kotlin/nulls.txt"),
        include_str!("fixtures/kotlin/checked.txt"),
    ]
    .concat();
    let mut files = vec![
        (
            "Base.kt".to_string(),
            "package base\n\nopen class Box<T>(val held: T) { fun get(): T = held }\n\nvar shared = \"a\"\n".to_string(),
        ),
    ];
    let mut main = String::from("fun main() {\n");
    let mut expected = Vec::new();
    for line in ways.lines() {
        let (head, code) = line.split_once(": ").unwrap();
        let (name, out) = head.split_once(' ').unwrap();
        let code = code.replace("none()", "System.getenv(\"NOPE\")");
        files.push((
            format!("{name}.kt"),
            format!("package n_{name}\n\nimport base.*\n\n{code}\n"),
        ));
        main.push_str(&format!(
            "    try {{ n_{name}.out() }} catch (e: NullPointerException) {{ }}\n"
        ));
        expected.push((name, out.to_string()));
    }
    files.push(("Main.kt".to_string(), main + "}\n"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let program = read_files(&files);
    assert_eq!(unsupported(&program), []);
    let found: Vec<_> = expected
        .iter()
        .map(|(name, _)| {
            let file = format!("{name}.kt");
            let module = program.modules.iter().find(|m| m.file == file).unwrap();
            let out = module.items.iter().find_map(|i| match i {
                Item::Class(c) => c.methods.iter().find(|m| m.function.name == "out"),
                _ => None,
            });
            let out = &out.unwrap().function;
            let mut text = shown(&out.returns).replace("kotlin.", "");
            let mut ends = out.raises.iter().chain(&out.jvm.as_ref().unwrap().traps);
            if ends.any(|e| e == "java.lang.NullPointerException") {
                text.push_str(" NullPointerException");
            }
            (*name, text)
        })
        .collect();
    assert_eq!(found, expected);
}

/// `Sub` has nothing static of its own, but to make one initialises `Base`.
#[test]
fn a_class_starts_the_one_above_it() {
    let program = read(
        r#"open class Base { companion object { val n = "x".toInt() } }
open class Mid(val m: Int) : Base()
class Sub(val k: Int) : Mid(k)

fun made(): Int = Sub(1).k

fun main() {
    println(made())
}
"#,
    );
    assert_eq!(unsupported(&program), []);
    let main = part(&program, "MainKt");
    let line = "  made() i32 traps ExceptionInInitializerError";
    assert!(main.lines().any(|l| l == line), "{main}");
}

/// The compiler shows an array in a data class by its elements. An array in
/// an array has no text of its own there.
#[test]
fn an_array_of_a_data_class_has_a_text() {
    let program = read(
        r#"data class Row(val name: String, val cells: IntArray)
data class Words(val all: Array<String>)
data class Rows(val all: Array<IntArray>)
data class Held<T>(val one: T)

fun main() {
    println(Row("a", intArrayOf(1, 2)))
    println(Row("a", intArrayOf(1, 2)).hashCode())
    println(Words(arrayOf("a")))
    println(Words(arrayOf("a")).hashCode())
    println(Rows(arrayOf(intArrayOf(1))))
    println(Rows(arrayOf(intArrayOf(1))).hashCode())
    println(Held(intArrayOf(1)))
}
"#,
    );
    let text = "text that differs from run to run (toString of an array)";
    let hash = "hash code that differs from run to run (hashCode of an array)";
    assert_eq!(unsupported(&program), [(11, text), (12, hash), (13, text)]);
}

/// `nextInt(5)` starts at 0, so that no number is in `nextInt(0)`.
#[test]
fn a_random_number_needs_a_range() {
    let program = read(
        r#"import kotlin.random.Random

fun none(): Int = Random(1).nextInt(0)
fun below(): Int = Random(1).nextInt(-5)
fun some(): Int = Random(1).nextInt(5)
fun between(): Int = Random(1).nextInt(-5, 5)
fun nothing(): Int = Random(1).nextInt(5, 5)

fun main() {
    println(none() + below() + some() + between() + nothing())
}
"#,
    );
    assert_eq!(unsupported(&program), []);
    let main = part(&program, "MainKt");
    for line in [
        "  none() i32 traps IllegalArgumentException",
        "  below() i32 traps IllegalArgumentException",
        "  some() i32",
        "  between() i32",
        "  nothing() i32 traps IllegalArgumentException",
    ] {
        assert!(main.lines().any(|l| l == line), "{line}\n{main}");
    }
}

/// With a default of another type than the values it is no member of `Map`,
/// but an extension of the library.
#[test]
fn a_default_of_another_type_is_read() {
    let program = read(
        r#"fun named(all: MutableMap<String, Int>, key: String): Any = all.getOrDefault(key, "none")

fun main() {
    println(named(mutableMapOf("a" to 1), "b"))
}
"#,
    );
    assert_eq!(unsupported(&program), []);
    let main = part(&program, "MainKt");
    let line = "  named(all: Map<String, Box(i32)>, key: String) Object";
    assert!(main.lines().any(|l| l == line), "{main}");
}

/// After `x is String` the value is a text, whatever else `x` can be: the
/// object that has none of its own is not shown.
#[test]
fn a_value_that_was_asked_for_its_type_has_the_text_of_it() {
    let program = read(
        r#"class Item(val n: Int)

fun added(a: Any, b: Any): Any {
    if (a is Int && b is Int) return a + b
    if (a is String && b is String) return a + b
    return 0
}

fun shown(a: Any): String = if (a is String) "<$a>" else if (a is Int) a.toString() else "other"

fun summed(all: Array<Any>): Int {
    var sum = 0
    for (each in all) if (each is Int) sum += each
    return sum
}

fun asked(a: Any?): String = a as? String ?: "none"

fun told(a: Any): String = "" + a

fun main() {
    println(added(Item(1), "b") == 0)
    println(shown(Item(2)))
    println(summed(arrayOf(1, Item(3))))
    println(asked(Item(4)))
    println(told(Item(5)))
}
"#,
    );
    assert_eq!(
        unsupported(&program),
        [(19, "text that differs from run to run (toString of Item)")]
    );
}

/// The order of a map is known through the property of a data class that
/// another one overrides, and what a class has from above by the class that
/// declares it. A data class with a text or an `equals` of its own is as
/// good as one without.
#[test]
fn what_is_shown_is_found_through_a_property_and_a_class_above() {
    let program = extract_kotlin(&fixture("shown")).unwrap();
    let stops: Vec<(&str, u32, &str)> = program
        .unsupported
        .iter()
        .map(|u| (u.file.as_str(), u.line, u.construct.as_str()))
        .collect();
    assert_eq!(
        stops,
        [
            (
                "Below.kt",
                9,
                "hash code that differs from run to run (hashCode of Bare)"
            ),
            (
                "Below.kt",
                10,
                "text that differs from run to run (toString of Bare)"
            ),
            (
                "Order.kt",
                7,
                "order that differs from run to run (HashMap by the enum Color)"
            ),
        ]
    );
    let main = part(&program, "BelowKt");
    for line in [
        "low(l: Low, s: String) i32 raises NumberFormatException",
        "far(n: Named) i32 raises NumberFormatException",
        "said(b: Bad) String?",
    ] {
        assert!(main.contains(line), "{line}\n{main}");
    }
    assert!(jvm(&program, "Low").changed);
}

/// A class without an `equals` is told apart by the object wherever two of
/// them are compared or one is in a set or a key of a map, and nowhere else.
/// Each line of `compared.txt` has a class of its own.
#[test]
fn every_comparison_of_a_class_without_equals_is_one_of_its_objects() {
    let mut files = Vec::new();
    let mut main = String::from("fun main() {\n");
    let mut ways = Vec::new();
    for line in include_str!("fixtures/kotlin/compared.txt").lines() {
        let (kind, rest) = line.split_once(' ').unwrap();
        let (name, body) = rest.split_once(": ").unwrap();
        files.push((
            format!("{kind}/{name}.kt"),
            format!("package {kind}.i_{name}\n\nclass P(val n: Int)\n\ndata class W(val p: P)\n\nfun go() {{ {body} }}\n"),
        ));
        let package = if kind == "not" { "`not`" } else { kind };
        main.push_str(&format!("    {package}.i_{name}.go()\n"));
        ways.push((format!("{kind}/{name}.kt"), kind == "compared", body));
    }
    files.push(("Main.kt".to_string(), main + "}\n"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let program = read_files(&files);
    assert_eq!(unsupported(&program), []);
    for (file, expected, body) in ways {
        let module = program.modules.iter().find(|m| m.file == file).unwrap();
        let class = module.items.iter().find(|i| i.name() == "P").unwrap();
        assert_eq!(class.jvm().unwrap().identity, expected, "{file}: {body}");
    }
}

/// The keys of a `Map<*, *>` can be of any class.
#[test]
fn a_map_of_anything_compares_every_class() {
    let read_with = |use_of: &str| {
        read(&format!(
            "class P(val n: Int)\n\nfun main() {{\n    val o: Any = mapOf(1 to P(1))\n    if (o is Map<*, *>) println({use_of})\n}}\n"
        ))
    };
    for (use_of, expected) in [("o.containsKey(1)", true), ("o.size", false)] {
        let program = read_with(use_of);
        assert_eq!(unsupported(&program), [], "{use_of}");
        assert_eq!(jvm(&program, "P").identity, expected, "{use_of}");
    }
}

/// An object is changed after it was made in every way that code outside of
/// its class can set a property of it, and not by a change of what it holds
/// or by its own `init`. Each line of `changed.txt` has a class of its own,
/// and some a function before ` -- `.
#[test]
fn every_way_to_set_a_property_from_outside_is_a_change() {
    let class = r#"open class P(var n: Int = 0) {
    var held: String? = "a"
    val all = ArrayList<String>()
    override fun toString() = "P$n"
}

class Made(start: Int) { var n = 0; init { n = start; for (i in 0..2) n += i } }
"#;
    let mut files = Vec::new();
    let mut main = String::from("fun main() {\n");
    let mut ways = Vec::new();
    for line in include_str!("fixtures/kotlin/changed.txt").lines() {
        let (kind, rest) = line.split_once(' ').unwrap();
        let (name, code) = rest.split_once(": ").unwrap();
        let (declared, body) = code.split_once(" -- ").unwrap_or(("", code));
        files.push((
            format!("{name}.kt"),
            format!("package i_{name}\n\n{class}\n{declared}\n\nfun go() {{ {body} }}\n"),
        ));
        main.push_str(&format!("    i_{name}.go()\n"));
        ways.push((format!("{name}.kt"), kind == "changed", code));
    }
    files.push(("Main.kt".to_string(), main + "}\n"));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let program = read_files(&files);
    assert_eq!(unsupported(&program), []);
    for (file, expected, code) in ways {
        let module = program.modules.iter().find(|m| m.file == file).unwrap();
        let is_changed = |name: &str| {
            let class = module.items.iter().find(|i| i.name() == name).unwrap();
            class.jvm().unwrap().changed
        };
        assert_eq!(is_changed("P"), expected, "{file}: {code}");
        assert!(!is_changed("Made"), "{file}");
    }
}
