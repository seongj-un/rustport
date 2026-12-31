//! The rules for interfaces whose values package variables hold (issue
//! #104): which interfaces those are, how a value and its methods are
//! written, what a method's receiver is, and what still stops. That the
//! result behaves as Go is `tests/go_registry.rs`.
//!
//! Needs Go (CI has it).

mod common;

use std::path::Path;
use std::time::Instant;

use rustport::frontend_go::extract_go;
use rustport::ir::{Item, Program, Unsupported};
use rustport::skeleton::{self, Rendered, Skeleton};

fn extract(files: &[(&str, &str)]) -> Program {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    common::write(&src.join("go.mod"), "module probe\n\ngo 1.27\n");
    for (name, text) in files {
        common::write(&src.join(name), text);
    }
    extract_go(Path::new(&src)).unwrap()
}

fn rendered(files: &[(&str, &str)]) -> (Skeleton, Rendered) {
    let program = extract(files);
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let s = skeleton::generate(&program, "probe");
    let r = s.render_alone();
    (s, r)
}

fn signature<'a>(s: &'a Skeleton, id: &str) -> &'a str {
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id == id)
        .unwrap_or_else(|| panic!("no slot {id}"));
    slot.signature
        .as_deref()
        .unwrap_or_else(|| panic!("{id} has no signature: {:?}", slot.unmapped))
}

fn has(text: &str, wanted: &[&str]) {
    for want in wanted {
        assert!(text.contains(want), "lacks {want:?}:\n{text}");
    }
}

fn lacks(text: &str, unwanted: &[&str]) {
    for not in unwanted {
        assert!(!text.contains(not), "has {not:?}:\n{text}");
    }
}

const HANDLERS: &str = "package main

import \"fmt\"

type Handler interface {
	Name() string
	Handle(args []string) error
}

type aHandler struct{}

func (aHandler) Name() string { return \"a\" }
func (aHandler) Handle(args []string) error { return nil }

type bHandler struct{ n int }

func (b *bHandler) Name() string { return fmt.Sprint(\"b\", b.n) }
func (b *bHandler) Handle(args []string) error { b.n += len(args); return nil }

var registry = map[string]Handler{\"a\": aHandler{}, \"b\": &bHandler{n: 1}}

func register(name string, h Handler) { late[name] = h }

func run(h Handler) error { return h.Handle(nil) }

func find(name string) (Handler, error) {
	h, ok := registry[name]
	if !ok {
		return nil, fmt.Errorf(\"no %s\", name)
	}
	return h, nil
}

func lookup(name string) (Handler, bool) {
	h, ok := registry[name]
	return h, ok
}

var late = map[string]Handler{}

func main() {
	register(\"c\", &bHandler{})
	h, _ := find(\"a\")
	if g, ok := lookup(\"b\"); ok {
		h = g
	}
	fmt.Println(run(h), h.Name(), len(late))
}
";

#[test]
fn values_are_shared_handles_and_pointers_implement_the_trait() {
    let (s, r) = rendered(&[("main.go", HANDLERS)]);
    let main = &r.files["src/main_go.rs"];
    has(
        main,
        &[
            "pub trait Handler {\n    fn name(&self) -> String;\n    fn handle(&self, args: &[String]) -> Result<(), go::Error>;\n}",
            // A type whose methods all have value receivers is a value of
            // the interface, by itself and behind a Go pointer.
            "impl Handler for AHandler {\n    fn name(&self) -> String {\n        AHandler::name(self)\n    }\n\n    fn handle(&self, args: &[String]) -> Result<(), go::Error> {\n        AHandler::handle(self, args)\n    }\n}",
            "impl Handler for go::Ptr<AHandler> {",
            // Only `*bHandler` is one, and a call borrows the value it
            // points at for as long as the method runs.
            "impl Handler for go::Ptr<BHandler> {\n    fn name(&self) -> String {\n        BHandler::name(&self.borrow())\n    }\n\n    fn handle(&self, args: &[String]) -> Result<(), go::Error> {\n        BHandler::handle(&mut self.borrow_mut(), args)\n    }\n}",
            // The cell keeps one map for every reader; a changed one is a
            // state.
            "static REGISTRY_CELL: std::cell::OnceCell<std::rc::Rc<HashMap<String, std::rc::Rc<dyn Handler>>>>",
            "pub fn registry() -> std::rc::Rc<HashMap<String, std::rc::Rc<dyn Handler>>> {",
            "pub static LATE_STATE: std::cell::RefCell<HashMap<String, std::rc::Rc<dyn Handler>>>",
        ],
    );
    lacks(main, &["impl Handler for BHandler", "Box<dyn Handler>"]);
    for (id, want) in [
        (
            "main_go::init_value_of_registry",
            "pub fn init_value_of_registry() -> HashMap<String, std::rc::Rc<dyn Handler>>",
        ),
        ("main_go::BHandler::name", "pub fn name(&self) -> String"),
        (
            "main_go::BHandler::handle",
            "pub fn handle(&mut self, mut args: &[String]) -> Result<(), go::Error>",
        ),
        // Kept by the function: the value itself. Only used: borrowed.
        (
            "main_go::register",
            "pub fn register(mut name: &str, mut h: std::rc::Rc<dyn Handler>)",
        ),
        (
            "main_go::run",
            "pub fn run(mut h: &dyn Handler) -> Result<(), go::Error>",
        ),
        (
            "main_go::find",
            "pub fn find(mut name: &str) -> Result<std::rc::Rc<dyn Handler>, go::Error>",
        ),
    ] {
        assert_eq!(signature(&s, id), want);
    }
    // `return h, ok` may give a nil handler with no error beside it.
    let lookup = s
        .slots
        .iter()
        .find(|slot| slot.id == "main_go::lookup")
        .unwrap();
    assert_eq!(lookup.signature, None);
    assert!(
        lookup.unmapped.as_deref().unwrap().contains("nil"),
        "{:?}",
        lookup.unmapped
    );
    has(
        &r.files["src/main.rs"],
        &[
            "    main_go::registry();\n    main_go::LATE_STATE.with(|_| ());\n    main_go::main();\n",
        ],
    );
}

/// An interface no package variable reaches keeps the rules it had: trait
/// blocks the model fills, `Box<dyn Trait>` values.
#[test]
fn an_interface_only_functions_use_is_as_before() {
    let text = HANDLERS
        .replace(
            "var registry = map[string]Handler{\"a\": aHandler{}, \"b\": &bHandler{n: 1}}\n",
            "",
        )
        .replace("var late = map[string]Handler{}\n", "")
        .replace("late[name] = h", "fmt.Println(name, h.Name())")
        .replace(
            "h, ok := registry[name]",
            "var h Handler = aHandler{}\n\tok := name != \"\"",
        )
        .replace(", len(late)", "");
    let (s, r) = rendered(&[("main.go", &text)]);
    let main = &r.files["src/main_go.rs"];
    has(
        main,
        &[
            "pub trait Handler {\n    fn name(&mut self) -> String;\n    fn handle(&mut self, args: &[String])",
        ],
    );
    lacks(main, &["Rc<dyn", "go::Ptr<AHandler>"]);
    assert_eq!(
        signature(&s, "main_go::find"),
        "pub fn find(mut name: &str) -> Result<Box<dyn Handler>, go::Error>"
    );
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id == "main_go::BHandler::name")
        .unwrap();
    assert_eq!(slot.owner.as_deref(), Some("Handler for BHandler"));
}

/// The interface is reached through a struct, a slice, a defined type and
/// another package's variable, and the type implements a second interface
/// no variable holds.
#[test]
fn interfaces_inside_other_types_are_found() {
    let (s, r) = rendered(&[
        (
            "main.go",
            "package main\n\nimport (\n\t\"fmt\"\n\n\t\"probe/internal/reg\"\n)\n\ntype up struct{ n int }\n\nfunc (u *up) Run() int { u.n++; return u.n }\nfunc (u *up) Label() string { return \"up\" }\n\ntype labeled interface{ Label() string }\n\nfunc show(l labeled) { fmt.Println(l.Label()) }\n\nfunc main() {\n\tu := &up{}\n\treg.Groups[\"x\"] = append(reg.Groups[\"x\"], reg.Entry{Job: u, Note: \"n\"})\n\tshow(u)\n\tfmt.Println(reg.Groups[\"x\"][0].Job.Run())\n}\n",
        ),
        (
            "internal/reg/reg.go",
            "package reg\n\ntype Job interface{ Run() int }\n\ntype Entry struct {\n\tJob  Job\n\tNote string\n}\n\ntype list []Entry\n\nvar Groups = map[string]list{}\n",
        ),
    ]);
    has(
        &r.files["src/reg.rs"],
        &[
            "pub trait Job {\n    fn run(&self) -> i64;\n}",
            "#[derive(Clone)]\npub struct Entry {\n    pub job: std::rc::Rc<dyn Job>,\n    pub note: String,\n}",
            "#[derive(Clone)]\npub struct List(pub Vec<Entry>);",
            "pub static GROUPS_STATE: std::cell::RefCell<HashMap<String, List>>",
        ],
    );
    has(
        &r.files["src/main_go.rs"],
        &[
            "impl crate::reg::Job for go::Ptr<Up> {\n    fn run(&self) -> i64 {\n        Up::run(&mut self.borrow_mut())\n    }\n}",
            // The other interface is not shared: a value of `Up` has it.
            "impl Labeled for Up {\n    fn label(&self) -> String {\n        Up::label(self)\n    }\n}",
        ],
    );
    assert_eq!(
        signature(&s, "main_go::Up::label"),
        "pub fn label(&self) -> String"
    );
}

/// What a method does with its receiver decides `&self` or `&mut self` in
/// a type that implements a shared interface: a use the analysis does not
/// know counts as a write.
#[test]
fn receivers_follow_what_the_method_writes() {
    // (receiver, body of `Run`, writes)
    let cases = [
        ("*T", "", false),
        ("*T", "out = r.n + len(r.items) + r.kid.n + r.arr[0]", false),
        ("*T", "for i, v := range r.items { out += i + v }", false),
        (
            "*T",
            "for k := range r.seen { out += len(k) + r.seen[k] }",
            false,
        ),
        ("*T", "if v, ok := r.seen[\"a\"]; ok { out = v }", false),
        ("*T", "fmt.Println(r.n, r.name)", false),
        ("*T", "out = r.size() + show(r) + len(r.b.String())", false),
        ("*T", "n := r.n; n++; out = n", false),
        ("*T", "arr := r.arr; arr[0] = 1; out = arr[0]", false),
        ("*T", "r.n = 1", true),
        ("*T", "r.n++", true),
        ("*T", "r.n += 2", true),
        ("*T", "r.arr[0] = 1", true),
        ("*T", "r.items[0] = 1", true),
        ("*T", "r.seen[\"a\"]++", true),
        ("*T", "delete(r.seen, \"a\")", true),
        ("*T", "clear(r.items)", true),
        ("*T", "copy(r.items, []int{1})", true),
        ("*T", "r.items = append(r.items, 1)", true),
        ("*T", "r.kid.n = 1", true),
        ("*T", "*r = T{}", true),
        ("*T", "p := &r.n; *p = 1", true),
        ("*T", "q := r; q.n = 1", true),
        ("*T", "xs := r.items; xs[0] = 1", true),
        ("*T", "for i := range r.items { r.items[i] = i }", true),
        ("*T", "for _, r.n = range r.items { }", true),
        ("*T", "func() { r.n++ }()", true),
        ("*T", "defer r.inc()", true),
        ("*T", "r.inc()", true),
        ("*T", "r.incTwice()", true),
        ("*T", "f := r.inc; f()", true),
        ("*T", "bump(r)", true),
        ("*T", "sort.Ints(r.items)", true),
        ("*T", "r.b.WriteString(\"x\")", true),
        ("*T", "last = r", true),
        // A local that holds a part of the receiver is followed: it
        // writes only when something is written through it.
        ("*T", "xs := r.items; out = xs[0] + len(xs[1:])", false),
        ("*T", "xs := r.items[1:]; ys := xs; ys[0] = 1", true),
        (
            "*T",
            "xs := r.items; xs = append(xs, 1); out = len(xs)",
            false,
        ),
        ("*T", "xs := r.items; sort.Ints(xs)", true),
        (
            "*T",
            "m := r.seen; v, ok := m[\"a\"]; if ok { out = v }",
            false,
        ),
        (
            "*T",
            "for _, row := range r.rows { out += len(row) + row[0] }",
            false,
        ),
        ("*T", "for _, row := range r.rows { row[0] = 1 }", true),
        ("*T", "row, ok := r.byName[\"a\"]; if ok { row[0]++ }", true),
        ("*T", "k := r.kid; out = k.n", false),
        ("*T", "k := r.kid; k.n = 1", true),
        ("*T", "k := *r.kid; k.n = 1; out = k.n", false),
        ("*T", "p := &r.items[0]; out = *p", false),
        ("*T", "p := &r.items[0]; *p = 1", true),
        ("*T", "fmt.Sscan(\"1\", &r.n)", true),
        // An interface no variable holds: written when a type that
        // implements it is.
        ("*T", "out = r.sizer.Size()", false),
        ("*T", "r.putter.Put(1)", true),
        ("*T", "s := r.sizer; out = s.Size()", false),
        ("*T", "p := r.putter; p.Put(1)", true),
        (
            "*T",
            "if s, ok := r.sizer.(two); ok { out = s.Size() }",
            false,
        ),
        (
            "*T",
            "switch s := r.sizer.(type) { case two: out = s.Size() }",
            false,
        ),
        ("*T", "out = measure(r.sizer)", false),
        ("*T", "putTo(r.putter)", true),
        // A value receiver writes its own copy, but for what the copy
        // shares with the value it was made from.
        ("T", "r.n++; r.arr[0] = 1; r.inc(); out = r.n", false),
        ("T", "r.items = nil; r.seen = nil", false),
        ("T", "r.items[0] = 1", true),
        ("T", "r.seen[\"a\"]++", true),
        ("T", "r.kid.n++", true),
        ("T", "sort.Ints(r.items)", true),
        ("T", "fill(r.seen)", true),
        ("T", "out = count(r.seen)", false),
        ("T", "xs := r.items; out = len(xs)", false),
        ("T", "xs := r.items; xs[0] = 1", true),
        ("T", "for _, row := range r.rows { out += len(row) }", false),
        ("T", "for _, row := range r.rows { row[0] = 1 }", true),
        ("T", "out = r.sizer.Size()", false),
    ];
    let mut text = String::from(
        "package main\n\nimport (\n\t\"fmt\"\n\t\"sort\"\n\t\"strings\"\n)\n\ntype Runner interface{ Run() int }\n\ntype kid struct{ n int }\n\nfunc fill(m map[string]int) { m[\"a\"] = 1 }\n\nfunc count(m map[string]int) int { return len(m) }\n\ntype sizer interface{ Size() int }\n\ntype two struct{}\n\nfunc (two) Size() int { return 2 }\n\nfunc measure(s sizer) int { return s.Size() }\n\ntype putter interface{ Put(n int) }\n\ntype box struct{ n int }\n\nfunc (b *box) Put(n int) { b.n = n }\n\nfunc putTo(p putter) { p.Put(2) }\n",
    );
    for (i, (receiver, body, _)) in cases.iter().enumerate() {
        // Each its own type, with the helpers it may call.
        let body = body
            .replace("T{}", &format!("T{i}{{}}"))
            .replace("show(", &format!("show{i}("))
            .replace("bump(", &format!("bump{i}("))
            .replace("last ", &format!("last{i} "));
        // Not a `*T`, which would reach the interfaces in it.
        if body.contains("last") {
            text.push_str(&format!("\nvar last{i} any\n"));
        }
        text.push_str(&format!(
            "\ntype T{i} struct {{\n\tn int\n\tname string\n\titems []int\n\tseen map[string]int\n\tarr [2]int\n\tkid *kid\n\tb strings.Builder\n\trows [][]int\n\tbyName map[string][]int\n\tsizer sizer\n\tputter putter\n}}\n\nfunc (t *T{i}) size() int {{ return len(t.items) + t.n }}\nfunc (t *T{i}) inc() {{ t.n++ }}\nfunc (t *T{i}) incTwice() {{ t.inc(); t.inc() }}\nfunc show{i}(t *T{i}) int {{ return t.n }}\nfunc bump{i}(t *T{i}) {{ t.n++ }}\nfunc (r {receiver}{i}) Run() (out int) {{\n\t{body}\n\treturn out\n}}\n"
        ));
    }
    text.push_str("\nvar all = map[string]Runner{\n");
    for i in 0..cases.len() {
        text.push_str(&format!("\t\"{i}\": &T{i}{{}},\n"));
    }
    text.push_str("}\n\nfunc main() { fmt.Println(len(all)) }\n");
    let program = extract(&[("main.go", &text)]);
    let module = &program.modules[0];
    for (i, (receiver, body, writes)) in cases.iter().enumerate() {
        let name = format!("T{i}");
        let Some(rustport::ir::Item::Class(class)) =
            module.items.iter().find(|item| item.name() == name)
        else {
            panic!("no {name}");
        };
        let run = class
            .methods
            .iter()
            .find(|m| m.function.name == "Run")
            .unwrap();
        assert_eq!(run.writes_receiver, *writes, "({receiver}) {{ {body} }}");
    }
}

/// A type implements the interface by value only when no method of it
/// changes what its copies share; a map of its own type is changed through
/// `&mut`.
#[test]
fn a_value_whose_copies_share_a_map_is_a_pointer() {
    let (s, r) = rendered(&[(
        "main.go",
        "package main\n\nimport \"fmt\"\n\ntype Counter interface{ Add(k string) int }\n\ntype seen struct{ m map[string]int }\n\nfunc (s seen) Add(k string) int { s.m[k]++; return s.m[k] }\n\nfunc (s seen) Len() int { return len(s.m) }\n\ntype set map[string]int\n\nfunc (s set) Add(k string) int { s[k]++; return s[k] }\n\nfunc fill(s set) { s[\"x\"] = 1 }\n\nfunc touch(s set) { s.Add(\"y\") }\n\nfunc read(s set) int { return s[\"x\"] }\n\nvar all = []Counter{seen{m: map[string]int{}}, set{}}\n\nfunc main() {\n\ts := set{}\n\tfill(s)\n\ttouch(s)\n\tfmt.Println(all[0].Add(\"a\"), all[1].Add(\"b\"), read(s))\n}\n",
    )]);
    let main = &r.files["src/main_go.rs"];
    has(
        main,
        &[
            "impl Counter for go::Ptr<Seen> {\n    fn add(&self, k: &str) -> i64 {\n        Seen::add(&mut self.borrow_mut(), k)\n",
            "impl Counter for go::Ptr<Set> {",
            "// Go's `Add` of `Seen` has a value receiver: what it assigns in the value itself is its own",
        ],
    );
    lacks(
        main,
        &[
            "impl Counter for Seen",
            "impl Counter for Set ",
            "Go's `Len` of `Seen`",
        ],
    );
    for (id, want) in [
        ("main_go::fill", "pub fn fill(mut s: &mut Set)"),
        ("main_go::touch", "pub fn touch(mut s: &mut Set)"),
        ("main_go::read", "pub fn read(mut s: &Set) -> i64"),
    ] {
        assert_eq!(signature(&s, id), want);
    }
}

/// Without a package variable that holds interface values nothing of this
/// applies: a value receiver that reads a part of its value through a local,
/// a loop or an interface is `&self`, as a plain read is.
#[test]
fn a_value_receiver_that_reads_is_a_shared_borrow() {
    let types = "package main

import \"fmt\"

type Expr interface{ Eval(env map[string]int) int }

type Num int

func (n Num) Eval(env map[string]int) int { return int(n) }

type Add struct{ X, Y Expr }

func (a Add) Eval(env map[string]int) int { return a.X.Eval(env) + a.Y.Eval(env) }

type Board struct {
	cells  [][]int
	points map[string][]int
	name   string
}

func (b Board) Sum() (s int) {
	for _, row := range b.cells {
		for _, v := range row {
			s += v
		}
	}
	return s
}
func (b Board) Width() int { first := b.cells[0]; return len(first) }
func (b Board) Point(k string) int { pts := b.points; p, ok := pts[k]; if !ok { return -1 }; return p[0] }
func (b Board) Name() string { p := &b.name; return *p }
func (b Board) Show() { fmt.Println(b.cells, b.points) }
";
    let main = "
func main() {
	b := Board{cells: [][]int{{1}}, name: \"x\"}
	b.Show()
	fmt.Println(b.Sum(), b.Width(), b.Point(\"a\"), b.Name(), Add{Num(1), Num(2)}.Eval(nil))
}
";
    let registry = "
type Shape interface{ Width() int; Sum() int }

var shapes = []Shape{Board{cells: [][]int{{1}}}}

func total() int { return shapes[0].Sum() }
";
    for (program, blocks) in [
        (format!("{types}{main}"), 0),
        // In a registry too, and the value itself is one of its values.
        (format!("{types}{registry}{main}"), 1),
    ] {
        let program = extract(&[("main.go", &program)]);
        let s = skeleton::generate(&program, "probe");
        let methods: Vec<_> = s
            .slots
            .iter()
            .filter(|slot| slot.id.starts_with("main_go::Board::") || slot.name == "eval")
            .collect();
        assert_eq!(methods.len(), 7);
        for slot in methods {
            let signature = slot.signature.as_deref().unwrap_or("not the rules'");
            assert!(signature.contains("fn "), "{}: {signature}", slot.id);
            assert!(signature.contains("(&self"), "{}: {signature}", slot.id);
        }
        let main = &s.render_alone().files["src/main_go.rs"];
        assert_eq!(main.matches("impl Shape for Board {").count(), blocks);
    }
}

/// A command that changes itself and walks the registry it is in has its
/// own methods called while it runs, and so has one that only reads itself
/// and calls a method that writes on every command: those methods get the
/// pointer, and so does a function they give it to.
#[test]
fn a_method_that_may_call_itself_again_gets_the_pointer() {
    let (s, r) = rendered(&[(
        "main.go",
        "package main

import \"fmt\"

type Command interface {
	Help() string
	Run()
	Reset()
}

type help struct{ calls int }

func (h *help) Help() string { return fmt.Sprint(h.calls) }
func (h *help) Reset()       { h.calls = 0 }
func (h *help) Run()         { h.calls++; walk(h) }
func (h *help) add(n int)    { h.calls += n }
func (h *help) same(this *help) bool { h.Run(); return this.calls == h.calls }

func walk(h *help) {
	bump(h)
	for _, c := range commands {
		fmt.Println(h.calls, c.Help())
	}
}
func bump(h *help) { h.add(1) }

type reset struct{ n int }

func (r *reset) Help() string { return \"resets\" }
func (r *reset) Reset()       { r.n = 0 }
func (r *reset) Run() {
	for _, c := range commands {
		c.Reset()
	}
	fmt.Println(r.n)
}

type list struct{ words []string }

func (l *list) Help() string { return l.words[0] }
func (l *list) Reset()       {}
func (l *list) Run() {
	words := l.words
	for _, w := range words {
		fmt.Println(w, commands[w].Help())
	}
}

var commands = map[string]Command{}

func install(name string, h *help) { commands[name] = h }

func main() {
	install(\"help\", &help{})
	commands[\"reset\"] = &reset{n: 7}
	commands[\"list\"] = &list{words: []string{\"help\"}}
	commands[\"reset\"].Run()
}
",
    )]);
    for (id, want) in [
        ("Help::help", "pub fn help(&self) -> String"),
        ("Help::reset", "pub fn reset(&mut self)"),
        ("Help::run", "pub fn run(this: &go::Ptr<Help>)"),
        ("Help::add", "pub fn add(&mut self, mut n: i64)"),
        (
            "Help::same",
            "pub fn same(this: &go::Ptr<Help>, mut this_: &go::Ptr<Help>) -> bool",
        ),
        ("walk", "pub fn walk(mut h: &go::Ptr<Help>)"),
        ("bump", "pub fn bump(mut h: &mut Help)"),
        ("Reset::reset", "pub fn reset(&mut self)"),
        ("Reset::run", "pub fn run(this: &go::Ptr<Reset>)"),
        // Nothing of `list` writes: it may be borrowed again.
        ("List::run", "pub fn run(&self)"),
        // What a registry gets is the pointer, not a copy of the value.
        (
            "install",
            "pub fn install(mut name: &str, mut h: &go::Ptr<Help>)",
        ),
    ] {
        assert_eq!(signature(&s, &format!("main_go::{id}")), want);
    }
    has(
        &r.files["src/main_go.rs"],
        &[
            "// A method of `Help` that takes `this` may have one of the same value called",
            "    fn run(&self) {\n        Help::run(self)\n    }",
            "    fn reset(&self) {\n        Help::reset(&mut self.borrow_mut())\n    }",
            "    fn run(&self) {\n        List::run(&self.borrow())\n    }",
        ],
    );
}

/// Issue #231: a command also calls itself again through a function literal
/// that is a package variable's value or in one, a function that is, or a
/// method taken from a value of the registry. Function values that reach no
/// command leave the ones that call them alone. (A slice or map of functions
/// in a package variable stops, whatever they call.)
#[test]
fn a_command_that_calls_itself_through_a_function_value_gets_the_pointer() {
    let text = "package main

import \"fmt\"

type Command interface {
	Run()
	Help() string
}

var commands = map[string]Command{}

VARS

type help struct{ n int }

func (h *help) Run() {
	h.n++
	if h.n < 3 {
		CALL
	}
}
func (h *help) Help() string { return fmt.Sprint(h.n) }

func main() {
	commands[\"help\"] = &help{}
	commands[\"help\"].Run()
}
";
    for (again, vars, call) in [
        (
            true,
            "var dispatch = func(name string) { commands[name].Run() }",
            "dispatch(\"help\")",
        ),
        (
            true,
            "func runAll() { for _, c := range commands { c.Run() } }\n\ntype table struct{ all func() }\n\nvar actions = table{all: runAll}",
            "actions.all()",
        ),
        (
            true,
            "var hooks = [1]func(){func() { func() { fmt.Println(commands[\"help\"].Help()) }() }}",
            "for _, hook := range hooks { hook() }",
        ),
        (
            true,
            "",
            "show := commands[\"help\"].Help; fmt.Println(show())",
        ),
        (
            false,
            "var twice = func(n int) int { return n * 2 }",
            "h.n = twice(h.n)",
        ),
        (
            false,
            "type point struct{ x int }\n\nfunc (p point) get() int { return p.x }",
            "get := point{4}.get; h.n = get()",
        ),
    ] {
        let program = extract(&[("main.go", &text.replace("VARS", vars).replace("CALL", call))]);
        assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
        let run = program.modules[0].items.iter().find_map(|i| match i {
            Item::Class(c) if c.name == "help" => c
                .methods
                .iter()
                .find(|m| m.function.name == "Run")
                .map(|m| (m.function.reentrant, m.writes_receiver)),
            _ => None,
        });
        assert_eq!(run, Some((again, true)), "{vars}\n{call}");
    }
    let s = rendered(&[(
        "main.go",
        &text
            .replace(
                "VARS",
                "var dispatch = func(name string) { commands[name].Run() }",
            )
            .replace("CALL", "dispatch(\"help\")"),
    )])
    .0;
    assert_eq!(
        signature(&s, "main_go::Help::run"),
        "pub fn run(this: &go::Ptr<Help>)"
    );
}

/// A struct that holds the commands and is a package variable itself is
/// borrowed again by the commands it calls: its methods, too, follow what
/// they do. One that only functions hold keeps `&mut self`.
#[test]
fn a_registry_struct_is_borrowed_for_what_its_methods_do() {
    let text = "package main

import \"fmt\"

type Command interface{ Run() }

type registry struct {
	cmds  map[string]Command
	calls int
}

func newRegistry() *registry { return &registry{cmds: map[string]Command{}} }

func (r *registry) Add(name string, c Command) { r.cmds[name] = c }
func (r *registry) Len() int                   { return len(r.cmds) }
func (r *registry) Both() int                  { return r.Len() + r.calls }
func (r *registry) Dispatch(name string)       { r.calls++; r.cmds[name].Run() }

func setup(r *registry) { r.Add(\"help\", help{}) }
func start(r *registry) { r.Dispatch(\"help\") }
func size(r *registry) int { return r.Len() }

type help struct{}

func (help) Run() { fmt.Println(VAR.Len(), VAR.Both()) }

var VAR = newRegistry()

func main() {
	setup(VAR)
	start(VAR)
	fmt.Println(size(VAR))
}
";
    let s = rendered(&[("main.go", &text.replace("VAR", "commands"))]).0;
    for (id, want) in [
        (
            "Registry::add",
            "pub fn add(&mut self, mut name: &str, mut c: std::rc::Rc<dyn Command>)",
        ),
        ("Registry::len", "pub fn len(&self) -> i64"),
        ("Registry::both", "pub fn both(&self) -> i64"),
        (
            "Registry::dispatch",
            "pub fn dispatch(this: &go::Ptr<Registry>, mut name: &str)",
        ),
        ("setup", "pub fn setup(mut r: &mut Registry)"),
        ("start", "pub fn start(mut r: &go::Ptr<Registry>)"),
        ("size", "pub fn size(mut r: &Registry) -> i64"),
        ("new_registry", "pub fn new_registry() -> Registry"),
    ] {
        assert_eq!(signature(&s, &format!("main_go::{id}")), want);
    }
    let local = text
        .replace("VAR.Len(), VAR.Both()", "1, 2")
        .replace("var VAR = newRegistry()\n", "")
        .replace("setup(VAR)", "r := newRegistry()\n\tsetup(r)")
        .replace("start(VAR)", "start(r)")
        .replace("size(VAR)", "size(r)");
    let s = rendered(&[("main.go", &local)]).0;
    for (id, want) in [
        ("Registry::len", "pub fn len(&mut self) -> i64"),
        (
            "Registry::dispatch",
            "pub fn dispatch(&mut self, mut name: &str)",
        ),
        ("start", "pub fn start(mut r: &mut Registry)"),
        ("size", "pub fn size(mut r: &mut Registry) -> i64"),
    ] {
        assert_eq!(signature(&s, &format!("main_go::{id}")), want);
    }
}

/// Issue #231: a registry that is a value in another struct is borrowed with
/// that struct, so its methods follow what they do as well, and so do the
/// ones of the struct that only call those. There is no pointer to the
/// registry alone. What no package variable holds keeps `&mut self`.
#[test]
fn a_registry_in_a_field_is_borrowed_for_what_its_methods_do() {
    let text = "package main

import \"fmt\"

type Command interface{ Run() }

type Registry struct {
	cmds  map[string]Command
	calls int
}

func (r *Registry) Add(name string, c Command) { r.cmds[name] = c }
func (r *Registry) Len() int                   { return len(r.cmds) }
func (r *Registry) Run(name string)            { r.cmds[name].Run() }
func (r *Registry) Count(name string)          { r.calls++; r.cmds[name].Run() }

type Group struct{ registry Registry }

func (g *Group) Len() int { return g.registry.Len() }

type App struct {
	commands Registry
	groups   []Group
	title    string
}

func (a *App) Show()            { fmt.Println(a.title, a.commands.Len()) }
func (a *App) Rename(to string) { a.title = to }

type Other struct{ cmds map[string]Command }

func (o *Other) Len() int { return len(o.cmds) }

type Plain struct{ n int }

func (p *Plain) Get() int { return p.n }

var app = &App{commands: Registry{cmds: map[string]Command{}}, title: \"app\"}

type help struct{}

func (help) Run() { fmt.Println(\"help\") }

func main() {
	app.commands.Add(\"help\", help{})
	app.Rename(\"tool\")
	app.Show()
	app.commands.Run(\"help\")
	app.commands.Count(\"help\")
	o, p := &Other{}, &Plain{}
	fmt.Println(o.Len(), p.Get())
	for i := range app.groups {
		fmt.Println(app.groups[i].Len())
	}
}
";
    let s = rendered(&[("main.go", text)]).0;
    for (id, want) in [
        (
            "Registry::add",
            "pub fn add(&mut self, mut name: &str, mut c: std::rc::Rc<dyn Command>)",
        ),
        ("Registry::len", "pub fn len(&self) -> i64"),
        ("Registry::run", "pub fn run(&self, mut name: &str)"),
        ("Registry::count", "pub fn count(&mut self, mut name: &str)"),
        ("Group::len", "pub fn len(&self) -> i64"),
        ("App::show", "pub fn show(&self)"),
        ("App::rename", "pub fn rename(&mut self, mut to: String)"),
        ("Other::len", "pub fn len(&mut self) -> i64"),
        ("Plain::get", "pub fn get(&mut self) -> i64"),
    ] {
        assert_eq!(signature(&s, &format!("main_go::{id}")), want);
    }
}

/// A registry and one command, before the variable that has the registry.
const REGISTRY: &str = "package main

import \"fmt\"

type Command interface{ Run() }

type Registry struct {
	cmds  map[string]Command
	calls int
}

func (r *Registry) Add(name string, c Command) { r.cmds[name] = c }
func (r *Registry) Len() int                   { return len(r.cmds) }
func (r *Registry) Run(name string)            { r.cmds[name].Run() }
func (r *Registry) Count(name string)          { r.calls++; r.cmds[name].Run() }

type help struct{}

func (help) Run() { HELP }

type App struct {
	commands Registry
	title    string
}

func (a *App) Show() { fmt.Println(a.title) }

func set(s *string) { *s = \"x\" }

func main() {
	REG.Add(\"help\", help{})
	REG.Run(\"help\")
	REG.Count(\"help\")
}

";

/// Issue #231: a registry that is a variable or a field itself has no
/// pointer its methods could take, so what a command does with it while one
/// of them runs would end the program with `RefCell already borrowed`. That
/// stops with a reason when one of the two changes it.
#[test]
fn a_registry_in_place_that_its_command_uses_again_stops() {
    const APP: &str = "var app = &App{commands: Registry{cmds: map[string]Command{}}}";
    const POINTER: &str = "var app = &App{commands: &Registry{cmds: map[string]Command{}}}";
    const VALUE: &str = "var reg = Registry{cmds: map[string]Command{}}";
    const SHOWN: &str =
        "var reg = Registry{cmds: map[string]Command{}}\nfunc usage() { fmt.Println(reg.Len()) }";
    const HOOKS: &str = "var reg = Registry{cmds: map[string]Command{}}\nvar hooks = map[string]func(){\"a\": func() { fmt.Println(reg.calls) }}";
    const BOTH: &str = "var reg = &Registry{cmds: map[string]Command{}}\nvar app = &App{}";
    const ALONE: &str = "var reg = &Registry{cmds: map[string]Command{}}";
    // (the methods that stop, the variable, what `help` does)
    let cases: [(&[&str], &str, &str); 20] = [
        (&[], APP, "fmt.Println(\"help\")"),
        (&["Count"], APP, "fmt.Println(app.commands.Len())"),
        // What the registry is in is borrowed with it.
        (&["Count"], APP, "fmt.Println(app.title)"),
        (&["Count"], APP, "app.Show()"),
        (&["Run", "Count"], APP, "app.title = \"x\""),
        (&["Run", "Count"], APP, "set(&app.title)"),
        (&["Run", "Count"], APP, "app.commands.Add(\"x\", help{})"),
        (&["Run", "Count"], APP, "delete(app.commands.cmds, \"x\")"),
        // Only the registry is, where the field is a pointer.
        (&["Count"], POINTER, "fmt.Println(app.commands.Len())"),
        (&[], POINTER, "app.title = \"x\""),
        (&[], VALUE, "fmt.Println(\"help\")"),
        (&["Count"], VALUE, "fmt.Println(reg.calls)"),
        (&["Run", "Count"], VALUE, "reg.calls++"),
        (&["Run", "Count"], VALUE, "reg = Registry{}"),
        (&["Count"], SHOWN, "usage()"),
        (&["Count"], HOOKS, "hooks[\"a\"]()"),
        // One type both ways: the field has no pointer to give.
        (&[], BOTH, "fmt.Println(\"help\")"),
        (&["Count"], BOTH, "fmt.Println(reg.Len())"),
        (&[], ALONE, "fmt.Println(reg.Len())"),
        (&[], ALONE, "reg.calls++"),
    ];
    for (stops, var, help) in cases {
        let registry = if var.contains("reg =") {
            "reg"
        } else {
            "app.commands"
        };
        let mut text = REGISTRY.replace("HELP", help).replace("REG", registry) + var;
        if var == POINTER {
            text = text.replace("commands Registry", "commands *Registry");
        }
        let found: Vec<String> = stops_but_untyped(&text)
            .into_iter()
            .map(|u| {
                assert_eq!(
                    u.construct,
                    "registry that is not behind a pointer, used again while one of its methods runs, which one of them changes"
                );
                u.excerpt
            })
            .collect();
        let want: Vec<&str> = text
            .lines()
            .filter(|l| {
                stops
                    .iter()
                    .any(|m| l.contains(&format!("(r *Registry) {m}(")))
            })
            .collect();
        assert_eq!(found, want, "{var}\n{help}");
    }
    // No method takes the pointer where a field may be what it is called on.
    let count = |var: &str, help: &str| {
        let text = REGISTRY.replace("HELP", help).replace("REG", "reg") + var;
        let s = rendered(&[("main.go", &text)]).0;
        signature(&s, "main_go::Registry::count").to_string()
    };
    assert_eq!(
        count(BOTH, "fmt.Println(\"help\")"),
        "pub fn count(&mut self, mut name: &str)"
    );
    assert_eq!(
        count(ALONE, "fmt.Println(reg.Len())"),
        "pub fn count(this: &go::Ptr<Registry>, mut name: &str)"
    );
}

/// The methods that stop because the registry they run on is in place and
/// used again.
fn in_place_stops(text: &str) -> Vec<String> {
    extract(&[("main.go", text)])
        .unsupported
        .into_iter()
        .filter(|u| {
            u.construct
                .starts_with("registry that is not behind a pointer")
        })
        .map(|u| u.excerpt)
        .collect()
}

/// Issue #231: a function literal in the length of an array type is part of
/// the type and never runs. One in the signature of a function ended the
/// frontend with a panic when it had a named result with a pointer.
#[test]
fn a_literal_in_the_type_of_a_function_is_no_use_of_a_registry() {
    let registry = REGISTRY
        .replace("HELP", "fmt.Println(size([1]int{}))")
        .replace("REG", "reg")
        + "var reg = Registry{cmds: map[string]Command{}}\n";
    let text = |size: &str| format!("{registry}{size}\n");
    for size in [
        "func size(a [len([1]func() *Registry{func() (r *Registry) { r = &reg; r.calls++; return }})]int) int { return len(a) }",
        "func size(a [1]int) (b [len([1]func() *Registry{func() (r *Registry) { r = &reg; r.calls++; return }})]int) { return a }",
        "type box [1]int\nfunc (b box) all(a [len([1]func() (r *Registry){func() (r *Registry) { r = &reg; r.calls++; return }})]int) int { return len(a) }\nfunc size(a [1]int) int { return box{}.all(a) }",
    ] {
        assert_eq!(in_place_stops(&text(size)), [""; 0], "{size}");
    }
    // The same one in the body does run.
    let found = in_place_stops(&text(
        "func size(a [1]int) int { return func() (r *Registry) { r = &reg; r.calls++; return }().calls }",
    ));
    assert_eq!(found.len(), 2, "{found:?}");
}

/// Issue #231: to put a pointer to a registry in another place is no use of
/// the registry. Something that goes through one is, for the value may be
/// the one a method runs on. A tree of commands, for which Go prints
/// `hello you [a]`, stopped at its `Add`. It is the same for the fields of a
/// type with a name (`type List []*Command`), which were not looked into.
#[test]
fn a_pointer_that_is_only_put_somewhere_is_no_use_of_a_registry() {
    const TREE: &str = "package main

import (
	\"fmt\"
	\"os\"
)

type Handler interface{ Run(args []string) }

type Command struct {
	name    string
	subs    []*Command
	by      map[string]*Command
	parent  *Command
	handler Handler
	runs    int
	app     *App
}

type App struct {
	title string
	main  Command
}

type undo struct{ c *Command }

func (c *Command) Exec(args []string) {
	if len(args) > 0 {
		for _, s := range c.subs {
			if s.name == args[0] {
				s.Exec(args[1:])
				return
			}
		}
	}
	c.handler.Run(args)
}

func (c *Command) up() *Command { return c.parent }

func (c *Command) tick() { c.runs++ }

func show(c *Command) { fmt.Println(c.name) }

type hello struct{ who string }

func (h hello) Run(args []string) { fmt.Println(\"hello\", h.who, args) }

var root Command

func main() {
	root.subs = append(root.subs, &Command{name: \"hello\", handler: hello{\"you\"}})
	root.M(root.subs[0])
	root.Exec(os.Args[1:])
}

func (c *Command) M(s *Command) ";
    let cases = [
        (false, "{ c.subs = append(c.subs, s) }"),
        (false, "{ c.runs++; c.by[s.name], c.parent = s, s }"),
        (false, "{ c.runs += len(c.subs) + len(c.by) }"),
        (
            false,
            "{ c.runs++; if c.parent == nil { s.parent = c.parent } }",
        ),
        (false, "{ c.runs++; delete(c.by, s.name); clear(c.by) }"),
        (false, "{ kids := c.subs; c.subs = append(kids, s) }"),
        (
            false,
            "{ c.runs++; for _, k := range c.subs { s.subs = append(s.subs, k) } }",
        ),
        (false, "{ c.runs++; copy(c.subs[1:], c.subs) }"),
        // `Group{r: g.r}`, and the value it runs on in one of another type.
        (
            false,
            "*Command { c.runs++; return &Command{parent: c.parent, subs: []*Command{c.parent}} }",
        ),
        (false, "*undo { c.runs++; u := &undo{c: c}; return u }"),
        // What it returns is used when it no longer runs.
        (
            false,
            "(last *Command) { last = c.subs[0]; c.subs = c.subs[1:]; return }",
        ),
        (
            false,
            "(*Command, bool) { c.runs++; got, ok := c.by[s.name]; return got, ok }",
        ),
        // It calls nothing: only a pointer to itself would be the same one.
        (false, "{ c.runs++; c.parent.runs++ }"),
        (
            false,
            "*Command { last := c.subs[0]; c.subs = c.subs[1:]; last.parent = nil; return last }",
        ),
        // One to what it is in is to a value that is borrowed with it.
        (true, "{ c.runs++; c.app.title = c.name }"),
        (true, "{ c.runs++; a := c.app; fmt.Println(a.title) }"),
        (false, "{ c.runs++; c.app = s.app }"),
        (true, "{ c.tick(); c.parent.runs++ }"),
        (true, "{ c.tick(); fmt.Println(c.subs[0].name) }"),
        (true, "{ c.tick(); *c.parent = Command{} }"),
        (true, "{ c.tick(); show(c.parent) }"),
        (
            true,
            "{ c.tick(); for _, k := range c.subs { k.Exec(nil) } }",
        ),
        // The pointer goes through other variables first.
        (true, "{ c.tick(); p := c.parent; q := p; q.runs++ }"),
        (
            true,
            "{ c.tick(); if p, ok := c.by[s.name]; ok { p.runs++ } }",
        ),
        (
            true,
            "{ c.tick(); ps := []*Command{c.parent}; ps[0].runs++ }",
        ),
        (
            true,
            "{ c.tick(); ps := make([]*Command, 1); copy(ps, c.subs); ps[0].runs++ }",
        ),
        (true, "{ c.tick(); u := undo{c.parent}; u.c.runs++ }"),
        (
            true,
            "{ c.tick(); var p any = c.parent; p.(*Command).runs++ }",
        ),
        (true, "{ c.tick(); p := c.parent; func() { p.runs++ }() }"),
        // Or comes from a function it calls.
        (true, "{ c.tick(); c.up().runs++ }"),
        (
            true,
            "{ c.tick(); f := func() (p *Command) { p = c.parent; return }; f().runs++ }",
        ),
    ];
    let named = TREE
        .replace("subs    []*Command", "subs    List")
        .replace("by      map[string]*Command", "by      Set")
        .replace("parent  *Command", "parent  Up")
        .replace(
            "type undo ",
            "type List []*Command\ntype Set map[string]*Command\ntype Up *Command\n\ntype undo ",
        );
    for (stops, method) in cases {
        for tree in [TREE, &named] {
            // An `any` with an `Up` in it has no `*Command`.
            let method = match tree == TREE {
                true => method.to_string(),
                false => method.replace("p.(*Command).runs", "p.(Up).runs"),
            };
            let found = in_place_stops(&format!("{tree}{method}\n"));
            let want = usize::from(stops);
            assert_eq!(found.len(), want, "{method}: {found:?}");
            assert!(found.iter().all(|l| l.contains(") M(")), "{found:?}");
        }
    }
    // An array, a method of the named type, which is given the pointers
    // whatever it does with them, and one name in another.
    for (stops, fields, method) in [
        (true, "two Pair", "{ c.tick(); c.two[0].runs++ }"),
        (false, "two Pair", "{ c.runs++; c.two[0] = s }"),
        (true, "kids List", "{ c.tick(); c.kids.each() }"),
        (true, "kids List", "{ c.tick(); c.runs += c.kids.size() }"),
        (false, "kids List", "{ c.tick(); c.runs += len(c.kids) }"),
        (true, "all Lists", "{ c.tick(); show(c.all[0][0]) }"),
        (
            false,
            "all Lists",
            "{ c.tick(); c.all = append(c.all, List{s}) }",
        ),
    ] {
        let text = TREE.replace("runs    int\n", &format!("runs    int\n\t{fields}\n"));
        let types = "type List []*Command\ntype Lists []List\ntype Pair [2]*Command\n\nfunc (l List) each() {\n\tfor _, c := range l {\n\t\tshow(c)\n\t}\n}\nfunc (l List) size() int { return len(l) }\n";
        let found = in_place_stops(&format!("{text}{method}\n\n{types}"));
        assert_eq!(found.len(), usize::from(stops), "{method}: {found:?}");
    }
}

/// Issue #231: a command of one registry may run another of the same type
/// (`tool remote add origin`, for which Go prints `add [origin]`). The two
/// are told apart where each command is only ever made for one of them, and
/// none is taken from one to the other.
#[test]
fn registries_of_one_type_with_commands_of_their_own_are_told_apart() {
    const GROUPS: &str = "package main

import (
	\"fmt\"
	\"os\"
)

type Command interface {
	Name() string
	Run(args []string)
}

type entry struct {
	name string
	cmd  Command
}

type Group struct {
	cmds  map[string]Command
	all   []entry
	calls int
}

func (g *Group) Add(name string, c Command) { g.cmds[name] = c }
func (g *Group) Put(c Command)              { g.all = append(g.all, entry{c.Name(), c}); g.Add(c.Name(), c) }
func (g *Group) Show() {
	for name, c := range g.cmds {
		fmt.Println(name, c.Name())
	}
}
func (g *Group) Dispatch(args []string) {
	g.calls++
	g.cmds[args[0]].Run(args[1:])
}

type remoteCmd struct{}

func (remoteCmd) Name() string      { return \"remote\" }
func (remoteCmd) Run(args []string) { remote.Dispatch(args) }

type addCmd struct{ n int }

func (addCmd) Name() string      { return \"add\" }
func (addCmd) Run(args []string) { ADD }

var _ Command = (*addCmd)(nil)

";
    const EMPTY: &str = "var root = Group{cmds: map[string]Command{}}\nvar remote = Group{cmds: map[string]Command{}}\n";
    const FULL: &str = "var root = Group{cmds: map[string]Command{\"remote\": remoteCmd{}}}\nvar remote = Group{cmds: map[string]Command{\"add\": &addCmd{1}}}\n";
    const ADD: &str = "root.Add(\"remote\", remoteCmd{}); remote.Add(\"add\", addCmd{})";
    const PRINT: &str = "fmt.Println(\"add\", args)";
    // (stops, the variables and more, what `add` does, what `main` does)
    let cases = [
        (false, EMPTY, PRINT, ADD.to_string()),
        (false, FULL, PRINT, "root.Show()".to_string()),
        (
            false,
            EMPTY,
            PRINT,
            "root.Put(&remoteCmd{}); remote.cmds[\"add\"] = addCmd{}; remote.Show()".to_string(),
        ),
        // `remote` is used again while it runs.
        (true, EMPTY, "fmt.Println(remote.calls)", ADD.to_string()),
        (true, EMPTY, "root.Show()", ADD.to_string()),
        (
            true,
            EMPTY,
            PRINT,
            format!("{ADD}; remote.Add(\"self\", remoteCmd{{}})"),
        ),
        // A command of `root` may be in `remote` too.
        (
            true,
            EMPTY,
            PRINT,
            format!("{ADD}; remote.cmds[\"r\"] = root.cmds[\"remote\"]"),
        ),
        (
            true,
            EMPTY,
            PRINT,
            format!("{ADD}; for n, c := range root.cmds {{ remote.Add(n, c) }}"),
        ),
        (
            true,
            EMPTY,
            PRINT,
            format!("{ADD}; remote.cmds = root.cmds"),
        ),
        (true, EMPTY, PRINT, format!("{ADD}; remote = root")),
        (
            true,
            EMPTY,
            PRINT,
            format!("{ADD}; p := &remote; p.Add(\"r\", remoteCmd{{}})"),
        ),
        (
            true,
            EMPTY,
            PRINT,
            format!("{ADD}; run := root.cmds[\"remote\"].Run; run(nil)"),
        ),
        // It is not known which one a value that has a name is for.
        (
            true,
            EMPTY,
            PRINT,
            "c := remoteCmd{}; root.Add(\"remote\", c); remote.Add(\"add\", addCmd{})".to_string(),
        ),
        // Nor one that a package variable or a field of its own type has.
        (
            true,
            "ONE",
            PRINT,
            "root.Add(\"remote\", one); remote.Add(\"add\", addCmd{}); remote.Add(\"self\", one)"
                .to_string(),
        ),
        (
            true,
            "FIELD",
            PRINT,
            "root.Add(\"remote\", app.one); remote.Add(\"add\", addCmd{}); remote.Add(\"self\", app.one)"
                .to_string(),
        ),
        // One of the shared interface is put somewhere where it is read.
        (
            true,
            "SHARED",
            PRINT,
            "root.Add(\"remote\", one); remote.Add(\"add\", addCmd{}); remote.Add(\"self\", one)"
                .to_string(),
        ),
    ];
    for (stops, vars, add, setup) in cases {
        let vars = match vars {
            "ONE" => format!("{EMPTY}var one = &remoteCmd{{}}\n"),
            "FIELD" => format!("{EMPTY}var app = struct{{ one *remoteCmd }}{{&remoteCmd{{}}}}\n"),
            "SHARED" => format!("{EMPTY}var one Command = &remoteCmd{{}}\n"),
            vars => vars.to_string(),
        };
        let text = format!(
            "{}{vars}\nfunc main() {{\n\t{setup}\n\troot.Dispatch(os.Args[1:])\n}}\n",
            GROUPS.replace("ADD", add)
        );
        let want: &[&str] = if stops {
            &["func (g *Group) Dispatch(args []string) {"]
        } else {
            &[]
        };
        assert_eq!(in_place_stops(&text), want, "{vars}{add}\n{setup}");
    }
}

/// Issue #231: a command that has a pointer to the registry is a type the
/// model writes, but the functions it calls borrow the registry for what they
/// do, so the methods have to as well. The frontend says of which types this
/// is so (`by_effect`).
#[test]
fn a_registry_that_a_command_points_at_is_borrowed_for_what_is_done_with_it() {
    let text = "package main

import \"fmt\"

type Command interface{ Name() string; Run() }

type Registry struct{ cmds []Command }

func (r *Registry) Add(c Command) { r.cmds = append(r.cmds, c) }
func (r *Registry) Names() []string {
	var names []string
	for _, c := range r.cmds {
		names = append(names, c.Name())
	}
	return names
}

type App struct {
	commands Registry
	title    string
}

func (a *App) Title() string    { return a.title }
func (a *App) Rename(to string) { a.title = to }

type version struct{}

func (version) Name() string { return \"version\" }
func (version) Run()         { fmt.Println(\"v1\") }

type help struct{ reg *Registry }

func (h *help) Name() string { return \"help\" }
func (h *help) Run()         { fmt.Println(h.reg.Names()) }

type about struct{ app *App }

func (a about) Name() string { return \"about\" }
func (a about) Run()         { fmt.Println(a.app.Title()) }

type Other struct{ cmds []Command }

func (o *Other) Len() int { return len(o.cmds) }

var builtins = []Command{version{}}

func printAll(r *Registry) {
	for _, n := range r.Names() {
		fmt.Println(n)
	}
}

func dispatch(a *App) { fmt.Println(a.Title(), a.commands.Names()) }

func size(o *Other) int { return o.Len() }

func main() {
	r, a := &Registry{}, &App{title: \"app\"}
	for _, c := range builtins {
		r.Add(c)
	}
	r.Add(&help{reg: r})
	r.Add(about{app: a})
	a.Rename(\"tool\")
	printAll(r)
	dispatch(a)
	fmt.Println(size(&Other{}))
}
";
    let s = rendered(&[("main.go", text)]).0;
    for (id, want) in [
        ("print_all", "pub fn print_all(mut r: &Registry)"),
        ("Registry::names", "pub fn names(&self) -> Vec<String>"),
        (
            "Registry::add",
            "pub fn add(&mut self, mut c: std::rc::Rc<dyn Command>)",
        ),
        ("dispatch", "pub fn dispatch(mut a: &App)"),
        ("App::title", "pub fn title(&self) -> String"),
        ("App::rename", "pub fn rename(&mut self, mut to: String)"),
        // What no command has keeps the receiver of the source.
        ("size", "pub fn size(mut o: &mut Other) -> i64"),
        ("Other::len", "pub fn len(&mut self) -> i64"),
    ] {
        assert_eq!(signature(&s, &format!("main_go::{id}")), want);
    }
    let by_effect: Vec<String> = extract(&[("main.go", text)]).modules[0]
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Class(c) if c.by_effect => Some(c.name.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(by_effect, ["Registry", "App", "version", "help", "about"]);
}

/// Commands that have a map: `add` changes it, `count` reads it.
const MAP_COMMANDS: &str = "
type Command interface{ Run(args []string) }

type add struct{ items map[string]int }

func (c add) Run(args []string) { c.items[args[0]]++ }

type count struct{ items map[string]int }

func (c *count) Run(args []string) { fmt.Println(len(c.items)) }

type tags map[string]int

func (t tags) Run(args []string) { t[args[0]]++ }

func newAdd(items map[string]int) *add { return &add{items} }

func register(name string, c Command) { commands[name] = c }

var commands = map[string]Command{}
";

/// The lines, cut as the frontend does, that stop because a value which
/// package variables hold has a slice or map in common with others.
fn kept_stops(decls: &str, body: &str) -> Vec<String> {
    let used = |name: &str| {
        [decls, body]
            .iter()
            .any(|t| t.contains(&format!("{name}.")))
    };
    let imports: String = ["maps", "slices", "sort"]
        .iter()
        .filter(|name| used(name))
        .map(|name| format!("import \"{name}\"\n"))
        .collect();
    let text = format!(
        "package main\n\nimport \"fmt\"\n{imports}{MAP_COMMANDS}\n{decls}\n\nfunc main() {{\n\t{body}\n}}\n"
    );
    let mut stops: Vec<String> = extract(&[("main.go", &text)])
        .unsupported
        .into_iter()
        .filter(|u| {
            u.construct
                == "slice or map shared with a value that package variables hold, which one of them changes"
        })
        .map(|u| u.excerpt)
        .collect();
    stops.dedup();
    stops
}

/// What stops the program, but for the package variables whose type the rules
/// cannot write (`var app = &App{..}` with a pointer in a field): those stop
/// on their own, whatever is done with them.
fn stops_but_untyped(text: &str) -> Vec<Unsupported> {
    let mut stops = extract(&[("main.go", text)]).unsupported;
    stops.retain(|u| {
        !u.construct
            .starts_with(skeleton::UNCOMPUTED_PACKAGE_VARIABLE)
    });
    stops
}

/// [`kept_stops`] of a body with a statement in each line gives this one.
fn kept_stops_at(line: Option<&str>, decls: &str, body: &str) {
    let found = kept_stops(decls, &body.replace("; ", "\n\t"));
    let line: Vec<&str> = line.into_iter().collect();
    assert_eq!(found, line, "{decls}\n{body}");
}

/// Go shares a slice or map between the values of a registry it is put in
/// and whoever else has it; the skeleton gives each a copy. When one of
/// them changes it, that stops with a reason.
#[test]
fn a_map_two_commands_change_stops() {
    // (declarations, body of `main`, the lines of what stops there)
    let cases: [(&str, &str, &[&str]); 26] = [
        // The program of the review.
        (
            "var items = map[string]int{}\nvar all = []Command{add{items}, &count{items}}",
            "fmt.Println(len(all))",
            &["var all = []Command{add{items}, &count{items}}"],
        ),
        (
            "var items = map[string]int{}",
            "register(\"add\", newAdd(items)); register(\"count\", &count{items: items})",
            &["register(\"add\", newAdd(items)); register(\"count\", &count{items: items})"],
        ),
        // Nothing of the two writes it, but `main` does.
        (
            "var items = map[string]int{}",
            "register(\"count\", &count{items}); items[\"a\"] = 1",
            &["register(\"count\", &count{items}); items[\"a\"] = 1"],
        ),
        (
            "var items = map[string]int{\"a\": 1}",
            "register(\"one\", &count{items}); register(\"two\", &count{items})",
            &[],
        ),
        (
            "",
            "m := map[string]int{}; register(\"add\", add{m}); register(\"count\", &count{m})",
            &["m := map[string]int{}; register(\"add\", add{m}); register(\"count\", &count{m})"],
        ),
        (
            "",
            "m := map[string]int{}; c := &count{}; c.items = m; register(\"c\", c); m[\"a\"] = 1",
            &[
                "m := map[string]int{}; c := &count{}; c.items = m; register(\"c\", c); m[\"a\"] = 1",
            ],
        ),
        // Built, then given away: only the command has it.
        (
            "",
            "m := map[string]int{}; m[\"a\"] = 1; register(\"add\", newAdd(m))",
            &[],
        ),
        (
            "",
            "for _, k := range []string{\"a\", \"b\"} { m := map[string]int{k: 1}; register(k, add{m}) }",
            &[],
        ),
        // Every turn of the loop gives the same map away.
        (
            "",
            "m := map[string]int{}; for _, k := range []string{\"a\", \"b\"} { register(k, add{m}) }",
            &[
                "m := map[string]int{}; for _, k := range []string{\"a\", \"b\"} { register(k, add{m}) }",
            ],
        ),
        (
            "",
            "m := map[string]int{}; show := func() { fmt.Println(len(m)) }; register(\"add\", add{m}); show()",
            &[
                "m := map[string]int{}; show := func() { fmt.Println(len(m)) }; register(\"add\", add{m}); show()",
            ],
        ),
        // Used in the branch that does not run when it was given away; then
        // after both, in the same one, after a fallthrough, in the next turn
        // of a loop, and before.
        (
            "",
            "m := map[string]int{}; if len(commands) == 0 { register(\"add\", add{m}) } else { m[\"a\"] = 1 }",
            &[],
        ),
        (
            "",
            "m := map[string]int{}; switch len(commands) { case 0: register(\"add\", add{m}); default: m[\"a\"] = 1 }",
            &[],
        ),
        (
            "",
            "m := map[string]int{}; if len(commands) == 0 { register(\"add\", add{m}) } else { m[\"a\"] = 1 }; m[\"b\"] = 1",
            &[
                "m := map[string]int{}; if len(commands) == 0 { register(\"add\", add{m}) } else { m[\"a\"] = 1 }; m[\"b\"] = 1",
            ],
        ),
        (
            "",
            "m := map[string]int{}; if len(commands) == 0 { register(\"add\", add{m}); m[\"b\"] = 1 } else { m[\"a\"] = 1 }",
            &[
                "m := map[string]int{}; if len(commands) == 0 { register(\"add\", add{m}); m[\"b\"] = 1 } else { m[\"a\"] = 1 }",
            ],
        ),
        (
            "",
            "m := map[string]int{}; switch len(commands) { case 0: register(\"add\", add{m}); fallthrough; default: m[\"a\"] = 1 }",
            &[
                "m := map[string]int{}; switch len(commands) { case 0: register(\"add\", add{m}); fallthrough; default: m[\"a\"] = 1 }",
            ],
        ),
        (
            "",
            "m := map[string]int{}; for i := range 2 { if i == 0 { register(\"add\", add{m}) } else { m[\"a\"] = 1 } }",
            &[
                "m := map[string]int{}; for i := range 2 { if i == 0 { register(\"add\", add{m}) } else { m[\"a\"] = 1 } }",
            ],
        ),
        (
            "",
            "m := map[string]int{}; switch 0 { case len(m): }; register(\"add\", add{m})",
            &[],
        ),
        // The map is the command.
        (
            "",
            "t := tags{}; register(\"a\", t); register(\"b\", t)",
            &["t := tags{}; register(\"a\", t); register(\"b\", t)"],
        ),
        ("", "register(\"a\", tags{}); register(\"b\", tags{})", &[]),
        (
            "var items = map[string]int{}",
            "register(\"a\", tags(items)); fmt.Println(len(items))",
            &["register(\"a\", tags(items)); fmt.Println(len(items))"],
        ),
        // A part of another value.
        (
            "type store struct{ items map[string]int }\nvar st = &store{items: map[string]int{}}",
            "register(\"add\", add{st.items}); register(\"count\", &count{st.items})",
            &["register(\"add\", add{st.items}); register(\"count\", &count{st.items})"],
        ),
        // The value a method is called on keeps what it gives away.
        (
            "type app struct{ items map[string]int }\nfunc (a *app) build() { register(\"add\", add{a.items}) }",
            "a := &app{items: map[string]int{}}; a.build(); fmt.Println(len(a.items))",
            &["func (a *app) build() { register(\"add\", add{a.items}) }"],
        ),
        (
            "type app struct{ items map[string]int }\nfunc (a *app) build() { register(\"count\", &count{a.items}) }\nfunc (a *app) put() { a.items[\"x\"] = 1 }",
            "a := &app{items: map[string]int{}}; a.build(); a.put()",
            &["func (a *app) build() { register(\"count\", &count{a.items}) }"],
        ),
        (
            "type app struct{ items map[string]int }\nfunc (a *app) build() { register(\"count\", &count{a.items}) }",
            "a := &app{items: map[string]int{}}; a.build()",
            &[],
        ),
        // The initial value stops already, once.
        (
            "var items = map[string]int{}\nvar one = add{items}",
            "items[\"a\"] = 1; one.Run(nil)",
            &[],
        ),
        (
            "var items = []string{\"b\", \"a\"}\ntype show struct{ names []string }\nfunc (s show) Run(args []string) { fmt.Println(s.names) }",
            "register(\"show\", show{items})",
            &[],
        ),
    ];
    for (decls, body, want) in cases {
        let want: Vec<String> = want
            .iter()
            .map(|line| line.chars().take(120).collect())
            .collect();
        assert_eq!(kept_stops(decls, body), want, "{decls}\n{body}");
    }
    // The same two holders where no package variable holds an interface.
    let text = format!("package main\n\nimport \"fmt\"\n{MAP_COMMANDS}\nfunc main() {{\n\tm := map[string]int{{}}\n\tadd{{m}}.Run(nil)\n\t(&count{{m}}).Run(nil)\n}}\n")
        .replace("commands[name] = c", "c.Run(nil)")
        .replace("var commands = map[string]Command{}\n", "");
    let program = extract(&[("main.go", &text)]);
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
}

/// Issue #231: the map has another name too, or is a part of another value:
/// an element, what a `range` gives, a variable that had it before. A
/// change or a use by any of the names counts, one that comes before the
/// map is given away or that is of another field does not.
#[test]
fn a_map_that_has_another_name_too_stops() {
    const GROUP: &str = "type group struct { name string; items map[string]int }";
    const PACKAGE: &str = "var groups = map[string]map[string]int{\"x\": {}}";
    const GROUPS: &str = "groups := map[string]map[string]int{\"x\": {}}; ";
    // (the line that stops, declarations, body of `main`)
    for (stops, decls, body) in [
        // What a `range` gives.
        (
            Some("for n, m := range groups { register(n, add{m}) }"),
            "",
            "GROUPS for n, m := range groups { register(n, add{m}) }; fmt.Println(groups[\"x\"])",
        ),
        (
            None,
            "",
            "GROUPS for n, m := range groups { register(n, add{m}) }",
        ),
        // Twice, and a new one in each turn.
        (
            Some("for range 2 { for n, m := range groups { register(n, add{m}) } }"),
            "",
            "GROUPS for range 2 { for n, m := range groups { register(n, add{m}) } }",
        ),
        (
            None,
            "",
            "for range 2 { GROUPS for n, m := range groups { register(n, add{m}) } }",
        ),
        (
            Some("for _, g := range gs { register(g.name, add{g.items}) }"),
            GROUP,
            "gs := []*group{{items: map[string]int{}}}; for _, g := range gs { register(g.name, add{g.items}) }; gs[0].items[\"a\"]++",
        ),
        // An element or a field.
        (
            Some("register(\"a\", add{m})"),
            "",
            "GROUPS m := groups[\"x\"]; register(\"a\", add{m}); fmt.Println(groups[\"x\"][\"a\"])",
        ),
        (
            Some("register(\"a\", add{m})"),
            "",
            "GROUPS m, ok := groups[\"x\"]; register(\"a\", add{m}); fmt.Println(ok, groups[\"x\"][\"a\"])",
        ),
        (
            Some("register(\"c\", &count{m})"),
            "",
            "GROUPS var m = groups[\"x\"]; register(\"c\", &count{m}); n := groups[\"x\"]; n[\"a\"]++",
        ),
        (
            None,
            "",
            "GROUPS m := groups[\"x\"]; register(\"c\", &count{m}); fmt.Println(groups)",
        ),
        (
            None,
            "",
            "GROUPS fmt.Println(groups); m := groups[\"x\"]; m[\"b\"] = 1; register(\"a\", add{m})",
        ),
        (
            None,
            "",
            "GROUPS m := groups[\"x\"]; if len(groups) > 5 { register(\"a\", add{m}) } else { groups[\"x\"][\"q\"]++ }",
        ),
        (
            Some("register(\"a\", add{m})"),
            GROUP,
            "g := group{items: map[string]int{}}; m := g.items; register(\"a\", add{m}); fmt.Println(g.items)",
        ),
        (
            None,
            GROUP,
            "g := group{items: map[string]int{}}; m := g.items; register(\"a\", add{m}); fmt.Println(g.name)",
        ),
        // Had by another variable before, or by its address.
        (
            Some("register(\"a\", add{m})"),
            "",
            "m := map[string]int{}; seen := m; register(\"a\", add{m}); fmt.Println(seen[\"a\"])",
        ),
        (
            Some("register(\"c\", &count{g.items})"),
            GROUP,
            "g := group{items: map[string]int{}}; h := &g; register(\"c\", &count{g.items}); h.items[\"q\"] = 1",
        ),
        // A package variable's: wherever it is, but for one whose elements
        // are taken out once and that nothing else uses.
        (
            Some("m := groups[\"x\"]"),
            PACKAGE,
            "fmt.Println(groups); m := groups[\"x\"]; register(\"a\", add{m})",
        ),
        (None, PACKAGE, "m := groups[\"x\"]; register(\"a\", add{m})"),
        (
            None,
            PACKAGE,
            "for n, m := range groups { register(n, add{m}) }",
        ),
        (
            Some("for range 2 { for n, m := range groups { register(n, add{m}) } }"),
            PACKAGE,
            "for range 2 { for n, m := range groups { register(n, add{m}) } }",
        ),
        (
            Some("func setup() { for n, m := range groups { register(n, add{m}) } }"),
            "var groups = map[string]map[string]int{\"x\": {}}\nfunc setup() { for n, m := range groups { register(n, add{m}) } }",
            "setup(); setup()",
        ),
        (
            Some("setup(items)"),
            "var items = map[string]int{}\nfunc setup(m map[string]int) { register(\"a\", add{m}) }",
            "setup(items); fmt.Println(items)",
        ),
        (
            Some("setup := func() { for n, m := range groups { register(n, add{m}) } }"),
            PACKAGE,
            "setup := func() { for n, m := range groups { register(n, add{m}) } }; setup(); setup()",
        ),
        (
            Some("for n, m := range groups { register(n, &count{m})"),
            PACKAGE,
            "for n, m := range groups { register(n, &count{m}); m[\"q\"] = 1 }",
        ),
        (
            None,
            PACKAGE,
            "for n, m := range groups { register(n, &count{m}) }; fmt.Println(groups)",
        ),
        (
            None,
            "type group struct { name string; items map[string]int }\nvar table = []group{{name: \"a\"}}",
            "for _, g := range table { if g.items == nil { g.items = map[string]int{} }; register(g.name, &count{g.items}) }; fmt.Println(table)",
        ),
        // A parameter's and a receiver's.
        (
            Some("setup(gs)"),
            "func setup(gs []map[string]int) { for i, m := range gs { register(fmt.Sprint(i), add{m}) } }",
            "gs := []map[string]int{{}}; setup(gs); fmt.Println(gs)",
        ),
        (
            None,
            "func setup(gs []map[string]int) { for i, m := range gs { register(fmt.Sprint(i), add{m}) } }",
            "gs := []map[string]int{{}}; setup(gs)",
        ),
        (
            Some("register(\"c\", &count{groups[\"x\"]})"),
            "func bump(gs map[string]map[string]int) { m := gs[\"x\"]; m[\"a\"]++ }",
            "GROUPS register(\"c\", &count{groups[\"x\"]}); bump(groups)",
        ),
        (
            Some("func (a *app) setup() { m := a.items; register(\"a\", add{m}) }"),
            "type app struct{ items map[string]int }\nfunc (a *app) setup() { m := a.items; register(\"a\", add{m}) }",
            "a := &app{map[string]int{}}; a.setup(); fmt.Println(a.items)",
        ),
        // Given to a function value.
        (
            Some("register(\"a\", makers[\"add\"](m))"),
            "var makers = map[string]func(map[string]int) Command{\"add\": func(m map[string]int) Command { return add{m} }}",
            "m := map[string]int{}; register(\"a\", makers[\"add\"](m)); fmt.Println(m[\"a\"])",
        ),
        (
            Some("two(m, 1)"),
            "",
            "reg := func(m map[string]int) { register(\"a\", add{m}) }; two := func(m map[string]int, n int) { reg(m) }; m := map[string]int{}; two(m, 1); fmt.Println(m)",
        ),
        (
            None,
            "",
            "reg := func(m map[string]int) { register(\"a\", add{m}) }; m := map[string]int{}; reg(m)",
        ),
        (
            Some("func(k map[string]int) { register(\"a\", add{k}) }(m)"),
            "",
            "m := map[string]int{}; func(k map[string]int) { register(\"a\", add{k}) }(m); fmt.Println(m)",
        ),
        (
            Some("f(m, true)"),
            "func pair() (map[string]int, bool) { return map[string]int{}, true }\nfunc setup(m map[string]int, ok bool) { register(fmt.Sprint(ok), add{m}) }",
            "f := setup; f(pair()); m := map[string]int{}; f(m, true); fmt.Println(m)",
        ),
        (
            None,
            "",
            "size := func(m map[string]int) int { return len(m) }; m := map[string]int{}; fmt.Println(size(m)); register(\"a\", add{m})",
        ),
    ] {
        kept_stops_at(stops, decls, &body.replace("GROUPS ", GROUPS));
    }
}

/// Issue #231: a copy of a struct or an array has the same pointers, so what
/// is behind them is changed for all the copies.
#[test]
fn a_copy_that_has_the_same_pointer_stops() {
    const PART: &str =
        "type base struct{ items map[string]int }\ntype group struct { b *base; n int }";
    const GROUP: &str = "g := group{b: &base{map[string]int{}}}; ";
    // (the line that stops, declarations, body of `main`)
    for (stops, decls, body) in [
        (
            Some("register(\"c\", &count{g.b.items})"),
            PART,
            "GROUP register(\"c\", &count{g.b.items}); h := g; h.b.items[\"q\"] = 1",
        ),
        (
            Some("register(\"a\", add{g.b.items})"),
            PART,
            "GROUP h := g; register(\"a\", add{g.b.items}); fmt.Println(h.b.items)",
        ),
        (
            Some("register(\"c\", &count{g.b.items})"),
            PART,
            "GROUP register(\"c\", &count{g.b.items}); var h group = g; h.b.items[\"q\"] = 1",
        ),
        (
            Some("register(\"c\", &count{g[0].items})"),
            PART,
            "g := [2]*base{{map[string]int{}}, nil}; register(\"c\", &count{g[0].items}); h := g; h[0].items[\"q\"] = 1",
        ),
        (
            Some("register(\"c\", &count{gs[0].b.items})"),
            PART,
            "GROUP gs := []group{g}; register(\"c\", &count{gs[0].b.items}); for _, h := range gs { h.b.items[\"q\"] = 1 }",
        ),
        (
            Some("register(\"c\", &count{g.b.items})"),
            PART,
            "GROUP register(\"c\", &count{g.b.items}); h := g; f := func() { h.b.items[\"q\"] = 1 }; f()",
        ),
        (
            Some("register(\"c\", &count{g.b.items})"),
            "type base struct{ items map[string]int }\ntype group struct { b *base; n int }\nfunc fill(g group) { g.b.items[\"q\"] = 1 }",
            "GROUP register(\"c\", &count{g.b.items}); h := g; fill(h)",
        ),
        (
            Some("register(\"c\", &count{gs[0].items})"),
            PART,
            "gs := []base{{map[string]int{}}}; p := &gs[0]; register(\"c\", &count{gs[0].items}); p.items[\"q\"] = 1",
        ),
        (
            None,
            PART,
            "GROUP h := g; register(\"a\", add{g.b.items}); h.n = 1; fmt.Println(h.n)",
        ),
        (
            None,
            PART,
            "GROUP h := group{b: &base{map[string]int{}}}; register(\"a\", add{g.b.items}); h.b.items[\"q\"] = 1; fmt.Println(h.b.items)",
        ),
    ] {
        kept_stops_at(stops, decls, &body.replace("GROUP ", GROUP));
    }
}

/// Issue #231: what a small program does with the rest of what the map came
/// from is no use of the map: another field, the number of the elements, the
/// element of the next turn. And a function that runs once takes a table out
/// once.
#[test]
fn only_a_use_that_reaches_the_map_stops() {
    const GROUPS: &str = "groups := map[string]map[string]int{\"x\": {}}; ";
    const SAY: &str = "type say struct{ words []string }\nfunc (s *say) Run(args []string) { fmt.Println(s.words) }";
    const WORDS: &str = "words := map[string][]string{\"x\": {\"b\", \"a\"}}; ";
    const CONF: &str = "type conf struct { title string; items, more map[string]int; seen map[string]bool; list []row }\ntype row struct { name string; tags map[string]int }";
    const TABLE: &str = "var table = []map[string]int{{}}\nfunc setup() {\n\tfor _, m := range table { register(fmt.Sprint(len(commands)), add{m}) }\n}";
    const TAKEN: &str = "for _, m := range table { register(fmt.Sprint(len(commands)), add{m}) }";
    // (the line that stops, declarations, body of `main`)
    for (stops, decls, body) in [
        // What the other use has of it.
        (
            None,
            CONF,
            "c := &conf{items: map[string]int{}, seen: map[string]bool{}}; register(\"a\", add{c.items}); c.seen[\"q\"] = true; fmt.Println(c.title, c.seen)",
        ),
        (
            Some("register(\"a\", add{c.items})"),
            CONF,
            "c := &conf{items: map[string]int{}}; register(\"a\", add{c.items}); fmt.Println(c)",
        ),
        (
            Some("register(\"a\", add{c.items})"),
            CONF,
            "c := &conf{items: map[string]int{}}; c.more = c.items; register(\"a\", add{c.items}); fmt.Println(c.more)",
        ),
        (
            None,
            CONF,
            "c := conf{list: []row{{name: \"a\", tags: map[string]int{}}}}; for _, r := range c.list { register(r.name, add{r.tags}) }; for _, r := range c.list { fmt.Println(r.name) }",
        ),
        (
            Some("for _, r := range c.list { register(r.name, add{r.tags}) }"),
            CONF,
            "c := conf{list: []row{{name: \"a\", tags: map[string]int{}}}}; for _, r := range c.list { register(r.name, add{r.tags}) }; for _, r := range c.list { fmt.Println(r.tags) }",
        ),
        (
            None,
            "",
            "GROUPS for n, m := range groups { register(n, add{m}) }; fmt.Println(len(groups))",
        ),
        (
            Some("register(\"a\", add{m})"),
            "",
            "m := map[string]int{}; register(\"a\", add{m}); fmt.Println(len(m))",
        ),
        (
            Some("register(\"s\", &show{rows})"),
            "type cell struct{ n int }\ntype show struct{ rows []cell }\nfunc (s *show) Run(args []string) { fmt.Println(s.rows) }",
            "rows := []cell{{1}}; n := &rows[0].n; register(\"s\", &show{rows}); *n = 5",
        ),
        (
            None,
            "type cell struct{ n int }\ntype show struct{ rows []cell }\nfunc (s *show) Run(args []string) { fmt.Println(s.rows) }",
            "rows := []cell{{1}}; n := rows[0].n; register(\"s\", &show{rows}); n = 5; fmt.Println(n)",
        ),
        // An element of its own in every turn, or not.
        (
            None,
            SAY,
            "WORDS keys := []string{}; for k := range words { keys = append(keys, k) }; sort.Strings(keys); for _, k := range keys { ws := words[k]; sort.Strings(ws); register(k, &say{ws}) }",
        ),
        (
            None,
            SAY,
            "WORDS for _, k := range slices.Sorted(maps.Keys(words)) { ws := words[k]; slices.Sort(ws); register(k, &say{ws}) }",
        ),
        (
            None,
            SAY,
            "WORDS for k := range words { ws := words[k]; ws[0] = k; register(k, &say{ws}) }",
        ),
        (
            Some("register(k, &say{ws}) }"),
            SAY,
            "WORDS for _, k := range []string{\"x\", \"x\"} { ws := words[k]; ws[0] += \"q\"; register(k, &say{ws}) }",
        ),
        (
            Some("register(k, &say{ws}) }"),
            SAY,
            "WORDS keys := []string{}; for range 2 { for k := range words { keys = append(keys, k) } }; for _, k := range keys { ws := words[k]; ws[0] += \"q\"; register(k, &say{ws}) }",
        ),
        (
            Some("register(k, &say{ws}) }"),
            SAY,
            "WORDS keys := []string{}; for k := range words { keys = append(keys, k) }; keys = append(keys, \"x\"); for _, k := range keys { ws := words[k]; ws[0] += \"q\"; register(k, &say{ws}) }",
        ),
        (
            Some("register(k, &say{ws}) }"),
            SAY,
            "WORDS for k := range words { k = \"x\"; ws := words[k]; ws[0] += \"q\"; register(k, &say{ws}) }",
        ),
        (
            Some("register(k, &say{ws}) }"),
            SAY,
            "w := []string{\"b\", \"a\"}; words := map[string][]string{\"x\": w, \"y\": w}; for k := range words { ws := words[k]; ws[0] += \"q\"; register(k, &say{ws}) }",
        ),
        (
            Some("register(k, &say{ws}) }"),
            SAY,
            "WORDS words[\"y\"] = words[\"x\"]; for k := range words { ws := words[k]; ws[0] += \"q\"; register(k, &say{ws}) }",
        ),
        (
            Some("register(k, &say{ws}) } }"),
            SAY,
            "WORDS for range 2 { for k := range words { ws := words[k]; ws[0] += \"q\"; register(k, &say{ws}) } }",
        ),
        (
            Some("register(k, &say{ws}) }"),
            SAY,
            "WORDS for k := range words { fmt.Println(words); ws := words[k]; ws[0] += \"q\"; register(k, &say{ws}) }",
        ),
        (
            Some("register(k, &say{ws})"),
            SAY,
            "WORDS for k := range words { ws := words[k]; register(k, &say{ws}); ws[0] += \"q\" }",
        ),
        // A table that a function goes through once, or not.
        (None, TABLE, "setup()"),
        (
            None,
            "var table = []map[string]int{{}}\nfunc setup() {\n\tfor _, m := range table { register(fmt.Sprint(len(commands)), add{m}) }\n}\nfunc all() { setup() }",
            "all()",
        ),
        (Some(TAKEN), TABLE, "for range 2 { setup() }"),
        (Some(TAKEN), TABLE, "setup(); again := setup; again()"),
        (
            Some(TAKEN),
            "var table = []map[string]int{{}}\nfunc setup() {\n\tfor _, m := range table { register(fmt.Sprint(len(commands)), add{m}) }\n\tif len(commands) < 2 { setup() }\n}",
            "setup()",
        ),
        (
            Some(TAKEN),
            "var table = []map[string]int{{}}\nfunc setup() {\n\tfor _, m := range table { register(fmt.Sprint(len(commands)), add{m}) }\n}\nfunc all() { setup() }",
            "all(); all()",
        ),
        (Some(TAKEN), TABLE, "setup(); fmt.Println(table)"),
        (
            Some(TAKEN),
            "var items = map[string]int{}\nvar table = []map[string]int{items}\nfunc setup() {\n\tfor _, m := range table { register(fmt.Sprint(len(commands)), add{m}) }\n}",
            "setup(); fmt.Println(items)",
        ),
        (
            Some(TAKEN),
            "var items = map[string]int{}\nfunc get() map[string]int { return items }\nvar table = []map[string]int{get()}\nfunc setup() {\n\tfor _, m := range table { register(fmt.Sprint(len(commands)), add{m}) }\n}",
            "setup(); fmt.Println(items)",
        ),
    ] {
        kept_stops_at(
            stops,
            decls,
            &body.replace("GROUPS ", GROUPS).replace("WORDS ", WORDS),
        );
    }
}

/// Issue #231: `groups[k]` is another element in every turn, but the same map
/// may have been put in two of them since they were made.
#[test]
fn elements_that_got_the_same_map_later_stop() {
    const DECLS: &str = "type group struct{ items map[string]int }\nfunc fill(g *group, m map[string]int) { g.items = m }\ntype say struct{ words []string }\nfunc (s *say) Run(args []string) { fmt.Println(s.words) }";
    const GROUPS: &str =
        "groups := map[string]*group{\"a\": {}, \"b\": {}}; one := map[string]int{}; ";
    for (stops, body) in [
        // A field that is given later, by name, by a variable, in a loop and by a
        // function.
        (
            Some("register(k, add{g.items}) }"),
            "GROUPS groups[\"a\"].items = one; groups[\"b\"].items = one; for k := range groups { g := groups[k]; register(k, add{g.items}) }",
        ),
        (
            Some("register(k, add{g.items}) }"),
            "GROUPS a, b := groups[\"a\"], groups[\"b\"]; a.items = one; b.items = one; for k := range groups { g := groups[k]; register(k, add{g.items}) }",
        ),
        (
            Some("register(k, add{g.items}) }"),
            "GROUPS for _, g := range groups { g.items = one }; for k := range groups { g := groups[k]; register(k, add{g.items}) }",
        ),
        (
            Some("register(k, add{g.items}) }"),
            "GROUPS fill(groups[\"a\"], one); fill(groups[\"b\"], one); for k := range groups { g := groups[k]; register(k, add{g.items}) }",
        ),
        (
            Some("register(k, add{g.items}) }"),
            "GROUPS groups[\"a\"].items = one; groups[\"b\"].items = groups[\"a\"].items; for k := range groups { g := groups[k]; register(k, add{g.items}) }",
        ),
        // Elements that are maps, slices or structs.
        (
            Some("register(k, add{g[\"x\"]}) }"),
            "all := map[string]map[string]map[string]int{\"a\": {}, \"b\": {}}; one := map[string]int{}; all[\"a\"][\"x\"] = one; all[\"b\"][\"x\"] = one; for k := range all { g := all[k]; register(k, add{g[\"x\"]}) }",
        ),
        (
            Some("register(fmt.Sprint(i), add{g.items}) }"),
            "groups := []*group{{}, {}}; one := map[string]int{}; groups[0].items = one; groups[1].items = one; for i := range groups { g := groups[i]; register(fmt.Sprint(i), add{g.items}) }",
        ),
        (
            Some("register(fmt.Sprint(i), add{g.items}) }"),
            "groups := []group{{}, {}}; one := map[string]int{}; groups[0].items = one; groups[1].items = one; for i := range groups { g := groups[i]; register(fmt.Sprint(i), add{g.items}) }",
        ),
        // Nothing is in the elements that two could have.
        (
            None,
            "groups := map[string]map[string]int{\"a\": {}, \"b\": {}}; for k := range groups { g := groups[k]; register(k, add{g}) }",
        ),
        (
            None,
            "words := map[string][]string{}; words[\"a\"] = append(words[\"a\"], \"x\"); words[\"b\"] = append(words[\"b\"], \"z\", \"y\"); for k := range words { ws := words[k]; sort.Strings(ws); register(k, &say{ws}) }",
        ),
    ] {
        kept_stops_at(stops, DECLS, &body.replace("GROUPS ", GROUPS));
    }
}

/// Issue #231: `for n, m := range groups` gives another element in every
/// turn, but the function may have put one map in two of them: Go prints
/// `map[k:1]` and `map[k:2]` for what the two commands do with it.
#[test]
fn two_elements_that_are_one_map_stop() {
    const DECLS: &str = "type group struct { name string; items map[string]int; n int }";
    const EACH: &str = "for n, m := range groups { register(n, add{m}) }";
    const LIST: &str = "for _, g := range all { register(g.name, add{g.items}) }";
    const ROWS: &str = "for i, m := range rows { register(fmt.Sprint(i), add{m}) }";
    const MAPS: &str = "one := map[string]int{}; groups := map[string]map[string]int{}; ";
    // (the line that stops, body of `main`)
    for (stops, body) in [
        // One map in two places, by its name or another one.
        (
            Some(EACH),
            "one := map[string]int{}; groups := map[string]map[string]int{\"x\": one, \"y\": one}; EACH",
        ),
        (
            Some(EACH),
            "one := map[string]int{}; two := one; groups := map[string]map[string]int{\"x\": one, \"y\": two}; EACH",
        ),
        (
            Some(EACH),
            "MAPS groups[\"x\"] = one; groups[\"y\"] = one; EACH",
        ),
        (
            Some(EACH),
            "MAPS p := &groups; (*p)[\"x\"], (*p)[\"y\"] = one, one; EACH",
        ),
        // In every turn of a loop.
        (
            Some(EACH),
            "MAPS for _, n := range []string{\"x\", \"y\"} { groups[n] = one }; EACH",
        ),
        (
            Some(EACH),
            "MAPS for _, n := range []string{\"x\", \"y\"} { m := one; if n == \"z\" { m = map[string]int{} }; groups[n] = m }; EACH",
        ),
        // Of another element.
        (
            Some(EACH),
            "MAPS groups[\"x\"] = one; groups[\"y\"] = groups[\"x\"]; EACH",
        ),
        (
            Some(ROWS),
            "rows := []map[string]int{{}, {}}; rows = append(rows, rows[0]); ROWS",
        ),
        (
            Some(ROWS),
            "old := []map[string]int{{}, {}}; rows := append([]map[string]int{}, old...); rows = append(rows, old...); ROWS",
        ),
        // In what is put in the elements, or in what they point at.
        (
            Some(LIST),
            "one := map[string]int{}; all := []group{{\"x\", one, 0}, {\"y\", one, 0}}; LIST",
        ),
        (
            Some(LIST),
            "one := map[string]int{}; a, b := group{\"x\", one, 0}, group{\"y\", one, 0}; all := []group{a, b}; LIST",
        ),
        (
            Some(LIST),
            "one := map[string]int{}; all := []*group{{name: \"x\"}, {name: \"y\"}}; for _, g := range all { g.items = one }; LIST",
        ),
        // The loop changes it, the commands only read it.
        (
            Some("register(n, &count{m}) }"),
            "MAPS groups[\"x\"], groups[\"y\"] = one, one; for n, m := range groups { m[n] = 1; register(n, &count{m}) }",
        ),
        (
            None,
            "MAPS groups[\"x\"], groups[\"y\"] = one, one; for n, m := range groups { register(n, &count{m}) }",
        ),
        // Each has its own.
        (
            None,
            "one, two := map[string]int{}, map[string]int{}; groups := map[string]map[string]int{\"x\": one, \"y\": two}; EACH",
        ),
        (
            None,
            "groups := map[string]map[string]int{}; for _, n := range []string{\"x\", \"y\"} { m := map[string]int{}; groups[n] = m }; EACH",
        ),
        (None, "MAPS for range 2 { groups[\"x\"] = one }; EACH"),
        (None, "for range 2 { MAPS groups[\"x\"] = one; EACH }"),
        // The usual ways to fill a list.
        (
            None,
            "by := map[string]*group{}; all := []*group{}; for _, n := range []string{\"x\", \"y\", \"x\"} { g := by[n]; if g == nil { g = &group{name: n, items: map[string]int{}}; by[n] = g; all = append(all, g) }; g.items[n]++ }; LIST",
        ),
        (
            None,
            "all := map[string]group{\"x\": {items: map[string]int{}}, \"y\": {items: map[string]int{}}}; for _, n := range []string{\"x\", \"y\"} { g := all[n]; g.n++; all[n] = g }; LIST",
        ),
        (
            None,
            "var last *group; all := []*group{}; for _, l := range []string{\"[x]\", \"a\", \"[y]\"} { if l[0] == '[' { last = &group{name: l, items: map[string]int{}}; all = append(all, last) } else { last.items[l]++ } }; LIST",
        ),
        (
            None,
            "old := []map[string]int{{}, {}}; rows := []map[string]int{}; for i := range old { m := old[i]; if m != nil { rows = append(rows, m) } }; ROWS",
        ),
        (
            None,
            "rows := []map[string]int{{}, {}}; for i, j := 0, len(rows)-1; i < j; i, j = i+1, j-1 { rows[i], rows[j] = rows[j], rows[i] }; ROWS",
        ),
    ] {
        let body = body
            .replace("MAPS ", MAPS)
            .replace("EACH", EACH)
            .replace("LIST", LIST)
            .replace("ROWS", ROWS);
        kept_stops_at(stops, DECLS, &body);
    }
}

/// Issue #231: the `else` of an `if` and the later cases of a `switch` do not
/// run in the turn that gave the map away, but in the next one. What they do
/// counts when it may be done with that map: by a name from outside of the
/// loop, not with the map that the next turn has itself.
#[test]
fn the_branch_that_the_next_turn_runs_counts() {
    const DECLS: &str = "func show(m map[string]int) { fmt.Println(m) }";
    const MAPS: &str = "groups := []map[string]int{{}, {}}; ";
    const LAST: &str = "var last map[string]int; ";
    // (the line that stops, body of `main`)
    for (stops, body) in [
        (
            Some("register(\"a\", add{g})"),
            "MAPS for i, g := range groups { if i == 0 {; register(\"a\", add{g}); } else {; show(groups[0]); } }",
        ),
        (
            Some("register(\"c\", &count{g})"),
            "MAPS for i, g := range groups { if i == 0 {; register(\"c\", &count{g}); } else {; groups[0][\"q\"] = 1; } }",
        ),
        (
            Some("register(\"a\", add{g})"),
            "MAPS for i, g := range groups { if i == 0 {; register(\"a\", add{g}); } else if i == 1 {; fmt.Println(i); } else {; show(groups[0]); } }",
        ),
        (
            Some("register(\"a\", add{g})"),
            "MAPS for i, g := range groups { switch i {; case 0:; register(\"a\", add{g}); case 1:; show(groups[0]); } }",
        ),
        (
            Some("register(\"a\", add{m})"),
            "LAST for i := range 2 { m := map[string]int{}; if i == 0 {; last = m; register(\"a\", add{m}); } else {; show(last); } }",
        ),
        // Before it, in the turn of a loop around the one it is in.
        (
            Some("register(fmt.Sprint(i), &count{m})"),
            "LAST for i := range 2 { if last != nil { last[\"q\"] = 1 }; m := map[string]int{}; last = m; for range 1 {; register(fmt.Sprint(i), &count{m}); } }",
        ),
        // The `else` has the map of its own turn, or no turn comes after.
        (
            None,
            "MAPS for i, g := range groups { if i == 0 {; register(\"a\", add{g}); } else {; show(g); } }",
        ),
        (
            None,
            "MAPS for i, g := range groups { switch i {; case 0:; register(\"a\", add{g}); default:; g[\"q\"] = 1; } }",
        ),
        (
            None,
            "for i := range 2 { m := map[string]int{}; if i == 0 {; register(\"a\", add{m}); } else {; show(m); } }",
        ),
        (
            None,
            "MAPS if len(groups) > 1 { for i, g := range groups {; register(fmt.Sprint(i), add{g}); } } else {; show(groups[0]); }",
        ),
    ] {
        kept_stops_at(
            stops,
            DECLS,
            &body.replace("MAPS ", MAPS).replace("LAST ", LAST),
        );
    }
}

/// Issue #231: a `defer` changes a named result after `return n`, a literal
/// takes the map into the function it is given to, and a function puts what it
/// is given in a package variable.
#[test]
fn a_map_in_a_late_result_a_given_literal_or_a_function_that_keeps_it_stops() {
    const CONF: &str = "type conf struct{ name string; items map[string]int }\nfunc setup(c conf) { register(\"a\", add{c.items}) }\nfunc read(c conf) { register(\"c\", &count{c.items}) }\nfunc size(c conf) int { return len(c.items) }";
    const LAST: &str = "var last map[string]int\nfunc remember(m map[string]int) { last = m }";
    const GIVE: &str = "m := map[string]int{}; ";
    for (stops, decls, body) in [
        // `return n` puts n in the named result first.
        (
            true,
            "func build() (m map[string]int) { defer func() { m[\"q\"]++ }(); n := map[string]int{}; register(\"c\", &count{n}); return n }",
            "build()",
        ),
        (
            true,
            "",
            "build := func() (m map[string]int, err error) { defer func() { m[\"q\"]++ }(); n := map[string]int{}; register(\"c\", &count{n}); return n, nil }; build()",
        ),
        (
            true,
            "func build() (c conf) { defer func() { c.items[\"q\"]++ }(); n := map[string]int{}; register(\"c\", &count{n}); return conf{items: n} }\nCONF",
            "build()",
        ),
        (
            true,
            "func late(m *map[string]int) { (*m)[\"q\"]++ }\nfunc build() (m map[string]int) { defer late(&m); n := map[string]int{}; register(\"c\", &count{n}); return n }",
            "build()",
        ),
        // Nothing reads or changes that result then.
        (
            false,
            "func build(b bool) (m map[string]int, err error) { if b { n := map[string]int{}; register(\"c\", &count{n}); return n, nil }; m = map[string]int{}; m[\"q\"]++; return m, nil }",
            "build(true)",
        ),
        (
            false,
            "func build() (m map[string]int, err error) { defer func() { if err != nil { m = nil } }(); n := map[string]int{}; register(\"c\", &count{n}); return n, nil }",
            "build()",
        ),
        // A literal that is given to a function, a method or a function value.
        (true, CONF, "GIVE setup(conf{items: m}); show(m)"),
        (true, CONF, "GIVE read(conf{\"x\", m}); m[\"q\"] = 1"),
        (
            true,
            "CONF\nfunc (c *conf) use(n int, o *conf) { setup(*o) }",
            "GIVE c := &conf{}; c.use(1, &conf{items: m}); show(m)",
        ),
        (
            true,
            "func all(ms []map[string]int) { for i, m := range ms { register(fmt.Sprint(i), add{m}) } }",
            "GIVE all([]map[string]int{m}); show(m)",
        ),
        (
            true,
            "func all(ms []map[string]int) { for i, m := range ms { register(fmt.Sprint(i), add{m}) } }",
            "GIVE all([]map[string]int{m, m})",
        ),
        (
            true,
            "CONF\nfunc outer(m map[string]int) { setup(conf{items: m}) }",
            "GIVE outer(m); show(m)",
        ),
        (
            true,
            CONF,
            "GIVE f := func(c conf) { register(\"a\", add{c.items}) }; f(conf{items: m}); show(m)",
        ),
        (
            true,
            "CONF\nvar items = map[string]int{}",
            "setup(conf{items: items}); show(items)",
        ),
        (false, CONF, "GIVE m[\"q\"]++; setup(conf{items: m})"),
        (
            false,
            CONF,
            "GIVE fmt.Println(size(conf{items: m})); register(\"a\", add{m})",
        ),
        (false, CONF, "GIVE read(conf{items: m}); show(m)"),
        // A function that puts it in a package variable.
        (true, LAST, "GIVE remember(m); register(\"a\", add{m})"),
        (
            true,
            LAST,
            "GIVE register(\"c\", &count{m}); remember(m); last[\"q\"] = 1",
        ),
        (
            true,
            "LAST\nfunc note(n int, m map[string]int) { one := m; remember(one) }",
            "GIVE note(1, m); register(\"a\", add{m}); show(last)",
        ),
        (
            true,
            "var all = map[string]map[string]int{}\nfunc remember(ms ...map[string]int) { for i, m := range ms { all[fmt.Sprint(i)] = m } }",
            "GIVE remember(nil, m); register(\"a\", add{m}); show(all[\"1\"])",
        ),
        (
            false,
            LAST,
            "GIVE n := map[string]int{}; remember(n); register(\"a\", add{m}); show(last)",
        ),
        (
            false,
            "var last int\nfunc remember(m map[string]int) { last = len(m) }",
            "GIVE remember(m); register(\"a\", add{m}); fmt.Println(last)",
        ),
    ] {
        let decls = format!(
            "func show(m map[string]int) {{ fmt.Println(m) }}\n{}",
            decls.replace("CONF", CONF).replace("LAST", LAST)
        );
        let body = body.replace("GIVE ", GIVE);
        let found = kept_stops(&decls, &body);
        assert_eq!(!found.is_empty(), stops, "{decls}\n{body}\n{found:?}");
    }
}

/// Issue #231: more ways for a local variable to have the map of another
/// one, or to be used after the map was given away.
#[test]
fn a_map_that_a_defer_a_result_an_any_or_a_copy_has_stops() {
    const CONFIG: &str = "type config struct { name string; items map[string]int }\nfunc (c *config) show() { fmt.Println(c.items) }";
    const LINES: &str = "type lines struct { words []string }\nfunc (l *lines) Run(args []string) { fmt.Println(l.words) }";
    const GIVE: &str = "m := map[string]int{}; ";
    const FILE: &str = "type file struct { name string; rows []string }\ntype bump struct { words []string }\nfunc (b *bump) Run(args []string) { b.words[0] = \"z\" }\n";
    const ITEMS: &str = "type item struct { n int; name string }\nfunc bump(p *item) { p.n++ }\ntype list struct{ all []item }\nfunc (l *list) Run(args []string) { fmt.Println(l.all) }\ntype nums struct{ all []int }\nfunc (l *nums) Run(args []string) { fmt.Println(l.all) }";
    const GET: &str = "all := []item{{n: 1}, {n: 2}}; p := &all[0]; ";
    for (stops, decls, body) in [
        // A `defer` runs its call at the end, with what it was given before.
        (true, "", "GIVE defer show(m); register(\"a\", add{m})"),
        (
            true,
            "",
            "GIVE defer show(m); defer register(\"a\", add{m})",
        ),
        (
            true,
            CONFIG,
            "c := &config{items: map[string]int{}}; defer c.show(); register(\"a\", add{c.items})",
        ),
        (
            false,
            "",
            "GIVE defer fmt.Println(len(m), m[\"a\"]); register(\"a\", add{m})",
        ),
        // A method has only to do with what it reads of its receiver.
        (
            false,
            "FILEfunc (f *file) close() { fmt.Println(f.name) }",
            "f := &file{rows: []string{\"a\"}}; defer f.close(); register(\"a\", &bump{f.rows})",
        ),
        (
            true,
            "FILEfunc (f *file) close() { fmt.Println(f.rows) }",
            "f := &file{rows: []string{\"a\"}}; defer f.close(); register(\"a\", &bump{f.rows})",
        ),
        (
            true,
            "FILEfunc (f *file) close() { f.show() }\nfunc (f *file) show() { fmt.Println(f.rows) }",
            "f := &file{rows: []string{\"a\"}}; defer f.close(); register(\"a\", &bump{f.rows})",
        ),
        (
            true,
            "FILEfunc (f *file) close() {}\nfunc (f *file) show() *file { fmt.Println(f.rows); return f }",
            "f := &file{rows: []string{\"a\"}}; register(\"a\", &bump{f.rows}); defer f.show().close()",
        ),
        (false, "", "GIVE defer register(\"a\", add{m})"),
        (false, "", "GIVE defer show(m); register(\"c\", &count{m})"),
        // A `return` with no values gives back the named results.
        (
            true,
            "func build() (m map[string]int) { m = map[string]int{}; register(\"a\", add{m}); return }",
            "show(build())",
        ),
        (
            true,
            "",
            "f := func() (m map[string]int) { m = map[string]int{}; register(\"a\", add{m}); return }; show(f())",
        ),
        (
            true,
            "func build() (c config) { c.items = map[string]int{}; register(\"a\", add{c.items}); return }\nCONFIG",
            "fmt.Println(build().name)",
        ),
        (
            false,
            "func build() (n int) { m := map[string]int{}; register(\"a\", add{m}); return }",
            "fmt.Println(build())",
        ),
        (
            false,
            "func build() (m map[string]int) { m = map[string]int{}; f := func() { register(\"a\", add{nil}); return }; f(); return }",
            "show(build())",
        ),
        // An `any` has the map that was put in it.
        (
            true,
            "",
            "GIVE var i any = m; register(\"a\", add{i.(map[string]int)}); show(m)",
        ),
        (
            true,
            "",
            "GIVE i := any(m); n, ok := i.(map[string]int); register(\"a\", add{n}); fmt.Println(ok); show(m)",
        ),
        (
            true,
            "",
            "GIVE i := any(m); switch n := i.(type) { case map[string]int: register(\"a\", add{n}); case string: fmt.Println(n) }; show(m)",
        ),
        (
            true,
            "",
            "GIVE i := any(m); register(\"a\", add{m}); fmt.Println(i)",
        ),
        (
            true,
            "func put(v any) { register(\"a\", add{v.(map[string]int)}) }",
            "GIVE put(m); show(m)",
        ),
        (
            false,
            "func put(v any) { register(\"a\", add{v.(map[string]int)}) }",
            "put(map[string]int{})",
        ),
        (
            false,
            "",
            "GIVE i := any(m); register(\"a\", add{i.(map[string]int)})",
        ),
        // The elements of a slice are copied, not the maps they are.
        (
            true,
            "",
            "gs := []map[string]int{{}}; ms := make([]map[string]int, 1); copy(ms, gs); register(\"a\", add{ms[0]}); show(gs[0])",
        ),
        (
            true,
            "",
            "gs := []map[string]int{{}}; ms := append([]map[string]int(nil), gs...); register(\"a\", add{ms[0]}); show(gs[0])",
        ),
        (
            true,
            "",
            "GIVE ms := []map[string]int{}; ms = append(ms, m); register(\"a\", add{m}); show(ms[0])",
        ),
        (
            false,
            LINES,
            "words := []string{\"a\"}; more := make([]string, 1); copy(more, words); register(\"a\", &lines{more}); words[0] = \"b\"",
        ),
        // Put in a field or an element first.
        (
            true,
            CONFIG,
            "GIVE c := config{}; c.items = m; register(\"a\", add{m}); show(c.items)",
        ),
        (
            true,
            CONFIG,
            "GIVE c := config{items: m}; register(\"a\", add{m}); show(c.items)",
        ),
        (
            false,
            CONFIG,
            "GIVE c := config{}; c.items = m; register(\"a\", add{m}); fmt.Println(c.name)",
        ),
        (
            true,
            "",
            "GIVE groups := map[string]map[string]int{}; groups[\"x\"] = m; register(\"a\", add{m}); fmt.Println(groups)",
        ),
        (
            true,
            "var last map[string]int",
            "GIVE last = m; register(\"a\", add{m}); show(last)",
        ),
        (
            false,
            "",
            "GIVE a := &add{}; a.items = m; register(\"a\", a)",
        ),
        (
            true,
            "",
            "GIVE all := append([]Command{}, tags(m)); register(\"a\", all[0]); show(m)",
        ),
        // The caller has what a parameter points at, not a copy of it.
        (
            true,
            "CONFIG\nfunc setup(c *config) { m := map[string]int{}; c.items = m; register(\"a\", add{m}) }",
            "c := &config{}; setup(c); show(c.items)",
        ),
        (
            true,
            "func setup(groups map[string]map[string]int) { m := map[string]int{}; register(\"a\", add{m}); groups[\"x\"] = m }",
            "groups := map[string]map[string]int{}; setup(groups); fmt.Println(groups)",
        ),
        (
            false,
            "CONFIG\nfunc setup(c config) { m := map[string]int{}; c.items = m; register(\"a\", add{m}) }",
            "c := config{}; setup(c); show(c.items)",
        ),
        (
            false,
            "CONFIG\nfunc setup(c *config) { m := map[string]int{}; c = &config{items: m}; register(\"a\", add{m}) }",
            "c := &config{}; setup(c); show(c.items)",
        ),
        // Another map in the same place changes none.
        (
            false,
            "",
            "groups := map[string]map[string]int{}; for _, n := range []string{\"a\", \"b\"} { m := map[string]int{}; groups[n] = m; register(n, &count{m}) }; fmt.Println(groups)",
        ),
        // What a slice is of, by a pointer that was given on, and an array
        // that gets another value in its place.
        (
            true,
            "ITEMS",
            "GET r := p; register(\"a\", &list{all}); r.n = 7",
        ),
        (
            true,
            "ITEMS",
            "GET var r *item; r = p; register(\"a\", &list{all}); bump(r)",
        ),
        (
            true,
            "ITEMS",
            "sizes := [3]int{1}; register(\"a\", &nums{sizes[:]}); sizes = [3]int{7}",
        ),
        (
            true,
            "ITEMS",
            "var sizes [3]int; for i := range 3 { sizes = [3]int{i}; register(fmt.Sprint(i), &nums{sizes[:]}) }",
        ),
        (
            false,
            "ITEMS",
            "GET r := p; r.n = 7; register(\"a\", &list{all})",
        ),
        (
            false,
            "ITEMS",
            "GET p = &item{}; r := *p; register(\"a\", &list{all}); r.n = 7; fmt.Println(r)",
        ),
        (
            false,
            "ITEMS",
            "for i := range 3 { sizes := [3]int{}; sizes = [3]int{i}; register(fmt.Sprint(i), &nums{sizes[:]}) }",
        ),
        (
            false,
            "ITEMS",
            "sizes := []int{1}; register(\"a\", &nums{sizes}); sizes = []int{7}; fmt.Println(\"b\")",
        ),
    ] {
        let body = body.replace("GIVE ", GIVE).replace("GET ", GET);
        let decls = format!(
            "func show(m map[string]int) {{ fmt.Println(m) }}\n{}",
            decls
                .replace("CONFIG", CONFIG)
                .replace("ITEMS", ITEMS)
                .replace("FILE", FILE)
        );
        let found = kept_stops(&decls, &body);
        assert_eq!(!found.is_empty(), stops, "{decls}\n{body}\n{found:?}");
    }
}

/// A variable that is given a part of itself many times is read once for
/// each depth an alias is followed to, not once for each way through them.
#[test]
fn a_variable_with_many_aliases_is_read_in_seconds() {
    let steps = "p = p.next; ".repeat(60);
    let decls = format!(
        "type node struct {{ items map[string]int; next *node }}\nfunc last(p *node) {{ {steps}register(\"a\", add{{p.items}}) }}"
    );
    let started = std::time::Instant::now();
    let found = kept_stops(&decls, "n := &node{}; last(n); fmt.Println(n.items)");
    assert_eq!(found.len(), 1, "{found:?}");
    let took = started.elapsed();
    assert!(took.as_secs() < 30, "{took:?}");
}

/// Issues #231 and #343: long lines of names, functions and types, each of
/// which took the time of its square or more: 2,000 names of a map in 60
/// loops 11 s, 1,600 functions that call their neighbours 9 s, 8,000 types
/// one in the other 7 s, ten uses of a slice of 80,000 dimensions 7 s, as
/// many methods of a registry in place, functions and field types, 1,600 of
/// each, 56 s.
#[test]
fn long_lines_of_names_functions_and_types_are_read_in_seconds() {
    let commands = "package main\n\nimport \"fmt\"\n\ntype Command interface{ Run() }\n\ntype add struct{ m map[string]int }\n\nfunc (c *add) Run() { c.m[\"x\"]++ }\n\nvar commands = map[string]Command{}\n\nfunc register(n string, c Command) { commands[n] = c }\n\n";
    let mut names = format!("{commands}func main() {{\n");
    for k in 0..60 {
        names += &format!("for i{k} := 0; i{k} < 1; i{k}++ {{\n");
    }
    names += "m0 := map[string]int{}\n";
    for k in 1..6000 {
        names += &format!("m{k} := m{}\n", k - 1);
    }
    names += "fmt.Println(len(m5999))\n";
    names += &"}\n".repeat(61);

    let mut functions =
        "package main\n\nimport \"fmt\"\n\ntype app struct{ n int }\n\nvar held []*app\n\nfunc open() *app { a := &app{}; f0(a, 3); return a }\n\nfunc main() { fmt.Println(open().n) }\n\n"
            .to_string();
    let n = 6000;
    for k in 0..n {
        functions += &format!("func f{k}(a *app, i int) {{\n");
        if k + 1 < n {
            functions += &format!("if i > 0 {{ f{}(a, i-1) }}\n", k + 1);
        }
        functions += &match k {
            0 => "held = append(held, a)\n}\n\n".to_string(),
            _ => format!("if i > 1 {{ f{}(a, i-2) }}\n}}\n\n", k - 1),
        };
    }

    let mut types = commands.to_string();
    for k in 0..24_000 {
        types += &format!("type t{k} struct{{ next *t{} }}\n\n", k + 1);
    }
    types += "type t24000 struct{ c Command }\n\nvar all t0\n\nfunc main() { fmt.Println(all.next == nil) }\n";

    let slices = format!(
        "package main\n\nimport \"fmt\"\n\nfunc main() {{\n\tvar v {}int\n{}}}\n",
        "[]".repeat(80_000),
        "\tfmt.Sscan(\"\", &v)\n".repeat(60)
    );

    let mut registry = format!(
        "{commands}type Registry struct {{ cmds map[string]Command }}\n\nvar reg Registry\n\nvar all struct {{\n"
    );
    for k in 0..1600 {
        registry += &format!("a{k} A{k}\n");
    }
    registry += "}\n\n";
    for k in 0..1600 {
        registry += &format!(
            "type A{k} struct{{ n int }}\n\nfunc f{k}() {{ all.a{k}.n = 1; f{}() }}\n\nfunc (r *Registry) M{k}() {{ f{k}() }}\n\n",
            (k + 1) % 1600
        );
    }
    registry += "func main() { reg.M0(); fmt.Println(all.a0.n) }\n";
    for (what, text, stops) in [
        ("registry", registry, 0),
        ("names", names, 0),
        ("functions", functions, 0),
        ("types", types, 0),
        ("slices", slices, 5),
    ] {
        let started = Instant::now();
        let found = extract(&[("main.go", &text)]).unsupported;
        let took = started.elapsed();
        assert!(took.as_secs() < 20, "{what}: {took:?}");
        assert_eq!(found.len(), stops, "{what}: {found:?}");
        for u in found {
            assert_eq!(
                u.construct,
                "standard library function outside the v1 runtime (fmt.Sscan into *[][][][][][][]...)"
            );
        }
    }
}

/// Issue #231: a map declared in a `for` clause is the same one in every
/// turn, one declared in the body is not.
#[test]
fn a_map_of_a_for_clause_is_one_in_every_turn() {
    for (stops, body) in [
        (
            true,
            "for i, m := 0, map[string]int{}; i < 2; i++ { register(fmt.Sprint(i), add{m}) }",
        ),
        (
            true,
            "for i, m := 0, map[string]int{}; i < 2; i++ { if i == 0 { register(\"c\", &count{m}) } else { m[\"b\"] = 1 } }",
        ),
        (
            false,
            "for i, m := 0, map[string]int{}; i < 2; i++ { register(fmt.Sprint(i), &count{m}) }",
        ),
        (
            false,
            "for i := 0; i < 2; i++ { m := map[string]int{}; register(fmt.Sprint(i), add{m}) }",
        ),
    ] {
        let found = kept_stops("", body);
        assert_eq!(!found.is_empty(), stops, "{body}\n{found:?}");
    }
}

/// An interface's method changes a pointer, slice or map parameter when a
/// type that implements it does: the trait, every type and the callers
/// lend it `&mut`.
#[test]
fn an_interface_method_that_changes_its_parameter_borrows_it_mutably() {
    let types = "package main

import \"fmt\"

type stack struct{ data []int }

type op interface {
	Apply(s *stack, seen map[string]int, out []int)
	Look(s *stack) int
}

type push struct{ n int }

func (p push) Apply(s *stack, seen map[string]int, out []int) { s.data = append(s.data, p.n) }
func (p push) Look(s *stack) int                               { return len(s.data) }

type mark struct{}

func (mark) Apply(s *stack, seen map[string]int, out []int) { seen[\"mark\"]++; out[0] = len(s.data) }
func (mark) Look(s *stack) int                               { return s.data[0] }

func apply(o op, s *stack, seen map[string]int, out []int) int {
	o.Apply(s, seen, out)
	return o.Look(s)
}

func look(o op, s *stack) int { return o.Look(s) }

type peek struct{}

func (peek) Apply(s *stack, seen map[string]int, out []int) {}
func (peek) Look(s *stack) int                               { return 0 }

// peek changes nothing, but its method has the interface's signature.
func direct(p peek, s *stack, seen map[string]int) { p.Apply(s, seen, nil) }
";
    let main = "
func main() {
	s, seen, out := &stack{}, map[string]int{}, []int{0}
	for _, o := range OPS {
		fmt.Println(apply(o, s, seen, out), look(o, s))
	}
	direct(peek{}, s, seen)
}
";
    for (ops, value) in [
        ("[]op{push{1}, mark{}}", "Box"),
        ("ops", "std::rc::Rc"), // held by a package variable
    ] {
        let vars = if ops == "ops" {
            "\nvar ops = []op{push{1}, mark{}}\n"
        } else {
            ""
        };
        let (s, r) = rendered(&[(
            "main.go",
            &format!("{types}{vars}{}", main.replace("OPS", ops)),
        )]);
        let lent = "s: &mut Stack, seen: &mut HashMap<String, i64>, out: &mut [i64]";
        has(
            &r.files["src/main_go.rs"],
            &[&format!(
                "pub trait Op {{\n    fn apply(&self, {lent});\n    fn look(&self, s: &Stack) -> i64;\n}}"
            )],
        );
        assert_eq!(value == "Box", !r.files["src/main_go.rs"].contains("Rc<"));
        let lent = "mut s: &mut Stack, mut seen: &mut HashMap<String, i64>, mut out: &mut [i64]";
        for (id, want) in [
            ("Push::apply", format!("fn apply(&self, {lent})")),
            ("Mark::apply", format!("fn apply(&self, {lent})")),
            ("Peek::apply", format!("fn apply(&self, {lent})")),
            ("Mark::look", "fn look(&self, mut s: &Stack) -> i64".into()),
            ("apply", format!("fn apply(mut o: &dyn Op, {lent}) -> i64")),
            (
                "look",
                "fn look(mut o: &dyn Op, mut s: &Stack) -> i64".into(),
            ),
            (
                "direct",
                "fn direct(mut p: &Peek, mut s: &mut Stack, mut seen: &mut HashMap<String, i64>)"
                    .into(),
            ),
        ] {
            let got = signature(&s, &format!("main_go::{id}"));
            assert_eq!(got.trim_start_matches("pub "), want);
        }
    }
}

/// A type may have an interface's method from what it embeds, and another
/// one of the same name itself: only embedding stops there, with its
/// reason, also when the embedded type is in a package that is not read.
#[test]
fn a_method_that_only_has_the_name_does_not_implement() {
    let inner = "package store

type Store interface{ open(dir string, names []string) error }

type Base struct{}

func (Base) open(dir string, names []string) error { return nil }

func Use(s Store) error { return s.open(\"a\", nil) }
";
    let main = "package main

import \"probe/store\"

type node struct {
	store.Base
	flags int
}

func (n *node) open(flags int) { n.flags = flags }

func main() {
	n := &node{}
	n.open(1)
	store.Use(n)
}
";
    let outside = "package main

import \"example.com/fuse\"

type Store interface{ Open(dir string, name string, tags []string) error }

type node struct {
	fuse.Inode
	flags int
}

func (n *node) Open(flags int) { n.flags = flags }

func main() { (&node{}).Open(1) }
";
    let requires = "module probe\n\ngo 1.27\n\nrequire example.com/fuse v1.0.0\n";
    for files in [
        &[("main.go", main), ("store/store.go", inner)][..],
        &[("main.go", outside), ("go.mod", requires)][..],
    ] {
        let program = extract(files);
        let stops: Vec<&str> = program
            .unsupported
            .iter()
            .map(|u| u.construct.as_str())
            .collect();
        assert!(
            stops.iter().any(|s| s.starts_with("struct embedding")),
            "{stops:?}"
        );
    }
}

/// Go runs every `init` of a file, in the order written.
#[test]
fn every_init_of_a_file_runs() {
    let (s, r) = rendered(&[
        (
            "a.go",
            "package main\n\nimport \"fmt\"\n\nfunc init() { fmt.Println(\"a1\") }\n\nfunc init() { fmt.Println(\"a2\") }\n\nfunc init2() { fmt.Println(\"named\") }\n",
        ),
        (
            "b.go",
            "package main\n\nimport \"fmt\"\n\nfunc init() { fmt.Println(\"b1\") }\n\nfunc init() { fmt.Println(\"b2\") }\n\nfunc main() { init2() }\n",
        ),
    ]);
    let calls: Vec<&str> = r.files["src/main.rs"]
        .lines()
        .filter_map(|line| line.trim().strip_prefix("main_go::init"))
        .collect();
    assert_eq!(calls.len(), 4, "{calls:?}");
    let source = |call: &str| {
        let name = format!("init{}", call.trim_end_matches("();"));
        let slot = s.slots.iter().find(|slot| slot.name == name).unwrap();
        assert_eq!(
            slot.signature.as_deref(),
            Some(&*format!("pub fn {name}()"))
        );
        slot.ts_source.clone()
    };
    let order: Vec<String> = calls.iter().map(|call| source(call)).collect();
    for (text, want) in order.iter().zip(["a1", "a2", "b1", "b2"]) {
        assert!(text.contains(want), "{order:?}");
    }
}

/// A package variable whose name is a Rust keyword: its cell and the
/// function that gives its initial value have names of their own.
#[test]
fn a_variable_named_like_a_keyword_has_a_cell() {
    let (s, r) = rendered(&[(
        "main.go",
        "package main\n\nimport (\n\t\"flag\"\n\t\"fmt\"\n)\n\ntype A interface{ N() int }\n\ntype t struct{ n int }\n\nfunc (t *t) N() int { return t.n }\n\nvar as = []A{&t{1}}\n\nvar loop bool\n\nfunc main() {\n\tflag.BoolVar(&loop, \"loop\", false, \"\")\n\tflag.Parse()\n\tfmt.Println(as[0].N(), loop)\n}\n",
    )]);
    has(
        &r.files["src/main_go.rs"],
        &[
            "static AS_CELL: ",
            "pub fn r#as() -> std::rc::Rc<Vec<std::rc::Rc<dyn A>>> {",
            "static LOOP_CELL: ",
            "pub fn r#loop() -> go::Ptr<bool> {",
        ],
    );
    assert_eq!(
        signature(&s, "main_go::init_value_of_as"),
        "pub fn init_value_of_as() -> Vec<std::rc::Rc<dyn A>>"
    );
    assert_eq!(
        signature(&s, "main_go::init_value_of_loop"),
        "pub fn init_value_of_loop() -> go::Ptr<bool>"
    );
}

/// An interface the rules cannot write is an enum the model writes: the
/// cells and states name it, and the skeleton alone builds with an empty
/// type in its place. A type the model writes that implements a trait of
/// the rules is told so.
#[test]
fn interfaces_the_model_writes_are_named_in_the_cells() {
    let (_, r) = rendered(&[(
        "main.go",
        "package main\n\nimport \"fmt\"\n\ntype node struct {\n\tname string\n\tnext *node\n}\n\ntype Printer interface{ Print(n *node) string }\n\ntype plain struct{}\n\nfunc (plain) Print(n *node) string { return n.name }\n\ntype entry struct {\n\tp Printer\n\tn int\n}\n\ntype unused struct{ p Printer }\n\nvar printers = map[string]Printer{\"plain\": plain{}}\n\nvar table = []entry{{plain{}, 1}}\n\nvar added = map[string]Printer{}\n\ntype Runner interface{ Run() error }\n\ntype fn func() error\n\nfunc (f fn) Run() error { return f() }\n\nvar runners = map[string]Runner{\"f\": fn(func() error { return nil })}\n\nfunc main() {\n\tadded[\"x\"] = plain{}\n\tfmt.Println(printers[\"plain\"].Print(&node{}), table[0].n, runners[\"f\"].Run(), unused{}.p == nil)\n}\n",
    )]);
    let main = &r.files["src/main_go.rs"];
    has(
        main,
        &[
            "// Package variables hold its values: write it as a `pub enum Printer` that derives\n// `Clone`, a variant for each type that implements the interface",
            "pub fn printers() -> std::rc::Rc<HashMap<String, Printer>> {",
            "pub fn table() -> std::rc::Rc<Vec<Entry>> {",
            "pub static ADDED_STATE: std::cell::RefCell<HashMap<String, Printer>>",
            "#[derive(Clone)]\npub struct Printer;",
            "#[derive(Clone)]\npub struct Entry;",
            "/// `Fn2`, which you write, needs an `impl Runner for Fn2` of yours.",
        ],
    );
    // No cell names `unused`: the model writes it as it likes.
    lacks(main, &["pub struct Unused;"]);
}

/// What still stops before the model: values that are no interface of the
/// project's with methods.
#[test]
fn functions_any_and_standard_interfaces_stop() {
    let program = extract(&[(
        "main.go",
        "package main\n\nimport (\n\t\"fmt\"\n\t\"io\"\n\t\"os\"\n)\n\ntype empty interface{}\n\ntype named interface{ Name() string }\n\ntype a struct{}\n\nfunc (a) Name() string { return \"a\" }\n\nvar funcs = map[string]func() string{\"x\": func() string { return \"x\" }}\n\nvar anys = map[string]any{\"x\": 1}\n\nvar empties = map[string]empty{\"x\": 1}\n\nvar outs = map[string]io.Writer{\"out\": os.Stdout}\n\nvar inline = map[string]interface{ Name() string }{\"a\": a{}}\n\nvar ok = map[string]named{\"a\": a{}}\n\nfunc main() {\n\tfmt.Println(funcs[\"x\"](), anys[\"x\"], empties[\"x\"], len(outs), inline[\"a\"].Name(), ok[\"a\"].Name())\n}\n",
    )]);
    let mut listed: Vec<String> = program
        .unsupported
        .iter()
        .filter(|u| {
            u.construct
                .starts_with(skeleton::UNCOMPUTED_PACKAGE_VARIABLE)
        })
        .map(|u| {
            let rest = &u.construct[skeleton::UNCOMPUTED_PACKAGE_VARIABLE.len()..];
            rest.trim_start_matches(" (")
                .split(':')
                .next()
                .unwrap()
                .to_string()
        })
        .collect();
    listed.sort();
    assert_eq!(listed, ["anys", "empties", "funcs", "inline", "outs"]);
}

/// The worst shapes of the new checks, n = 2000: a registry of 2000 types
/// with one more that writes at the end of a chain of 2000 calls, and an
/// interface behind 2000 structs one inside the other.
#[test]
fn shared_interfaces_read_in_seconds() {
    let n = 2000;
    let mut text = String::from(
        "package main\n\nimport \"fmt\"\n\ntype node struct{ next *node }\n\ntype Runner interface{ Run(x int) int }\n\ntype Walker interface{ Walk(n *node) }\n\ntype chain struct{ m map[string]int }\n",
    );
    for i in 0..n {
        let next = if i + 1 < n {
            format!("c.step{}()", i + 1)
        } else {
            "c.m[\"a\"]++".to_string()
        };
        text.push_str(&format!(
            "\nfunc (c chain) step{i}() {{ {next} }}\n\ntype r{i} struct{{ n int }}\n\nfunc (r *r{i}) Run(x int) int {{ return r.n + x }}\n\ntype d{i} struct{{ in {} }}\n",
            if i + 1 < n {
                format!("d{}", i + 1)
            } else {
                "Walker".to_string()
            }
        ));
    }
    text.push_str("\nfunc (c chain) Run(x int) int { c.step0(); return x }\n\nvar deep = map[string]d0{}\n\nvar all = map[string]Runner{\n\t\"chain\": chain{m: map[string]int{}},\n");
    for i in 0..n {
        text.push_str(&format!("\t\"{i}\": &r{i}{{}},\n"));
    }
    text.push_str("}\n\nfunc main() { fmt.Println(len(all), len(deep)) }\n");
    let started = Instant::now();
    let program = extract(&[("main.go", &text)]);
    let s = skeleton::generate(&program, "probe");
    let took = started.elapsed();
    assert!(took.as_secs() < 60, "{took:?}");
    assert_eq!(
        signature(&s, "main_go::Chain::run"),
        "pub fn run(&mut self, mut x: i64) -> i64"
    );
    let r = s.render_alone();
    has(
        &r.files["src/main_go.rs"],
        &[
            "impl Runner for go::Ptr<R1999> {",
            "#[derive(Clone)]\npub struct D1999;",
        ],
    );
}

/// `types` types that each implement `traits` interfaces package variables
/// hold.
fn crossed(types: usize, traits: usize) -> String {
    let mut text = String::from("package main\n\nimport \"fmt\"\n");
    for i in 0..traits {
        text.push_str(&format!(
            "\ntype I{i} interface{{ Run() int }}\n\nvar v{i} []I{i}\n"
        ));
    }
    for i in 0..types {
        text.push_str(&format!(
            "\ntype T{i} struct{{ n int }}\n\nfunc (t *T{i}) Run() int {{ t.n++; return t.n }}\n"
        ));
    }
    text.push_str("\nfunc main() { fmt.Println(len(v0)) }\n");
    text
}

/// The rules write a trait block for each interface of a type, and stop
/// when they are more than any program has: n types with n interfaces make
/// n * n of them (400 of each took 26 s and 28 MB).
#[test]
fn types_with_hundreds_of_interfaces_stop_in_seconds() {
    const CROWDED: &str =
        "type that implements more than 32 interfaces whose values package variables hold";
    let started = Instant::now();
    for (types, traits, stops) in [(3, 32, 0), (3, 33, 3), (1, 2000, 1), (400, 400, 400)] {
        let program = extract(&[("main.go", &crossed(types, traits))]);
        let listed = program
            .unsupported
            .iter()
            .filter(|u| u.construct == CROWDED);
        assert_eq!(listed.count(), stops, "{types} x {traits}");
        assert_eq!(program.unsupported.len(), stops);
        let main =
            skeleton::generate(&program, "probe").render_alone().files["src/main_go.rs"].clone();
        let blocks = main.matches(" for go::Ptr<T").count();
        assert_eq!(blocks, if stops == 0 { types * traits } else { 0 });
        assert!(main.len() < 2_000_000, "{}", main.len());
    }
    let took = started.elapsed();
    assert!(took.as_secs() < 60, "{took:?}");
}

const KEPT_OUTSIDE: &str =
    "pointer that a function returns after giving it to an error or a standard library value";
const KEPT_PART: &str = "address of a field or an element kept elsewhere by a function that returns a pointer to the whole value";

/// What the frontend says of a function that gives back a new value, and of
/// where that is kept: `kept`, and with it where Rust cannot, or `fresh`.
fn given_back(f: &rustport::ir::Function, stops: &[&str]) -> &'static str {
    match (f.returns_kept, f.returns_fresh) {
        (true, false) if stops == [KEPT_OUTSIDE] => "stop",
        (true, false) if stops == [KEPT_PART] => "part",
        (true, false) if stops.is_empty() => "kept",
        (false, true) if stops.is_empty() => "fresh",
        (false, false) if stops.is_empty() => "neither",
        _ => "something else",
    }
}

/// Issue #245: a function that gives back a new value after it put the
/// pointer somewhere else gives that pointer, not a copy. What only the
/// function's own variables hold is gone after the call. An error or a
/// standard library value would hold a copy, and so would a pointer to a
/// part of it, or a flag that is parsed after the function returned.
#[test]
fn a_new_value_that_is_kept_elsewhere_is_given_back_as_a_pointer() {
    let text = r#"package PACKAGE

import (
	"bufio"
	"flag"
	"fmt"
	"io"
	"maps"
	"slices"
	"strings"
)

type Command interface{ Run() }

type App struct {
	cmds  map[string]Command
	n     int
	seat  seat
	buf   [4]byte
	seats []seat
	named map[string]*seat
	cur   *seat
	at    *int
	err   error
	in    *bufio.Scanner
	big   int64
}

type seat struct {
	n    int
	next *seat
}

func (a *App) num() *int { return &a.n }

func (a *App) pick(i int) *seat { s := &a.seats[i]; return s }

func (a *App) focus(i int) { a.cur = &a.seats[i]; a.at = &a.n }

func (a *App) move(s *seat) { a.cur = s }

func link(s, to *seat) { s.next = to }

func one(nums ...*int) *int { return nums[0] }

func (a *App) check() error { if a.n > 9 { return a }; return nil }

func (a *App) open() error { return fmt.Errorf("app %d", a.n) }

func (a *App) enroll(d *desk) { d.app = a }

func two(a *App) (int, *App) { return 1, a }

func second(n int, a *App) *App { return a }

func parse() []string { flag.Parse(); return flag.Args() }

func pair() { args := parse(); fmt.Println(args) }

func maybe() { if len(flag.Args()) > 0 { flag.Parse() } }

func (s *seat) Sit() { s.n++ }

func (s *seat) Same() *seat { return s }

func (s *seat) Take(d *desk) { d.seat = s }

func (a *App) flags() { flag.IntVar(&a.n, "n", 0, "") }

func bind(a *App) { a.flags() }

func fill(a *App, r io.Reader) { r.Read(a.buf[:]) }

func three(n *int) { *n = 3 }

func (a *App) asErr() error { return a }

func (a *App) asCommand() Command { return a }

func (a *App) Add(name string, c Command) { a.cmds[name] = c }

func (a *App) Bump() { a.n++ }

func (a *App) With(n int) *App { a.n = n; return a }

func (a *App) Run() {}

func (a *App) Write(p []byte) (int, error) { a.n += len(p); return len(p), nil }

func (a *App) Error() string { return "app" }

type help struct{ app *App }

func (h *help) Run() { fmt.Println(h.app.n) }

type words struct{ text string }

func (w *words) Run() { fmt.Println(w.text) }

type reader struct {
	app  *App
	cur  []string
	at   *int
	err  error
	list []*App
	set  map[*App]bool
	pair [2]*App
	find func() *App
}

func (r *reader) line(text string) { r.cur = append(r.cur, text); r.app.n++ }

func (r *reader) flush() { r.app.Add("words", &words{strings.Join(r.cur, " ")}); r.cur = nil }

func (r *reader) owner() *App { return r.app }

func (r *reader) save(d *desk) { d.app = r.app }

func (r *reader) help() { r.app.Add("help", &help{app: r.app}) }

func (r *reader) number(d *desk) { d.num = &r.app.n }

func (r *reader) with(a *App) *reader { r.app = a; return r }

func readerOf(a *App) *reader { return &reader{app: a} }

func setApp(r *reader, a *App) { r.app = a }

func setBoth(r *reader, a *App) { r.app = a; r.at = &a.n }

func (r *reader) setErr(a *App) { r.app = a; r.err = a }

type node struct {
	n    int
	kids []*node
	up   *node
}

func tree(texts []string) *node {
	root := &node{}
	open := []*node{root}
	for range texts {
		top := open[len(open)-1]
		kid := &node{}
		top.kids = append(top.kids, kid)
		open = append(open, kid)
	}
	return root
}

func parents(texts []string) *node {
	root := &node{}
	cur := root
	for range texts {
		kid := &node{up: cur}
		cur.kids = append(cur.kids, kid)
		cur = kid
	}
	return root
}

type desk struct {
	reader *reader
	nums []*int
	key map[*App]bool
	keys map[string]*int
	list []*holder
	app *App
	all []*App
	by  map[string]*App
	run func()
	err error
	cmd Command
	out *bufio.Writer
	num *int
	seat *seat
	buf []byte
	refs []ref[App]
	more refs[App]
}

type holder struct {
	num *int
	err error
}

func (h *holder) show() { fmt.Println(*h.num) }

func (h holder) save(d *desk) { d.list = append(d.list, &h) }

func (d *desk) first() *holder { return d.list[0] }

func (d *desk) spare() *holder { return &holder{} }

func found(d *desk) *holder { return d.list[0] }

func (d *desk) note(n *int) { d.num = n }

type noter interface{ note(n *int) }

func (d *desk) hold(nums ...*int) { d.nums = append(d.nums, nums...) }

func (d *desk) Load(a *App) error { a.n = 3; return nil }

func (d *desk) Save(a *App) error { d.err = a; return nil }

type saver interface{ Save(a *App) error }

type taker interface{ Take(a *App) }

type plain struct{}

func (plain) Take(a *App) { a.n = 0 }

type box[T any] struct {
	app *App
	val T
}

func (b *box[T]) Take(a *App) { b.app = a }

type ref[T any] struct{ p *T }

type refs[T any] struct{ list []ref[T] }

func (d *desk) refer(r ref[App]) { d.refs = append(d.refs, r) }

func keep(a *App, d *desk) { d.app = a }

func keepLater(a *App, d *desk) { keep(a, d) }

func look(a *App) int { return a.n }

type option func(*App)

func size(n int) option { return func(a *App) { a.n = n } }

func apply(a *App, options ...option) {
	for _, o := range options {
		o(a)
	}
}

type filler interface{ Fill(a *App) }

type zero struct{}

func (zero) Fill(a *App) { a.n = 0 }

type keeper interface{ Keep(a *App) }

func (d *desk) Keep(a *App) { d.app = a }

func each(f func()) { f() }

func fail(a *App, d *desk) { failAgain(a, d) }

func failAgain(a *App, d *desk) { d.err = a }

func (a *App) Fail(d *desk) { fail(a, d) }

func same(a *App) *App { return a.With(1) }

func twice(a *App, d *desk) *App { d.app = same(a); return a }

func NewApp(d *desk) (*App, error) {
	a := &App{cmds: map[string]Command{}}
	BODY
	return a, nil
}

func Main() { flag.Parse(); fmt.Println(NewApp(&desk{by: map[string]*App{}})); fmt.Println(look(nil), strings.ToUpper("x"), bufio.ScanLines, slices.Max([]int{1}), maps.Keys(map[int]int{}), tree(nil), parents(nil)) }
"#;
    let cases = [
        ("kept", "a.Add(\"help\", &help{app: a})"),
        ("kept", "d.app = a"),
        ("kept", "d.all = append(d.all, a)"),
        ("kept", "d.by[\"x\"] = a"),
        ("kept", "d.run = func() { a.n++ }"),
        ("kept", "keep(a, d)"),
        ("kept", "keepLater(a, d)"),
        ("kept", "b := a; d.app = b"),
        ("kept", "d.cmd = a"),
        ("kept", "a.Add(\"me\", a)"),
        ("kept", "defer func() { d.app = a }()"),
        ("kept", "f := func() { a.n++ }; d.run = f"),
        ("kept", "d.run = a.Bump"),
        ("kept", "if d.app == nil { d.app = a }"),
        ("kept", "*d = desk{app: a}"),
        // What only the function has is gone with it (the parser of a file).
        ("fresh", "h := &help{a}; h.Run()"),
        (
            "fresh",
            "r := &reader{app: a}; for _, w := range []string{\"x\"} { r.line(w) }; r.flush()",
        ),
        ("fresh", "r := reader{app: a}; r.line(\"x\"); r.flush()"),
        ("fresh", "r := &reader{}; r.app = a; r.line(\"x\")"),
        ("fresh", "r := readerOf(a); r.line(\"x\")"),
        ("fresh", "r := &reader{}; setApp(r, a); r.owner().n = 2"),
        (
            "fresh",
            "r := &reader{app: a}; r.app.focus(0); r.app.cmds[\"x\"] = &words{}",
        ),
        (
            "fresh",
            "list := []*App{a}; list = append(list, a); list[0].n = 1",
        ),
        // .. unless that, or what is read out of it, is put somewhere.
        ("kept", "r := &reader{app: a}; d.reader = r"),
        ("kept", "r := &reader{app: a}; d.app = r.app"),
        ("kept", "r := &reader{app: a}; b := r.owner(); d.app = b"),
        ("kept", "r := &reader{app: a}; r.save(d)"),
        ("kept", "r := &reader{app: a}; save := r.save; save(d)"),
        ("kept", "enroll := a.enroll; enroll(d)"),
        ("kept", "r := &reader{app: a}; r.help()"),
        (
            "kept",
            "r := &reader{app: a}; r.app.cmds[\"help\"] = &help{a}",
        ),
        ("kept", "r := &reader{}; setApp(r, a); r.save(d)"),
        ("kept", "r := &reader{app: a}; q := *r; d.app = q.app"),
        ("kept", "r := &reader{list: []*App{a}}; d.app = r.list[0]"),
        (
            "kept",
            "r := &reader{list: []*App{a}}; for _, b := range r.list { d.app = b }",
        ),
        (
            "kept",
            "r := &reader{set: map[*App]bool{a: true}}; for b := range r.set { d.app = b }",
        ),
        (
            "kept",
            "r := &reader{pair: [2]*App{a, nil}}; d.app = r.pair[0]",
        ),
        (
            "kept",
            "r := &reader{find: func() *App { return a }}; d.app = r.find()",
        ),
        (
            "kept",
            "find := func() (int, *App) { return 1, a }; _, b := find(); d.app = b",
        ),
        ("kept", "p := &a; d.app = *p"),
        ("kept", "var c Command = &help{a}; d.app = c.(*help).app"),
        (
            "kept",
            "m := map[string]*App{\"x\": a}; d.all = slices.Collect(maps.Values(m))",
        ),
        (
            "kept",
            "slices.SortFunc([]*App{a}, func(b, c *App) int { d.app = b; return 0 })",
        ),
        ("part", "r := &reader{app: a}; d.num = &r.app.n"),
        ("part", "r := &reader{app: a}; r.number(d)"),
        ("part", "r := &reader{app: a}; r.app.seat.Take(d)"),
        ("part", "take := a.seat.Take; take(d)"),
        ("part", "found(d).num = &a.n"),
        // The struct may be somewhere else already.
        (
            "kept",
            "r := &reader{}; list := []*reader{r}; list[0].app = a; d.reader = r",
        ),
        ("kept", "r := d.reader; r.app = a"),
        ("fresh", "r := &reader{}; setBoth(r, a); r.line(\"x\")"),
        ("fresh", "r := &reader{}; r.setErr(a); r.line(\"x\")"),
        ("stop", "d.err = a"),
        ("stop", "d.out = bufio.NewWriter(a)"),
        ("stop", "w := bufio.NewWriter(a); d.out = w"),
        ("stop", "b := a; d.err = b"),
        (
            "stop",
            "b := a; d.app = a; d.err = b; if a.n > 0 { return b, nil }",
        ),
        ("stop", "fail(a, d)"),
        ("stop", "a.Fail(d)"),
        ("stop", "d.err = fmt.Errorf(\"x: %w\", a)"),
        ("fresh", "fmt.Println(fmt.Sprint(a))"),
        ("fresh", "a.Bump()"),
        ("fresh", "a.n = look(a)"),
        ("fresh", "fmt.Println(a.n, a)"),
        ("fresh", "func() { a.n++ }()"),
        ("fresh", "each(func() { a.n++ })"),
        ("fresh", "inc := func() { a.n++ }; inc()"),
        (
            "fresh",
            "var inc func(int); inc = func(k int) { if k > 0 { a.n++; inc(k - 1) } }; inc(3)",
        ),
        ("fresh", "b := &App{}; d.app = b"),
        ("fresh", "b := a; b.n++"),
        (
            "fresh",
            "w := bufio.NewWriter(a); fmt.Fprintln(w, \"x\"); w.Flush()",
        ),
        ("fresh", "a.Add(\"help\", &help{app: &App{}})"),
        ("fresh", "a.With(3)"),
        ("fresh", "for i := range 3 { a.n += i }"),
        (
            "neither",
            "if a == nil { return nil, nil }; b := a; b = nil; if d.app != nil { return b, nil }",
        ),
        ("fresh", "a.With(3).With(4)"),
        ("fresh", "b := a.With(3); b.n++"),
        ("kept", "d.app = a.With(3)"),
        ("fresh", "same(a)"),
        ("fresh", "for _, o := range []option{size(3)} { o(a) }"),
        ("fresh", "size(3)(a)"),
        ("kept", "f := d.Keep; f(a)"),
        ("kept", "(*desk).Keep(d, a)"),
        ("kept", "f := (*desk).Keep; f(d, a)"),
        ("stop", "(*App).Fail(a, d)"),
        (
            "kept",
            "var k keeper = d; f := k.Keep; f(a); f = func(a *App) {}",
        ),
        ("kept", "for _, f := range []func(*App){d.Keep} { f(a) }"),
        ("fresh", "apply(a, size(3))"),
        ("fresh", "var f filler = zero{}; f.Fill(a)"),
        ("fresh", "p := &a.n; *p = 3"),
        ("fresh", "three(&a.n); a.seat.Sit(); a.seat.Same().Sit()"),
        ("fresh", "fill(a, strings.NewReader(\"x\"))"),
        ("kept", "d.run = a.seat.Sit"),
        (
            "fresh",
            "if k, err := io.Reader(strings.NewReader(\"x\")).Read(a.buf[:]); err == nil { a.n = k }",
        ),
        ("stop", "d.err = a.asErr()"),
        ("kept", "d.cmd = a.asCommand()"),
        ("part", "d.num = &a.n"),
        ("part", "p := &a.n; d.num = p"),
        ("part", "d.buf = a.buf[:]"),
        ("part", "d.seat = a.seat.Same()"),
        ("part", "a.seat.Take(d)"),
        ("fresh", "flag.IntVar(&a.n, \"n\", 0, \"\"); flag.Parse()"),
        ("fresh", "a.flags(); flag.Parse()"),
        ("fresh", "bind(a); flag.Parse()"),
        ("part", "flag.IntVar(&a.n, \"n\", 0, \"\")"),
        ("part", "flag.Parse(); bind(a)"),
        ("kept", "var k keeper = d; k.Keep(a)"),
        (
            "kept",
            "set := func(a *App, n int) { d.app = a }; set(a, 1)",
        ),
        ("fresh", "set := func(a *App, n int) { a.n = n }; set(a, 1)"),
        ("kept", "d.app = same(a)"),
        ("kept", "twice(a, d)"),
        (
            "fresh",
            "a.pick(0).n = 3; a.pick(1).Sit(); *a.num() = 2; fmt.Println(*a.num(), a.pick(0))",
        ),
        ("fresh", "s := a.pick(0); s.n++; s.Same().Sit()"),
        ("part", "d.num = a.num()"),
        ("part", "d.seat = a.pick(0).Same()"),
        ("part", "s := a.pick(0); d.seat = s"),
        ("fresh", "a.focus(0); a.cur.n = 2"),
        (
            "fresh",
            "for i := range a.seats { a.named[\"x\"] = &a.seats[i] }",
        ),
        (
            "fresh",
            "a.seat.next = &a.seat; a.move(a.pick(0)); link(&a.seat, a.pick(1))",
        ),
        (
            "fresh",
            "var last *seat; for i := range a.seats { s := &a.seats[i]; if last != nil { last.next = s }; last = s }",
        ),
        ("part", "link(d.seat, &a.seat)"),
        (
            "part",
            "h := &holder{num: &a.n}; d.list = append(d.list, h)",
        ),
        (
            "fresh",
            "h := &holder{num: &a.n}; h.show(); nums := []*int{&a.n}; for _, n := range nums { *n = 1 }",
        ),
        (
            "part",
            "nums := []*int{&a.n}; for _, n := range nums { d.num = n }",
        ),
        (
            "part",
            "nums := map[string]*int{}; nums[\"x\"] = &a.n; d.keys = nums",
        ),
        ("part", "d.hold(&a.n)"),
        ("fresh", "*one(&a.n) = 3"),
        ("part", "d.num = one(&a.n)"),
        ("part", "var n noter = d; n.note(&a.n)"),
        ("part", "n := d.note; n(&a.n)"),
        ("part", "f := func() *int { return &a.n }; d.num = f()"),
        ("part", "p := &a.n; d.run = func() { *p = 3 }"),
        ("part", "far := d; far.num = &a.n"),
        ("fresh", "h := &holder{}; h.num = &a.n; h.show()"),
        ("part", "h := holder{num: &a.n}; h.save(d)"),
        ("part", "d.first().num = &a.n"),
        ("fresh", "h := d.spare(); h.num = &a.n; h.show()"),
        (
            "part",
            "h := found(d); h.num = &a.n; d.list = append(d.list, h)",
        ),
        ("stop", "f := func() *App { return a }; d.err = f()"),
        ("kept", "for _, b := range []*App{a} { b.enroll(d) }"),
        ("fresh", "if a.open() != nil { return nil, a.open() }"),
        (
            "fresh",
            "if err := a.open(); err != nil { return nil, fmt.Errorf(\"load %v: %w\", a, err) }",
        ),
        ("fresh", "if a.n > 0 { return nil, a }"),
        (
            "fresh",
            "if a.n > 0 { return nil, fmt.Errorf(\"load: %w\", a) }",
        ),
        (
            "stop",
            "if a.n > 0 { return a, fmt.Errorf(\"load: %w\", a) }",
        ),
        (
            "fresh",
            "if err := a.check(); err != nil { return nil, err }",
        ),
        ("stop", "d.err = a.check()"),
        ("stop", "a.err = a"),
        (
            "fresh",
            "if err := d.Load(a); err != nil { return nil, err }",
        ),
        (
            "stop",
            "if err := d.Save(a); err != nil { return nil, err }",
        ),
        ("stop", "var s saver = d; s.Save(a)"),
        ("stop", "f := d.Save; f(a)"),
        ("stop", "d.list = []*holder{{err: a}}"),
        ("kept", "keep(second(two(a)), d)"),
        ("kept", "var t taker = plain{}; t.Take(a)"),
        ("kept", "a.enroll(d)"),
        // A pointer to the type parameter is one to the argument.
        ("kept", "r := ref[App]{p: a}; d.refs = append(d.refs, r)"),
        ("kept", "r := ref[App]{p: a}; d.refer(r)"),
        (
            "kept",
            "r := refs[App]{}; r.list = []ref[App]{{a}}; d.more = r",
        ),
        ("fresh", "r := ref[App]{p: a}; r.p.n = 2"),
        ("kept", "d.key[a] = true"),
        (
            "fresh",
            "flag.Int64Var(&a.big, \"big\", 0, \"\"); flag.Parse()",
        ),
        ("fresh", "flag.IntVar(&a.n, \"n\", 0, \"\"); pair()"),
        (
            "fresh",
            "if a.n == 0 { flag.IntVar(&a.n, \"n\", 0, \"\") }; if len(parse()) > 1 { a.n++ }",
        ),
        ("part", "flag.IntVar(&a.n, \"n\", 0, \"\"); maybe()"),
        (
            "part",
            "flag.IntVar(&a.n, \"n\", 0, \"\"); if a.n > 0 { flag.Parse() }",
        ),
        (
            "fresh",
            "a.in = bufio.NewScanner(strings.NewReader(\"x\")); a.in.Scan()",
        ),
    ];
    // Every case is a package. A program gets a few of them: `words` runs every
    // `Command` there is, and a type with more than 32 shared interfaces stops.
    for cases in cases.chunks(16) {
        let package = |n: usize| format!("p{n}/app.go");
        let mut files: Vec<(String, String)> = cases
            .iter()
            .enumerate()
            .map(|(n, (_, body))| {
                let text = text.replace("PACKAGE", &format!("p{n}"));
                (package(n), text.replace("BODY", body))
            })
            .collect();
        let lines = |line: &dyn Fn(usize) -> String| (0..cases.len()).map(line).collect::<String>();
        files.push((
            "main.go".into(),
            format!(
                "package main\n\nimport (\n{})\n\nfunc main() {{\n{}}}\n",
                lines(&|n| format!("\t\"probe/p{n}\"\n")),
                lines(&|n| format!("\tp{n}.Main()\n")),
            ),
        ));
        let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (&**f, &**t)).collect();
        let program = extract(&files);
        for (n, (want, body)) in cases.iter().enumerate() {
            let new_app = program
                .modules
                .iter()
                .filter(|m| m.file == package(n))
                .flat_map(|m| &m.items)
                .find_map(|i| match i {
                    Item::Function(f) if f.name == "NewApp" => Some(f),
                    _ => None,
                })
                .unwrap();
            let stops: Vec<&str> = program
                .unsupported
                .iter()
                .filter(|u| u.file == package(n))
                .map(|u| u.construct.as_str())
                .collect();
            let got = given_back(new_app, &stops);
            assert_eq!(got, *want, "{body}\n{stops:?}");
        }
    }
}

/// What only the function's own variables have is gone when it returns: the
/// parser of a document has a pointer to it, and nothing else does then. Its
/// blocks need no `go::Ptr`, so a slice that goes into one stops nothing.
#[test]
fn a_new_value_that_only_a_local_struct_has_is_given_back_itself() {
    let program = extract(&[(
        "main.go",
        r#"package main

import (
	"fmt"
	"strings"
)

type block interface{ render() string }

type para struct{ lines []string }

func (p *para) render() string { return "<p>" + strings.Join(p.lines, " ") + "</p>" }

type doc struct{ blocks []block }

type parser struct {
	doc *doc
	cur []string
}

func (p *parser) line(text string) {
	if text == "" {
		p.flush()
		return
	}
	p.cur = append(p.cur, text)
}

func (p *parser) flush() {
	if len(p.cur) > 0 {
		p.doc.blocks = append(p.doc.blocks, &para{lines: p.cur})
		p.cur = nil
	}
}

func parse(text string) *doc {
	d := &doc{}
	p := &parser{doc: d}
	for _, l := range strings.Split(text, "\n") {
		p.line(l)
	}
	p.flush()
	return d
}

func main() {
	for _, b := range parse("a\nb\n\nc").blocks {
		fmt.Println(b.render())
	}
}
"#,
    )]);
    assert!(program.unsupported.is_empty(), "{:?}", program.unsupported);
    let parse = program.modules[0].items.iter().find_map(|i| match i {
        Item::Function(f) if f.name == "parse" => Some((f.returns_fresh, f.returns_kept)),
        _ => None,
    });
    assert_eq!(parse, Some((true, false)));
}

/// A struct that has the pointer and then gets an address of a part of the
/// value, or the pointer as an error, stops the conversion as one that gets
/// them the other way round, also when a function or a method puts them
/// there: whatever is found first.
#[test]
fn what_a_kept_struct_has_is_found_in_any_order() {
    const HEAD: &str = "package main

import \"fmt\"

type app struct{ n int }

func (a *app) Error() string { return \"app\" }

type holder struct {
	app *app
	num *int
	err error
}

var kept []*holder

func link(h *holder, a *app) { h.app = a; h.num = &a.n }

func linkBack(h *holder, a *app) { h.num = &a.n; h.app = a }

func (h *holder) link(a *app) { h.app = a; h.num = &a.n }

func (h *holder) fail(a *app) { h.app = a; h.err = a }
";
    let cases = [
        ("h.app = a; h.num = &a.n", true),
        ("h.num = &a.n; h.app = a", true),
        ("link(h, a)", true),
        ("linkBack(h, a)", true),
        ("h.link(a)", true),
        ("h.app = a; h.err = a", false),
        ("h.err = a; h.app = a", false),
        ("h.fail(a)", false),
    ];
    let mut text = HEAD.to_string();
    for (n, (body, _)) in cases.iter().enumerate() {
        text += &format!(
            "\nfunc new{n}() *app {{ a := &app{{}}; h := &holder{{}}; {body}; kept = append(kept, h); return a }}\n"
        );
    }
    let calls: String = (0..cases.len()).map(|n| format!("new{n}(), ")).collect();
    text += &format!("\nfunc main() {{ fmt.Println({calls}len(kept)) }}\n");
    let program = extract(&[("main.go", &text)]);
    for (n, (body, part)) in cases.iter().enumerate() {
        let name = format!("new{n}");
        let line = 1 + text[..text.find(&format!("func {name}(")).unwrap()]
            .matches('\n')
            .count() as u32;
        let stops: Vec<&str> = program
            .unsupported
            .iter()
            .filter(|u| u.line == line)
            .map(|u| u.construct.as_str())
            .collect();
        assert_eq!(
            stops,
            [if *part { KEPT_PART } else { KEPT_OUTSIDE }],
            "{body}"
        );
    }
    assert_eq!(program.unsupported.len(), cases.len());
}

/// What another function gives back is not the caller's own when that one put
/// it somewhere too: a new value that is put in it stays there. Neither the
/// order of the two in the file matters nor that they call each other.
#[test]
fn a_new_value_put_in_what_others_have_is_kept() {
    const HEAD: &str = "package main

import \"fmt\"

type user struct {
	name string
	n    int
}

func (u *user) Error() string { return u.name }

type session struct {
	id    int
	user  *user
	users []*user
	num   *int
	err   error
}

type page struct {
	n       int
	user    *user
	session *session
}

type store struct {
	all   []*session
	last  *session
	pages []*page
}

var sessions []*session

var pages []*page

func set(x *session, u *user) { x.user = u }
";
    const OPEN: &str = "func (s *store) open#() *session { x := &session{id: len(s.all)}; s.all = append(s.all, x); return x }";
    const OPEN_IN: &str =
        "func openIn#(s *store) *session { x := &session{}; s.last = x; return x }";
    const OPEN_ANY: &str =
        "func openAny#() *session { x := &session{}; sessions = append(sessions, x); return x }";
    let cases = [
        ("kept", OPEN, "x := s.open#(); x.user = u"),
        ("kept", OPEN, "x := s.open#(); x.users = append(x.users, u)"),
        ("kept", OPEN_IN, "x := openIn#(s); x.user = u"),
        ("kept", OPEN_IN, "x := openIn#(s); set(x, u)"),
        ("kept", OPEN_ANY, "x := openAny#(); x.user = u"),
        (
            "kept",
            "func (s *store) try#() (*session, error) { x := &session{}; s.last = x; if len(s.all) > 9 { return nil, fmt.Errorf(\"full\") }; return x, nil }",
            "x, err := s.try#(); if err == nil { x.user = u }",
        ),
        // Two levels: the page is in a session that the store has.
        (
            "kept",
            "func (s *store) page#() *page { p := &page{}; x := s.root#(); x.id = p.n; s.pages = append(s.pages, p); return p }

func (s *store) root#() *session { x := &session{}; s.last = x; return x }",
            "p := s.page#(); p.user = u",
        ),
        // Two that call each other: `ping` puts its session in what `pong`
        // gives, and only that is in a package variable.
        (
            "kept",
            "func ping#(k int) *session { x := &session{}; if k > 0 { p := pong#(k - 1); p.session = x }; return x }

func pong#(k int) *page { p := &page{}; if k > 0 { p.n = ping#(k - 1).id }; pages = append(pages, p); return p }",
            "x := ping#(1); x.user = u",
        ),
        ("part", OPEN_ANY, "x := openAny#(); x.num = &u.n"),
        ("stop", OPEN_ANY, "x := openAny#(); x.err = u"),
        // What nothing else has, and what gets nothing of it.
        (
            "fresh",
            "func alone#() *session { x := &session{}; x.id = 1; return x }",
            "x := alone#(); x.user = u; x.num = &u.n",
        ),
        ("fresh", OPEN, "x := s.open#(); u.n = x.id"),
    ];
    let mut text = HEAD.to_string();
    let mut wanted = Vec::new();
    for caller_first in [false, true] {
        for (want, opens, body) in cases {
            let n = wanted.len().to_string();
            let login =
                format!("func login#(s *store) *user {{ u := &user{{}}; {body}; return u }}");
            let (first, second) = if caller_first {
                (login.as_str(), opens)
            } else {
                (opens, login.as_str())
            };
            text += &format!("\n{first}\n\n{second}\n").replace('#', &n);
            wanted.push((want, body, caller_first));
        }
    }
    let calls: String = (0..wanted.len())
        .map(|n| format!("login{n}(s), "))
        .collect();
    text += &format!("\nfunc main() {{ s := &store{{}}; fmt.Println({calls}len(s.all)) }}\n");
    let program = extract(&[("main.go", &text)]);
    for (n, (want, body, caller_first)) in wanted.iter().enumerate() {
        let name = format!("login{n}");
        let login = program.modules[0]
            .items
            .iter()
            .find_map(|i| match i {
                Item::Function(f) if f.name == name => Some(f),
                _ => None,
            })
            .unwrap();
        let stops: Vec<&str> = program
            .unsupported
            .iter()
            .filter(|u| u.line == login.snippet.span.line)
            .map(|u| u.construct.as_str())
            .collect();
        assert_eq!(
            given_back(login, &stops),
            *want,
            "{body}, caller first: {caller_first}\n{stops:?}"
        );
    }
}

/// What `login`, which makes a user, runs each of these bodies and gives the
/// user back, says of it ([`given_back`]). A program has five of them, for
/// the frontend lists five places of a file for each reason.
fn logins_give_back(head: &str, cases: &[(&str, &str)]) {
    for cases in cases.chunks(5) {
        let mut text = head.to_string();
        let mut calls = String::new();
        for (n, (_, body)) in cases.iter().enumerate() {
            text += &format!(
                "\nfunc login{n}(s *store) *user {{ u := &user{{}}; {body}; return u }}\n"
            );
            calls += &format!("login{n}(s), ");
        }
        text += &format!("\nfunc main() {{ s := &store{{}}; fmt.Println({calls}len(users)) }}\n");
        let program = extract(&[("main.go", &text)]);
        for (n, (want, body)) in cases.iter().enumerate() {
            let name = format!("login{n}");
            let login = program.modules[0]
                .items
                .iter()
                .find_map(|i| match i {
                    Item::Function(f) if f.name == name => Some(f),
                    _ => None,
                })
                .unwrap();
            let stops: Vec<&str> = program
                .unsupported
                .iter()
                .filter(|u| u.line == login.snippet.span.line)
                .map(|u| u.construct.as_str())
                .collect();
            assert_eq!(given_back(login, &stops), *want, "{body}\n{stops:?}");
        }
    }
}

/// Issue #231: what a function gives may be what others have, so a new value
/// put in it as an error, or by the address of a part of it, is kept there
/// as in a field of theirs. And `append(xs[:0], a)` writes into xs.
#[test]
fn a_new_value_put_in_what_a_function_gives_or_a_slice_has_is_kept() {
    const HEAD: &str = "package main

import \"fmt\"

type user struct {
	name string
	n    int
}

func (u *user) Error() string { return u.name }

type session struct {
	id  int
	num *int
	err error
}

type store struct{ users []*user }

var sessions = []*session{{}}

var users []*user

func current() *session { return sessions[0] }

func try() (*session, error) { return sessions[0], nil }

func made() *session { return &session{} }
";
    let cases = [
        ("stop", "h := current(); h.err = u"),
        ("stop", "h, _ := try(); h.err = u"),
        (
            "stop",
            "h := made(); if s.users != nil { h = current() }; h.err = u",
        ),
        ("part", "h := current(); h.num = &u.n"),
        ("fresh", "h := made(); h.err = u; h.num = &u.n"),
        ("fresh", "var h session; h.err = u; h.num = &u.n"),
        ("fresh", "h := current(); h.id = u.n; h.err = nil"),
        (
            "kept",
            "xs := make([]*user, 1); ys := append(xs[:0], u); users = xs; u.n = len(ys)",
        ),
        (
            "kept",
            "xs, us := make([]*user, 1), []*user{u}; ys := append(xs[:0], us...); users = xs; u.n = len(ys)",
        ),
        ("kept", "ys := append(s.users[:0], u); u.n = len(ys)"),
        (
            "fresh",
            "xs := make([]*user, 1); ys := append(xs[:0], u); u.n = len(xs) + len(ys)",
        ),
        (
            "fresh",
            "xs := make([]*user, 0, 9); ys := append(xs, u); users = xs; u.n = len(ys)",
        ),
    ];
    logins_give_back(HEAD, &cases);
}

/// Issue #231: a struct or an array that a function gives by value is a new
/// one, whatever it was copied from. What it has a pointer to, or a slice or
/// a map of, is not.
#[test]
fn a_struct_that_a_function_gives_by_value_is_a_new_one() {
    const HEAD: &str = "package main

import \"fmt\"

type user struct {
	name string
	n    int
}

func (u *user) Error() string { return u.name }

type session struct {
	id  int
	num *int
	err error
}

type holder struct {
	own  session
	last *session
	list []session
	two  [2]session
}

type store struct{ last *session }

var sessions = []*session{{}}

var list = make([]session, 1)

var users []*user

func defaults() session { return session{} }

func current() session { return *sessions[0] }

func try() (session, error) { return *sessions[0], nil }

func pair() [2]session { return [2]session{} }

func all() []session { return list }

func held() holder { return holder{last: sessions[0], list: list} }
";
    logins_give_back(
        HEAD,
        &[
            (
                "fresh",
                "h := defaults(); h.err = u; h.num = &u.n; u.n = h.id",
            ),
            ("fresh", "h := current(); h.err = u"),
            ("fresh", "h, _ := try(); h.err = u"),
            ("fresh", "h := pair(); h[0].err = u"),
            ("fresh", "h := held(); h.own.err = u; h.two[1].num = &u.n"),
            ("fresh", "h := defaults(); g := h; g.err = u; u.n = h.id"),
            ("fresh", "h := defaults(); p := &h; p.err = u"),
            ("fresh", "for _, h := range all() { h.err = u; u.n = h.id }"),
            ("stop", "h := held(); h.last.err = u"),
            ("part", "h := held(); h.last.num = &u.n"),
            ("stop", "h := held(); g := h; g.last.err = u"),
            ("stop", "h := held(); p := h.last; p.err = u"),
            ("stop", "h := held(); h.list[0].err = u"),
            ("stop", "h := all(); h[0].err = u"),
            (
                "stop",
                "h := defaults(); h.err = u; sessions = append(sessions, &h)",
            ),
            ("stop", "h := defaults(); h.err = u; list[0] = h"),
            ("stop", "h := defaults(); h.err = u; *sessions[0] = h"),
            ("stop", "h := defaults(); p := &h; p.err = u; s.last = p"),
            ("part", "h := defaults(); h.num = &u.n; list[0] = h"),
        ],
    );
}

/// Issue #231: what is put in a struct that is the function's own is followed
/// when a part of the struct is taken out, also in a function that gets it.
/// What a method or a function does with its copy is seen by nobody, but what
/// it puts behind a pointer of the copy is.
#[test]
fn a_part_of_a_struct_that_has_a_new_value_is_followed() {
    const HEAD: &str = "package main

import \"fmt\"

type user struct {
	name string
	n    int
}

func (u *user) Error() string { return u.name }

type session struct {
	id  int
	num *int
	err error
}

type holder struct {
	own  session
	last *session
	two  [2]session
}

type store struct{ last *session }

var sessions = []*session{{}}

var list = []session{{}}

var errs []error

var nums []*int

var users []*user

func held() holder { return holder{last: sessions[0]} }

func (h holder) mine(u *user) { h.own.err = u; fmt.Println(h.own.err) }

func own(h holder, u *user) { h.own.err = u; fmt.Println(h.own.err) }

func note(s session) { errs = append(errs, s.err) }

func show(s session) { fmt.Println(s.id, s.err) }
";
    logins_give_back(
        HEAD,
        &[
            ("stop", "h := held(); h.own.err = u; list[0] = h.own"),
            ("stop", "h := held(); h.own.err = u; h.last.err = h.own.err"),
            (
                "stop",
                "h := held(); h.own.err = u; errs = append(errs, h.own.err)",
            ),
            ("stop", "h := held(); h.own.err = u; note(h.own)"),
            (
                "stop",
                "h := held(); h.two[1].err = u; for _, x := range h.two { errs = append(errs, x.err) }",
            ),
            ("part", "h := held(); h.own.num = &u.n; list[0] = h.own"),
            (
                "part",
                "h := held(); h.own.num = &u.n; p := h.own.num; nums = append(nums, p)",
            ),
            (
                "fresh",
                "h := held(); h.mine(u); own(h, u); errs = append(errs, h.own.err)",
            ),
            (
                "fresh",
                "h := held(); h.own.err = u; show(h.own); u.n = h.own.id",
            ),
            (
                "fresh",
                "h := held(); h.own.num = &u.n; list[0].id = *h.own.num",
            ),
        ],
    );

    // The stop is where the function puts it.
    for (line, decl, body) in [
        (
            Some("h.last.err = u"),
            "func (h holder) set(u *user) {\n\th.last.err = u\n}",
            "h := held(); h.set(u)",
        ),
        (
            Some("h.last.err = u"),
            "func set(h holder, u *user) {\n\th.last.err = u\n}",
            "set(held(), u)",
        ),
        (
            Some("list[0] = h.own"),
            "func set(h holder, u *user) {\n\th.own.err = u\n\tlist[0] = h.own\n}",
            "set(held(), u)",
        ),
        (
            None,
            "func build(h holder) *user {\n\tu := &user{}\n\th.own.err = u\n\tfmt.Println(h.own.err)\n\treturn u\n}",
            "u = build(held())",
        ),
    ] {
        let text = format!(
            "{HEAD}\n{decl}\n\nfunc login() *user {{ u := &user{{}}; {body}; return u }}\n\nfunc main() {{ fmt.Println(login(), nums, users, store{{}}) }}\n"
        );
        let found: Vec<(String, String)> = stops_but_untyped(&text)
            .into_iter()
            .map(|u| (u.construct, u.excerpt))
            .collect();
        let want: Vec<(String, String)> = line
            .map(|line| ("pointer that a function returns after giving it to an error or a standard library value".to_string(), line.to_string()))
            .into_iter()
            .collect();
        assert_eq!(found, want, "{decl}\n{body}");
    }
}

/// The signatures that go with it: the pointer itself, also next to an
/// error and for a type that no interface is in, the methods of a type
/// with commands in it as if a package variable held it, a parameter that
/// is kept, and the receiver of a method that keeps it, by itself or
/// through another one.
#[test]
fn a_kept_result_is_shared_by_its_holders() {
    let (s, r) = rendered(&[(
        "main.go",
        r#"package main

import "fmt"

type Command interface{ Run(args []string) error }

type App struct {
	cmds map[string]Command
	runs int
}

func (a *App) Add(name string, c Command) { a.cmds[name] = c }

func (a *App) Len() int { return len(a.cmds) }

func (a *App) defaults() { a.setup("again") }

func (a *App) setup(name string) { a.Add(name, &help{app: a}) }

func (a *App) command() Command { return &help{a} }

func (a *App) Run(name string) error {
	a.runs++
	return a.cmds[name].Run(nil)
}

type help struct{ app *App }

func (h *help) Run(args []string) error {
	fmt.Println(h.app.Len(), h.app.runs)
	return nil
}

func NewApp() *App {
	a := &App{cmds: map[string]Command{}}
	a.Add("help", &help{app: a})
	return a
}

func Open(name string) (*App, error) {
	if name == "" {
		return nil, fmt.Errorf("no name")
	}
	a := &App{cmds: map[string]Command{}}
	a.Add(name, &help{app: a})
	a.defaults()
	return a, nil
}

type note struct{ text string }

func (n *note) Edit(text string) { n.text = text }

func (n *note) Run(args []string) error {
	fmt.Println(n.text)
	return nil
}

func (n *note) attach(a *App) { a.cmds[n.text] = n }

func newNote(a *App, text string) *note {
	n := &note{text: text}
	n.attach(a)
	return n
}

func plain(text string) *note {
	n := &note{}
	n.Edit(text)
	return n
}

func main() {
	a, err := Open("help")
	newNote(a, "x").Edit("y")
	fmt.Println(NewApp().Run("help"), a.Run("x"), err, plain("z").text, a.command() != nil)
}
"#,
    )]);
    for (id, want) in [
        ("main_go::new_app", "pub fn new_app() -> go::Ptr<App>"),
        (
            "main_go::open",
            "pub fn open(mut name: &str) -> Result<go::Ptr<App>, go::Error>",
        ),
        ("main_go::plain", "pub fn plain(mut text: String) -> Note"),
        (
            "main_go::App::run",
            "pub fn run(this: &go::Ptr<App>, mut name: &str) -> Result<(), go::Error>",
        ),
        ("main_go::App::len", "pub fn len(&self) -> i64"),
        (
            "main_go::App::add",
            "pub fn add(&mut self, mut name: &str, mut c: std::rc::Rc<dyn Command>)",
        ),
        (
            "main_go::App::defaults",
            "pub fn defaults(this: &go::Ptr<App>)",
        ),
        (
            "main_go::App::setup",
            "pub fn setup(this: &go::Ptr<App>, mut name: &str)",
        ),
        (
            "main_go::App::command",
            "pub fn command(this: &go::Ptr<App>) -> std::rc::Rc<dyn Command>",
        ),
        (
            "main_go::Note::attach",
            "pub fn attach(this: &go::Ptr<Note>, mut a: &mut App)",
        ),
        (
            "main_go::Note::edit",
            "pub fn edit(&mut self, mut text: String)",
        ),
    ] {
        assert_eq!(signature(&s, id), want);
    }
    has(
        &r.files["src/main_go.rs"],
        &[
            "pub cmds: HashMap<String, std::rc::Rc<dyn Command>>,",
            "// `attach` of `Note` may put the pointer it is called on somewhere, so it takes `this`:",
        ],
    );
}

/// So does a method of a value that is a shared interface's, also when the
/// program calls it through another interface, and one of a value that a
/// package variable is a pointer to.
#[test]
fn a_method_that_keeps_its_receiver_gets_the_pointer() {
    let (s, r) = rendered(&[(
        "main.go",
        r#"package main

import "fmt"

type Command interface{ Run() }

type Plugin interface {
	Register(name string)
	Close()
}

type Shape interface{ Area() int }

var commands = map[string]Command{}

type count struct{ n int }

func (c *count) Run() { c.n++; fmt.Println(c.n) }

func (c *count) Register(name string) { commands[name] = c }

func (c *count) Close() { c.n = 0 }

func (c *count) Area() int { return c.n }

func (c *count) reset(n int) { c.n = n }

type Registry struct {
	cmds map[string]Command
	n    int
}

type list struct{ of *Registry }

func (l *list) Run() { fmt.Println(len(l.of.cmds)) }

func (r *Registry) defaults() { r.cmds["list"] = &list{r} }

func addList(r *Registry) { r.cmds["again"] = &list{of: r} }

var registry = &Registry{cmds: map[string]Command{}}

func main() {
	c := &count{}
	for _, p := range []Plugin{c} {
		p.Register("count")
		p.Close()
	}
	c.reset(5)
	var s Shape = c
	commands["count"].Run()
	registry.defaults()
	addList(registry)
	registry.cmds["list"].Run()
	fmt.Println(s.Area())
}
"#,
    )]);
    for (id, want) in [
        (
            "main_go::Count::register",
            "pub fn register(this: &go::Ptr<Count>, mut name: &str)",
        ),
        ("main_go::Count::close", "pub fn close(&mut self)"),
        (
            "main_go::Count::reset",
            "pub fn reset(&mut self, mut n: i64)",
        ),
        (
            "main_go::Registry::defaults",
            "pub fn defaults(this: &go::Ptr<Registry>)",
        ),
        (
            "main_go::add_list",
            "pub fn add_list(mut r: &go::Ptr<Registry>)",
        ),
    ] {
        assert_eq!(signature(&s, id), want);
    }
    has(
        &r.files["src/main_go.rs"],
        &[
            "impl Plugin for go::Ptr<Count> {",
            "Count::register(self, name)",
            "Count::close(&mut self.borrow_mut())",
            "impl Shape for Count {",
        ],
    );
}

/// `a, b = b, a` gives each of two names the other one: neither is a new
/// value, and the search for one that is ends.
#[test]
fn functions_that_swap_what_they_return_are_read() {
    let program = extract(&[(
        "main.go",
        r#"package main

import "fmt"

type node struct {
	v    int
	next *node
}

func smaller(a, b *node) *node {
	if b.v < a.v {
		a, b = b, a
	}
	a.next = b
	return a
}

func merge(a, b *node) *node {
	if a == nil {
		return b
	}
	if b != nil && b.v < a.v {
		a, b = b, a
	}
	a.next = merge(a.next, b)
	return a
}

func fresh() *node {
	n := &node{}
	m := n
	return m
}

func main() { fmt.Println(smaller(fresh(), merge(fresh(), fresh())).v) }
"#,
    )]);
    let of = |name: &str| {
        let items = program.modules.iter().flat_map(|m| &m.items);
        items
            .filter_map(|i| match i {
                Item::Function(f) if f.name == name => Some((f.returns_fresh, f.returns_kept)),
                _ => None,
            })
            .next()
            .unwrap()
    };
    assert_eq!(of("smaller"), (false, false));
    assert_eq!(of("merge"), (false, false));
    assert_eq!(of("fresh"), (true, false));
}
