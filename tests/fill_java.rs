//! Filling a Java skeleton (issue #344) without a model: the prompts on the
//! tabbook sample and on a small program. Needs a JDK, as
//! `tests/frontend_java.rs` does. `tests/convert_java.rs` fills the bodies.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use common::repo;
use rustport::fill::prompt;
use rustport::frontend_jvm::extract_java;
use rustport::skeleton::{self, Filled, Skeleton, Slot};

fn read(src: &Path) -> (Skeleton, BTreeMap<String, String>) {
    let program = extract_java(src).unwrap();
    let skeleton = skeleton::generate(&program, "probe");
    assert!(skeleton.is_java());
    let source = |m: &rustport::ir::Module| {
        let text = fs::read_to_string(src.join(&m.file)).unwrap();
        (m.file.clone(), text)
    };
    let sources = program.modules.iter().map(source).collect();
    (skeleton, sources)
}

/// What the model is to write of a module.
fn left<'s>(skeleton: &'s Skeleton, module: &str) -> Vec<&'s Slot> {
    let mut slots = skeleton.module_slots(module);
    slots.retain(|s| s.rule_body.is_none());
    slots
}

fn asked(skeleton: &Skeleton, sources: &BTreeMap<String, String>, module: &str) -> String {
    let slots = left(skeleton, module);
    prompt::fill(skeleton, &Filled::default(), module, sources, &slots, &[])
}

/// The rules of the bodies, in the fixed text; what no rule is about is not
/// there.
#[test]
fn the_java_system_prompt_holds_the_rules_of_the_bodies() {
    let (skeleton, _) = read(&repo().join("tests/fixtures/convert/tally/src"));
    let system = prompt::system(&skeleton);
    assert_eq!(system, prompt::SYSTEM_JAVA);
    for rule in [
        "gives Result<_, jvm::Throwable> passes them on",
        "null is None and only an Option can hold it",
        "wrapping_add, wrapping_sub, wrapping_mul and wrapping_neg",
        "jvm::div(a, b)? and jvm::rem(a, b)?",
        "count UTF-16 units",
        "`assert` does nothing",
        "never call class_init()",
        "hello and hello_body, call hello",
        "Overloads have their parameter types in their names (add_int)",
        "a function in a variable is an Rc",
        "A return or an exception of the finally code takes its place.",
        "also when the next one did not open, close the first once unless it is null",
        "equals, hashCode, toString and compareTo of the crate's types go through jvm::Object",
        "HashMap and HashSet are walked in the JDK's order",
        "System.exit(n) is jvm::system::exit(n): it runs no finally and closes nothing",
        "jvm::files::rt_write_string(&path, text, &[])?",
        "only as often, and in no closure but that of jvm::attempt",
        "no todo!() or unimplemented!()",
    ] {
        assert!(system.contains(rule), "{rule}");
    }
    for other in ["TypeScript", "Python", "goroutine", "js::", "py::", "go::"] {
        assert!(!system.contains(other), "{other}");
    }
}

/// With two of one name in a type, the functions that `super` calls say whose
/// they are, and the text says which is which: the wrong one of an enum would
/// call itself without end.
#[test]
fn the_java_system_prompt_tells_the_supers_apart() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
public class Main {
    interface Shape { default String describe() { return "shape"; } }
    interface Loud { default String describe() { return "loud"; } }
    static class Tile implements Shape, Loud {
        public String describe() { return Shape.super.describe() + Loud.super.describe(); }
    }
    static class Wide extends Tile {
        public String describe() { return "wide " + super.describe(); }
    }
    enum Color {
        RED { public String toString() { return "r" + super.toString(); } },
        BLUE;
        public String toString() { return "c" + super.toString(); }
    }
    public static void main(String[] args) {
        System.out.println(new Wide().describe() + Color.RED + Color.BLUE);
    }
}
"#;
    fs::write(dir.path().join("Main.java"), main).unwrap();
    let (skeleton, sources) = read(dir.path());
    let (system, main) = (
        prompt::system(&skeleton),
        asked(&skeleton, &sources, "main_java"),
    );
    for (java, ty, name) in [
        ("super.describe() is", "Wide", "super_describe"),
        ("Shape.super.describe() is", "Tile", "shape_super_describe"),
        ("super.toString() is", "Color", "enum_super_to_string"),
        (
            "in a method of the enum and",
            "Color",
            "color_super_to_string",
        ),
    ] {
        assert!(
            main.contains(&format!("impl {ty} {{ pub fn {name}(&self)")),
            "{name}\n{main}"
        );
        assert!(system.contains(&format!("{java} self.{name}()")), "{name}");
    }
}

/// What every module's request has first is the same text, and its own part
/// comes after: the source, then the functions with what the rules know.
#[test]
fn a_java_prompt_has_the_runtime_the_crate_the_source_and_the_places() {
    let (skeleton, sources) = read(&repo().join("samples/java/tabbook/src"));
    let runtime = prompt::runtime_outline_java(&skeleton);
    let first = asked(&skeleton, &sources, "line");
    let start = &first[..first.find("Java `tabbook/Line.java`:").unwrap()];
    assert!(start.contains(&runtime));
    assert!(start.contains("// ===== src/tab_book.rs (from tabbook/TabBook.java) ====="));
    let modules: Vec<&str> = skeleton
        .modules
        .iter()
        .map(|m| m.name.as_str())
        .filter(|m| !left(&skeleton, m).is_empty())
        .collect();
    assert_eq!(modules.len(), 9, "{modules:?}");
    for module in &modules {
        let prompt = asked(&skeleton, &sources, module);
        assert!(prompt.starts_with(start), "{module}");
        let own = &prompt[start.len()..];
        assert_eq!(own.matches("```java\n").count(), 1, "{module}\n{own}");
        for other in ["TypeScript", "Python", " Go ", "```ts", "```go"] {
            assert!(!prompt.contains(other), "{module}: {other}\n{own}");
        }
        for slot in left(&skeleton, module) {
            let signature = format!("\n- `{}` (", slot.signature.as_ref().unwrap());
            assert!(own.contains(&signature), "{signature}\n{own}");
        }
    }
    let main = asked(&skeleton, &sources, "main_java");
    let own = &main[start.len()..];
    assert!(
        own.starts_with("Java `tabbook/Main.java`:\n\n```java\npackage tabbook;\n"),
        "{own}"
    );
    assert!(
        own.contains("- `pub fn main(args: &jvm::Array<jvm::JString>) -> Result<(), jvm::Throwable>` (method of `Main`, Java `Main.main`)."),
        "{own}"
    );
}

/// The runtime of tabbook is what it uses: files, a map, no scanner, and
/// less than half of the whole.
#[test]
fn a_java_program_sees_the_part_of_the_runtime_it_uses() {
    let (skeleton, _) = read(&repo().join("samples/java/tabbook/src"));
    let runtime = prompt::runtime_outline_java(&skeleton);
    for there in [
        "map",
        "tree_map",
        "files",
        "path",
        "buffered_reader",
        "comparator",
    ] {
        assert!(
            runtime.contains(&format!("(src/jvm/{there}.rs)\n")),
            "{there}"
        );
    }
    for not in [
        "scanner",
        "random",
        "deque",
        "print_writer",
        "tables",
        "tree",
        "disk",
        "stages",
    ] {
        assert!(!runtime.contains(&format!("(src/jvm/{not}.rs)")), "{not}");
    }
    assert!(runtime.len() < 80_000, "{}", runtime.len());

    let (tally, _) = read(&repo().join("tests/fixtures/convert/tally/src"));
    let small = prompt::runtime_outline_java(&tally);
    assert!(!small.contains("(src/jvm/files.rs)"), "{small}");
    assert!(small.len() < 45_000, "{}", small.len());
}

/// `import java.util.*;` names no type, and no member of a `List` or a
/// `PrintStream` is called on what the words of the code say it is.
#[test]
fn a_java_type_that_is_only_named_is_in_the_outline() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
import java.io.*;
import java.util.*;
public class Main {
    static class Random { int next() { return 4; } }
    static String kind(Object o) { return o instanceof List ? "list" : "other"; }
    public static void main(String[] args) {
        boolean quiet = args.length > 0;
        var out = quiet ? System.err : System.out;
        out.println(kind(args) + new Random().next());
    }
}
"#;
    fs::write(dir.path().join("Main.java"), main).unwrap();
    let (skeleton, _) = read(dir.path());
    let runtime = prompt::runtime_outline_java(&skeleton);
    for there in [
        "(src/jvm/list.rs)",
        "(src/jvm/print_stream.rs)",
        "pub fn out() -> PrintStream",
        "pub fn err() -> PrintStream",
    ] {
        assert!(runtime.contains(there), "{there}");
    }
    // The program has a `Random` of its own, and no map.
    for not in ["random", "map"] {
        assert!(!runtime.contains(&format!("(src/jvm/{not}.rs)")), "{not}");
    }
}

/// A place says how to write what its Java code does not show, and the text
/// before it says to call nothing that is not in the outline.
#[test]
fn what_the_places_of_java_call_is_in_the_outline() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
import java.io.*;
import java.nio.file.*;
import java.util.*;
import java.util.stream.*;
public class Main {
    static class Held<T> {
        final T x;
        Held(T x) { this.x = x; }
        boolean has() { return x != null; }
    }
    static boolean none(Object o) { return o == null; }
    static long count(List<String> names, String[] others, int[] more) {
        Map<Integer, List<String>> by = names.stream().collect(Collectors.groupingBy(String::length));
        return by.size() + Stream.of(others).count() + IntStream.of(more).sum();
    }
    static void save(String name) throws IOException {
        try (PrintWriter out = new PrintWriter(name)) { out.println("x"); }
        Files.writeString(Path.of(name), "y");
    }
    public static void main(String[] args) throws IOException {
        System.out.println(count(List.of("a"), args, new int[] {1}) + " " + none(null) + new Held<>("a").has());
        save(args[0]);
    }
}
"#;
    fs::write(dir.path().join("Main.java"), main).unwrap();
    let (skeleton, _) = read(dir.path());
    let runtime = prompt::runtime_outline_java(&skeleton);
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == ':';
    let mut called = BTreeSet::new();
    for hint in skeleton.slots.iter().flat_map(|s| &s.hints) {
        for (at, _) in hint.match_indices("jvm::") {
            let rest = &hint[at..];
            let end = rest.find(|c| !part(c)).unwrap();
            if rest[end..].starts_with('(') {
                called.insert(&rest[..end]);
            }
        }
    }
    for path in [
        "jvm::Object::is_null",
        "jvm::PrintWriter::rt_open",
        "jvm::arrays::int_stream",
        "jvm::arrays::stream",
        "jvm::collectors::grouping_by",
        "jvm::files::rt_write_string",
        "jvm::v",
    ] {
        assert!(called.contains(path), "{path}: {called:?}");
    }
    // In the trait or the methods of the type, or in the file of the module.
    for path in called {
        let parts: Vec<&str> = path.split("::").collect();
        let (of, name) = (parts[parts.len() - 2], parts[parts.len() - 1]);
        let is_type = of.starts_with(char::is_uppercase);
        let (heads, end) = match is_type {
            true => (
                vec![
                    format!("pub trait {of}"),
                    format!("> {of}<"),
                    format!("impl {of} "),
                ],
                "\n}\n",
            ),
            false => (
                vec![
                    format!("// crate::{of} ("),
                    format!("// crate::jvm::{of} ("),
                ],
                "\n\n",
            ),
        };
        let there = heads.iter().flat_map(|head| runtime.match_indices(head));
        let mut there = there.map(|(at, _)| runtime[at..].split(end).next().unwrap());
        let is_there = there.any(|block| {
            block.contains(&format!("fn {name}(")) || block.contains(&format!("fn {name}<"))
        });
        assert!(is_there, "{path}");
    }
}

/// The parts of a class's initialization, which have no name in Java. What a
/// field is of has a name like the fields of the constants of an enum.
#[test]
fn a_place_of_java_says_what_it_gives() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
import java.util.*;
public class Main {
    enum Op {
        ADD("+", 0), MUL("*", 1 + 1);
        final String sign; final int level;
        Op(String sign, int level) { this.sign = sign; this.level = level; }
    }
    static final List<String> NAMES = new ArrayList<>(List.of("a"));
    static class FormFields {
        final String name;
        FormFields(String name) { this.name = name; }
    }
    static final FormFields FORM = new FormFields("f");
    static int seen;
    static { for (Op op : Op.values()) { seen += op.level; NAMES.add(op.sign); } }
    public static void main(String[] args) {
        System.out.println(NAMES + " " + seen + FORM.name);
    }
}
"#;
    fs::write(dir.path().join("Main.java"), main).unwrap();
    let (skeleton, sources) = read(dir.path());
    let prompt = asked(&skeleton, &sources, "main_java");
    let places = &prompt[prompt.find("\nWrite these functions of ").unwrap()..];
    let once = "the code the rules wrote calls it once, at its place in Java's order, and nothing else does.";
    for place in [
        format!("It gives the first value of the static field: {once}"),
        format!("It runs the `static {{ .. }}` block: {once}"),
        format!("It gives the fields of the enum constant: {once}"),
    ] {
        assert!(places.contains(&place), "{place}\n{places}");
    }
    let form = places
        .lines()
        .find(|l| l.contains("-> FormFields`"))
        .unwrap();
    assert!(
        form.contains(" It gives the first value of the static field: "),
        "{form}"
    );
}
