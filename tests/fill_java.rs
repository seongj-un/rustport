//! Filling a Java skeleton (issue #344) without a model: the prompts on the
//! tabbook sample and on a small program. Needs a JDK, as
//! `tests/frontend_java.rs` does. `tests/convert_java.rs` fills the bodies.

mod common;

use std::collections::BTreeMap;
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
