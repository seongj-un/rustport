//! Go's `flag`: the program's flag set (`flag.String`, `flag.Parse`,
//! `flag.Usage`, ...) with Go's messages, usage text and exit codes, and
//! `FlagSet` for a set of its own.
//!
//! - A flag's value is a `go::Ptr`: `let n = go::flag::int("n", 10,
//!   "rows");`, then `n.get()` after `go::flag::parse()`.
//! - `flag.Usage = func() {...}` is `go::flag::set_usage(|| {...})`.
//! - `go::flag::parse()` reads `os.Args[1:]`. On an error it writes the
//!   message and the usage to the output and exits with 2; `-h` and
//!   `-help` write the usage and exit with 0.
//! - The output is stderr unless `SetOutput` changed it:
//!   `flag.CommandLine.SetOutput(os.Stdout)` is
//!   `go::flag::command_line().set_output(go::os::stdout())`, and
//!   `fmt.Fprintf(flag.CommandLine.Output(), ..)` is
//!   `go::fprintf!(&mut go::flag::command_line().output(), ..)`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::Ptr;
use super::errors::{self, Error};
use super::io::Writer;
use super::os;
use super::strconv;

/// `flag.ErrHelp`.
pub fn err_help() -> Error {
    errors::sentinel("flag.ErrHelp", "flag: help requested")
}

fn err_parse() -> Error {
    errors::sentinel("flag.errParse", "parse error")
}

fn err_range() -> Error {
    errors::sentinel("flag.errRange", "value out of range")
}

/// Go's `numError`: a strconv error as `parse error` or `value out of
/// range`.
fn num_error(err: Error) -> Error {
    match err.downcast_ref::<strconv::NumError>() {
        Some(n) if n.err.ptr_eq(&strconv::err_syntax()) => err_parse(),
        Some(n) if n.err.ptr_eq(&strconv::err_range()) => err_range(),
        _ => err,
    }
}

#[derive(Clone)]
enum Value {
    Str(Ptr<String>),
    Int(Ptr<i64>),
    Bool(Ptr<bool>),
    Float(Ptr<f64>),
}

impl Value {
    fn set(&self, s: &str) -> Result<(), Error> {
        match self {
            Value::Str(p) => {
                p.set(s.to_string());
                Ok(())
            }
            // On an error Go still stores what strconv returned with it:
            // 0, or the limit the value ran past.
            Value::Int(p) => match strconv::parse_int(s, 0, 64) {
                Ok(v) => {
                    p.set(v);
                    Ok(())
                }
                Err(e) => {
                    let range = matches!(e.downcast_ref::<strconv::NumError>(),
                        Some(n) if n.err.ptr_eq(&strconv::err_range()));
                    p.set(match (range, s.starts_with('-')) {
                        (true, true) => i64::MIN,
                        (true, false) => i64::MAX,
                        _ => 0,
                    });
                    Err(num_error(e))
                }
            },
            Value::Bool(p) => match strconv::parse_bool(s) {
                Ok(v) => {
                    p.set(v);
                    Ok(())
                }
                Err(_) => {
                    p.set(false);
                    Err(err_parse())
                }
            },
            Value::Float(p) => match strconv::parse_float(s, 64) {
                Ok(v) => {
                    p.set(v);
                    Ok(())
                }
                Err(e) => {
                    let range = matches!(e.downcast_ref::<strconv::NumError>(),
                        Some(n) if n.err.ptr_eq(&strconv::err_range()));
                    p.set(match (range, s.starts_with('-')) {
                        (true, true) => f64::NEG_INFINITY,
                        (true, false) => f64::INFINITY,
                        _ => 0.0,
                    });
                    Err(num_error(e))
                }
            },
        }
    }

    /// The value as its `String()` method writes it.
    fn string(&self) -> String {
        match self {
            Value::Str(p) => p.get(),
            Value::Int(p) => strconv::itoa(p.get()),
            Value::Bool(p) => strconv::format_bool(p.get()),
            Value::Float(p) => strconv::format_float(p.get(), b'g', -1, 64),
        }
    }

    /// What the zero value's `String()` writes.
    fn zero(&self) -> &'static str {
        match self {
            Value::Str(_) => "",
            Value::Int(_) | Value::Float(_) => "0",
            Value::Bool(_) => "false",
        }
    }

    /// The name `PrintDefaults` shows for the value.
    fn type_name(&self) -> &'static str {
        match self {
            Value::Str(_) => "string",
            Value::Int(_) => "int",
            Value::Bool(_) => "",
            Value::Float(_) => "float",
        }
    }
}

struct Flag {
    name: String,
    usage: String,
    value: Value,
    def_value: String,
}

/// `flag.UnquoteUsage`: a back-quoted name in the usage, else the type's
/// name.
fn unquote_usage(flag: &Flag) -> (String, String) {
    let usage = &flag.usage;
    if let Some(i) = usage.find('`') {
        if let Some(len) = usage[i + 1..].find('`') {
            let name = &usage[i + 1..i + 1 + len];
            let rest = format!("{}{}{}", &usage[..i], name, &usage[i + 2 + len..]);
            return (name.to_string(), rest);
        }
    }
    (flag.value.type_name().to_string(), usage.clone())
}

enum Fail {
    Help,
    Msg(String),
}

/// `f.Output()`, an `io.Writer`: writing to it writes to the writer
/// `SetOutput` gave the set, else to stderr. A clone writes to the same
/// writer.
#[derive(Clone, Default)]
pub struct Output(Option<Rc<RefCell<dyn Writer>>>);

impl Writer for Output {
    fn write(&mut self, p: &[u8]) -> (usize, Option<Error>) {
        match &self.0 {
            Some(w) => w.borrow_mut().write(p),
            None => os::stderr().write(p),
        }
    }
}

/// `flag.FlagSet`. A set made with [`new_flag_set`] returns its errors
/// (`flag.ContinueOnError`).
pub struct FlagSet {
    name: String,
    formal: BTreeMap<String, Flag>,
    actual: BTreeSet<String>,
    args: Vec<String>,
    parsed: bool,
    usage: Option<Rc<dyn Fn()>>,
    output: Output,
}

/// `flag.NewFlagSet(name, flag.ContinueOnError)`.
pub fn new_flag_set(name: &str) -> FlagSet {
    FlagSet {
        name: name.to_string(),
        formal: BTreeMap::new(),
        actual: BTreeSet::new(),
        args: Vec::new(),
        parsed: false,
        usage: None,
        output: Output::default(),
    }
}

impl FlagSet {
    fn define(&mut self, name: &str, usage: &str, value: Value) {
        if self.formal.contains_key(name) {
            let msg = if self.name.is_empty() {
                format!("flag redefined: {name}")
            } else {
                format!("{} flag redefined: {name}", self.name)
            };
            self.write_out(&format!("{msg}\n"));
            panic!("{msg}");
        }
        let def_value = value.string();
        self.formal.insert(
            name.to_string(),
            Flag {
                name: name.to_string(),
                usage: usage.to_string(),
                value,
                def_value,
            },
        );
    }

    /// `f.String(name, value, usage)`.
    pub fn string(&mut self, name: &str, value: &str, usage: &str) -> Ptr<String> {
        let p = Ptr::new(value.to_string());
        self.define(name, usage, Value::Str(p.clone()));
        p
    }

    /// `f.Int(name, value, usage)` (also `Int64`).
    pub fn int(&mut self, name: &str, value: i64, usage: &str) -> Ptr<i64> {
        let p = Ptr::new(value);
        self.define(name, usage, Value::Int(p.clone()));
        p
    }

    /// `f.Bool(name, value, usage)`.
    pub fn bool(&mut self, name: &str, value: bool, usage: &str) -> Ptr<bool> {
        let p = Ptr::new(value);
        self.define(name, usage, Value::Bool(p.clone()));
        p
    }

    /// `f.Float64(name, value, usage)`.
    pub fn float64(&mut self, name: &str, value: f64, usage: &str) -> Ptr<f64> {
        let p = Ptr::new(value);
        self.define(name, usage, Value::Float(p.clone()));
        p
    }

    /// `f.StringVar(p, name, value, usage)`: `p` is set to `value` now.
    pub fn string_var(&mut self, p: &Ptr<String>, name: &str, value: &str, usage: &str) {
        p.set(value.to_string());
        self.define(name, usage, Value::Str(p.clone()));
    }

    /// `f.IntVar(p, name, value, usage)`.
    pub fn int_var(&mut self, p: &Ptr<i64>, name: &str, value: i64, usage: &str) {
        p.set(value);
        self.define(name, usage, Value::Int(p.clone()));
    }

    /// `f.BoolVar(p, name, value, usage)`.
    pub fn bool_var(&mut self, p: &Ptr<bool>, name: &str, value: bool, usage: &str) {
        p.set(value);
        self.define(name, usage, Value::Bool(p.clone()));
    }

    /// `f.Float64Var(p, name, value, usage)`.
    pub fn float64_var(&mut self, p: &Ptr<f64>, name: &str, value: f64, usage: &str) {
        p.set(value);
        self.define(name, usage, Value::Float(p.clone()));
    }

    /// `f.Usage = func() {...}`.
    pub fn set_usage(&mut self, usage: impl Fn() + 'static) {
        self.usage = Some(Rc::new(usage));
    }

    /// `f.Output()`: where the usage, `PrintDefaults` and the parse errors
    /// go.
    pub fn output(&self) -> Output {
        self.output.clone()
    }

    /// `f.SetOutput(w)`: the usage, `PrintDefaults` and the parse errors
    /// go to `w` instead of stderr (`go::os::stdout()`, or an
    /// `Rc<RefCell<W>>` the program reads afterwards).
    pub fn set_output(&mut self, w: impl Writer + 'static) {
        self.output = Output(Some(Rc::new(RefCell::new(w))));
    }

    fn write_out(&self, s: &str) {
        self.output.clone().write(s.as_bytes());
    }

    /// `f.PrintDefaults()`: every flag by name, with its usage and a
    /// default that is not the zero value.
    pub fn print_defaults(&self) {
        for flag in self.formal.values() {
            let mut b = format!("  -{}", flag.name);
            let (name, usage) = unquote_usage(flag);
            if !name.is_empty() {
                b.push(' ');
                b.push_str(&name);
            }
            if b.len() <= 4 {
                b.push('\t');
            } else {
                b.push_str("\n    \t");
            }
            b.push_str(&usage.replace('\n', "\n    \t"));
            if flag.def_value != flag.value.zero() {
                if matches!(flag.value, Value::Str(_)) {
                    b.push_str(&format!(" (default {})", strconv::quote(&flag.def_value)));
                } else {
                    b.push_str(&format!(" (default {})", flag.def_value));
                }
            }
            b.push('\n');
            self.write_out(&b);
        }
    }

    fn default_usage(&self) {
        if self.name.is_empty() {
            self.write_out("Usage:\n");
        } else {
            self.write_out(&format!("Usage of {}:\n", self.name));
        }
        self.print_defaults();
    }

    fn call_usage(&self) {
        match &self.usage {
            Some(f) => f(),
            None => self.default_usage(),
        }
    }

    /// One flag off the front of the arguments: true when one was read.
    fn parse_one(&mut self) -> Result<bool, Fail> {
        let Some(s) = self.args.first().cloned() else {
            return Ok(false);
        };
        let b = s.as_bytes();
        if b.len() < 2 || b[0] != b'-' {
            return Ok(false);
        }
        let mut minuses = 1;
        if b[1] == b'-' {
            minuses += 1;
            if b.len() == 2 {
                self.args.remove(0);
                return Ok(false);
            }
        }
        let mut name = s[minuses..].to_string();
        if name.is_empty() || name.starts_with('-') || name.starts_with('=') {
            return Err(Fail::Msg(format!("bad flag syntax: {s}")));
        }
        self.args.remove(0);
        let mut value = String::new();
        let mut has_value = false;
        if let Some(i) = name[1..].find('=') {
            value = name[i + 2..].to_string();
            has_value = true;
            name.truncate(i + 1);
        }
        let Some(flag) = self.formal.get(&name) else {
            if name == "help" || name == "h" {
                return Err(Fail::Help);
            }
            return Err(Fail::Msg(format!("flag provided but not defined: -{name}")));
        };
        let flag_value = flag.value.clone();
        if matches!(flag_value, Value::Bool(_)) {
            let v = if has_value { value.as_str() } else { "true" };
            if let Err(e) = flag_value.set(v) {
                if has_value {
                    return Err(Fail::Msg(format!(
                        "invalid boolean value {} for -{name}: {}",
                        strconv::quote(&value),
                        e.error()
                    )));
                }
                return Err(Fail::Msg(format!(
                    "invalid boolean flag {name}: {}",
                    e.error()
                )));
            }
        } else {
            if !has_value && !self.args.is_empty() {
                value = self.args.remove(0);
                has_value = true;
            }
            if !has_value {
                return Err(Fail::Msg(format!("flag needs an argument: -{name}")));
            }
            if let Err(e) = flag_value.set(&value) {
                return Err(Fail::Msg(format!(
                    "invalid value {} for flag -{name}: {}",
                    strconv::quote(&value),
                    e.error()
                )));
            }
        }
        self.actual.insert(name);
        Ok(true)
    }

    /// `f.Parse(arguments)`: stops at the first non-flag argument or
    /// after `--`; the error is also written with the usage.
    pub fn parse(&mut self, arguments: &[String]) -> Result<(), Error> {
        self.parsed = true;
        self.args = arguments.to_vec();
        loop {
            match self.parse_one() {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                Err(Fail::Help) => {
                    self.call_usage();
                    return Err(err_help());
                }
                Err(Fail::Msg(msg)) => {
                    self.write_out(&format!("{msg}\n"));
                    self.call_usage();
                    return Err(errors::new(&msg));
                }
            }
        }
    }

    /// `f.Parsed()`.
    pub fn parsed(&self) -> bool {
        self.parsed
    }

    /// `f.Args()`: the arguments after the flags.
    pub fn args(&self) -> Vec<String> {
        self.args.clone()
    }

    /// `f.NArg()`.
    pub fn n_arg(&self) -> i64 {
        self.args.len() as i64
    }

    /// `f.Arg(i)`: empty when there is none.
    pub fn arg(&self, i: i64) -> String {
        if i < 0 {
            return String::new();
        }
        self.args.get(i as usize).cloned().unwrap_or_default()
    }

    /// `f.NFlag()`: how many flags were set.
    pub fn n_flag(&self) -> i64 {
        self.actual.len() as i64
    }
}

thread_local! {
    static COMMAND_LINE: RefCell<FlagSet> = RefCell::new(new_flag_set(
        &os::args().into_iter().next().unwrap_or_default(),
    ));
    static USAGE: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

fn with_cmd<R>(f: impl FnOnce(&mut FlagSet) -> R) -> R {
    COMMAND_LINE.with(|c| f(&mut c.borrow_mut()))
}

/// `flag.CommandLine`: the program's flag set, the one `flag.String`,
/// `flag.Parse` and the other package functions use.
#[derive(Clone, Copy, Debug, Default)]
pub struct CommandLine;

/// `flag.CommandLine`.
pub fn command_line() -> CommandLine {
    CommandLine
}

impl CommandLine {
    /// `flag.CommandLine.Output()`: stderr unless `SetOutput` changed
    /// it.
    pub fn output(&self) -> Output {
        with_cmd(|c| c.output())
    }

    /// `flag.CommandLine.SetOutput(w)`: `flag.Usage`'s default,
    /// `flag.PrintDefaults` and `flag.Parse`'s errors write to `w`.
    pub fn set_output(&self, w: impl Writer + 'static) {
        with_cmd(|c| c.set_output(w))
    }
}

/// `flag.String(name, value, usage)`.
pub fn string(name: &str, value: &str, usage: &str) -> Ptr<String> {
    with_cmd(|c| c.string(name, value, usage))
}

/// `flag.Int(name, value, usage)` (also `flag.Int64`).
pub fn int(name: &str, value: i64, usage: &str) -> Ptr<i64> {
    with_cmd(|c| c.int(name, value, usage))
}

/// `flag.Bool(name, value, usage)`.
pub fn bool(name: &str, value: bool, usage: &str) -> Ptr<bool> {
    with_cmd(|c| c.bool(name, value, usage))
}

/// `flag.Float64(name, value, usage)`.
pub fn float64(name: &str, value: f64, usage: &str) -> Ptr<f64> {
    with_cmd(|c| c.float64(name, value, usage))
}

/// `flag.StringVar(p, name, value, usage)`.
pub fn string_var(p: &Ptr<String>, name: &str, value: &str, usage: &str) {
    with_cmd(|c| c.string_var(p, name, value, usage))
}

/// `flag.IntVar(p, name, value, usage)`.
pub fn int_var(p: &Ptr<i64>, name: &str, value: i64, usage: &str) {
    with_cmd(|c| c.int_var(p, name, value, usage))
}

/// `flag.BoolVar(p, name, value, usage)`.
pub fn bool_var(p: &Ptr<bool>, name: &str, value: bool, usage: &str) {
    with_cmd(|c| c.bool_var(p, name, value, usage))
}

/// `flag.Float64Var(p, name, value, usage)`.
pub fn float64_var(p: &Ptr<f64>, name: &str, value: f64, usage: &str) {
    with_cmd(|c| c.float64_var(p, name, value, usage))
}

/// `flag.Usage = func() {...}`.
pub fn set_usage(f: impl Fn() + 'static) {
    USAGE.with(|u| *u.borrow_mut() = Some(Rc::new(f)));
}

/// `flag.Usage()`: the function [`set_usage`] gave, else Go's default
/// (`Usage of <os.Args[0]>:` and the defaults).
pub fn usage() {
    let custom = USAGE.with(|u| u.borrow().clone());
    match custom {
        Some(f) => f(),
        None => with_cmd(|c| c.default_usage()),
    }
}

/// `flag.PrintDefaults()`.
pub fn print_defaults() {
    with_cmd(|c| c.print_defaults())
}

/// `flag.Parse()`: the flags of `os.Args[1:]`.
pub fn parse() {
    let argv: Vec<String> = os::args().into_iter().skip(1).collect();
    with_cmd(|c| {
        c.parsed = true;
        c.args = argv;
    });
    loop {
        // No borrow is held while the usage runs: it may print the
        // defaults.
        match with_cmd(|c| c.parse_one()) {
            Ok(true) => {}
            Ok(false) => return,
            Err(Fail::Help) => {
                usage();
                os::exit(0);
            }
            Err(Fail::Msg(msg)) => {
                with_cmd(|c| c.write_out(&format!("{msg}\n")));
                usage();
                os::exit(2);
            }
        }
    }
}

/// `flag.Parsed()`.
pub fn parsed() -> bool {
    with_cmd(|c| c.parsed())
}

/// `flag.Args()`.
pub fn args() -> Vec<String> {
    with_cmd(|c| c.args())
}

/// `flag.NArg()`.
pub fn n_arg() -> i64 {
    with_cmd(|c| c.n_arg())
}

/// `flag.Arg(i)`.
pub fn arg(i: i64) -> String {
    with_cmd(|c| c.arg(i))
}

/// `flag.NFlag()`.
pub fn n_flag() -> i64 {
    with_cmd(|c| c.n_flag())
}
