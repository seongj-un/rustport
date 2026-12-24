//! Package variables that hold interface values (issue #104): `var
//! registry = map[string]Handler{"a": aHandler{}, "b": &bHandler{n: 1}}`.
//! The originals are recorded with Go 1.27.5; the answers, written by hand
//! on the skeleton the rules make and read by the check that reads the
//! model's, are compared case by case.
//!
//! Needs Go (CI has it).

mod common;

use common::go::GoSample;

/// The interface and the registry are in one package, with a command that
/// lists the registry it is in and one that is there by value; the program
/// adds commands with values and pointers, two of them under more than one
/// variable, and one whose value receiver writes the map its copies share.
const COMMANDS: &str = r#"package cmds

import (
	"fmt"
	"sort"
)

type Command interface {
	Name() string
	Help() string
	Run(args []string) error
}

type version struct{ text string }

func (v version) Name() string { return "version" }
func (v version) Help() string { return "prints " + v.text }
func (v version) Run(args []string) error {
	fmt.Println(v.text)
	return nil
}

var registry = map[string]Command{
	"version": version{text: "v1.2"},
	"help":    &help{width: 8},
}

// Register adds c, once.
func Register(c Command) error {
	name := c.Name()
	if _, dup := registry[name]; dup {
		return fmt.Errorf("command %q registered twice", name)
	}
	registry[name] = c
	return nil
}

func Find(name string) (Command, error) {
	c, ok := registry[name]
	if !ok {
		return nil, fmt.Errorf("unknown command %q", name)
	}
	return c, nil
}

type help struct{ width int }

func (h *help) Name() string { return "help" }
func (h *help) Help() string { return fmt.Sprintf("lists %d commands", len(registry)) }
func (h *help) Run(args []string) error {
	var names []string
	for name := range registry {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		fmt.Printf("%-*s %s\n", h.width, name, registry[name].Help())
	}
	return nil
}
"#;

const REGISTRY_MAIN: &str = r#"package main

import (
	"errors"
	"fmt"
	"os"

	"registry/internal/cmds"
)

func step(label string, by int) int {
	fmt.Println("init", label, by)
	return by
}

type counter struct {
	name string
	step int
	n    int
}

func (c *counter) Name() string { return c.name }
func (c *counter) Help() string { return fmt.Sprintf("at %d", c.n) }
func (c *counter) add(n int)    { c.n += n }
func (c *counter) Run(args []string) error {
	c.add(c.step)
	if c.n < 0 {
		return errors.New(c.name + " below zero")
	}
	return nil
}

type tags struct{ seen map[string]int }

func (t tags) Name() string { return "tag" }
func (t tags) Help() string { return fmt.Sprintf("%d tags", len(t.seen)) }
func (t tags) Run(args []string) error {
	for _, a := range args {
		t.seen[a]++
	}
	return nil
}

var total = &counter{name: "total", step: step("total", 10)}

var builtin = map[string]cmds.Command{
	"up":   &counter{name: "up", step: step("up", 1)},
	"down": &counter{name: "down", step: step("down", -1)},
	"tag":  tags{seen: map[string]int{"built": 1}},
}

var order = []cmds.Command{builtin["up"], total, builtin["down"], total, builtin["tag"]}

var fallback cmds.Command = builtin["up"]

func init() {
	for _, c := range order {
		if err := cmds.Register(c); err != nil {
			fmt.Println("init:", err)
		}
	}
}

func pick(name string) cmds.Command {
	c, err := cmds.Find(name)
	if err != nil {
		return fallback
	}
	return c
}

func main() {
	args := os.Args[1:]
	for _, a := range args {
		c, err := cmds.Find(a)
		if err != nil {
			fmt.Fprintln(os.Stderr, "error:", err)
			os.Exit(2)
		}
		if err := c.Run(args); err != nil {
			fmt.Fprintln(os.Stderr, "error:", err)
			os.Exit(1)
		}
	}
	for _, c := range order {
		fmt.Println(c.Name(), "is", c.Help())
	}
	fmt.Println(total.n, pick("none").Name(), pick("version").Help())
}
"#;

const REGISTRY_CASES: [(&str, &[&str]); 8] = [
    ("none", &[]),
    ("shared-pointer", &["up", "up", "total"]),
    ("lists-itself", &["up", "help"]),
    ("help-twice", &["help", "tag", "help"]),
    ("value-with-map", &["tag", "tag"]),
    ("by-value", &["version"]),
    ("unknown", &["up", "nope"]),
    ("fails", &["down"]),
];

const COMMANDS_RS: &str = r#"
use std::rc::Rc;

impl Version {
    pub fn name(&self) -> String {
        "version".to_string()
    }

    pub fn help(&self) -> String {
        format!("prints {}", self.text)
    }

    pub fn run(&self, args: &[String]) -> Result<(), go::Error> {
        go::println!(self.text);
        Ok(())
    }
}

pub fn registry() -> HashMap<String, Rc<dyn Command>> {
    let mut all: HashMap<String, Rc<dyn Command>> = HashMap::new();
    all.insert("version".to_string(), Rc::new(Version { text: "v1.2".to_string() }));
    all.insert("help".to_string(), Rc::new(go::Ptr::new(Help { width: 8 })));
    all
}

pub fn register(c: Rc<dyn Command>) -> Result<(), go::Error> {
    let name = c.name();
    if REGISTRY_STATE.with_borrow(|v| v.contains_key(&name)) {
        return Err(go::errorf!("command %q registered twice", name));
    }
    REGISTRY_STATE.with_borrow_mut(|v| v.insert(name, c));
    Ok(())
}

pub fn find(name: &str) -> Result<Rc<dyn Command>, go::Error> {
    match REGISTRY_STATE.with_borrow(|v| v.get(name).cloned()) {
        Some(c) => Ok(c),
        None => Err(go::errorf!("unknown command %q", name)),
    }
}

impl Help {
    pub fn name(&self) -> String {
        "help".to_string()
    }

    pub fn help(&self) -> String {
        go::sprintf!("lists %d commands", REGISTRY_STATE.with_borrow(|v| v.len() as i64))
    }

    pub fn run(&self, args: &[String]) -> Result<(), go::Error> {
        let mut names: Vec<String> = REGISTRY_STATE.with_borrow(|v| v.keys().cloned().collect());
        names.sort();
        for name in &names {
            let c = REGISTRY_STATE.with_borrow(|v| v[name].clone());
            go::printf!("%-*s %s\n", self.width, name, c.help());
        }
        Ok(())
    }
}
"#;

const REGISTRY_MAIN_RS: &str = r#"
use std::rc::Rc;
use crate::cmds::Command;

pub fn step(label: &str, by: i64) -> i64 {
    go::println!("init", label, by);
    by
}

impl Counter {
    pub fn name(&self) -> String {
        self.name.clone()
    }

    pub fn help(&self) -> String {
        go::sprintf!("at %d", self.n)
    }

    pub fn add(&mut self, n: i64) {
        self.n += n;
    }

    pub fn run(&mut self, args: &[String]) -> Result<(), go::Error> {
        self.add(self.step);
        if self.n < 0 {
            return Err(go::errors::new(&format!("{} below zero", self.name)));
        }
        Ok(())
    }
}

impl Tags {
    pub fn name(&self) -> String {
        "tag".to_string()
    }

    pub fn help(&self) -> String {
        go::sprintf!("%d tags", self.seen.len() as i64)
    }

    pub fn run(&mut self, args: &[String]) -> Result<(), go::Error> {
        for a in args {
            *self.seen.entry(a.clone()).or_default() += 1;
        }
        Ok(())
    }
}

pub fn init_value_of_total() -> go::Ptr<Counter> {
    go::Ptr::new(Counter { name: "total".to_string(), step: step("total", 10), n: 0 })
}

pub fn init_value_of_builtin() -> HashMap<String, Rc<dyn Command>> {
    let mut all: HashMap<String, Rc<dyn Command>> = HashMap::new();
    let up = Counter { name: "up".to_string(), step: step("up", 1), n: 0 };
    all.insert("up".to_string(), Rc::new(go::Ptr::new(up)));
    let down = Counter { name: "down".to_string(), step: step("down", -1), n: 0 };
    all.insert("down".to_string(), Rc::new(go::Ptr::new(down)));
    let seen = HashMap::from([("built".to_string(), 1)]);
    all.insert("tag".to_string(), Rc::new(go::Ptr::new(Tags { seen })));
    all
}

pub fn init_value_of_order() -> Vec<Rc<dyn Command>> {
    let built = builtin();
    vec![
        built["up"].clone(),
        Rc::new(total()),
        built["down"].clone(),
        Rc::new(total()),
        built["tag"].clone(),
    ]
}

pub fn init_value_of_fallback() -> Rc<dyn Command> {
    builtin()["up"].clone()
}

pub fn init() {
    for c in order().iter() {
        if let Err(err) = crate::cmds::register(c.clone()) {
            go::println!("init:", err);
        }
    }
}

pub fn pick(name: &str) -> Rc<dyn Command> {
    match crate::cmds::find(name) {
        Ok(c) => c,
        Err(_) => fallback(),
    }
}

pub fn main() {
    let args: Vec<String> = go::os::args().into_iter().skip(1).collect();
    for a in &args {
        let c = match crate::cmds::find(a) {
            Ok(c) => c,
            Err(err) => {
                go::fprintln!(&mut go::os::stderr(), "error:", err);
                go::os::exit(2);
            }
        };
        if let Err(err) = c.run(&args) {
            go::fprintln!(&mut go::os::stderr(), "error:", err);
            go::os::exit(1);
        }
    }
    for c in order().iter() {
        go::println!(c.name(), "is", c.help());
    }
    go::println!(total().borrow().n, pick("none").name(), pick("version").help());
}
"#;

#[test]
fn a_registry_of_values_and_pointers_matches_go() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = GoSample::record(
        tmp.path(),
        "registry",
        &[
            ("main.go", REGISTRY_MAIN),
            ("internal/cmds/cmds.go", COMMANDS),
        ],
        &REGISTRY_CASES,
    );
    // What Go 1.27.5 did: initial values run in source order before
    // `init`, a pointer is one value wherever it is held, and the help
    // command reads the registry it is in.
    let init = "init total 10\ninit up 1\ninit down -1\ninit: command \"total\" registered twice\n";
    assert_eq!(
        sample.expected("shared-pointer", "stdout"),
        format!(
            "{init}up is at 2\ntotal is at 10\ndown is at 0\ntotal is at 10\ntag is 1 tags\n10 up prints v1.2\n"
        )
    );
    assert_eq!(
        sample.expected("lists-itself", "stdout"),
        format!(
            "{init}down     at 0\nhelp     lists 6 commands\ntag      1 tags\ntotal    at 0\nup       at 1\nversion  prints v1.2\nup is at 1\ntotal is at 0\ndown is at 0\ntotal is at 0\ntag is 1 tags\n0 up prints v1.2\n"
        )
    );
    assert_eq!(
        sample.expected("unknown", "stderr"),
        "error: unknown command \"nope\"\n"
    );
    assert_eq!(sample.expected("unknown", "exit_code"), "2\n");
    assert_eq!(
        sample.expected("fails", "stderr"),
        "error: down below zero\n"
    );
    assert_eq!(sample.expected("fails", "exit_code"), "1\n");

    sample.check_skeleton();
    sample.compare(&[("cmds", COMMANDS_RS), ("main_go", REGISTRY_MAIN_RS)]);
}

/// An interface the rules cannot write: its method takes a type of the
/// model's (`*Row`, a list node). The model writes the interface as an
/// enum, and the cells hold it under that name.
const FORMATS_MAIN: &str = r#"package main

import (
	"fmt"
	"os"
)

type Row struct {
	Name string
	Next *Row
}

type Formatter interface {
	Format(r *Row) string
}

type text struct{ mark string }

func (t text) Format(r *Row) string {
	out := ""
	for ; r != nil; r = r.Next {
		out += t.mark + r.Name
	}
	return out
}

type numbered struct{ next int }

func (n *numbered) Format(r *Row) string {
	out := ""
	for ; r != nil; r = r.Next {
		n.next++
		out += fmt.Sprintf("%d:%s ", n.next, r.Name)
	}
	return out
}

type entry struct {
	f    Formatter
	desc string
}

var formats = map[string]Formatter{"text": text{mark: "-"}, "num": &numbered{next: 10}}

var table = []entry{{formats["num"], "numbered"}, {text{mark: "*"}, "plain"}}

var extra = map[string]Formatter{}

func init() {
	extra["again"] = formats["num"]
}

func main() {
	var rows *Row
	for _, a := range os.Args[2:] {
		rows = &Row{Name: a, Next: rows}
	}
	f, ok := formats[os.Args[1]]
	if !ok {
		f, ok = extra[os.Args[1]]
	}
	if !ok {
		fmt.Fprintf(os.Stderr, "no format %q\n", os.Args[1])
		os.Exit(2)
	}
	fmt.Println(f.Format(rows))
	for _, e := range table {
		fmt.Println(e.desc, e.f.Format(rows))
	}
}
"#;

const FORMATS_MAIN_RS: &str = r#"
pub struct Row {
    pub name: String,
    pub next: Option<Box<Row>>,
}

#[derive(Clone)]
pub enum Formatter {
    Text(Text),
    Numbered(go::Ptr<Numbered>),
}

impl Formatter {
    pub fn format(&self, r: Option<&Row>) -> String {
        match self {
            Formatter::Text(t) => t.format(r),
            Formatter::Numbered(n) => n.borrow_mut().format(r),
        }
    }
}

#[derive(Clone)]
pub struct Entry {
    pub f: Formatter,
    pub desc: String,
}

impl Text {
    pub fn format(&self, mut r: Option<&Row>) -> String {
        let mut out = String::new();
        while let Some(row) = r {
            out.push_str(&self.mark);
            out.push_str(&row.name);
            r = row.next.as_deref();
        }
        out
    }
}

impl Numbered {
    pub fn format(&mut self, mut r: Option<&Row>) -> String {
        let mut out = String::new();
        while let Some(row) = r {
            self.next += 1;
            out.push_str(&go::sprintf!("%d:%s ", self.next, row.name));
            r = row.next.as_deref();
        }
        out
    }
}

pub fn init_value_of_formats() -> HashMap<String, Formatter> {
    HashMap::from([
        ("text".to_string(), Formatter::Text(Text { mark: "-".to_string() })),
        ("num".to_string(), Formatter::Numbered(go::Ptr::new(Numbered { next: 10 }))),
    ])
}

pub fn init_value_of_table() -> Vec<Entry> {
    vec![
        Entry { f: formats()["num"].clone(), desc: "numbered".to_string() },
        Entry { f: Formatter::Text(Text { mark: "*".to_string() }), desc: "plain".to_string() },
    ]
}

pub fn extra() -> HashMap<String, Formatter> {
    HashMap::new()
}

pub fn init() {
    let num = formats()["num"].clone();
    EXTRA_STATE.with_borrow_mut(|v| v.insert("again".to_string(), num));
}

pub fn main() {
    let args = go::os::args();
    let mut rows: Option<Box<Row>> = None;
    for a in &args[2..] {
        rows = Some(Box::new(Row { name: a.clone(), next: rows }));
    }
    let found = formats()
        .get(&args[1])
        .cloned()
        .or_else(|| EXTRA_STATE.with_borrow(|v| v.get(&args[1]).cloned()));
    let Some(f) = found else {
        go::fprintf!(&mut go::os::stderr(), "no format %q\n", args[1]);
        go::os::exit(2);
    };
    go::println!(f.format(rows.as_deref()));
    for e in table().iter() {
        go::println!(e.desc, e.f.format(rows.as_deref()));
    }
}
"#;

#[test]
fn an_interface_the_model_writes_matches_go() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = GoSample::record(
        tmp.path(),
        "formats",
        &[("main.go", FORMATS_MAIN)],
        &[
            ("text", &["text", "a", "b"]),
            ("num", &["num", "a", "b"]),
            ("again", &["again", "x"]),
            ("empty", &["num"]),
            ("unknown", &["xml", "a"]),
        ],
    );
    // One `numbered` in the map, the table and `extra`.
    assert_eq!(
        sample.expected("num", "stdout"),
        "11:b 12:a \nnumbered 13:b 14:a \nplain *b*a\n"
    );
    assert_eq!(sample.expected("unknown", "stderr"), "no format \"xml\"\n");
    sample.check_skeleton();
    sample.compare(&[("main_go", FORMATS_MAIN_RS)]);
}

/// Commands that have their own methods called while they run: one changes
/// its field first (`help -l`), one only reads itself and resets every
/// command, one walks the registry over a local that holds its own words.
/// The registry is a struct of its own, which counts its calls while the
/// commands read it.
/// Both `init` functions of the file fill the registry, a method of a held
/// interface changes what its pointer parameter points at, and a variable
/// is named like a Rust keyword.
const WALKS_MAIN: &str = r#"package main

import (
	"fmt"
	"os"
	"sort"
)

type Command interface {
	Help() string
	Run(args []string)
	Reset()
}

type router struct {
	table map[string]Command
	calls int
}

func (r *router) Names() []string {
	names := []string{}
	for name := range r.table {
		names = append(names, name)
	}
	sort.Strings(names)
	return names
}

func (r *router) Dispatch(name string, args []string) {
	r.calls++
	r.table[name].Run(args)
}

var front = &router{table: map[string]Command{}}

type help struct {
	long  bool
	calls int
}

func (h *help) Help() string { return fmt.Sprintf("lists the commands, call %d", h.calls) }
func (h *help) Reset()       { h.calls = 0 }
func (h *help) Run(args []string) {
	h.long = len(args) > 0 && args[0] == "-l"
	h.calls++
	for _, name := range front.Names() {
		h.line(name)
	}
}

func (h *help) line(name string) {
	if h.long {
		fmt.Println(name, "-", front.table[name].Help())
	} else {
		fmt.Println(name)
	}
}

type reset struct{ n int }

func (r *reset) Help() string { return fmt.Sprint("resets all, holds ", r.n) }
func (r *reset) Reset()       { r.n = 0 }
func (r *reset) Run(args []string) {
	fmt.Println("before", r.n)
	for _, name := range front.Names() {
		front.table[name].Reset()
	}
	fmt.Println("after", r.n)
}

type list struct{ words []string }

func (l *list) Help() string { return "explains " + fmt.Sprint(len(l.words)) }
func (l *list) Reset()       {}
func (l *list) Run(args []string) {
	words := l.words
	for _, word := range words {
		if c, ok := front.table[word]; ok {
			fmt.Println(front.calls, word, "-", c.Help())
		}
	}
}

func init() { front.table["help"] = &help{} }

func init() {
	front.table["reset"] = &reset{n: 7}
	front.table["list"] = &list{words: []string{"list", "none", "help"}}
}

type stack struct{ data []int }

type op interface{ Apply(s *stack) }

type push struct{ n int }

func (p push) Apply(s *stack) { s.data = append(s.data, p.n) }

type add struct{ times int }

func (a *add) Apply(s *stack) {
	a.times++
	n := len(s.data)
	s.data = append(s.data[:n-2], s.data[n-2]+s.data[n-1])
}

var as = []op{push{2}, push{3}, &add{}}

func calc(ops []op, s *stack) {
	for _, o := range ops {
		o.Apply(s)
	}
}

func main() {
	args := os.Args[1:]
	if args[0] == "calc" {
		s := &stack{}
		calc(as, s)
		calc(as, s)
		fmt.Println(s.data)
		return
	}
	for i := 0; i < 2; i++ {
		front.Dispatch(args[0], args[1:])
	}
}
"#;

const WALKS_MAIN_RS: &str = r#"
use std::rc::Rc;

pub fn init_value_of_front() -> go::Ptr<Router> {
    go::Ptr::new(Router { table: HashMap::new(), calls: 0 })
}

fn command(name: &str) -> Option<Rc<dyn Command>> {
    front().borrow().table.get(name).cloned()
}

impl Router {
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.table.keys().cloned().collect();
        names.sort();
        names
    }

    pub fn dispatch(this: &go::Ptr<Router>, name: &str, args: &[String]) {
        this.borrow_mut().calls += 1;
        let c = this.borrow().table[name].clone();
        c.run(args);
    }
}

impl Help {
    pub fn help(&self) -> String {
        go::sprintf!("lists the commands, call %d", self.calls)
    }

    pub fn reset(&mut self) {
        self.calls = 0;
    }

    pub fn run(this: &go::Ptr<Help>, args: &[String]) {
        this.borrow_mut().long = args.first().is_some_and(|a| a == "-l");
        this.borrow_mut().calls += 1;
        let names = front().borrow().names();
        for name in &names {
            Help::line(this, name);
        }
    }

    pub fn line(this: &go::Ptr<Help>, name: &str) {
        let long = this.borrow().long;
        if long {
            go::println!(name, "-", command(name).unwrap().help());
        } else {
            go::println!(name);
        }
    }
}

impl Reset {
    pub fn help(&self) -> String {
        go::sprintf!("resets all, holds %d", self.n)
    }

    pub fn reset(&mut self) {
        self.n = 0;
    }

    pub fn run(this: &go::Ptr<Reset>, args: &[String]) {
        go::println!("before", this.borrow().n);
        let names = front().borrow().names();
        for name in &names {
            command(name).unwrap().reset();
        }
        go::println!("after", this.borrow().n);
    }
}

impl List {
    pub fn help(&self) -> String {
        format!("explains {}", self.words.len())
    }

    pub fn reset(&self) {}

    pub fn run(&self, args: &[String]) {
        for word in &self.words {
            if let Some(c) = command(word) {
                go::println!(front().borrow().calls, word, "-", c.help());
            }
        }
    }
}

pub fn init() {
    let help = go::Ptr::new(Help { long: false, calls: 0 });
    front().borrow_mut().table.insert("help".to_string(), Rc::new(help));
}

pub fn init2() {
    let words = ["list", "none", "help"].map(str::to_string).to_vec();
    let front = front();
    let mut front = front.borrow_mut();
    front.table.insert("reset".to_string(), Rc::new(go::Ptr::new(Reset { n: 7 })));
    front.table.insert("list".to_string(), Rc::new(go::Ptr::new(List { words })));
}

impl Push {
    pub fn apply(&self, s: &mut Stack) {
        s.data.push(self.n);
    }
}

impl Add {
    pub fn apply(&mut self, s: &mut Stack) {
        self.times += 1;
        let last = s.data.pop().unwrap();
        *s.data.last_mut().unwrap() += last;
    }
}

pub fn init_value_of_as() -> Vec<Rc<dyn Op>> {
    vec![
        Rc::new(Push { n: 2 }),
        Rc::new(Push { n: 3 }),
        Rc::new(go::Ptr::new(Add { times: 0 })),
    ]
}

pub fn calc(ops: &[Rc<dyn Op>], s: &mut Stack) {
    for o in ops {
        o.apply(s);
    }
}

pub fn main() {
    let args: Vec<String> = go::os::args().into_iter().skip(1).collect();
    if args[0] == "calc" {
        let mut s = Stack { data: Vec::new() };
        calc(&r#as(), &mut s);
        calc(&r#as(), &mut s);
        go::println!(s.data);
        return;
    }
    for _ in 0..2 {
        Router::dispatch(&front(), &args[0], &args[1..]);
    }
}
"#;

#[test]
fn commands_that_call_themselves_again_match_go() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = GoSample::record(
        tmp.path(),
        "walks",
        &[("main.go", WALKS_MAIN)],
        &[
            ("help", &["help"]),
            ("help-long", &["help", "-l"]),
            ("reset", &["reset"]),
            ("list", &["list"]),
            ("calc", &["calc"]),
        ],
    );
    let long = |call: i32| {
        format!(
            "help - lists the commands, call {call}\nlist - explains 3\nreset - resets all, holds 7\n"
        )
    };
    assert_eq!(
        sample.expected("help-long", "stdout"),
        format!("{}{}", long(1), long(2))
    );
    assert_eq!(
        sample.expected("reset", "stdout"),
        "before 7\nafter 0\nbefore 0\nafter 0\n"
    );
    let list =
        |call: i32| format!("{call} list - explains 3\n{call} help - lists the commands, call 0\n");
    assert_eq!(
        sample.expected("list", "stdout"),
        format!("{}{}", list(1), list(2))
    );
    assert_eq!(sample.expected("calc", "stdout"), "[5 5]\n");
    sample.check_skeleton();
    sample.compare(&[("main_go", WALKS_MAIN_RS)]);
}

/// No package variable holds an interface value: value receivers that read
/// through a local, a loop or an interface field borrow their value, which
/// a function that only has `&Board` can call twice.
const READS_MAIN: &str = r#"package main

import "fmt"

type Board struct {
	cells [][]int
	name  string
}

func (b Board) Sum() int {
	s := 0
	for _, row := range b.cells {
		for _, v := range row {
			s += v
		}
	}
	return s
}

func (b Board) Width() int {
	first := b.cells[0]
	return len(first)
}

func report(b Board) { fmt.Println(b.name, b.Sum(), b.Width()) }

type Expr interface{ Eval(env map[string]int) int }

type Num int

func (n Num) Eval(env map[string]int) int { return int(n) }

type Var string

func (v Var) Eval(env map[string]int) int { return env[string(v)] }

type Add struct{ X, Y Expr }

func (a Add) Eval(env map[string]int) int { return a.X.Eval(env) + a.Y.Eval(env) }

func sum(es []Expr, env map[string]int) int {
	t := 0
	for _, e := range es {
		t += e.Eval(env)
	}
	return t
}

func main() {
	b := Board{cells: [][]int{{1, 2}, {3, 4}}, name: "x"}
	report(b)
	report(b)
	env := map[string]int{"x": 3}
	fmt.Println(sum([]Expr{Num(1), Add{Var("x"), Num(2)}, Var("y")}, env))
}
"#;

const READS_MAIN_RS: &str = r#"
impl Board {
    pub fn sum(&self) -> i64 {
        self.cells.iter().flatten().sum()
    }

    pub fn width(&self) -> i64 {
        self.cells[0].len() as i64
    }
}

pub fn report(b: &Board) {
    go::println!(b.name, b.sum(), b.width());
}

impl Expr for Num {
    fn eval(&self, env: &HashMap<String, i64>) -> i64 {
        self.0
    }
}

impl Expr for Var {
    fn eval(&self, env: &HashMap<String, i64>) -> i64 {
        env.get(&self.0).copied().unwrap_or_default()
    }
}

impl Expr for Add {
    fn eval(&self, env: &HashMap<String, i64>) -> i64 {
        self.x.eval(env) + self.y.eval(env)
    }
}

pub fn sum(es: &[Box<dyn Expr>], env: &HashMap<String, i64>) -> i64 {
    es.iter().map(|e| e.eval(env)).sum()
}

pub fn main() {
    let b = Board { cells: vec![vec![1, 2], vec![3, 4]], name: "x".to_string() };
    report(&b);
    report(&b);
    let env = HashMap::from([("x".to_string(), 3)]);
    let add = Add { x: Box::new(Var("x".to_string())), y: Box::new(Num(2)) };
    let es: Vec<Box<dyn Expr>> = vec![Box::new(Num(1)), Box::new(add), Box::new(Var("y".to_string()))];
    go::println!(sum(&es, &env));
}
"#;

#[test]
fn values_that_only_read_themselves_match_go() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = GoSample::record(
        tmp.path(),
        "reads",
        &[("main.go", READS_MAIN)],
        &[("reads", &[])],
    );
    assert_eq!(sample.expected("reads", "stdout"), "x 10 2\nx 10 2\n6\n");
    sample.check_skeleton();
    sample.compare(&[("main_go", READS_MAIN_RS)]);
}

/// Issue #245: the constructor gives the app to a command it holds, then
/// gives it back, and so does a method it calls: all are one app, which
/// lists every command and counts the runs.
const APP_MAIN: &str = r#"package main

import (
	"fmt"
	"os"
	"sort"
	"strings"
)

type Command interface {
	Run(args []string) error
}

type echo struct{ calls int }

func (e *echo) Run(args []string) error {
	e.calls++
	fmt.Println(e.calls, strings.Join(args, " "))
	return nil
}

type help struct{ app *App }

func (h *help) Run(args []string) error {
	fmt.Println(h.app.Names(), h.app.runs)
	return nil
}

type App struct {
	cmds map[string]Command
	runs int
}

func (a *App) Add(name string, c Command) { a.cmds[name] = c }

func (a *App) registerDefaults() {
	a.Add("about", &help{app: a})
}

func (a *App) Names() []string {
	names := []string{}
	for name := range a.cmds {
		names = append(names, name)
	}
	sort.Strings(names)
	return names
}

func (a *App) Run(name string, args []string) error {
	a.runs++
	c, ok := a.cmds[name]
	if !ok {
		return fmt.Errorf("no command %q", name)
	}
	return c.Run(args)
}

func NewApp() *App {
	a := &App{cmds: map[string]Command{}}
	a.Add("help", &help{app: a})
	a.registerDefaults()
	return a
}

func main() {
	app := NewApp()
	app.Add("echo", &echo{})
	for _, line := range os.Args[1:] {
		words := strings.Fields(line)
		if err := app.Run(words[0], words[1:]); err != nil {
			fmt.Println("error:", err)
		}
	}
}
"#;

const APP_MAIN_RS: &str = r#"
use std::rc::Rc;

impl Echo {
    pub fn run(&mut self, args: &[String]) -> Result<(), go::Error> {
        self.calls += 1;
        go::println!(self.calls, args.join(" "));
        Ok(())
    }
}

pub struct Help {
    app: go::Ptr<App>,
}

pub fn help_run(h: &Help, _args: &[String]) -> Result<(), go::Error> {
    let names = h.app.borrow().names();
    go::println!(names, h.app.borrow().runs);
    Ok(())
}

impl Command for Help {
    fn run(&self, args: &[String]) -> Result<(), go::Error> {
        help_run(self, args)
    }
}

impl App {
    pub fn add(&mut self, name: &str, c: Rc<dyn Command>) {
        self.cmds.insert(name.to_string(), c);
    }

    pub fn register_defaults(this: &go::Ptr<App>) {
        let about = Rc::new(Help { app: this.clone() });
        this.borrow_mut().add("about", about);
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.cmds.keys().cloned().collect();
        names.sort();
        names
    }

    pub fn run(this: &go::Ptr<App>, name: &str, args: &[String]) -> Result<(), go::Error> {
        this.borrow_mut().runs += 1;
        let c = this.borrow().cmds.get(name).cloned();
        let Some(c) = c else {
            return Err(go::errorf!("no command %q", name));
        };
        c.run(args)
    }
}

pub fn new_app() -> go::Ptr<App> {
    let a = go::Ptr::new(App { cmds: HashMap::new(), runs: 0 });
    let help = Rc::new(Help { app: a.clone() });
    a.borrow_mut().add("help", help);
    App::register_defaults(&a);
    a
}

pub fn main() {
    let app = new_app();
    app.borrow_mut().add("echo", Rc::new(go::Ptr::new(Echo { calls: 0 })));
    for line in go::os::args().into_iter().skip(1) {
        let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        if let Err(err) = App::run(&app, &words[0], &words[1..]) {
            go::println!("error:", err);
        }
    }
}
"#;

#[test]
fn a_constructor_that_registers_itself_matches_go() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = GoSample::record(
        tmp.path(),
        "app",
        &[("main.go", APP_MAIN)],
        &[
            ("help", &["help"]),
            ("many", &["echo a b", "about", "echo c", "help"]),
            ("unknown", &["nope", "help"]),
        ],
    );
    assert_eq!(sample.expected("help", "stdout"), "[about echo help] 1\n");
    assert_eq!(
        sample.expected("many", "stdout"),
        "1 a b\n[about echo help] 2\n2 c\n[about echo help] 4\n"
    );
    assert_eq!(
        sample.expected("unknown", "stdout"),
        "error: no command \"nope\"\n[about echo help] 2\n"
    );
    sample.check_skeleton();
    sample.compare(&[("main_go", APP_MAIN_RS)]);
}
