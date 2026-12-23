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
