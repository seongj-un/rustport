//! The Java skeleton rules (issue #344) on the tabbook sample, on the
//! frontend's fixtures and on small programs: what the rules write, what
//! they leave to the model and what stops the conversion.
//!
//! These tests need a JDK, as those of the frontend do. Each skeleton is
//! compiled as it stands, and some are run with their bodies written by
//! hand, against what Java 25 printed for the same program.

mod common;

use std::fs;
use std::path::Path;
use std::time::Instant;

use rustport::frontend_jvm::extract_java;
use rustport::ir::Program;
use rustport::skeleton::{self, Filled, Rendered, Skeleton, Slot};

use common::{Run, repo};

/// A Java program and its skeleton.
struct Made {
    program: Program,
    skeleton: Skeleton,
    rendered: Rendered,
}

impl Made {
    fn of(src: &Path) -> Made {
        Made::with(extract_java(src).unwrap())
    }

    fn with(program: Program) -> Made {
        let skeleton = skeleton::generate(&program, "probe");
        assert!(skeleton.is_java());
        let rendered = skeleton.render_alone();
        Made {
            program,
            skeleton,
            rendered,
        }
    }

    /// The program of one file, `Main.java`.
    fn from(main: &str) -> Made {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Main.java"), main).unwrap();
        Made::of(dir.path())
    }

    /// One that nothing stops and whose skeleton compiles.
    #[track_caller]
    fn good(main: &str) -> Made {
        let made = Made::from(main);
        assert_eq!(made.stops(), [] as [&str; 0]);
        made.compiles();
        made
    }

    /// One that uses what the runtime does not have yet: it still compiles.
    #[track_caller]
    fn early(main: &str) -> Made {
        let made = Made::from(main);
        made.compiles();
        made
    }

    /// `Main.java:3: reason`, the frontend's and the rules'.
    fn stops(&self) -> Vec<String> {
        let own = skeleton::java_outside(&self.program);
        let all = self.program.unsupported.iter().chain(&own);
        all.map(|u| format!("{}:{}: {}", u.file, u.line, u.construct))
            .collect()
    }

    #[track_caller]
    fn file(&self, module: &str) -> &str {
        let files = &self.rendered.files;
        files
            .get(&format!("src/{module}.rs"))
            .unwrap_or_else(|| panic!("no {module}: {:?}", files.keys()))
    }

    /// The module of `Main.java` has each of `texts`.
    #[track_caller]
    fn has(&self, texts: &[&str]) {
        let main = self.file("main_java");
        for text in texts {
            assert!(main.contains(text), "no\n{text}\nin\n{main}");
        }
    }

    #[track_caller]
    fn slot(&self, id: &str) -> &Slot {
        let full = format!("main_java::{id}");
        self.skeleton.slot(&full).unwrap_or_else(|| {
            let ids: Vec<&str> = self.skeleton.slots.iter().map(|s| s.id.as_str()).collect();
            panic!("no slot {full}: {ids:?}")
        })
    }

    /// The signature of a slot of `Main.java`: `Tab::add`.
    #[track_caller]
    fn signature(&self, id: &str) -> &str {
        self.slot(id).signature.as_deref().unwrap()
    }

    /// The slots that the model writes.
    fn open(&self) -> Vec<&str> {
        let open = self.skeleton.slots.iter().filter(|s| s.rule_body.is_none());
        open.map(|s| s.id.trim_start_matches("main_java::"))
            .collect()
    }

    #[track_caller]
    fn compiles(&self) {
        let dir = tempfile::tempdir().unwrap();
        rustc(dir.path(), &self.rendered, &["--emit=metadata"]);
    }

    /// What the program prints with `bodies` for the functions left to the
    /// model, by slot.
    #[track_caller]
    fn runs(&self, bodies: &[(&str, &str)]) -> String {
        self.built(bodies).prints("")
    }

    /// The program with `bodies`, to run more than once.
    #[track_caller]
    fn built(&self, bodies: &[(&str, &str)]) -> Built {
        let mut filled = Filled::default();
        for (id, body) in bodies {
            let slot = self.slot(id);
            assert!(slot.rule_body.is_none(), "the rules write {id}");
            let code = format!("{} {{\n{body}\n}}", self.signature(id));
            filled.functions.insert(slot.id.clone(), code);
        }
        let missing: Vec<&str> = self
            .open()
            .into_iter()
            .filter(|id| !bodies.iter().any(|b| b.0 == *id))
            .collect();
        assert_eq!(missing, [] as [&str; 0], "without a body");
        let dir = tempfile::tempdir().unwrap();
        rustc(
            dir.path(),
            &self.skeleton.render(&filled),
            &["-C", "debuginfo=0"],
        );
        Built(dir)
    }

    /// What the model is told of the slot, without the exceptions.
    #[track_caller]
    fn told(&self, id: &str) -> Vec<&str> {
        let hints = self.slot(id).hints.iter().map(String::as_str);
        hints.filter(|h| !h.contains("end in `")).collect()
    }
}

/// A program that is ready to run, `out` in its folder.
struct Built(tempfile::TempDir);

impl Built {
    /// What it prints for `input`, in a new and empty folder.
    #[track_caller]
    fn prints(&self, input: &str) -> String {
        self.prints_in(tempfile::tempdir().unwrap().path(), input)
    }

    #[track_caller]
    fn prints_in(&self, folder: &Path, input: &str) -> String {
        let mut run = Run::new(self.0.path().join("out"));
        let out = run.current_dir(folder).input(input).output().unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        text(out.stdout) + &text(out.stderr)
    }
}

/// A Java crate needs nothing but the standard library.
#[track_caller]
fn rustc(dir: &Path, rendered: &Rendered, more: &[&str]) {
    for (path, text) in &rendered.files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let out = Run::new("rustc")
        .args(["--edition", "2021", "--crate-name", "probe"])
        .args(["-A", "warnings", "-o"])
        .arg(dir.join("out"))
        .args(more)
        .arg(dir.join("src/main.rs"))
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{errors}");
}

#[test]
fn a_record_is_a_value_with_what_java_adds() {
    let made = Made::early(
        r#"
import java.util.List;
public class Main {
    record Row(String name, int amount, List<String> tags) {}
    record Empty() {}
    record Range(int from, int to) {
        Range {
            if (from > to) throw new IllegalArgumentException("from " + from);
        }
        Range(int to) { this(0, to); }
        int width() { return to - from; }
        public int from() { return from + 1; }
    }
    public static void main(String[] args) {
        System.out.println(new Row("a", 1, List.of("x")) + "" + new Empty() + new Range(3).width());
    }
}
"#,
    );
    made.has(&[
        "/// Java record `Main$Row`: a value that never changes.\n#[derive(Clone)]\npub struct Row {\n    pub name: jvm::JString,\n    pub amount: i32,\n    pub tags: jvm::List<jvm::JString>,\n}\n",
        "        \"Main$Row\"\n",
        "        jvm::objects::equals(&self.tags, &other.tags)\n            && jvm::objects::equals(&self.amount, &other.amount)\n            && jvm::objects::equals(&self.name, &other.name)\n",
        "        jvm::concat!(\"Row[name=\", self.name, \", amount=\", self.amount, \", tags=\", self.tags, \"]\")\n",
        "    pub fn new(name: jvm::JString, amount: i32, tags: jvm::List<jvm::JString>) -> Row {\n        Row {\n            name,\n            amount,\n            tags,\n        }\n    }\n",
        "    pub fn name(&self) -> jvm::JString {\n        self.name.clone()\n    }\n",
        "    pub fn amount(&self) -> i32 {\n        self.amount\n    }\n",
        "pub struct Empty {\n}\n",
        "        jvm::concat!(\"Empty[]\")\n",
        "        jvm::hash::of_record([])\n",
    ]);
    // Two constructors, and the checks of the first.
    assert_eq!(
        made.signature("Range::new_int_int"),
        "pub fn new_int_int(from: i32, to: i32) -> Result<Range, jvm::Throwable>"
    );
    assert_eq!(
        made.signature("Range::new_int"),
        "pub fn new_int(to: i32) -> Result<Range, jvm::Throwable>"
    );
    // An accessor written in Java is the model's, the other is not.
    assert_eq!(
        made.open(),
        [
            "Main::main",
            "Range::new_int_int",
            "Range::new_int",
            "Range::width",
            "Range::from_"
        ]
    );
}

#[test]
fn a_record_is_a_handle_where_its_copies_would_not_do() {
    let made = Made::good(
        r#"
public class Main {
    record Node(int value, Node next) {}
    record Asked(int value) {}
    record Plain(int value, Asked asked) {}
    static boolean same(Asked a, Asked b) { return a == b; }
    public static void main(String[] args) {
        Asked a = new Asked(1);
        System.out.println(same(a, a) + "" + new Node(1, null).value() + new Plain(1, a).value());
    }
}
"#,
    );
    made.has(&[
        "pub struct Node(pub Rc<NodeFields>);",
        "    pub next: Option<Node>,\n",
        // Its equality is still that of a record.
        "    fn equals(&self, other: &Self) -> bool {\n        Rc::ptr_eq(&self.0, &other.0)\n            || jvm::objects::equals(&self.next, &other.next)\n            && jvm::objects::equals(&self.value, &other.value)\n    }\n",
        "    fn same(&self, other: &Self) -> bool {\n        Rc::ptr_eq(&self.0, &other.0)\n    }\n",
        "        Node(Rc::new(NodeFields {\n            value,\n            next,\n        }))\n",
        "pub struct Asked(pub Rc<AskedFields>);",
        "pub struct Plain {\n    pub value: i32,\n    pub asked: Asked,\n}\n",
    ]);
}

#[test]
fn a_class_is_a_handle_and_only_what_changes_is_a_cell() {
    let made = Made::early(
        r#"
import java.util.ArrayList;
import java.util.List;
public class Main {
    static class Tab {
        private final List<String> lines = new ArrayList<>();
        private double paid;
        private String note;
        final int limit;
        long count = 7L;
        Tab(int limit) { this.limit = limit; }
        void pay(double amount) { paid += amount; note = "paid"; count++; }
        String note(boolean always) { return note == null && always ? "none" : note; }
        int[] halves(int[] all, char mark, Integer most) { return all; }
    }
    static class Quiet {
        int a = 1;
        boolean b;
        String s = "x\n";
    }
    static class Unused { static int one() { return 1; } }
    public static void main(String[] args) {
        Tab tab = new Tab(3);
        tab.pay(1.5);
        System.out.println(tab.note(true) + tab.paid + tab.lines.size() + new Quiet().s + Unused.one() + tab.halves(new int[1], 'a', 1).length);
    }
}
"#,
    );
    made.has(&[
        "pub struct TabFields {\n    pub lines: jvm::List<jvm::JString>,\n    pub paid: jvm::Field<f64>,\n    pub note: jvm::Field<Option<jvm::JString>>,\n    pub limit: i32,\n    pub count: jvm::Field<i64>,\n}\n",
        "#[derive(Clone)]\npub struct Tab(pub Rc<TabFields>);\n",
        "        Rc::ptr_eq(&self.0, &other.0)\n",
        "        jvm::hash::identity(&self.0)\n",
        "        jvm::identity_text(self.class_name())\n",
        // The constructor Java adds, with literal initialisers.
        "    pub fn new() -> Quiet {\n        Quiet(Rc::new(QuietFields {\n            a: 1,\n            b: false,\n            s: \"x\\n\".into(),\n        }))\n    }\n",
        // Nothing makes one.
        "/// Java class `Main$Unused`: static members only.\npub struct Unused;\n",
        "pub struct Main;\n",
    ]);
    assert_eq!(made.signature("Tab::new"), "pub fn new(limit: i32) -> Tab");
    assert_eq!(
        made.signature("Tab::note"),
        "pub fn note(&self, always: bool) -> Option<jvm::JString>"
    );
    assert_eq!(
        made.signature("Tab::halves"),
        "pub fn halves(&self, all: &jvm::Array<i32>, mark: u16, most: i32) -> jvm::Array<i32>"
    );
    // The source of a constructor has the initialisers it runs.
    let source = &made.slot("Tab::new").ts_source;
    let first = "// For each object, after super(..):\nprivate final List<String> lines";
    assert!(source.starts_with(first), "{source}");
    let then = "long count = 7L;\n// Then the constructor:\nTab(int limit)";
    assert!(source.contains(then), "{source}");
}

#[test]
fn methods_of_object_answer_for_the_runtime() {
    let made = Made::good(
        r##"
public class Main {
    static class Key implements Comparable<Key> {
        final int id;
        Key(int id) { this.id = id; }
        @Override public boolean equals(Object other) { return other instanceof Key k && k.id == id; }
        @Override public int hashCode() { return id; }
        @Override public String toString() { return "#" + id; }
        @Override public int compareTo(Key other) { return Integer.compare(id, other.id); }
    }
    public static void main(String[] args) {
        System.out.println(new Key(1).equals(new Key(1)) + "" + new Key(2) + new Key(1).compareTo(new Key(2)));
    }
}
"##,
    );
    made.has(&[
        "    fn equals(&self, other: &Self) -> bool {\n        Key::equals(self, &Some(jvm::v(other)))\n    }\n",
        "    fn hash_code(&self) -> i32 {\n        Key::hash_code(self)\n    }\n",
        "    fn to_jstring(&self) -> jvm::JString {\n        Key::to_string(self)\n    }\n",
        "    fn compare_to(&self, other: &Self) -> Option<i32> {\n        Some(Key::compare_to(self, other))\n    }\n",
    ]);
    let printed = made.runs(&[
        ("Key::new", "Key(Rc::new(KeyFields { id }))"),
        ("Key::equals", "other.as_ref().and_then(|o| o.downcast::<Key>()).is_some_and(|k| k.id == self.id)"),
        ("Key::hash_code", "self.id"),
        ("Key::to_string", "jvm::concat!(\"#\", self.id)"),
        ("Key::compare_to", "jvm::integer::compare(self.id, other.id)"),
        (
            "Main::main",
            "jvm::system::out_println(&jvm::concat!(jvm::Object::equals(&Key::new(1), &Key::new(1)), \"\", Key::new(2), Key::new(1).compare_to(&Key::new(2))));",
        ),
    ]);
    assert_eq!(printed, "true#2-1\n");
}

#[test]
fn every_overload_has_the_types_in_its_name() {
    let made = Made::good(
        r#"
public class Main {
    interface Sink { void add(int x); void add(Object x); }
    static class All implements Sink {
        public void add(int x) {}
        public void add(Object x) {}
        void add(Integer x, int[] y) {}
        void add() {}
        void one(String s) {}
    }
    static int match(int type) { return type; }
    static int clone(int self) { return self; }
    static int fn(int a, int A) { return a + A; }
    public static void main(String[] args) {
        new All().add(1);
        System.out.println(match(1) + clone(2) + fn(3, 4));
    }
}
"#,
    );
    assert_eq!(
        made.signature("All::add_int"),
        "pub fn add_int(&self, x: i32)"
    );
    assert_eq!(
        made.signature("All::add_object"),
        "pub fn add_object(&self, x: &jvm::V)"
    );
    assert_eq!(
        made.signature("All::add_integer_int_array"),
        "pub fn add_integer_int_array(&self, x: i32, y: &jvm::Array<i32>)"
    );
    assert_eq!(made.signature("All::add"), "pub fn add(&self)");
    assert_eq!(
        made.signature("All::one"),
        "pub fn one(&self, s: &jvm::JString)"
    );
    // The interface has the same names.
    assert_eq!(
        made.signature("Sink::add_int"),
        "pub fn add_int(&self, x: i32)"
    );
    // The model is told which one of them it is.
    assert_eq!(made.slot("All::add_int").ts_name, "Main.All.add(int)");
    assert_eq!(made.slot("All::one").ts_name, "Main.All.one");
    // Words of Rust, and names the rules use.
    assert_eq!(
        made.signature("Main::r#match"),
        "pub fn r#match(r#type: i32) -> i32"
    );
    assert_eq!(
        made.signature("Main::clone_"),
        "pub fn clone_(self_: i32) -> i32"
    );
    assert_eq!(
        made.signature("Main::r#fn"),
        "pub fn r#fn(a: i32, a2: i32) -> i32"
    );
}

#[test]
fn a_constant_is_a_const_and_other_static_fields_are_cells() {
    let made = Made::early(
        r#"
import java.util.ArrayList;
import java.util.List;
public class Main {
    static final int MAX = 4 * 1024;
    static final long BIG = Long.MIN_VALUE;
    static final String NAME = "a\"b" + MAX;
    static final char MARK = 'x';
    static final double HALF = 0.5;
    static final float THIRD = 0.1f;
    static final double NONE = 0.0 / 0.0;
    static final double MOST = Double.POSITIVE_INFINITY;
    static final boolean ON = true;
    static int count;
    static int start = 5;
    static class Log {
        static final List<String> LINES = new ArrayList<>();
        static String last = "none";
        static int lines() { return LINES.size(); }
    }
    public static void main(String[] args) {
        count++;
        start = start + count;
        Log.last = "x";
        System.out.println(MAX + BIG + NAME + MARK + HALF + THIRD + NONE + MOST + ON + count + Log.lines() + Log.last);
    }
}
"#,
    );
    made.has(&[
        "    pub const MAX: i32 = 4096;\n    pub const BIG: i64 = -9223372036854775808;\n    pub const NAME: &'static str = \"a\\\"b4096\";\n    pub const MARK: u16 = 120;\n    pub const HALF: f64 = 0.5;\n    pub const THIRD: f32 = 0.1;\n    pub const NONE: f64 = f64::NAN;\n    pub const MOST: f64 = f64::INFINITY;\n    pub const ON: bool = true;\n",
        // Nothing that runs: the cells start with the values.
        "thread_local! {\n    static MAIN_COUNT: jvm::Static<i32> = const { jvm::Static::new(0) };\n    static MAIN_START: jvm::Static<i32> = const { jvm::Static::new(5) };\n}\n",
        "    pub fn count() -> i32 {\n        MAIN_COUNT.with(|x| x.get())\n    }\n\n    pub fn set_count(x: i32) {\n        MAIN_COUNT.with(|f| f.set(x))\n    }\n",
        // A list is made at the first use.
        "    static LOG_CLASS_INIT: jvm::ClassInit = const { jvm::ClassInit::new(\"Main$Log\") };\n    static LOG_LINES: jvm::Static<jvm::List<jvm::JString>> = const { jvm::Static::unset() };\n    static LOG_LAST: jvm::Static<jvm::JString> = const { jvm::Static::unset() };\n",
        "                let value = Log::init_lines2();\n                LOG_LINES.with(|x| x.set(value));\n                LOG_LAST.with(|x| x.set(\"none\".into()));\n                Ok(())\n",
        // The method has the name `lines`.
        "    pub fn lines2() -> jvm::List<jvm::JString> {\n        Log::class_init();\n        LOG_LINES.with(|x| x.get())\n    }\n",
        "    pub fn lines() -> i32 {\n        todo!()\n    }\n",
    ]);
    // A `final` field with its value has nothing to set it.
    assert!(!made.file("main_java").contains("fn set_lines"));
}

#[test]
fn a_class_whose_initialiser_can_be_seen_runs_it_at_its_first_use() {
    let made = Made::good(
        r#"
public class Main {
    static class Base {
        static int made;
        static { System.out.println("base"); }
        int x;
    }
    static class Loud extends Base {
        static final int[] TABLE;
        static { System.out.println("loud"); TABLE = new int[] {1, 2}; }
        Loud() { made++; }
        static void hello() { System.out.println("hello"); }
        void there() { System.out.println("there"); }
    }
    static class Bad {
        static final int VALUE = Integer.parseInt("x");
        static void use() {}
    }
    static { System.out.println("main"); }
    public static void main(String[] args) {
        System.out.println("start");
        Loud.hello();
        new Loud().there();
        System.out.println(Loud.TABLE[1] + Base.made);
        try {
            Bad.use();
        } catch (Throwable e) {
            System.out.println(e.getCause());
        }
    }
}
"#,
    );
    made.has(&[
        "    pub fn hello() {\n        Loud::class_init();\n        Loud::hello_body()\n    }\n",
        "    pub fn new() -> Loud {\n        Loud::class_init();\n        Loud::new_body()\n    }\n",
        // The class above first.
        "                Base::class_init();\n                Loud::init_static();\n",
        "    fn init_value() -> Result<i32, jvm::Throwable> {\n",
        // Set by the block.
        "    pub fn set_table(x: jvm::Array<i32>) {\n",
    ]);
    // `there` needs an object, and the class of `main` starts before it.
    assert_eq!(made.slot("Loud::there").rule_body, None);
    assert_eq!(made.slot("Main::main").rule_body, None);
    let main = &made.rendered.files["src/main.rs"];
    let start = "        crate::main_java::Main::class_init();\n        crate::main_java::Main::main(&args)";
    assert!(main.contains(start), "{main}");
    let say = |text: &str| format!("jvm::system::out_println({text:?});");
    let raises = made.signature("Main::main").contains("Result");
    let run = "jvm::system::out_println(\"start\");
            Loud::hello();
            Loud::new().there();
            jvm::system::out_println(&(Loud::table().get(1).or_throw() + Base::made()));
            match jvm::attempt(|| { Bad::r#use(); Ok(()) }) {
                Err(e) if e.is_instance(\"java.lang.ExceptionInInitializerError\") => jvm::system::out_println(&e.get_cause()),
                other => other.or_throw(),
            }";
    let run = if raises {
        format!("{run}\nOk(())")
    } else {
        run.to_string()
    };
    let printed = made.runs(&[
        ("Base::init_static", &say("base")),
        ("Loud::init_static", &format!("{} Loud::set_table(jvm::Array::of([1, 2]));", say("loud"))),
        ("Loud::new_body", "Base::set_made(Base::made() + 1); Loud(Rc::new(LoudFields { base: BaseFields::new() }))"),
        ("Loud::hello_body", &say("hello")),
        ("Loud::there", &say("there")),
        ("Bad::init_value", "jvm::integer::parse_int(\"x\")"),
        ("Bad::use_body", ""),
        ("Main::init_static", &say("main")),
        ("Main::main", &run),
    ]);
    // What Java 25 prints.
    assert_eq!(
        printed,
        "main\nstart\nbase\nloud\nhello\nthere\n3\njava.lang.NumberFormatException: For input string: \"x\"\n"
    );
}

/// What a generic class has without an object is of a type beside it, and so
/// is its initialiser, whoever calls it: its constructors, the class below
/// it and the start of the program.
#[test]
fn a_generic_class_is_initialised_by_the_type_beside_it() {
    let made = Made::good(
        r#"
public class Main<M> {
    static class Base<T> {
        static int made;
        static { System.out.println("base"); }
        final T value;
        Base(T value) { this.value = value; made++; }
    }
    static class Loud<T> extends Base<T> {
        static { System.out.println("loud"); }
        Loud(T value) { super(value); }
    }
    static class Alone<T> {
        static int made;
        static { System.out.println("alone"); }
        final T value;
        Alone(T value) { this.value = value; made++; }
        static String kind() { return "kind"; }
    }
    static { System.out.println("main"); }
    public static void main(String[] args) {
        System.out.println("start");
        System.out.println(new Loud<>("a").value + new Base<>(1).value + Base.made);
        System.out.println(new Alone<>("b").value + Alone.made + Alone.kind());
    }
}
"#,
    );
    let main = &made.rendered.files["src/main.rs"];
    let start = "        crate::main_java::MainClass::class_init();\n        crate::main_java::MainClass::main(&args)";
    assert!(main.contains(start), "{main}");
    let say = |text: &str| format!("jvm::system::out_println({text:?});");
    let printed = made.runs(&[
        ("BaseClass::init_static", &say("base")),
        (
            "BaseFields::new",
            "BaseClass::set_made(BaseClass::made() + 1); BaseFields { value }",
        ),
        ("LoudClass::init_static", &say("loud")),
        (
            "Loud::new_body",
            "Loud(Rc::new(LoudFields { base: BaseFields::new(value) }))",
        ),
        ("AloneClass::init_static", &say("alone")),
        (
            "Alone::new_body",
            "AloneClass::set_made(AloneClass::made() + 1); Alone(Rc::new(AloneFields { value }))",
        ),
        ("AloneClass::kind_body", "\"kind\".into()"),
        ("MainClass::init_static", &say("main")),
        (
            "MainClass::main",
            r#"jvm::system::out_println("start");
let loud = Loud::new(jvm::JString::from("a"));
let base = Base::new(1);
jvm::system::out_println(&jvm::concat!(loud.value, base.value, BaseClass::made()));
let alone = Alone::new(jvm::JString::from("b"));
jvm::system::out_println(&jvm::concat!(alone.value, AloneClass::made(), AloneClass::kind()));"#,
        ),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "main\nstart\nbase\nloud\na12\nalone\nb1kind\n");
}

#[test]
fn an_enum_has_its_fields_and_the_bodies_of_its_constants() {
    let made = Made::good(
        r#"
public class Main {
    enum Color { RED, DARK_GREEN }
    enum Op {
        PLUS("+", 1) { int apply(int a, int b) { return a + b; } },
        TIMES("*", 2) { int apply(int a, int b) { return a * b; } @Override String shown() { return "x"; } };
        static final Op LAST = TIMES;
        final String sign;
        private final int level;
        Op(String sign, int level) { this.sign = sign; this.level = level; }
        abstract int apply(int a, int b);
        String shown() { return sign; }
        boolean over(Op other) { return level > other.level; }
    }
    public static void main(String[] args) {
        for (Op op : Op.values()) {
            System.out.println(op + op.shown() + op.sign + op.apply(3, 4) + op.over(Op.PLUS) + op.ordinal());
        }
        System.out.println(Color.DARK_GREEN + "" + Op.LAST + Op.valueOf("PLUS").compareTo(Op.TIMES));
    }
}
"#,
    );
    made.has(&[
        "#[derive(Clone, Copy, PartialEq, Eq)]\npub enum Color {\n    Red,\n    DarkGreen,\n}\n",
        "            Color::DarkGreen => \"DARK_GREEN\",\n",
        "        vec![Op::Plus, Op::Times]\n",
        "        OP_CONSTANT_FIELDS.with(|x| x.get(*self as usize))\n",
        // Arguments that are literals leave nothing to the model.
        "    fn init_plus() -> OpFields {\n        OpFields::new(\"+\".into(), 1)\n    }\n",
        "        match self {\n            Op::Plus => self.plus_apply(a, b),\n            Op::Times => self.times_apply(a, b),\n        }\n",
        "        match self {\n            Op::Times => self.times_shown(),\n            _ => self.op_shown(),\n        }\n",
    ]);
    let printed = made.runs(&[
        ("Op::init_last", "Op::Times"),
        ("Op::op_shown", "self.sign.clone()"),
        ("Op::over", "self.level > other.level"),
        ("Op::plus_apply", "a.wrapping_add(b)"),
        ("Op::times_apply", "a.wrapping_mul(b)"),
        ("Op::times_shown", "\"x\".into()"),
        ("OpFields::new", "OpFields { sign, level }"),
        (
            "Main::main",
            "for op in Op::values() {
                jvm::system::out_println(&jvm::concat!(op, op.shown(), op.sign, op.apply(3, 4), op.over(Op::Plus), op.ordinal()));
            }
            jvm::system::out_println(&jvm::concat!(Color::DarkGreen, \"\", Op::last(), Op::Plus.ordinal() - Op::Times.ordinal()));",
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(
        printed,
        "PLUS++7false0\nTIMESx*12true1\nDARK_GREENTIMES-1\n"
    );
}

/// Code of the fixed text of the prompts, as it is there, in a program: it
/// compiles and does what Java does. A constructor, an exception of the
/// program and one below it, a lambda for an interface of the program, a
/// shift, and resources of which one fails to open, to close or is null.
#[test]
fn the_code_in_the_java_prompt_does_what_java_does() {
    let made = Made::good(PROMPTED);
    let system = rustport::fill::prompt::system(&made.skeleton);
    let told = |code: &str| {
        assert!(system.contains(code), "the prompt has no {code}");
        code.to_string()
    };
    let throw = told("return Err(e.into())");
    // `made` and what is between the braces are of each class.
    let own = told("NotFound::with_super(made, NotFoundFields { .. })");
    let tab = told("Tab(Rc::new(TabFields { .. }))").replace("..", "name, fails");
    let stop = own.replace("NotFound", "Stop").replace("..", "code");
    let gone = told("NotFound::with_super(made)").replace("NotFound", "Gone");
    let own = own.replace("..", "key");
    let rule = told("Rule::from_fn(|word, most| word.length() > most)");
    let shift = told("jvm::shl(a, n)");
    let suppress = told("e.add_suppressed(&closing)?");
    // The resource `r`, once `out` is what came of all that follows it.
    let close = |r: &str| {
        format!(
            r#"let closed = jvm::attempt(|| {r}.close());
match (out, closed) {{
    (Err(e), Err(closing)) => {{
        {suppress};
        Err(e)
    }}
    (Ok(_), Err(closing)) => Err(closing),
    (out, Ok(())) => out,
}}"#
        )
    };
    let (close_a, close_b) = (close("a"), close("b"));
    let printed = made.runs(&[
        (
            "NotFound::new",
            &format!("let made = jvm::Throwable::new(\"java.lang.Exception\", jvm::concat!(\"no \", key));\n{own}"),
        ),
        (
            "Gone::new",
            &format!("let made = NotFound::new(jvm::concat!(key, \"!\"));\n{gone}"),
        ),
        (
            "Stop::new",
            &format!("let made = jvm::Throwable::new(\"java.lang.RuntimeException\", jvm::concat!(\"stop \", code));\n{stop}"),
        ),
        (
            "Tab::new",
            &format!(
                r#"if name.is_empty() {{
    let e = NotFound::new("name".into());
    {throw};
}}
jvm::system::out_println(&jvm::concat!("open ", name));
Ok({tab})"#
            ),
        ),
        (
            "Tab::close",
            &format!(
                r#"jvm::system::out_println(&jvm::concat!("close ", self.name));
if self.fails {{
    let e = NotFound::new(jvm::concat!("close of ", self.name));
    {throw};
}}
Ok(())"#
            ),
        ),
        (
            "Main::opened",
            &format!(
                r#"let out = jvm::attempt(|| {{
    let a = Tab::new("a".into(), fails)?;
    let out = jvm::attempt(|| {{
        let Some(second) = second else {{
            jvm::system::out_println("body");
            return Ok(Some("used".into()));
        }};
        let b = Tab::new(second.clone(), fails)?;
        let out = jvm::attempt(|| {{
            jvm::system::out_println("body");
            if body {{
                let e = NotFound::new("body".into());
                {throw};
            }}
            Ok(Some("used".into()))
        }});
        {close_b}
    }});
    {close_a}
}});
let out = jvm::attempt(|| match out {{
    Err(e) => match NotFound::catch(&e) {{
        Some(e) => Ok(e.get_message()),
        None => Err(e),
    }},
    out => out,
}});
jvm::system::out_println("finally");
out.or_throw()"#
            ),
        ),
        (
            "Main::end",
            &format!(
                r#"let a = Tab::new("a".into(), true)?;
let out = jvm::attempt(|| {{
    let b = Tab::new("b".into(), true)?;
    let out: Result<(), _> = jvm::attempt(|| {{
        let e = Stop::new(3);
        {throw};
    }});
    {close_b}
}});
{close_a}"#
            ),
        ),
        (
            "Main::look",
            &format!(
                r#"let out: Result<jvm::JString, _> = jvm::attempt(|| {{
    if key.is_empty() {{
        let e = Gone::new("key".into());
        {throw};
    }}
    let e = NotFound::new(key.clone());
    {throw};
}});
let e = match out {{
    Ok(x) => return x,
    Err(e) => e,
}};
if let Some(e) = Gone::catch(&e) {{
    return jvm::concat!("gone ", NotFound::from(e).fields.key);
}}
let e = NotFound::catch(&e).unwrap();
jvm::concat!("not found ", e.fields.key, " ", e)"#
            ),
        ),
        (
            "Tab::to_string",
            &format!(
                r#"if self.fails {{
    let e = Stop::new(7);
    {throw};
}}
Ok(jvm::concat!("tab ", self.name))"#
            ),
        ),
        (
            "Main::show",
            r#"match jvm::attempt(|| Ok(jvm::concat!("", tab))) {
    Ok(shown) => shown,
    Err(e) => match Stop::catch(&e) {
        Some(e) => jvm::concat!("stop ", e.fields.code),
        None => jvm::throw(e),
    },
}"#,
        ),
        ("Main::shifted", &shift),
        (
            "Main::main",
            &format!(
                r#"let rule = {rule};
let step = Step::from_fn(|n| {{
    if n > 1 {{
        let e = NotFound::new(jvm::concat!("step ", n));
        {throw};
    }}
    Ok(n.wrapping_add(1))
}});
let four = "four".into();
jvm::system::out_println(&jvm::concat!(rule.ok(&four, 3), " ", rule.ok(&four, 4), " ", Main::shifted(1, 40)));
let out = jvm::attempt(|| {{
    jvm::system::out_println(&step.next(1)?);
    jvm::system::out_println(&step.next(2)?);
    Ok(())
}});
if let Err(e) = out {{
    let e = NotFound::catch(&e).ok_or(e)?;
    jvm::system::out_println(&e.get_message());
}}
jvm::system::out_println(&jvm::concat!(Main::look(&"".into()), ", ", Main::look(&"x".into())));
for (second, fails, body) in [(Some("b"), false, false), (Some(""), false, false), (Some("b"), true, false), (Some("b"), true, true), (None, true, false)] {{
    jvm::system::out_println(&Main::opened(&second.map(jvm::JString::from), fails, body));
}}
let (c, d) = (Tab::new("c".into(), false)?, Tab::new("d".into(), true)?);
jvm::system::out_println(&jvm::concat!(Main::show(&c), ", ", Main::show(&d)));
Main::end()"#
            ),
        ),
    ]);
    assert_eq!(printed, PROMPTED_PRINTS);
}

const PROMPTED: &str = r#"
public class Main {
    interface Rule { boolean ok(String word, int most); }
    interface Step { int next(int n) throws NotFound; }
    static class NotFound extends Exception {
        final String key;
        NotFound(String key) { super("no " + key); this.key = key; }
    }
    static class Gone extends NotFound {
        Gone(String key) { super(key + "!"); }
    }
    static class Stop extends RuntimeException {
        private final int code;
        Stop(int code) { super("stop " + code); this.code = code; }
    }
    static class Tab implements AutoCloseable {
        private final String name;
        private final boolean fails;
        Tab(String name, boolean fails) throws NotFound {
            if (name.isEmpty()) throw new NotFound("name");
            System.out.println("open " + name);
            this.name = name;
            this.fails = fails;
        }
        @Override public void close() throws NotFound {
            System.out.println("close " + name);
            if (fails) throw new NotFound("close of " + name);
        }
        @Override public String toString() {
            if (fails) throw new Stop(7);
            return "tab " + name;
        }
    }
    static String opened(String second, boolean fails, boolean body) {
        try (Tab a = new Tab("a", fails); Tab b = second == null ? null : new Tab(second, fails)) {
            System.out.println("body");
            if (body) throw new NotFound("body");
            return "used";
        } catch (NotFound e) {
            return e.getMessage();
        } finally {
            System.out.println("finally");
        }
    }
    static String show(Tab tab) {
        try {
            return "" + tab;
        } catch (Stop e) {
            return "stop " + e.code;
        }
    }
    static void end() throws NotFound {
        try (Tab a = new Tab("a", true); Tab b = new Tab("b", true)) {
            throw new Stop(3);
        }
    }
    static String look(String key) {
        try {
            if (key.isEmpty()) throw new Gone("key");
            assert key.equals("never asked") : "assert ran";
            throw new NotFound(key);
        } catch (Gone e) {
            return "gone " + e.key;
        } catch (NotFound e) {
            return "not found " + e.key + " " + e;
        }
    }
    static int shifted(int a, long n) { return a << n; }
    public static void main(String[] args) throws NotFound {
        Rule rule = (word, most) -> word.length() > most;
        Step step = n -> { if (n > 1) throw new NotFound("step " + n); return n + 1; };
        System.out.println(rule.ok("four", 3) + " " + rule.ok("four", 4) + " " + shifted(1, 40L));
        try {
            System.out.println(step.next(1));
            System.out.println(step.next(2));
        } catch (NotFound e) {
            System.out.println(e.getMessage());
        }
        System.out.println(look("") + ", " + look("x"));
        System.out.println(opened("b", false, false));
        System.out.println(opened("", false, false));
        System.out.println(opened("b", true, false));
        System.out.println(opened("b", true, true));
        System.out.println(opened(null, true, false));
        System.out.println(show(new Tab("c", false)) + ", " + show(new Tab("d", true)));
        end();
    }
}
"#;

/// What Java 25 prints, without the lines of the stack.
const PROMPTED_PRINTS: &str = "\
true false 256
2
no step 2
gone key!, not found x Main$NotFound: no x
open a
open b
body
close b
close a
finally
used
open a
close a
finally
no name
open a
open b
body
close b
close a
finally
no close of b
open a
open b
body
close b
close a
finally
no body
open a
body
close a
finally
no close of a
open c
open d
tab c, stop 7
open a
open b
close b
close a
Exception in thread \"main\" Main$Stop: stop 3
\tSuppressed: Main$NotFound: no close of b
\tSuppressed: Main$NotFound: no close of a
";

/// How the constructor of an exception ends, unless it hands all to another.
#[test]
fn a_constructor_of_an_exception_says_what_it_ends_in() {
    let other = "        Refused() { this(-1); }\n";
    let made = Made::good(&REFUSED.replace(
        "    }\n    static class Worse",
        &format!("{other}    }}\n    static class Worse"),
    ));
    assert_eq!(
        made.told("Refused::new_int"),
        [
            "It ends in `Refused::with_super(made, RefusedFields { .. })`, where `made` is what `super(..)` makes: a `jvm::Throwable` of the class \"java.lang.RuntimeException\"."
        ]
    );
    assert_eq!(made.told("Refused::new"), [] as [&str; 0]);
    assert_eq!(
        made.told("Worse::new"),
        [
            "It ends in `Worse::with_super(made)`, where `made` is what `super(..)` makes: the `Refused` that one of its constructors gives."
        ]
    );
}

/// Java makes one object of an exception, whichever constructor runs. Here
/// `with_super` of the class below makes a new one of what the constructor
/// above gives, so that one may not use the object: JDK 25 prints `lost 0`
/// and `true true` for the first program, which would be `app` and `false
/// false`.
#[test]
fn an_exception_with_others_below_it_does_not_use_itself_too_early() {
    let stops = |classes: &str, made: &str| {
        let made = Made::from(&format!(
            r#"
import java.util.*;
public class Main {{
    static final List<Object> ALL = new ArrayList<>();
    static Object keep(Object o) {{ ALL.add(o); return o; }}
{classes}
    public static void main(String[] args) {{
        Object e = {made};
        System.out.println(ALL.contains(e) + " " + (ALL.get(0) instanceof Lost));
    }}
}}
"#
        ));
        made.stops()
    };
    let stop = |line: usize, class: &str| {
        format!(
            "Main.java:{line}: a constructor that uses the object it makes, in an exception with others below it (Main.{class})"
        )
    };
    let app = r#"    static class App extends Exception {
        App() { super("app"); ALL.add(this); System.out.println(name()); }
        String name() { return "app"; }
    }
    static class Lost extends App {
        final int code;
        Lost() { super(); code = 3; }
        @Override String name() { return "lost " + code; }
    }"#;
    assert_eq!(stops(app, "new Lost()"), [stop(7, "App")]);
    // The start of a field, a block, and a constructor further up.
    let field = "    static class App extends Exception { final Object me = keep(this); }
    static class Lost extends App { }";
    assert_eq!(stops(field, "new Lost()"), [stop(6, "App")]);
    let block = "    static class App extends Exception { { keep(this); } }
    static class Lost extends App { }";
    assert_eq!(stops(block, "new Lost()"), [stop(6, "App")]);
    let above = "    static class Top extends Exception { Top() { keep(this); } }
    static class App extends Top { App(int code) { } }
    static class Lost extends App { Lost() { super(3); } }";
    assert_eq!(stops(above, "new Lost()"), [stop(6, "Top"), stop(7, "App")]);
    // One that is made with a body is below it too.
    let body = "    static class Lost extends Exception { Lost() { keep(this); } int code() { return 1; } }";
    assert_eq!(
        stops(body, "new Lost() { @Override int code() { return 2; } }"),
        [stop(6, "Lost")]
    );
}

/// One below which there is none can use itself, and one that only sets its
/// fields can have others below it.
#[test]
fn an_exception_uses_itself_where_none_is_below_it() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static final List<Object> ALL = new ArrayList<>();
    static class Base extends Exception {
        final int code;
        int twice;
        Base(int code) { super("base " + code); this.code = code; twice = this.code * 2; }
        int twice() { return twice; }
    }
    static class Over extends Base {
        Over(int n) { super(n); ALL.add(this); }
        @Override int twice() { return -super.twice(); }
    }
    static class Leaf extends Exception {
        final int n;
        Leaf(int n) { super("leaf"); this.n = n; ALL.add(this); System.out.println(text()); }
        String text() { return "n" + n; }
    }
    public static void main(String[] args) {
        Over over = new Over(4);
        Leaf leaf = new Leaf(3);
        System.out.println((ALL.get(0) == over) + " " + (ALL.get(0) instanceof Over) + " " + over.twice() + " " + over.code + " " + over.getMessage());
        System.out.println((ALL.get(1) == leaf) + " " + ALL.size());
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let over = Over::new(4);
let leaf = Leaf::new(3);
let all = Main::all();
let first = all.get(0).or_throw();
let is_over = first.downcast::<jvm::Throwable>().is_some_and(|e| Over::catch(&e).is_some());
jvm::system::out_println(&jvm::concat!(jvm::Object::same(&first, &jvm::v(&over)), " ", is_over, " ", over.twice(), " ", Base::from(over.clone()).fields.code, " ", over.get_message()));
jvm::system::out_println(&jvm::concat!(jvm::Object::same(&all.get(1).or_throw(), &jvm::v(&leaf)), " ", all.size()));"#,
        ),
        ("Main::init_all", "jvm::ArrayList::new()"),
        (
            "Base::new",
            r#"let made = jvm::Throwable::new("java.lang.Exception", jvm::concat!("base ", code));
Base::with_super(made, BaseFields { code, twice: code * 2 })"#,
        ),
        ("Base::base_twice", "self.fields.twice"),
        (
            "Over::new",
            r#"let e = Over::with_super(Base::new(n));
Main::all().add(jvm::v(&e));
e"#,
        ),
        ("Over::twice", "-self.super_twice()"),
        (
            "Leaf::new",
            r#"let made = jvm::Throwable::new("java.lang.Exception", "leaf");
let e = Leaf::with_super(made, LeafFields { n });
Main::all().add(jvm::v(&e));
jvm::system::out_println(&e.text());
e"#,
        ),
        ("Leaf::text", r#"jvm::concat!("n", self.fields.n)"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "n3\ntrue true -8 4 base 4\ntrue 2\n");
}

/// An answer that gives an exception of the program as a whole value, as for
/// any other class, would compile and be caught by no `catch` of its class.
/// Only `with_super` and `catch` make what is in it.
#[test]
#[should_panic(expected = "expected `Declared`, found `Throwable`")]
fn an_exception_made_as_a_whole_value_does_not_compile() {
    Made::good(REFUSED).runs(&[
        (
            "Refused::new",
            r#"Refused {
    throwable: jvm::Throwable::new("java.lang.RuntimeException", jvm::concat!("refused ", code)),
    fields: Rc::new(RefusedFields { code }),
}"#,
        ),
        ("Worse::new", "Worse::with_super(Refused::new(9))"),
        ("Main::main", ""),
    ]);
}

/// The same for one that leaves out the class of the program above it.
#[test]
#[should_panic(expected = "expected `Refused`, found `Throwable`")]
fn an_exception_without_the_class_above_it_does_not_compile() {
    Made::good(REFUSED).runs(&[
        (
            "Refused::new",
            "let made = jvm::Throwable::new(\"java.lang.RuntimeException\", jvm::concat!(\"refused \", code));\nRefused::with_super(made, RefusedFields { code })",
        ),
        (
            "Worse::new",
            "Worse::with_super(jvm::Throwable::new(\"java.lang.RuntimeException\", \"refused 9\"))",
        ),
        ("Main::main", ""),
    ]);
}

const REFUSED: &str = r#"
public class Main {
    static class Refused extends RuntimeException {
        final int code;
        Refused(int code) { super("refused " + code); this.code = code; }
    }
    static class Worse extends Refused {
        Worse() { super(9); }
    }
    public static void main(String[] args) {}
}
"#;

/// What makes an `EnumSet`: with nothing in it, with an element twice and
/// from one constant to itself, and what fails.
#[test]
fn the_sets_of_an_enum_are_those_of_java() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    enum Color { RED, GREEN, BLUE, BLACK }
    static String range(Color from, Color to) {
        try {
            return EnumSet.range(from, to).toString();
        } catch (IllegalArgumentException e) {
            return e.getMessage();
        }
    }
    static String copy(Collection<Color> from) {
        try {
            return EnumSet.copyOf(from).toString();
        } catch (IllegalArgumentException e) {
            return e.getMessage();
        }
    }
    public static void main(String[] args) {
        EnumSet<Color> some = EnumSet.of(Color.BLACK, Color.RED);
        Set<Color> none = EnumSet.noneOf(Color.class);
        System.out.println(some + " " + none + none.size() + " " + EnumSet.allOf(Color.class) + EnumSet.of(Color.BLUE));
        System.out.println(range(Color.GREEN, Color.BLACK) + range(Color.RED, Color.RED) + range(Color.BLUE, Color.RED));
        System.out.println(copy(List.of(Color.BLUE, Color.RED, Color.BLUE)) + copy(new ArrayList<>()) + copy(none));
        EnumSet<Color> more = EnumSet.copyOf(some);
        System.out.println(more.add(Color.GREEN) + " " + more + some + EnumSet.copyOf(EnumSet.noneOf(Color.class)));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::range",
            r#"match jvm::EnumSet::range(from, to) {
    Ok(set) => Some(set.to_jstring()),
    Err(e) => e.get_message(),
}"#,
        ),
        (
            "Main::copy",
            r#"match jvm::EnumSet::copy_of(from) {
    Ok(set) => Some(set.to_jstring()),
    Err(e) => e.get_message(),
}"#,
        ),
        (
            "Main::main",
            r#"let some = jvm::EnumSet::of([Color::Black, Color::Red]);
let none: jvm::Set<Color> = jvm::EnumSet::none_of();
jvm::system::out_println(&jvm::concat!(some, " ", none, none.size(), " ", jvm::EnumSet::all_of::<Color>(), jvm::EnumSet::of([Color::Blue])));
jvm::system::out_println(&jvm::concat!(Main::range(Color::Green, Color::Black), Main::range(Color::Red, Color::Red), Main::range(Color::Blue, Color::Red)));
let twice = jvm::List::of([Color::Blue, Color::Red, Color::Blue]);
jvm::system::out_println(&jvm::concat!(Main::copy(&twice.into()), Main::copy(&jvm::ArrayList::new().into()), Main::copy(&none.into())));
let more = jvm::EnumSet::copy_of(&some).or_throw();
let empty = jvm::EnumSet::copy_of(&jvm::EnumSet::none_of::<Color>()).or_throw();
jvm::system::out_println(&jvm::concat!(more.add(Color::Green), " ", more, some, empty));"#,
        ),
    ]);
    assert_eq!(
        printed,
        "[RED, BLACK] []0 [RED, GREEN, BLUE, BLACK][BLUE]\n[GREEN, BLUE, BLACK][RED]BLUE > RED\n[RED, BLUE]Collection is empty[]\ntrue [RED, GREEN, BLACK][RED, BLACK][]\n"
    );
}

/// The one static method of `EnumSet` that the runtime does not have.
#[test]
fn the_other_constants_of_an_enum_stop() {
    let made = Made::early(
        r#"
import java.util.EnumSet;
public class Main {
    enum Color { RED, GREEN }
    public static void main(String[] args) {
        EnumSet<Color> some = EnumSet.of(Color.RED);
        System.out.println(EnumSet.complementOf(some));
    }
}
"#,
    );
    assert_eq!(
        made.stops(),
        [
            "Main.java:7: standard library function outside the v1 runtime (java.util.EnumSet.complementOf(EnumSet))"
        ]
    );
}

#[test]
fn an_exception_is_a_throwable_with_the_fields_of_its_classes() {
    let made = Made::good(
        r#"
public class Main {
    static class AppError extends RuntimeException {
        final int code;
        AppError(String message, int code) { super(message); this.code = code; }
        int doubled() { return code * 2; }
        String shown() { return "app"; }
    }
    static class NotFound extends AppError {
        private final String key;
        private int tries;
        NotFound(String key) { super("no " + key, 4); this.key = key; }
        int again() { tries++; return tries; }
        @Override String shown() { return "not found " + key + super.shown(); }
    }
    static class Plain extends Exception {
        Plain(String message) { super(message); }
        Plain(String message, Throwable cause) { super(message, cause); }
    }
    static class Late extends Plain {
        Late() { super("late"); }
    }
    static void find(String key) throws Plain {
        if (key.isEmpty()) throw new Plain("empty");
        if (key.equals("late")) throw new Late();
        throw new NotFound(key);
    }
    static void wrapped(String key) throws Plain {
        try {
            find(key);
        } catch (NotFound e) {
            throw new Plain("wrapped", e);
        }
    }
    static void told(String key) {
        try {
            wrapped(key);
        } catch (Late e) {
            System.out.println("late: " + e.getMessage());
        } catch (Plain e) {
            System.out.println(e + " " + e.getCause());
        }
    }
    public static void main(String[] args) {
        told("a");
        told("");
        told("late");
        try {
            find("b");
        } catch (AppError e) {
            System.out.println(e.shown() + " " + e.doubled() + " " + e.code + " " + (e instanceof NotFound n ? n.key + n.again() + n.again() : "-"));
        } catch (Plain e) {
            System.out.println("never");
        }
    }
}
"#,
    );
    made.has(&[
        "pub struct AppErrorFields {\n    pub code: i32,\n}\n",
        "/// Java class `Main$NotFound`: a `Throwable` of that class or one below it.\n#[derive(Clone)]\npub struct NotFound {\n    throwable: jvm::Declared,\n    pub fields: Rc<NotFoundFields>,\n}\n",
        "    pub const CLASS: &'static str = \"Main$NotFound\";\n",
        "impl From<NotFound> for jvm::Throwable {\n",
        "impl From<NotFound> for AppError {\n",
        "            throwable: e.as_class(NotFound::CLASS)?,\n",
        "    pub fn with_super(made: AppError, fields: NotFoundFields) -> NotFound {\n",
        // Constructors that only hand on are written by the rules.
        "    pub fn new_string(message: jvm::JString) -> Plain {\n        Plain::with_super(jvm::Throwable::new(\"java.lang.Exception\", message))\n    }\n",
        "        Plain::with_super(jvm::Throwable::new(\"java.lang.Exception\", message).with_cause(cause))\n",
    ]);
    assert_eq!(
        made.signature("Main::find"),
        "pub fn find(key: &jvm::JString) -> Result<(), jvm::Throwable>"
    );
    assert_eq!(
        made.signature("Main::told"),
        "pub fn told(key: &jvm::JString)"
    );
    assert_eq!(
        made.slot("Main::wrapped").hints,
        [
            "A call can end in `Main$Late`, `Main$Plain` (throw Main.Plain (line 32); calls Main.find (line 30)): give it back as the `Err`."
        ]
    );
    let printed = made.runs(&[
        (
            "AppError::new",
            "AppError::with_super(jvm::Throwable::new(\"java.lang.RuntimeException\", message), AppErrorFields { code })",
        ),
        ("AppError::doubled", "self.fields.code.wrapping_mul(2)"),
        ("AppError::app_error_shown", "\"app\".into()"),
        (
            "NotFound::new",
            "NotFound::with_super(AppError::new(jvm::concat!(\"no \", key), 4), NotFoundFields { key, tries: jvm::Field::new(0) })",
        ),
        (
            "NotFound::again",
            "self.fields.tries.set(self.fields.tries.get().wrapping_add(1)); self.fields.tries.get()",
        ),
        (
            "NotFound::shown",
            "jvm::concat!(\"not found \", self.fields.key, self.super_shown())",
        ),
        ("Late::new", "Late::with_super(Plain::new_string(\"late\".into()))"),
        (
            "Main::find",
            "if key.is_empty() { return Err(Plain::new_string(\"empty\".into()).into()); }
            if jvm::Object::equals(key, &\"late\".into()) { return Err(Late::new().into()); }
            Err(NotFound::new(key.clone()).into())",
        ),
        (
            "Main::wrapped",
            "let Err(e) = Main::find(key) else { return Ok(()) };
            match NotFound::catch(&e) {
                Some(e) => Err(Plain::new_string_throwable(\"wrapped\".into(), e.into()).into()),
                None => Err(e),
            }",
        ),
        (
            "Main::told",
            "let Err(e) = Main::wrapped(key) else { return };
            if let Some(e) = Late::catch(&e) {
                jvm::system::out_println(&jvm::concat!(\"late: \", e.get_message()));
            } else {
                jvm::system::out_println(&jvm::concat!(e, \" \", e.get_cause()));
            }",
        ),
        (
            "Main::main",
            "for key in [\"a\", \"\", \"late\"] { Main::told(&key.into()); }
            let Err(e) = Main::find(&\"b\".into()) else { return };
            if let Some(e) = AppError::catch(&e) {
                let last = match NotFound::catch(&e) {
                    Some(n) => jvm::concat!(\"\", n.fields.key, n.again(), n.again()),
                    None => \"-\".into(),
                };
                jvm::system::out_println(&jvm::concat!(\"\", e.shown(), \" \", e.doubled(), \" \", e.fields.code, \" \", last));
            }",
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(
        printed,
        "Main$Plain: wrapped Main$NotFound: no a\nMain$Plain: empty null\nlate: late\nnot found bapp 8 4 b12\n"
    );
}

/// An interface can ask for what `java.lang.Enum` and `java.lang.Object` have:
/// no class of the program has code for it, and the object still answers.
#[test]
fn a_method_of_the_jdk_answers_for_an_interface() {
    let made = Made::good(
        r#"
public class Main {
    interface Coded { String name(); int ordinal(); String toString(); int hashCode(); }
    enum Level implements Coded { LOW, HIGH { @Override public String toString() { return "up"; } } ; @Override public String toString() { return "down"; } }
    static class Own implements Coded {
        public String name() { return "own"; }
        public int ordinal() { return 9; }
    }
    record Rec(String name, int ordinal) implements Coded {}
    static String all(Coded... of) {
        String text = "";
        for (Coded c : of) text += c.name() + c.ordinal() + ";";
        return text;
    }
    static String shown(Coded c) { return c.toString(); }
    static int hashed(Coded c) { return c.hashCode(); }
    public static void main(String[] args) {
        System.out.println(all(Level.LOW, Level.HIGH, new Own(), new Rec("r", 4)));
        System.out.println(shown(Level.LOW) + shown(Level.HIGH) + shown(new Rec("r", 4)) + hashed(new Rec("r", 4)));
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Level::level_to_string", "\"down\".into()"),
        ("Level::high_to_string", "\"up\".into()"),
        ("Own::name", "\"own\".into()"),
        ("Own::ordinal", "9"),
        (
            "Main::all",
            "let mut text = jvm::JString::from(\"\");\nfor c in of { text = jvm::concat!(text, c.name(), c.ordinal(), \";\"); }\ntext",
        ),
        ("Main::shown", "c.to_string()"),
        ("Main::hashed", "c.hash_code()"),
        (
            "Main::main",
            r#"let rec = || Coded::from(Rec::new("r".into(), 4));
jvm::system::out_println(&Main::all(&jvm::Array::of([Level::Low.into(), Level::High.into(), Own::new().into(), rec()])));
jvm::system::out_println(&jvm::concat!(Main::shown(&Level::Low.into()), Main::shown(&Level::High.into()), Main::shown(&rec()), Main::hashed(&rec())));"#,
        ),
    ]);
    assert_eq!(
        printed,
        "LOW0;HIGH1;own9;r4;\ndownupRec[name=r, ordinal=4]3538\n"
    );
}

/// An exception that implements an interface: the class of the exception
/// decides about each method, and `getMessage` is the one of `Throwable`.
#[test]
fn an_exception_answers_for_an_interface() {
    let made = Made::good(
        r#"
public class Main {
    interface Coded {
        int code();
        String getMessage();
        default String line() { return code() + ":" + getMessage(); }
        default int weight() { return 1; }
    }
    static class Bad extends RuntimeException implements Coded {
        Bad(String m) { super(m); }
        public int code() { return 1; }
    }
    static class Worse extends Bad {
        Worse(String m) { super(m + "!"); }
        @Override public int code() { return 2; }
        @Override public int weight() { return 5; }
    }
    record Plain(int code, String text) implements Coded {
        public String getMessage() { return text; }
    }
    static String all(Coded... of) {
        String text = "";
        for (Coded c : of) text += c.line() + "*" + c.weight() + ";";
        return text;
    }
    static void fail(boolean worse) { throw worse ? new Worse("w") : new Bad("b"); }
    public static void main(String[] args) {
        System.out.println(all(new Bad("a"), new Worse("b"), new Plain(3, "c")));
        for (boolean worse : new boolean[] {false, true}) {
            try {
                fail(worse);
            } catch (Bad e) {
                System.out.println(e.line() + e.weight() + e.code() + e.getMessage());
            }
        }
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Coded::line", "jvm::concat!(self.code(), \":\", self.get_message())"),
        ("Coded::coded_weight", "1"),
        ("Bad::bad_code", "1"),
        (
            "Worse::new",
            "Worse::with_super(Bad::new(jvm::concat!(m, \"!\")))",
        ),
        ("Worse::code", "2"),
        ("Worse::weight", "5"),
        ("Plain::get_message", "Some(self.text.clone())"),
        (
            "Main::all",
            "let mut text = jvm::JString::from(\"\");\nfor c in of { text = jvm::concat!(text, c.line(), \"*\", c.weight(), \";\"); }\ntext",
        ),
        (
            "Main::fail",
            "Err(if worse { Worse::new(\"w\".into()).into() } else { Bad::new(\"b\".into()).into() })",
        ),
        (
            "Main::main",
            r#"jvm::system::out_println(&Main::all(&jvm::Array::of([Bad::new("a".into()).into(), Worse::new("b".into()).into(), Plain::new(3, "c".into()).into()])));
for worse in [false, true] {
    if let Err(e) = Main::fail(worse) {
        let Some(e) = Bad::catch(&e) else { jvm::throw(e) };
        jvm::system::out_println(&jvm::concat!(e.line(), e.weight(), e.code(), e.get_message()));
    }
}"#,
        ),
    ]);
    assert_eq!(printed, "1:a*1;2:b!*5;3:c*1;\n1:b11b\n2:w!52w!\n");
}

/// The same for what every object has, when an interface asks for it.
#[test]
fn an_exception_answers_for_what_an_interface_has_from_object() {
    let made = Made::good(
        r#"
public class Main {
    interface Shown { String toString(); int hashCode(); }
    static class Bad extends RuntimeException implements Shown {
        Bad(String m) { super(m); }
    }
    public static void main(String[] args) {
        Shown shown = new Bad("a");
        System.out.println(shown.toString());
    }
}
"#,
    );
    let printed = made.runs(&[(
        "Main::main",
        r#"let shown: Shown = Bad::new("a".into()).into();
jvm::system::out_println(&shown.to_string());"#,
    )]);
    assert_eq!(printed, "Main$Bad: a\n");
}

/// `implements Maker<String>` where the string can be null: the type argument
/// says so, and a `T?` of a generic type is then an `Option` in an `Option`.
#[test]
fn a_type_argument_that_can_be_null_is_an_option() {
    let made = Made::good(
        r#"
public class Main {
    interface Maker<R> { R make(); }
    interface Slot<T> { T take(); default T other() { return null; } }
    static class One implements Maker<String> {
        public String make() { return null; }
    }
    static class Box<T> implements Slot<T> {
        T held;
        Box(T held) { this.held = held; }
        public T take() { T it = held; held = null; return it; }
    }
    static class Name implements Slot<String> {
        public String take() { return null; }
        @Override public String other() { return "other"; }
    }
    static <R> R once(Maker<R> from) { return from.make(); }
    static <T> String shown(Slot<T> from) { T it = from.take(); return (it == null ? "none" : "some " + it) + from.other(); }
    public static void main(String[] args) {
        Box<String> box = new Box<>("a");
        System.out.println(once(new One()) + " " + shown(new Name()) + " " + shown(box) + " " + shown(box));
    }
}
"#,
    );
    made.has(&[
        "impl MakerMethods<Option<jvm::JString>> for One {\n    fn make(&self) -> Option<jvm::JString> {\n        One::make(self)\n    }",
        "impl SlotMethods<Option<jvm::JString>> for Name {\n    fn take(&self) -> Option<jvm::JString> {\n        Name::take(self)\n    }",
        "    fn other(&self) -> Option<Option<jvm::JString>> {\n        Name::other(self).map(Some)\n    }",
        "impl<T: jvm::Object> SlotMethods<Option<T>> for Box2<T> {\n    fn take(&self) -> Option<T> {\n        Box2::take(self)\n    }",
    ]);
    let ask = "`jvm::Object::is_null(&x)`";
    assert!(
        made.slot("Main::shown")
            .hints
            .iter()
            .any(|h| h.contains(ask))
    );
    assert!(
        !made
            .slot("Main::once")
            .hints
            .iter()
            .any(|h| h.contains(ask))
    );
    let printed = made.runs(&[
        ("Main::once", "from.make()"),
        (
            "Main::shown",
            "let it = from.take();\nlet it: jvm::JString = if jvm::Object::is_null(&it) { \"none\".into() } else { jvm::concat!(\"some \", it) };\njvm::concat!(it, from.other())",
        ),
        (
            "Main::main",
            r#"let held = Box2::new(jvm::JString::from("a"));
jvm::system::out_println(&jvm::concat!(Main::once(&One::new().into()), " ", Main::shown(&Name::new().into()), " ",
    Main::shown(&held.clone().into()), " ", Main::shown(&held.into())));"#,
        ),
        ("One::make", "None"),
        ("Box2::new", "Box2(Rc::new(Box2Fields { held: jvm::Field::new(Some(held)) }))"),
        ("Box2::take", "let it = self.held.get();\nself.held.set(None);\nit"),
        ("Name::take", "None"),
        ("Name::other", "Some(\"other\".into())"),
        ("Slot::slot_other", "None"),
    ]);
    assert_eq!(printed, "null noneother some anull nonenull\n");
}

/// A class with others below it is an enum of them: the class of the object
/// decides which code a call reaches, and `super` goes past that.
#[test]
fn a_method_goes_by_the_class_of_the_object() {
    let made = Made::good(
        r#"
public class Main {
    static abstract class Shape {
        private final String name;
        protected int moves;
        Shape(String name) { this.name = name; }
        abstract double area();
        String describe() { return name + " " + area(); }
        void move() { moves++; }
        final String label() { return "<" + describe() + ">"; }
        @Override public String toString() { return "Shape:" + name; }
    }
    static class Circle extends Shape {
        final double r;
        Circle(double r) { super("circle"); this.r = r; }
        @Override double area() { return 3 * r * r; }
    }
    static class Square extends Shape {
        final int side;
        Square(int side) { this("square", side); }
        Square(String name, int side) { super(name); this.side = side; }
        @Override double area() { return side * side; }
        @Override void move() { super.move(); moves += 10; }
        @Override public boolean equals(Object o) { return o instanceof Square s && s.side == side; }
        @Override public int hashCode() { return side; }
    }
    static class Tile extends Square {
        Tile() { super("tile", 1); }
        @Override String describe() { return "a " + super.describe(); }
        @Override public String toString() { return "Tile/" + super.toString(); }
    }
    static String kind(Shape s) {
        if (s instanceof Tile) return "tile";
        if (s instanceof Square q) return "square" + q.side;
        return s instanceof Circle c ? "circle" + c.r : "?";
    }
    static void show(Shape s) {
        s.move();
        s.move();
        System.out.println(s + " " + s.label() + " " + s.moves + " " + kind(s));
    }
    public static void main(String[] args) {
        Square square = new Square(2);
        Shape again = square;
        show(new Circle(1.5));
        show(square);
        show(new Tile());
        System.out.println(again.moves + " " + again.equals(new Square(2)) + " " + square.equals(new Tile()) + " " + again.hashCode() + " " + (again == square));
        Object any = again;
        System.out.println(any instanceof Shape t ? t.describe() : "no");
    }
}
"#,
    );
    made.has(&[
        r#"pub enum Shape {
    Circle(Circle),
    Square(SquareObject),
    Tile(Tile),
}"#,
        r#"pub struct TileFields {
    /// What `Main.Square` has.
    pub base: SquareFields,
}"#,
        r#"    pub fn super_move(&self) {
        Shape::from(self.clone()).shape_move()
    }"#,
    ]);
    let printed = made.runs(&[
        ("Main::kind", r##"if s.as_tile().is_some() { return "tile".into(); }
if let Some(q) = s.as_square() { return jvm::concat!("square", q.side); }
match s.as_circle() { Some(c) => jvm::concat!("circle", c.r), None => "?".into() }"##),
        ("Main::show", r##"s.r#move();
s.r#move();
jvm::system::out_println(&jvm::concat!(s, " ", s.label(), " ", s.moves.get(), " ", Main::kind(s)));"##),
        ("Main::main", r##"let square = Square::new_int(2);
let again: Shape = square.clone().into();
Main::show(&Circle::new(1.5).into());
Main::show(&square.clone().into());
Main::show(&Tile::new().into());
let same = jvm::Object::same(&again, &Shape::from(square.clone()));
let other = |x: Square| Some(jvm::v(&x));
jvm::system::out_println(&jvm::concat!(again.moves.get(), " ", jvm::Object::equals(&again, &Square::new_int(2).into()), " ", square.equals(&other(Tile::new().into())), " ", jvm::Object::hash_code(&again), " ", same));
let any = jvm::v(&again);
let text = match Shape::from_v(&any) { Some(t) => t.describe(), None => "no".into() };
jvm::system::out_println(&text);"##),
        ("Shape::shape_describe", r##"jvm::concat!(self.name, " ", self.area())"##),
        ("Shape::shape_move", r##"self.moves.set(self.moves.get() + 1);"##),
        ("Shape::label", r##"jvm::concat!("<", self.describe(), ">")"##),
        ("Shape::shape_to_string", r##"jvm::concat!("Shape:", self.name)"##),
        ("ShapeFields::new", r##"ShapeFields { name, moves: jvm::Field::new(0) }"##),
        ("Circle::new", r##"Circle(Rc::new(CircleFields { base: ShapeFields::new("circle".into()), r }))"##),
        ("Circle::area", r##"3.0 * self.r * self.r"##),
        ("Square::area", r##"f64::from(self.side * self.side)"##),
        ("Square::r#move", r##"self.super_move();
self.moves.set(self.moves.get() + 10);"##),
        ("Square::equals", r##"o.as_ref().and_then(Square::from_v).is_some_and(|s| s.side == self.side)"##),
        ("Square::hash_code", r##"self.side"##),
        ("SquareFields::new_int", r##"SquareFields::new_string_int("square".into(), side)"##),
        ("SquareFields::new_string_int", r##"SquareFields { base: ShapeFields::new(name), side }"##),
        ("Tile::new", r##"Tile(Rc::new(TileFields { base: SquareFields::new_string_int("tile".into(), 1) }))"##),
        ("Tile::describe", r##"jvm::concat!("a ", self.super_describe())"##),
        ("Tile::to_string", r##"jvm::concat!("Tile/", self.super_to_string())"##),
    ]);
    assert_eq!(
        printed,
        r#"Shape:circle <circle 6.75> 2 circle1.5
Shape:square <square 4.0> 22 square2
Tile/Shape:tile <a tile 1.0> 22 tile
22 true false 2 true
square 4.0
"#
    );
}

/// Default methods, static ones and those of an interface above; classes in
/// a method, in an object and without a name, with what they take along.
#[test]
fn an_interface_is_every_class_that_can_be_behind_it() {
    let made = Made::good(
        r#"
public class Main {
    interface Named {
        String PREFIX = "n:";
        String name();
        default String shown() { return PREFIX + name(); }
        static String of(Named n) { return "of " + n.shown(); }
    }
    interface Priced extends Named {
        int price();
        default int twice() { return 2 * price(); }
        @Override default String shown() { return name() + "@" + price(); }
    }
    record Item(String name, int price) implements Priced {}
    record Tag(String name) implements Named {}
    enum Level implements Named {
        LOW, HIGH { @Override public String shown() { return "HIGH!"; } }
    }
    static class Bag implements Priced {
        private int price;
        public String name() { return "bag"; }
        public int price() { return ++price; }
        @Override public int twice() { return Priced.super.twice() + 100; }
    }
    static String all(Named... names) {
        String text = "";
        for (Named n : names) {
            text += Named.of(n) + (n instanceof Priced p ? " " + p.twice() : "") + ";";
        }
        return text;
    }
    static class Counter {
        int total;
        class Step implements Named {
            final int by;
            Step(int by) { this.by = by; }
            public String name() { total += by; return "step" + total; }
        }
    }
    public static void main(String[] args) {
        int start = 7;
        String word = "w";
        class Local implements Named {
            final int more;
            Local(int more) { this.more = more; }
            public String name() { return word + (start + more); }
        }
        Named anonymous = new Named() {
            int calls = 1;
            public String name() { return "anon" + start + calls++; }
        };
        Counter counter = new Counter();
        System.out.println(all(new Item("i", 3), new Tag("t"), Level.LOW, Level.HIGH, new Bag()));
        System.out.println(all(new Local(2), anonymous, anonymous, counter.new Step(5), counter.new Step(6)));
        System.out.println(counter.total);
    }
}
"#,
    );
    made.has(&[
        r#"pub struct StepFields {
    /// The object of the class around it.
    pub outer: Counter,
    pub by: i32,
}"#,
        r#"pub fn new(word: jvm::JString, start: i32, more: i32) -> Local {"#,
    ]);
    let printed = made.runs(&[
        ("Main::all", r##"let mut text = jvm::JString::from("");
for n in names {
    let one = Named::of(&n);
    let twice = match n.as_priced() { Some(p) => jvm::concat!(" ", p.twice()), None => "".into() };
    text = jvm::concat!(text, one, twice, ";");
}
text"##),
        ("Main::main", r##"let start = 7;
let word = jvm::JString::from("w");
let anonymous: Named = Named1::new(start).into();
let counter = Counter::new();
jvm::system::out_println(&Main::all(&jvm::Array::of([Item::new("i".into(), 3).into(), Tag::new("t".into()).into(), Level::Low.into(), Level::High.into(), Bag::new().into()])));
jvm::system::out_println(&Main::all(&jvm::Array::of([Local::new(word, start, 2).into(), anonymous.clone(), anonymous, Step::new(counter.clone(), 5).into(), Step::new(counter.clone(), 6).into()])));
jvm::system::out_println(&counter.total.get());"##),
        ("Named::named_shown", r##"jvm::concat!(Named::PREFIX, self.name())"##),
        ("Named::of", r##"jvm::concat!("of ", n.shown())"##),
        ("Priced::priced_twice", r##"2 * self.price()"##),
        ("Priced::shown", r##"jvm::concat!(self.name(), "@", self.price())"##),
        ("Level::high_shown", r##""HIGH!".into()"##),
        ("Bag::name", r##""bag".into()"##),
        ("Bag::price", r##"self.price.set(self.price.get() + 1);
self.price.get()"##),
        ("Bag::twice", r##"self.super_twice() + 100"##),
        ("Step::new", r##"Step(Rc::new(StepFields { outer, by }))"##),
        ("Step::name", r##"let total = self.outer.total.get() + self.by;
self.outer.total.set(total);
jvm::concat!("step", total)"##),
        ("Local::new", r##"Local(Rc::new(LocalFields { word, start, more }))"##),
        ("Local::name", r##"jvm::concat!(self.word, self.start + self.more)"##),
        ("Named1::name", r##"let calls = self.calls.get();
self.calls.set(calls + 1);
jvm::concat!("anon", self.start, calls)"##),
    ]);
    assert_eq!(
        printed,
        r#"of i@3 6;of n:t;of n:LOW;of HIGH!;of bag@1 104;
of n:w9;of n:anon71;of n:anon72;of n:step5;of n:step11;
11
"#
    );
}

/// Lambdas and method references as interfaces of the program and of the JDK,
/// and classes that stand for those of the JDK.
#[test]
fn a_lambda_is_an_object_of_its_interface() {
    let made = Made::early(
        r#"
import java.util.Comparator;
import java.util.Iterator;
import java.util.function.Function;
import java.util.function.IntBinaryOperator;
import java.util.function.Supplier;
public class Main {
    interface Rule {
        String apply(String x);
        default Rule then(Rule next) { return x -> next.apply(apply(x)); }
        static Rule twice() { return x -> x + x; }
    }
    static class Suffix implements Rule {
        final String end;
        Suffix(String end) { this.end = end; }
        public String apply(String x) { return x + end; }
        @Override public String toString() { return "Suffix " + end; }
    }
    interface Check { boolean test(int x) throws Refused; }
    static class Refused extends Exception {
        Refused(String message) { super(message); }
    }
    static class ByLength implements Comparator<String> {
        public int compare(String a, String b) { return a.length() - b.length(); }
    }
    static class Range implements Iterable<Integer> {
        final int from, to;
        Range(int from, int to) { this.from = from; this.to = to; }
        public Iterator<Integer> iterator() {
            return new Iterator<Integer>() {
                int at = from;
                public boolean hasNext() { return at < to; }
                public Integer next() { return at++; }
            };
        }
    }
    static String run(Rule rule, String x) { return rule.apply(x); }
    static String ask(Check check, int x) {
        try {
            return "" + check.test(x);
        } catch (Refused e) {
            return e.getMessage();
        }
    }
    static String upper(String x) { return x.toUpperCase(); }
    static int fold(IntBinaryOperator op, int a, int b) { return op.applyAsInt(a, b); }
    static <T, R> R with(T x, Function<T, R> f) { return f.apply(x); }
    public static void main(String[] args) {
        Rule bang = x -> x + "!";
        Rule upper = Main::upper;
        System.out.println(run(bang.then(new Suffix("?")).then(Rule.twice()).then(upper), "ab"));
        System.out.println(ask(x -> { if (x < 0) throw new Refused("no " + x); return x > 1; }, -1) + ask(x -> x > 1, 2));
        Comparator<String> by = new ByLength();
        System.out.println(by.compare("abc", "z") + " " + fold((a, b) -> a * b, 6, 7) + with("abcd", String::length));
        int sum = 0;
        for (int i : new Range(1, 5)) sum += i;
        Supplier<String> late = () -> "late" + bang.apply("r");
        System.out.println(sum + late.get());
    }
}
"#,
    );
    made.has(&[
        r#"pub fn from_fn(f: impl Fn(i32) -> Result<bool, jvm::Throwable> + 'static) -> Check {"#,
        r#"impl jvm::Iterate<i32> for Iterator1 {"#,
    ]);
    let printed = made.runs(&[
        ("Main::run", r##"rule.apply(x)"##),
        ("Main::ask", r##"match check.test(x) {
    Ok(yes) => Some(jvm::concat!("", yes)),
    Err(e) => match Refused::catch(&e) { Some(e) => e.get_message(), None => jvm::throw(e) },
}"##),
        ("Main::upper", r##"x.to_upper_case()"##),
        ("Main::fold", r##"op(a, b).or_throw()"##),
        ("Main::with", r##"f(x.clone()).or_throw()"##),
        ("Main::main", r##"let bang = Rule::from_fn(|x| jvm::concat!(x, "!"));
let upper = Rule::from_fn(Main::upper);
let all = bang.then(&Suffix::new("?".into()).into()).then(&Rule::twice()).then(&upper);
jvm::system::out_println(&Main::run(&all, &"ab".into()));
let refuse = Check::from_fn(|x| {
    if x < 0 { return Err(Refused::new(jvm::concat!("no ", x)).into()); }
    Ok(x > 1)
});
jvm::system::out_println(&jvm::concat!(Main::ask(&refuse, -1), Main::ask(&Check::from_fn(|x| Ok(x > 1)), 2)));
let by = ByLength::new();
let product: jvm::Func2<i32, i32, i32> = Rc::new(|a, b| Ok(a * b));
let length: jvm::Func1<jvm::JString, i32> = Rc::new(|x| Ok(x.length()));
jvm::system::out_println(&jvm::concat!(by.compare(&"abc".into(), &"z".into()), " ", Main::fold(&product, 6, 7), Main::with(&jvm::JString::from("abcd"), &length)));
let mut sum = 0;
let numbers = Range::new(1, 5).iterator();
while numbers.has_next() { sum += numbers.next().or_throw(); }
let late: jvm::Func0<jvm::JString> = Rc::new(move || Ok(jvm::concat!("late", bang.apply(&"r".into()))));
jvm::system::out_println(&jvm::concat!(sum, late().or_throw()));"##),
        ("Rule::then", r##"let (own, next) = (self.clone(), next.clone());
Rule::from_fn(move |x| next.apply(&own.apply(x)))"##),
        ("Rule::twice", r##"Rule::from_fn(|x| jvm::concat!(x, x))"##),
        ("Suffix::new", r##"Suffix(Rc::new(SuffixFields { end }))"##),
        ("Suffix::apply", r##"jvm::concat!(x, self.end)"##),
        ("Suffix::to_string", r##"jvm::concat!("Suffix ", self.end)"##),
        ("ByLength::compare", r##"a.length() - b.length()"##),
        ("Range::new", r##"Range(Rc::new(RangeFields { from, to }))"##),
        ("Range::iterator", r##"Iterator1::new(self.clone()).into()"##),
        ("Iterator1::new", r##"let at = jvm::Field::new(outer.from);
Iterator1(Rc::new(Iterator1Fields { outer, at }))"##),
        ("Iterator1::has_next", r##"self.at.get() < self.outer.to"##),
        ("Iterator1::next", r##"let at = self.at.get();
self.at.set(at + 1);
at"##),
    ]);
    assert_eq!(
        printed,
        r#"AB!?AB!?
no -1true
2 424
10later!
"#
    );
}

/// Type parameters of classes, records, interfaces and methods.
#[test]
fn a_generic_type_has_its_parameters() {
    let made = Made::good(
        r#"
public class Main {
    static class Box<T> {
        private T value;
        private int sets;
        Box(T value) { this.value = value; }
        T get() { return value; }
        void set(T value) { this.value = value; sets++; }
        <R> Pair<T, R> with(R other) { return new Pair<>(value, other); }
        static <T> Box<T> of(T value) { return new Box<>(value); }
    }
    record Pair<A, B>(A first, B second) {
        Pair<B, A> swapped() { return new Pair<>(second, first); }
    }
    static class Node<T extends Comparable<T>> {
        final T item;
        Node<T> left, right;
        Node(T item) { this.item = item; }
        void add(T x) {
            if (x.compareTo(item) < 0) {
                if (left == null) left = new Node<>(x); else left.add(x);
            } else {
                if (right == null) right = new Node<>(x); else right.add(x);
            }
        }
        String text() { return (left == null ? "" : left.text()) + item + "," + (right == null ? "" : right.text()); }
    }
    static <T extends Comparable<T>> T larger(T a, T b) { return a.compareTo(b) >= 0 ? a : b; }
    interface Source<T> {
        T next();
        default Pair<T, T> two() { return new Pair<>(next(), next()); }
    }
    static class Same<T> implements Source<T> {
        final T item;
        Same(T item) { this.item = item; }
        public T next() { return item; }
    }
    static class Turns<T> implements Source<T> {
        final T a, b;
        boolean second;
        Turns(T a, T b) { this.a = a; this.b = b; }
        public T next() { second = !second; return second ? a : b; }
    }
    static <T> String first(Source<? extends T> source) { return "" + source.two(); }
    public static void main(String[] args) {
        Box<String> box = Box.of("a");
        Box<String> same = box;
        same.set("b");
        Pair<String, Integer> pair = box.with(3);
        System.out.println(pair + " " + pair.swapped() + " " + box.sets + pair.equals(new Pair<>("b", 3)));
        Node<Integer> tree = new Node<>(5);
        for (int x : new int[] {3, 8, 4, 5}) tree.add(x);
        System.out.println(tree.text() + larger("x", "y") + larger(2.5, 1.5));
        System.out.println(first(new Same<>(1)) + first(new Turns<>("p", "q")));
    }
}
"#,
    );
    made.has(&[
        r#"pub enum Source<T: jvm::Object> {
    Same(Same<T>),
    Turns(Turns<T>),
}"#,
        r#"impl<T: jvm::Object> Source<T> {"#,
    ]);
    let printed = made.runs(&[
        ("Main::larger", r##"if jvm::Object::compare_to(a, b).unwrap() >= 0 { a.clone() } else { b.clone() }"##),
        ("Main::first", r##"jvm::concat!("", source.two())"##),
        ("Main::main", r##"let held = Box2Class::of(&jvm::JString::from("a"));
let same = held.clone();
same.set(&"b".into());
let pair = held.with(&3);
jvm::system::out_println(&jvm::concat!(pair, " ", pair.swapped(), " ", held.sets.get(), jvm::Object::equals(&pair, &Pair::new("b".into(), 3))));
let tree = Node::new(5);
for x in [3, 8, 4, 5] { tree.add(&x); }
jvm::system::out_println(&jvm::concat!(tree.text(), Main::larger(&jvm::JString::from("x"), &"y".into()), Main::larger(&2.5, &1.5)));
jvm::system::out_println(&jvm::concat!(Main::first(&Same::new(1).into()), Main::first(&Turns::new(jvm::JString::from("p"), "q".into()).into())));"##),
        ("Box2::new", r##"Box2(Rc::new(Box2Fields { value: jvm::Field::new(value), sets: jvm::Field::new(0) }))"##),
        ("Box2::get", r##"self.value.get()"##),
        ("Box2::set", r##"self.value.set(value.clone());
self.sets.set(self.sets.get() + 1);"##),
        ("Box2::with", r##"Pair::new(self.value.get(), other.clone())"##),
        ("Box2Class::of", r##"Box2::new(value.clone())"##),
        ("Pair::swapped", r##"Pair::new(self.second.clone(), self.first.clone())"##),
        ("Node::new", r##"Node(Rc::new(NodeFields { item, left: jvm::Field::new(None), right: jvm::Field::new(None) }))"##),
        ("Node::add", r##"let side = if jvm::Object::compare_to(x, &self.item).unwrap() < 0 { &self.left } else { &self.right };
match side.get() {
    None => side.set(Some(Node::new(x.clone()))),
    Some(node) => node.add(x),
}"##),
        ("Node::text", r##"let side = |node: Option<Node<T>>| node.map_or(jvm::JString::from(""), |n| n.text());
jvm::concat!(side(self.left.get()), self.item, ",", side(self.right.get()))"##),
        ("Source::two", r##"Pair::new(self.next(), self.next())"##),
        ("Same::new", r##"Same(Rc::new(SameFields { item }))"##),
        ("Same::next", r##"self.item.clone()"##),
        ("Turns::new", r##"Turns(Rc::new(TurnsFields { a, b, second: jvm::Field::new(false) }))"##),
        ("Turns::next", r##"self.second.set(!self.second.get());
if self.second.get() { self.a.clone() } else { self.b.clone() }"##),
    ]);
    assert_eq!(
        printed,
        r#"Pair[first=b, second=3] Pair[first=3, second=b] 1true
3,4,5,5,8,y2.5
Pair[first=1, second=1]Pair[first=p, second=q]
"#
    );
}

/// A lambda interface that another interface and classes with others below them
/// stand for, an enum with one constant of its own code, and a class without a
/// name that extends an abstract one.
#[test]
fn a_closed_type_can_stand_for_an_open_one() {
    let made = Made::good(
        r#"
public class Main {
    interface Step { int run(int x); default Step again() { return x -> run(run(x)); } }
    interface Loud extends Step { String name(); default int run(int x) { return x + name().length(); } }
    static abstract class Base implements Step {
        final int by;
        Base(int by) { this.by = by; }
        int by() { return by; }
        @Override public String toString() { return "base" + by(); }
    }
    static class Add extends Base {
        Add(int by) { super(by); }
        public int run(int x) { return x + by(); }
    }
    static class Twice extends Add {
        Twice() { super(2); }
        @Override public int run(int x) { return super.run(x) * 2; }
        @Override int by() { return super.by() + 1; }
    }
    record Named(String name) implements Loud {}
    enum Fixed implements Step, Loud { ONE, THREE { @Override public int run(int x) { return 3; } } }
    static int all(int x, Step... steps) {
        for (Step s : steps) x = s.run(x);
        return x;
    }
    static String kind(Step s) {
        if (s instanceof Add a) return "add" + a.by();
        if (s instanceof Loud l) return "loud " + l.name();
        return s instanceof Base ? "base" : "other";
    }
    public static void main(String[] args) {
        Base b = new Base(7) { public int run(int x) { return x - by; } };
        System.out.println(all(1, new Add(1), new Twice(), new Named("abc"), Fixed.ONE, b, y -> y * 10));
        System.out.println(all(1, Fixed.THREE, new Twice().again(), new Named("xy").again()));
        System.out.println(kind(new Add(1)) + kind(new Twice()) + kind(new Named("n")) + kind(Fixed.ONE) + kind(b) + kind(x -> x));
        Loud loud = Fixed.THREE;
        Step up = loud;
        System.out.println(up.run(9) + loud.name() + (up == Fixed.THREE) + up.equals(new Named("q")) + new Named("q").equals(new Named("q")));
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Main::all", r##"let mut x = x;
for s in steps { x = s.run(x); }
x"##),
        ("Main::kind", r##"let any = jvm::v(s);
if let Some(a) = Add::from_v(&any) { return jvm::concat!("add", a.by()); }
if let Some(l) = Loud::from_v(&any) { return jvm::concat!("loud ", l.name()); }
if Base::from_v(&any).is_some() { "base".into() } else { "other".into() }"##),
        ("Main::main", r##"let b: Base = Base1::new(7).into();
let steps = |of: Vec<Step>| jvm::Array::from(of);
jvm::system::out_println(&Main::all(1, &steps(vec![Add::new(1).into(), Twice::new().into(), Named::new("abc".into()).into(), Fixed::One.into(), b.clone().into(), Step::from_fn(|y| y * 10)])));
jvm::system::out_println(&Main::all(1, &steps(vec![Fixed::Three.into(), Twice::new().again(), Named::new("xy".into()).again()])));
jvm::system::out_println(&jvm::concat!(Main::kind(&Add::new(1).into()), Main::kind(&Twice::new().into()), Main::kind(&Named::new("n".into()).into()), Main::kind(&Fixed::One.into()), Main::kind(&b.into()), Main::kind(&Step::from_fn(|x| x))));
let loud: Loud = Fixed::Three.into();
let up: Step = loud.clone().into();
let q = || Named::new("q".into());
jvm::system::out_println(&jvm::concat!(up.run(9), loud.name(), jvm::Object::same(&up, &Fixed::Three.into()), jvm::Object::equals(&up, &q().into()), jvm::Object::equals(&q(), &q())));"##),
        ("Step::again", r##"let own = self.clone();
Step::from_fn(move |x| own.run(own.run(x)))"##),
        ("Loud::loud_run", r##"x + self.name().length()"##),
        ("Base::base_by", r##"self.by"##),
        ("Base::to_string", r##"jvm::concat!("base", self.by())"##),
        ("BaseFields::new", r##"BaseFields { by }"##),
        ("Add::add_run", r##"x + self.by()"##),
        ("AddFields::new", r##"AddFields { base: BaseFields::new(by) }"##),
        ("Twice::new", r##"Twice(Rc::new(TwiceFields { base: AddFields::new(2) }))"##),
        ("Twice::run", r##"self.super_run(x) * 2"##),
        ("Twice::by", r##"self.super_by() + 1"##),
        ("Fixed::three_run", r##"3"##),
        ("Base1::run", r##"x - self.by"##),
    ]);
    assert_eq!(
        printed,
        r#"90
34
add1add3loud nloud ONEbaseother
3THREEtruefalsetrue
"#
    );
}

/// `Comparable` classes, an abstract one too, in generic code, and what a record
/// writes itself.
#[test]
fn a_comparable_type_is_compared_by_its_own_method() {
    let made = Made::good(
        r#"
public class Main {
    static class Version implements Comparable<Version> {
        final int major, minor;
        Version(int major, int minor) { this.major = major; this.minor = minor; }
        @Override public int compareTo(Version o) { return major != o.major ? Integer.compare(major, o.major) : minor - o.minor; }
        @Override public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Version)) return false;
            Version v = (Version) o;
            return v.major == major && v.minor == minor;
        }
        @Override public int hashCode() { return 31 * major + minor; }
        @Override public String toString() { return major + "." + minor; }
    }
    enum Size { S, M, L }
    static abstract class Money implements Comparable<Money> {
        abstract long cents();
        @Override public String toString() { return cents() + "c"; }
        public int compareTo(Money o) { return Long.compare(cents(), o.cents()); }
    }
    static class Coin extends Money { long cents() { return 5; } }
    static class Note extends Money { final long c; Note(long c) { this.c = c; } long cents() { return c; } }
    static <T extends Comparable<T>> T max(T[] all) {
        T best = all[0];
        for (T x : all) if (x.compareTo(best) > 0) best = x;
        return best;
    }
    record Range(int from, int to) {
        static int made;
        Range { if (from > to) throw new IllegalArgumentException("bad " + from); made++; }
        Range(int to) { this(0, to); }
        int size() { return to - from; }
        @Override public boolean equals(Object o) { return o instanceof Range r && r.size() == size(); }
        @Override public int hashCode() { return size(); }
    }
    public static void main(String[] args) {
        System.out.println(max(new Version[] {new Version(1, 2), new Version(1, 10), new Version(0, 99)}));
        System.out.println(max(new Integer[] {3, 9, 4}) + max(new String[] {"b", "a"}) + Size.S.compareTo(Size.L) + max(Size.values()));
        System.out.println(max(new Money[] {new Coin(), new Note(70), new Note(6)}));
        System.out.println(new Version(1, 2).equals(new Version(1, 2)) + " " + new Version(1, 2).equals("x") + new Version(2, 1).hashCode());
        System.out.println(new Range(3).equals(new Range(2, 5)) + " " + new Range(3) + Range.made + new Range(1, 2).hashCode());
        try {
            new Range(-1);
        } catch (IllegalArgumentException e) {
            System.out.println(e.getMessage() + Range.made);
        }
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Main::max", r##"let mut best = all.at(0);
for x in all { if jvm::Object::compare_to(&x, &best).unwrap() > 0 { best = x; } }
best"##),
        ("Main::main", r##"let v = Version::new;
jvm::system::out_println(&Main::max(&jvm::Array::of([v(1, 2), v(1, 10), v(0, 99)])));
let texts = jvm::Array::<jvm::JString>::of(["b".into(), "a".into()]);
let sizes = jvm::Array::from(<Size as jvm::Enum>::values());
jvm::system::out_println(&jvm::concat!(Main::max(&jvm::Array::of([3, 9, 4])), Main::max(&texts), jvm::Object::compare_to(&Size::S, &Size::L).unwrap(), Main::max(&sizes)));
jvm::system::out_println(&Main::max(&jvm::Array::<Money>::of([Coin::new().into(), Note::new(70).into(), Note::new(6).into()])));
jvm::system::out_println(&jvm::concat!(v(1, 2).equals(&Some(jvm::v(&v(1, 2)))), " ", v(1, 2).equals(&Some(jvm::v("x"))), v(2, 1).hash_code()));
jvm::system::out_println(&jvm::concat!(Range::new_int(3)?.equals(&Some(jvm::v(&Range::new_int_int(2, 5)?))), " ", Range::new_int(3)?, Range::made(), Range::new_int_int(1, 2)?.hash_code()));
if let Err(e) = Range::new_int(-1) {
    if !e.is_instance("java.lang.IllegalArgumentException") { return Err(e); }
    jvm::system::out_println(&jvm::concat!(e.get_message(), Range::made()));
}
Ok(())"##),
        ("Version::new", r##"Version(Rc::new(VersionFields { major, minor }))"##),
        ("Version::compare_to", r##"if self.major != o.major { self.major.cmp(&o.major) as i32 } else { self.minor - o.minor }"##),
        ("Version::equals", r##"o.as_ref().and_then(|o| o.downcast::<Version>()).is_some_and(|v| v.major == self.major && v.minor == self.minor)"##),
        ("Version::hash_code", r##"31 * self.major + self.minor"##),
        ("Version::to_string", r##"jvm::concat!(self.major, ".", self.minor)"##),
        ("Money::to_string", r##"jvm::concat!(self.cents(), "c")"##),
        ("Money::compare_to", r##"self.cents().cmp(&o.cents()) as i32"##),
        ("Coin::cents", r##"5"##),
        ("Note::new", r##"Note(Rc::new(NoteFields { base: MoneyFields::new(), c }))"##),
        ("Note::cents", r##"self.c"##),
        ("Range::new_int_int", r##"if from > to { return Err(jvm::Throwable::new("java.lang.IllegalArgumentException", jvm::concat!("bad ", from))); }
Range::set_made(Range::made() + 1);
Ok(Range(Rc::new(RangeFields { from, to })))"##),
        ("Range::new_int", r##"Range::new_int_int(0, to)"##),
        ("Range::size", r##"self.to - self.from"##),
        ("Range::equals", r##"o.as_ref().and_then(|o| o.downcast::<Range>()).is_some_and(|r| r.size() == self.size())"##),
        ("Range::hash_code", r##"self.size()"##),
    ]);
    assert_eq!(
        printed,
        r#"1.10
9b-2L
70c
true false63
true Range[from=0, to=3]31
bad 04
"#
    );
}

/// Every initialiser says when it runs: a class before its first object, static
/// method or static field, the class above before it, an interface only for a
/// field of its own, and a constant for nothing.
#[test]
fn initialisers_run_in_the_order_of_java() {
    let made = Made::good(
        r#"
public class Main {
    static String log = "";
    static int note(String s) { log += s; return s.length(); }
    static class Up { static int a = note("Up,"); int i = note("up.i,"); Up() { note("up(),"); } static void touch() {} }
    static class Down extends Up {
        static int b = note("Down,");
        static final int CONST = 5;
        static final String WORD = "w" + CONST;
        static final int[] TABLE = {1, note("Table,"), 3};
        int j = note("j,");
        { note("{},"); }
        Down() { this(1); note("down(),"); }
        Down(int x) { super(); note("down(int),"); }
        static { b += TABLE[1]; note("static" + b + ","); }
    }
    interface Limits { int MAX = note("Max,"); String NAME = "lim"; }
    static class Lazy { static final Lazy ONE = new Lazy("one"); static int count; final String name; Lazy(String name) { this.name = name; count++; } static Lazy one() { return ONE; } }
    public static void main(String[] args) {
        note(Down.CONST + Down.WORD + Limits.NAME + ",");
        Down d = new Down();
        note("|");
        note(Limits.MAX + ",");
        Down.touch();
        note(Lazy.one().name + Lazy.count + ",");
        System.out.println(log);
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::note",
            r##"Main::set_log(jvm::concat!(Main::log(), s));
s.length()"##,
        ),
        (
            "Main::main",
            r##"let say = |s: jvm::JString| { Main::note(&s); };
say(jvm::concat!(Down::CONST, Down::WORD, Limits::NAME, ","));
let d = Down::new();
say("|".into());
say(jvm::concat!(Limits::max(), ","));
Up::touch();
say(jvm::concat!(Lazy::one().name, Lazy::count(), ","));
jvm::system::out_println(&Main::log());"##,
        ),
        ("Up::init_a", r##"Main::note(&"Up,".into())"##),
        ("Up::touch_body", r##""##),
        (
            "UpFields::new",
            r##"let i = Main::note(&"up.i,".into());
Main::note(&"up(),".into());
UpFields { i }"##,
        ),
        ("Down::init_b", r##"Ok(Main::note(&"Down,".into()))"##),
        (
            "Down::init_table",
            r##"Ok(jvm::Array::of([1, Main::note(&"Table,".into()), 3]))"##,
        ),
        (
            "Down::init_static",
            r##"Down::set_b(Down::b() + Down::table().get(1)?);
Main::note(&jvm::concat!("static", Down::b(), ","));
Ok(())"##,
        ),
        (
            "Down::new_body",
            r##"let made = Down::new_int(1);
Main::note(&"down(),".into());
made"##,
        ),
        (
            "Down::new_int_body",
            r##"let base = UpFields::new();
let j = Main::note(&"j,".into());
Main::note(&"{},".into());
let made = Down(Rc::new(DownFields { base, j }));
Main::note(&"down(int),".into());
made"##,
        ),
        ("Limits::init_max", r##"Main::note(&"Max,".into())"##),
        ("Lazy::init_one2", r##"Lazy::new("one".into())"##),
        (
            "Lazy::new_body",
            r##"Lazy::set_count(Lazy::count() + 1);
Lazy(Rc::new(LazyFields { name }))"##,
        ),
        ("Lazy::one_body", r##"Lazy::one2()"##),
    ]);
    assert_eq!(
        printed,
        r#"5w5lim,Up,Down,Table,static11,up.i,up(),j,{},down(int),down(),|Max,4,one1,
"#
    );
}

/// Objects in objects in an object, a class in a method that makes itself, a
/// lambda in a field, and classes without a name that take arguments and
/// variables along.
#[test]
fn an_inner_object_reaches_those_around_it() {
    let made = Made::good(
        r#"
import java.util.function.IntSupplier;
public class Main {
    int depth = 1;
    class Mid {
        int depth = 2;
        class In {
            int depth = 3;
            int sum() { return depth + Mid.this.depth * 10 + Main.this.depth * 100; }
            void bump() { Main.this.depth++; Mid.this.depth++; depth++; }
        }
        In in() { return new In(); }
    }
    static abstract class Task {
        final String name;
        int runs;
        Task(String name) { this.name = name; }
        abstract int work(int x);
        final int go(int x) { runs++; return work(x); }
    }
    static int fact(int n) {
        class Fact { int of(int k) { return k <= 1 ? 1 : k * new Fact().of(k - 1); } }
        return new Fact().of(n);
    }
    final IntSupplier later = () -> depth * 1000;
    static int apply(Task t, int x) { return t.go(x) + t.go(x); }
    int[] cells() {
        int[] made = {0};
        Task task = new Task("cells") {
            int last = 5;
            int work(int x) { made[0] += x; depth += last; return made[0] + last++; }
        };
        int r = apply(task, 4);
        return new int[] {made[0], r, task.runs, depth};
    }
    public static void main(String[] args) {
        Main m = new Main();
        Main.Mid mid = m.new Mid();
        Main.Mid.In in = mid.in();
        in.bump();
        System.out.println(in.sum() + " " + mid.new In().sum() + " " + m.later.getAsInt() + " " + fact(5));
        String text = "";
        for (int x : m.cells()) text += x + ",";
        System.out.println(text + new Task("t" + args.length) { int work(int x) { return name.length() + x; } }.go(1));
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Main::new", r##"let made = Main(Rc::new(MainFields { depth: jvm::Field::new(1), later: jvm::Field::new(None) }));
let own = made.clone();
made.later.set(Some(Rc::new(move || Ok(own.depth.get() * 1000))));
made"##),
        ("Main::fact", r##"Fact::new().of(n)"##),
        ("Main::apply", r##"t.go(x) + t.go(x)"##),
        ("Main::cells", r##"let made = jvm::Array::of([0]);
let task: Task = Task1::new(self.clone(), made.clone(), "cells".into()).into();
let r = Main::apply(&task, 4);
jvm::Array::of([made.at(0), r, task.runs.get(), self.depth.get()])"##),
        ("Main::main", r##"let m = Main::new();
let mid = Mid::new(m.clone());
let inner = mid.r#in();
inner.bump();
jvm::system::out_println(&jvm::concat!(inner.sum(), " ", In::new(mid.clone()).sum(), " ", m.later.get().unwrap()().or_throw(), " ", Main::fact(5)));
let mut text = jvm::JString::from("");
for x in m.cells() { text = jvm::concat!(text, x, ","); }
jvm::system::out_println(&jvm::concat!(text, Task2::new(jvm::concat!("t", args.length())).go(1)));"##),
        ("Mid::r#in", r##"In::new(self.clone())"##),
        ("In::sum", r##"self.depth.get() + self.outer.depth.get() * 10 + self.outer.outer.depth.get() * 100"##),
        ("In::bump", r##"for d in [&self.outer.outer.depth, &self.outer.depth, &self.depth] { d.set(d.get() + 1); }"##),
        ("Task::go", r##"self.runs.set(self.runs.get() + 1);
self.work(x)"##),
        ("TaskFields::new", r##"TaskFields { name, runs: jvm::Field::new(0) }"##),
        ("Fact::of", r##"if k <= 1 { 1 } else { k * Fact::new().of(k - 1) }"##),
        ("Task1::work", r##"self.made.put(0, self.made.at(0) + x);
let last = self.last.get();
self.outer.depth.set(self.outer.depth.get() + last);
self.last.set(last + 1);
self.made.at(0) + last"##),
        ("Task2::work", r##"self.name.length() + x"##),
    ]);
    assert_eq!(
        printed,
        r#"234 233 2000 120
8,23,2,13,3
"#
    );
}

/// An inner class of a generic class and a class in a generic method use its
/// type parameter without declaring it; in Rust it is one of their own.
#[test]
fn an_inner_class_has_the_parameters_around_it() {
    let made = Made::good(
        r#"
public class Main {
    static class Chain<T> {
        private class Node {
            final T value;
            Node next;
            Node(T value) { this.value = value; }
        }
        class Cursor {
            Node at = head;
            boolean more() { return at != null; }
            T next() { T value = at.value; at = at.next; seen++; return value; }
        }
        Node head, tail;
        int seen;
        void add(T value) {
            Node node = new Node(value);
            if (head == null) head = node; else tail.next = node;
            tail = node;
        }
        Cursor cursor() { return new Cursor(); }
        <R> Chain<R> each(java.util.function.Function<T, R> f) {
            Chain<R> made = new Chain<>();
            for (Cursor c = cursor(); c.more();) made.add(f.apply(c.next()));
            return made;
        }
    }
    static <T extends Comparable<T>> T most(Chain<T> all) {
        class Best {
            T best;
            void take(T x) { if (best == null || x.compareTo(best) > 0) best = x; }
        }
        Best best = new Best();
        for (Chain<T>.Cursor c = all.cursor(); c.more();) best.take(c.next());
        return best.best;
    }
    public static void main(String[] args) {
        Chain<String> chain = new Chain<>();
        for (String s : new String[] {"b", "dd", "c"}) chain.add(s);
        String text = "";
        for (Chain<String>.Cursor c = chain.cursor(); c.more();) text += c.next();
        System.out.println(text + chain.seen + most(chain) + most(chain.each(String::length)));
    }
}
"#,
    );
    made.has(&[
        r#"pub struct NodeFields<T: jvm::Object> {
    pub value: T,
    pub next: jvm::Field<Option<Node<T>>>,
}"#,
        r#"pub fn cursor(&self) -> Cursor<T> {"#,
    ]);
    let printed = made.runs(&[
        ("Main::most", r##"let best = Best::new();
let c = all.cursor();
while c.more() { best.take(&c.next()); }
best.best.get()"##),
        ("Main::main", r##"let chain = Chain::<jvm::JString>::new();
for s in ["b", "dd", "c"] { chain.add(&s.into()); }
let mut text = jvm::JString::from("");
let c = chain.cursor();
while c.more() { text = jvm::concat!(text, c.next()); }
let length: jvm::Func1<jvm::JString, i32> = Rc::new(|x| Ok(x.length()));
jvm::system::out_println(&jvm::concat!(text, chain.seen.get(), Main::most(&chain), Main::most(&chain.each(&length))));"##),
        ("Chain::add", r##"let node = Node::new(value.clone());
match self.tail.get() {
    Some(tail) => tail.next.set(Some(node.clone())),
    None => self.head.set(Some(node.clone())),
}
self.tail.set(Some(node));"##),
        ("Chain::cursor", r##"Cursor::new(self.clone())"##),
        ("Chain::each", r##"let made = Chain::new();
let c = self.cursor();
while c.more() { made.add(&f(c.next()).or_throw()); }
made"##),
        ("Node::new", r##"Node(Rc::new(NodeFields { value, next: jvm::Field::new(None) }))"##),
        ("Cursor::new", r##"let at = jvm::Field::new(outer.head.get());
Cursor(Rc::new(CursorFields { outer, at }))"##),
        ("Cursor::more", r##"self.at.get().is_some()"##),
        ("Cursor::next", r##"let at = self.at.get().unwrap();
self.at.set(at.next.get());
self.outer.seen.set(self.outer.seen.get() + 1);
at.value.clone()"##),
        ("Best::take",
            r##"if self.best.get().is_none_or(|b| jvm::Object::compare_to(x, &b).unwrap() > 0) { self.best.set(Some(x.clone())); }"##,
        ),
    ]);
    assert_eq!(
        printed,
        r#"bddc3dd2
"#
    );
}

/// A class of the program that the JDK asks: an iterator without a name, one
/// with it, a `Supplier` that is a `Runnable` too, and an enum whose constants
/// answer for a function.
#[test]
fn a_class_answers_for_an_interface_of_the_jdk() {
    let made = Made::good(
        r#"
import java.util.Iterator;
import java.util.NoSuchElementException;
import java.util.function.IntBinaryOperator;
import java.util.function.Supplier;
public class Main {
    static class Span implements Iterable<Integer> {
        final int from, to;
        int walks;
        Span(int from, int to) { this.from = from; this.to = to; }
        @Override public Iterator<Integer> iterator() {
            walks++;
            return new Iterator<Integer>() {
                int at = from;
                @Override public boolean hasNext() { return at < to; }
                @Override public Integer next() {
                    if (at >= to) throw new NoSuchElementException("past " + to);
                    return at++;
                }
            };
        }
    }
    static class Words implements Iterator<String> {
        final String text;
        int at;
        Words(String text) { this.text = text; }
        public boolean hasNext() { return at < text.length(); }
        public String next() {
            int end = text.indexOf(' ', at);
            if (end < 0) end = text.length();
            String word = text.substring(at, end);
            at = end + 1;
            return word;
        }
    }
    static class Count implements Supplier<String>, Runnable {
        int n;
        @Override public String get() { return "n" + n; }
        @Override public void run() { n += 2; }
    }
    enum Op implements IntBinaryOperator {
        ADD { public int applyAsInt(int a, int b) { return a + b; } },
        MUL { public int applyAsInt(int a, int b) { return a * b; } }
    }
    static void twice(Runnable r) { r.run(); r.run(); }
    static String ask(Supplier<String> s) { return s.get() + s.get(); }
    static int fold(Span all, int from, IntBinaryOperator op) {
        for (int x : all) from = op.applyAsInt(from, x);
        return from;
    }
    public static void main(String[] args) {
        Span span = new Span(1, 5);
        System.out.println(fold(span, 0, Op.ADD) + " " + fold(span, 1, Op.MUL) + " " + span.walks);
        String text = "";
        for (Words w = new Words("a bc  d"); w.hasNext();) text += "[" + w.next() + "]";
        Iterator<String> plain = new Words("x y");
        while (plain.hasNext()) text += plain.next();
        System.out.println(text);
        Count count = new Count();
        twice(count);
        System.out.println(ask(count) + ask(() -> "s") + count.n);
        Iterator<Integer> it = new Span(7, 8).iterator();
        System.out.println(it.next());
        try {
            it.next();
        } catch (NoSuchElementException e) {
            System.out.println(e.getMessage());
        }
    }
}
"#,
    );
    made.has(&[r#"        match self {
            Op::Add => self.add_apply_as_int(a, b),
            Op::Mul => self.mul_apply_as_int(a, b),
        }
"#]);
    let printed = made.runs(&[
        ("Main::twice", r##"r().or_throw();
r().or_throw();"##),
        ("Main::ask", r##"jvm::concat!(s().or_throw(), s().or_throw())"##),
        ("Main::fold", r##"let mut from = from;
for x in all.iterator() { from = op(from, x)?; }
Ok(from)"##),
        ("Main::main", r##"let span = Span::new(1, 5);
jvm::system::out_println(&jvm::concat!(Main::fold(&span, 0, &Op::Add.into())?, " ", Main::fold(&span, 1, &Op::Mul.into())?, " ", span.walks.get()));
let mut text = jvm::JString::from("");
let w = Words::new("a bc  d".into());
while w.has_next() { text = jvm::concat!(text, "[", w.next(), "]"); }
let plain: jvm::Iterator<jvm::JString> = Words::new("x y".into()).into();
while plain.has_next() { text = jvm::concat!(text, plain.next()?); }
jvm::system::out_println(&text);
let count = Count::new();
Main::twice(&count.clone().into());
let s: jvm::Func0<jvm::JString> = Rc::new(|| Ok("s".into()));
jvm::system::out_println(&jvm::concat!(Main::ask(&count.clone().into()), Main::ask(&s), count.n.get()));
let it = Span::new(7, 8).iterator();
jvm::system::out_println(&it.next()?);
match it.next() {
    Err(e) if e.is_instance("java.util.NoSuchElementException") => jvm::system::out_println(&e.get_message()),
    other => { other?; }
}
Ok(())"##),
        ("Span::new", r##"Span(Rc::new(SpanFields { from, to, walks: jvm::Field::new(0) }))"##),
        ("Span::iterator", r##"self.walks.set(self.walks.get() + 1);
Iterator1::new(self.clone()).into()"##),
        ("Iterator1::new", r##"let at = jvm::Field::new(outer.from);
Iterator1(Rc::new(Iterator1Fields { outer, at }))"##),
        ("Iterator1::has_next", r##"self.at.get() < self.outer.to"##),
        ("Iterator1::next", r##"let at = self.at.get();
if at >= self.outer.to { return Err(jvm::Throwable::new("java.util.NoSuchElementException", jvm::concat!("past ", self.outer.to))); }
self.at.set(at + 1);
Ok(at)"##),
        ("Words::new", r##"Words(Rc::new(WordsFields { text, at: jvm::Field::new(0) }))"##),
        ("Words::has_next", r##"self.at.get() < self.text.length()"##),
        ("Words::next", r##"let at = self.at.get();
let mut end = self.text.index_of_from(" ", at);
if end < 0 { end = self.text.length(); }
self.at.set(end + 1);
self.text.substring(at, end).or_throw()"##),
        ("Count::get", r##"jvm::concat!("n", self.n.get())"##),
        ("Count::run", r##"self.n.set(self.n.get() + 2);"##),
        ("Op::add_apply_as_int", r##"a + b"##),
        ("Op::mul_apply_as_int", r##"a * b"##),
    ]);
    assert_eq!(
        printed,
        r#"10 24 2
[a][bc][][d]xy
n4n4ss4
7
past 8
"#
    );
}

/// Only the types below have the code: the one that says it implements the
/// interface of the JDK asks the object, whether a constant, a class two below
/// it or one that throws.
#[test]
fn the_types_below_answer_for_an_interface_of_the_jdk() {
    let made = Made::good(
        r#"
import java.util.function.Function;
import java.util.function.IntBinaryOperator;
public class Main {
    enum Op implements IntBinaryOperator {
        ADD("+") { @Override public int applyAsInt(int a, int b) { return a + b; } },
        DIV("/") { @Override public int applyAsInt(int a, int b) { return a / b; } };
        final String sign;
        Op(String sign) { this.sign = sign; }
    }
    static abstract class Job implements Runnable, Comparable<Job> {
        static String log = "";
        final int cost;
        Job(int cost) { this.cost = cost; }
        void both() { run(); log += cost + ";"; }
    }
    static abstract class Quiet extends Job {
        Quiet(int cost) { super(cost); }
        @Override public int compareTo(Job o) { return cost - o.cost; }
    }
    static class Sweep extends Quiet {
        Sweep() { super(3); }
        @Override public void run() { log += "sweep"; }
    }
    static class Twice extends Job {
        final Job of;
        Twice(Job of) { super(of.cost * 2); this.of = of; }
        @Override public void run() { of.run(); of.both(); }
        @Override public int compareTo(Job o) { return o.cost > 5 ? -1 : 1; }
    }
    interface Res extends AutoCloseable { String read(); }
    static class Box implements Res {
        int left = 2;
        @Override public String read() { return left-- > 0 ? "r" + left : null; }
        @Override public void close() { Job.log += "closed" + left; }
    }
    static class Null implements Res {
        @Override public String read() { return "null"; }
        @Override public void close() throws Exception { throw new Exception("no close"); }
    }
    static abstract class Named implements Function<String, Integer> { String name() { return "f"; } }
    static class Len extends Named { @Override public Integer apply(String s) { return s.length(); } }
    static class Digit extends Named {
        @Override public Integer apply(String s) { return s.isEmpty() ? -1 : s.charAt(0) - '0'; }
        @Override String name() { return "d"; }
    }
    static int fold(int[] all, IntBinaryOperator op) {
        int r = all[0];
        for (int i = 1; i < all.length; i++) r = op.applyAsInt(r, all[i]);
        return r;
    }
    static void go(Runnable r) { r.run(); }
    static String ask(Function<String, Integer> f, String s) { return "" + f.apply(s); }
    static void use(Res r) {
        try (r) {
            Job.log += r.read() + r.read() + r.read() + ",";
        } catch (Exception e) {
            Job.log += e.getMessage() + ";";
        }
    }
    public static void main(String[] args) {
        int[] all = {90, 5, 3};
        for (Op op : Op.values()) System.out.println(op + op.sign + fold(all, op) + " " + op.applyAsInt(7, 2));
        try {
            fold(new int[] {1, 0}, Op.DIV);
        } catch (ArithmeticException e) {
            System.out.println(e.getMessage());
        }
        Job sweep = new Sweep();
        Job twice = new Twice(sweep);
        go(sweep);
        go(twice);
        twice.both();
        System.out.println(Job.log + " " + sweep.compareTo(twice) + twice.compareTo(sweep) + twice.compareTo(twice));
        Job.log = "";
        use(new Box());
        use(new Null());
        Named[] named = {new Len(), new Digit()};
        for (Named n : named) Job.log += n.name() + n.apply("42") + ask(n, "") + ";";
        System.out.println(Job.log);
    }
}
"#,
    );
    made.has(&[r#"impl From<Job> for jvm::Func0<()> {"#]);
    let printed = made.runs(&[
        ("Main::fold", r##"let mut r = all.get(0)?;
for i in 1..all.length() { r = op(r, all.get(i)?)?; }
Ok(r)"##),
        ("Main::go", r##"r().or_throw()"##),
        ("Main::ask", r##"jvm::concat!("", f(s.clone()).or_throw())"##),
        ("Main::r#use", r##"let read = jvm::concat!(Job::log(), r.read(), r.read(), r.read(), ",");
Job::set_log(read);
if let Err(e) = r.close() { Job::set_log(jvm::concat!(Job::log(), e.get_message(), ";")); }"##),
        ("Main::main", r##"let all = jvm::Array::of([90, 5, 3]);
for op in <Op as jvm::Enum>::values() {
    let op = op.clone();
    jvm::system::out_println(&jvm::concat!(op, op.sign, Main::fold(&all, &op.into())?, " ", op.apply_as_int(7, 2)?));
}
match Main::fold(&jvm::Array::of([1, 0]), &Op::Div.into()) {
    Err(e) if e.is_instance("java.lang.ArithmeticException") => jvm::system::out_println(&e.get_message()),
    other => { other?; }
}
let sweep: Job = Sweep::new().into();
let twice: Job = Twice::new(sweep.clone()).into();
Main::go(&sweep.clone().into());
Main::go(&twice.clone().into());
twice.both();
jvm::system::out_println(&jvm::concat!(Job::log(), " ", sweep.compare_to(&twice), jvm::Object::compare_to(&twice, &sweep).unwrap(), twice.compare_to(&twice)));
Job::set_log("".into());
Main::r#use(&Box2::new().into());
Main::r#use(&Null::new().into());
for n in [Named::from(Len::new()), Digit::new().into()] {
    let more = jvm::concat!(Job::log(), n.name(), n.apply(&"42".into()), Main::ask(&n.clone().into(), &"".into()), ";");
    Job::set_log(more);
}
jvm::system::out_println(&Job::log());
Ok(())"##),
        ("Op::add_apply_as_int", r##"a + b"##),
        ("Op::div_apply_as_int", r##"jvm::div(a, b)"##),
        ("OpFields::new", r##"OpFields { sign }"##),
        ("Job::both", r##"self.run();
Job::set_log(jvm::concat!(Job::log(), self.cost, ";"));"##),
        ("JobFields::new", r##"JobFields { cost }"##),
        ("Quiet::compare_to", r##"self.cost - o.cost"##),
        ("QuietFields::new", r##"QuietFields { base: JobFields::new(cost) }"##),
        ("Sweep::new_body", r##"Sweep(Rc::new(SweepFields { base: QuietFields::new(3) }))"##),
        ("Sweep::run", r##"Job::set_log(jvm::concat!(Job::log(), "sweep"));"##),
        ("Twice::new_body", r##"Twice(Rc::new(TwiceFields { base: JobFields::new(of.cost * 2), of }))"##),
        ("Twice::run", r##"self.of.run();
self.of.both();"##),
        ("Twice::compare_to", r##"if o.cost > 5 { -1 } else { 1 }"##),
        ("Box2::read", r##"let left = self.left.get();
self.left.set(left - 1);
(left > 0).then(|| jvm::concat!("r", left - 1))"##),
        ("Box2::close", r##"Job::set_log(jvm::concat!(Job::log(), "closed", self.left.get()));"##),
        ("Null::read", r##"Some("null".into())"##),
        ("Null::close", r##"Err(jvm::Throwable::new("java.lang.Exception", "no close"))"##),
        ("Named::named_name", r##""f".into()"##),
        ("Len::apply", r##"s.length()"##),
        ("Digit::apply", r##"if s.is_empty() { -1 } else { i32::from(s.char_at(0).or_throw()) - 48 }"##),
        ("Digit::name", r##""d".into()"##),
    ]);
    assert_eq!(
        printed,
        r#"ADD+98 9
DIV/6 3
/ by zero
sweepsweepsweep3;sweepsweep3;6; -31-1
r1r0null,closed-1nullnullnull,no close;f20;d4-1;
"#
    );
}

/// A sealed interface with records and a class: `switch` over it is a `match`,
/// and an exception carries one of them.
#[test]
fn a_sealed_interface_is_matched() {
    let made = Made::good(
        r#"
public class Main {
    sealed interface Expr permits Num, Bin, Neg {
        default int size() { return 1; }
    }
    record Num(int value) implements Expr {}
    record Bin(char op, Expr left, Expr right) implements Expr {
        @Override public int size() { return 1 + left.size() + right.size(); }
    }
    static final class Neg implements Expr {
        final Expr of;
        Neg(Expr of) { this.of = of; }
        @Override public int size() { return 1 + of.size(); }
    }
    static class DivisionException extends RuntimeException {
        final Expr where;
        DivisionException(Expr where) { super("zero under " + show(where)); this.where = where; }
    }
    static int eval(Expr e) {
        return switch (e) {
            case Num n -> n.value();
            case Neg n -> -eval(n.of);
            case Bin b when b.op() == '/' -> {
                int d = eval(b.right());
                if (d == 0) throw new DivisionException(b);
                yield eval(b.left()) / d;
            }
            case Bin(char op, Expr l, Expr r) -> op == '+' ? eval(l) + eval(r) : eval(l) * eval(r);
        };
    }
    static String show(Expr e) {
        if (e instanceof Num(int v)) return "" + v;
        if (e instanceof Bin b) return "(" + show(b.left()) + b.op() + show(b.right()) + ")";
        return "-" + show(((Neg) e).of);
    }
    static Expr parse(String text, int[] at) {
        char c = text.charAt(at[0]++);
        if (c >= '0' && c <= '9') return new Num(c - '0');
        if (c == '-') return new Neg(parse(text, at));
        Expr left = parse(text, at);
        return new Bin(c, left, parse(text, at));
    }
    public static void main(String[] args) {
        for (String text : new String[] {"+1*23", "/-93", "*2/5-+11", "/4+1-1"}) {
            Expr e = parse(text, new int[] {0});
            String line = show(e) + " #" + e.size() + " = ";
            try {
                System.out.println(line + eval(e));
            } catch (DivisionException x) {
                System.out.println(line + x.getMessage() + " " + x.where.equals(e) + x.where.equals(parse(text, new int[1])));
            }
        }
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Main::eval", r##"if let Some(n) = e.as_num() { return Ok(n.value()); }
if let Some(n) = e.as_neg() { return Ok(-Main::eval(&n.of)?); }
let b = e.as_bin().unwrap();
if b.op() == u16::from(b'/') {
    let d = Main::eval(&b.right())?;
    if d == 0 { return Err(DivisionException::new(b.into()).into()); }
    return jvm::div(Main::eval(&b.left())?, d);
}
let (l, r) = (Main::eval(&b.left())?, Main::eval(&b.right())?);
Ok(if b.op() == u16::from(b'+') { l + r } else { l * r })"##),
        ("Main::show", r##"match e {
    Expr::Num(n) => jvm::concat!("", n.value()),
    Expr::Bin(b) => jvm::concat!("(", Main::show(&b.left()), b.op(), Main::show(&b.right()), ")"),
    Expr::Neg(n) => jvm::concat!("-", Main::show(&n.of)),
}"##),
        ("Main::parse", r##"let c = text.char_at(at.at(0)).or_throw();
at.put(0, at.at(0) + 1);
if (48..=57).contains(&c) { return Num::new(i32::from(c) - 48).into(); }
if c == u16::from(b'-') { return Neg::new(Main::parse(text, at)).into(); }
let left = Main::parse(text, at);
Bin::new(c, left, Main::parse(text, at)).into()"##),
        ("Main::main", r##"for text in ["+1*23", "/-93", "*2/5-+11", "/4+1-1"] {
    let text = jvm::JString::from(text);
    let e = Main::parse(&text, &jvm::Array::of([0]));
    let line = jvm::concat!(Main::show(&e), " #", e.size(), " = ");
    match Main::eval(&e) {
        Ok(x) => jvm::system::out_println(&jvm::concat!(line, x)),
        Err(x) => {
            let Some(x) = DivisionException::catch(&x) else { jvm::throw(x) };
            let at = &x.fields.r#where;
            let again = Main::parse(&text, &jvm::Array::of([0]));
            jvm::system::out_println(&jvm::concat!(line, x.get_message(), " ", jvm::Object::equals(at, &e), jvm::Object::equals(at, &again)));
        }
    }
}"##),
        ("Expr::expr_size", r##"1"##),
        ("Bin::size", r##"1 + self.left.size() + self.right.size()"##),
        ("Neg::new", r##"Neg(Rc::new(NegFields { of }))"##),
        ("Neg::size", r##"1 + self.of.size()"##),
        ("DivisionException::new", r##"let message = jvm::concat!("zero under ", Main::show(&r#where));
DivisionException::with_super(jvm::Throwable::new("java.lang.RuntimeException", message), DivisionExceptionFields { r#where })"##),
    ]);
    assert_eq!(
        printed,
        r#"(1+(2*3)) #5 = 7
(-9/3) #4 = -3
(2*(5/-(1+1))) #8 = -4
(4/(1+-1)) #6 = zero under (4/(1+-1)) truefalse
"#
    );
}

/// An interface whose objects are all known extends one that a lambda can be:
/// the same object behind both.
#[test]
fn a_closed_interface_extends_an_open_one() {
    let made = Made::good(
        r#"
public class Main {
    interface Rule { boolean ok(String s); default Rule and(Rule o) { return s -> ok(s) && o.ok(s); } static Rule not(Rule r) { return s -> !r.ok(s); } }
    interface Named extends Rule { String name(); int weight(); }
    record Longer(int than) implements Named {
        public boolean ok(String s) { return s.length() > than; }
        public String name() { return "longer" + than; }
        public int weight() { return than; }
    }
    static class Starts implements Named {
        private final String with;
        int asked;
        Starts(String with) { this.with = with; }
        public boolean ok(String s) { asked++; return s.startsWith(with); }
        public String name() { return "starts " + with; }
        public int weight() { return with.length() * 10; }
    }
    static String report(Rule[] rules, String s) {
        String out = "";
        for (Rule r : rules) {
            out += r.ok(s) ? "+" : "-";
            if (r instanceof Named n) out += n.name() + "/" + n.weight();
            out += r instanceof Longer ? "L;" : ";";
        }
        return out;
    }
    static Named heavier(Named a, Named b) { return a.weight() >= b.weight() ? a : b; }
    public static void main(String[] args) {
        Starts ab = new Starts("ab");
        Named three = new Longer(3);
        Rule both = ab.and(three);
        Rule[] rules = {ab, three, both, Rule.not(both), String::isEmpty, heavier(ab, three)};
        System.out.println(report(rules, "abcd"));
        System.out.println(report(rules, "abc") + ab.asked);
        System.out.println((heavier(three, ab) == rules[5]) + " " + rules[1].equals(new Longer(3)) + " " + three.name());
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Main::report", r##"let mut out = jvm::JString::from("");
for r in rules {
    out = jvm::concat!(out, if r.ok(s) { "+" } else { "-" });
    let any = jvm::v(&r);
    if let Some(n) = Named::from_v(&any) { out = jvm::concat!(out, n.name(), "/", n.weight()); }
    out = jvm::concat!(out, if any.downcast::<Longer>().is_some() { "L;" } else { ";" });
}
out"##),
        ("Main::heavier", r##"if a.weight() >= b.weight() { a.clone() } else { b.clone() }"##),
        ("Main::main", r##"let ab = Starts::new("ab".into());
let three: Named = Longer::new(3).into();
let both = ab.and(&three.clone().into());
let rules: jvm::Array<Rule> = jvm::Array::of([ab.clone().into(), three.clone().into(), both.clone(), Rule::not(&both), Rule::from_fn(|s| s.is_empty()), Main::heavier(&ab.clone().into(), &three).into()]);
jvm::system::out_println(&Main::report(&rules, &"abcd".into()));
jvm::system::out_println(&jvm::concat!(Main::report(&rules, &"abc".into()), ab.asked.get()));
let heavy: Rule = Main::heavier(&three, &ab.clone().into()).into();
jvm::system::out_println(&jvm::concat!(jvm::Object::same(&heavy, &rules.at(5)), " ", jvm::Object::equals(&rules.at(1), &Longer::new(3).into()), " ", three.name()));"##),
        ("Rule::and", r##"let (own, o) = (self.clone(), o.clone());
Rule::from_fn(move |s| own.ok(s) && o.ok(s))"##),
        ("Rule::not", r##"let r = r.clone();
Rule::from_fn(move |s| !r.ok(s))"##),
        ("Longer::ok", r##"s.length() > self.than"##),
        ("Longer::name", r##"jvm::concat!("longer", self.than)"##),
        ("Longer::weight", r##"self.than"##),
        ("Starts::new", r##"Starts(Rc::new(StartsFields { with, asked: jvm::Field::new(0) }))"##),
        ("Starts::ok", r##"self.asked.set(self.asked.get() + 1);
s.starts_with(&self.with)"##),
        ("Starts::name", r##"jvm::concat!("starts ", self.with)"##),
        ("Starts::weight", r##"self.with.length() * 10"##),
    ]);
    assert_eq!(
        printed,
        r#"+starts ab/20;+longer3/3L;+;-;-;+starts ab/20;
+starts ab/20;-longer3/3L;-;+;-;+starts ab/20;8
true true longer3
"#
    );
}

/// A method with a type parameter of its own on an interface with known
/// objects, for visitors that fix it: one gives null.
#[test]
fn a_visitor_fixes_what_it_gives() {
    let made = Made::good(
        r#"
public class Main {
    interface Expr { <R> R accept(Visitor<R> v); }
    record Num(int value) implements Expr {
        public <R> R accept(Visitor<R> v) { return v.num(this); }
    }
    record Add(Expr a, Expr b) implements Expr {
        public <R> R accept(Visitor<R> v) { return v.add(this); }
    }
    interface Visitor<R> { R num(Num n); R add(Add a); }
    static class Eval implements Visitor<Integer> {
        int steps;
        public Integer num(Num n) { steps++; return n.value(); }
        public Integer add(Add a) { return a.a().accept(this) + a.b().accept(this); }
    }
    static class Show implements Visitor<String> {
        public String num(Num n) { return "" + n.value(); }
        public String add(Add a) { return "(" + a.a().accept(this) + "+" + a.b().accept(this) + ")"; }
    }
    static class First implements Visitor<String> {
        final int over;
        First(int over) { this.over = over; }
        public String num(Num n) { return n.value() > over ? "n" + n.value() : null; }
        public String add(Add a) {
            String left = a.a().accept(this);
            return left != null ? left : a.b().accept(this);
        }
    }
    sealed interface Tree permits Leaf, Fork {}
    record Leaf(int n) implements Tree {}
    record Fork(Tree l, Tree r) implements Tree {}
    static int sum(Tree t) {
        return switch (t) {
            case Leaf l -> l.n();
            case Fork f -> sum(f.l()) + sum(f.r());
        };
    }
    public static void main(String[] args) {
        Expr e = new Add(new Num(1), new Add(new Num(2), new Num(3)));
        Eval eval = new Eval();
        System.out.println(e.accept(new Show()) + "=" + e.accept(eval) + " " + eval.steps + " " + e);
        System.out.println(e.accept(new First(1)) + e.accept(new First(3)));
        System.out.println(sum(new Fork(new Leaf(4), new Fork(new Leaf(5), new Leaf(6)))));
    }
}
"#,
    );
    made.has(&[
        r#"pub fn accept<R: jvm::Object>(&self, v: &Visitor<R>) -> R {"#,
        r#"impl VisitorMethods<Option<jvm::JString>> for First {"#,
    ]);
    let printed = made.runs(&[
        ("Main::sum", r##"match t {
    Tree::Leaf(l) => l.n(),
    Tree::Fork(f) => Main::sum(&f.l()) + Main::sum(&f.r()),
}"##),
        ("Main::main", r##"let num = |n| Expr::from(Num::new(n));
let e: Expr = Add::new(num(1), Add::new(num(2), num(3)).into()).into();
let eval = Eval::new();
let text = e.accept(&Show::new().into());
jvm::system::out_println(&jvm::concat!(text, "=", e.accept(&eval.clone().into()), " ", eval.steps.get(), " ", e));
jvm::system::out_println(&jvm::concat!(e.accept(&First::new(1).into()), e.accept(&First::new(3).into())));
let leaf = |n| Tree::from(Leaf::new(n));
jvm::system::out_println(&Main::sum(&Fork::new(leaf(4), Fork::new(leaf(5), leaf(6)).into()).into()));"##),
        ("Num::accept", r##"v.num(self)"##),
        ("Add::accept", r##"v.add(self)"##),
        ("Eval::num", r##"self.steps.set(self.steps.get() + 1);
n.value()"##),
        ("Eval::add", r##"let own: Visitor<i32> = self.clone().into();
a.a().accept(&own) + a.b().accept(&own)"##),
        ("Show::num", r##"jvm::concat!("", n.value())"##),
        ("Show::add", r##"let own: Visitor<jvm::JString> = self.clone().into();
jvm::concat!("(", a.a().accept(&own), "+", a.b().accept(&own), ")")"##),
        ("First::new", r##"First(Rc::new(FirstFields { over }))"##),
        ("First::num", r##"(n.value() > self.over).then(|| jvm::concat!("n", n.value()))"##),
        ("First::add", r##"let own: Visitor<Option<jvm::JString>> = self.clone().into();
a.a().accept(&own).or_else(|| a.b().accept(&own))"##),
    ]);
    assert_eq!(
        printed,
        r#"(1+(2+3))=6 3 Add[a=Num[value=1], b=Add[a=Num[value=2], b=Num[value=3]]]
n2null
15
"#
    );
}

/// A generic list of the program in a `for` loop: its iterator has no name and
/// reaches the nodes, and a class in a generic method keeps the best.
#[test]
fn a_generic_list_gives_an_iterator() {
    let made = Made::good(
        r#"
import java.util.Iterator;
import java.util.NoSuchElementException;
public class Main {
    static class Chain<T> implements Iterable<T> {
        private class Node {
            T value;
            Node next;
            Node(T value) { this.value = value; }
        }
        private Node head, tail;
        private int size;
        void add(T value) {
            Node node = new Node(value);
            if (head == null) head = node; else tail.next = node;
            tail = node;
            size++;
        }
        T get(int at) {
            Node node = head;
            while (at-- > 0) node = node.next;
            return node.value;
        }
        public Iterator<T> iterator() {
            return new Iterator<T>() {
                private Node at = head;
                public boolean hasNext() { return at != null; }
                public T next() {
                    if (at == null) throw new NoSuchElementException("end of " + size);
                    T value = at.value;
                    at = at.next;
                    return value;
                }
            };
        }
    }
    interface Taker<A> { void take(A a); }
    static <T extends Comparable<T>> T most(Chain<T> all) {
        class Best implements Taker<T> {
            T best;
            public void take(T x) { if (best == null || x.compareTo(best) > 0) best = x; }
        }
        Best best = new Best();
        for (T x : all) best.take(x);
        return best.best;
    }
    public static void main(String[] args) {
        Chain<String> chain = new Chain<>();
        for (String s : new String[] {"b", "d", "c"}) chain.add(s);
        String text = "";
        for (String s : chain) text += s;
        System.out.println(text + chain.size + chain.get(2) + most(chain));
        try {
            Iterator<String> it = chain.iterator();
            while (true) it.next();
        } catch (NoSuchElementException e) {
            System.out.println(e.getMessage());
        }
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Main::most", r##"let best = Best::new();
for x in all.iterator() { best.take(&x); }
Ok(best.best.get())"##),
        ("Main::main", r##"let chain = Chain::<jvm::JString>::new();
for s in ["b", "d", "c"] { chain.add(&s.into()); }
let mut text = jvm::JString::from("");
for s in chain.iterator() { text = jvm::concat!(text, s); }
jvm::system::out_println(&jvm::concat!(text, chain.size.get(), chain.get(2), Main::most(&chain)?));
let it = chain.iterator();
loop {
    match it.next() {
        Err(e) if e.is_instance("java.util.NoSuchElementException") => {
            jvm::system::out_println(&e.get_message());
            return Ok(());
        }
        other => { other?; }
    }
}"##),
        ("Chain::add", r##"let node = Node::new(value.clone());
match self.tail.get() {
    Some(tail) => tail.next.set(Some(node.clone())),
    None => self.head.set(Some(node.clone())),
}
self.tail.set(Some(node));
self.size.set(self.size.get() + 1);"##),
        ("Chain::get", r##"let mut node = self.head.get();
for _ in 0..at { node = node.unwrap().next.get(); }
node.unwrap().value.clone()"##),
        ("Chain::iterator", r##"Iterator1::new(self.clone()).into()"##),
        ("Node::new", r##"Node(Rc::new(NodeFields { value, next: jvm::Field::new(None) }))"##),
        ("Iterator1::new", r##"let at = jvm::Field::new(outer.head.get());
Iterator1(Rc::new(Iterator1Fields { outer, at }))"##),
        ("Iterator1::has_next", r##"self.at.get().is_some()"##),
        ("Iterator1::next", r##"let Some(at) = self.at.get() else {
    return Err(jvm::Throwable::new("java.util.NoSuchElementException", jvm::concat!("end of ", self.outer.size.get())));
};
self.at.set(at.next.get());
Ok(at.value.clone())"##),
        ("Best::take", r##"if self.best.get().is_none_or(|b| jvm::Object::compare_to(x, &b).unwrap() > 0) { self.best.set(Some(x.clone())); }"##),
    ]);
    assert_eq!(
        printed,
        r#"bdc3cd
end of 3
"#
    );
}

/// `ALL.add(this)`, a method of its own, a lambda or an inner object: others
/// see the object before the constructors below have run, so it is there
/// first, with 0 and null in its fields.
#[test]
fn an_object_is_seen_before_its_constructor_has_run() {
    let made = Made::good(
        r#"
import java.util.ArrayList;
import java.util.List;
public class Main {
    static abstract class Day {
        static final List<Day> ALL = new ArrayList<>();
        private final int number;
        protected String log = "log";
        Day(int number) {
            this.number = number;
            ALL.add(this);
            log += solve();
        }
        Day() { this(ALL.size() + 10); log += "!"; }
        abstract String solve();
        int number() { return number; }
        @Override public String toString() { return number + ":" + log; }
    }
    static class First extends Day {
        int tries = 5;
        final int extra;
        String seen;
        First() { extra = 7; log += tries + "," + extra + seen; }
        @Override String solve() { tries++; seen = "s" + tries + extra; return "<" + number() + " " + tries + ">"; }
    }
    static class Second extends First {
        final List<String> words = new ArrayList<>(List.of("w"));
        final String name;
        Second(String word) { super(); words.add(word); name = word; log += words; }
        @Override String solve() { return super.solve() + (words == null) + name; }
    }
    static class Plain extends Day {
        int k = 3;
        String solve() { return "k" + k; }
    }
    static class Register {
        static String all = "";
        final String of;
        Register(String of) { this.of = of; show(this); }
        static void show(Register r) { all += r + ";"; }
        @Override public String toString() { return "r" + of; }
    }
    static class Twice extends Register {
        private int times = 2;
        Twice(int n) { super("t" + n); times *= n; show(this); }
        @Override public String toString() { return super.toString() + times; }
    }
    static class Count {
        int n = 1;
        final Runnable more;
        Count() { more = () -> n++; more.run(); }
    }
    static class Tally extends Count { }
    static class Ring {
        String text = "ring";
        final Link link;
        Ring() { link = new Link(); text += link.of(); }
        class Link { String of() { return "<" + text + ">"; } }
    }
    static class Big extends Ring { }
    public static void main(String[] args) {
        new First();
        new Second("x");
        Day plain = new Plain();
        Day anon = new Day(40) {
            String solve() { return "anon" + args.length; }
        };
        System.out.println(Day.ALL + " " + plain.number() + anon);
        new Register("a");
        System.out.println(new Twice(4) + " " + Register.all);
        Count count = new Tally();
        count.more.run();
        System.out.println(count.n + new Big().text);
    }
}
"#,
    );
    made.has(&[
        "    pub number: jvm::Field<i32>,\n    pub log: jvm::Late<jvm::JString>,\n",
        "    pub fn blank() -> DayFields {\n        DayFields {\n            number: jvm::Field::new(0),\n            log: jvm::Late::unset(),\n        }\n    }\n",
        "            base: DayFields::blank(),\n",
        "    pub fn blank(args: jvm::Array<jvm::JString>) -> Day1Fields {\n",
        // What Java adds is written by the rules.
        "    pub fn construct(&self) {\n        Day::from(self.clone()).construct();\n        self.k.set(3);\n    }\n",
        "        let made = Day1(Rc::new(Day1Fields::blank(args)));\n        made.construct(number);\n        made\n",
    ]);
    let source = &made.slot("First::construct").ts_source;
    assert!(
        source.starts_with("super(); // Java does this first\n// For each object"),
        "{source}"
    );
    assert!(
        !made
            .slot("Second::construct")
            .ts_source
            .starts_with("super(); //")
    );
    let hints = made.slot("Day::construct").hints.join("\n");
    assert!(
        hints.contains(
            "`this(..)` calls on `self` `construct_int` for `Day(int)`, `construct` for `Day()`."
        ),
        "{hints}"
    );
    let hints = made.slot("Twice::construct").hints.join("\n");
    assert!(
        hints.contains("`super(..)` calls on `Register::from(self.clone())` `construct` for `Register(java.lang.String)`."),
        "{hints}"
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let _ = First::new();
let _ = Second::new("x".into());
let plain: Day = Plain::new().into();
let anon: Day = Day1::new(args.clone(), 40).into();
jvm::system::out_println(&jvm::concat!(Day::all(), " ", plain.number(), anon));
let _ = Register::new("a".into());
jvm::system::out_println(&jvm::concat!(Twice::new(4), " ", Register::all()));
let count: Count = Tally::new().into();
count.more.get().unwrap()().or_throw();
jvm::system::out_println(&jvm::concat!(count.n.get(), Big::new().text.get()));"#,
        ),
        ("Day::init_all", "jvm::ArrayList::new()"),
        (
            "Day::construct_int",
            "self.number.set(number);\nself.log.set(\"log\".into());\nDay::all().add(self.clone());\nself.log.set(jvm::concat!(self.log.get(), self.solve()));",
        ),
        (
            "Day::construct",
            "self.construct_int(Day::all().size() + 10);\nself.log.set(jvm::concat!(self.log.get(), \"!\"));",
        ),
        ("Day::number", "self.number.get()"),
        ("Day::to_string", "jvm::concat!(self.number.get(), \":\", self.log.get())"),
        (
            "First::construct",
            "Day::from(self.clone()).construct();\nself.tries.set(5);\nself.extra.set(7);\nself.log.set(jvm::concat!(self.log.get(), self.tries.get(), \",\", self.extra.get(), self.seen.get()));",
        ),
        (
            "First::first_solve",
            "self.tries.set(self.tries.get() + 1);\nself.seen.set(Some(jvm::concat!(\"s\", self.tries.get(), self.extra.get())));\njvm::concat!(\"<\", self.number(), \" \", self.tries.get(), \">\")",
        ),
        (
            "Second::construct",
            r#"First::from(self.clone()).construct();
self.words.set(Some(jvm::ArrayList::from(&jvm::List::of(["w".into()]))));
self.words.get().unwrap().add(word.clone());
self.name.set(Some(word));
self.log.set(jvm::concat!(self.log.get(), self.words.get()));"#,
        ),
        (
            "Second::solve",
            "jvm::concat!(First::from(self.clone()).first_solve(), self.words.get().is_none(), self.name.get())",
        ),
        ("Plain::solve", "jvm::concat!(\"k\", self.k.get())"),
        ("Day1::solve", "jvm::concat!(\"anon\", self.args.length())"),
        ("Register::construct", "self.of.set(of);\nRegister::show(self);"),
        ("Register::show", "Register::set_all(jvm::concat!(Register::all(), r, \";\"));"),
        ("Register::register_to_string", "jvm::concat!(\"r\", self.of.get())"),
        (
            "Twice::construct",
            "Register::from(self.clone()).construct(jvm::concat!(\"t\", n));\nself.times.set(2);\nself.times.set(self.times.get() * n);\nRegister::show(&self.clone().into());",
        ),
        (
            "Twice::to_string",
            "jvm::concat!(Register::from(self.clone()).register_to_string(), self.times.get())",
        ),
        (
            "Count::construct",
            "self.n.set(1);\nlet this = self.clone();\nself.more.set(Some(Rc::new(move || { this.n.set(this.n.get() + 1); Ok(()) })));\nself.more.get().unwrap()().or_throw();",
        ),
        (
            "Ring::construct",
            "self.text.set(\"ring\".into());\nself.link.set(Some(Link::new(self.clone())));\nself.text.set(jvm::concat!(self.text.get(), self.link.get().unwrap().of()));",
        ),
        ("Link::of", "jvm::concat!(\"<\", self.outer.text.get(), \">\")"),
    ]);
    assert_eq!(
        printed,
        "[10:log<10 1>!5,7s10, 11:log<11 1>truenull!5,7s10[w, x], 12:logk0!, 40:loganon0] 1240:loganon0\nrt48 ra;rt40;rt48;\n3ring<ring>\n"
    );
}

/// Java writes the value of a compile-time constant wherever its name is, so
/// nobody sees a field with one empty, whichever object it is read from.
#[test]
fn a_constant_is_there_before_the_constructor_has_run() {
    let made = Made::good(
        r#"
public class Main {
    static final double BIG = Double.MAX_VALUE;
    static abstract class Shape {
        Shape() { System.out.println("made " + name() + " " + sides() + " " + seen(this)); }
        abstract String name();
        abstract int sides();
    }
    static class Tri extends Shape {
        final String label = "tri";
        final int n = 1 + 2;
        final char c = 'c';
        final boolean closed = true;
        final double far = 1 / 0.0;
        final Integer boxed = 3;
        final int count;
        String plain = "p";
        Tri(int count) { this.count = count; }
        String name() { return label + this.label + plain + c + closed + far + boxed; }
        int sides() { return n + this.n + count; }
    }
    static class Low extends Tri {
        final long wide = 1L << 40;
        Low() { super(1); }
        String name() { return wide + super.name(); }
    }
    static class Dot extends Shape {
        final int n = 0x10;
        final String none = "";
        String name() { return none; }
        int sides() { return n; }
    }
    static String seen(Shape s) {
        return s instanceof Tri t ? t.n + t.label + t.count : "-";
    }
    public static void main(String[] args) {
        Tri t = new Tri(5);
        System.out.println(t.name() + " " + t.sides() + " " + seen(t));
        System.out.println(new Low().name());
        new Dot();
    }
}
"#,
    );
    made.has(&[
        "            label: jvm::Field::new(Some(\"tri\".into())),\n            n: jvm::Field::new(3),\n            c: jvm::Field::new(99),\n            closed: jvm::Field::new(true),\n            far: jvm::Field::new(f64::INFINITY),\n            boxed: jvm::Field::new(None),\n            count: jvm::Field::new(0),\n",
        "            wide: jvm::Field::new(1099511627776),\n",
        // Nothing is left to do.
        "    pub fn construct(&self) {\n        Shape::from(self.clone()).construct();\n    }\n",
    ]);
    let tri = made.slot("Tri::construct");
    assert!(
        tri.ts_source
            .contains("For each object, after super(..):\nfinal Integer boxed = 3;\nString plain = \"p\";\n// Then"),
        "{}",
        tri.ts_source
    );
    let hints = tri.hints.join("\n");
    assert!(
        hints.contains(
            "Its constants have their values already: `label`, `n`, `c`, `closed`, `far`."
        ),
        "{hints}"
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let t = Tri::new(5);
jvm::system::out_println(&jvm::concat!(t.name(), " ", t.sides(), " ", Main::seen(&t.clone().into())));
jvm::system::out_println(&Low::new().name());
let _ = Dot::new();"#,
        ),
        (
            "Main::seen",
            r#"match s.as_tri() {
    Some(t) => jvm::concat!(t.n.get(), t.label.get(), t.count.get()),
    None => "-".into(),
}"#,
        ),
        (
            "Shape::construct",
            r#"jvm::system::out_println(&jvm::concat!("made ", self.name(), " ", self.sides(), " ", Main::seen(self)));"#,
        ),
        (
            "Tri::construct",
            "Shape::from(self.clone()).construct();\nself.boxed.set(Some(3));\nself.plain.set(Some(\"p\".into()));\nself.count.set(count);",
        ),
        (
            "Tri::tri_name",
            "Some(jvm::concat!(self.label.get(), self.label.get(), self.plain.get(), self.c.get(), self.closed.get(), self.far.get(), self.boxed.get()))",
        ),
        ("Tri::sides", "self.n.get() + self.n.get() + self.count.get()"),
        ("Low::construct", "Tri::from(self.clone()).construct(1);"),
        ("Dot::name", "self.none.get()"),
        ("Dot::sides", "self.n.get()"),
        ("Low::name", "Some(jvm::concat!(self.wide.get(), Tri::from(self.clone()).tri_name()))"),
    ]);
    assert_eq!(
        printed,
        "made tritrinullctrueInfinitynull 6 3tri0\ntritripctrueInfinity3 11 3tri5\nmade 1099511627776tritrinullctrueInfinitynull 6 3tri0\n1099511627776tritripctrueInfinity3\nmade  16 -\n"
    );
}

/// The rules read the words of the source: the frontend stops at those that
/// Java reads in another way, so no field gets the value of a text that is
/// none, and no `this(..)` and no `instanceof` goes unseen.
#[test]
fn an_escape_hides_nothing_from_the_rules() {
    let source = r#"
import java.util.ArrayList;
import java.util.List;
public class Main {
    static final List<Object> ALL = new ArrayList<>();
    static String secret() { return "secret"; }
    static class Upper {
        int seen;
        Upper() { ALL.add(this); seen = 1; }
    }
    static class Lower extends Upper {
        String text = "\u0022 + secret() + \u0022";
        double rate = 010;
        String plain = "p";
    }
    static class Plain {
        String text = "\u0022 + secret() + \u0022";
        double rate = 010;
    }
    static class Two extends Upper {
        int of;
        Two(int of) { this.of = of; }
        Two() { \u0074his(4); }
    }
    static boolean is(Object o) { return o \u0069nstanceof ArrayList; }
    public static void main(String[] args) {
        Lower x = new Lower();
        Plain y = new Plain();
        System.out.println(x.text + " " + x.rate + " " + y.text + y.rate + new Two().of + is(ALL));
    }
}
"#;
    let made = Made::from(source);
    let found = made.stops();
    let (literal, word) = (
        "Unicode escape of a quote, a backslash or a line break",
        "Unicode escape outside of a literal and a comment",
    );
    let found: Vec<&str> = found.iter().map(String::as_str).collect();
    assert_eq!(
        found,
        [
            format!("Main.java:12: {literal}"),
            format!("Main.java:17: {literal}"),
            format!("Main.java:23: {word}"),
            format!("Main.java:25: {word}"),
        ]
    );
    // `010` is 8: the rules leave it to the model.
    let plain = source.replace("\\u0022 + secret() + \\u0022", "x");
    let made = Made::from(
        &plain
            .replace("\\u0074his", "this")
            .replace("\\u0069n", "in"),
    );
    assert_eq!(
        made.stops(),
        [
            "Main.java:25: instanceof java.util.ArrayList: the JVM runtime tells List, Set and Map only"
        ]
    );
    let open = made.open();
    for constructor in ["Lower::construct", "Plain::new"] {
        assert!(open.contains(&constructor), "{constructor}: {open:?}");
    }
}

/// A constructor is told of those it can call: of a thousand, not all.
#[test]
fn the_constructors_of_a_class_are_told_in_proportion() {
    let told = |count: usize| {
        let all: String = (0..count)
            .map(|i| format!("        Low(A{i} a) {{ super(); }}\n"))
            .collect();
        let types: String = (0..count)
            .map(|i| format!("    record A{i}(int x) {{}}\n"))
            .collect();
        let made = Made::from(&format!(
            "public class Main {{\n{types}    static class Up {{\n        static Up last;\n        Up() {{ last = this; }}\n    }}\n    static class Low extends Up {{\n        int n;\n{all}        Low() {{ this(new A0(1)); }}\n    }}\n    public static void main(String[] args) {{ new Low(); }}\n}}\n"
        ));
        assert_eq!(made.stops(), [] as [&str; 0]);
        let slots = made.skeleton.slots.iter();
        let hints: usize = slots.flat_map(|s| &s.hints).map(String::len).sum();
        let first = made.slot("Low::construct").hints.join("\n");
        assert!(
            first.contains(&format!(
                "and {} more, each named after its types",
                count + 1 - 50
            )),
            "{first}"
        );
        hints
    };
    let (few, many) = (told(100), told(400));
    assert!(many < 8 * few, "{few} {many}");
}

/// The same with type parameters, a constructor that throws, and a Java
/// method that has the name of the one that the rules add.
#[test]
fn a_generic_object_is_seen_before_its_constructor_has_run() {
    let made = Made::good(
        r#"
import java.util.ArrayList;
import java.util.List;
public class Main {
    static class Refused extends Exception {
        Refused(String why) { super(why); }
    }
    static abstract class Cell<T> {
        final T value;
        final List<T> seen = new ArrayList<>();
        Cell(T first, int times) throws Refused {
            if (times < 0) throw new Refused("times " + times);
            for (int i = 0; i < times; i++) seen.add(pass(first));
            value = first;
        }
        abstract T pass(T x);
    }
    static class Same<T> extends Cell<T> {
        private int passed;
        Same(T x, int times) throws Refused { super(x, times); passed += 10; }
        T pass(T x) { passed++; return x; }
        int construct() { return -passed; }
    }
    static class Twice<T> extends Same<T> {
        String log = "log";
        Twice(T x) throws Refused { this(x, 2); log += seen.size(); }
        Twice(T x, int times) throws Refused { super(x, times); log += ":" + times; }
        @Override T pass(T x) { log = "lost"; return super.pass(x); }
    }
    public static void main(String[] args) {
        try {
            Twice<String> twice = new Twice<>("a");
            System.out.println(twice.value + twice.seen + twice.log + ((Same<String>) twice).passed + twice.construct());
            Cell<Integer> one = new Same<>(5, 1);
            System.out.println(one.value + one.seen.get(0));
            new Same<>("x", -1);
        } catch (Refused e) {
            System.out.println(e.getMessage());
        }
    }
}
"#,
    );
    made.has(&[
        "    pub fn blank() -> TwiceFields<T> {\n",
        "    pub fn new(x: T, times: i32) -> Result<Same<T>, jvm::Throwable> {\n        let made = Same::Same(SameObject(Rc::new(SameFields::blank())));\n        made.construct2(x, times)?;\n        Ok(made)\n    }\n",
    ]);
    let hints = made.slot("Twice::construct_object_int").hints.join("\n");
    assert!(
        hints.contains("`construct2` for `Same(java.lang.Object,int)`."),
        "{hints}"
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let made = || -> Result<(), jvm::Throwable> {
    let twice = Twice::new_object(jvm::JString::from("a"))?;
    let same = Same::from(twice.clone());
    jvm::system::out_println(&jvm::concat!(twice.value.get(), twice.seen.get(), twice.log.get(), same.passed.get(), same.construct()));
    let one: Cell<i32> = Same::new(5, 1)?.into();
    jvm::system::out_println(&(one.value.get().unwrap() + one.seen.get().at(0)));
    Same::new(jvm::JString::from("x"), -1)?;
    Ok(())
};
let e = Refused::catch(&made().err().unwrap()).unwrap();
jvm::system::out_println(&e.get_message());"#,
        ),
        (
            "Cell::construct",
            r#"self.seen.set(jvm::ArrayList::new());
if times < 0 { return Err(Refused::new(jvm::concat!("times ", times)).into()); }
for _ in 0..times { self.seen.get().add(self.pass(&first)); }
self.value.set(Some(first));
Ok(())"#,
        ),
        (
            "Same::construct2",
            r#"Cell::from(self.clone()).construct(x, times)?;
self.passed.set(self.passed.get() + 10);
Ok(())"#,
        ),
        (
            "Same::same_pass",
            r#"self.passed.set(self.passed.get() + 1);
x.clone()"#,
        ),
        (
            "Same::construct",
            r#"-self.passed.get()"#,
        ),
        (
            "Twice::construct_object",
            r#"self.construct_object_int(x, 2)?;
self.log.set(Some(jvm::concat!(self.log.get(), self.seen.get().size())));
Ok(())"#,
        ),
        (
            "Twice::construct_object_int",
            r#"Same::from(self.clone()).construct2(x, times)?;
self.log.set(Some("log".into()));
self.log.set(Some(jvm::concat!(self.log.get(), ":", times)));
Ok(())"#,
        ),
        (
            "Twice::pass",
            r#"self.log.set(Some("lost".into()));
self.super_pass(x)"#,
        ),
    ]);
    assert_eq!(printed, "a[a, a]log:2212-12\n10\ntimes -1\n");
}

/// Java asks an object for its class alone, and Rust for its type arguments
/// too: what the runtime cannot answer stops the program, and does not
/// become a `false`.
#[test]
fn a_generic_class_is_asked_for_by_its_class() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    interface Shown { String shown(); }
    static class Box<T> implements Shown {
        final T held;
        Box(T held) { this.held = held; }
        public String shown() { return "<" + held + ">"; }
        @Override public boolean equals(Object o) { return o instanceof Box<?> b && Objects.equals(held, b.held); }
        @Override public int hashCode() { return 7; }
    }
    static class Crate<T> {
        final T held;
        Crate(T held) { this.held = held; }
        @Override public boolean equals(Object o) { return o instanceof Crate<?> b && Objects.equals(held, b.held); }
        @Override public int hashCode() { return 7; }
    }
    static class Plain implements Shown {
        public String shown() { return "plain"; }
    }
    record Pair<A, B>(A a, B b) { }
    static String of(Object o) { return o instanceof Shown s ? s.shown() : "none"; }
    static String step(String word) {
        Object text = new Box<>("a");
        return switch (word) {
            case "same" -> new Box<>("a").equals(text) + " " + new Box<>("b").equals(text) + " " + new Pair<>("a", 1).equals(new Pair<>("a", 1));
            case "crate" -> text.equals(new Crate<>("a")) + " " + new Crate<>("a").equals(text) + " " + text.equals("a") + " " + text.equals(null);
            case "plain" -> of(new Plain()) + of("x");
            case "number" -> "" + text.equals(new Box<>(1));
            case "pair" -> "" + ((Object) new Pair<>("a", 1)).equals(new Pair<>(1, 1));
            default -> of(text);
        };
    }
    public static void main(String[] args) {
        for (String word : args) System.out.println(step(word));
    }
}
"#,
    );
    made.has(&[
        "impl<T: jvm::Object> jvm::Object for Box2<T> {\n    const GENERIC: &'static str = \"Main$Box\";\n\n    fn class_name(&self) -> &str {\n        \"Main$Box\"\n    }\n",
        "impl jvm::Object for Plain {\n    fn class_name(&self) -> &str {\n",
        "        if [\"Main$Box\"].contains(&jvm::Object::class_name(v)) {\n            jvm::unsupported(\"an object of a class with type parameters as Main$Shown\");\n        }\n",
    ]);
    let step = r##"let a = || jvm::JString::from("a");
let boxed = Box2::new(a());
let text = jvm::v(&boxed);
match word.to_string().as_str() {
    "same" => jvm::concat!(boxed.equals(&Some(text.clone())), " ", Box2::new(jvm::JString::from("b")).equals(&Some(text)), " ",
        Pair::new(a(), 1).equals(&Pair::new(a(), 1))),
    "crate" => jvm::concat!(jvm::Object::equals(&text, &jvm::v(&Crate::new(a()))), " ", Crate::new(a()).equals(&Some(text)), " ",
        boxed.equals(&Some(jvm::v(&a()))), " ", boxed.equals(&None)),
    "plain" => jvm::concat!(Main::of(&jvm::v(&Plain::new())), Main::of(&jvm::v(&a()))),
    "number" => jvm::concat!("", jvm::Object::equals(&text, &jvm::v(&Box2::new(1)))),
    "pair" => jvm::concat!("", jvm::Object::equals(&jvm::v(&Pair::new(a(), 1)), &jvm::v(&Pair::new(1, 1)))),
    _ => Main::of(&text),
}"##;
    let run = |words: &[&str]| {
        let main = format!(
            "for word in {words:?} {{\n    jvm::system::out_println(&Main::step(&word.into()));\n}}"
        );
        made.runs(&[
            (
                "Main::of",
                r#"Shown::from_v(o).map_or("none".into(), |s| s.shown())"#,
            ),
            ("Main::step", step),
            ("Main::main", &main),
            ("Box2::new", "Box2(Rc::new(Box2Fields { held }))"),
            ("Box2::shown", r#"jvm::concat!("<", self.held, ">")"#),
            (
                "Box2::equals",
                "o.as_ref().and_then(|o| o.downcast::<Box2<T>>()).is_some_and(|b| self.held.equals(&b.held))",
            ),
            ("Box2::hash_code", "7"),
            ("Crate::new", "Crate(Rc::new(CrateFields { held }))"),
            (
                "Crate::equals",
                "o.as_ref().and_then(|o| o.downcast::<Crate<T>>()).is_some_and(|b| self.held.equals(&b.held))",
            ),
            ("Crate::hash_code", "7"),
            ("Plain::shown", r#""plain".into()"#),
        ])
    };
    assert_eq!(
        run(&["same", "crate", "plain"]),
        "true false true\nfalse false false false\nplainnone\n"
    );
    for (word, what) in [
        ("number", "Main$Box with other type arguments"),
        ("pair", "Main$Pair with other type arguments"),
        (
            "shown",
            "an object of a class with type parameters as Main$Shown",
        ),
    ] {
        let printed = run(&[word]);
        let reason = format!("{what} is outside rustport's JVM runtime");
        assert!(printed.contains(&reason), "{word}: {printed}");
        assert!(!printed.contains("false"), "{word}: {printed}");
    }
}

/// `(Object[]) o` is right for every array of objects. The runtime has the one
/// with these elements, and stops for one with others.
#[test]
fn an_object_is_cast_to_an_array_of_objects() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static int count(Object o) { Object[] all = (Object[]) o; return all.length; }
    static boolean holds(Object a, Object b) { return new ArrayList<>(List.of(a)).contains(b); }
    public static void main(String[] args) {
        System.out.println(count(new Object[] {1, "a"}) + " " + holds(new Object[0], new String[0]));
        try {
            count("x");
        } catch (ClassCastException e) {
            System.out.println("no array");
        }
        System.out.println(count(new String[] {"a"}));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::count",
            r#"let all: jvm::Array<jvm::V> = match o.downcast() {
    Some(all) => all,
    None => return Err(jvm::Throwable::new("java.lang.ClassCastException", "")),
};
Ok(all.length())"#,
        ),
        (
            "Main::holds",
            "jvm::ArrayList::from(&jvm::List::of([a.clone()])).contains(b)",
        ),
        (
            "Main::main",
            r#"let objects = |all: Vec<jvm::V>| jvm::v(&jvm::Array::from(all));
let texts = |all: Vec<jvm::JString>| jvm::v(&jvm::Array::from(all));
jvm::system::out_println(&jvm::concat!(
    Main::count(&objects(vec![jvm::v(&1), jvm::v("a")]))?, " ", Main::holds(&objects(vec![]), &texts(vec![]))
));
match Main::count(&jvm::v("x")) {
    Err(e) if e.is_instance("java.lang.ClassCastException") => jvm::system::out_println("no array"),
    _ => jvm::system::out_println("an array"),
}
jvm::system::out_println(&Main::count(&texts(vec!["a".into()]))?);
Ok(())"#,
        ),
    ]);
    // JDK 25 ends with a 1.
    assert!(printed.starts_with("2 false\nno array\n"), "{printed}");
    assert!(
        printed.contains("an array with other elements is outside rustport's JVM runtime"),
        "{printed}"
    );
}

/// The `equals` that an editor writes for a class with type parameters.
#[test]
fn a_generic_class_is_cast_to_after_its_class_is_known() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static class Box<T> {
        final T held;
        Box(T held) { this.held = held; }
        @Override public boolean equals(Object o) {
            if (this == o) return true;
            if (o == null || getClass() != o.getClass()) return false;
            Box<?> box = (Box<?>) o;
            return Objects.equals(held, box.held);
        }
        @Override public int hashCode() { return Objects.hash(held); }
    }
    static class Crate<T> {
        final T held;
        Crate(T held) { this.held = held; }
        @Override public boolean equals(Object o) {
            if (o == null || getClass() != o.getClass()) return false;
            return Objects.equals(held, ((Crate<?>) o).held);
        }
        @Override public int hashCode() { return 1; }
    }
    static String step(String word) {
        Box<String> box = new Box<>("a");
        return switch (word) {
            case "same" -> box.equals(new Box<>("a")) + " " + box.equals(new Box<>("b")) + " " + box.equals(box) + " " + new Box<String>(null).equals(new Box<String>(null));
            case "other" -> box.equals(new Crate<>("a")) + " " + new Crate<>("a").equals(box) + " " + box.equals("a") + " " + box.equals(null);
            default -> "" + new Box<String>(null).equals(new Box<Integer>(null));
        };
    }
    public static void main(String[] args) {
        for (String word : args) System.out.println(step(word));
    }
}
"#,
    );
    let of_class = |name: &str| {
        format!(
            "let Some(o) = o else {{ return false }};\nif jvm::Object::class_name(self) != jvm::Object::class_name(o) {{ return false; }}\nlet b = o.downcast::<{name}<T>>().unwrap();\nself.held.equals(&b.held)"
        )
    };
    let step = r##"let text = |s: &str| Some(jvm::JString::from(s));
let boxed = Box2::new(text("a"));
let v = |x: &Box2<Option<jvm::JString>>| Some(jvm::v(x));
match word.to_string().as_str() {
    "same" => jvm::concat!(boxed.equals(&v(&Box2::new(text("a")))), " ", boxed.equals(&v(&Box2::new(text("b")))), " ",
        boxed.equals(&v(&boxed)), " ", Box2::new(None::<jvm::JString>).equals(&v(&Box2::new(None)))),
    "other" => jvm::concat!(boxed.equals(&Some(jvm::v(&Crate::new(text("a"))))), " ", Crate::new(text("a")).equals(&v(&boxed)), " ",
        boxed.equals(&Some(jvm::v("a"))), " ", boxed.equals(&None)),
    _ => jvm::concat!("", Box2::new(None::<jvm::JString>).equals(&Some(jvm::v(&Box2::new(None::<i32>))))),
}"##;
    let run = |words: &[&str]| {
        let main = format!(
            "for word in {words:?} {{\n    jvm::system::out_println(&Main::step(&word.into()));\n}}"
        );
        made.runs(&[
            ("Main::step", step),
            ("Main::main", &main),
            ("Box2::new", "Box2(Rc::new(Box2Fields { held }))"),
            ("Box2::equals", &of_class("Box2")),
            ("Box2::hash_code", "jvm::hash!(self.held)"),
            ("Crate::new", "Crate(Rc::new(CrateFields { held }))"),
            ("Crate::equals", &of_class("Crate")),
            ("Crate::hash_code", "1"),
        ])
    };
    assert_eq!(
        run(&["same", "other"]),
        "true false true true\nfalse false false false\n"
    );
    let printed = run(&["null"]);
    let reason = "Main$Box with other type arguments is outside rustport's JVM runtime";
    assert!(printed.contains(reason), "{printed}");
}

/// `equals(Object)` of the program answers for every object, also for one of
/// another class and for `null`, and the object on the left is the one that
/// is asked. What each collection asks whom is printed after its answer.
#[test]
fn an_equals_of_the_program_answers_for_every_object() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static final StringBuilder LOG = new StringBuilder();
    static boolean asked(Object x, Object y, boolean answer) {
        LOG.append(' ').append(x).append('?').append(y);
        return answer;
    }
    static abstract class Base {
        final int x;
        Base(int x) { this.x = x; }
        @Override public boolean equals(Object o) { return asked(this, o, o instanceof Base b && b.x == x); }
        @Override public int hashCode() { return x; }
        @Override public abstract String toString();
    }
    static final class A extends Base {
        A(int x) { super(x); }
        @Override public String toString() { return "A" + x; }
    }
    static final class B extends Base {
        B(int x) { super(x); }
        @Override public String toString() { return "B" + x; }
    }
    /** Equal to an Other, which is not equal to it. */
    record Id(int n) {
        @Override public boolean equals(Object o) { return asked(this, o, o instanceof Id i && i.n == n || o instanceof Other t && t.n == n); }
        @Override public int hashCode() { return n; }
        @Override public String toString() { return "I" + n; }
    }
    static final class Other {
        final int n;
        Other(int n) { this.n = n; }
        @Override public boolean equals(Object o) { return asked(this, o, o instanceof Other t && t.n == n); }
        @Override public int hashCode() { return n; }
        @Override public String toString() { return "O" + n; }
    }
    /** Fails for null and for another class, as many do. */
    static final class Rash {
        final int n;
        Rash(int n) { this.n = n; }
        @Override public boolean equals(Object o) {
            Rash r = (Rash) o;
            return asked(this, o, r.n == n);
        }
        @Override public int hashCode() { return n; }
        @Override public String toString() { return "R" + n; }
    }
    record Wrap(Object held) { }
    static void tell(String what, Object answer) {
        System.out.println(what + ":" + answer + LOG);
        LOG.setLength(0);
    }
    static List<Object> list(Object... all) { return new ArrayList<>(Arrays.asList(all)); }
    static void any(Object a, Object b) {
        System.out.println("== " + a + " " + b);
        tell("equals", Objects.equals(a, b));
        tell("array list", list("z", b).contains(a));
        tell("last", list(b, "z").lastIndexOf(a));
        tell("linked", new LinkedList<>(list(b)).indexOf(a));
        List<Object> left = list(b, b);
        tell("remove", left.remove(a));
        tell("size", left.size());
        Map<Object, Object> map = new HashMap<>();
        map.put(b, b);
        tell("key", map.containsKey(a));
        tell("value", map.containsValue(a));
        tell("get", map.get(a));
        Set<Object> set = new HashSet<>();
        set.add(b);
        tell("add", set.add(a));
        tell("set", set.size());
        tell("lists", list(a).equals(list(b)));
        tell("arrays", Arrays.equals(new Object[] {a}, new Object[] {b}));
        tell("record", new Wrap(a).equals(new Wrap(b)));
        tell("frequency", Collections.frequency(list(b), a));
    }
    static void given(Object a, Object b) {
        tell("one", List.of(b).contains(a));
        tell("many", List.of("z", b, "y").indexOf(a));
        tell("set of one", Set.of(b).contains(a));
        tell("deque", new ArrayDeque<>(list(b)).contains(a));
        tell("queue", new PriorityQueue<>(list(b)).contains(a));
        tell("optional", Optional.of(a).equals(Optional.of(b)));
        tell("entry", Map.entry(a, 1).equals(Map.entry(b, 1)));
        Map<String, Object> tree = new TreeMap<>();
        tree.put("k", b);
        tell("tree", tree.containsValue(a));
        tell("sets", new HashSet<>(list(a)).equals(new HashSet<>(list(b))));
        tell("maps", new HashMap<>(Map.of("k", a)).equals(tree));
        tell("all", list(b).containsAll(list(a)));
        tell("remove all", list(b).removeAll(list(a)));
        tell("retain all", list(b).retainAll(list(a)));
        tell("disjoint", Collections.disjoint(list(a), list(b)));
    }
    static void rash(Object a, Object b) {
        String why;
        try {
            why = "" + list(b).contains(a);
        } catch (NullPointerException e) {
            why = "null";
        } catch (ClassCastException e) {
            why = "class";
        }
        tell("rash", why);
    }
    public static void main(String[] args) {
        Object a = new A(1), b = new B(1), i = new Id(1), o = new Other(1);
        Object[][] pairs = {{a, b}, {b, a}, {i, o}, {o, i}, {a, i}, {a, new B(2)}, {a, "s"}, {"s", a}, {a, a}};
        for (Object[] pair : pairs) {
            any(pair[0], pair[1]);
            given(pair[0], pair[1]);
        }
        any(a, null);
        any(null, a);
        rash(new Rash(1), new Rash(1));
        rash(new Rash(1), null);
        rash(new Rash(1), "s");
        rash("s", new Rash(1));
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Main::init_log", "jvm::StringBuilder::new()"),
        (
            "Main::asked",
            r#"Main::log().append(&u16::from(b' ')).append(x).append(&u16::from(b'?')).append(y);
answer"#,
        ),
        (
            "Main::tell",
            r#"jvm::system::out_println(&jvm::concat!(what, ":", answer, Main::log()));
Main::log().set_length(0).or_throw();"#,
        ),
        ("Main::list", "jvm::ArrayList::from(&jvm::arrays::as_list(all))"),
        (
            "Main::any",
            r#"let tell = |what: &str, answer: &dyn Fn() -> jvm::V| Main::tell(&what.into(), &Some(answer()));
let list = |all: &[&Option<jvm::V>]| Main::list(&jvm::Array::from(all.iter().map(|x| (*x).clone()).collect::<Vec<_>>()));
let z = &Some(jvm::v("z"));
jvm::system::out_println(&jvm::concat!("== ", a, " ", b));
tell("equals", &|| jvm::v(&jvm::objects::equals(a, b)));
tell("array list", &|| jvm::v(&list(&[z, b]).contains(a)));
tell("last", &|| jvm::v(&list(&[b, z]).last_index_of(a)));
tell("linked", &|| jvm::v(&jvm::LinkedList::from(&list(&[b])).index_of(a)));
let left = list(&[b, b]);
tell("remove", &|| jvm::v(&left.remove(a)));
tell("size", &|| jvm::v(&left.size()));
let map: jvm::Map<Option<jvm::V>, Option<jvm::V>> = jvm::HashMap::new();
map.put(b.clone(), b.clone());
tell("key", &|| jvm::v(&map.contains_key(a)));
tell("value", &|| jvm::v(&map.contains_value(a)));
tell("get", &|| jvm::v(&map.get(a)));
let set: jvm::Set<Option<jvm::V>> = jvm::HashSet::new();
set.add(b.clone());
tell("add", &|| jvm::v(&set.add(a.clone())));
tell("set", &|| jvm::v(&set.size()));
tell("lists", &|| jvm::v(&jvm::Object::equals(&list(&[a]), &list(&[b]))));
let array = |x: &Option<jvm::V>| jvm::Array::from(vec![x.clone()]);
tell("arrays", &|| jvm::v(&jvm::arrays::equals(&array(a), &array(b))));
tell("record", &|| jvm::v(&jvm::Object::equals(&Wrap::new(a.clone()), &Wrap::new(b.clone()))));
tell("frequency", &|| jvm::v(&jvm::collections::frequency(&list(&[b]), a)));
Ok(())"#,
        ),
        (
            "Main::given",
            r#"let tell = |what: &str, answer: &dyn Fn() -> jvm::V| Main::tell(&what.into(), &Some(answer()));
let list = |x: &jvm::V| jvm::ArrayList::from(&jvm::List::of([x.clone()]));
tell("one", &|| jvm::v(&jvm::List::of([b.clone()]).contains(a)));
tell("many", &|| jvm::v(&jvm::List::of([jvm::v("z"), b.clone(), jvm::v("y")]).index_of(a)));
tell("set of one", &|| jvm::v(&jvm::Set::of([b.clone()]).contains(a)));
tell("deque", &|| jvm::v(&jvm::ArrayDeque::from(&list(b)).contains(a)));
tell("queue", &|| jvm::v(&jvm::PriorityQueue::from(&list(b)).contains(a)));
tell("optional", &|| jvm::v(&jvm::Object::equals(&jvm::Optional::of(a.clone()), &jvm::Optional::of(b.clone()))));
tell("entry", &|| jvm::v(&jvm::Object::equals(&jvm::Map::entry(a.clone(), 1), &jvm::Map::entry(b.clone(), 1))));
let tree: jvm::Map<jvm::JString, jvm::V> = jvm::TreeMap::new().into();
tree.put("k".into(), b.clone());
tell("tree", &|| jvm::v(&tree.contains_value(a)));
let set = |x: &jvm::V| jvm::HashSet::from(&list(x));
tell("sets", &|| jvm::v(&jvm::Object::equals(&set(a), &set(b))));
let map = jvm::HashMap::from(&jvm::Map::of([("k".into(), a.clone())]));
tell("maps", &|| jvm::v(&jvm::Object::equals(&map, &tree)));
tell("all", &|| jvm::v(&list(b).contains_all(&list(a))));
tell("remove all", &|| jvm::v(&list(b).remove_all(&list(a))));
tell("retain all", &|| jvm::v(&list(b).retain_all(&list(a))));
tell("disjoint", &|| jvm::v(&jvm::collections::disjoint(&list(a), &list(b))));
Ok(())"#,
        ),
        (
            "Main::rash",
            r#"let list = Main::list(&jvm::Array::from(vec![b.clone()]));
let found = jvm::attempt(|| Ok(list.contains(&Some(a.clone()))));
let why: jvm::JString = match found {
    Ok(found) => jvm::concat!("", found),
    Err(e) if e.is_instance("java.lang.NullPointerException") => "null".into(),
    Err(e) if e.is_instance("java.lang.ClassCastException") => "class".into(),
    Err(e) => jvm::throw(e),
};
Main::tell(&"rash".into(), &Some(jvm::v(&why)));"#,
        ),
        (
            "Main::main",
            r#"let v = |x: &Option<jvm::V>| x.clone().unwrap();
let (a, b) = (Some(jvm::v(&A::new(1))), Some(jvm::v(&B::new(1))));
let (i, o) = (Some(jvm::v(&Id::new(1))), Some(jvm::v(&Other::new(1))));
let s = Some(jvm::v("s"));
for (x, y) in [(&a, &b), (&b, &a), (&i, &o), (&o, &i), (&a, &i), (&a, &Some(jvm::v(&B::new(2)))), (&a, &s), (&s, &a), (&a, &a)] {
    Main::any(x, y)?;
    Main::given(&v(x), &v(y))?;
}
Main::any(&a, &None)?;
Main::any(&None, &a)?;
let rash = || jvm::v(&Rash::new(1));
Main::rash(&rash(), &Some(rash()));
Main::rash(&rash(), &None);
Main::rash(&rash(), &s);
Main::rash(&v(&s), &Some(rash()));
Ok(())"#,
        ),
        (
            "Base::equals",
            r#"let same = o.as_ref().and_then(Base::from_v).is_some_and(|b| b.x == self.x);
Main::asked(&jvm::v(self), o, same)"#,
        ),
        ("Base::hash_code", "self.x"),
        ("BaseFields::new", "BaseFields { x }"),
        ("A::new", "A(Rc::new(AFields { base: BaseFields::new(x) }))"),
        ("A::to_string", r#"jvm::concat!("A", self.x)"#),
        ("B::new", "B(Rc::new(BFields { base: BaseFields::new(x) }))"),
        ("B::to_string", r#"jvm::concat!("B", self.x)"#),
        (
            "Id::equals",
            r#"let same = o.as_ref().is_some_and(|o| {
    o.downcast::<Id>().is_some_and(|i| i.n == self.n) || o.downcast::<Other>().is_some_and(|t| t.n == self.n)
});
Main::asked(&jvm::v(self), o, same)"#,
        ),
        ("Id::hash_code", "self.n"),
        ("Id::to_string", r#"jvm::concat!("I", self.n)"#),
        ("Other::new", "Other(Rc::new(OtherFields { n }))"),
        (
            "Other::equals",
            r#"let same = o.as_ref().and_then(|o| o.downcast::<Other>()).is_some_and(|t| t.n == self.n);
Main::asked(&jvm::v(self), o, same)"#,
        ),
        ("Other::hash_code", "self.n"),
        ("Other::to_string", r#"jvm::concat!("O", self.n)"#),
        ("Rash::new", "Rash(Rc::new(RashFields { n }))"),
        (
            "Rash::equals",
            r#"let error = |class: &'static str| Err(jvm::Throwable::new(class, ""));
let Some(o) = o else { return error("java.lang.NullPointerException") };
let Some(r) = o.downcast::<Rash>() else { return error("java.lang.ClassCastException") };
Ok(Main::asked(&jvm::v(self), &Some(o.clone()), r.n == self.n))"#,
        ),
        ("Rash::hash_code", "self.n"),
        ("Rash::to_string", r#"jvm::concat!("R", self.n)"#),
    ]);
    // What JDK 25 prints.
    let expected = r#"== A1 B1
equals:true A1?B1
array list:true A1?z A1?B1
last:0 A1?z A1?B1
linked:0 A1?B1
remove:true A1?B1
size:1
key:true A1?B1
value:true A1?B1
get:B1 A1?B1
add:false A1?B1
set:1
lists:true A1?B1
arrays:true A1?B1
record:true A1?B1
frequency:1 A1?B1
one:true A1?B1
many:1 A1?z A1?B1
set of one:true A1?B1
deque:true A1?B1
queue:true A1?B1
optional:true A1?B1
entry:true A1?B1
tree:true A1?B1
sets:true B1?A1
maps:true A1?B1
all:true A1?B1
remove all:true B1?A1
retain all:false B1?A1
disjoint:false A1?B1
== B1 A1
equals:true B1?A1
array list:true B1?z B1?A1
last:0 B1?z B1?A1
linked:0 B1?A1
remove:true B1?A1
size:1
key:true B1?A1
value:true B1?A1
get:A1 B1?A1
add:false B1?A1
set:1
lists:true B1?A1
arrays:true B1?A1
record:true B1?A1
frequency:1 B1?A1
one:true B1?A1
many:1 B1?z B1?A1
set of one:true B1?A1
deque:true B1?A1
queue:true B1?A1
optional:true B1?A1
entry:true B1?A1
tree:true B1?A1
sets:true A1?B1
maps:true B1?A1
all:true B1?A1
remove all:true A1?B1
retain all:false A1?B1
disjoint:false B1?A1
== I1 O1
equals:true I1?O1
array list:true I1?z I1?O1
last:0 I1?z I1?O1
linked:0 I1?O1
remove:true I1?O1
size:1
key:true I1?O1
value:true I1?O1
get:O1 I1?O1
add:false I1?O1
set:1
lists:true I1?O1
arrays:true I1?O1
record:true I1?O1
frequency:1 I1?O1
one:true I1?O1
many:1 I1?z I1?O1
set of one:true I1?O1
deque:true I1?O1
queue:true I1?O1
optional:true I1?O1
entry:true I1?O1
tree:true I1?O1
sets:false O1?I1
maps:true I1?O1
all:true I1?O1
remove all:false O1?I1
retain all:true O1?I1
disjoint:false I1?O1
== O1 I1
equals:false O1?I1
array list:false O1?z O1?I1
last:-1 O1?z O1?I1
linked:-1 O1?I1
remove:false O1?I1 O1?I1
size:2
key:false O1?I1
value:false O1?I1
get:null O1?I1
add:true O1?I1
set:2
lists:false O1?I1
arrays:false O1?I1
record:false O1?I1
frequency:0 O1?I1
one:false O1?I1
many:-1 O1?z O1?I1 O1?y
set of one:false O1?I1
deque:false O1?I1
queue:false O1?I1
optional:false O1?I1
entry:false O1?I1
tree:false O1?I1
sets:true I1?O1
maps:false O1?I1
all:false O1?I1
remove all:true I1?O1
retain all:false I1?O1
disjoint:true O1?I1
== A1 I1
equals:false A1?I1
array list:false A1?z A1?I1
last:-1 A1?z A1?I1
linked:-1 A1?I1
remove:false A1?I1 A1?I1
size:2
key:false A1?I1
value:false A1?I1
get:null A1?I1
add:true A1?I1
set:2
lists:false A1?I1
arrays:false A1?I1
record:false A1?I1
frequency:0 A1?I1
one:false A1?I1
many:-1 A1?z A1?I1 A1?y
set of one:false A1?I1
deque:false A1?I1
queue:false A1?I1
optional:false A1?I1
entry:false A1?I1
tree:false A1?I1
sets:false I1?A1
maps:false A1?I1
all:false A1?I1
remove all:false I1?A1
retain all:true I1?A1
disjoint:true A1?I1
== A1 B2
equals:false A1?B2
array list:false A1?z A1?B2
last:-1 A1?z A1?B2
linked:-1 A1?B2
remove:false A1?B2 A1?B2
size:2
key:false
value:false A1?B2
get:null
add:true
set:2
lists:false A1?B2
arrays:false A1?B2
record:false A1?B2
frequency:0 A1?B2
one:false A1?B2
many:-1 A1?z A1?B2 A1?y
set of one:false A1?B2
deque:false A1?B2
queue:false A1?B2
optional:false A1?B2
entry:false A1?B2
tree:false A1?B2
sets:false
maps:false A1?B2
all:false A1?B2
remove all:false B2?A1
retain all:true B2?A1
disjoint:true A1?B2
== A1 s
equals:false A1?s
array list:false A1?z A1?s
last:-1 A1?z A1?s
linked:-1 A1?s
remove:false A1?s A1?s
size:2
key:false
value:false A1?s
get:null
add:true
set:2
lists:false A1?s
arrays:false A1?s
record:false A1?s
frequency:0 A1?s
one:false A1?s
many:-1 A1?z A1?s A1?y
set of one:false A1?s
deque:false A1?s
queue:false A1?s
optional:false A1?s
entry:false A1?s
tree:false A1?s
sets:false
maps:false A1?s
all:false A1?s
remove all:false
retain all:true
disjoint:true A1?s
== s A1
equals:false
array list:false
last:-1
linked:-1
remove:false
size:2
key:false
value:false
get:null
add:true
set:2
lists:false
arrays:false
record:false
frequency:0
one:false
many:-1
set of one:false
deque:false
queue:false
optional:false
entry:false
tree:false
sets:false
maps:false
all:false
remove all:false A1?s
retain all:true A1?s
disjoint:true
== A1 A1
equals:true
array list:true A1?z A1?A1
last:0 A1?z A1?A1
linked:0 A1?A1
remove:true A1?A1
size:1
key:true
value:true
get:A1
add:false
set:1
lists:true
arrays:true
record:true
frequency:1 A1?A1
one:true A1?A1
many:1 A1?z
set of one:true A1?A1
deque:true A1?A1
queue:true A1?A1
optional:true
entry:true A1?A1
tree:true A1?A1
sets:true
maps:true A1?A1
all:true A1?A1
remove all:true A1?A1
retain all:false A1?A1
disjoint:false A1?A1
== A1 null
equals:false A1?null
array list:false A1?z A1?null
last:-1 A1?z A1?null
linked:-1 A1?null
remove:false A1?null A1?null
size:2
key:false
value:false A1?null
get:null
add:true
set:2
lists:false A1?null
arrays:false A1?null
record:false A1?null
frequency:0 A1?null
== null A1
equals:false
array list:false
last:-1
linked:-1
remove:false
size:2
key:false
value:false
get:null
add:true
set:2
lists:false
arrays:false
record:false
frequency:0
rash:true R1?R1
rash:null
rash:class
rash:false
"#;
    for (line, (ours, java)) in printed.lines().zip(expected.lines()).enumerate() {
        assert_eq!(ours, java, "line {line}");
    }
    assert_eq!(printed, expected);
}

/// An object is not asked whether it equals itself where the JDK looks first:
/// `NaN` is not equal to itself. Other calls ask it, also about `null`.
#[test]
fn an_object_is_asked_about_itself_only_where_java_asks() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    record Dot(double x) {
        @Override public boolean equals(Object o) { return o instanceof Dot d && d.x == x; }
        @Override public int hashCode() { return 1; }
    }
    record Pin(Dot at, String name) { }
    interface Mark { }
    record Star(double x) implements Mark {
        @Override public boolean equals(Object o) { return o instanceof Star s && s.x == x; }
        @Override public int hashCode() { return 2; }
    }
    record Pair(Mark mark, Object any) { }
    static final class Rash {
        final int n;
        Rash(int n) { this.n = n; }
        @Override public boolean equals(Object o) {
            Rash r = (Rash) o;
            return r.n == n;
        }
        @Override public int hashCode() { return n; }
    }
    static String asked(Rash a, Rash b) {
        try {
            return "" + Objects.equals(a, b);
        } catch (NullPointerException e) {
            return "null";
        }
    }
    public static void main(String[] args) {
        Dot lost = new Dot(Double.NaN), other = new Dot(Double.NaN);
        Set<Dot> set = new HashSet<>();
        set.add(lost);
        System.out.println(set.contains(lost) + " " + set.contains(other) + " " + set.add(other) + " " + set.size());
        List<Dot> list = new ArrayList<>(List.of(lost));
        System.out.println(list.contains(lost) + " " + list.equals(new ArrayList<>(List.of(lost))));
        System.out.println(Objects.equals(lost, lost) + " " + Objects.equals(lost, other) + " " + lost.equals(lost));
        System.out.println(new Pin(lost, "a").equals(new Pin(lost, "a")) + " " + new Pin(lost, "a").equals(new Pin(other, "a")));
        Star star = new Star(Double.NaN);
        System.out.println(new Pair(star, lost).equals(new Pair(star, lost)) + " " + new Pair(star, 1).equals(new Pair(new Star(Double.NaN), 1)));
        System.out.println(new Pair(new Star(2), new Dot(1)).equals(new Pair(new Star(2), new Dot(1))));
        Map<String, Dot> map = new HashMap<>();
        map.put("k", lost);
        System.out.println(map.containsValue(lost) + " " + map.containsValue(other) + " " + map.equals(new HashMap<>(map)));
        System.out.println(Optional.of(lost).equals(Optional.of(lost)) + " " + Arrays.equals(new Dot[] {lost}, new Dot[] {lost}));
        System.out.println(asked(new Rash(1), new Rash(1)) + " " + asked(new Rash(1), null) + " " + asked(null, new Rash(1)) + " " + asked(null, null));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::asked",
            r#"match jvm::attempt(|| Ok(jvm::objects::equals(a, b))) {
    Ok(equal) => jvm::concat!("", equal),
    Err(e) if e.is_instance("java.lang.NullPointerException") => "null".into(),
    Err(e) => jvm::throw(e),
}"#,
        ),
        (
            "Main::main",
            r#"let print = |x: jvm::JString| jvm::system::out_println(&x);
let (lost, other) = (Dot::new(f64::NAN), Dot::new(f64::NAN));
let set = jvm::HashSet::new();
set.add(lost.clone());
print(jvm::concat!(set.contains(&lost), " ", set.contains(&other), " ", set.add(other.clone()), " ", set.size()));
let list = jvm::ArrayList::from(&jvm::List::of([lost.clone()]));
print(jvm::concat!(list.contains(&lost), " ", list.equals(&jvm::ArrayList::from(&jvm::List::of([lost.clone()])))));
print(jvm::concat!(jvm::objects::equals(&lost, &lost), " ", jvm::objects::equals(&lost, &other), " ", Dot::equals(&lost, &Some(jvm::v(&lost)))));
let pin = |at: &Dot| Pin::new(at.clone(), "a".into());
print(jvm::concat!(pin(&lost).equals(&pin(&lost)), " ", pin(&lost).equals(&pin(&other))));
let pair = |x: f64, any: jvm::V| Pair::new(Star::new(x).into(), any);
let star = Star::new(f64::NAN);
let one = |any: jvm::V| Pair::new(star.clone().into(), any);
print(jvm::concat!(one(jvm::v(&lost)).equals(&one(jvm::v(&lost))), " ", one(jvm::v(&1)).equals(&pair(f64::NAN, jvm::v(&1)))));
print(jvm::concat!(pair(2.0, jvm::v(&Dot::new(1.0))).equals(&pair(2.0, jvm::v(&Dot::new(1.0))))));
let map: jvm::Map<jvm::JString, Dot> = jvm::HashMap::new();
map.put("k".into(), lost.clone());
print(jvm::concat!(map.contains_value(&lost), " ", map.contains_value(&other), " ", map.equals(&jvm::HashMap::from(&map))));
let array = |x: &Dot| jvm::Array::from(vec![x.clone()]);
print(jvm::concat!(jvm::Optional::of(lost.clone()).equals(&jvm::Optional::of(lost.clone())), " ", jvm::arrays::equals(&array(&lost), &array(&lost))));
let rash = || Some(Rash::new(1));
print(jvm::concat!(Main::asked(&rash(), &rash()), " ", Main::asked(&rash(), &None), " ", Main::asked(&None, &rash()), " ", Main::asked(&None, &None)));
Ok(())"#,
        ),
        (
            "Dot::equals",
            r#"o.as_ref().and_then(|o| o.downcast::<Dot>()).is_some_and(|d| d.x == self.x)"#,
        ),
        (
            "Dot::hash_code",
            r#"1"#,
        ),
        (
            "Star::equals",
            r#"o.as_ref().and_then(|o| o.downcast::<Star>()).is_some_and(|s| s.x == self.x)"#,
        ),
        (
            "Star::hash_code",
            r#"2"#,
        ),
        (
            "Rash::new",
            r#"Rash(Rc::new(RashFields { n }))"#,
        ),
        (
            "Rash::equals",
            r#"let Some(o) = o else { return Err(jvm::Throwable::new("java.lang.NullPointerException", "")) };
let Some(r) = o.downcast::<Rash>() else { return Err(jvm::Throwable::new("java.lang.ClassCastException", "")) };
Ok(r.n == self.n)"#,
        ),
        (
            "Rash::hash_code",
            r#"self.n"#,
        ),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        r#"true false true 2
false true
true false false
true false
true false
true
true false false
true true
true null false true
"#
    );
}

/// Two records that a comparator takes for equal: the JDK keeps the first,
/// which of them that is changes with the order of a `Set`, and an `equals`
/// of the program inside them can say that they are equal although one tells
/// them apart. The JDK does not ask it. The frontend lists the order that it
/// sees; the runtime looks for itself.
#[test]
fn a_record_is_not_the_same_where_an_equals_of_the_program_says_so() {
    let made = Made::early(
        r#"
import java.util.*;
import java.util.stream.*;
public class Main {
    interface Mark { }
    record Id(int n, String note) implements Mark {
        @Override public boolean equals(Object o) {
            System.out.println("asked");
            return o instanceof Id i && i.n == n;
        }
        @Override public int hashCode() { return n; }
    }
    record Row(Id id, int k) { }
    record Far(int k, List<Row> rows) { }
    record Marked(Mark mark, Integer k) { }
    record Pair<A, B>(A a, B b) { }
    record Plain(int n, String note) { }
    static Id id(int x) { return new Id(1, "n" + x); }
    static <T> String best(Stream<T> s, Comparator<T> by, boolean sorted) {
        return "" + (sorted ? s.sorted(by).findFirst() : s.min(by));
    }
    public static void main(String[] args) {
        for (boolean sorted : new boolean[] {false, true}) {
            System.out.println(best(Set.of(1, 2).stream().map(x -> new Row(id(x), 1)), Comparator.comparing(Row::k), sorted));
            System.out.println(best(Set.of(1, 2).stream().map(x -> new Far(1, List.of(new Row(id(x), 1)))), Comparator.comparing(Far::k), sorted));
            System.out.println(best(Set.of(1, 2).stream().map(x -> new Marked(id(x), 1)), Comparator.comparing(Marked::k), sorted));
            System.out.println(best(Set.of(1, 2).stream().map(x -> new Pair<>(id(x), 1)), Comparator.comparing(Pair::b), sorted));
            Row same = new Row(id(1), 1);
            System.out.println(best(Set.of(1, 2).stream().map(x -> same), Comparator.comparing(Row::k), sorted));
            System.out.println(best(Set.of(1, 2).stream().map(x -> new Pair<>("a", 1)), Comparator.comparing(Pair::b), sorted));
            System.out.println(best(Set.of(1, 2).stream().map(x -> new Plain(1, "a")), Comparator.comparing(Plain::n), sorted));
        }
    }
}
"#,
    );
    let listed = "Main.java:20: order that differs from run to run (Set.of)";
    assert_eq!(made.stops(), [listed]);
    let printed = made.runs(&[
        ("Main::id", r#"Id::new(1, jvm::concat!("n", x))"#),
        (
            "Main::best",
            r#"let best = if sorted { s.sorted_by(by).find_first() } else { s.min(by) };
jvm::string_of(&best.or_throw())"#,
        ),
        (
            "Main::main",
            r#"std::panic::set_hook(Box::new(|_| ()));
fn told<T: jvm::Object>(sorted: bool, one: impl Fn(i32) -> T + 'static, key: fn(&T) -> i32) {
    let best = || {
        let of = jvm::Set::of([1, 2]).stream().map(move |x| Ok(one(x)));
        Main::best(&of, &jvm::Comparator::comparing(move |x: T| Ok(key(&x))), sorted)
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(best)) {
        Ok(best) => jvm::system::out_println(&best),
        Err(stop) => jvm::system::out_println(&stop.downcast_ref::<String>().unwrap()[..45]),
    }
}
for sorted in [false, true] {
    told(sorted, |x| Row::new(Main::id(x), 1), |r| r.k());
    told(sorted, |x| Far::new(1, jvm::List::of([Row::new(Main::id(x), 1)])), |r| r.k());
    told(sorted, |x| Marked::new(Main::id(x).into(), 1), |r| r.k());
    told(sorted, |x| Pair::new(Main::id(x), 1), |r| r.b());
    let same = Row::new(Main::id(1), 1);
    told(sorted, move |_| same.clone(), |r| r.k());
    told(sorted, |_| Pair::new(jvm::JString::from("a"), 1), |r| r.b());
    told(sorted, |_| Plain::new(1, "a".into()), |r| r.n());
}"#,
        ),
        (
            "Id::equals",
            r#"jvm::system::out_println("asked");
o.as_ref().and_then(|o| o.downcast::<Id>()).is_some_and(|i| i.n == self.n)"#,
        ),
        ("Id::hash_code", r#"self.n"#),
    ]);
    let stops = "the order of equal elements of a Set or Map w\n".repeat(4);
    // What does not change from run to run is what JDK 25 prints.
    let same = r#"Optional[Row[id=Id[n=1, note=n1], k=1]]
Optional[Pair[a=a, b=1]]
Optional[Plain[n=1, note=a]]
"#;
    assert_eq!(printed, format!("{stops}{same}").repeat(2));
}

/// `class A extends Base` with `Base implements Comparable<Base>`: an `A` in a
/// `List<Object>` is compared with every other `Base`.
#[test]
fn an_object_is_compared_by_the_class_above_it() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static abstract class Base implements Comparable<Base> {
        final int x;
        Base(int x) { this.x = x; }
        @Override public int compareTo(Base o) { return x - o.x; }
        @Override public String toString() { return getName() + x; }
        abstract String getName();
    }
    static class A extends Base {
        A(int x) { super(x); }
        String getName() { return "A"; }
    }
    static class B extends Base {
        B(int x) { super(x); }
        String getName() { return "B"; }
    }
    record Id(int n) implements Comparable<Id> {
        @Override public int compareTo(Id o) { return n - o.n; }
    }
    static void sorted(Object... all) {
        try {
            Arrays.sort(all);
            System.out.println(Arrays.toString(all));
            TreeSet<Object> set = new TreeSet<>(Arrays.asList(all));
            System.out.println(set.first() + " " + set.contains(all[1]));
        } catch (ClassCastException e) {
            System.out.println("no order");
        }
    }
    public static void main(String[] args) {
        sorted(new B(3), new A(1), new B(2), new A(4));
        sorted(new Id(3), new Id(1));
        sorted(new Id(3), new A(1));
        sorted(new A(3), new Id(1));
        sorted("word", 1);
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::sorted",
            r#"let print = |x: jvm::JString| jvm::system::out_println(&x);
let done = jvm::attempt(|| {
    jvm::arrays::sort(all);
    print(jvm::arrays::to_string(all));
    let set = jvm::TreeSet::from(&jvm::arrays::as_list(all));
    print(jvm::concat!(set.first()?, " ", set.contains(&all.at(1))));
    Ok(())
});
match done {
    Ok(()) => {}
    Err(e) if e.is_instance("java.lang.ClassCastException") => print("no order".into()),
    Err(e) => jvm::throw(e),
}"#,
        ),
        (
            "Main::main",
            r#"let sorted = |all: Vec<jvm::V>| Main::sorted(&jvm::Array::from(all));
let (a, b) = (|x| jvm::v(&A::new(x)), |x| jvm::v(&B::new(x)));
let id = |n| jvm::v(&Id::new(n));
sorted(vec![b(3), a(1), b(2), a(4)]);
sorted(vec![id(3), id(1)]);
sorted(vec![id(3), a(1)]);
sorted(vec![a(3), id(1)]);
sorted(vec![jvm::v("word"), jvm::v(&1)]);"#,
        ),
        ("Base::compare_to", r#"self.x - o.x"#),
        (
            "Base::to_string",
            r#"jvm::concat!(self.get_name(), self.x)"#,
        ),
        ("BaseFields::new", r#"BaseFields { x }"#),
        (
            "A::new",
            r#"A(Rc::new(AFields { base: BaseFields::new(x) }))"#,
        ),
        ("A::get_name", r#""A".into()"#),
        (
            "B::new",
            r#"B(Rc::new(BFields { base: BaseFields::new(x) }))"#,
        ),
        ("B::get_name", r#""B".into()"#),
        ("Id::compare_to", r#"self.n - o.n"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        r#"[A1, B2, B3, A4]
A1 true
[Id[n=1], Id[n=3]]
Id[n=1] true
no order
no order
no order
"#
    );
}

/// The code of a method that runs the static initialiser first is in a function
/// of its own, which takes no name of another method.
#[test]
fn the_code_of_a_guarded_method_has_a_name_of_its_own() {
    let made = Made::good(
        r#"
public class Main {
    static class Log {
        static int count = start();
        final int n;
        Log() { n = count; }
        static int start() { System.out.println("first"); return 1; }
        static int x() { return count; }
        static int xBody() { return count + 1; }
        static int xBody2() { return count + 2; }
        static int newBody() { return count + 3; }
    }
    public static void main(String[] args) {
        System.out.println("main");
        System.out.println(Log.x() + " " + Log.xBody() + " " + Log.xBody2() + " " + Log.newBody() + " " + new Log().n);
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Log::init_count",
            r#"Log::start()"#,
        ),
        (
            "Log::new_body2",
            r#"Log(Rc::new(LogFields { n: Log::count() }))"#,
        ),
        (
            "Log::start_body",
            r#"jvm::system::out_println("first");
1"#,
        ),
        (
            "Log::x_body3",
            r#"Log::count()"#,
        ),
        (
            "Log::x_body_body",
            r#"Log::count() + 1"#,
        ),
        (
            "Log::x_body2_body",
            r#"Log::count() + 2"#,
        ),
        (
            "Log::new_body_body",
            r#"Log::count() + 3"#,
        ),
        (
            "Main::main",
            r#"jvm::system::out_println("main");
jvm::system::out_println(&jvm::concat!(Log::x(), " ", Log::x_body(), " ", Log::x_body2(), " ", Log::new_body(), " ", Log::new().n));"#,
        ),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        r#"main
first
1 2 3 4 1
"#
    );
}

/// `new Outer.Inner()` makes an object of `Inner`.
#[test]
fn a_class_that_is_made_by_its_whole_name_has_objects() {
    let made = Made::good(
        r#"
public class Main {
    static class Outer {
        static class Inner {
            Inner() { System.out.println("made"); }
        }
        static class Names {
            static int three() { return 3; }
        }
    }
    public static void main(String[] args) {
        new Outer.Inner();
        System.out.println(Outer.Names.three());
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let _ = Inner::new();
jvm::system::out_println(&Names::three());"#,
        ),
        (
            "Inner::new",
            r#"jvm::system::out_println("made");
Inner(Rc::new(InnerFields {}))"#,
        ),
        ("Names::three", r#"3"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        r#"made
3
"#
    );
}

/// A field with the name of one above it is another field, and `super.who()`
/// is the code of the nearest class above that has some.
#[test]
fn a_hidden_field_and_a_super_call_are_those_of_their_class() {
    let made = Made::good(
        r#"
public class Main {
    static class Base {
        int x = 1;
        String name = "base";
        int x() { return x; }
        String told() { return name + x + who(); }
        String who() { return "B"; }
        static String kind() { return "KB"; }
    }
    static class Mid extends Base {
        String who() { return "M" + super.who(); }
        String all() { return super.told() + super.x(); }
    }
    static class Low extends Mid {
        int x = 2;
        String name = "low";
        Low() { super.x = 5; x += 10; }
        String who() { return "L" + super.who() + super.x + this.x + ((Base) this).name + name; }
        String told() { return "<" + super.told() + ">"; }
        String all() { return "[" + super.all() + super.told() + "]"; }
        static String kind() { return "KL"; }
    }
    public static void main(String[] args) {
        Low low = new Low();
        Base base = low;
        System.out.println(low.x + " " + base.x + " " + ((Mid) low).name + " " + low.name + " " + base.x());
        System.out.println(low.told() + base.who());
        System.out.println(low.all());
        System.out.println(new Mid().all() + Base.kind() + Low.kind());
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let low = Low::new();
let base: Base = low.clone().into();
let mid: Mid = low.clone().into();
let print = |x: jvm::JString| jvm::system::out_println(&x);
print(jvm::concat!(low.x, " ", base.x.get(), " ", mid.name, " ", low.name, " ", base.x()));
print(jvm::concat!(low.told(), base.who()));
print(low.all());
print(jvm::concat!(Mid::new().all(), Base::kind(), Low::kind()));"#,
        ),
        ("Base::x", r#"self.x.get()"#),
        (
            "Base::base_told",
            r#"jvm::concat!(self.name, self.x.get(), self.who())"#,
        ),
        ("Base::base_who", r#""B".into()"#),
        ("Base::kind", r#""KB".into()"#),
        ("Mid::mid_who", r#"jvm::concat!("M", self.super_who())"#),
        (
            "Mid::mid_all",
            r#"jvm::concat!(self.super_told(), self.super_x())"#,
        ),
        (
            "Low::new",
            r#"let base = MidFields::new();
base.x.set(5);
Low(Rc::new(LowFields { base, x: 2 + 10, name: "low".into() }))"#,
        ),
        (
            "Low::who",
            r#"let base: Base = self.clone().into();
jvm::concat!("L", self.super_who(), self.base.x.get(), self.x, base.name, self.name)"#,
        ),
        ("Low::told", r#"jvm::concat!("<", self.super_told(), ">")"#),
        (
            "Low::all",
            r#"jvm::concat!("[", self.super_all(), self.super_told(), "]")"#,
        ),
        ("Low::kind", r#""KL".into()"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        r#"12 5 base low 5
<base5LMB512baselow>LMB512baselow
[base5LMB512baselow5base5LMB512baselow]
base1MB1KBKL
"#
    );
}

/// `Loud.super.name()` is the method that the interface has, whatever a class
/// above has: one function while there is one such method, and one for each
/// when there are more.
#[test]
fn a_super_call_goes_to_the_interface_that_it_names() {
    let made = Made::good(
        r#"
public class Main {
    interface Named { default String name2() { return "named"; } }
    interface Loud extends Named { default String name2() { return "LOUD"; } }
    static class Mid implements Named { }
    static class Low extends Mid implements Loud {
        String who() { return Loud.super.name2(); }
    }
    static class Both extends Mid implements Loud {
        String who() { return super.name2() + Loud.super.name2(); }
    }
    interface A { default String hi(int n) { return "a" + n; } }
    interface B { default String hi(int n) { return "b" + n; } }
    static class Two implements A, B {
        @Override public String hi(int n) { return A.super.hi(n) + B.super.hi(n + 1); }
    }
    static class Up { public String hi(int n) { return "up" + n; } }
    static class Three extends Up implements A, Main.B {
        @Override public String hi(int n) { return super.hi(n) + A.super.hi(n) + Main.B.super.hi(n); }
        class In {
            String up() { return Three.super.hi(9); }
        }
    }
    static class Last extends Three {
        @Override public String hi(int n) { return "last" + super.hi(n); }
    }
    public static void main(String[] args) {
        System.out.println(new Low().who() + " " + new Low().name2() + " " + new Both().who());
        System.out.println(new Two().hi(1) + " " + new Three().hi(1) + " " + new Last().hi(2));
        System.out.println(new Last().new In().up());
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let print = |x: jvm::JString| jvm::system::out_println(&x);
print(jvm::concat!(Low::new().who(), " ", Low::new().name2(), " ", Both::new().who()));
print(jvm::concat!(Two::new().hi(1), " ", Three::new().hi(1), " ", Last::new().hi(2)));
print(In::new(Last::new().into()).up());"#,
        ),
        ("Low::who", "self.super_name2()"),
        (
            "Both::who",
            "jvm::concat!(self.super_name2(), self.loud_super_name2())",
        ),
        ("Named::named_name2", r#""named".into()"#),
        ("Loud::name2", r#""LOUD".into()"#),
        ("A::a_hi", r#"jvm::concat!("a", n)"#),
        ("B::b_hi", r#"jvm::concat!("b", n)"#),
        (
            "Two::hi",
            "jvm::concat!(self.a_super_hi(n), self.b_super_hi(n + 1))",
        ),
        ("Up::up_hi", r#"jvm::concat!("up", n)"#),
        (
            "Three::three_hi",
            "jvm::concat!(self.super_hi(n), self.a_super_hi(n), self.b_super_hi(n))",
        ),
        ("In::up", "self.outer.super_hi(9)"),
        ("Last::hi", r#"jvm::concat!("last", self.super_hi(n))"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        r#"LOUD LOUD namedLOUD
a1b2 up1a1b1 lastup2a2b2
up9
"#
    );
}

/// Whom the JDK asks, and about what: a record from its last field on, the
/// places of an `EnumMap`, the entries of each kind of map, `deepEquals`.
#[test]
fn the_rest_of_the_jdk_asks_an_equals_as_it_does_there() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static final StringBuilder LOG = new StringBuilder();
    enum Key { ONE, TWO, THREE }
    static final class Id {
        final String name;
        Id(String name) { this.name = name; }
        @Override public boolean equals(Object o) {
            LOG.append(' ').append(this).append('=').append(o);
            return o instanceof Id i && i.name.equalsIgnoreCase(name);
        }
        @Override public int hashCode() { return 1; }
        @Override public String toString() { return name; }
    }
    static final class Rash {
        final int n;
        Rash(int n) { this.n = n; }
        @Override public boolean equals(Object o) { return ((Rash) o).n == n; }
        @Override public int hashCode() { return n; }
    }
    record Two(Id a, Id b) { }
    record Row(Rash rash, int k) { }
    static void tell(String what, boolean answer) {
        System.out.println(what + ":" + answer + LOG);
        LOG.setLength(0);
    }
    static String rash(int which) {
        Rash one = new Rash(1);
        Map<Key, Rash> map = new EnumMap<>(Key.class);
        map.put(Key.TWO, one);
        try {
            return "" + switch (which) {
                case 0 -> new Row(one, 1).equals(new Row(null, 2));
                case 1 -> new Row(one, 1).equals(new Row(null, 1));
                case 2 -> map.containsValue(new Rash(1));
                default -> map.equals(new HashMap<>(Map.of(Key.ONE, one)));
            };
        } catch (NullPointerException e) {
            return "null";
        }
    }
    static Map<Key, Id> of(Key key, Id id) {
        Map<Key, Id> map = new EnumMap<>(Key.class);
        map.put(key, id);
        return map;
    }
    static void arrays(Id a, Id b) {
        Object[] none = {null}, one = {a};
        tell("numbers", Arrays.deepEquals(new Object[] {new int[] {1}, "x"}, new Object[] {new int[] {1}, "x"}));
        tell("other numbers", Arrays.deepEquals(new Object[] {new int[] {1}}, new Object[] {new int[] {2}}));
        tell("no array", Arrays.deepEquals(new Object[] {new int[] {1}}, one));
        tell("itself", Arrays.deepEquals(one, new Object[] {a}));
        tell("deep", Arrays.deepEquals(new Object[] {one}, new Object[] {new Object[] {b}}));
        tell("ids", Arrays.deepEquals(new Id[][] {{a, b}}, new Id[][] {{a, a}}));
        tell("null there", Arrays.deepEquals(one, none));
        tell("null here", Arrays.deepEquals(none, one));
    }
    static void maps(Id a, Id b) {
        Map<Key, Id> map = of(Key.TWO, a), more = of(Key.TWO, null);
        more.put(Key.THREE, a);
        tell("same map", map.equals(new EnumMap<>(map)));
        tell("other map", map.equals(of(Key.TWO, b)));
        tell("null map", of(Key.TWO, null).equals(map));
        tell("later key", map.equals(of(Key.THREE, a)));
        tell("earlier key", map.equals(of(Key.ONE, a)));
        tell("hash map", map.equals(new HashMap<>(map)));
        tell("of a hash map", new HashMap<>(map).equals(map));
        tell("empty hash map", map.equals(new HashMap<>(of(Key.ONE, b))));
        tell("value", map.containsValue(b));
        tell("value after null", more.values().contains(b));
        tell("null value", more.containsValue(null) && !map.containsValue(null));
        tell("entry", map.entrySet().contains(Map.entry(Key.TWO, b)));
        tell("free entry", map.entrySet().contains(Map.entry(Key.ONE, b)));
        Map<Key, Object> any = new EnumMap<>(Key.class);
        any.put(Key.TWO, a);
        tell("any same map", any.equals(map));
        any.put(Key.TWO, b);
        tell("any map", any.equals(map));
        any.remove(Key.TWO);
        any.put(Key.ONE, b);
        tell("any other key", map.equals(any));
    }
    static void entries(Id a, Id b) {
        Map<String, Id> hash = new HashMap<>(), tree = new TreeMap<>();
        hash.put("k", a);
        tree.put("k", a);
        Map.Entry<String, Id> one = Map.entry("k", a), other = Map.entry("k", b);
        Map.Entry<Object, Object> any = Map.entry("k", a);
        Map.Entry<String, Id> node = hash.entrySet().iterator().next(), leaf = tree.entrySet().iterator().next();
        tell("hash entry", node.equals(one));
        tell("hash other", node.equals(other));
        tell("hash any", node.equals(any));
        tell("tree entry", leaf.equals(one));
        tell("tree itself", leaf.equals(leaf));
        tell("entry of hash", one.equals(node));
        tell("any of hash", any.equals(node));
        tell("enum entry", of(Key.ONE, a).entrySet().iterator().next().equals(Map.entry(Key.ONE, a)));
        tell("simple", new AbstractMap.SimpleEntry<>("k", a).equals(one));
    }
    public static void main(String[] args) {
        Id a = new Id("a"), b = new Id("A");
        tell("record", new Two(a, b).equals(new Two(b, a)));
        tell("last differs", new Two(a, b).equals(new Two(b, new Id("c"))));
        System.out.println(rash(0) + " " + rash(1) + " " + rash(2) + " " + rash(3));
        arrays(a, b);
        maps(a, b);
        entries(a, b);
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Main::init_log", "jvm::StringBuilder::new()"),
        (
            "Main::tell",
            r#"jvm::system::out_println(&jvm::concat!(what, ":", answer, Main::log()));
Main::log().set_length(0).or_throw();"#,
        ),
        (
            "Main::rash",
            r#"let one = Rash::new(1);
let map: jvm::Map<Key, Rash> = jvm::EnumMap::new();
map.put(Key::Two, one.clone());
let row = |rash: Option<Rash>, k: i32| Row::new(rash, k);
let answer = jvm::attempt(|| Ok(match which {
    0 => row(Some(one.clone()), 1).equals(&row(None, 2)),
    1 => row(Some(one.clone()), 1).equals(&row(None, 1)),
    2 => map.contains_value(&Rash::new(1)),
    _ => map.equals(&jvm::HashMap::from(&jvm::Map::of([(Key::One, one.clone())]))),
}));
match answer {
    Ok(answer) => jvm::concat!("", answer),
    Err(e) if e.is_instance("java.lang.NullPointerException") => "null".into(),
    Err(e) => jvm::throw(e),
}"#,
        ),
        (
            "Main::of",
            r#"let map = jvm::EnumMap::new();
map.put(key, id.clone());
map"#,
        ),
        (
            "Main::arrays",
            r#"type Objects = jvm::Array<Option<jvm::V>>;
let tell = |what: &str, a: &Objects, b: &Objects| Main::tell(&what.into(), jvm::arrays::deep_equals(a, b));
let objects = |x: jvm::V| Objects::of([Some(x)]);
let numbers = |n: i32| jvm::v(&jvm::Array::of([n]));
let (none, one) = (Objects::of([None]), objects(jvm::v(a)));
let more = || Objects::of([Some(numbers(1)), Some(jvm::v("x"))]);
tell("numbers", &more(), &more());
tell("other numbers", &objects(numbers(1)), &objects(numbers(2)));
tell("no array", &objects(numbers(1)), &one);
tell("itself", &one, &objects(jvm::v(a)));
tell("deep", &objects(jvm::v(&one)), &objects(jvm::v(&objects(jvm::v(b)))));
let ids = |x: &Id| jvm::Array::of([jvm::Array::of([a.clone(), x.clone()])]);
Main::tell(&"ids".into(), jvm::arrays::deep_equals(&ids(b), &ids(a)));
tell("null there", &one, &none);
tell("null here", &none, &one);
Ok(())"#,
        ),
        (
            "Main::maps",
            r#"let tell = |what: &str, answer: bool| Main::tell(&what.into(), answer);
let some = |id: &Id| Some(id.clone());
let (map, more) = (Main::of(Key::Two, &some(a)), Main::of(Key::Two, &None));
more.put(Key::Three, some(a));
tell("same map", map.equals(&jvm::EnumMap::from(&map)?));
tell("other map", map.equals(&Main::of(Key::Two, &some(b))));
tell("null map", Main::of(Key::Two, &None).equals(&map));
tell("later key", map.equals(&Main::of(Key::Three, &some(a))));
tell("earlier key", map.equals(&Main::of(Key::One, &some(a))));
tell("hash map", map.equals(&jvm::HashMap::from(&map)));
tell("of a hash map", jvm::HashMap::from(&map).equals(&map));
tell("empty hash map", map.equals(&jvm::HashMap::from(&Main::of(Key::One, &some(b)))));
tell("value", map.contains_value(&some(b)));
tell("value after null", more.values().contains(&some(b)));
tell("null value", more.contains_value(&None) && !map.contains_value(&None));
let entry = |key: Key| jvm::Map::entry(key, some(b));
tell("entry", map.entry_set().contains(&entry(Key::Two)));
tell("free entry", map.entry_set().contains(&entry(Key::One)));
let any: jvm::Map<Key, jvm::V> = jvm::EnumMap::new();
let equal = |a: jvm::V, b: jvm::V| a.equals(&b);
any.put(Key::Two, jvm::v(a));
tell("any same map", equal(jvm::v(&any), jvm::v(&map)));
any.put(Key::Two, jvm::v(b));
tell("any map", equal(jvm::v(&any), jvm::v(&map)));
any.remove(&Key::Two);
any.put(Key::One, jvm::v(b));
tell("any other key", equal(jvm::v(&map), jvm::v(&any)));
Ok(())"#,
        ),
        (
            "Main::entries",
            r#"let tell = |what: &str, answer: bool| Main::tell(&what.into(), answer);
let hash: jvm::Map<jvm::JString, Id> = jvm::HashMap::new();
let tree: jvm::TreeMap<jvm::JString, Id> = jvm::TreeMap::new();
hash.put("k".into(), a.clone());
tree.put("k".into(), a.clone());
let entry = |id: &Id| jvm::Map::entry(jvm::JString::from("k"), id.clone());
let (one, other) = (entry(a), entry(b));
let any = jvm::v(&jvm::Map::entry(jvm::v("k"), jvm::v(a)));
let node = hash.entry_set().iterator().next()?;
let leaf = tree.entry_set().iterator().next()?;
tell("hash entry", node.equals(&one));
tell("hash other", node.equals(&other));
tell("hash any", jvm::v(&node).equals(&any));
tell("tree entry", leaf.equals(&one));
tell("tree itself", leaf.equals(&leaf));
tell("entry of hash", one.equals(&node));
tell("any of hash", any.equals(&jvm::v(&node)));
let of_enum = Main::of(Key::One, &Some(a.clone())).entry_set().iterator().next()?;
tell("enum entry", of_enum.equals(&jvm::Map::entry(Key::One, Some(a.clone()))));
tell("simple", jvm::SimpleEntry::new("k".into(), a.clone()).equals(&one));
Ok(())"#,
        ),
        (
            "Main::main",
            r#"let (a, b) = (Id::new("a".into()), Id::new("A".into()));
let two = |a: &Id, b: &Id| Two::new(a.clone(), b.clone());
Main::tell(&"record".into(), two(&a, &b).equals(&two(&b, &a)));
Main::tell(&"last differs".into(), two(&a, &b).equals(&two(&b, &Id::new("c".into()))));
jvm::system::out_println(&jvm::concat!(Main::rash(0), " ", Main::rash(1), " ", Main::rash(2), " ", Main::rash(3)));
Main::arrays(&a, &b)?;
Main::maps(&a, &b)?;
Main::entries(&a, &b)?;
Ok(())"#,
        ),
        ("Id::new", "Id(Rc::new(IdFields { name }))"),
        (
            "Id::equals",
            r#"Main::log().append(" ").append(self).append("=").append(o);
let i = o.as_ref().and_then(|o| o.downcast::<Id>());
i.is_some_and(|i| i.name.equals_ignore_case(&self.name))"#,
        ),
        ("Id::hash_code", "1"),
        ("Id::to_string", "self.name.clone()"),
        ("Rash::new", "Rash(Rc::new(RashFields { n }))"),
        (
            "Rash::equals",
            r#"let Some(o) = o else { return Err(jvm::Throwable::new("java.lang.NullPointerException", "")) };
let Some(r) = o.downcast::<Rash>() else { return Err(jvm::Throwable::new("java.lang.ClassCastException", "")) };
Ok(r.n == self.n)"#,
        ),
        ("Rash::hash_code", "self.n"),
    ]);
    // What JDK 25 prints.
    let expected = r#"record:true A=a a=A
last differs:false A=c
false null null null
numbers:true
other numbers:false
no array:false
itself:true
deep:true a=A
ids:true A=a
null there:false a=null
null here:false
same map:true
other map:true A=a
null map:false a=java.util.EnumMap.NULL
later key:false
earlier key:false a=null
hash map:true a=a
of a hash map:true a=a
empty hash map:false a=null
value:true A=null A=a
value after null:true A=null A=java.util.EnumMap.NULL A=a
null value:true
entry:true A=a
free entry:false A=null
any same map:true
any map:true a=A
any other key:false A=null
hash entry:true
hash other:true a=A
hash any:true
tree entry:true a=a
tree itself:true a=a
entry of hash:true a=a
any of hash:true a=a
enum entry:true
simple:true a=a
"#;
    let both = printed.lines().zip(expected.lines());
    let differ: Vec<_> = both.filter(|(ours, java)| ours != java).collect();
    assert_eq!(differ, []);
    assert_eq!(printed, expected);
}

/// A record that holds itself equals itself without a look at what it holds:
/// here a hundred thousand more, each in the one before.
#[test]
fn a_record_that_is_the_same_object_is_not_gone_through() {
    let made = Made::good(
        r#"
import java.util.List;
public class Main {
    record Node(int v, Node next) { }
    public static void main(String[] args) {
        Node node = null;
        for (int i = 0; i < 100000; i++) node = new Node(i, node);
        System.out.println(List.of(node).contains(node) + " " + new Node(1, node).equals(new Node(1, node)));
    }
}
"#,
    );
    let printed = made.runs(&[(
        "Main::main",
        r#"let mut node = None;
for i in 0..100000 { node = Some(Node::new(i, node)); }
let twice = || Node::new(1, node.clone());
let (one, two) = (twice(), twice());
let node = node.clone().unwrap();
jvm::system::out_println(&jvm::concat!(jvm::List::of([node.clone()]).contains(&node), " ", one.equals(&two)));
// Rust frees a chain from its first one on, each in the call of the one before.
std::mem::forget(node);"#,
    )]);
    assert_eq!(printed, "true true\n");
}

/// The method of a superclass comes before the default one of an interface
/// that this class knows nothing of, also where the interface calls it.
#[test]
fn a_method_of_a_superclass_wins_over_a_default_one() {
    let made = Made::good(
        r#"
import java.util.*;
import java.util.function.*;
public class Main {
    interface Named {
        default String who() { return "Named"; }
        default String both() { return who() + "/" + other(1); }
        default String other(int n) { return "n" + n; }
    }
    interface Deeper extends Named { }
    static class Base {
        public String who() { return "Base"; }
        public String other(long n) { return "long" + n; }
    }
    static class Mid extends Base { }
    static class Won extends Mid implements Named { }
    static class Under extends Won { }
    static class Far extends Base implements Deeper {
        String named() { return Deeper.super.who() + who() + super.who(); }
    }
    static class Plain implements Named { }

    interface Task {
        int run(int n);
        default String label() { return "task" + run(1); }
    }
    static class Labels {
        public String label() { return "label"; }
    }
    static class Job extends Labels implements Task {
        public int run(int n) { return n + 1; }
    }

    public static void main(String[] args) {
        Named[] all = { new Won(), new Under(), new Far(), new Plain() };
        for (Named one : all) System.out.println(one.who() + " " + one.both());
        Base base = new Won();
        System.out.println(base.who() + " " + new Far().named());
        List<Task> tasks = List.of(new Job(), n -> n * 5);
        for (Task t : tasks) System.out.println(t.label() + " " + t.run(2));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let all: [Named; 4] = [Won::new().into(), Under::new().into(), Far::new().into(), Plain::new().into()];
for one in &all {
    jvm::system::out_println(&jvm::concat!(one.who(), " ", one.both()));
}
let base: Base = Won::new().into();
jvm::system::out_println(&jvm::concat!(base.who(), " ", Far::new().named()));
let tasks: jvm::List<Task> = jvm::List::of([Job::new().into(), Task::from_fn(|n| n * 5)]);
for t in &tasks { jvm::system::out_println(&jvm::concat!(t.label(), " ", t.run(2))); }"#,
        ),
        ("Named::named_who", r#""Named".into()"#),
        ("Named::both", r#"jvm::concat!(self.who(), "/", self.other_int(1))"#),
        ("Named::other_int", r#"jvm::concat!("n", n)"#),
        ("Base::who", r#""Base".into()"#),
        ("Base::other_long", r#"jvm::concat!("long", n)"#),
        (
            "Far::named",
            "jvm::concat!(self.deeper_super_who(), self.who(), self.super_who())",
        ),
        ("Task::task_label", r#"jvm::concat!("task", self.run(1))"#),
        ("Labels::label", r#""label".into()"#),
        ("Job::run", "n + 1"),
    ]);
    // What JDK 25 prints.
    let expected = "\
Base Base/n1\n\
Base Base/n1\n\
Base Base/n1\n\
Named Named/n1\n\
Base NamedBaseBase\n\
label 3\n\
task5 10\n";
    assert_eq!(printed, expected);
}

/// `who(T)` of `Named<T>` is `who(String)` in a class that implements
/// `Named<String>`, and the superclass has the code for it.
#[test]
fn a_method_of_a_superclass_answers_for_an_interface_with_type_arguments() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    interface Named<T> {
        default String who(T x) { return "Named" + x; }
        default String twice(T x) { return who(x) + who(x); }
    }
    static class Base {
        public String who(String x) { return "Base" + x; }
    }
    static class Won extends Base implements Named<String> { }
    static class Under extends Won { }
    static class Far extends Base implements Named<String> {
        String both(String x) { return Named.super.who(x) + who(x) + super.who(x); }
    }
    static class Plain implements Named<List<String>> { }
    static class Other extends Base implements Named<List<String>> { }

    interface Pairs<B> {
        default String pair(B b) { return "Pairs" + b; }
    }
    static class Pair<A> {
        public String pair(A a) { return "Pair" + a; }
    }
    static class Two<X> extends Pair<X> implements Pairs<X> { }

    interface Asks<T> {
        boolean ok(T x, int most);
    }
    static class Checks {
        public boolean ok(String x, int most) { return x.length() <= most; }
    }
    static class Asked extends Checks implements Asks<String> { }

    public static void main(String[] args) {
        List<Named<String>> all = List.of(new Won(), new Under(), new Far());
        for (Named<String> one : all) System.out.println(one.who("1") + " " + one.twice("2"));
        System.out.println(new Won().who("3") + " " + new Far().both("4"));
        Named<List<String>> plain = new Plain(), other = new Other();
        System.out.println(plain.who(List.of("5")) + " " + other.twice(List.of("6")) + " " + new Other().who("7"));
        Pairs<String> two = new Two<>();
        System.out.println(two.pair("8"));
        Asks<String> asks = new Asked();
        System.out.println(asks.ok("a", 1) + " " + asks.ok("bc", 1));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let all: jvm::List<Named<jvm::JString>> = jvm::List::of([Won::new().into(), Under::new().into(), Far::new().into()]);
for one in &all {
    jvm::system::out_println(&jvm::concat!(one.who_object(&"1".into()), " ", one.twice(&"2".into())));
}
jvm::system::out_println(&jvm::concat!(Won::new().who_string(&Some("3".into())), " ", Far::new().both(&"4".into())));
let one = |x: &str| jvm::List::of([jvm::JString::from(x)]);
let (plain, other): (Named<jvm::List<jvm::JString>>, Named<jvm::List<jvm::JString>>) = (Plain::new().into(), Other::new().into());
jvm::system::out_println(&jvm::concat!(plain.who_object(&one("5")), " ", other.twice(&one("6")), " ", Other::new().who_string(&Some("7".into()))));
let two: Pairs<jvm::JString> = Two::new().into();
jvm::system::out_println(&two.pair(&"8".into()));
let asks: Asks<jvm::JString> = Asked::new().into();
jvm::system::out_println(&jvm::concat!(asks.ok_object_int(&"a".into(), 1), " ", asks.ok_object_int(&"bc".into(), 1)));"#,
        ),
        ("Named::named_who_object", r#"jvm::concat!("Named", x)"#),
        (
            "Named::twice",
            "jvm::concat!(self.who_object(x), self.who_object(x))",
        ),
        ("Base::who_string", r#"jvm::concat!("Base", x)"#),
        (
            "Far::both",
            "jvm::concat!(self.named_super_who_object(x), self.who_object(x), self.super_who_string(&Some(x.clone())))",
        ),
        ("Pairs::pairs_pair", r#"jvm::concat!("Pairs", b)"#),
        ("Pair::pair", r#"jvm::concat!("Pair", a)"#),
        (
            "Checks::ok_string_int",
            "x.as_ref().unwrap().length() <= most",
        ),
    ]);
    // What JDK 25 prints.
    let expected = "\
Base1 Base2Base2\n\
Base1 Base2Base2\n\
Base1 Base2Base2\n\
Base3 Named4Base4Base4\n\
Named[5] Named[6]Named[6] Base7\n\
Pair8\n\
true false\n";
    assert_eq!(printed, expected);

    // Nothing calls the method of `Checks`, so its list may have a `null`.
    let made = Made::from(
        r#"
import java.util.*;
public class Main {
    interface Asks<T> { boolean ok(List<T> all); }
    static class Checks { public boolean ok(List<String> all) { return all.isEmpty(); } }
    static class Asked extends Checks implements Asks<String> { }
    interface Gives<T> { List<T> all(T x); }
    static class Has { public List<String> all(String x) { return Arrays.asList(x, null); } }
    static class Given extends Has implements Gives<String> { }
    public static void main(String[] args) {
        Asks<String> asks = new Asked();
        Gives<String> gives = new Given();
        System.out.println(asks.ok(List.of("a")) + " " + gives.all("b"));
    }
}
"#,
    );
    let (sure, open) = ("jvm::List<jvm::JString>", "jvm::List<Option<jvm::JString>>");
    let expected = [
        format!("Main.java:4: a method whose parameter all is a {sure} for one whose is a {open}"),
        format!("Main.java:9: a method that gives a {open} for one that gives a {sure}"),
    ];
    assert_eq!(made.stops(), expected);
}

/// The `compareTo` of a class with others below it, which can get `null`.
#[test]
fn a_closed_type_is_compared_where_null_can_be() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static abstract class Item implements Comparable<Item> {
        final int size;
        Item(int size) { this.size = size; }
        @Override public int compareTo(Item o) { return o == null ? 1 : size - o.size; }
    }
    static final class Tin extends Item {
        Tin(int size) { super(size); }
    }
    static final class Bag extends Item {
        Bag(int size) { super(size); }
    }
    public static void main(String[] args) {
        List<Item> items = new ArrayList<>(List.of(new Bag(3), new Tin(1), new Bag(2)));
        Collections.sort(items);
        for (Item item : items) System.out.print(item.size + " ");
        System.out.println(items.get(0).compareTo(null) + " " + items.get(0).compareTo(items.get(2)));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let items: jvm::List<Item> = jvm::ArrayList::from(&jvm::List::of([Bag::new(3).into(), Tin::new(1).into(), Bag::new(2).into()]));
jvm::collections::sort(&items);
for item in &items { jvm::system::out_print(&jvm::concat!(item.size, " ")); }
let first = items.at(0);
jvm::system::out_println(&jvm::concat!(first.compare_to(&None), " ", first.compare_to(&Some(items.at(2)))));"#,
        ),
        ("ItemFields::new", "ItemFields { size }"),
        (
            "Item::compare_to",
            "o.as_ref().map_or(1, |o| self.size - o.size)",
        ),
        ("Tin::new", "Tin(Rc::new(TinFields { base: ItemFields::new(size) }))"),
        ("Bag::new", "Bag(Rc::new(BagFields { base: ItemFields::new(size) }))"),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "1 2 3 1 -2\n");
}

/// `List<String> first = all, items = first;` declares both of them: `items`
/// is not the field there, and `this.items` is.
#[test]
fn a_variable_after_a_comma_is_one_too() {
    let made = Made::from(
        r#"
import java.util.*;
public class Main {
    static class Local {
        List<String> items = new ArrayList<>(List.of("x"));
        String[] take(List<String> all) {
            List<String> first = all, items = first;
            return this.items.toArray(new String[items.size()]);
        }
    }
    static class Param {
        List<String> old = new ArrayList<>(), items = new ArrayList<>(List.of("x"));
        String[] take(List<String> items) {
            return this.items.toArray(new String[items.size()]);
        }
        String[] own() { return this.items.toArray(new String[items.size()]); }
    }
    static class Other {
        List<String> old = new ArrayList<>(), items = new ArrayList<>(List.of("x"));
        String[] own(int size) {
            int one = Math.max(size, 1), more = one;
            return this.items.toArray(new String[items.size()]);
        }
    }
    public static void main(String[] args) {}
}
"#,
    );
    let longer = "toArray with an array that may be longer than the collection: the JVM runtime gives a new one";
    assert_eq!(
        made.stops(),
        [8, 14, 16].map(|line| format!("Main.java:{line}: {longer}"))
    );
    // The `{ }` in a value are not the end of a statement.
    for value in [
        "new int[] { 1, 2 }[0]",
        "switch (x) { case 1 -> 2; default -> 3; }",
    ] {
        let made = Made::from(&format!(
            "public class Main {{\n    static boolean of(Object o) {{ return o instanceof int[]; }}\n    static void f(int x) {{ Integer a = {value}, b[] = {{ a }}; of(b); }}\n    public static void main(String[] args) {{}}\n}}\n"
        ));
        let boxed = "Main.java:2: instanceof int[]: the JVM runtime cannot tell one from a Integer[], which the program has";
        assert_eq!(made.stops(), [boxed], "{value}");
    }
    // `b` is no array of objects here, so the cast asks what it is.
    let made = Made::from(
        "public class Main {\n    static String[] of(Object x) { Object a = x, b = a; return (String[]) b; }\n    static int of(String[] b) { return b.length; }\n    public static void main(String[] args) {}\n}\n",
    );
    assert_eq!(made.stops().len(), 1, "{:?}", made.stops());
}

/// `Throwable` and `Enum` are above the exceptions and the enums, and a method
/// of a class comes before a default one.
#[test]
fn a_default_method_that_the_jdk_has_code_for_stops() {
    let made = Made::from(
        r#"
public class Main {
    interface Reason {
        default String getMessage() { return "default"; }
        default String getLocalizedMessage() { return "default"; }
        default String getMessage(int n) { return "own" + n; }
    }
    static class Ex extends RuntimeException implements Reason { Ex() { super("m"); } }
    static class Low extends Ex { }
    interface Named { default String name() { return "default"; } default int ordinal() { return 9; } }
    enum E implements Named { X, Y { } }
    interface Ranked<T> { default int compareTo(T o) { return 7; } }
    enum F implements Ranked<F> { A, B }
    static class Plain implements Reason, Named { }
    interface HasFile { default String getFile() { return "default"; } default String getReason() { return "why"; } }
    static class Missing extends java.nio.file.NoSuchFileException implements HasFile { Missing(String f) { super(f, null, "gone"); } }
    static class Other extends RuntimeException implements HasFile { }
    public static void main(String[] args) {}
}
"#,
    );
    let expected = [
        "8: the default getLocalizedMessage() of Main.Reason, which Main.Ex has from java.lang.Throwable",
        "8: the default getMessage() of Main.Reason, which Main.Ex has from java.lang.Throwable",
        "11: the default name() of Main.Named, which Main.E has from java.lang.Enum",
        "11: the default ordinal() of Main.Named, which Main.E has from java.lang.Enum",
        "13: the default compareTo(java.lang.Object) of Main.Ranked, which Main.F has from java.lang.Enum",
        "16: the default getFile() of Main.HasFile, which Main.Missing has from java.nio.file.FileSystemException",
        "16: the default getReason() of Main.HasFile, which Main.Missing has from java.nio.file.FileSystemException",
    ];
    let expected = expected.map(|stop| format!("Main.java:{stop}"));
    assert_eq!(made.stops(), expected);
}

/// The JDK itself says which methods those are, for every class of it that a
/// class of the program can be below: one that the rules do not know would be
/// answered by the default one.
#[test]
fn every_method_the_jdk_has_code_for_comes_before_a_default_one() {
    let table = fs::read_to_string(repo().join("frontends/java/LibraryTable.java")).unwrap();
    let extended = table.lines().filter_map(|line| {
        let mut words = line.trim().strip_prefix("= ")?.split(' ');
        let name = words.next()?;
        words.any(|word| word == "extend").then_some(name)
    });
    let above: Vec<&str> = extended
        .chain(["java.lang.Enum", "java.lang.Record"])
        .collect();
    assert!(
        above.contains(&"java.nio.file.FileSystemException"),
        "{above:?}"
    );
    let dir = tempfile::tempdir().unwrap();
    let ask = dir.path().join("Above.java");
    fs::write(&ask, ABOVE).unwrap();
    let out = Run::new("java").arg(&ask).args(&above).output().unwrap();
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{errors}");
    let main = String::from_utf8(out.stdout).unwrap();
    let wanted: Vec<&str> = main.lines().filter_map(|l| l.strip_prefix("// ")).collect();
    assert!(wanted.len() > above.len(), "{main}");
    let stops = Made::from(&main).stops();
    let told = |want: &&&str| !stops.iter().any(|stop| stop.ends_with(**want));
    let missing: Vec<_> = wanted.iter().filter(told).collect();
    assert_eq!(missing, [] as [&&str; 0]);
}

/// Prints a program with a class below each class of the JDK it is given. The
/// class has an interface with a default method for every one it gets from
/// there, and a comment has the stop for each. `Object` is above the
/// interfaces too, and one that is not public cannot stand for theirs: javac
/// takes neither.
const ABOVE: &str = r#"
import java.lang.reflect.*;
import java.util.*;
public class Above {
    public static void main(String[] names) throws Exception {
        StringBuilder types = new StringBuilder();
        for (int n = 0; n < names.length; n++) {
            Class<?> up = Class.forName(names[n]);
            String asks = "I" + n, own = "C" + n;
            types.append("    interface " + asks + " {\n");
            LinkedList<Class<?>> line = new LinkedList<>();
            for (Class<?> at = up; at != Object.class; at = at.getSuperclass()) line.addFirst(at);
            Set<String> told = new HashSet<>();
            for (Method m : Object.class.getDeclaredMethods()) told.add(m.getName() + List.of(m.getParameterTypes()));
            for (Class<?> at : line) for (Method m : at.getDeclaredMethods()) {
                int is = m.getModifiers();
                boolean seen = Modifier.isPublic(is) && !Modifier.isStatic(is) && !m.isBridge();
                if (!seen || !told.add(m.getName() + List.of(m.getParameterTypes()))) continue;
                List<String> of = new ArrayList<>(), given = new ArrayList<>();
                for (Type type : m.getGenericParameterTypes()) {
                    // The `E` of an enum is the enum.
                    String name = type instanceof TypeVariable ? "Main." + own : type.getTypeName();
                    of.add(name);
                    given.add(name + " x" + of.size());
                }
                Class<?> gives = m.getReturnType();
                String body = gives == void.class ? "" : gives == boolean.class ? "return false;" : gives.isPrimitive() ? "return 0;" : "return null;";
                types.append("        default " + (gives.isPrimitive() ? gives : "Object") + " " + m.getName() + "(" + String.join(", ", given) + ") { " + body + " }\n");
                System.out.println("// the default " + m.getName() + "(" + String.join(",", of) + ") of Main." + asks + ", which Main." + own + " has from " + at.getName());
            }
            types.append("    }\n    ");
            if (up == Enum.class || up == Record.class) {
                types.append((up == Enum.class ? "enum " + own : "record " + own + "()") + " implements " + asks + " { }\n");
                continue;
            }
            Constructor<?> made = Collections.min(List.of(up.getConstructors()), Comparator.comparing(Constructor::getParameterCount));
            List<String> args = new ArrayList<>();
            for (Class<?> type : made.getParameterTypes()) args.add("(" + type.getName() + ") null");
            types.append("static class " + own + " extends " + up.getName() + " implements " + asks + " { " + own + "() { super(" + String.join(", ", args) + "); } }\n");
        }
        System.out.println("public class Main {\n" + types + "    public static void main(String[] args) { }\n}");
    }
}
"#;

/// The same for classes that have objects of their own and others below them.
#[test]
fn a_class_with_others_below_it_is_compared_where_null_can_be() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static class Base implements Comparable<Base> {
        final int n;
        Base(int n) { this.n = n; }
        @Override public int compareTo(Base o) { return o == null ? 1 : n - o.n; }
    }
    static class Sub extends Base {
        Sub(int n) { super(n); }
    }
    static class Low extends Sub {
        Low(int n) { super(n); }
    }
    public static void main(String[] args) {
        List<Base> all = new ArrayList<>(List.of(new Low(5), new Base(1), new Sub(3)));
        Collections.sort(all);
        for (Base one : all) System.out.print(one.n + " ");
        Map<String, Base> map = new HashMap<>();
        map.put("a", new Sub(7));
        System.out.println(new Base(2).compareTo(map.get("b")) + " " + new Base(2).compareTo(map.get("a")));
        List<Sub> subs = new ArrayList<>(List.of(new Low(6), new Sub(4)));
        Collections.sort(subs);
        System.out.println(subs.get(0).n + " " + subs.get(0).compareTo(new Base(9)));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let all: jvm::List<Base> = jvm::ArrayList::from(&jvm::List::of([Low::new(5).into(), Base::new(1), Sub::new(3).into()]));
jvm::collections::sort(&all);
for one in &all { jvm::system::out_print(&jvm::concat!(one.n, " ")); }
let map: jvm::Map<jvm::JString, Base> = jvm::HashMap::new();
map.put("a".into(), Sub::new(7).into());
let two = Base::new(2);
jvm::system::out_println(&jvm::concat!(two.compare_to(&map.get(&"b".into())), " ", two.compare_to(&map.get(&"a".into()))));
let subs: jvm::List<Sub> = jvm::ArrayList::from(&jvm::List::of([Low::new(6).into(), Sub::new(4)]));
jvm::collections::sort(&subs);
jvm::system::out_println(&jvm::concat!(subs.at(0).n, " ", subs.at(0).compare_to(&Some(Base::new(9)))));"#,
        ),
        ("BaseFields::new", "BaseFields { n }"),
        (
            "Base::compare_to",
            "o.as_ref().map_or(1, |o| self.n - o.n)",
        ),
        ("SubFields::new", "SubFields { base: BaseFields::new(n) }"),
        (
            "Low::new",
            "Low(Rc::new(LowFields { base: SubFields::new(n) }))",
        ),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "1 3 5 1 -5\n4 -5\n");
}

/// A superclass that knows nothing of an interface can give a narrower type
/// than its method, one with a default or without.
#[test]
fn a_method_of_a_superclass_can_give_a_narrower_type() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    interface HasText { default Object any() { return "any"; } }
    static class Boxy { public String any() { return "boxy"; } }
    static class Str extends Boxy implements HasText { }
    static class Other implements HasText { }
    interface Asked { Object any(); Object count(); }
    static class Counts { public String any() { return "counted"; } public String count() { return "three"; } }
    static class Both extends Counts implements Asked { }
    static class Alone implements Asked {
        @Override public Object any() { return 1; }
        @Override public Object count() { return 4; }
    }
    interface Shape { default Shape twice() { return this; } String name(); }
    static class Twin { public Square twice() { return new Square(2); } }
    static class Square extends Twin implements Shape {
        final int n;
        Square(int n) { this.n = n; }
        @Override public String name() { return "square" + n; }
    }
    static class Dot implements Shape { @Override public String name() { return "dot"; } }
    public static void main(String[] args) {
        for (HasText t : List.of(new Str(), new Other())) System.out.println(t.any());
        for (Asked a : List.of(new Both(), new Alone())) System.out.println(a.any() + " " + a.count());
        for (Shape s : List.of(new Square(1), new Dot())) System.out.println(s.twice().name());
        System.out.println(new Str().any().length());
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"for t in [HasText::from(Str::new()), Other::new().into()] { jvm::system::out_println(&t.any()); }
for a in [Asked::from(Both::new()), Alone::new().into()] { jvm::system::out_println(&jvm::concat!(a.any(), " ", a.count())); }
for s in [Shape::from(Square::new(1)), Dot::new().into()] { jvm::system::out_println(&s.twice().name()); }
jvm::system::out_println(&Str::new().any().length());"#,
        ),
        ("HasText::has_text_any", r#"jvm::v("any")"#),
        ("Boxy::any", r#""boxy".into()"#),
        ("Counts::any", r#""counted".into()"#),
        ("Counts::count", r#""three".into()"#),
        ("Alone::any", "jvm::v(&1)"),
        ("Alone::count", "jvm::v(&4)"),
        ("Shape::shape_twice", "self.clone()"),
        ("Twin::twice", "Square::new(2)"),
        (
            "Square::new",
            "Square(Rc::new(SquareFields { base: TwinFields::new(), n }))",
        ),
        ("Square::name", r#"jvm::concat!("square", self.n)"#),
        ("Dot::name", r#""dot".into()"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "boxy\nany\ncounted three\n1 4\nsquare2\ndot\n4\n");
}

/// A number and an enum constant are given as they are, and looked at where
/// the method has a type parameter in their place.
#[test]
fn a_number_or_a_constant_can_stand_for_a_type_parameter() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    enum Color { RED, BLUE }
    interface Typed<T> { String who(T x); default String twice(T x, int n) { return who(x) + n; } }
    static class Num implements Typed<Integer> { public String who(Integer x) { return "num" + x; } }
    static class Paint implements Typed<Color> { public String who(Color x) { return "paint" + x; } }
    static class Maybe implements Typed<Integer> { public String who(Integer x) { return x == null ? "none" : "maybe" + x; } }
    interface Whole extends Typed<Integer> { }
    static class More implements Whole {
        public String who(Integer x) { return "more" + x; }
        @Override public String twice(Integer x, int n) { return "twice" + x + n; }
    }
    static class Base { public String who(Integer x) { return "base" + x; } }
    static class Below extends Base implements Typed<Integer> { }
    static String ask(Typed<Integer> t, int n) { return t.who(n) + t.twice(n, 2); }
    public static void main(String[] args) {
        Map<String, Integer> map = new HashMap<>();
        System.out.println(ask(new Num(), 1) + ask(new Maybe(), 2) + ask(new More(), 3) + ask(new Below(), 4));
        System.out.println(new Maybe().who(map.get("k")) + new Num().who(5));
        Typed<Color> paint = new Paint();
        Whole whole = new More();
        System.out.println(paint.who(Color.RED) + new Paint().twice(Color.BLUE, 1) + whole.who(6));
        Whole made = x -> "made" + x;
        System.out.println(made.who(7) + ask(made, 8));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let map: jvm::Map<jvm::JString, i32> = jvm::HashMap::new();
let ask = |t: Typed<Option<i32>>, n: i32| Main::ask(&t, n);
let more = || More::new();
jvm::system::out_println(&jvm::concat!(ask(Num::new().into(), 1), ask(Maybe::new().into(), 2), ask(more().into(), 3), ask(Below::new().into(), 4)));
jvm::system::out_println(&jvm::concat!(Maybe::new().who_object(map.get(&"k".into())), Num::new().who_object(Some(5))));
let (paint, whole): (Typed<Color>, Whole) = (Paint::new().into(), more().into());
jvm::system::out_println(&jvm::concat!(paint.who_object(&Color::Red), Paint::new().twice(&Color::Blue, 1), whole.who_object(&Some(6))));
let made = Whole::from_fn(|x| jvm::concat!("made", *x));
jvm::system::out_println(&jvm::concat!(made.who_object(&Some(7)), ask(made.clone().into(), 8)));"#,
        ),
        (
            "Main::ask",
            "jvm::concat!(t.who_object(&Some(n)), t.twice(&Some(n), 2))",
        ),
        (
            "Typed::typed_twice",
            "jvm::concat!(self.who_object(x), n)",
        ),
        ("Num::who_object", r#"jvm::concat!("num", x)"#),
        ("Paint::who_object", r#"jvm::concat!("paint", x)"#),
        (
            "Maybe::who_object",
            r#"x.map_or("none".into(), |x| jvm::concat!("maybe", x))"#,
        ),
        ("More::who_object", r#"jvm::concat!("more", x)"#),
        ("More::twice", r#"jvm::concat!("twice", x, n)"#),
        ("Base::who_integer", r#"jvm::concat!("base", x)"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        "num1num12maybe2maybe22more3twice32base4base42\nnonenum5\npaintREDpaintBLUE1more6\nmade7made8made82\n"
    );
}

/// `who(Object)` of a class answers for a `who(T)`: what comes in is an
/// `Object` there.
#[test]
fn an_object_can_stand_for_a_type_parameter() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    interface Named { <T> String who(T x); <T> String two(T x, T y); }
    static class Base implements Named {
        @Override public String who(Object x) { return "obj" + x; }
        @Override public String two(Object x, Object y) { return "two" + x + y; }
    }
    interface Typed<T> { default String kind(T x) { return "N" + x; } }
    static class Kind { public String kind(Object x) { return "K" + x; } }
    static class Kept extends Kind implements Typed<Object> { }
    static <T> String ask(Typed<T> n, T x) { return n.kind(x); }
    static String all(Named n, Map<String, Integer> map) {
        return n.who("a") + n.who(2) + n.who(List.of("b")) + n.who(map.get("k")) + n.two(4, 5) + n.two("p", "q");
    }
    public static void main(String[] args) {
        System.out.println(all(new Base(), new HashMap<>()) + " " + ask(new Kept(), 3) + new Kept().kind("c"));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let map: jvm::Map<jvm::JString, i32> = jvm::HashMap::new();
let kept = Main::ask(&Kept::new().into(), &jvm::v(&3));
jvm::system::out_println(&jvm::concat!(Main::all(&Base::new().into(), &map), " ", kept, Kept::new().kind(&Some(jvm::v("c")))));"#,
        ),
        (
            "Main::all",
            r#"let none: Option<i32> = map.get(&"k".into());
let text = |x: &str| jvm::JString::from(x);
let list = jvm::List::of([text("b")]);
let of_one = jvm::concat!(n.who(&Some(text("a"))), n.who(&Some(2)), n.who(&Some(list)), n.who(&none));
jvm::concat!(of_one, n.two(&4, &5), n.two(&text("p"), &text("q")))"#,
        ),
        ("Main::ask", "n.kind(x)"),
        ("Typed::typed_kind", r#"jvm::concat!("N", x)"#),
        ("Kind::kind", r#"jvm::concat!("K", x)"#),
        ("Base::who", r#"jvm::concat!("obj", x)"#),
        ("Base::two", r#"jvm::concat!("two", x, y)"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "objaobj2obj[b]objnulltwo45twopq K3Kc\n");
}

/// Of the methods that an interface and a class it does not know have by one
/// name, a call by the interface is one of the class only where the two have
/// the same types: the JVM tells `String who(Object)` from `Object who(T)`.
/// The frontend stops where nothing but the JVM takes the two for one.
#[test]
fn a_method_that_gives_another_type_stops() {
    let program = |classes: &str, main: &str| {
        format!(
            r#"
public class Main {{
    interface Named<T> {{ default Object who(T x) {{ return "N" + x; }} }}
    static class Base {{ public String who(Object x) {{ return "obj" + x; }} }}
    static class Any extends Base implements Named<Object> {{ }}
    interface Area {{ double area(); }}
    static abstract class Shape {{ public abstract double area(); }}
    static abstract class Flat extends Shape implements Area {{ }}
    static class Square extends Flat {{ @Override public double area() {{ return 4; }} }}
    static class Low extends Square implements Area {{ }}
    {classes}
    static <T> Object ask(Named<T> n, T x) {{ return n.who(x); }}
    static String tell(Base base, Object x) {{ return base.who(x); }}
    public static void main(String[] args) {{
        Area area = new Low();
        System.out.println({main}ask(new Any(), "b") + " " + tell(new Any(), "d") + " " + area.area());
    }}
}}
"#
        )
    };
    let made = Made::good(&program("", ""));
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let any = |x: &str| jvm::v(&jvm::JString::from(x));
let area: Area = Low::new().into();
let asked = Main::ask(&Any::new().into(), &any("b"));
jvm::system::out_println(&jvm::concat!(asked, " ", Main::tell(&Any::new().into(), &any("d")), " ", area.area()));"#,
        ),
        ("Main::ask", "n.who(x)"),
        ("Main::tell", "base.who(&Some(x.clone()))"),
        ("Named::named_who", r#"jvm::v(&jvm::concat!("N", x))"#),
        ("Base::who", r#"jvm::concat!("obj", x)"#),
        ("Square::area", "4.0"),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "objb objd 4.0\n");
    // It prints `Na` for this one.
    let won = "static class Won extends Base implements Named<String> { }";
    let made = Made::from(&program(won, r#"ask(new Won(), "a") + " " + "#));
    let differ = "Main.java:11: the class Main.Won with the method who of Main.Base and that of Main.Named, which differ in what they give";
    assert_eq!(made.stops(), [differ]);
    // One that overrides the two together leaves them two for `Won`.
    let own = r#"static class Own extends Base implements Named<Object> { @Override public String who(Object x) { return "own" + x; } }"#;
    let main = r#"ask(new Won(), "a") + " " + ask(new Own(), "b") + " " + "#;
    let made = Made::from(&program(&format!("{own} {won}"), main));
    assert_eq!(made.stops(), [differ]);
    // Nor does an interface that overrides the one: `S` is what is printed.
    let short = r#"interface Short extends Named<String> { @Override default Object who(String x) { return "S" + x; } } static class Won extends Base implements Short { }"#;
    let made = Made::from(&program(short, r#"ask(new Won(), "a") + " " + "#));
    let differ = "Main.java:11: the class Main.Won with the method who of Main.Base and that of Main.Short, which differ in what they take";
    assert_eq!(made.stops(), [differ]);
    // It calls that of `Base`, but the compiler has not said so.
    let made = Made::from(
        r#"
public class Main {
    interface Two<T> { default String two(T x) { return "D" + x; } }
    static class Pair { public String two(Object x) { return "two" + x; } }
    static class Both extends Pair implements Two<Integer> { }
    public static void main(String[] args) { Two<Integer> both = new Both(); System.out.println(both.two(1)); }
}
"#,
    );
    let runs = "Main.java:5: a method of a superclass that takes the place of one of an interface only when it runs (Main.Pair.two(java.lang.Object) for Main.Two.two(java.lang.Object))";
    assert_eq!(made.stops(), [runs]);
}

/// A class that overrides the method of a class and that of an interface makes
/// them one for itself and those below it.
#[test]
fn two_methods_are_one_where_a_class_overrides_both() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    interface Named<T> { default Object who(T x) { return "N" + x; } }
    interface Loud<T> extends Named<T> { }
    static class Base { public String who(Object x) { return "obj" + x; } }
    static class Own extends Base implements Named<Object> { @Override public String who(Object x) { return "own" + x; } }
    static class Low extends Own { }
    static class Any extends Base implements Loud<Object> { }
    static class Late extends Any { @Override public String who(Object x) { return "late" + x; } }
    interface Taker<T> { default String take(T x) { return "T"; } }
    static class Bag { public String take(ArrayList<String> x) { return "bag"; } }
    static class Case extends Bag implements Taker<ArrayList<String>> { }
    static class Crate extends Bag implements Taker<List<String>> { }
    static String all(Named<Object> n, Base b) { return n.who("a") + " " + b.who("b") + " "; }
    static <T> String take(Taker<T> t, T x, Bag b) { return t.take(x) + " " + b.take(new ArrayList<>()) + " "; }
    public static void main(String[] args) {
        System.out.println(all(new Own(), new Own()) + all(new Low(), new Low()) + all(new Any(), new Any()) + all(new Late(), new Late())
            + take(new Case(), new ArrayList<>(), new Case()) + take(new Crate(), new ArrayList<>(), new Crate()));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let list = || jvm::List::<jvm::JString>::of([]);
let mut text = String::new();
text += &Main::all(&Own::new().into(), &Own::new().into()).to_string();
text += &Main::all(&Low::new().into(), &Low::new().into()).to_string();
text += &Main::all(&Any::new().into(), &Any::new().into()).to_string();
text += &Main::all(&Late::new().into(), &Late::new().into()).to_string();
text += &Main::take(&Case::new().into(), &list().into(), &Case::new().into()).to_string();
text += &Main::take(&Crate::new().into(), &list().into(), &Crate::new().into()).to_string();
jvm::system::out_println(&jvm::JString::from(text.as_str()));"#,
        ),
        (
            "Main::all",
            r#"let text = |x: &str| Some(jvm::v(&jvm::JString::from(x)));
jvm::concat!(n.who(&text("a")), " ", b.who(&text("b")), " ")"#,
        ),
        (
            "Main::take",
            r#"jvm::concat!(t.take_object(x), " ", b.take_array_list(&Some(jvm::ArrayList::new())), " ")"#,
        ),
        ("Named::named_who", r#"jvm::v(&jvm::concat!("N", x))"#),
        ("Base::base_who", r#"jvm::concat!("obj", x)"#),
        ("Own::who", r#"jvm::concat!("own", x)"#),
        ("Late::who", r#"jvm::concat!("late", x)"#),
        ("Taker::taker_take_object", r#""T".into()"#),
        ("Bag::take_array_list", r#""bag".into()"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        "owna ownb owna ownb obja objb latea lateb bag bag T bag \n"
    );
}

/// A method that another package does not see is overridden by none there.
#[test]
fn a_method_of_another_package_stays_apart() {
    let dir = tempfile::tempdir().unwrap();
    for (path, code) in [
        (
            "Main.java",
            "public class Main { public static void main(String[] args) { System.out.println(p.Base.tell(new q.Won())); } }",
        ),
        (
            "p/Base.java",
            r#"package p;
public class Base {
    String who() { return "base"; }
    public static String tell(Base b) { return b.who(); }
}"#,
        ),
        (
            "q/Won.java",
            r#"package q;
public class Won extends p.Base { String who() { return "won"; } }"#,
        ),
    ] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, code).unwrap();
    }
    let made = Made::of(dir.path());
    assert_eq!(made.stops(), [] as [&str; 0]);
    made.compiles();
    // JDK 25 prints `base`: a call of it is that of `Base` in every object.
    let who = made.skeleton.slot("p_base::Base::who").unwrap();
    assert_eq!(who.rule_body, None);
}

/// Two methods with other parameters are one function in Rust where a class
/// overrides both, so a class next to it that has the two stops. `ArrayList`
/// and `List` are one type in Rust: nothing else would tell them apart.
#[test]
fn two_methods_that_another_class_makes_one_stop() {
    let stops = |of: &str, code: &str| {
        let made = Made::from(&format!(
            r#"
import java.util.*;
public class Main {{
    interface Taker<T> {{ default String take(T x) {{ return "T"; }} }}
    static class Bag {{ public String take(ArrayList<String> x) {{ return "bag"; }} }}
    static class Box extends Bag implements Taker<ArrayList<String>> {{ @Override public String take(ArrayList<String> x) {{ return "box"; }} }}
    static class Crate extends Bag implements Taker<{of}> {{ {code} }}
    public static void main(String[] args) {{
        System.out.println(new Box().take(new ArrayList<>()) + new Crate().take(new ArrayList<>()));
    }}
}}
"#
        ));
        made.stops()
    };
    assert_eq!(stops("ArrayList<String>", ""), [] as [&str; 0]);
    // JDK 25 calls the method of `Taker` for a `Taker`, that of `Bag` for a `Bag`.
    assert_eq!(
        stops("List<String>", ""),
        [
            "Main.java:7: the class Main.Crate with the method take of Main.Bag and that of Main.Taker, which differ in what they take"
        ]
    );
    // And here that of `Crate` for a `Taker`.
    assert_eq!(
        stops(
            "List<String>",
            r#"@Override public String take(List<String> x) { return "crate"; }
static void none() { new Bag().take(null); new Crate().take((List<String>) null); }"#
        ),
        [
            "Main.java:7: the class Main.Crate with the method take of Main.Crate and that of Main.Bag, which differ in what they take"
        ]
    );
}

/// A method can have a name of its own for the type parameter of the one that
/// it answers for, also where `null` can come in.
#[test]
fn a_null_goes_to_another_name_of_a_type_parameter() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    interface Show { <T> String show(T x); }
    static class P implements Show {
        @Override public String show(Object x) { return x == null ? "nil" : "v" + x; }
    }
    static class Q implements Show {
        @Override public <U> String show(U x) { return x == null ? "NIL" : "V" + x; }
    }
    static class Base { public <A> String show(A x) { return "B" + x; } }
    static class Won extends Base implements Show { }
    static String ask(Show s, Map<String, Integer> map) {
        return s.show(map.get("k")) + s.show(map.get("j")) + s.show("t");
    }
    public static void main(String[] args) {
        Map<String, Integer> map = new HashMap<>(Map.of("j", 5));
        System.out.println(ask(new P(), map) + " " + ask(new Q(), map) + " " + ask(new Won(), map));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let map: jvm::Map<jvm::JString, i32> = jvm::HashMap::new();
map.put("j".into(), 5);
let ask = |s: Show| Main::ask(&s, &map);
jvm::system::out_println(&jvm::concat!(ask(P::new().into()), " ", ask(Q::new().into()), " ", ask(Won::new().into())));"#,
        ),
        (
            "Main::ask",
            r#"jvm::concat!(s.show(&map.get(&"k".into())), s.show(&map.get(&"j".into())), s.show(&Some(jvm::JString::from("t"))))"#,
        ),
        (
            "P::show",
            r#"if x.is_none() { "nil".into() } else { jvm::concat!("v", x) }"#,
        ),
        (
            "Q::show",
            r#"if x.is_none() { "NIL".into() } else { jvm::concat!("V", x) }"#,
        ),
        ("Base::show", r#"jvm::concat!("B", x)"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "nilv5vt NILV5Vt BnullB5Bt\n");
}

/// `class Card extends Back implements Ranked`: `Back` has the `compareTo` of
/// the `Comparable` that only `Card` is, for a `Ranked` that `Back` is not.
#[test]
fn a_class_can_be_comparable_with_a_method_from_above() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    interface Ranked extends Comparable<Ranked> { int rank(); }
    static class Back {
        final int r;
        Back(int r) { this.r = r; }
        public int rank() { return r; }
        public int compareTo(Ranked o) { return o.rank() - r; }
    }
    static class Card extends Back implements Ranked { Card(int r) { super(r); } }
    static class Low extends Card { Low(int r) { super(r); } }
    static class Joker implements Ranked {
        @Override public int rank() { return 9; }
        @Override public int compareTo(Ranked o) { return -1; }
    }
    public static void main(String[] args) {
        List<Card> cards = new ArrayList<>(List.of(new Card(1), new Low(3), new Card(2)));
        Collections.sort(cards);
        List<Ranked> all = new ArrayList<>(List.of(new Card(4), new Low(6), new Joker(), new Card(5)));
        Collections.sort(all);
        String text = "";
        for (Card c : cards) text += c.rank() + " ";
        for (Ranked c : all) text += c.rank() + " ";
        System.out.println(text + new Back(1).compareTo(new Card(5)));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let cards: jvm::List<Card> = jvm::ArrayList::from(&jvm::List::of([Card::new(1), Low::new(3).into(), Card::new(2)]));
jvm::collections::sort(&cards);
let all: jvm::List<Ranked> = jvm::ArrayList::from(&jvm::List::of([Card::new(4).into(), Low::new(6).into(), Joker::new().into(), Card::new(5).into()]));
jvm::collections::sort(&all);
for c in &cards { jvm::system::out_print(&jvm::concat!(c.rank(), " ")); }
for c in &all { jvm::system::out_print(&jvm::concat!(c.rank(), " ")); }
jvm::system::out_println(&Back::new(1).compare_to(&Some(Card::new(5).into())));"#,
        ),
        ("BackFields::new", "BackFields { r }"),
        ("Back::rank", "self.r"),
        ("Back::compare_to", "o.as_ref().unwrap().rank() - self.r"),
        ("CardFields::new", "CardFields { base: BackFields::new(r) }"),
        ("Low::new", "Low(Rc::new(LowFields { base: CardFields::new(r) }))"),
        ("Joker::rank", "9"),
        ("Joker::compare_to", "-1"),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "3 2 1 9 6 5 4 4\n");
}

/// The same where the class above could be compared with itself: a `TreeSet`
/// still takes none of it, as it is not `Comparable`.
#[test]
fn a_method_of_that_name_makes_no_class_comparable() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static class Page {
        final int n;
        Page(int n) { this.n = n; }
        public int compareTo(Page o) { return n - o.n; }
    }
    static class Leaf extends Page implements Comparable<Page> { Leaf(int n) { super(n); } }
    static String kept(Object a, Object b) {
        Set<Object> set = new TreeSet<>();
        try {
            set.add(a);
            set.add(b);
            return "" + set.size();
        } catch (ClassCastException e) {
            return "not Comparable";
        }
    }
    public static void main(String[] args) {
        System.out.println(kept(new Leaf(1), new Leaf(2)) + ", " + kept(new Page(1), new Page(2)) + ", " + kept(new Leaf(1), new Page(2)));
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let page = |n| jvm::v(&Page::new(n));
let leaf = |n| jvm::v(&Leaf::new(n));
let kept = |a: jvm::V, b: jvm::V| Main::kept(&a, &b);
jvm::system::out_println(&jvm::concat!(kept(leaf(1), leaf(2)), ", ", kept(page(1), page(2)), ", ", kept(leaf(1), page(2))));"#,
        ),
        (
            "Main::kept",
            r#"let set = jvm::TreeSet::<jvm::V>::new();
let done = jvm::attempt(|| {
    set.add(a.clone());
    set.add(b.clone());
    Ok(())
});
match done {
    Ok(()) => jvm::string_of(&set.size()),
    Err(e) if e.is_instance("java.lang.ClassCastException") => "not Comparable".into(),
    Err(e) => jvm::throw(e),
}"#,
        ),
        ("PageFields::new", "PageFields { n }"),
        ("Page::compare_to", "self.n - o.as_ref().unwrap().n"),
        ("Leaf::new", "Leaf(Rc::new(LeafFields { base: PageFields::new(n) }))"),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "2, not Comparable, not Comparable\n");
}

/// In the body of an enum constant `super` is the enum, with the code that it
/// has itself or from an interface.
#[test]
fn a_constant_with_a_body_calls_the_code_of_its_enum() {
    let made = Made::good(
        r#"
public class Main {
    interface Named { default String text() { return "n"; } }
    enum Op implements Named {
        ADD { @Override public String text() { return "a" + super.text(); } },
        SUB
    }
    enum Own implements Named {
        ONE { @Override public String text() { return "1" + super.text(); } },
        TWO;
        @Override public String text() { return "o" + Named.super.text(); }
    }
    public static void main(String[] args) {
        System.out.println(Op.ADD.text() + Op.SUB.text() + " " + Own.ONE.text() + Own.TWO.text());
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"jvm::system::out_println(&jvm::concat!(Op::Add.text(), Op::Sub.text(), " ", Own::One.text(), Own::Two.text()));"#,
        ),
        ("Named::named_text", r#""n".into()"#),
        ("Op::add_text", r#"jvm::concat!("a", self.super_text())"#),
        ("Own::one_text", r#"jvm::concat!("1", self.super_text())"#),
        ("Own::own_text", r#"jvm::concat!("o", self.named_super_text())"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "ann 1onon\n");
}

/// `super.toString()` in a method of an enum is that of `java.lang.Enum`, the
/// name of the constant, whatever the enum's own `toString()` says.
#[test]
fn the_super_of_an_enum_gives_the_name_of_the_constant() {
    let made = Made::good(
        r#"
public class Main {
    enum Paint {
        RED, BLUE;
        String key() { return super.toString(); }
        @Override public String toString() { return name().toLowerCase(); }
        class Pot { String of() { return Paint.super.toString() + Paint.this; } }
    }
    interface Named { default String text() { return "n"; } }
    enum Level implements Named {
        LOW, HIGH;
        int compareTo(String o) { return super.compareTo(valueOf(o)); }
        boolean equals(String o) { return super.equals(valueOf(o)); }
        @Override public String text() { return Named.super.text() + super.toString(); }
        @Override public String toString() { return "l"; }
    }
    enum Color {
        RED, DARK_BLUE;
        @Override public String toString() { return super.toString().toLowerCase(); }
    }
    public static void main(String[] args) {
        System.out.println(Paint.RED.key() + Paint.RED + " " + Paint.BLUE.new Pot().of());
        System.out.println(Level.HIGH.compareTo("LOW") + " " + Level.LOW.equals("LOW") + " " + Level.HIGH.text() + Level.HIGH);
        System.out.println(Color.DARK_BLUE);
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let print = |x: jvm::JString| jvm::system::out_println(&x);
let (low, high) = (Level::Low, Level::High);
print(jvm::concat!(Paint::Red.key(), Paint::Red, " ", Pot::new(Paint::Blue).of()));
print(jvm::concat!(high.compare_to(&"LOW".into()), " ", low.equals_string(&"LOW".into()), " ", high.text(), high));
print(jvm::concat!(Color::DarkBlue));"#,
        ),
        ("Paint::key", "self.super_to_string()"),
        (
            "Paint::to_string",
            "jvm::JString::from(jvm::Enum::name(self)).to_lower_case()",
        ),
        (
            "Pot::of",
            "jvm::concat!(self.outer.super_to_string(), self.outer)",
        ),
        ("Named::named_text", r#""n".into()"#),
        (
            "Level::compare_to",
            r#"let other: Level = jvm::enums::value_of(o).or_throw();
jvm::Enum::ordinal(self) - jvm::Enum::ordinal(&other)"#,
        ),
        (
            "Level::equals_string",
            "*self == jvm::enums::value_of::<Level>(o).or_throw()",
        ),
        (
            "Level::text",
            "jvm::concat!(self.super_text(), self.super_to_string())",
        ),
        ("Level::to_string", r#""l".into()"#),
        ("Color::to_string", "self.super_to_string().to_lower_case()"),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "REDred BLUEblue\n1 true nHIGHl\ndark_blue\n");
    // The other methods of `java.lang.Enum` are final: `super.compareTo(..)`
    // is none of the enum's own.
    let main = made.file("main_java");
    for own in ["super_compare_to", "super_equals"] {
        assert!(!main.contains(own), "{own} in\n{main}");
    }
}

/// The `super` in the body of a constant is the enum and that in a method of
/// the enum is `java.lang.Enum`: an enum with both has a function for each.
#[test]
fn the_two_supers_in_an_enum_are_two_functions() {
    let made = Made::good(
        r#"
public class Main {
    enum Shape {
        ROUND { @Override public String toString() { return "r" + super.toString(); } },
        FLAT;
        @Override public String toString() { return "s" + super.toString(); }
    }
    enum Key {
        RED { @Override public String toString() { return "r"; } },
        BLUE { @Override public String toString() { return "b"; } };
        String key() { return super.toString(); }
        @Override public abstract String toString();
    }
    public static void main(String[] args) {
        System.out.println(Shape.ROUND + " " + Shape.FLAT);
        System.out.println(Key.RED + Key.RED.key() + Key.BLUE.key());
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"jvm::system::out_println(&jvm::concat!(Shape::Round, " ", Shape::Flat));
jvm::system::out_println(&jvm::concat!(Key::Red, Key::Red.key(), Key::Blue.key()));"#,
        ),
        (
            "Shape::round_to_string",
            r#"jvm::concat!("r", self.shape_super_to_string())"#,
        ),
        (
            "Shape::shape_to_string",
            r#"jvm::concat!("s", self.enum_super_to_string())"#,
        ),
        ("Key::red_to_string", r#""r".into()"#),
        ("Key::blue_to_string", r#""b".into()"#),
        ("Key::key", "self.super_to_string()"),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "rsROUND sFLAT\nrREDBLUE\n");
}

/// A class that makes a method abstract again can still call the one above it.
#[test]
fn an_abstract_method_leaves_the_one_that_super_calls() {
    let made = Made::good(
        r#"
public class Main {
    static class A { String f() { return "a"; } }
    static abstract class B extends A {
        @Override abstract String f();
        String g() { return super.f() + f(); }
    }
    static class C extends B { @Override String f() { return "c"; } }
    interface I { default String h() { return "i"; } }
    interface J extends I {
        @Override String h();
        default String k() { return I.super.h() + h(); }
    }
    static class D implements J { @Override public String h() { return "d"; } }
    public static void main(String[] args) {
        A a = new C();
        I i = new D();
        System.out.println(new C().g() + new D().k() + a.f() + i.h() + new A().f());
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let (a, i): (A, I) = (C::new().into(), D::new().into());
jvm::system::out_println(&jvm::concat!(C::new().g(), D::new().k(), a.f(), i.h(), A::new().f()));"#,
        ),
        ("A::a_f", r#""a".into()"#),
        ("B::g", "jvm::concat!(self.super_f(), self.f())"),
        ("C::f", r#""c".into()"#),
        ("I::i_h", r#""i".into()"#),
        ("J::k", "jvm::concat!(self.super_h(), self.h())"),
        ("D::h", r#""d".into()"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(printed, "acidcda\n");
}

/// `equals(Q)` alone is not the `equals` that an `Option` has too, and
/// `is_some` would say something else of one.
#[test]
fn an_equals_of_another_type_has_a_name_of_its_own() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static class Q {
        final int n;
        Q(int n) { this.n = n; }
        boolean equals(Q o) { return o != null && o.n == n; }
        boolean isSome() { return n > 1; }
        boolean isNone() { return n < 1; }
    }
    static class Own {
        @Override public boolean equals(Object o) { return o instanceof Own; }
        @Override public int hashCode() { return 1; }
    }
    static class Both {
        boolean equals(Both o) { return o != null; }
        @Override public boolean equals(Object o) { return o instanceof Both; }
        @Override public int hashCode() { return 1; }
    }
    static class Many {
        boolean equals(Many a, Many b) { return a == b; }
    }
    public static void main(String[] args) {
        Map<String, Q> m = new HashMap<>();
        m.put("q", new Q(1));
        m.put("r", new Q(1));
        System.out.println(m.get("q").equals(m.get("r")) + " " + m.get("q").isSome() + " " + m.get("q").isNone());
        System.out.println(List.of(new Own()).contains(new Own()) + " " + List.of(new Q(1)).contains(new Q(1)) + " " + new Both().equals(new Both()));
    }
}
"#,
    );
    made.has(&[
        "    pub fn equals_q(&self, o: &Option<Q>) -> bool {",
        "    pub fn is_some_(&self) -> bool {",
        "    pub fn is_none_(&self) -> bool {",
        "    pub fn equals_both(&self, o: &Both) -> bool {",
        "    pub fn equals_object(&self, o: &Option<jvm::V>) -> bool {",
        "    pub fn equals_many_many(&self, a: &Many, b: &Many) -> bool {",
    ]);
    // The one that every object has keeps its name.
    assert_eq!(
        made.signature("Own::equals"),
        "pub fn equals(&self, o: &Option<jvm::V>) -> bool"
    );
}

/// An object that other code has when its constructor ends in an exception stays
/// as far as it came.
#[test]
fn an_object_of_a_constructor_that_failed_is_still_there() {
    let made = Made::good(
        r#"
import java.util.ArrayList;
import java.util.List;
public class Main {
    static final List<Base> ALL = new ArrayList<>();
    static abstract class Base {
        String log = "b";
        Base(int n) {
            ALL.add(this);
            if (n < 0) throw new IllegalArgumentException("n " + n);
            log += n;
        }
        abstract String told();
    }
    static class Low extends Base {
        int left = 7;
        final List<String> words = new ArrayList<>();
        Low(int n) throws Exception {
            super(n);
            words.add("w" + n);
            if (n == 0) throw new Exception("zero");
            left = n;
        }
        String told() { return log + left + words; }
    }
    public static void main(String[] args) {
        for (int n = 1; n > -2; n--) {
            try {
                System.out.println("made " + new Low(n).told());
            } catch (Exception e) {
                System.out.println(e.getMessage());
            }
        }
        for (Base b : ALL) System.out.println(b.told());
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Main::init_all", "jvm::ArrayList::new()"),
        (
            "Main::main",
            r#"let print = |x: jvm::JString| jvm::system::out_println(&x);
for n in [1, 0, -1] {
    match Low::new(n) {
        Ok(low) => print(jvm::concat!("made ", low.told())),
        Err(e) => print(jvm::concat!(e.get_message())),
    }
}
for b in &Main::all() {
    print(b.told());
}"#,
        ),
        (
            "Base::construct",
            r#"self.log.set("b".into());
Main::all().add(self.clone());
if n < 0 {
    return Err(jvm::Throwable::new("java.lang.IllegalArgumentException", &jvm::concat!("n ", n)));
}
self.log.set(jvm::concat!(self.log.get(), n));
Ok(())"#,
        ),
        (
            "Low::construct",
            r#"Base::from(self.clone()).construct(n)?;
self.left.set(7);
self.words.set(Some(jvm::ArrayList::new()));
self.words.get().unwrap().add(jvm::concat!("w", n));
if n == 0 {
    return Err(jvm::Throwable::new("java.lang.Exception", "zero"));
}
self.left.set(n);
Ok(())"#,
        ),
        (
            "Low::told",
            r#"jvm::concat!(self.log.get(), self.left.get(), self.words.get())"#,
        ),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        r#"made b11[w1]
zero
n -1
b11[w1]
b07[w0]
b0null
"#
    );
}

/// The `this(..)` of a class inside a constructor is none of the constructor's
/// own, which runs the initialisers of the fields.
#[test]
fn a_class_in_a_constructor_has_calls_of_its_own() {
    let made = Made::good(
        r#"
public class Main {
    static String log = "";
    static class Up {
        final String up;
        Up(String up) { this.up = up; log += this; }
        public String toString() { return "u" + up; }
    }
    static class Low extends Up {
        int n = 4;
        String word = "w";
        Low(String s) {
            super(s);
            class In extends Up {
                In(int x) { super("in" + x); }
                In() { this(3); }
            }
            log += new In() + word + n;
        }
        public String toString() { return "l" + n + word + super.toString(); }
    }
    public static void main(String[] args) {
        System.out.println(new Low("a") + " " + log);
    }
}
"#,
    );
    let slot = made.slot("Low::construct");
    assert!(slot.ts_source.contains("int n = 4;"), "{}", slot.ts_source);
    let hints = slot.hints.join("\n");
    assert!(hints.contains("`super(..)` calls on"), "{hints}");
    assert!(!hints.contains("`this(..)` calls on"), "{hints}");
    let printed = made.runs(&[
        (
            "Main::main",
            r#"let low = Low::new("a".into());
jvm::system::out_println(&jvm::concat!(low, " ", Main::log()));"#,
        ),
        (
            "Up::construct",
            r#"self.up.set(up);
Main::set_log(jvm::concat!(Main::log(), self));"#,
        ),
        ("Up::up_to_string", r#"jvm::concat!("u", self.up.get())"#),
        (
            "Low::construct",
            r#"Up::from(self.clone()).construct(s);
self.n.set(4);
self.word.set(Some("w".into()));
Main::set_log(jvm::concat!(Main::log(), In::new(), self.word.get(), self.n.get()));"#,
        ),
        (
            "Low::to_string",
            r#"jvm::concat!("l", self.n.get(), self.word.get(), self.super_to_string())"#,
        ),
        (
            "In::construct_int",
            r#"Up::from(self.clone()).construct(jvm::concat!("in", x));"#,
        ),
        ("In::construct", r#"self.construct_int(3);"#),
    ]);
    // What JDK 25 prints.
    assert_eq!(
        printed,
        r#"l4wua l0nulluauin3w4
"#
    );
}

/// Outside of a family of classes that Java hands an object or a variable to
/// without a word: those come before the constructor.
#[test]
fn an_object_seen_early_with_one_around_it_is_told() {
    let made = Made::from(
        r#"
public class Main {
    String all = "";
    class Item {
        Item() { all += name(); }
        String name() { return "item"; }
    }
    class Named extends Item {
        String name() { return "named"; }
    }
    public static void main(String[] args) {
        Main main = new Main();
        main.new Named();
        System.out.println(main.all);
    }
}
"#,
    );
    assert_eq!(
        made.stops(),
        [
            "Main.java:5: a constructor that uses the object it makes, in a class with others below it that has an object or a variable around it (Main.Item)"
        ]
    );
}

/// The collections of the runtime under the classes of a program: a
/// `Comparator` and an `Iterable` of its own, functions in a `Deque`, and
/// the methods of the JDK with more than one name in Rust.
#[test]
fn a_program_with_collections_runs() {
    let made = Made::good(
        r#"
import java.util.*;
import java.util.function.*;
public class Main {
    record Item(String name, int price, List<String> tags) {
        Item { tags = List.copyOf(tags); }
        boolean has(String tag) { return tags.contains(tag); }
    }
    static class ByPrice implements Comparator<Item> {
        int asked;
        @Override public int compare(Item a, Item b) { asked++; return Integer.compare(a.price(), b.price()); }
    }
    static class Shop implements Iterable<Item> {
        private final Map<String, List<Item>> byTag = new TreeMap<>();
        private final List<Item> all = new ArrayList<>();
        private static int shops;
        final int id = ++shops;
        Shop add(Item item) {
            all.add(item);
            for (String tag : item.tags()) byTag.computeIfAbsent(tag, k -> new ArrayList<>()).add(item);
            return this;
        }
        @Override public Iterator<Item> iterator() { return all.iterator(); }
        Optional<Item> cheapest(Predicate<Item> wanted) {
            Item best = null;
            for (Item i : this) if (wanted.test(i) && (best == null || i.price() < best.price())) best = i;
            return Optional.ofNullable(best);
        }
        Map<String, Integer> totals() {
            Map<String, Integer> totals = new LinkedHashMap<>();
            byTag.forEach((tag, items) -> { for (Item i : items) totals.merge(tag, i.price(), Integer::sum); });
            return totals;
        }
        List<Item> sorted(Comparator<? super Item> by) {
            List<Item> copy = new ArrayList<>(all);
            copy.sort(by);
            return copy;
        }
    }
    static class Undo {
        private final Deque<Runnable> steps = new ArrayDeque<>();
        void push(Runnable r) { steps.push(r); }
        boolean pop() {
            if (steps.isEmpty()) return false;
            steps.pop().run();
            return true;
        }
    }
    static <K, V extends Comparable<V>> K top(Map<K, V> map) {
        K best = null;
        V most = null;
        for (Map.Entry<K, V> e : map.entrySet())
            if (most == null || e.getValue().compareTo(most) > 0) { best = e.getKey(); most = e.getValue(); }
        return best;
    }
    static String names(Collection<Item> items) {
        StringBuilder out = new StringBuilder("[");
        for (Item i : items) out.append(out.length() > 1 ? "," : "").append(i.name());
        return out.append("]").toString();
    }
    public static void main(String[] args) {
        Shop shop = new Shop();
        shop.add(new Item("pen", 3, List.of("desk", "small"))).add(new Item("lamp", 20, List.of("desk")))
            .add(new Item("pin", 1, List.of("small"))).add(new Item("cup", 3, new ArrayList<>()));
        ByPrice by = new ByPrice();
        System.out.println(names(shop.sorted(by)) + (by.asked > 2) + names(shop.sorted(by.reversed())));
        System.out.println(names(shop.sorted(Comparator.comparing(Item::name))) + names(shop.sorted(by.thenComparing((a, b) -> b.name().compareTo(a.name())))));
        System.out.println(shop.totals() + " " + top(shop.totals()) + " " + top(new HashMap<String, Integer>()));
        System.out.println(shop.cheapest(i -> i.has("desk")).map(Item::name).orElse("none") + shop.cheapest(i -> i.price() > 99).isPresent() + shop.id);
        Undo undo = new Undo();
        List<Integer> log = new ArrayList<>(List.of(1, 2, 3));
        undo.push(() -> log.add(0, 9));
        undo.push(log::clear);
        System.out.println(log + " " + undo.pop() + log + undo.pop() + log + undo.pop());
        List<Integer> nums = new ArrayList<>(List.of(3, 1, 2));
        nums.remove(0);
        nums.remove(Integer.valueOf(2));
        System.out.println(nums + " " + shop.cheapest(i -> false).orElse(null) + " " + new Random(42L).nextInt(100));
        Set<Item> seen = new HashSet<>();
        System.out.println(seen.add(new Item("a", 1, List.of("x"))) + "" + seen.add(new Item("a", 1, List.of("x"))) + seen.size() + new Item("a", 1, List.of("x")));
    }
}
"#,
    );
    assert_eq!(
        made.slot("Main::main").hints[1..],
        [
            "`remove` of a list with an `int` takes a place: `remove_at(i)`. With an object, an `Integer` too, it is `remove(&x)`.",
            "`orElse(null)` is `into_option()`.",
        ]
    );
    assert_eq!(made.slot("Shop::totals").hints, [] as [&str; 0]);
    let printed = made.runs(&[
        (
            "Main::top",
            r#"let (mut best, mut most): (Option<K>, Option<V>) = (None, None);
for e in &map.entry_set() {
    let value = e.get_value();
    if most.as_ref().is_none_or(|most| value.compare_to(most).unwrap() > 0) {
        best = Some(e.get_key());
        most = Some(value);
    }
}
best"#,
        ),
        (
            "Main::names",
            r#"let out = jvm::StringBuilder::from_text("[");
for i in items { out.append(if out.length() > 1 { "," } else { "" }).append(&i.name()); }
out.append("]").to_jstring()"#,
        ),
        (
            "Main::main",
            r#"let item = |name: &str, price, tags: &[&str]| Item::new(name.into(), price, jvm::List::of(tags.iter().map(|t| jvm::JString::from(*t))));
let shop = Shop::new();
shop.add(&item("pen", 3, &["desk", "small"])).add(&item("lamp", 20, &["desk"])).add(&item("pin", 1, &["small"])).add(&item("cup", 3, &[]));
let by = ByPrice::new();
let price: jvm::Comparator<Item> = by.clone().into();
jvm::system::out_println(&jvm::concat!(Main::names(&shop.sorted(&price).into()), by.asked.get() > 2, Main::names(&shop.sorted(&price.reversed()).into())));
let name = jvm::Comparator::comparing(|i: Item| Ok(i.name()));
let back = jvm::Comparator::new(|a: Item, b: Item| Ok(b.name().compare_to(&a.name())));
jvm::system::out_println(&jvm::concat!(Main::names(&shop.sorted(&name).into()), Main::names(&shop.sorted(&price.then_comparing(&back)).into())));
jvm::system::out_println(&jvm::concat!(shop.totals(), " ", Main::top(&shop.totals()), " ", Main::top(&jvm::HashMap::new::<jvm::JString, i32>())));
let desk: jvm::Func1<Item, bool> = Rc::new(|i: Item| Ok(i.has(&"desk".into())));
let dear: jvm::Func1<Item, bool> = Rc::new(|i: Item| Ok(i.price() > 99));
jvm::system::out_println(&jvm::concat!(shop.cheapest(&desk).map(|i| Ok(i.name())).or_throw().or_else("none".into()), shop.cheapest(&dear).is_present(), shop.id));
let undo = Undo::new();
let log = jvm::ArrayList::from(&jvm::List::of([1, 2, 3]));
let (one, two) = (log.clone(), log.clone());
undo.push(&(Rc::new(move || one.add_at(0, 9)) as jvm::Func0<()>));
undo.push(&(Rc::new(move || { two.clear(); Ok(()) }) as jvm::Func0<()>));
jvm::system::out_println(&jvm::concat!(log, " ", undo.pop(), log, undo.pop(), log, undo.pop()));
let nums = jvm::ArrayList::from(&jvm::List::of([3, 1, 2]));
nums.remove_at(0).or_throw();
nums.remove(&2);
let none: jvm::Func1<Item, bool> = Rc::new(|_| Ok(false));
jvm::system::out_println(&jvm::concat!(nums, " ", shop.cheapest(&none).into_option(), " ", jvm::Random::new(42).next_int_below(100).or_throw()));
let seen = jvm::HashSet::new();
let a = || item("a", 1, &["x"]);
jvm::system::out_println(&jvm::concat!(seen.add(a()), "", seen.add(a()), seen.size(), a()));"#,
        ),
        (
            "Item::new",
            r#"Item { name, price, tags: jvm::List::copy_of(&tags) }"#,
        ),
        (
            "Item::has",
            r#"self.tags.contains(tag)"#,
        ),
        (
            "ByPrice::compare",
            r#"self.asked.set(self.asked.get() + 1);
a.price().cmp(&b.price()) as i32"#,
        ),
        (
            "Shop::new",
            r#"Shop::set_shops(Shop::shops() + 1);
Shop(Rc::new(ShopFields { by_tag: jvm::TreeMap::new().into(), all: jvm::ArrayList::new(), id: Shop::shops() }))"#,
        ),
        (
            "Shop::add",
            r#"self.all.add(item.clone());
for tag in &item.tags() {
    self.by_tag.compute_if_absent(tag, |_| Ok(jvm::ArrayList::new())).or_throw().add(item.clone());
}
self.clone()"#,
        ),
        (
            "Shop::iterator",
            r#"self.all.iterator()"#,
        ),
        (
            "Shop::cheapest",
            r#"let mut best: Option<Item> = None;
for i in self.iterator() {
    if wanted(i.clone()).or_throw() && best.as_ref().is_none_or(|best| i.price() < best.price()) {
        best = Some(i);
    }
}
jvm::Optional::of_nullable(best)"#,
        ),
        (
            "Shop::totals",
            r#"let totals = jvm::LinkedHashMap::new();
self.by_tag.for_each(|tag, items| {
    for i in &items { totals.merge(tag.clone(), i.price(), |a, b| Ok(a + b)).or_throw(); }
    Ok(())
}).or_throw();
totals"#,
        ),
        (
            "Shop::sorted",
            r#"let copy = jvm::ArrayList::from(&self.all);
copy.sort(by);
copy"#,
        ),
        (
            "Undo::new",
            r#"Undo(Rc::new(UndoFields { steps: jvm::ArrayDeque::new() }))"#,
        ),
        (
            "Undo::push",
            r#"self.steps.push(r.clone());"#,
        ),
        (
            "Undo::pop",
            r#"if self.steps.is_empty() { return false; }
self.steps.pop().or_throw()().or_throw();
true"#,
        ),
    ]);
    assert_eq!(
        printed,
        "[pin,pen,cup,lamp]true[lamp,pen,cup,pin]\n[cup,lamp,pen,pin][pin,pen,cup,lamp]\n{desk=23, small=4} desk null\npenfalse1\n[1, 2, 3] true[]true[9]false\n[1] null 30\ntruefalse1Item[name=a, price=1, tags=[x]]\n"
    );
}

/// `Name` has no `hashCode`, so where a `Set.of` keeps a record that holds
/// one is up to the JVM, and with it what `contains` says of an equal record.
#[test]
fn a_record_that_holds_one_without_a_hash_code_is_not_looked_for() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static final class Name {
        final String text;
        Name(String text) { this.text = text; }
        @Override public boolean equals(Object o) { return o instanceof Name n && n.text.equals(text); }
    }
    record Held(Name name, int n) { }
    record Plain(String name, int n) { }
    static Held held(int n) { return new Held(new Name("a"), n); }
    public static void main(String[] args) {
        Set<Plain> plain = Set.of(new Plain("a", 1), new Plain("a", 2), new Plain("a", 3));
        System.out.println(plain.contains(new Plain("a", 1)) + " " + plain.contains(new Plain("a", 4)));
        Held one = held(1);
        Set<Held> all = Set.of(one, held(2), held(3));
        System.out.println(all.contains(one));
        System.out.println(all.contains(held(1)));
    }
}
"#,
    );
    let printed = made.runs(&[
        ("Name::new", "Name(Rc::new(NameFields { text }))"),
        (
            "Name::equals",
            "o.as_ref().and_then(|o| o.downcast::<Name>()).is_some_and(|n| n.text.equals(&self.text))",
        ),
        ("Main::held", r#"Held::new(Name::new("a".into()), n)"#),
        (
            "Main::main",
            r#"let row = |n| Plain::new("a".into(), n);
let plain = jvm::Set::of([row(1), row(2), row(3)]);
jvm::system::out_println(&jvm::concat!(plain.contains(&row(1)), " ", plain.contains(&row(4))));
let one = Main::held(1);
let all = jvm::Set::of([one.clone(), Main::held(2), Main::held(3)]);
jvm::system::out_println(&all.contains(&one));
jvm::system::out_println(&all.contains(&Main::held(1)));"#,
        ),
    ]);
    // JDK 25 ends with true or false: that changes with the number of objects
    // whose hash code was asked for before.
    assert!(printed.starts_with("true false\ntrue\n"), "{printed}");
    let reason = "where the answer changes from run to run, is outside rustport's JVM runtime";
    assert!(printed.contains(reason), "{printed}");
}

/// A stream that is a parameter, a result or a field owns its closures, and
/// each member goes to the function for its arguments.
#[test]
fn a_program_with_streams_runs() {
    let made = Made::good(
        r#"
import java.util.*;
import java.util.stream.*;

record Word(String text, int line) {
    boolean longer(int than) {
        return text.length() > than;
    }
}

class Shelf {
    private final List<Word> words = new ArrayList<>();
    private Stream<Word> left = Stream.empty();

    void add(Stream<String> texts) {
        texts.forEach(t -> words.add(new Word(t, words.size())));
    }

    Stream<Word> all() {
        return words.stream();
    }

    Stream<String> longer(int than) {
        return all().filter(w -> w.longer(than)).map(Word::text);
    }

    OptionalInt longest() {
        return words.stream().mapToInt(w -> w.text().length()).max();
    }

    IntSummaryStatistics sizes() {
        return words.stream().mapToInt(w -> w.text().length()).summaryStatistics();
    }

    static Collector<Word, ?, Map<Integer, List<String>>> bySize() {
        return Collectors.groupingBy(w -> w.text().length(), Collectors.mapping(Word::text, Collectors.toList()));
    }

    long rest() {
        left = words.stream().skip(1);
        return left.count();
    }
}

public class Main {
    static String letters(String text) {
        return text.chars().filter(Character::isLetter).mapToObj(c -> String.valueOf((char) c)).sorted()
            .collect(Collectors.joining("|", "<", ">"));
    }

    static double share(int[] parts, double... more) {
        return Arrays.stream(parts).average().orElse(-1) + DoubleStream.of(more).sum();
    }

    static IntStream odd(IntStream all) {
        return all.filter(n -> n % 2 != 0);
    }

    static String values(int[] row, Integer[] boxes) {
        return Stream.of(row).map(r -> r.length).toList() + "" + Stream.of(boxes).toList();
    }

    static List<String> part(String[] all, int from) {
        return Arrays.stream(all, from, all.length).toList();
    }

    public static void main(String[] args) {
        Shelf shelf = new Shelf();
        shelf.add(Stream.of("pear", "fig", "banana", "kiwi"));
        System.out.println(shelf.longer(3).toList() + " " + shelf.longest() + shelf.longest().getAsInt() + " " + shelf.rest());
        System.out.println(shelf.sizes());
        System.out.println(shelf.all().collect(Shelf.bySize()));
        System.out.println(letters("b-a c") + share(new int[] {1, 2, 4}, 0.5, 0.25) + odd(IntStream.rangeClosed(1, 5)).boxed().toList()
            + part(new String[] {"x", "y", "z"}, 1) + values(new int[] {7, 8}, new Integer[] {7, 8}));
        try {
            shelf.all().map(w -> w.text().charAt(w.line() + 2)).forEach(c -> System.out.print(c));
        } catch (StringIndexOutOfBoundsException e) {
            System.out.println("!" + e.getMessage());
        }
        try {
            Stream<Word> once = shelf.all();
            once.count();
            once.count();
        } catch (IllegalStateException e) {
            System.out.println(e.getMessage());
        }
    }
}
"#,
    );
    for (id, signature) in [
        (
            "Shelf::add",
            "pub fn add(&self, texts: &jvm::Stream<'static, jvm::JString>) -> Result<(), jvm::Throwable>",
        ),
        (
            "Shelf::longer",
            "pub fn longer(&self, than: i32) -> Result<jvm::Stream<'static, jvm::JString>, jvm::Throwable>",
        ),
        (
            "Shelf::longest",
            "pub fn longest(&self) -> jvm::OptionalInt",
        ),
        (
            "Shelf::sizes",
            "pub fn sizes(&self) -> jvm::IntSummaryStatistics",
        ),
        (
            "Shelf::by_size",
            "pub fn by_size() -> jvm::Collector<'static, Word, jvm::Map<i32, jvm::List<jvm::JString>>>",
        ),
        (
            "Main::odd",
            "pub fn odd(all: &jvm::IntStream<'static>) -> Result<jvm::IntStream<'static>, jvm::Throwable>",
        ),
    ] {
        assert_eq!(made.signature(id), signature);
    }
    let said = |id: &str, word: &str| made.slot(id).hints.iter().any(|h| h.contains(word));
    for (id, word) in [
        ("Shelf::add", "gives a `Result`"),
        ("Shelf::add", "a clone of each handle"),
        ("Shelf::by_size", "says the type of its parameter"),
        ("Main::letters", "`c as u16`"),
        ("Main::share", "`double_stream(&a)`"),
        // An `int[]` is one element of a `Stream`, an `Integer[]` all of them.
        ("Main::values", "`Stream::of([a.clone()])`"),
        ("Main::values", "`jvm::arrays::stream(&a)`"),
    ] {
        assert!(said(id, word), "{id}: {:?}", made.slot(id).hints);
    }
    // Only what the source of the method shows.
    assert!(!said("Shelf::sizes", "clone") && !said("Main::share", "u16"));
    assert!(!said("Main::values", "int_stream") && !said("Main::share", "clone"));
    let printed = made.runs(&[
        (
            "Main::letters",
            r#"text.chars()
    .filter(|c| Ok(jvm::character::is_letter(c)))
    .map_to_obj(|c| Ok(jvm::string_of(&(c as u16))))
    .sorted()
    .collect(&jvm::collectors::joining_between("|", "<", ">"))
    .or_throw()"#,
        ),
        (
            "Main::share",
            r#"Ok(jvm::arrays::int_stream(parts).average()?.or_else(-1.0) + jvm::arrays::double_stream(more).sum()?)"#,
        ),
        (
            "Main::odd",
            r#"Ok(all.filter(|n| Ok(n % 2 != 0)))"#,
        ),
        (
            "Main::values",
            r#"let row = jvm::Stream::of([row.clone()]).map(|r| Ok(r.length())).to_list()?;
Ok(jvm::concat!(row, "", jvm::arrays::stream(boxes).to_list()?))"#,
        ),
        (
            "Main::part",
            r#"jvm::arrays::stream_range(all, from, all.length()).or_throw().to_list().or_throw()"#,
        ),
        (
            "Main::main",
            r#"let shelf = Shelf::new()?;
shelf.add(&jvm::Stream::of(["pear", "fig", "banana", "kiwi"].map(jvm::JString::from)))?;
jvm::system::out_println(&jvm::concat!(shelf.longer(3)?.to_list()?, " ", shelf.longest(), shelf.longest().get_as_int()?, " ", shelf.rest()?));
jvm::system::out_println(&shelf.sizes());
jvm::system::out_println(&shelf.all().collect(&Shelf::by_size())?);
let odd = Main::odd(&jvm::IntStream::range_closed(1, 5))?.boxed().to_list()?;
jvm::system::out_println(&jvm::concat!(
    Main::letters(&"b-a c".into()),
    Main::share(&jvm::Array::of([1, 2, 4]), &jvm::Array::of([0.5, 0.25]))?,
    odd,
    Main::part(&jvm::Array::of(["x", "y", "z"].map(jvm::JString::from)), 1),
    Main::values(&jvm::Array::of([7, 8]), &jvm::Array::of([7, 8]))?
));
let printed = jvm::attempt(|| {
    shelf.all().map(|w| w.text().char_at(w.line() + 2)).for_each(|c| {
        jvm::system::out_print(&c);
        Ok(())
    })
});
if let Err(e) = printed {
    jvm::system::out_println(&jvm::concat!("!", e.get_message()));
}
let twice = jvm::attempt(|| {
    let once = shelf.all();
    once.count()?;
    once.count()
});
if let Err(e) = twice {
    jvm::system::out_println(&e.get_message());
}
Ok(())"#,
        ),
        ("Word::longer", r#"self.text.length() > than"#),
        ("Shelf::all", r#"self.words.stream()"#),
        (
            "Shelf::new",
            r#"Ok(Shelf(Rc::new(ShelfFields {
    words: jvm::ArrayList::new(),
    left: jvm::Field::new(jvm::Stream::empty()),
})))"#,
        ),
        (
            "Shelf::add",
            r#"let words = self.words.clone();
texts.for_each(|t| {
    words.add(Word::new(t, words.size()));
    Ok(())
})"#,
        ),
        (
            "Shelf::longer",
            r#"Ok(self.all().filter(move |w| Ok(w.longer(than))).map(|w| Ok(w.text())))"#,
        ),
        (
            "Shelf::longest",
            r#"self.words.stream().map_to_int(|w| Ok(w.text().length())).max().or_throw()"#,
        ),
        (
            "Shelf::sizes",
            r#"self.words.stream().map_to_int(|w| Ok(w.text().length())).summary_statistics().or_throw()"#,
        ),
        (
            "Shelf::by_size",
            r#"jvm::collectors::grouping_by_with(
    |w: Word| Ok(w.text().length()),
    &jvm::collectors::mapping(|w: Word| Ok(w.text()), &jvm::collectors::to_list()),
)"#,
        ),
        (
            "Shelf::rest",
            r#"let left = self.words.stream().skip(1)?;
self.left.set(left.clone());
left.count()"#,
        ),
    ]);
    assert_eq!(
        printed,
        "[pear, banana, kiwi] OptionalInt[6]6 3
IntSummaryStatistics{count=4, sum=17, min=3, average=4.250000, max=6}
{3=[fig], 4=[pear, kiwi], 6=[banana]}
<a|b|c>3.0833333333333335[1, 3, 5][y, z][2][7, 8]
a!Index 3 out of bounds for length 3
stream has already been operated upon or closed
"
    );
}

/// The places of an array are empty before they are filled, so sorting it
/// hands null to `compareTo`: `Comparable<Pair?>` is still its own type.
#[test]
fn a_class_that_compares_itself_with_null_is_comparable() {
    let made = Made::good(
        r#"
import java.util.*;
public class Main {
    static class Pair implements Comparable<Pair> {
        final int i;
        Pair(int i) { this.i = i; }
        @Override public int compareTo(Pair other) { return Integer.compare(i, other.i); }
    }
    static Pair[] pairs(int n) {
        Pair[] all = new Pair[n];
        for (int i = 0; i < n; i++) all[i] = new Pair(n - i);
        Arrays.sort(all);
        return all;
    }
    public static void main(String[] args) {
        String text = "";
        for (Pair p : pairs(4)) text += p.i;
        System.out.println(text);
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::pairs",
            "let all = jvm::Array::<Option<Pair>>::new(n).or_throw();\nfor i in 0..n { all.put(i, Some(Pair::new(n - i))); }\njvm::arrays::sort(&all);\nall",
        ),
        (
            "Main::main",
            r#"let mut text = jvm::JString::from("");
for p in Main::pairs(4) { text = jvm::concat!(text, p.unwrap().i); }
jvm::system::out_println(&text);"#,
        ),
        ("Pair::new", "Pair(Rc::new(PairFields { i }))"),
        ("Pair::compare_to", "self.i.cmp(&other.as_ref().unwrap().i) as i32"),
    ]);
    assert_eq!(printed, "1234\n");
}

/// A member of the JDK that the front end gives no place for is not passed
/// over.
#[test]
fn a_member_without_a_place_stops_too() {
    let mut made = Made::from(
        "import java.util.*;\npublic class Main {\n    public static void main(String[] args) {\n        System.out.println(\n            Math.sin(1));\n    }\n}\n",
    );
    assert_eq!(
        made.stops(),
        ["Main.java:5: the JVM runtime has no java.lang.Math.sin(double)"]
    );
    made.program.library_uses.clear();
    assert_eq!(
        made.stops(),
        ["Main.java:2: the JVM runtime has no java.lang.Math.sin(double)"]
    );
}

/// What the rules or the runtime cannot do stops the conversion, each with its
/// reason and place.
#[test]
fn what_cannot_be_written_stops_with_its_place() {
    let mut wrong = Vec::new();
    let mut stops = |body: &str, expected: &[&str]| {
        let source = format!(
            "public class Main {{\n{body}\n    public static void main(String[] args) {{}}\n}}\n"
        );
        let found = Made::from(&source).stops();
        if found != expected {
            wrong.push(format!("{body}\n  gives {found:#?}"));
        }
    };
    // A pattern has to be fixed text; the runtime has no regular expressions.
    stops(
        r#"    static final String BAR = "\\|";
    static final String GAP = " +";
    static int of(String s, String by) {
        return s.split(BAR).length + s.split("[.]", 2).length + s.split(",").length;
    }
    static int more(String s, String by) {
        return s.split(GAP).length
            + s.split("a|b", 2).length
            + s.split(by).length;
    }"#,
        &[
            "Main.java:10: regular expression outside the v1 range: made at run time",
            "Main.java:8: the JVM runtime has no String.split with the pattern \" +\"",
            "Main.java:9: the JVM runtime has no String.split with the pattern \"a|b\"",
        ],
    );
    // The last bit of these is not known to be Java's.
    stops(
        "    static double f(double x) {\n        return Math.sqrt(x) + Math.sin(x)\n            + Math.exp(x) + Math.log(x);\n    }",
        &[
            "Main.java:3: the JVM runtime has no java.lang.Math.sin(double)",
            "Main.java:4: the JVM runtime has no java.lang.Math.exp(double)",
            "Main.java:4: the JVM runtime has no java.lang.Math.log(double)",
        ],
    );
    // The runtime has one type for every list, and Java asks for the class.
    stops(
        r#"    static class Stack { int size; }
    static String of(Object o, java.util.Collection<String> c) {
        if (o instanceof java.util.ArrayList<?> l) return "a" + l.size();
        if (o instanceof java.util.List<?> l) return "l" + l.size();
        if (o instanceof final java.util.Map.Entry<?, ?> e) return "e" + e.getKey();
        if (o instanceof Stack s) return "s" + s.size;
        Runnable none = (Runnable) () -> {};
        none.run();
        return "" + ((java.util.LinkedList<String>) c).size();
    }"#,
        &[
            "Main.java:4: instanceof java.util.ArrayList: the JVM runtime tells List, Set and Map only",
            "Main.java:6: instanceof java.util.Map.Entry: the JVM runtime tells List, Set and Map only",
            "Main.java:10: a cast to java.util.LinkedList: the JVM runtime tells List, Set and Map only",
        ],
    );
    // An object of the runtime has one type, and none of its interfaces.
    stops(
        r#"    record Pair(int a, int b) { }
    static class Job implements Runnable { public void run() { } }
    static void call(java.util.function.IntSupplier s) { }
    static String of(Object o) {
        if (o instanceof Runnable r) r.run();
        if (o instanceof java.util.function.Supplier<?>) return "s";
        if (o instanceof Comparable<?>) return "c";
        if (o instanceof CharSequence) return "t";
        if (o instanceof Number) return "n";
        if (o instanceof Record) return "r";
        if (o instanceof Object[]) return "a";
        if (o instanceof int[][]) return "i";
        ((Runnable) o).run();
        ((java.util.function.Consumer<String>) o).accept("x");
        return switch (o) { case Runnable r -> "r"; case String[] a -> "a"; default -> ""; };
    }
    static String kept(Object o) {
        if (o instanceof int[] a) return "i" + a.length;
        if (o instanceof Integer i) return "n" + i;
        if (o instanceof Boolean b && b) return "b";
        if (o instanceof String s) return s;
        if (o instanceof StringBuilder s) return "s" + s;
        if (o instanceof IllegalStateException e) return e.getMessage();
        if (o instanceof Pair p) return "p" + p.a();
        if (o instanceof Pair(int a, int b)) return "p" + a + b;
        call((java.util.function.IntSupplier) () -> 3);
        Runnable r = (Runnable) Main::none;
        r = (Runnable) new Job()::run;
        return switch (o) { case Long l when l > 3 -> "l"; case Pair p -> "p"; case char[] c -> "c"; default -> ""; };
    }
    static void none() { }"#,
        &[
            "Main.java:15: cast that Java does not check (java.util.function.Consumer<java.lang.String>)",
            "Main.java:6: instanceof java.lang.Runnable: the JVM runtime cannot tell whether an object is one",
            "Main.java:7: instanceof java.util.function.Supplier: the JVM runtime cannot tell whether an object is one",
            "Main.java:8: instanceof java.lang.Comparable: the JVM runtime cannot tell whether an object is one",
            "Main.java:9: instanceof java.lang.CharSequence: the JVM runtime cannot tell whether an object is one",
            "Main.java:10: instanceof java.lang.Number: the JVM runtime cannot tell whether an object is one",
            "Main.java:11: instanceof Record: the JVM runtime cannot tell whether an object is one",
            "Main.java:12: instanceof Object[]: the JVM runtime cannot tell whether an object is one",
            "Main.java:13: instanceof int[][]: the JVM runtime cannot tell whether an object is one",
            "Main.java:14: a cast to java.lang.Runnable: the JVM runtime cannot tell whether an object is one",
            "Main.java:15: a cast to java.util.function.Consumer: the JVM runtime cannot tell whether an object is one",
            "Main.java:16: a case of String[]: the JVM runtime cannot tell whether an object is one",
            "Main.java:16: a case of java.lang.Runnable: the JVM runtime cannot tell whether an object is one",
        ],
    );
    // A cast that Java does without a look at the object is none of these.
    stops(
        r#"    static class Ring<T> {
        T[] items;
        Ring(int n) { items = (T[]) new Object[n]; }
        T[] copy() { return (T[]) items.clone(); }
        T[] own() { return (T[]) this.items; }
    }
    static class Node<K> { K key; }
    static <K> Node<K>[] nodes(int n) { return (Node<K>[]) new Node[n]; }
    static void of(Object o, java.util.Map<String, Object> map, Object... all) {
        Object[] a = (Object[]) o;
        String[] b = (String[]) map.get("a");
        String[] c = (String[]) all[0];
        int[][] d = (int[][]) (o);
        Object[] e = (Object[]) made();
        String[] f = (String[]) new java.util.ArrayList<Object>().get(0);
        Object[] g = (Object[]) (all == null ? o : made());
    }
    static Object made() { return null; }"#,
        &[
            "Main.java:9: cast that Java does not check (Main.Node<K>[])",
            "Main.java:12: a cast to String[]: the JVM runtime cannot tell whether an object is one",
            "Main.java:13: a cast to String[]: the JVM runtime cannot tell whether an object is one",
            "Main.java:14: a cast to int[][]: the JVM runtime cannot tell whether an object is one",
            "Main.java:16: a cast to String[]: the JVM runtime cannot tell whether an object is one",
        ],
    );
    stops(
        r#"    static void kept(Object o, String[] names, java.util.List<String> list, int[]... grid) {
        int[] a = (int[]) o;
        String[] b = (String[]) null;
        Object[] c = (Object[]) names;
        String[] d = (String[]) (names).clone();
        String[] e = (String[]) list.toArray(new String[0]);
        String[] f = (String[]) java.util.Arrays.copyOf(names, 1);
        int[][] g = (int[][]) grid.clone();
        int[] h = (int[]) grid[0];
        String[][] deep = { names };
        String[] i = (String[]) deep[a[0]];
    }"#,
        &[],
    );
    // An `Integer[]` and an `int[]` have one type in Rust.
    let same = "the JVM runtime cannot tell one from a";
    stops(
        r#"    static Integer[] boxes = {1, 2};
    static String of(Object o, Character... more) {
        if (o instanceof int[] a) return "i" + a.length;
        if (o instanceof long[] a) return "l" + a.length;
        int[] b = (int[]) o;
        return switch (o) { case int[] c -> "i"; case char[] d -> "c"; case byte[] e -> "b"; default -> ""; };
    }"#,
        &[
            &format!("Main.java:4: instanceof int[]: {same} Integer[], which the program has"),
            &format!("Main.java:6: a cast to int[]: {same} Integer[], which the program has"),
            &format!("Main.java:7: a case of char[]: {same} Character[], which the program has"),
            &format!("Main.java:7: a case of int[]: {same} Integer[], which the program has"),
        ],
    );
    stops(
        "    static <T> Object all(T... all) { return all; }\n    static boolean of(Object o) { return o instanceof short[] || Short.MAX_VALUE > 1; }",
        &[&format!(
            "Main.java:3: instanceof short[]: {same} Short[], which the program has"
        )],
    );
    stops(
        "    static Integer one = Integer.MAX_VALUE;\n    static boolean of(Object o) { return o instanceof int[]; }",
        &[],
    );
    // The brackets can be after the name.
    let boxed = format!("Main.java:3: instanceof int[]: {same} Integer[], which the program has");
    for there in [
        "    static Integer boxes[] = { 1, 2 };",
        "    static int sum(Integer first, Integer... more) { return first; }",
        "    static int sum(int a, Integer more[]) { return a; }",
        "    static Integer made(int n)[] { return null; }",
        "    static void f() { Integer a = Math.max(1, 2), b[] = { a }; }",
        "    static java.util.List<Integer[]> all;",
    ] {
        let of = "    static boolean of(Object o) { return o instanceof int[]; }";
        stops(&format!("{there}\n{of}"), &[&boxed]);
    }
    stops(
        "    static Integer sum(Integer a, int[] b) { Integer c = a, d = b[0]; return c + d; }\n    static boolean of(Object o) { return o instanceof int[]; }",
        &[],
    );
    // What `toArray()` gives is an array of the elements here.
    let given = "with each Integer that toArray() gives";
    for there in [
        "java.util.List<Integer> l = java.util.List.of(1); Object o = l.toArray();",
        "Object o = java.util.Map.of(\"a\", 1).values().toArray();",
    ] {
        stops(
            &format!(
                "    static boolean of() {{ {there} return o instanceof int[]; }}\n    static int[] to(Object o) {{ return (int[]) o; }}"
            ),
            &[
                &format!(
                    "Main.java:2: instanceof int[]: the JVM runtime cannot tell one from the Object[] {given}"
                ),
                &format!(
                    "Main.java:3: a cast to int[]: the JVM runtime cannot tell one from the Object[] {given}"
                ),
            ],
        );
    }
    // `toArray` fills the array that it gets when that is long enough.
    let longer = "toArray with an array that may be longer than the collection: the JVM runtime gives a new one";
    stops(
        r#"    static void of(java.util.List<String> list, java.util.Map<String, Integer> map, String[] there) {
        String[] a = list.toArray(new String[0]);
        String[] b = list.toArray(new String[list.size()]);
        String[] c = map.keySet().toArray(new String[map.size()]);
        String[] d = map.keySet().toArray(new String[map.keySet().size()]);
        String[] e = list.toArray(new String[] {});
        String[] f = list.toArray(String[]::new);
        Object[] g = list.toArray();
        int[][] h = new java.util.ArrayList<int[]>().toArray(new int[0][]);
        String[] i = list.toArray(there);
        String[] j = list.toArray(new String[5]);
        String[] k = list.toArray(new String[map.size()]);
        String[] l = list.toArray(new String[] { "a", null });
        String[] m = list.toArray(new String[list.size() + 1]);
    }"#,
        &[
            &format!("Main.java:11: {longer}"),
            &format!("Main.java:12: {longer}"),
            &format!("Main.java:13: {longer}"),
            &format!("Main.java:14: {longer}"),
            &format!("Main.java:15: {longer}"),
        ],
    );
    // A `this.` before one of the two changes nothing, unless a variable has
    // the name of the field.
    stops(
        r#"    static class Items {
        java.util.List<String> items;
        String[] a() { return this.items.toArray(new String[items.size()]); }
        String[] b() { return items.toArray(new String[this.items.size()]); }
        String[] c() { return this.items.toArray(new String[this.items.size()]); }
        String[] d(Items other) { return other.items.toArray(new String[items.size()]); }
        String[] e(Items other) { return items.toArray(new String[other.items.size()]); }
    }
    static class Hidden {
        java.util.List<String> items, more;
        String[] a(java.util.List<String> items) { return this.items.toArray(new String[items.size()]); }
        String[] b() { return this.items.toArray(new String[this.items.size()]); }
        java.util.function.Function<java.util.List<String>, String[]> c = more -> more.toArray(new String[this.more.size()]);
    }"#,
        &[
            &format!("Main.java:7: {longer}"),
            &format!("Main.java:8: {longer}"),
            &format!("Main.java:12: {longer}"),
            &format!("Main.java:14: {longer}"),
        ],
    );
    // With its type argument too. What a call gives can be another one the
    // next time.
    stops(
        r#"    static java.util.List<String> next() { return java.util.List.of(); }
    static class Rows { java.util.List<String> all() { return next(); } }
    static void of(java.util.List<String> l, String[] there, Rows rows, java.util.Map<String, Integer> map) {
        String[] a = l.<String>toArray(there);
        String[] b = l.<String>toArray(new String[l.size()]);
        String[] c = next().toArray(new String[next().size()]);
        String[] d = rows.all().toArray(new String[rows.all().size()]);
        String[] e = next().<String>toArray(new String[0]);
        Integer[] f = map.values().toArray(new Integer[map.values().size()]);
        String[][] g = { l.toArray(new String[l.size()]), next().toArray(String[]::new) };
    }"#,
        &[
            &format!("Main.java:5: {longer}"),
            &format!("Main.java:7: {longer}"),
            &format!("Main.java:8: {longer}"),
        ],
    );
    // But not that of a method which only gives a field, or of a map.
    stops(
        r#"    static class Items {
        java.util.List<String> items, more;
        java.util.List<String> getItems() { return items; }
        java.util.List<String> getMore() { return this.more; }
        java.util.List<String> next() { items = more; return items; }
        String[] a() { return getItems().toArray(new String[getItems().size()]); }
        String[] b(Items other) { return other.getMore().toArray(new String[other.getMore().size()]); }
        String[] c(Items other) { return other.getMore().toArray(new String[getMore().size()]); }
        String[] d() { return next().toArray(new String[next().size()]); }
    }
    record Row(java.util.List<String> all) { }
    interface Source { java.util.List<String> give(); }
    record Given(java.util.List<String> give) implements Source { }
    static void of(java.util.Map<String, java.util.List<String>> by, String k, java.util.List<Row> rows, int i, Source s) {
        String[] a = by.get(k).toArray(new String[by.get(k).size()]);
        String[] b = by.get("k").toArray(new String[by.get(k).size()]);
        String[] c = rows.get(i).all().toArray(new String[rows.get(i).all().size()]);
        String[] d = rows.get(i++).all().toArray(new String[rows.get(i++).all().size()]);
        String[] e = s.give().toArray(new String[s.give().size()]);
    }
    static void at(java.util.List<String>[] all, int i) {
        String[] a = all[i].toArray(new String[all[i].size()]);
        String[] b = all[i++].toArray(new String[all[i++].size()]);
    }"#,
        &[
            &format!("Main.java:9: {longer}"),
            &format!("Main.java:10: {longer}"),
            &format!("Main.java:17: {longer}"),
            &format!("Main.java:19: {longer}"),
            &format!("Main.java:20: {longer}"),
            &format!("Main.java:24: {longer}"),
        ],
    );
    // Nor that of an entry of a map, unless a `getValue` of the program can
    // give another one.
    for (own, there) in [
        ("", None),
        ("java.util.List<String> getValue() { return all; }", None),
        (
            "java.util.List<String> getValue() { return new java.util.ArrayList<>(all); }",
            Some(format!("Main.java:5: {longer}")),
        ),
    ] {
        let there: Vec<&str> = there.iter().map(String::as_str).collect();
        stops(
            &r#"    static class Own { java.util.List<String> all; OWN }
    static void of(java.util.Map<String, java.util.List<String>> by) {
        for (java.util.Map.Entry<String, java.util.List<String>> e : by.entrySet()) {
            String[] a = e.getValue().toArray(new String[e.getValue().size()]);
        }
    }"#
            .replace("OWN", own),
            &there,
        );
    }
    // A `get` of the program can give another one each time.
    stops(
        r#"    static java.util.List<String> get(int i) { return new java.util.ArrayList<>(); }
    static void of(java.util.function.Supplier<String> s) {
        String[] a = get(1).toArray(new String[get(1).size()]);
        String b = s.get();
    }"#,
        &[&format!("Main.java:4: {longer}")],
    );
    // An `int[]` and an `Integer[]` are never equal in Java.
    for (arrays, reason) in [
        (
            "int[] a, Integer[] b",
            "int[]: the JVM runtime cannot tell one from a Integer[], which the program has",
        ),
        (
            "String a, Character... b",
            "char[]: the JVM runtime cannot tell one from a Character[], which the program has",
        ),
        (
            "java.util.List<Integer> a, int b[]",
            "int[]: the JVM runtime cannot tell one from the Object[] with each Integer that toArray() gives",
        ),
    ] {
        let first = match arrays.split_once(' ').unwrap().0 {
            "String" => "a.toCharArray()",
            "int[]" => "a",
            _ => "a.toArray()",
        };
        stops(
            &format!(
                "    static boolean of({arrays}) {{\n        return java.util.Arrays.deepEquals(new Object[] {{ {first} }}, new Object[] {{ b }});\n    }}"
            ),
            &[&format!("Main.java:3: Arrays.deepEquals with {reason}")],
        );
    }
    stops(
        "    static boolean of(int[][] a, String[][] b) { return java.util.Arrays.deepEquals(a, a) && java.util.Arrays.deepEquals(b, b); }\n    static int of(Integer a) { return a; }",
        &[],
    );
    // A function can get any array. The one that makes an array has the same
    // name, so it stops in a program that has the other too.
    stops(
        r#"    static void of(java.util.List<String> l) {
        java.util.function.Function<String[], String[]> a = l::toArray;
        java.util.function.BiFunction<java.util.List<String>, String[], String[]> b = java.util.List::<String>toArray;
        java.util.function.Supplier<Object[]> c = l::toArray;
    }"#,
        &[
            &format!("Main.java:3: {longer}"),
            &format!("Main.java:4: {longer}"),
            &format!("Main.java:5: {longer}"),
        ],
    );
    stops(
        "    static java.util.function.Supplier<Object[]> of(java.util.List<String> l) { return l::toArray; }\n    static java.util.function.Function<java.util.function.IntFunction<String[]>, String[]> to(java.util.List<String> l) { return l::toArray; }",
        &[],
    );
    // Once, from the class that it is in.
    stops(
        "    static class In {\n        void of(java.util.List<String> list, String[] there) { list.toArray(there); }\n    }",
        &[&format!("Main.java:3: {longer}")],
    );
    stops(
        "    static class Own { String[] toArray(String[] there) { return there; } }\n    static int of(String[] there) { return new Own().toArray(there).length; }",
        &[],
    );
    stops(
        "    static class Odd extends RuntimeException {\n        @Override public boolean equals(Object o) { return true; }\n        @Override public int hashCode() { return 1; }\n    }",
        &["Main.java:2: the exception Main.Odd with a equals of its own"],
    );
    stops(
        "    static class Up { String who() { return \"u\"; } }\n    static class Low extends Up {\n        static int superWho = 1;\n        @Override String who() { return super.who() + ++superWho; }\n    }",
        &["Main.java:3: two functions of Low with the name super_who in Rust"],
    );
    // A pattern in a pattern asks too, unless it is of the type that is there.
    stops(
        r#"    record Box(Object in) { }
    record Full(java.util.ArrayList<String> list, Runnable run, String[] names, Box box) { }
    record Any<T>(T in) { }
    static String of(Object o) {
        if (o instanceof Box(java.util.ArrayList<?> a)) return "a" + a.size();
        if (o instanceof Any<?>(final Runnable r) && r != null) return "r";
        return switch (o) {
            case Box(java.util.LinkedList<?> l) -> "l" + l.size();
            case Box(String[] s) -> "s" + s.length;
            case Full(java.util.ArrayList<String> a, var r, String[] s,
                Box(CharSequence c)) -> "f";
            default -> "";
        };
    }
    static String kept(Object o) {
        return switch (o) {
            case Full(java.util.ArrayList<String> a, Runnable r, String[] s, Box(String t)) -> t;
            case Full(var a, var r, var s, var b) -> "v";
            case Box(Box(Integer i)) -> "i" + i;
            case Box(java.util.List<?> l) -> "l" + l.size();
            case Box(int[] l) -> "n" + l.length;
            case Any<?>(Object in) -> "o" + in;
            default -> "";
        };
    }"#,
        &[
            "Main.java:6: instanceof java.util.ArrayList: the JVM runtime tells List, Set and Map only",
            "Main.java:7: instanceof java.lang.Runnable: the JVM runtime cannot tell whether an object is one",
            "Main.java:9: a case of java.util.LinkedList: the JVM runtime tells List, Set and Map only",
            "Main.java:10: a case of String[]: the JVM runtime cannot tell whether an object is one",
            "Main.java:12: a case of java.lang.CharSequence: the JVM runtime cannot tell whether an object is one",
        ],
    );
    // A cast asks what `instanceof` asks.
    stops(
        r#"    static int of(Object o) {
        CharSequence c = (CharSequence) o;
        Number n = (Number) o;
        return ((Object) c).hashCode() + ((String) o).length() + (Integer) o;
    }"#,
        &[
            "Main.java:3: a cast to java.lang.CharSequence: the JVM runtime cannot tell whether an object is one",
            "Main.java:4: a cast to java.lang.Number: the JVM runtime cannot tell whether an object is one",
        ],
    );
    // Rust ends the program where Java throws these.
    stops(
        r#"    static int deep(int n) {
        try { return deep(n + 1); }
        catch (StackOverflowError e) { return 1; }
        catch (IllegalStateException | OutOfMemoryError e) { return 2; }
        catch (VirtualMachineError e) { return 3; }
        catch (Error e) { return 4; }
    }"#,
        &[
            "Main.java:4: standard library function outside the v1 runtime (java.lang.StackOverflowError)",
            "Main.java:5: standard library function outside the v1 runtime (java.lang.OutOfMemoryError)",
            "Main.java:6: standard library function outside the v1 runtime (java.lang.VirtualMachineError)",
        ],
    );
    // What the runtime asks an exception for has one answer.
    stops(
        "    static class Bad extends RuntimeException {\n        @Override public String getMessage() { return \"x\"; }\n    }\n    static void f() { throw new Bad(); }",
        &["Main.java:2: the exception Main.Bad with a getMessage of its own"],
    );
    stops(
        "    static class A {}\n    static class B implements Comparable<A> {\n        public int compareTo(A a) { return 0; }\n    }\n    static int f() { return new B().compareTo(new A()); }",
        &["Main.java:3: the class Main.B, which is Comparable to another type"],
    );
    // An iterator made of `Words` would not know what `Taken` has.
    stops(
        "    static class Words implements java.util.Iterator<String> {\n        public boolean hasNext() { return true; }\n        public String next() { return \"\"; }\n    }\n    static class Taken extends Words {\n        @Override public void remove() {}\n    }\n    static Words f() { return new Taken(); }",
        &[
            "Main.java:2: the class Main.Words, which has java.util.Iterator.remove only from a class below it",
        ],
    );
    // Its constants have no object to hand on while their fields are made.
    stops(
        "    enum Op {\n        ADD;\n        final int at;\n        Op() { at = ordinal(); }\n    }\n    static int f() { return Op.ADD.at; }",
        &["Main.java:5: a constructor that uses the object it makes, in an enum (Main.Op)"],
    );
    stops(
        "    enum Op {\n        ADD { int uses; int next() { return ++uses; } };\n        abstract int next();\n    }\n    static int f() { return Op.ADD.next(); }",
        &["Main.java:3: a constant of the enum Main.Op with fields of its own"],
    );
    stops(
        "    enum Op {\n        ADD { @Override public String toString() { return \"+\"; } }, SUB;\n    }\n    static String f() { return \"\" + Op.ADD; }",
        &[
            "Main.java:2: an enum constant with a toString() of its own, which the enum does not have",
        ],
    );
    // Java runs it at the first use of a constant, which the rules cannot.
    stops(
        "    enum Op {\n        ADD;\n        static { System.out.println(\"seen\"); }\n    }\n    static Op f() { return Op.ADD; }",
        &[
            "Main.java:2: the static initialiser of the enum Main.Op, which may do more than give its fields their values",
        ],
    );
    stops(
        "    static class Bag<T> {\n        T one;\n    }\n    static class Names extends Bag<String> {}\n    static Bag<String> f() { return new Names(); }",
        &[
            "Main.java:2: the class Main.Names has type arguments of its own for Main.Bag, which has subclasses",
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The name of a type is the JDK's unless the program's own is what Java
/// finds: one of the same package, one around it, or one that is imported.
#[test]
fn a_type_of_another_package_hides_none_of_the_jdk() {
    let dir = tempfile::tempdir().unwrap();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "a/ArrayList.java",
        "package a;\npublic class ArrayList { public static class Vector { } }\n",
    );
    write(
        "a/TreeMap.java",
        "package a;\npublic class TreeMap { boolean f(Object o) { return o instanceof ArrayList; } }\n",
    );
    write(
        "b/Main.java",
        "package b;\nimport java.util.*;\nimport a.TreeMap;\npublic class Main {\n    static class Stack { }\n    static boolean asked(Object o) {\n        return o instanceof ArrayList\n            || o instanceof Vector || o instanceof HashSet;\n    }\n    static boolean kept(Object o) {\n        return o instanceof TreeMap || o instanceof LinkedList || o instanceof Stack || o instanceof a.ArrayList;\n    }\n    public static void main(String[] args) { }\n}\n",
    );
    write(
        "b/LinkedList.java",
        "package b;\nimport a.ArrayList.*;\nclass LinkedList { boolean f(Object o) { return o instanceof Vector || o instanceof Main.Stack; } }\n",
    );
    write(
        "c/Below.java",
        "package c;\nimport a.*;\nclass Below extends a.ArrayList { boolean f(Object o) { return o instanceof Vector || o instanceof ArrayList; } }\nclass Beside { boolean f(Object o) { return o instanceof java.util.Stack; } }\n",
    );
    let only = "the JVM runtime tells List, Set and Map only";
    assert_eq!(
        Made::of(dir.path()).stops(),
        [
            format!("b/Main.java:7: instanceof java.util.ArrayList: {only}"),
            format!("b/Main.java:8: instanceof java.util.HashSet: {only}"),
            format!("b/Main.java:8: instanceof java.util.Vector: {only}"),
            format!("c/Below.java:4: instanceof java.util.Stack: {only}"),
        ]
    );
}

/// The source of a class has that of the classes in it. A name there is what
/// Java finds from the innermost one, and it is asked once.
#[test]
fn a_type_in_a_class_of_a_class_is_the_one_of_the_program() {
    let made = Made::from(
        r#"
import java.util.*;
import java.util.Map.Entry;
public class Main {
    sealed interface Expr {
        record Num(int v) implements Expr { }
        record Late(Expr l, Runnable r) implements Expr { }
        default int eval() {
            return switch (this) {
                case Num n -> n.v();
                case Late(Expr l, Runnable r) -> l.eval();
            };
        }
    }
    static class Table {
        static class Entry {
            String key = "k";
            @Override public boolean equals(Object o) { return o instanceof Entry e && e.key.equals(key); }
            @Override public int hashCode() { return 1; }
        }
        static String key(Object o) { return o instanceof Stack ? "" : ((Entry) o).key; }
    }
    static class Base { static class Item { } }
    static class Low extends Base {
        boolean is(Object o) { return o instanceof Item; }
    }
    static class Solver {
        void one() { record P(int x) { boolean is(Object o) { return o instanceof P; } } } void two() { record P(int x) { boolean is(Object o) { return o instanceof P; } } }
        Object made() {
            return new Object() {
                class Deep { boolean is(Object o) { return o instanceof Deep || o instanceof Vector; } }
            };
        }
    }
    static boolean after(Object o) { return o instanceof Entry; }
    public static void main(String[] args) { }
}
"#,
    );
    let only = "the JVM runtime tells List, Set and Map only";
    assert_eq!(
        made.stops(),
        [
            format!("Main.java:21: instanceof java.util.Stack: {only}"),
            format!("Main.java:31: instanceof java.util.Vector: {only}"),
            format!("Main.java:35: instanceof java.util.Map.Entry: {only}"),
        ]
    );
}

/// What a class does not hand to those below it, and a class of a method
/// outside its block, is not what the name is: Java goes on to the import.
#[test]
fn a_type_that_a_place_does_not_have_is_not_the_one_of_the_name() {
    let made = Made::from(
        r#"
import java.util.*;
public class Main {
    static class Base {
        static class Item { }
        private static class Stack { }
        private static class Vector { }
    }
    static class Low extends Base {
        static boolean is(Object o) { return o instanceof Stack; }
        static class Deep {
            static boolean is(Object o) { return o instanceof Vector; }
            static boolean item(Object o) { return o instanceof Item || o instanceof Main.Low.Item; }
        }
    }
    static class Own {
        private static class Stack { }
        static class In { static boolean is(Object o) { return o instanceof Stack; } }
        static boolean is(Object o) { return o instanceof Stack; }
    }
    static boolean one(Object o) { class ArrayDeque { } return o instanceof ArrayDeque; }
    static boolean two(Object o) { return o instanceof ArrayDeque; }
    static boolean three(Object o) {
        { class LinkedList { } if (o instanceof LinkedList) return true; }
        return o instanceof LinkedList;
    }
    static boolean four(Object o) {
        boolean list = o instanceof ArrayList;
        class ArrayList { boolean is(Object o) { return o instanceof ArrayList; } }
        return list && !new ArrayList().is(o) && !(o instanceof ArrayList);
    }
    public static void main(String[] args) { }
}
"#,
    );
    let only = "the JVM runtime tells List, Set and Map only";
    assert_eq!(
        made.stops(),
        [
            format!("Main.java:10: instanceof java.util.Stack: {only}"),
            format!("Main.java:12: instanceof java.util.Vector: {only}"),
            format!("Main.java:22: instanceof java.util.ArrayDeque: {only}"),
            format!("Main.java:25: instanceof java.util.LinkedList: {only}"),
            format!("Main.java:28: instanceof java.util.ArrayList: {only}"),
        ]
    );
    // Without a modifier it is for the classes of its package.
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [
        (
            "up/Base.java",
            "package up;\npublic class Base {\n    static class Stack { }\n    protected static class Vector { }\n}\n",
        ),
        (
            "up/Beside.java",
            "package up;\nimport java.util.*;\npublic class Beside extends Base {\n    static boolean is(Object o) { return o instanceof Stack; }\n}\n",
        ),
        (
            "low/Main.java",
            "package low;\nimport java.util.*;\npublic class Main extends up.Base {\n    static boolean is(Object o) { return o instanceof Stack; }\n    static boolean has(Object o) { return o instanceof Vector; }\n    public static void main(String[] args) { }\n}\n",
        ),
    ] {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    assert_eq!(
        Made::of(dir.path()).stops(),
        [format!(
            "low/Main.java:4: instanceof java.util.Stack: {only}"
        )]
    );
}

/// `import up.*` leaves out what the file may not name there, so the name is
/// that of the JDK; `import static up.Shapes.Pair` is `Pair` and not `Shapes`.
#[test]
fn a_type_that_an_import_does_not_give_is_not_the_one_of_the_name() {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("up/Stack.java", "package up;\nclass Stack { }\n"),
        ("up/Number.java", "package up;\nclass Number { }\n"),
        (
            "up/Has.java",
            "package up;\npublic class Has {\n    static class Vector { }\n    protected static class LinkedList { }\n    private static class ArrayDeque { }\n    public static class Item { }\n}\n",
        ),
        (
            "up/Shapes.java",
            "package up;\nimport java.util.ArrayList;\npublic record Shapes(ArrayList<String> all) {\n    public record Pair(Object a) { }\n}\n",
        ),
        (
            "up/Names.java",
            "package up;\npublic class Names {\n    public static int Near() { return 1; }\n}\n",
        ),
        (
            "up/Beside.java",
            "package up;\nimport static up.Has.*;\npublic class Beside {\n    static boolean is(Object o) { return o instanceof Stack || o instanceof Vector || o instanceof LinkedList; }\n}\n",
        ),
        ("low/Near.java", "package low;\nclass Near { }\n"),
        (
            "low/Main.java",
            r#"package low;
import java.util.*;
import up.*;
import static up.Has.*;
import static up.Names.Near;
import static up.Shapes.Pair;
public class Main {
    static boolean a(Object o) { return o instanceof Stack; }
    static boolean b(Object o) { return o instanceof Number; }
    static boolean c(Object o) { return o instanceof Vector; }
    static boolean d(Object o) { return o instanceof LinkedList; }
    static boolean e(Object o) { return o instanceof ArrayDeque; }
    static boolean f(Object o) { return o instanceof Pair(ArrayList<?> all); }
    static boolean g(Object o) { return o instanceof Shapes(ArrayList<?> all); }
    static boolean h(Object o) { return o instanceof Item || o instanceof Near || o instanceof Pair(String s); }
    public static void main(String[] args) { System.out.println(Near()); }
}
"#,
        ),
    ] {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let only = "the JVM runtime tells List, Set and Map only";
    assert_eq!(
        Made::of(dir.path()).stops(),
        [
            format!("low/Main.java:8: instanceof java.util.Stack: {only}"),
            "low/Main.java:9: instanceof java.lang.Number: the JVM runtime cannot tell whether an object is one".into(),
            format!("low/Main.java:10: instanceof java.util.Vector: {only}"),
            format!("low/Main.java:11: instanceof java.util.LinkedList: {only}"),
            format!("low/Main.java:12: instanceof java.util.ArrayDeque: {only}"),
            format!("low/Main.java:13: instanceof java.util.ArrayList: {only}"),
        ]
    );
}

/// A class that is written after a `case 1:` is there up to the next label of
/// the same `switch`.
#[test]
fn a_class_of_a_case_ends_with_it() {
    let made = Made::from(
        r#"
import java.util.*;
public class Main {
    static boolean of(int n, Object o) {
        switch (n) {
            case 0:
            case 1:
                class ArrayList { }
                switch (n) { case 0: return o instanceof ArrayList; default: }
                return o instanceof ArrayList;
            case 2: return o instanceof ArrayList;
            case 3:
                record Stack(Object a) { }
                return o instanceof Stack(Vector<?> v);
            default: return o instanceof Stack;
        }
    }
    static boolean next(Object o) {
        switch (o) {
            case Integer i:
                class LinkedList { }
                return o instanceof LinkedList;
            case LinkedList<?> l: return true;
            default: return false;
        }
    }
    static boolean arrow(int n, Object o) {
        return switch (n) {
            case 1 -> { class ArrayList { } yield o instanceof ArrayList; }
            default -> o instanceof ArrayList;
        };
    }
    public static void main(String[] args) { }
}
"#,
    );
    let only = "the JVM runtime tells List, Set and Map only";
    assert_eq!(
        made.stops(),
        [
            format!("Main.java:11: instanceof java.util.ArrayList: {only}"),
            format!("Main.java:14: instanceof java.util.Vector: {only}"),
            format!("Main.java:15: instanceof java.util.Stack: {only}"),
            format!("Main.java:23: a case of java.util.LinkedList: {only}"),
            format!("Main.java:30: instanceof java.util.ArrayList: {only}"),
        ]
    );
}

/// The `->` after a guard is the one of the `case`, and `when` can be the name
/// of the variable before it.
#[test]
fn the_end_of_a_case_is_no_lambda() {
    let made = Made::from(
        r#"
import java.util.*;
public class Main {
    static void none() { }
    static boolean is(Runnable r) { return r != null; }
    static int named(Object o) {
        return switch (o) {
            case ArrayList<?> when -> when.size();
            case LinkedList<?> when when when.isEmpty() -> 1;
            case Runnable when -> 2;
            default -> 3;
        };
    }
    static int guarded(Object o, Object r) {
        return switch (r) {
            case Integer i when null != (Runnable) o -> 1;
            case Long l when null != (Runnable) (o) -> 2;
            case Short s when s > 1 ? o == null : null != (Runnable) o -> 3;
            case Map<?, ?> m when null != (Runnable) o -> 4;
            case Byte b when is((Runnable) () -> { }) -> 5;
            case String s when is((Runnable) Main::none) -> 6;
            default -> { Runnable a = (Runnable) () -> { }; yield 7; }
        };
    }
    static int before(Object o) {
        switch (o) {
            case Integer i when i > 1 ? o == null : i < 5: Runnable a = (Runnable) () -> { }; return 1;
            case List<?> l: Runnable b = (Runnable) () -> { }; return 2;
            default: Runnable c = (Runnable) () -> { }; return 3;
        }
    }
    public static void main(String[] args) { }
}
"#,
    );
    let only = "the JVM runtime tells List, Set and Map only";
    let others = "the JVM runtime cannot tell whether an object is one";
    let cast = |line| format!("Main.java:{line}: a cast to java.lang.Runnable: {others}");
    assert_eq!(
        made.stops(),
        [
            format!("Main.java:8: a case of java.util.ArrayList: {only}"),
            format!("Main.java:9: a case of java.util.LinkedList: {only}"),
            format!("Main.java:10: a case of java.lang.Runnable: {others}"),
            cast(16),
            cast(17),
            cast(18),
            cast(19),
        ]
    );
}

/// Every pattern of a `case` is asked, and `_` has no name after it.
#[test]
fn every_pattern_of_a_case_is_asked() {
    let made = Made::from(
        r#"
import java.util.*;
public class Main {
    record Pair(Object a, Object b) { }
    record Job(String name, Runnable r) { }
    static String of(Object o) {
        return switch (o) {
            case Pair(_, ArrayList<?> a) -> "list " + a.size();
            case Pair(Pair(_, _), _) -> "pair";
            case Job(_, Runnable r) -> "job";
            case Integer _, LinkedList<?> _ -> "either";
            case String _, Job _ when o == null -> "never";
            default -> "";
        };
    }
    static int constants(String s, int i) {
        switch (i) { case 1, 2: return 1; default: }
        return switch (s) { case "a", "b" -> 1; case "c" -> 2; default -> 3; };
    }
    public static void main(String[] args) { }
}
"#,
    );
    let only = "the JVM runtime tells List, Set and Map only";
    assert_eq!(
        made.stops(),
        [
            format!("Main.java:8: a case of java.util.ArrayList: {only}"),
            format!("Main.java:11: a case of java.util.LinkedList: {only}"),
        ]
    );
}

/// `A(o -> ..) { .. }`: the arguments are code of the enum, not of the class
/// that the constant has for its body.
#[test]
fn the_arguments_of_a_constant_are_not_in_its_body() {
    let made = Made::from(
        r#"
import java.util.*;
import java.util.function.Predicate;
public class Main {
    enum Op {
        A(o -> o instanceof ArrayDeque) {
            class ArrayDeque { }
            @Override boolean is(Object o) { return o instanceof ArrayDeque; }
        },
        B(new Predicate<>() { class Stack { } public boolean test(Object o) { return o instanceof Stack || o instanceof Vector; } }) {
            class Vector { }
            @Override boolean is(Object o) { return o instanceof Vector || o instanceof LinkedList; }
        };
        final Predicate<Object> first;
        Op(Predicate<Object> first) { this.first = first; }
        abstract boolean is(Object o);
    }
    public static void main(String[] args) { }
}
"#,
    );
    let only = "the JVM runtime tells List, Set and Map only";
    assert_eq!(
        made.stops(),
        [
            format!("Main.java:6: instanceof java.util.ArrayDeque: {only}"),
            format!("Main.java:10: instanceof java.util.Vector: {only}"),
            format!("Main.java:12: instanceof java.util.LinkedList: {only}"),
        ]
    );
}

/// A lambda in the arguments of a call is not what the cast is of.
#[test]
fn a_cast_of_a_call_that_gets_a_lambda_is_asked() {
    let made = Made::from(
        r#"
public class Main {
    static class Job implements Runnable { public void run() { } }
    static Object pick(Object o, Runnable r) { return o; }
    static void none() { }
    static void casts(Object o) {
        Runnable a = (Runnable) pick(o, () -> { });
        Runnable b = (Runnable) (() -> { });
        Runnable c = (Runnable) new Job()::run;
        Runnable d = (Runnable) ((Runnable) (Main::none));
        Runnable e = (Runnable) (pick(o, Main::none));
        Runnable f = (Runnable) (new Job())::run;
        java.util.function.IntUnaryOperator g = (java.util.function.IntUnaryOperator) x -> x + 1;
        java.util.function.IntBinaryOperator h = (java.util.function.IntBinaryOperator) (x, y) -> x + y;
    }
    public static void main(String[] args) { }
}
"#,
    );
    let others = "the JVM runtime cannot tell whether an object is one";
    assert_eq!(
        made.stops(),
        [7, 11].map(|line| format!("Main.java:{line}: a cast to java.lang.Runnable: {others}"))
    );
}

/// A class without fields and methods has a constructor to call when the code
/// makes one, however its name is written.
#[test]
fn a_class_that_is_made_with_type_arguments_has_its_constructor() {
    let made = Made::good(
        r#"
import java.util.function.Supplier;
public class Main {
    static class Outer<T> {
        class Inner { Inner() { System.out.println("inner"); } }
        void make() { new Outer<T>.Inner(); }
    }
    static class Kept<T> { Kept() { System.out.println("kept"); } }
    static class Given { <T> Given() { System.out.println("given"); } }
    static class Names { static int one() { return 1; } }
    public static void main(String[] args) {
        new Outer<String>().make();
        Supplier<?> kept = Kept<String>::new;
        kept.get();
        new <String>Given();
        System.out.println(Names.one());
    }
}
"#,
    );
    for id in ["Inner::new", "Kept::new", "Given::new"] {
        assert!(made.slot(id).rule_body.is_none(), "{id}");
    }
    assert!(!made.open().contains(&"Names::new"));
}

/// What says that a constant is one is the compiler: NaN and the infinities
/// by whatever name or sum, and not a `Double.NaN` of the program.
#[test]
fn a_constant_that_is_no_number_has_its_value() {
    let made = Made::good(
        r#"
public class Main {
    static final double NONE = Double.NaN;
    static abstract class Shape {
        Shape() { System.out.println(seen()); }
        abstract String seen();
    }
    static class Far extends Shape {
        final double gap = NONE;
        final double held = Double.NaN;
        String seen() { return gap + " " + held; }
    }
    static class Own {
        static class Double { static final double NaN = two(); }
        static double two() { return 2.0; }
        static class Near extends Shape {
            final double held = Double.NaN;
            String seen() { return "near " + held; }
        }
    }
    public static void main(String[] args) {
        new Far();
        System.out.println(new Own.Near().seen());
    }
}
"#,
    );
    made.has(&[
        "            gap: jvm::Field::new(f64::NAN),\n            held: jvm::Field::new(f64::NAN),\n",
        // Java prints `near 0.0`, and then `near 2.0`.
        "            held: jvm::Field::new(0.0),\n",
    ]);
    // These have no name to find in the source.
    let made = Made::good(
        "public class Main {\n    static final double HUGE = Double.MAX_VALUE * 2;\n    static final double GAP = HUGE - HUGE;\n    static final float LOW = -1f / 0;\n    public static void main(String[] args) { System.out.println(HUGE + GAP + LOW); }\n}\n",
    );
    made.has(&[
        "    pub const HUGE: f64 = f64::INFINITY;\n    pub const GAP: f64 = f64::NAN;\n    pub const LOW: f32 = f32::NEG_INFINITY;\n",
    ]);
}

/// Null in an `Object` has two forms in the runtime, and the prompt says how
/// to ask for both.
#[test]
fn code_that_asks_an_object_for_null_is_told_how() {
    let source = |more: &str| {
        format!(
            r#"
public class Main {{
    {more}
    static String local(String s) {{ Object o = s; if (o == null) return "none"; return "some"; }}
    static String text(String s) {{ return s == null ? "none" : s; }}
    static String plain(String s) {{ return s; }}
    @Override public boolean equals(Object o) {{ return o != null; }}
    @Override public int hashCode() {{ return 1; }}
    public static void main(String[] args) {{ System.out.println(local(null) + local("b") + text(null) + plain("a")); }}
}}
"#
        )
    };
    let told = |made: &Made| -> Vec<String> {
        let ask = |h: &String| h.starts_with("An `Object` (`jvm::V`) can be null as `None` and as");
        let slots = made.skeleton.slots.iter();
        let told = slots.filter(|s| s.hints.iter().any(ask));
        told.map(|s| s.name.clone()).collect()
    };
    let made = Made::good(&source(""));
    assert_eq!(told(&made), ["local", "equals"]);
    // The code that it ends with is right for a parameter, which is a
    // reference, and for a variable.
    let hints = &made.slot("Main::local").hints;
    let hint = hints.iter().find(|h| h.contains("make one of an `Option`"));
    let make = hint.unwrap().rsplit('`').nth(1).unwrap();
    let local = format!(
        "let o = {{ let x = s; {make} }};
let x = s.clone();
let same = {make};
assert_eq!(jvm::Object::is_null(&o), jvm::Object::is_null(&same));
if jvm::Object::is_null(&o) {{ \"none\".into() }} else {{ \"some\".into() }}"
    );
    let printed = made.runs(&[
        ("Main::local", &local),
        ("Main::text", "s.clone().unwrap_or_else(|| \"none\".into())"),
        ("Main::plain", "s.clone()"),
        ("Main::equals", "!jvm::Object::is_null(o)"),
        ("Main::hash_code", "1"),
        (
            "Main::main",
            "jvm::system::out_println(&jvm::concat!(Main::local(&None), Main::local(&Some(\"b\".into())), Main::text(&None), Main::plain(&\"a\".into())));",
        ),
    ]);
    assert_eq!(printed, "nonesomenonea\n");
    // Code can have the field without the word.
    assert_eq!(
        told(&Made::good(&source("static Object kept;"))),
        ["local", "text", "equals", "main"]
    );
}

/// Every type with others below it is an enum of all of them, and each is
/// made into those above it: in a line of `n` classes that is `n * n * n`
/// lines (200 of them, 5 KB of Java, took 139 MB).
#[test]
fn a_long_line_of_classes_stops() {
    let line = |above: usize| {
        let below: String = (1..=above)
            .map(|i| format!("    static class C{i} extends C{} {{}}\n", i - 1))
            .collect();
        Made::from(&format!(
            "public class Main {{\n    static class C0 {{}}\n{below}    public static void main(String[] args) {{ new C{above}(); }}\n}}\n"
        ))
    };
    assert_eq!(line(25).stops(), [] as [&str; 0]);
    let made = line(200);
    assert_eq!(
        made.stops(),
        ["Main.java:28: the type Main.C26, which has more than 25 types of the program above it"]
    );
    let written = made.file("main_java").len();
    assert!(written < 10_000, "{written} bytes");
}

/// Whether a class has to be initialised is asked by each of its static
/// methods, and answered by looking at each of its static fields. Four times
/// the fields and methods take less than eight times as long (they took 47
/// times as long).
#[test]
fn static_fields_and_methods_take_time_in_proportion() {
    let program = |count: usize| {
        let body: String = (0..count)
            .map(|i| {
                format!("    static int f{i} = {i};\n    static int g{i}() {{ return f{i}; }}\n")
            })
            .collect();
        let source = format!(
            "public class Main {{\n    static class Many {{\n{body}    static {{ System.out.println(f1); }}\n    }}\n    public static void main(String[] args) {{ Many.g0(); }}\n}}\n"
        );
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Main.java"), source).unwrap();
        extract_java(dir.path()).unwrap()
    };
    let programs = [program(250), program(1000)];
    let mut took = [f64::MAX; 2];
    for _ in 0..5 {
        for (program, fastest) in programs.iter().zip(&mut took) {
            let started = Instant::now();
            let made = skeleton::generate(program, "probe");
            *fastest = fastest.min(started.elapsed().as_secs_f64());
            let guarded = made.slots.iter().filter(|s| s.name.ends_with("_body"));
            assert_eq!(guarded.count() * 4 + 3, made.slots.len());
        }
        if took[1] < 8.0 * took[0] {
            return;
        }
    }
    panic!("{took:?}");
}

/// Four times as many methods whose names are one, and records in a line, take
/// less than eight times as long.
#[test]
fn names_and_records_take_time_in_proportion() {
    let program = |body: String| {
        let dir = tempfile::tempdir().unwrap();
        let source = format!(
            "public class Main {{\n{body}    public static void main(String[] args) {{ }}\n}}\n"
        );
        fs::write(dir.path().join("Main.java"), source).unwrap();
        extract_java(dir.path()).unwrap()
    };
    // `f(C1.X)` and `f(C2.X)` are `f_x` and `f_x2`.
    let names = |count: usize| {
        let one = |i| {
            format!(
                "    static class C{i} {{ static class X {{ }} }}\n    static void f(C{i}.X x) {{ }}\n"
            )
        };
        program((0..count).map(one).collect())
    };
    let records = |count: usize| {
        let one = |i| format!("    record R{i}(R{} in) {{ }}\n", i - 1);
        program(format!(
            "    record R0(int x) {{ }}\n{}",
            (1..count).map(one).collect::<String>()
        ))
    };
    for programs in [[names(400), names(1600)], [records(500), records(2000)]] {
        let mut took = [f64::MAX; 2];
        for _ in 0..5 {
            for (program, fastest) in programs.iter().zip(&mut took) {
                let started = Instant::now();
                let made = skeleton::generate(program, "probe");
                *fastest = fastest.min(started.elapsed().as_secs_f64());
                assert!(!made.slots.is_empty());
            }
            if took[1] < 8.0 * took[0] {
                break;
            }
        }
        assert!(took[1] < 8.0 * took[0], "{took:?}");
    }
}

/// Interfaces that meet again at each of nine steps are gone past once: four
/// ways at each are a quarter of a million. `javac` goes all of them, so more
/// steps take it long.
#[test]
fn interfaces_that_meet_again_are_walked_once() {
    let steps = |count: usize| {
        let mut body = String::from("    interface I0 { int f(); }\n");
        for i in 1..=count {
            for way in ["A", "B", "C", "D"] {
                body += &format!("    interface {way}{i} extends I{} {{ }}\n", i - 1);
            }
            body += &format!("    interface I{i} extends A{i}, B{i}, C{i}, D{i} {{ }}\n");
        }
        Made::from(&format!(
            "public class Main {{\n{body}    record Low(int f) implements I{count} {{ }}\n    public static void main(String[] args) {{ new Low(1).f(); }}\n}}\n"
        ))
    };
    let took = |count: usize| {
        let program = steps(count).program;
        let once = || {
            let started = Instant::now();
            assert!(!skeleton::generate(&program, "probe").slots.is_empty());
            started.elapsed().as_secs_f64()
        };
        (0..3).map(|_| once()).fold(f64::MAX, f64::min)
    };
    let took = [took(5), took(9)];
    assert!(took[1] < 15.0 * took[0], "{took:?}");
}

/// Whether a name is always that of an array is found once: a cast of each
/// of four times as many takes less than eight times as long.
#[test]
fn casts_of_arrays_take_time_in_proportion() {
    let program = |count: usize| {
        let body: String = (0..count)
            .map(|i| {
                format!(
                    "        Object[] a{i} = names;\n        String[] b{i} = (String[]) a{i};\n"
                )
            })
            .collect();
        let source = format!(
            "public class Main {{\n    static void f(String[] names) {{\n{body}    }}\n    public static void main(String[] args) {{ f(args); }}\n}}\n"
        );
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Main.java"), source).unwrap();
        extract_java(dir.path()).unwrap()
    };
    let programs = [program(500), program(2000)];
    let mut took = [f64::MAX; 2];
    for _ in 0..5 {
        for (program, fastest) in programs.iter().zip(&mut took) {
            let started = Instant::now();
            assert_eq!(skeleton::java_outside(program), []);
            *fastest = fastest.min(started.elapsed().as_secs_f64());
        }
        if took[1] < 8.0 * took[0] {
            return;
        }
    }
    panic!("{took:?}");
}

/// The line beside a reason is cut where the frontend cuts it.
#[test]
fn a_long_line_is_shown_by_its_start() {
    let long = "\u{d55c}".repeat(200);
    let made = Made::from(&format!(
        "public class Main {{\n    static class A {{}}\n    static class B implements Comparable<A> {{ public int compareTo(A a) {{ return \"{long}\".length(); }} }}\n    static double f(double x) {{ return Math.sin(x) + \"{long}\".length(); }}\n    static int g() {{ return new B().compareTo(new A()); }}\n    public static void main(String[] args) {{}}\n}}\n"
    ));
    let own = skeleton::java_outside(&made.program);
    let shown: Vec<(u32, usize, bool)> = own
        .iter()
        .map(|u| {
            (
                u.line,
                u.excerpt.chars().count(),
                u.excerpt.starts_with("static "),
            )
        })
        .collect();
    assert_eq!(shown, [(3, 120, true), (4, 120, true)]);
}

/// `System.in` and those that read from it or from a text are what the table
/// says they are. The standard input is empty here.
#[test]
fn what_reads_the_input_runs() {
    let made = Made::good(
        r#"
import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.Reader;
import java.io.StringReader;
import java.util.Scanner;
public class Main {
    static int sum(String text) {
        Scanner in = new Scanner(text);
        int all = 0;
        while (in.hasNextInt()) all += in.nextInt();
        return all;
    }
    static String last(Reader from) throws IOException {
        BufferedReader in = new BufferedReader(from, 4);
        String last = "none";
        for (String line = in.readLine(); line != null; line = in.readLine()) last = line;
        return last;
    }
    public static void main(String[] args) throws IOException {
        System.out.println(sum("1 20\n300 x 4") + last(new StringReader("a\nlonger")));
        System.out.println(last(new InputStreamReader(System.in)));
        System.out.write('w');
        System.out.println(new char[] {'o', 'k'});
    }
}
"#,
    );
    let printed = made.runs(&[
        (
            "Main::main",
            r#"jvm::system::out_println(&jvm::concat!(Main::sum(&"1 20\n300 x 4".into()), Main::last(&jvm::StringReader::new("a\nlonger"))?));
jvm::system::out_println(&Main::last(&jvm::InputStreamReader::new(jvm::system::input()))?);
jvm::system::out().write('w' as i32);
jvm::system::out_println_chars(&jvm::Array::from(vec!['o' as u16, 'k' as u16]));
Ok(())"#,
        ),
        (
            "Main::sum",
            r#"let scanner = jvm::Scanner::from_text(text);
let mut all = 0;
while scanner.has_next_int() {
    all += scanner.next_int().or_throw();
}
all"#,
        ),
        (
            "Main::last",
            r#"let reader = jvm::BufferedReader::with_size(from.clone(), 4)?;
let mut last: jvm::JString = "none".into();
while let Some(line) = reader.read_line()? {
    last = line;
}
Ok(last)"#,
        ),
    ]);
    assert_eq!(printed, "321longer\nnone\nwok\n");
}

/// The two readers of the standard input, with nothing, a last line without
/// an end, and what is not a number. A second `Scanner` finds what the first
/// has left: nothing, for that one reads ahead.
#[test]
fn a_scanner_reads_what_java_reads() {
    let made = Made::good(
        r#"
import java.util.InputMismatchException;
import java.util.NoSuchElementException;
import java.util.Scanner;
public class Main {
    static String line(Scanner in) {
        try {
            return "[" + in.nextLine() + "]";
        } catch (NoSuchElementException e) {
            return e.getMessage();
        }
    }
    static String number(Scanner in) {
        try {
            return "" + in.nextInt();
        } catch (InputMismatchException e) {
            return "no " + e.getMessage() + ", but " + in.next();
        } catch (NoSuchElementException e) {
            return "nothing: " + e.getMessage();
        }
    }
    public static void main(String[] args) {
        Scanner in = new Scanner(System.in);
        System.out.println(number(in) + line(in) + line(new Scanner(System.in)) + line(in));
        while (in.hasNext()) System.out.println(number(in));
        System.out.println(number(in) + " " + in.hasNextLine());
    }
}
"#,
    );
    let built = made.built(&[
        (
            "Main::line",
            r#"match jvm::attempt(|| Ok(jvm::concat!("[", r#in.next_line()?, "]"))) {
    Ok(text) => Some(text),
    Err(e) if e.is_instance("java.util.NoSuchElementException") => e.get_message(),
    Err(e) => Err(e).or_throw(),
}"#,
        ),
        (
            "Main::number",
            r#"match r#in.next_int() {
    Ok(n) => jvm::concat!("", n),
    Err(e) if e.is_instance("java.util.InputMismatchException") => {
        jvm::concat!("no ", e.get_message(), ", but ", r#in.next().or_throw())
    }
    Err(e) if e.is_instance("java.util.NoSuchElementException") => {
        jvm::concat!("nothing: ", e.get_message())
    }
    Err(e) => Err(e).or_throw(),
}"#,
        ),
        (
            "Main::main",
            r#"let first = jvm::Scanner::new(jvm::system::input());
let second = || jvm::Scanner::new(jvm::system::input());
jvm::system::out_println(&jvm::concat!(Main::number(&first), Main::line(&first), Main::line(&second()), Main::line(&first)));
while first.has_next() {
    jvm::system::out_println(&Main::number(&first));
}
jvm::system::out_println(&jvm::concat!(Main::number(&first), " ", first.has_next_line()));"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(
        built.prints("2 x\nAda\n3 four 5"),
        "2[ x]No line found[Ada]\n3\nno null, but four\n5\nnothing: null false\n"
    );
    assert_eq!(
        built.prints(""),
        "nothing: nullNo line foundNo line foundNo line found\nnothing: null false\n"
    );
}

#[test]
fn a_reader_reads_the_lines_that_java_reads() {
    let made = Made::good(
        r#"
import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
public class Main {
    public static void main(String[] args) throws IOException {
        try (BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8))) {
            String line;
            int count = 0;
            while ((line = in.readLine()) != null) System.out.printf("%d:%s (%d)%n", ++count, line, line.length());
            System.out.println(count + " " + in.readLine() + " " + in.read());
        }
    }
}
"#,
    );
    let built = made.built(&[(
        "Main::main",
        r#"let lines = jvm::BufferedReader::new(jvm::InputStreamReader::new(jvm::system::input()));
let done = jvm::attempt(|| {
    let mut count = 0;
    while let Some(line) = lines.read_line()? {
        count += 1;
        jvm::printf!("%d:%s (%d)%n", count, line, line.length())?;
    }
    jvm::system::out_println(&jvm::concat!(count, " ", lines.read_line()?, " ", lines.read()?));
    Ok(())
});
let closed = lines.close();
done.and(closed)"#,
    )]);
    // What Java 25 prints.
    assert_eq!(
        built.prints("2 x\nAda\n3 four 5"),
        "1:2 x (3)\n2:Ada (3)\n3:3 four 5 (8)\n3 null -1\n"
    );
    assert_eq!(built.prints(""), "0 null -1\n");
    assert_eq!(built.prints("7"), "1:7 (1)\n1 null -1\n");
    assert_eq!(
        built.prints("1\n\n x\r\n"),
        "1:1 (1)\n2: (0)\n3: x (2)\n3 null -1\n"
    );
}

/// Written, added to, read again and not there; and the text that a writer
/// still has when nobody closes it, which is lost.
#[test]
fn what_is_written_to_a_file_is_what_java_writes() {
    let made = Made::good(
        r#"
import java.io.BufferedReader;
import java.io.BufferedWriter;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileReader;
import java.io.FileWriter;
import java.io.IOException;
import java.io.PrintWriter;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.nio.file.StandardOpenOption;
import java.util.List;
import java.util.Scanner;
public class Main {
    static void save(String name, List<String> lines, boolean more) throws IOException {
        try (BufferedWriter out = new BufferedWriter(new FileWriter(name, more))) {
            for (String line : lines) {
                out.write(line);
                out.newLine();
            }
        }
    }
    static int show(File file) throws IOException {
        int count = 0;
        try (BufferedReader in = new BufferedReader(new FileReader(file))) {
            String line;
            while ((line = in.readLine()) != null) {
                System.out.println(line);
                count++;
            }
        }
        return count;
    }
    static void lost(String name) throws FileNotFoundException {
        PrintWriter out = new PrintWriter(name);
        out.println("never seen");
    }
    static String why(String name) {
        try {
            return "" + show(new File(name));
        } catch (FileNotFoundException e) {
            return "not found: " + e.getMessage();
        } catch (IOException e) {
            return "other: " + e;
        }
    }
    static String whyNot(Path path) {
        try {
            return Files.readString(path);
        } catch (NoSuchFileException e) {
            return e.getFile() + "/" + e.getReason() + "/" + e;
        } catch (IOException e) {
            return "other: " + e;
        }
    }
    public static void main(String[] args) throws IOException {
        save("a.txt", List.of("one", "두 줄"), false);
        save("a.txt", List.of("three"), true);
        File file = new File("a.txt");
        System.out.println(show(file) + " " + file.length() + " " + "abcd".length());
        save("a.txt", List.of("over"), false);
        System.out.println(why("a.txt") + why("none.txt") + why("."));
        lost("lost.txt");
        System.out.println(new File("lost.txt").exists() + " " + new File("lost.txt").length());
        Path path = Paths.get("b.txt");
        System.out.println(whyNot(path));
        Files.writeString(path, "x 1\n");
        Files.writeString(path, "y 2\n", StandardOpenOption.APPEND);
        Files.write(path, List.of("z", "3"), StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        System.out.println(Files.readAllLines(path) + " " + Files.size(path));
        try (Scanner in = new Scanner(path)) {
            in.next();
            System.out.println(in.nextInt());
        }
        try {
            Files.writeString(Path.of("c.txt"), "c", StandardOpenOption.APPEND);
        } catch (NoSuchFileException e) {
            System.out.println(e.getMessage() + " " + Files.exists(Path.of("c.txt")));
        }
    }
}
"#,
    );
    // The names that the source does not show are told, to the functions that
    // use them.
    assert_eq!(
        made.told("Main::save"),
        [
            "`new FileWriter(name, append)` is `jvm::FileWriter::rt_open_with(name, append)?`, a `jvm::Writer`.",
            "`write(text)` with a `String` is `write_text(text)`.",
        ]
    );
    assert_eq!(
        made.told("Main::show"),
        ["`new FileReader(name)` is `jvm::FileReader::open(name)?`, a `jvm::Reader`."]
    );
    assert_eq!(
        made.told("Main::lost"),
        [
            "`new PrintWriter(name)` with a `String` or a `File` is `jvm::PrintWriter::rt_open(name)?`."
        ]
    );
    assert_eq!(made.told("Main::why"), [] as [&str; 0]);
    let built = made.built(&[
        (
            "Main::save",
            r#"let out = jvm::BufferedWriter::new(jvm::FileWriter::rt_open_with(name, more)?);
let done = jvm::attempt(|| {
    for line in lines {
        out.write_text(line)?;
        out.new_line()?;
    }
    Ok(())
});
let closed = out.close();
done.and(closed)"#,
        ),
        (
            "Main::show",
            r#"let lines = jvm::BufferedReader::new(jvm::FileReader::open(file)?);
let done = jvm::attempt(|| {
    let mut count = 0;
    while let Some(line) = lines.read_line()? {
        jvm::system::out_println(&line);
        count += 1;
    }
    Ok(count)
});
let closed = lines.close();
done.and_then(|count| closed.map(|()| count))"#,
        ),
        (
            "Main::lost",
            r#"let out = jvm::PrintWriter::rt_open(name)?;
out.println("never seen");
Ok(())"#,
        ),
        (
            "Main::why",
            r#"match jvm::attempt(|| Main::show(&jvm::File::new(name))) {
    Ok(count) => jvm::concat!("", count),
    Err(e) if e.is_instance("java.io.FileNotFoundException") => {
        jvm::concat!("not found: ", e.get_message())
    }
    Err(e) if e.is_instance("java.io.IOException") => jvm::concat!("other: ", e),
    Err(e) => Err(e).or_throw(),
}"#,
        ),
        (
            "Main::why_not",
            r#"match jvm::attempt(|| jvm::files::read_string(path)) {
    Ok(text) => text,
    Err(e) if e.is_instance("java.nio.file.NoSuchFileException") => {
        jvm::concat!(e.get_file(), "/", e.get_reason(), "/", e)
    }
    Err(e) if e.is_instance("java.io.IOException") => jvm::concat!("other: ", e),
    Err(e) => Err(e).or_throw(),
}"#,
        ),
        (
            "Main::main",
            r#"use crate::jvm::StandardOpenOption::{Append, Create};
use crate::jvm::{files, system};
let list = |lines: &[&str]| jvm::List::of(lines.iter().map(|line| jvm::JString::from(*line)));
Main::save(&"a.txt".into(), &list(&["one", "두 줄"]), false)?;
Main::save(&"a.txt".into(), &list(&["three"]), true)?;
let file = jvm::File::new("a.txt");
system::out_println(&jvm::concat!(Main::show(&file)?, " ", file.file_length(), " ", 4));
Main::save(&"a.txt".into(), &list(&["over"]), false)?;
system::out_println(&jvm::concat!(Main::why(&"a.txt".into()), Main::why(&"none.txt".into()), Main::why(&".".into())));
Main::lost(&"lost.txt".into())?;
system::out_println(&jvm::concat!(jvm::File::new("lost.txt").exists(), " ", jvm::File::new("lost.txt").file_length()));
let path = jvm::Path::of("b.txt", &[])?;
system::out_println(&Main::why_not(&path));
files::rt_write_string(&path, "x 1\n", &[])?;
files::rt_write_string(&path, "y 2\n", &[Append])?;
files::rt_write_lines(&path, &list(&["z", "3"]), &[Create, Append])?;
system::out_println(&jvm::concat!(files::read_all_lines(&path)?, " ", files::size(&path)?));
let scanner = jvm::Scanner::from_file(&path)?;
scanner.next()?;
system::out_println(&scanner.next_int()?);
scanner.close();
let none = jvm::Path::of("c.txt", &[])?;
match files::rt_write_string(&none, "c", &[Append]) {
    Ok(_) => {}
    Err(e) if e.is_instance("java.nio.file.NoSuchFileException") => {
        system::out_println(&jvm::concat!(e.get_message(), " ", files::exists(&none)));
    }
    Err(e) => return Err(e),
}
Ok(())"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(
        built.prints(""),
        "one\n두 줄\nthree\n3 18 4\nover\n1not found: none.txt (No such file or directory)not found: . (Is a directory)\ntrue 0\nb.txt/null/java.nio.file.NoSuchFileException: b.txt\n[x 1, y 2, z, 3] 12\n1\nc.txt false\n"
    );
}

/// The rules put the name of a type or of a constant before that of its
/// method, where the object decides which code runs.
#[test]
fn no_name_that_the_rules_put_together_starts_as_what_changes_files_does() {
    let made = Made::good(
        r#"
public class Main {
    static class Rt {
        int write(int n) { return n; }
        int mkdir() { return 7; }
    }
    static class Loud extends Rt {
        @Override int write(int n) { return super.write(n) + 1; }
    }
    enum Mode {
        RT { @Override int open() { return 2; } },
        OFF;
        int open() { return 0; }
    }
    public static void main(String[] args) {
        Rt loud = new Loud();
        System.out.println(new Rt().write(3) + " " + loud.write(3) + " " + loud.mkdir());
        System.out.println(Mode.RT.open() + " " + Mode.OFF.open());
    }
}
"#,
    );
    let named = |s: &&Slot| skeleton::RUNTIME_JVM_WRITES.contains(&s.name.as_str());
    let same: Vec<&str> = made
        .skeleton
        .slots
        .iter()
        .filter(named)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(same, [] as [&str; 0]);
    let built = made.built(&[
        ("Rt::n_rt_write", "n"),
        ("Rt::mkdir", "7"),
        ("Loud::write", "self.super_write(n) + 1"),
        ("Mode::n_rt_open", "2"),
        ("Mode::mode_open", "0"),
        (
            "Main::main",
            r#"let loud: Rt = Loud::new().into();
jvm::system::out_println(&jvm::concat!(Rt::new().write(3), " ", loud.write(3), " ", loud.mkdir()));
jvm::system::out_println(&jvm::concat!(Mode::Rt.open(), " ", Mode::Off.open()));"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(built.prints(""), "3 4 7\n2 0\n");
}

/// What makes files in the initialiser of a field or in a block is told
/// where its source is: in each constructor that runs it.
#[test]
fn a_constructor_has_the_writes_of_the_fields_and_blocks_it_runs() {
    let made = Made::good(
        r#"
import java.io.*;

public class Main {
    static class Log {
        private final PrintWriter out = new PrintWriter("log.txt");
        Log() throws IOException {}
        void done() {
            out.println("log");
            out.close();
        }
    }

    static class Three {
        final PrintWriter out = new PrintWriter("three.txt");
        final String name;
        {
            new File("three").mkdir();
        }
        Three(String name) throws IOException {
            this.name = name;
            new FileWriter(name).close();
        }
        Three() throws IOException {
            this("own.txt");
            new File("late").mkdirs();
        }
        void done() {
            out.print(name);
            out.close();
        }
    }

    static abstract class Seen {
        static Seen last;
        Seen() {
            last = this;
        }
        abstract int size();
    }

    static class Known extends Seen {
        final int size = 3;
        final boolean made = new File("known").mkdir();
        Known() throws IOException {
            new FileOutputStream("known/a.bin").close();
        }
        Known(int more) throws IOException {
            this();
        }
        int size() {
            return size;
        }
    }

    static class Quiet {
        final boolean made = new File("quiet").mkdir();
    }

    static class Lost extends RuntimeException {
        final boolean made = new File("lost").mkdir();
        Lost(String why) {
            super(why);
        }
    }

    interface Job {
        boolean run() throws IOException;
    }

    static class Later {
        final Job job = () -> new File("later").mkdir();
    }

    static Job job() {
        return new Job() {
            final boolean first = new File("job").mkdir();
            public boolean run() throws IOException {
                new FileWriter("job/b.txt").close();
                return first;
            }
        };
    }

    static String all(String... names) {
        StringBuilder all = new StringBuilder();
        for (String name : names) {
            File file = new File(name);
            all.append(file.isDirectory() ? "folder" : file.exists() ? "" + file.length() : "none").append(' ');
        }
        return all.toString();
    }

    public static void main(String[] args) throws IOException {
        new Log().done();
        new Three().done();
        System.out.println(new Known(1).made + " " + new Known().made + " " + (Seen.last.size() + 1));
        System.out.println(new Quiet().made + " " + new Lost("why").made);
        System.out.println(new Later().job.run() + " " + job().run());
        System.out.println(all("log.txt", "three.txt", "three", "own.txt", "late", "known", "known/a.bin"));
        System.out.println(all("quiet", "lost", "later", "job", "job/b.txt", "more"));
    }
}
"#,
    );
    let writes = |id: &str| -> Vec<&str> {
        let slot = made.slot(id);
        assert_eq!(slot.writes_files, !slot.file_modes.is_empty(), "{id}");
        slot.file_modes.iter().map(|m| m.call.as_str()).collect()
    };
    const PRINT: &str = "java.io.PrintWriter.new(String)";
    const WRITER: &str = "java.io.FileWriter.new(String)";
    const STREAM: &str = "java.io.FileOutputStream.new(String)";
    const MKDIR: &str = "java.io.File.mkdir()";
    const NONE: [&str; 0] = [];
    assert_eq!(writes("Log::new"), [PRINT]);
    assert_eq!(writes("Three::new_string"), [PRINT, MKDIR, WRITER]);
    // `this(..)` runs them.
    assert_eq!(writes("Three::new"), ["java.io.File.mkdirs()"]);
    assert_eq!(writes("Known::construct"), [MKDIR, STREAM]);
    assert_eq!(writes("Known::construct_int"), NONE);
    assert_eq!(writes("Quiet::new"), [MKDIR]);
    assert_eq!(writes("Lost::new"), [MKDIR]);
    assert_eq!(writes("Later::new"), [MKDIR]);
    assert!(made.slot("Later::new").file_modes[0].in_function_literal);
    // A class in a method has its own.
    assert_eq!(writes("Job1::new"), [MKDIR]);
    assert_eq!(writes("Job1::run"), [WRITER]);
    assert_eq!(writes("Main::job"), NONE);
    assert_eq!(writes("Log::done"), NONE);
    let built = made.built(&[
        (
            "Log::new",
            r#"Ok(Log(Rc::new(LogFields { out: jvm::PrintWriter::rt_open("log.txt")? })))"#,
        ),
        ("Log::done", "self.out.println(\"log\");\nself.out.close();"),
        (
            "Three::new_string",
            r#"let out = jvm::PrintWriter::rt_open("three.txt")?;
jvm::File::new("three").rt_mkdir();
jvm::FileWriter::rt_open(&name)?.close()?;
Ok(Three(Rc::new(ThreeFields { out, name })))"#,
        ),
        (
            "Three::new",
            r#"let made = Three::new_string("own.txt".into())?;
jvm::File::new("late").rt_mkdirs();
Ok(made)"#,
        ),
        (
            "Three::done",
            "self.out.print(&self.name);\nself.out.close();",
        ),
        ("Seen::construct", "Seen::set_last(Some(self.clone()));"),
        (
            "Known::construct",
            r#"Seen::from(self.clone()).construct();
self.made.set(jvm::File::new("known").rt_mkdir());
jvm::FileOutputStream::rt_open("known/a.bin")?.close()"#,
        ),
        ("Known::construct_int", "let _ = more;\nself.construct()"),
        ("Known::size", "self.size.get()"),
        (
            "Quiet::new",
            r#"Quiet(Rc::new(QuietFields { made: jvm::File::new("quiet").rt_mkdir() }))"#,
        ),
        (
            "Lost::new",
            r#"let above = jvm::Throwable::new("java.lang.RuntimeException", why);
Lost::with_super(above, LostFields { made: jvm::File::new("lost").rt_mkdir() })"#,
        ),
        (
            "Later::new",
            r#"let job = Job::from_fn(|| Ok(jvm::File::new("later").rt_mkdir()));
Later(Rc::new(LaterFields { job }))"#,
        ),
        ("Main::job", "Job1::new().into()"),
        (
            "Job1::new",
            r#"Job1(Rc::new(Job1Fields { first: jvm::File::new("job").rt_mkdir() }))"#,
        ),
        (
            "Job1::run",
            r#"jvm::FileWriter::rt_open("job/b.txt")?.close()?;
Ok(self.first)"#,
        ),
        (
            "Main::all",
            r#"let mut all = jvm::concat!("");
for name in names {
    let file = jvm::File::new(name);
    all = match (file.is_directory(), file.exists()) {
        (true, _) => jvm::concat!(all, "folder "),
        (_, true) => jvm::concat!(all, file.file_length(), " "),
        _ => jvm::concat!(all, "none "),
    };
}
all"#,
        ),
        (
            "Main::main",
            r#"Log::new()?.done();
Three::new()?.done();
let (first, second) = (Known::new_int(1)?.made.get(), Known::new()?.made.get());
let size = Seen::last().unwrap().size() + 1;
jvm::system::out_println(&jvm::concat!(first, " ", second, " ", size));
let lost = Lost::new("why".into()).fields.made;
jvm::system::out_println(&jvm::concat!(Quiet::new().made, " ", lost));
let later = Later::new().job.run()?;
jvm::system::out_println(&jvm::concat!(later, " ", Main::job().run()?));
let all = |names: &[&str]| {
    let names: Vec<jvm::JString> = names.iter().map(|n| (*n).into()).collect();
    jvm::system::out_println(&Main::all(&jvm::Array::from(names)));
};
all(&["log.txt", "three.txt", "three", "own.txt", "late", "known", "known/a.bin"]);
all(&["quiet", "lost", "later", "job", "job/b.txt", "more"]);
Ok(())"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(
        built.prints(""),
        "true false 4\ntrue true\ntrue true\n4 7 folder 0 folder folder 0 \nfolder folder folder folder 0 none \n"
    );
}

/// Two names of Java that are one in Rust: the second has a number, and what
/// the rules write uses it.
#[test]
fn a_name_with_a_number_is_that_of_its_own_value() {
    let made = Made::good(
        r#"
public class Main {
    record P(int aB, int a_b) {}
    record Q(int rtOpen, int nRtOpen, String a, String A) {}

    static class Bad extends RuntimeException {
        final int first;
        final int second;
        Bad(int aB, int a_b) {
            super("bad");
            first = aB;
            second = a_b;
        }
    }

    static class Worse extends Bad {
        Worse(int aB, int a_b) {
            super(aB, a_b);
        }
    }

    static class Swapped extends Bad {
        Swapped(int aB, int a_b) {
            super(a_b, aB);
        }
    }

    static class Told extends RuntimeException {
        Told(String why, String Why) {
            super(Why);
        }
    }

    public static void main(String[] args) {
        P p = new P(1, 2);
        Q q = new Q(3, 4, "x", "y");
        System.out.println(p.aB() + " " + p.a_b() + " " + q.rtOpen() + " " + q.nRtOpen() + " " + q.a() + " " + q.A());
        Bad worse = new Worse(7, 8);
        Bad swapped = new Swapped(7, 8);
        System.out.println(worse.first + " " + worse.second + " " + swapped.first + " " + swapped.second);
        System.out.println(new Told("a", "b").getMessage());
    }
}
"#,
    );
    let built = made.built(&[
        (
            "Bad::new",
            r#"let above = jvm::Throwable::new("java.lang.RuntimeException", "bad");
Bad::with_super(above, BadFields { first: a_b, second: a_b2 })"#,
        ),
        (
            "Main::main",
            r#"let p = P::new(1, 2);
let q = Q::new(3, 4, "x".into(), "y".into());
jvm::system::out_println(&jvm::concat!(p.a_b(), " ", p.a_b2(), " ", q.n_rt_open(), " ", q.n_rt_open2(), " ", q.a(), " ", q.a2()));
let worse: Bad = Worse::new(7, 8).into();
let swapped: Bad = Swapped::new(7, 8).into();
jvm::system::out_println(&jvm::concat!(worse.fields.first, " ", worse.fields.second, " ", swapped.fields.first, " ", swapped.fields.second));
jvm::system::out_println(&Told::new("a".into(), "b".into()).get_message());"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(built.prints(""), "1 2 3 4 x y\n7 8 8 7\nb\n");
}

/// The object around a class and the variables of the method around it come
/// before the arguments of a constructor, which can have the same names.
#[test]
fn a_constructor_gets_its_arguments_and_not_what_java_hands_on() {
    let made = Made::good(
        r#"
import java.util.*;

public class Main {
    static List<Seen> made = new ArrayList<>();

    static abstract class Seen {
        Seen() {
            made.add(this);
        }
    }

    static String around(int n) {
        class Box extends Seen {
            final int own;
            Box(int n) {
                own = n * 10;
            }
            public String toString() {
                return own + "/" + n;
            }
        }
        return new Box(7).toString();
    }

    final String name;

    Main(String name) {
        this.name = name;
    }

    class Part extends Seen {
        final String text;
        Part(Main outer) {
            text = outer.name;
        }
        public String toString() {
            return text + " in " + name;
        }
    }

    public static void main(String[] args) {
        System.out.println(around(5));
        System.out.println(new Main("one").new Part(new Main("two")));
        System.out.println(made.size());
    }
}
"#,
    );
    let built = made.built(&[
        ("Main::init_made", "jvm::ArrayList::new()"),
        ("Main::new", "Main(Rc::new(MainFields { name }))"),
        ("Seen::construct", "Main::made().add(self.clone());"),
        (
            "Box2::construct",
            "Seen::from(self.clone()).construct();\nself.own.set(n * 10);",
        ),
        (
            "Box2::to_string",
            r#"jvm::concat!(self.own.get(), "/", self.n)"#,
        ),
        (
            "Part::construct",
            "Seen::from(self.clone()).construct();\nself.text.set(Some(outer.name.clone()));",
        ),
        (
            "Part::to_string",
            r#"jvm::concat!(self.text.get(), " in ", self.outer.name)"#,
        ),
        ("Main::around", "Box2::new(n, 7).to_string()"),
        (
            "Main::main",
            r#"jvm::system::out_println(&Main::around(5));
let part = Part::new(Main::new("one".into()), Main::new("two".into()));
jvm::system::out_println(&part.to_string());
jvm::system::out_println(&Main::made().size());"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(built.prints(""), "70/5\ntwo in one\n2\n");
}

/// A `Path` is an `Iterable` of its names, each a path of one name.
#[test]
fn the_names_of_a_path_go_one_by_one() {
    let made = Made::good(
        r#"
import java.nio.file.*;
import java.util.*;

public class Main {
    static String each(Path path) {
        StringBuilder all = new StringBuilder();
        for (Path name : path) all.append(name).append(name.isAbsolute()).append(' ');
        return all.toString();
    }

    static void first(Path path) {
        path.forEach(name -> {
            if (name.toString().equals("b")) throw new IllegalStateException("at " + name);
            System.out.print(name + ";");
        });
    }

    static Iterator<Path> names(Path path) {
        return path.iterator();
    }

    static String rest(Path path) {
        Iterator<Path> left = names(path);
        StringBuilder all = new StringBuilder();
        while (left.hasNext()) all.append(left.next().getNameCount());
        try {
            left.next();
        } catch (NoSuchElementException e) {
            all.append(e.getMessage());
        }
        return all.toString();
    }

    static List<String> texts() {
        return List.of("", "/", "a", "/a/b", "x//../y/");
    }

    public static void main(String[] args) {
        for (String text : texts()) {
            Path path = Path.of(text);
            try {
                first(path);
            } catch (IllegalStateException e) {
                System.out.print(e.getMessage());
            }
            System.out.println("[" + each(path) + "]" + rest(path));
        }
    }
}
"#,
    );
    // `List.of` is not `Path.of`.
    assert_eq!(made.told("Main::texts"), [] as [&str; 0]);
    assert_eq!(made.told("Main::main").len(), 1);
    let built = made.built(&[
        (
            "Main::each",
            r#"let mut all = jvm::concat!("");
for name in path {
    all = jvm::concat!(all, name, name.is_absolute(), " ");
}
all"#,
        ),
        (
            "Main::first",
            r#"path.for_each(|name| {
    if name.ends_with("b")? {
        let message = jvm::concat!("at ", name);
        return Err(jvm::Throwable::new("java.lang.IllegalStateException", message));
    }
    jvm::system::out_print(&jvm::concat!(name, ";"));
    Ok(())
})"#,
        ),
        ("Main::names", "path.iterator()"),
        (
            "Main::rest",
            r#"use crate::jvm::OrThrow;
let left = Main::names(path);
let mut all = jvm::concat!("");
while left.has_next() {
    all = jvm::concat!(all, left.next().or_throw().get_name_count());
}
match jvm::attempt(|| left.next()) {
    Err(e) if e.is_instance("java.util.NoSuchElementException") => {
        jvm::concat!(all, e.get_message())
    }
    Err(e) => Err(e).or_throw(),
    Ok(_) => all,
}"#,
        ),
        (
            "Main::texts",
            r#"jvm::List::of(["".into(), "/".into(), "a".into(), "/a/b".into(), "x//../y/".into()])"#,
        ),
        (
            "Main::main",
            r#"use crate::jvm::OrThrow;
for text in Main::texts() {
    let path = jvm::Path::of(text, &[]).or_throw();
    match jvm::attempt(|| Main::first(&path)) {
        Err(e) if e.is_instance("java.lang.IllegalStateException") => {
            jvm::system::out_print(&e.get_message());
        }
        done => done.or_throw(),
    }
    jvm::system::out_println(&jvm::concat!("[", Main::each(&path), "]", Main::rest(&path)));
}"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(
        built.prints(""),
        ";[false ]1null\n[]null\na;[afalse ]1null\na;at b[afalse bfalse ]11null\nx;..;y;[xfalse ..false yfalse ]111null\n"
    );
}

#[test]
fn a_file_exception_of_the_program_keeps_the_file_and_its_own_fields() {
    let made = Made::good(
        r#"
import java.io.IOException;
import java.nio.file.FileSystemException;
import java.nio.file.NoSuchFileException;
public class Main {
    static class NoBook extends NoSuchFileException {
        final int code;
        NoBook(String file, int code) {
            super(file, null, "no book");
            this.code = code;
        }
    }
    static class NoPage extends NoBook {
        final String page;
        NoPage(String file, String page) {
            super(file, 7);
            this.page = page;
        }
    }
    static void open(String name, boolean page) throws IOException {
        if (page) throw new NoPage(name, "p3");
        throw new NoBook(name, 4);
    }
    static String of(String name, boolean page) {
        try {
            open(name, page);
            return "none";
        } catch (NoPage e) {
            return e.page + " " + e.code + " " + e.getFile() + " " + e.getReason() + " " + e;
        } catch (NoSuchFileException e) {
            return ((NoBook) e).code + " " + e.getFile() + " " + e.getReason() + " " + e.getMessage();
        } catch (IOException e) {
            return "other";
        }
    }
    public static void main(String[] args) {
        System.out.println(of("a.txt", false));
        System.out.println(of("b.txt", true));
        FileSystemException e = new FileSystemException("c", "d", null);
        System.out.println(e.getFile() + " " + e.getReason() + " " + e.getMessage());
    }
}
"#,
    );
    let told = "An exception of `java.nio.file` made with `(file, other, reason)` is `jvm::Throwable::for_files(class, file, other, reason)`, with the full name of its class.";
    let ends = "It ends in `NoBook::with_super(made, NoBookFields { .. })`, where `made` is what `super(..)` makes: a `jvm::Throwable` of the class \"java.nio.file.NoSuchFileException\".";
    assert_eq!(made.told("NoBook::new"), [ends, told]);
    let ends = "It ends in `NoPage::with_super(made, NoPageFields { .. })`, where `made` is what `super(..)` makes: the `NoBook` that one of its constructors gives.";
    assert_eq!(made.told("NoPage::new"), [ends]);
    assert_eq!(made.told("Main::main"), [told]);
    assert_eq!(made.told("Main::of"), [] as [&str; 0]);
    let built = made.built(&[
        (
            "NoBook::new",
            r#"let above = jvm::Throwable::for_files("java.nio.file.NoSuchFileException", file, None::<jvm::JString>, "no book");
NoBook::with_super(above, NoBookFields { code })"#,
        ),
        (
            "NoPage::new",
            "NoPage::with_super(NoBook::new(file, 7), NoPageFields { page })",
        ),
        (
            "Main::open",
            r#"if page {
    return Err(NoPage::new(name.clone(), "p3".into()).into());
}
Err(NoBook::new(name.clone(), 4).into())"#,
        ),
        (
            "Main::of",
            r#"let Err(e) = Main::open(name, page) else { return "none".into() };
if let Some(e) = NoPage::catch(&e) {
    let book = NoBook::from(e.clone());
    return jvm::concat!(e.fields.page, " ", book.fields.code, " ", e.get_file(), " ", e.get_reason(), " ", e);
}
if e.is_instance("java.nio.file.NoSuchFileException") {
    let code = NoBook::catch(&e).unwrap().fields.code;
    return jvm::concat!(code, " ", e.get_file(), " ", e.get_reason(), " ", e.get_message());
}
"other".into()"#,
        ),
        (
            "Main::main",
            r#"jvm::system::out_println(&Main::of(&"a.txt".into(), false));
jvm::system::out_println(&Main::of(&"b.txt".into(), true));
let e = jvm::Throwable::for_files("java.nio.file.FileSystemException", "c", "d", None::<jvm::JString>);
jvm::system::out_println(&jvm::concat!(e.get_file(), " ", e.get_reason(), " ", e.get_message()));"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(
        built.prints(""),
        "4 a.txt no book a.txt: no book\np3 7 b.txt no book Main$NoPage: b.txt: no book\nc null c -> d\n"
    );
}

/// Each member for files, by the function that the table has for its
/// arguments: a `write` for others would write something else.
#[test]
fn each_member_for_files_does_what_it_does_in_java() {
    let made = Made::good(
        r#"
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
public class Main {
    static void streams(File file) throws IOException {
        byte[] bytes = {65, 66, 67, 68};
        try (OutputStream out = new FileOutputStream(file)) {
            out.write(300);
            out.write(bytes);
            out.write(bytes, 1, 2);
            out.flush();
        }
        try (OutputStream out = new FileOutputStream(file.getPath(), true)) {
            out.write(10);
        }
        try (InputStream in = new FileInputStream(file)) {
            byte[] some = new byte[3];
            System.out.println(in.read() + " " + in.read(some) + Arrays.toString(some) + in.readAllBytes().length + in.read(some));
        }
        try (InputStream in = new FileInputStream(file.getPath())) {
            System.out.println(in.readAllBytes().length);
        }
        System.out.write(bytes);
        System.out.write(bytes, 2, 1);
        System.out.println();
    }
    static void writers(String name) throws IOException {
        char[] chars = {'c', 'd', 'e'};
        try (Writer out = new OutputStreamWriter(new FileOutputStream(name), StandardCharsets.UTF_8)) {
            out.write(97);
            out.write("bc");
            out.write("abcde", 3, 2);
            out.write(chars);
            out.append('f').append("gh").append(null);
        }
        try (PrintWriter out = new PrintWriter(new FileWriter(new File(name), true), true)) {
            out.write(97);
            out.write("bc");
            out.write("abcde", 3, 2);
            out.write(chars);
            out.print(chars);
            out.println(chars);
            out.print(97);
            out.print('a');
            out.print((Object) null);
            out.println();
            out.printf("%d-%s ", 1, "x");
            out.format("%d", 2);
            out.printf(Locale.ROOT, "%,d ", 1234567);
            out.append("end").append('.');
            System.out.println(out.checkError());
        }
        try (Reader in = new FileReader(name)) {
            char[] four = new char[4];
            System.out.println(in.read() + " " + in.read(four) + new String(four) + in.ready());
        }
        try (BufferedReader in = new BufferedReader(new FileReader(new File(name)), 16)) {
            for (String line = in.readLine(); line != null; line = in.readLine()) System.out.println(line);
        }
    }
    static void buffers() throws IOException {
        StringWriter text = new StringWriter();
        BufferedWriter out = new BufferedWriter(text, 2);
        out.write("ab", 0, 2);
        out.write('c');
        out.newLine();
        System.out.print("(" + text + ")");
        out.flush();
        text.write("d");
        PrintWriter both = new PrintWriter(text);
        both.print(1.5);
        both.flush();
        System.out.println(text.toString().length() + text.toString());
        PrintWriter shown = new PrintWriter(System.out);
        shown.print("late ");
        System.out.print("first ");
        shown.flush();
        shown = new PrintWriter(System.out, true);
        shown.println("now");
    }
    static void names() throws IOException {
        File below = new File("top", "low.txt"), same = new File(new File("top/"), "low.txt");
        System.out.println(below + " " + below.equals(same) + " " + below.getName() + " " + below.getParent() + " " + same.getPath() + " " + new File("x").getParent() + File.separator);
        System.out.println(below.exists() + " " + below.isFile() + " " + below.isDirectory() + " " + below.length() + " " + new File("new.txt").createNewFile() + new File("new.txt").createNewFile());
        Path path = Path.of("a", "b", "c.txt");
        Path a = Path.of("a");
        System.out.println(path + " " + path.getFileName() + " " + path.getParent() + " " + path.getNameCount() + " " + path.getName(1) + " " + path.isAbsolute() + " " + a.getParent());
        System.out.println(path.startsWith("a") + " " + path.startsWith(a) + " " + path.startsWith("b") + " " + path.endsWith("c.txt") + " " + path.endsWith(Path.of("txt")) + " " + path.endsWith("b/c.txt"));
        System.out.println(a.resolve("../b") + " " + a.resolve(Path.of("/b")) + " " + a.resolve("../b").normalize() + " " + a.relativize(path) + " " + a.toFile().getName() + " " + new File("q/r").toPath().getNameCount());
        System.out.println(a.compareTo(Path.of("c")) + " " + a.equals(Paths.get("a")) + " " + (a.hashCode() == Paths.get("a").hashCode()));
        try {
            Path.of("a\0b");
        } catch (InvalidPathException e) {
            System.out.println(e.getMessage().length());
        }
    }
    static void files() throws IOException {
        Path path = Path.of("f.txt");
        byte[] bytes = {120, 10};
        Files.write(path, bytes);
        Files.write(path, List.of("one", "two"), StandardCharsets.UTF_8, StandardOpenOption.WRITE, StandardOpenOption.APPEND);
        Files.writeString(path, "end", StandardCharsets.UTF_8, StandardOpenOption.APPEND);
        System.out.println(Files.readString(path, StandardCharsets.UTF_8).replace("\n", "/") + Files.readAllLines(path, StandardCharsets.UTF_8) + Files.readAllBytes(path).length);
        try (BufferedWriter out = Files.newBufferedWriter(path, StandardCharsets.UTF_8, StandardOpenOption.TRUNCATE_EXISTING)) {
            out.write("again");
        }
        try (BufferedReader in = Files.newBufferedReader(path, StandardCharsets.UTF_8)) {
            System.out.println(in.readLine());
        }
        System.out.println(Files.exists(path) + " " + Files.notExists(path) + " " + Files.isDirectory(path) + " " + Files.isRegularFile(path) + " " + Files.size(path));
        Files.createFile(Path.of("made.txt"));
        try {
            Files.writeString(path, "", StandardOpenOption.CREATE_NEW);
        } catch (FileAlreadyExistsException e) {
            System.out.println(e);
        }
        try {
            Files.writeString(path, "", StandardOpenOption.READ);
        } catch (IllegalArgumentException e) {
            System.out.println(e);
        }
        try (Scanner in = new Scanner(new File("f.txt"))) {
            System.out.println(in.next() + new Scanner("5 6").nextInt());
        }
    }
    public static void main(String[] args) throws IOException {
        streams(new File("s.bin"));
        writers("w.txt");
        buffers();
        names();
        files();
    }
}
"#,
    );
    let built = made.built(&[
        (
            "Main::streams",
            r#"use crate::jvm::{Array, FileInputStream, FileOutputStream, system};
let bytes = Array::<i8>::of([65, 66, 67, 68]);
let out = FileOutputStream::rt_open(file)?;
out.write(300)?;
out.write_bytes(&bytes)?;
out.write_part(&bytes, 1, 2)?;
out.flush()?;
out.close()?;
let out = FileOutputStream::rt_open_with(file.get_path(), true)?;
out.write(10)?;
out.close()?;
let from = FileInputStream::open(file)?;
let some = Array::<i8>::new(3)?;
system::out_println(&jvm::concat!(from.read()?, " ", from.read_into(&some)?, jvm::arrays::to_string(&some), from.read_all_bytes()?.length(), from.read_into(&some)?));
from.close()?;
let from = FileInputStream::open(file.get_path())?;
system::out_println(&from.read_all_bytes()?.length());
from.close()?;
system::out().write_bytes(&bytes)?;
system::out().write_part(&bytes, 2, 1)?;
system::out_println("");
Ok(())"#,
        ),
        (
            "Main::writers",
            r#"use crate::jvm::{Array, BufferedReader, File, FileOutputStream, FileReader, FileWriter, JString, OutputStreamWriter, PrintWriter, system};
let chars = Array::<u16>::of(['c' as u16, 'd' as u16, 'e' as u16]);
let out = OutputStreamWriter::new(FileOutputStream::rt_open(name)?);
out.write(97)?;
out.write_text("bc")?;
out.write_part("abcde", 3, 2)?;
out.write_chars(&chars)?;
out.append(&('f' as u16))?.append("gh")?.append(&None::<JString>)?;
out.close()?;
let out = PrintWriter::with_flush(FileWriter::rt_open_with(File::new(name), true)?, true);
out.write(97);
out.write_text("bc");
out.write_part("abcde", 3, 2)?;
out.write_chars(&chars);
out.print_chars(&chars);
out.println_chars(&chars);
out.print(&97);
out.print(&('a' as u16));
out.print(&None::<jvm::V>);
out.println("");
out.printf("%d-%s ", &jvm::values!(1, "x"))?;
out.printf("%d", &jvm::values!(2))?;
out.printf("%,d ", &jvm::values!(1234567))?;
out.append("end").append(&('.' as u16));
system::out_println(&out.check_error());
out.close();
let from = FileReader::open(name)?;
let four = Array::<u16>::new(4)?;
system::out_println(&jvm::concat!(from.read()?, " ", from.read_into(&four)?, JString::from_char_array(&four), from.ready()?));
from.close()?;
let from = BufferedReader::with_size(FileReader::open(File::new(name))?, 16)?;
while let Some(line) = from.read_line()? {
    system::out_println(&line);
}
from.close()"#,
        ),
        (
            "Main::buffers",
            r#"use crate::jvm::{BufferedWriter, PrintWriter, StringWriter, system};
let text = StringWriter::new();
let out = BufferedWriter::with_size(text.clone(), 2)?;
out.write_part("ab", 0, 2)?;
out.write('c' as i32)?;
out.new_line()?;
system::out_print(&jvm::concat!("(", text, ")"));
out.flush()?;
text.write_text("d");
let both = PrintWriter::new(text.clone());
both.print(&1.5);
both.flush();
system::out_println(&jvm::concat!(text.to_jstring().length(), text.to_jstring()));
let shown = PrintWriter::new(system::out());
shown.print("late ");
system::out_print("first ");
shown.flush();
let shown = PrintWriter::with_flush(system::out(), true);
shown.println("now");
Ok(())"#,
        ),
        (
            "Main::names",
            r#"use crate::jvm::{File, Path, system};
let below = File::within("top", "low.txt");
let same = File::within(File::new("top/"), "low.txt");
system::out_println(&jvm::concat!(below, " ", below.equals(&same), " ", below.get_name(), " ", below.get_parent(), " ", same.get_path(), " ", File::new("x").get_parent(), File::SEPARATOR));
let new = File::new("new.txt");
system::out_println(&jvm::concat!(below.exists(), " ", below.is_file(), " ", below.is_directory(), " ", below.file_length(), " ", new.rt_create_new_file()?, new.rt_create_new_file()?));
let path = Path::of("a", &["b".into(), "c.txt".into()])?;
let a = Path::of("a", &[])?;
system::out_println(&jvm::concat!(path, " ", path.get_file_name(), " ", path.get_parent(), " ", path.get_name_count(), " ", path.get_name(1)?, " ", path.is_absolute(), " ", a.get_parent()));
system::out_println(&jvm::concat!(path.starts_with("a")?, " ", path.starts_with_path(&a), " ", path.starts_with("b")?, " ", path.ends_with("c.txt")?, " ", path.ends_with_path(&Path::of("txt", &[])?), " ", path.ends_with("b/c.txt")?));
system::out_println(&jvm::concat!(a.resolve("../b")?, " ", a.resolve_path(&Path::of("/b", &[])?), " ", a.resolve("../b")?.normalize(), " ", a.relativize(&path)?, " ", a.to_file().get_name(), " ", File::new("q/r").to_path().get_name_count()));
let other = Path::of("a", &[])?;
system::out_println(&jvm::concat!(jvm::Object::compare_to(&a, &Path::of("c", &[])?), " ", a.equals(&other), " ", a.hash_code() == other.hash_code()));
if let Err(e) = Path::of("a\0b", &[]) {
    system::out_println(&e.get_message().unwrap().length());
}
Ok(())"#,
        ),
        (
            "Main::files",
            r#"use crate::jvm::StandardOpenOption::{Append, CreateNew, Read, TruncateExisting, Write};
use crate::jvm::{Array, File, JString, List, Path, Scanner, files, system};
let path = Path::of("f.txt", &[])?;
files::rt_write(&path, &Array::<i8>::of([120, 10]), &[])?;
files::rt_write_lines(&path, &List::<JString>::of(["one".into(), "two".into()]), &[Write, Append])?;
files::rt_write_string(&path, "end", &[Append])?;
system::out_println(&jvm::concat!(files::read_string(&path)?.replace("\n", "/"), files::read_all_lines(&path)?, files::read_all_bytes(&path)?.length()));
let out = files::rt_new_buffered_writer(&path, &[TruncateExisting])?;
out.write_text("again")?;
out.close()?;
let from = files::new_buffered_reader(&path)?;
system::out_println(&from.read_line()?);
from.close()?;
system::out_println(&jvm::concat!(files::exists(&path), " ", files::not_exists(&path), " ", files::is_directory(&path), " ", files::is_regular_file(&path), " ", files::size(&path)?));
files::rt_create_file(&Path::of("made.txt", &[])?)?;
for option in [CreateNew, Read] {
    if let Err(e) = files::rt_write_string(&path, "", &[option]) {
        system::out_println(&e);
    }
}
let words = Scanner::from_file(&File::new("f.txt"))?;
system::out_println(&jvm::concat!(words.next()?, Scanner::from_text("5 6").next_int()?));
words.close();
Ok(())"#,
        ),
        (
            "Main::main",
            r#"Main::streams(&jvm::File::new("s.bin"))?;
Main::writers(&"w.txt".into())?;
Main::buffers()?;
Main::names()?;
Main::files()"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(
        built.prints(""),
        "44 3[65, 66, 67]4-1\n8\nABCDC\nfalse\n97 4bcdetrue\nabcdecdefghnullabcdecdecdecde\n97anull\n1-x 21,234,567 end.\n(abc\n)8abc\nd1.5\nfirst late now\ntop/low.txt true low.txt top top/low.txt null/\nfalse false false 0 truefalse\na/b/c.txt c.txt a/b 3 b false null\ntrue true false true false true\na/../b /b b b/c.txt a 2\n-2 true true\n30\nx/one/two/end[x, one, two, end]13\nagain\ntrue false false true 5\njava.nio.file.FileAlreadyExistsException: f.txt\njava.lang.IllegalArgumentException: READ not allowed\nagain5\n"
    );
}

/// `ROOT`, `US` and `ENGLISH` give the same text as no locale does.
#[test]
fn a_locale_that_changes_nothing_is_left_out() {
    let made = Made::good(
        r#"
import java.io.PrintWriter;
import java.io.StringWriter;
import java.util.Locale;
public class Main {
    static String all(double x) {
        StringWriter text = new StringWriter();
        PrintWriter out = new PrintWriter(text);
        out.printf(Locale.US, "%,.2f|", x);
        out.format(Locale.ENGLISH, "%,.1f|", x);
        out.format("%e", x);
        return String.format(Locale.ROOT, "%,.3f|", x) + text;
    }
    public static void main(String[] args) {
        System.out.printf(Locale.ENGLISH, "%,d %s%n", 1234567, all(-9876.543));
        System.out.format(Locale.ROOT, "%05.1f%%%n", 2.25);
    }
}
"#,
    );
    // Told by the name of the method, with the type that it is of.
    for id in ["Main::all", "Main::main"] {
        assert_eq!(
            made.told(id),
            [
                "`format(..)` of a `PrintWriter` is `printf(..)?`.",
                "The `printf` of the runtime takes no `Locale`: `ROOT`, `US` and `ENGLISH` print the same.",
            ]
        );
    }
    let built = made.built(&[
        (
            "Main::all",
            r#"let text = jvm::StringWriter::new();
let out = jvm::PrintWriter::new(text.clone());
out.printf("%,.2f|", &jvm::values!(x)).or_throw();
out.printf("%,.1f|", &jvm::values!(x)).or_throw();
out.printf("%e", &jvm::values!(x)).or_throw();
jvm::concat!(jvm::format!("%,.3f|", x).or_throw(), text)"#,
        ),
        (
            "Main::main",
            r#"jvm::printf!("%,d %s%n", 1234567, Main::all(-9876.543)).or_throw();
jvm::printf!("%05.1f%%%n", 2.25).or_throw();"#,
        ),
    ]);
    // What Java 25 prints.
    assert_eq!(
        built.prints(""),
        "1,234,567 -9,876.543|-9,876.54|-9,876.5|-9.876543e+03\n002.3%\n"
    );
}

/// `open` of the options is in the fields and the lists of a program.
#[test]
fn an_option_for_opening_is_a_constant_of_java() {
    let made = Made::good(
        r#"
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.OpenOption;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.List;
public class Main {
    record How(StandardOpenOption first, OpenOption[] more) { }
    static final List<OpenOption> USUAL = List.of(StandardOpenOption.CREATE);
    static void add(Path path, How how) throws IOException {
        Files.writeString(path, "x", how.first(), how.more()[0]);
        Files.writeString(path, "y", USUAL.get(0), how.first());
    }
    public static void main(String[] args) throws IOException {
        How how = new How(StandardOpenOption.APPEND, new OpenOption[] {StandardOpenOption.CREATE});
        Path path = Path.of("o.txt");
        add(path, how);
        System.out.println(Files.readString(path));
        System.out.println(how.first().equals(StandardOpenOption.APPEND));
        for (StandardOpenOption option : new StandardOpenOption[] {
            StandardOpenOption.READ, StandardOpenOption.WRITE, StandardOpenOption.APPEND,
            StandardOpenOption.TRUNCATE_EXISTING, StandardOpenOption.CREATE, StandardOpenOption.CREATE_NEW,
        }) System.out.print(option + " " + option.name() + " " + option.ordinal() + " " + option.compareTo(StandardOpenOption.APPEND) + " ");
        System.out.println(USUAL);
    }
}
"#,
    );
    let built = made.built(&[
        (
            "Main::add",
            r#"let all = [how.first().clone(), how.more().at(0)];
jvm::files::rt_write_string(path, "x", &all)?;
jvm::files::rt_write_string(path, "y", &[Main::usual().get(0)?, how.first().clone()])?;
Ok(())"#,
        ),
        (
            "Main::main",
            r#"use crate::jvm::StandardOpenOption::{Append, Create, CreateNew, Read, TruncateExisting, Write};
let how = How::new(Append, jvm::Array::of([Create]));
let path = jvm::Path::of("o.txt", &[])?;
Main::add(&path, &how)?;
jvm::system::out_println(&jvm::files::read_string(&path)?);
jvm::system::out_println(&how.first().equals(&Append));
for option in [Read, Write, Append, TruncateExisting, Create, CreateNew] {
    jvm::system::out_print(&jvm::concat!(option, " ", option.name(), " ", option.ordinal(), " ", option.compare_to(&Append), " "));
}
jvm::system::out_println(&Main::usual());
Ok(())"#,
        ),
        ("Main::init_usual", "jvm::List::of([jvm::StandardOpenOption::Create])"),
    ]);
    // What Java 25 prints.
    assert_eq!(
        built.prints(""),
        "xy\ntrue\nREAD READ 0 -2 WRITE WRITE 1 -1 APPEND APPEND 2 0 TRUNCATE_EXISTING TRUNCATE_EXISTING 3 1 CREATE CREATE 4 2 CREATE_NEW CREATE_NEW 5 3 [CREATE]\n"
    );
}

/// The first statement of `main` tells the runtime which permission bits the
/// original gives. A program that makes no folder may make none, however the
/// one that makes them is written.
#[test]
fn a_program_makes_files_and_folders_only_where_java_does() {
    let mut wrong = Vec::new();
    let mut sealed = |body: &str, file: &str, folder: &str| {
        let made = Made::from(&format!(
            "import java.io.*;\nimport java.nio.file.*;\nimport java.util.*;\nimport java.util.function.*;\npublic class Main {{\n    interface Make {{ Object of(Path p) throws IOException; }}\n    interface Open {{ Object of(String name) throws IOException; }}\n    {body}\n    public static void main(String[] args) {{}}\n}}\n"
        ));
        let main = &made.rendered.files["src/main.rs"];
        let start =
            format!("\nfn main() {{\n    jvm::seal_mode_caps(Some({file}), Some({folder}));\n");
        if !main.contains(&start) {
            wrong.push(format!("{body}\n  {start}in\n{main}"));
        }
        let own = skeleton::java_outside(&made.program);
        let unnamed: Vec<_> = own
            .iter()
            .filter(|u| u.construct.contains("does not name"))
            .collect();
        if !unnamed.is_empty() {
            wrong.push(format!("{body}\n  {unnamed:?}"));
        }
    };
    let none = [
        "",
        "static boolean f(File f) { return f.exists() && f.isDirectory(); }",
        "static String f(Path p) throws IOException { return Files.readString(p); }",
        "static Object f(File f) throws IOException { return new Scanner(f).next() + new FileReader(f).read(); }",
        "static Object f(Writer w) { return new PrintWriter(w); }",
        "static Object f() { return new PrintWriter(System.out, true); }",
        "static Function<Writer, PrintWriter> f() { return PrintWriter::new; }",
        // A method of the program with the same name.
        "static class Tree { boolean mkdirs() { return true; } }\n    static boolean f() { return new Tree().mkdirs(); }",
    ];
    for body in none {
        sealed(body, "0o0", "0o0");
    }
    let files = [
        "static Object f() throws IOException { return new FileWriter(\"x\"); }",
        "static Object f() throws IOException { return new FileOutputStream(new File(\"x\"), true); }",
        "static Object f() throws IOException { return new PrintWriter(\"x\"); }",
        "static Object f(File f) throws IOException { return new PrintWriter(f); }",
        "static Object f(File f) throws IOException { return f.createNewFile(); }",
        "static Object f(Path p) throws IOException { return Files.createFile(p); }",
        "static Object f(Path p) throws IOException { return Files.write(p, new byte[0]); }",
        "static Object f(Path p) throws IOException { return Files.write(p, List.of(\"a\")); }",
        "static Object f(Path p) throws IOException { return Files.writeString(p, \"\"); }",
        "static Object f(Path p) throws IOException { return Files.newBufferedWriter(p); }",
        "static Open f() { return PrintWriter::new; }",
        "static Open f() { return FileWriter::new; }",
        "static Make f() { return p -> Files.writeString(p, \"\"); }",
    ];
    for body in files {
        sealed(body, "0o666", "0o0");
    }
    let folders = [
        "static boolean f() { return new File(\"x\").mkdir(); }",
        "static Predicate<File> f() { return File::mkdirs; }",
        "static Predicate<File> f() { return File::mkdir; }",
        "static Make f() { return Files::createDirectories; }",
        "static Make f() { return Files::createDirectory; }",
        "static void f(List<File> all) { all.forEach(f -> f.mkdir()); }",
        "static Object f(Path p) throws IOException { return Files.createDirectory(p); }",
        "static Object f(Path p) throws IOException { return Files.createDirectories(p); }",
        "static final boolean MADE = new File(\"x\").mkdirs();",
        "static boolean made;\n    static { made = new File(\"x\").mkdir(); }",
        "static class Log { final boolean made = new File(\"x\").mkdir(); }",
        "static class Log { Log() { new File(\"x\").mkdir(); } }",
        "record Log(File f) { Log { f.mkdir(); } }",
        "interface Log { default void make(File f) { f.mkdir(); } }",
        "enum Log { A { void make(File f) { f.mkdir(); } }; void make(File f) { } }",
        "enum Log { A(new File(\"x\").mkdir()); Log(boolean made) { } }",
        "static Runnable f(File f) { return new Runnable() { public void run() { f.mkdirs(); } }; }",
        "static int f(File f, int n) { return switch (n) { case 1 -> { f.mkdirs(); yield 2; } default -> 3; }; }",
    ];
    for body in folders {
        sealed(body, "0o0", "0o777");
    }
    sealed(
        "static void f(File f) throws IOException { f.mkdir(); new FileWriter(\"x\").close(); }",
        "0o666",
        "0o777",
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The caps are there before a body runs: one that makes a folder makes it only
/// if the original does.
#[test]
fn a_folder_is_made_only_if_the_original_makes_one() {
    let java = |make: &str| {
        format!(
            r#"
import java.io.File;
import java.io.FileWriter;
import java.io.IOException;
public class Main {{
    static boolean folder(String name) {{
        return new File(name){make};
    }}
    public static void main(String[] args) throws IOException {{
        new FileWriter("f.txt").close();
        System.out.println(folder("a/b") + " " + new File("f.txt").exists());
    }}
}}
"#
        )
    };
    let bodies = [
        (
            "Main::folder",
            r#"match jvm::attempt(|| Ok(jvm::File::new(name).rt_mkdirs())) {
    Ok(made) => made,
    Err(e) => {
        jvm::system::out_println(&e);
        false
    }
}"#,
        ),
        (
            "Main::main",
            r#"jvm::FileWriter::rt_open("f.txt")?.close()?;
jvm::system::out_println(&jvm::concat!(Main::folder(&"a/b".into()), " ", jvm::File::new("f.txt").exists()));
Ok(())"#,
        ),
    ];
    let folder = tempfile::tempdir().unwrap();
    let there = || {
        (
            folder.path().join("a").exists(),
            folder.path().join("f.txt").is_file(),
        )
    };
    let only_files = Made::good(&java(".isDirectory()")).built(&bodies);
    assert_eq!(
        only_files.prints_in(folder.path(), ""),
        "java.lang.SecurityException: a/b: permission bits 0777 are more than the original program gives (0000)\nfalse true\n"
    );
    assert_eq!(there(), (false, true));
    let both = Made::good(&java(".mkdirs()")).built(&bodies);
    assert_eq!(both.prints_in(folder.path(), ""), "true true\n");
    assert_eq!(there(), (true, true));
}

/// The runtime's functions that change files start with `rt_`, and a function
/// that changes none may not have such a name: no name of the program does.
#[test]
fn no_name_of_a_program_starts_as_what_changes_files_does() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
public class Main {
    static int rtLevel = 1;
    static String rtWrite(String text) { return "text " + text; }
    static String rtWrite(int n) { return "int " + n; }
    static int rtMkdir(int rtMode) { return rtMode + rtLevel; }
    public static void main(String[] args) {
        rtLevel = 2;
        System.out.println(rtWrite("a") + rtWrite(1) + rtMkdir(3) + new RtOpen(4).rtOpen());
    }
}
"#;
    let other = r#"
public class RtOpen {
    final int rtMode;
    RtOpen(int rtMode) { this.rtMode = rtMode; }
    int rtOpen() { return rtMode; }
}
"#;
    fs::write(dir.path().join("Main.java"), main).unwrap();
    fs::write(dir.path().join("RtOpen.java"), other).unwrap();
    let made = Made::of(dir.path());
    assert_eq!(made.stops(), [] as [&str; 0]);
    made.compiles();
    let ids: Vec<&str> = made.skeleton.slots.iter().map(|s| s.id.as_str()).collect();
    for id in [
        "main_java::Main::n_rt_write_string",
        "main_java::Main::n_rt_write_int",
        "main_java::Main::n_rt_mkdir",
        "rt_open_java::RtOpen::n_rt_open",
    ] {
        assert!(ids.contains(&id), "{id}: {ids:?}");
    }
    let ours = |path: &str| !path.starts_with("src/jvm");
    for (path, text) in made.rendered.files.iter().filter(|(path, _)| ours(path)) {
        let words = text.split(|c: char| !(c.is_alphanumeric() || c == '_'));
        let same: Vec<&str> = words
            .filter(|word| skeleton::RUNTIME_JVM_WRITES.contains(word))
            .collect();
        assert_eq!(same, [] as [&str; 0], "{path}");
    }
}

/// What makes a file or a folder in code that the front end does not name
/// would be refused by the runtime: it stops the conversion instead.
#[test]
fn a_file_made_in_unnamed_code_stops() {
    let mut made = Made::good(
        "import java.io.*;\npublic class Main {\n    static File last = new File(\"x\");\n    public static void main(String[] args) throws IOException {\n        last.mkdir();\n        new FileWriter(last).close();\n    }\n}\n",
    );
    let mut program = serde_json::to_value(&made.program).unwrap();
    fn forget(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(all) => {
                all.remove("file_modes");
                all.values_mut().for_each(forget);
            }
            serde_json::Value::Array(all) => all.iter_mut().for_each(forget),
            _ => {}
        }
    }
    forget(&mut program);
    made.program = serde_json::from_value(program).unwrap();
    let reasons = [
        "a folder that java.io.File.mkdir() makes in code the front end does not name",
        "a file that java.io.FileWriter.new(File) makes in code the front end does not name",
    ];
    assert_eq!(
        made.stops(),
        [
            format!("Main.java:5: {}", reasons[0]),
            format!("Main.java:6: {}", reasons[1])
        ]
    );
    // Without a place too.
    made.program.library_uses.clear();
    let [folder, file] = reasons;
    assert_eq!(
        made.stops(),
        [file, folder].map(|reason| format!("Main.java:2: {reason}"))
    );
}

/// What the runtime does not have, and the locales, character sets and types
/// that it would take for others.
#[test]
fn what_the_runtime_has_not_for_files_stops() {
    let made = Made::from(
        r#"
import java.io.*;
import java.nio.charset.*;
import java.nio.file.*;
import java.util.*;
public class Main {
    static void locales(PrintWriter out, Locale given) {
        System.out.printf(Locale.GERMANY, "%.1f", 1.5);
        out.format(Locale.getDefault(), "%.1f", 1.5);
        out.printf(given, "%.1f", 1.5);
        String.format(new Locale("de"), "%.1f", 1.5);
    }
    static void lines(BufferedReader in, Path path) throws IOException {
        in.lines().forEach(x -> {});
        Files.lines(path).close();
        new InputStreamReader(System.in, Charset.defaultCharset());
        new FileReader("x", Charset.forName("UTF-8"));
        new OutputStreamWriter(System.out, StandardCharsets.ISO_8859_1);
    }
    static String kinds(Object o, Reader r, Writer w, OutputStream out) {
        if (o instanceof File f) return "f" + f;
        if (o instanceof Path p) return "p" + p;
        if (o instanceof Scanner) return "s";
        if (o instanceof FileReader) return "r";
        if (r instanceof BufferedReader b) return "b" + b;
        if (w instanceof PrintWriter) return "w";
        if (out instanceof PrintStream) return "o";
        if (o instanceof FileInputStream) return "i";
        return "" + (BufferedWriter) w + ((File) o).getName();
    }
    static boolean options(OpenOption o, StandardOpenOption s, LinkOption l) {
        return o == s;
    }
    public static void main(String[] args) {}
}
"#,
    );
    assert_eq!(
        made.stops(),
        [
            "Main.java:8: standard library function outside the v1 runtime (java.util.Locale.GERMANY)",
            "Main.java:9: standard library function outside the v1 runtime (java.util.Locale.getDefault())",
            "Main.java:11: standard library function outside the v1 runtime (java.util.Locale.new(String))",
            "Main.java:16: standard library function outside the v1 runtime (java.nio.charset.Charset.defaultCharset())",
            "Main.java:17: standard library function outside the v1 runtime (java.io.FileReader.new(String,Charset))",
            "Main.java:17: standard library function outside the v1 runtime (java.nio.charset.Charset.forName(String))",
            "Main.java:18: standard library function outside the v1 runtime (java.nio.charset.StandardCharsets.ISO_8859_1)",
            // A `Locale` that comes from elsewhere may be any.
            "Main.java:7: the JVM runtime has no java.util.Locale",
            // The runtime has one type for what reads and one for what writes.
            "Main.java:24: instanceof java.io.FileReader: the JVM runtime cannot tell whether an object is one",
            "Main.java:25: instanceof java.io.BufferedReader: the JVM runtime cannot tell whether an object is one",
            "Main.java:26: instanceof java.io.PrintWriter: the JVM runtime cannot tell whether an object is one",
            "Main.java:27: instanceof java.io.PrintStream: the JVM runtime cannot tell whether an object is one",
            "Main.java:28: instanceof java.io.FileInputStream: the JVM runtime cannot tell whether an object is one",
            "Main.java:29: a cast to java.io.BufferedWriter: the JVM runtime cannot tell whether an object is one",
            "Main.java:31: the JVM runtime has no java.nio.file.LinkOption",
        ]
    );
}

/// The sample goes through the rules as a whole, and compiles. The runtime
/// does not have all it needs yet: this list gets shorter as it grows.
#[test]
fn the_sample_compiles_and_tells_what_the_runtime_lacks() {
    let made = Made::of(&repo().join("samples/java/tabbook/src"));
    made.compiles();
    let names: Vec<&str> = made
        .skeleton
        .modules
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(names.len(), 12, "{names:?}");
    assert_eq!(
        made.stops(),
        [
            "tabbook/BookReader.java:52: the JVM runtime has no String.split with the pattern \"\\\\s+\"",
        ]
    );
}

/// The frontend's fixtures have the shapes it was made for. The rules can write
/// all of them: what is left is for the runtime to have. `outside` is not
/// here, for types that no runtime file has are in its fields and parameters.
#[test]
fn the_skeletons_of_the_fixtures_compile() {
    let fixtures = repo().join("tests/fixtures/java");
    for name in [
        "changes", "modern", "nulls", "order", "raises", "shapes", "writes",
    ] {
        let made = Made::of(&fixtures.join(name));
        let mut own = skeleton::java_outside(&made.program);
        own.retain(|u| !u.construct.starts_with("the JVM runtime has no "));
        assert!(own.is_empty(), "{name}: {own:?}");
        made.compiles();
    }
}
