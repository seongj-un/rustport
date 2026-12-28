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

use rustport::frontend_jvm::extract_java;
use rustport::ir::{Item, Program, Type};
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
        let out = Run::new(dir.path().join("out")).output().unwrap();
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
        "        jvm::Object::equals(&self.name, &other.name)\n            && jvm::Object::equals(&self.amount, &other.amount)\n",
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
        "    fn equals(&self, other: &Self) -> bool {\n        jvm::Object::equals(&self.value, &other.value)\n            && jvm::Object::equals(&self.next, &other.next)\n    }\n",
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
        "/// Java class `Main$NotFound`: a `Throwable` of that class or one below it.\n#[derive(Clone)]\npub struct NotFound {\n    throwable: jvm::Throwable,\n    pub fields: Rc<NotFoundFields>,\n}\n",
        "    pub const CLASS: &'static str = \"Main$NotFound\";\n",
        "impl From<NotFound> for jvm::Throwable {\n",
        "impl From<NotFound> for AppError {\n",
        "        e.is_instance(NotFound::CLASS).then_some(())?;\n",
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

/// `implements Maker<String>` where the string can be null: the type argument
/// says so, and a `T?` of a generic type is then an `Option` in an `Option`.
#[test]
fn a_type_argument_that_can_be_null_is_an_option() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"
public class Main {
    interface Maker<R> { R make(); }
    interface Slot<T> { T take(); }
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
    }
    static <R> R once(Maker<R> from) { return from.make(); }
    static <T> String shown(Slot<T> from) { T it = from.take(); return it == null ? "none" : "some " + it; }
    public static void main(String[] args) {
        Box<String> box = new Box<>("a");
        System.out.println(once(new One()) + " " + shown(new Name()) + " " + shown(box) + " " + shown(box));
    }
}
"#;
    fs::write(dir.path().join("Main.java"), source).unwrap();
    let mut program = extract_java(dir.path()).unwrap();
    let nullable = |ty: &mut Type| {
        if !matches!(ty, Type::JvmNullable { .. }) {
            let target = Box::new(ty.clone());
            *ty = Type::JvmNullable { target };
        }
    };
    for item in &mut program.modules[0].items {
        match item {
            Item::Class(c) if ["Main.One", "Main.Name"].contains(&c.name.as_str()) => {
                let implements = &mut c.jvm.as_mut().unwrap().implements;
                let Type::Named { args, .. } = &mut implements[0] else {
                    panic!("{implements:?}");
                };
                nullable(&mut args[0]);
            }
            Item::Interface(i) if i.name == "Main.Slot" => {
                nullable(&mut i.methods[0].function.returns);
            }
            _ => {}
        }
    }
    let made = Made::with(program);
    assert_eq!(made.stops(), [] as [&str; 0]);
    made.has(&[
        "impl MakerMethods<Option<jvm::JString>> for One {\n    fn make(&self) -> Option<jvm::JString> {\n        One::make(self)\n    }",
        "impl SlotMethods<Option<jvm::JString>> for Name {\n    fn take(&self) -> Option<Option<jvm::JString>> {\n        Name::take(self).map(Some)\n    }",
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
            "let it = from.take();\nif jvm::Object::is_null(&it) { \"none\".into() } else { jvm::concat!(\"some \", it) }",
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
    ]);
    assert_eq!(printed, "null none some a none\n");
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
            "Main.java:10: String.split with a pattern that is no literal",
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
    // What the runtime asks an exception for has one answer.
    stops(
        "    static class Bad extends RuntimeException {\n        @Override public String getMessage() { return \"x\"; }\n    }\n    static void f() { throw new Bad(); }",
        &["Main.java:2: the exception Main.Bad with a getMessage of its own"],
    );
    stops(
        "    static class A {}\n    static class B implements Comparable<A> {\n        public int compareTo(A a) { return 0; }\n    }\n    static int f() { return new B().compareTo(new A()); }",
        &["Main.java:3: the class Main.B, which is Comparable to another type"],
    );
    // The object is not there yet when its fields are made.
    stops(
        "    static class A {\n        A() { hook(); }\n        void hook() {}\n    }\n    static class B extends A {\n        @Override void hook() {}\n    }\n    static A f() { return new B(); }",
        &[
            "Main.java:3: a constructor that uses the object it makes, in a class with others below it (Main.A)",
        ],
    );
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
            "tabbook/BookReader.java:28: the JVM runtime has no java.io.BufferedReader.new(Reader)",
            "tabbook/BookReader.java:28: the JVM runtime has no java.io.InputStreamReader.new(InputStream)",
            "tabbook/BookReader.java:28: the JVM runtime has no java.lang.System.in",
            "tabbook/BookReader.java:29: the JVM runtime has no java.nio.file.Files.newBufferedReader(Path)",
            "tabbook/BookReader.java:29: the JVM runtime has no java.nio.file.Path.of(String,String[])",
            "tabbook/BookReader.java:32: the JVM runtime has no java.io.BufferedReader.readLine()",
            "tabbook/BookReader.java:49: the JVM runtime has no java.util.Collection.isEmpty()",
            "tabbook/BookReader.java:52: the JVM runtime has no String.split with the pattern \"\\\\s+\"",
            "tabbook/Main.java:45: the JVM runtime has no java.nio.file.Files.writeString(Path,CharSequence,OpenOption[])",
            "tabbook/Main.java:46: the JVM runtime has no java.util.Collection.size()",
            "tabbook/Main.java:48: the JVM runtime has no java.util.Collection.stream()",
            "tabbook/Main.java:49: the JVM runtime has no java.util.stream.Stream.filter(Predicate)",
            "tabbook/Main.java:50: the JVM runtime has no java.util.stream.Stream.map(Function)",
            "tabbook/Main.java:51: the JVM runtime has no java.util.stream.Collectors.joining(CharSequence)",
            "tabbook/Main.java:51: the JVM runtime has no java.util.stream.Stream.collect(Collector)",
            "tabbook/Options.java:13: the JVM runtime has no java.util.ArrayList.new()",
            "tabbook/Options.java:13: the JVM runtime has no java.util.ArrayList.new(Collection)",
            "tabbook/SortKey.java:21: the JVM runtime has no java.util.Comparator.comparing(Function)",
            "tabbook/SortKey.java:22: the JVM runtime has no java.util.Comparator.comparingDouble(ToDoubleFunction)",
            "tabbook/SortKey.java:22: the JVM runtime has no java.util.Comparator.reversed()",
            "tabbook/Tab.java:46: the JVM runtime has no java.util.stream.DoubleStream.sum()",
            "tabbook/Tab.java:46: the JVM runtime has no java.util.stream.Stream.mapToDouble(ToDoubleFunction)",
            "tabbook/TabBook.java:12: the JVM runtime has no java.util.HashMap.new()",
            "tabbook/TabBook.java:14: the JVM runtime has no java.util.TreeMap.new()",
            "tabbook/TabBook.java:17: the JVM runtime has no java.util.Map.get(Object)",
            "tabbook/TabBook.java:20: the JVM runtime has no java.util.Map.put(Object,Object)",
            "tabbook/TabBook.java:24: the JVM runtime has no java.util.Map.merge(Object,Object,BiFunction)",
            "tabbook/TabBook.java:30: the JVM runtime has no java.util.Map.putIfAbsent(Object,Object)",
            "tabbook/TabBook.java:50: the JVM runtime has no java.util.List.sort(Comparator)",
            "tabbook/TabBook.java:55: the JVM runtime has no java.util.Collections.unmodifiableMap(Map)",
            "tabbook/TextReport.java:18: the JVM runtime has no java.util.Map.entrySet()",
        ]
    );
}

/// The frontend's fixtures have the shapes it was made for. The rules can write
/// all of them: what is left is for the runtime to have. `outside` and
/// `writes` are not here, for types that no runtime file has are in their
/// fields and parameters.
#[test]
fn the_skeletons_of_the_fixtures_compile() {
    let fixtures = repo().join("tests/fixtures/java");
    for name in ["changes", "modern", "nulls", "order", "raises", "shapes"] {
        let made = Made::of(&fixtures.join(name));
        let mut own = skeleton::java_outside(&made.program);
        own.retain(|u| !u.construct.starts_with("the JVM runtime has no "));
        assert!(own.is_empty(), "{name}: {own:?}");
        made.compiles();
    }
}
