//! `argparse`: the parts command-line programs use, with CPython's
//! parsing rules (abbreviated long options, `--opt=value`, `-xVALUE`,
//! combined short flags, `--`, negative numbers), its usage and help text
//! (wrapped at `COLUMNS` or 80 columns less 2, as with output that is not
//! a terminal) and its error messages and exit code 2:
//! `usage: prog [-h] ...` then `prog: error: the following arguments are
//! required: file`.
//!
//! A program that overrides `error()` in a subclass sets the override with
//! [`ArgumentParser::set_error_handler`].
//!
//! Commands (`add_subparsers`): Python's subparsers object has no Rust value
//! of its own. `sub = parser.add_subparsers(dest="command")` is
//! `parser.add_subparsers(Subparsers::new().dest("command"))`, and
//! `sub.add_parser("add", help="...")` is
//! `parser.add_parser("add", SubParser::new().help("..."))` on the same
//! parser; a function that takes `sub` takes the parser.

use std::rc::Rc;

use indexmap::IndexMap;

use super::{Path, PyStr, float_repr, repr_str, sys};

/// How many command-line strings an argument takes (`nargs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nargs {
    /// No `nargs`: exactly one.
    One,
    /// `'?'`.
    Optional,
    /// `'*'`.
    ZeroOrMore,
    /// `'+'`.
    OneOrMore,
    /// `nargs=n`.
    Exactly(usize),
    /// Flags (`store_true`, `count`, `help`).
    Zero,
}

/// What an argument does when it is given (`action=`).
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Store,
    StoreConst,
    StoreTrue,
    StoreFalse,
    Append,
    Count,
    Help,
    /// `action="version"` with its text (`%(prog)s` is expanded).
    Version(String),
}

/// A value in the namespace.
#[derive(Debug, Clone, PartialEq)]
pub enum ArgValue {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Path(Path),
    List(Vec<ArgValue>),
}

impl From<&str> for ArgValue {
    fn from(s: &str) -> ArgValue {
        ArgValue::Str(s.to_string())
    }
}

impl From<String> for ArgValue {
    fn from(s: String) -> ArgValue {
        ArgValue::Str(s)
    }
}

impl From<i64> for ArgValue {
    fn from(i: i64) -> ArgValue {
        ArgValue::Int(i)
    }
}

impl From<f64> for ArgValue {
    fn from(x: f64) -> ArgValue {
        ArgValue::Float(x)
    }
}

impl From<bool> for ArgValue {
    fn from(b: bool) -> ArgValue {
        ArgValue::Bool(b)
    }
}

impl From<Path> for ArgValue {
    fn from(p: Path) -> ArgValue {
        ArgValue::Path(p)
    }
}

/// `str(value)`, as `%(default)s` shows it.
impl PyStr for ArgValue {
    fn py_str(&self) -> String {
        match self {
            ArgValue::None => "None".into(),
            ArgValue::Bool(b) => b.py_str(),
            ArgValue::Int(i) => i.to_string(),
            ArgValue::Float(x) => float_repr(*x),
            ArgValue::Str(s) => s.clone(),
            ArgValue::Path(p) => p.as_str().to_string(),
            ArgValue::List(items) => {
                let parts: Vec<String> = items
                    .iter()
                    .map(|v| match v {
                        ArgValue::Str(s) => repr_str(s),
                        other => other.py_str(),
                    })
                    .collect();
                format!("[{}]", parts.join(", "))
            }
        }
    }
}

/// Why a `type=` function refused a string.
#[derive(Debug, Clone, PartialEq)]
pub enum TypeError {
    /// It raised `argparse.ArgumentTypeError(message)`: the message is
    /// shown as is.
    Message(String),
    /// It raised `ValueError` or `TypeError`: `invalid <type> value:
    /// '<string>'`.
    Invalid,
}

type TypeFn = Rc<dyn Fn(&str) -> Result<ArgValue, TypeError>>;

/// One `add_argument(...)`.
#[derive(Clone)]
pub struct Arg {
    pub option_strings: Vec<String>,
    pub dest: String,
    pub nargs: Nargs,
    pub action: Action,
    pub default: ArgValue,
    pub constant: ArgValue,
    /// The name of the `type=` function (`int`, `positive_int`).
    pub type_name: Option<String>,
    type_fn: Option<TypeFn>,
    pub choices: Option<Vec<ArgValue>>,
    pub required: bool,
    /// `None`: no help text; `Some("==SUPPRESS==")`: left out of usage and
    /// help.
    pub help: Option<String>,
    pub metavar: Option<String>,
    /// The command of `add_subparsers`: its name and every string after it
    /// (`nargs=PARSER`).
    command: bool,
    /// `default=` was given: an earlier `set_defaults` and the action's
    /// own default (`store_true`) do not replace it.
    default_given: bool,
}

impl std::fmt::Debug for Arg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Arg")
            .field("option_strings", &self.option_strings)
            .field("dest", &self.dest)
            .finish()
    }
}

/// `argparse.SUPPRESS`.
pub const SUPPRESS: &str = "==SUPPRESS==";

impl Arg {
    /// `add_argument("name")`.
    pub fn positional(name: &str) -> Arg {
        Arg::base(vec![], name.to_string())
    }

    /// `add_argument("-g", "--group-by")`: the destination is the first
    /// long option without dashes, `-` as `_` (`group_by`).
    pub fn option(flags: &[&str]) -> Arg {
        let long = flags.iter().find(|f| f.starts_with("--"));
        let dest = long
            .or(flags.first())
            .map(|f| f.trim_start_matches('-').replace('-', "_"))
            .unwrap_or_default();
        Arg::base(flags.iter().map(|f| f.to_string()).collect(), dest)
    }

    fn base(option_strings: Vec<String>, dest: String) -> Arg {
        Arg {
            option_strings,
            dest,
            nargs: Nargs::One,
            action: Action::Store,
            default: ArgValue::None,
            constant: ArgValue::None,
            type_name: None,
            type_fn: None,
            choices: None,
            required: false,
            help: None,
            metavar: None,
            command: false,
            default_given: false,
        }
    }

    pub fn help(mut self, text: &str) -> Arg {
        self.help = Some(text.to_string());
        self
    }

    pub fn metavar(mut self, name: &str) -> Arg {
        self.metavar = Some(name.to_string());
        self
    }

    pub fn dest(mut self, name: &str) -> Arg {
        self.dest = name.to_string();
        self
    }

    pub fn default(mut self, value: impl Into<ArgValue>) -> Arg {
        self.default = value.into();
        self.default_given = true;
        self
    }

    pub fn required(mut self, required: bool) -> Arg {
        self.required = required;
        self
    }

    pub fn nargs(mut self, nargs: Nargs) -> Arg {
        self.nargs = nargs;
        self
    }

    pub fn constant(mut self, value: impl Into<ArgValue>) -> Arg {
        self.constant = value.into();
        self
    }

    /// `choices=[...]` of strings.
    pub fn choices(mut self, values: &[&str]) -> Arg {
        self.choices = Some(values.iter().map(|v| ArgValue::from(*v)).collect());
        self
    }

    /// `choices=[...]` of other values (compared after `type=`).
    pub fn choice_values(mut self, values: Vec<ArgValue>) -> Arg {
        self.choices = Some(values);
        self
    }

    /// `action=...`: sets `nargs` and the default the action implies
    /// (unless `default=` was given).
    pub fn action(mut self, action: Action) -> Arg {
        match &action {
            Action::StoreTrue => {
                self.nargs = Nargs::Zero;
                if !self.default_given {
                    self.default = ArgValue::Bool(false);
                }
            }
            Action::StoreFalse => {
                self.nargs = Nargs::Zero;
                if !self.default_given {
                    self.default = ArgValue::Bool(true);
                }
            }
            Action::StoreConst | Action::Count | Action::Help | Action::Version(_) => {
                self.nargs = Nargs::Zero;
            }
            Action::Store | Action::Append => {}
        }
        self.action = action;
        self
    }

    /// `type=int`.
    pub fn type_int(self) -> Arg {
        self.type_fn("int", |s| {
            super::int_parse(s)
                .map(ArgValue::Int)
                .map_err(|_| TypeError::Invalid)
        })
    }

    /// `type=float`.
    pub fn type_float(self) -> Arg {
        self.type_fn("float", |s| {
            super::float_parse(s)
                .map(ArgValue::Float)
                .map_err(|_| TypeError::Invalid)
        })
    }

    /// `type=pathlib.Path`.
    pub fn type_path(self) -> Arg {
        self.type_fn("Path", |s| Ok(ArgValue::Path(Path::new(s))))
    }

    /// `type=name` for a function of the program.
    pub fn type_fn(
        mut self,
        name: &str,
        f: impl Fn(&str) -> Result<ArgValue, TypeError> + 'static,
    ) -> Arg {
        self.type_name = Some(name.to_string());
        self.type_fn = Some(Rc::new(f));
        self
    }

    fn is_positional(&self) -> bool {
        self.option_strings.is_empty()
    }

    fn suppressed(&self) -> bool {
        self.help.as_deref() == Some(SUPPRESS)
    }

    /// The name errors use: `-g/--group-by`, the metavar or the dest.
    fn name(&self) -> String {
        if !self.option_strings.is_empty() {
            self.option_strings.join("/")
        } else if let Some(m) = &self.metavar {
            m.clone()
        } else if self.dest != SUPPRESS {
            self.dest.clone()
        } else if let Some(choices) = &self.choices {
            let parts: Vec<String> = choices.iter().map(PyStr::py_str).collect();
            format!("{{{}}}", parts.join(","))
        } else {
            self.dest.clone()
        }
    }

    fn metavar_text(&self, default: &str) -> String {
        if let Some(m) = &self.metavar {
            m.clone()
        } else if let Some(choices) = &self.choices {
            let parts: Vec<String> = choices.iter().map(PyStr::py_str).collect();
            format!("{{{}}}", parts.join(","))
        } else {
            default.to_string()
        }
    }

    fn format_args(&self, default: &str) -> String {
        let m = self.metavar_text(default);
        if self.command {
            return format!("{m} ...");
        }
        match self.nargs {
            Nargs::One => m,
            Nargs::Optional => format!("[{m}]"),
            Nargs::ZeroOrMore => format!("[{m} ...]"),
            Nargs::OneOrMore => format!("{m} [{m} ...]"),
            Nargs::Exactly(n) => vec![m; n].join(" "),
            Nargs::Zero => String::new(),
        }
    }

    fn default_metavar(&self) -> String {
        if self.is_positional() {
            self.dest.clone()
        } else {
            self.dest.to_uppercase()
        }
    }

    fn invocation(&self) -> String {
        if self.is_positional() {
            return self.metavar_text(&self.dest);
        }
        if self.nargs == Nargs::Zero {
            self.option_strings.join(", ")
        } else {
            format!(
                "{} {}",
                self.option_strings.join(", "),
                self.format_args(&self.default_metavar())
            )
        }
    }
}

/// `argparse.Namespace`: the parsed values by destination.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Namespace {
    pub values: IndexMap<String, ArgValue>,
}

impl Namespace {
    /// `getattr(args, dest)`; `ArgValue::None` when there is none.
    pub fn get(&self, dest: &str) -> &ArgValue {
        self.values.get(dest).unwrap_or(&ArgValue::None)
    }

    /// A string value, `None` for `None`.
    pub fn str(&self, dest: &str) -> Option<String> {
        match self.get(dest) {
            ArgValue::Str(s) => Some(s.clone()),
            ArgValue::Path(p) => Some(p.as_str().to_string()),
            ArgValue::None => None,
            other => Some(other.py_str()),
        }
    }

    pub fn int(&self, dest: &str) -> Option<i64> {
        match self.get(dest) {
            ArgValue::Int(i) => Some(*i),
            ArgValue::Bool(b) => Some(i64::from(*b)),
            _ => None,
        }
    }

    pub fn float(&self, dest: &str) -> Option<f64> {
        match self.get(dest) {
            ArgValue::Float(x) => Some(*x),
            ArgValue::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    /// Truthiness: `True`, a non-zero number, a non-empty string or list.
    pub fn bool(&self, dest: &str) -> bool {
        match self.get(dest) {
            ArgValue::None => false,
            ArgValue::Bool(b) => *b,
            ArgValue::Int(i) => *i != 0,
            ArgValue::Float(x) => *x != 0.0,
            ArgValue::Str(s) => !s.is_empty(),
            ArgValue::Path(_) => true,
            ArgValue::List(items) => !items.is_empty(),
        }
    }

    pub fn path(&self, dest: &str) -> Option<Path> {
        match self.get(dest) {
            ArgValue::Path(p) => Some(p.clone()),
            ArgValue::Str(s) => Some(Path::new(s)),
            _ => None,
        }
    }

    /// A list of strings (`nargs='*'`, `action='append'`).
    pub fn strings(&self, dest: &str) -> Vec<String> {
        match self.get(dest) {
            ArgValue::List(items) => items.iter().map(PyStr::py_str).collect(),
            ArgValue::None => Vec::new(),
            other => vec![other.py_str()],
        }
    }

    pub fn set(&mut self, dest: &str, value: impl Into<ArgValue>) {
        self.values.insert(dest.to_string(), value.into());
    }
}

type ErrorHandler = Rc<dyn Fn(&ArgumentParser, &str)>;

/// `parser.add_subparsers(...)`: how the command is kept and shown.
#[derive(Debug, Clone, Default)]
pub struct Subparsers {
    dest: Option<String>,
    required: bool,
    title: Option<String>,
    description: Option<String>,
    metavar: Option<String>,
    help: Option<String>,
}

impl Subparsers {
    pub fn new() -> Subparsers {
        Subparsers::default()
    }

    /// `dest=`: where the command's name goes (`args.command`); without
    /// it the name is not kept.
    pub fn dest(mut self, name: &str) -> Subparsers {
        self.dest = Some(name.to_string());
        self
    }

    /// `required=True`: no command is an error (`the following arguments
    /// are required: command`).
    pub fn required(mut self, required: bool) -> Subparsers {
        self.required = required;
        self
    }

    /// `title=`: the commands get their own help section under this
    /// heading (`subcommands` when only a description is given).
    pub fn title(mut self, text: &str) -> Subparsers {
        self.title = Some(text.to_string());
        self
    }

    /// `description=`: the text of that section.
    pub fn description(mut self, text: &str) -> Subparsers {
        self.description = Some(text.to_string());
        self
    }

    /// `metavar=`: shown instead of `{add,list}`.
    pub fn metavar(mut self, name: &str) -> Subparsers {
        self.metavar = Some(name.to_string());
        self
    }

    /// `help=`: the help of the commands' line.
    pub fn help(mut self, text: &str) -> Subparsers {
        self.help = Some(text.to_string());
        self
    }
}

/// The other arguments of `subparsers.add_parser(name, ...)`.
#[derive(Debug, Clone)]
pub struct SubParser {
    help: Option<String>,
    aliases: Vec<String>,
    description: Option<String>,
    epilog: Option<String>,
    add_help: bool,
}

impl Default for SubParser {
    fn default() -> SubParser {
        SubParser {
            help: None,
            aliases: Vec::new(),
            description: None,
            epilog: None,
            add_help: true,
        }
    }
}

impl SubParser {
    pub fn new() -> SubParser {
        SubParser::default()
    }

    /// `help=`: the command's line in the parent's help; a command
    /// without one is not listed there.
    pub fn help(mut self, text: &str) -> SubParser {
        self.help = Some(text.to_string());
        self
    }

    /// `aliases=[...]`: other names of the same command.
    pub fn aliases(mut self, names: &[&str]) -> SubParser {
        self.aliases = names.iter().map(|n| n.to_string()).collect();
        self
    }

    pub fn description(mut self, text: &str) -> SubParser {
        self.description = Some(text.to_string());
        self
    }

    pub fn epilog(mut self, text: &str) -> SubParser {
        self.epilog = Some(text.to_string());
        self
    }

    /// `add_help=False`.
    pub fn without_help(mut self) -> SubParser {
        self.add_help = false;
        self
    }
}

/// What `add_subparsers` made: the command argument and the parsers.
#[derive(Clone)]
struct SubparserSet {
    /// The command argument in `args`.
    action: usize,
    /// This parser's `prog` and the positionals before the command: each
    /// command's `prog` starts with it (`notes add`).
    prog_prefix: String,
    /// Set when the commands have their own help section.
    title: Option<String>,
    description: Option<String>,
    parsers: Vec<ArgumentParser>,
    /// Each name and alias, in the order added, with its parser.
    names: IndexMap<String, usize>,
    /// The commands added with a `help=`, as the help lists them (`list
    /// (ls)`), with that help.
    listed: Vec<(String, String)>,
}

/// `argparse.ArgumentParser`.
#[derive(Clone)]
pub struct ArgumentParser {
    pub prog: String,
    pub usage: Option<String>,
    pub description: Option<String>,
    pub epilog: Option<String>,
    args: Vec<Arg>,
    error_handler: Option<ErrorHandler>,
    /// `set_defaults(...)`.
    defaults: IndexMap<String, ArgValue>,
    subparsers: Option<SubparserSet>,
}

/// `ArgumentError`: the message and the argument it is about.
#[derive(Debug, Clone, PartialEq)]
struct ParseError {
    argument: Option<String>,
    message: String,
}

impl ParseError {
    fn text(&self) -> String {
        match &self.argument {
            Some(name) => format!("argument {name}: {}", self.message),
            None => self.message.clone(),
        }
    }
}

/// Where parsing stopped short of a namespace: `-h`, `--version` or an
/// error, in the parser `path` names (the commands from this parser down).
struct Stop {
    path: Vec<String>,
    kind: StopKind,
}

enum StopKind {
    Help,
    Version(String),
    Error(String),
}

/// What `parse_args` does with a stop: print the text and exit 0, or call
/// `error()` with the message.
enum Ending {
    Print(String),
    Error(String),
}

impl Stop {
    fn here(kind: StopKind) -> Stop {
        Stop {
            path: Vec::new(),
            kind,
        }
    }
}

impl From<ParseError> for Stop {
    fn from(e: ParseError) -> Stop {
        Stop::here(StopKind::Error(e.text()))
    }
}

impl ArgumentParser {
    /// `ArgumentParser(prog=prog)`; without `prog`, the entry file's name
    /// (`sys.argv[0]`). Adds `-h/--help`.
    pub fn new(prog: Option<&str>) -> ArgumentParser {
        let prog = match prog {
            Some(p) => p.to_string(),
            None => {
                let argv0 = sys::argv().into_iter().next().unwrap_or_default();
                argv0.rsplit('/').next().unwrap_or("").to_string()
            }
        };
        let mut parser = ArgumentParser {
            prog,
            usage: None,
            description: None,
            epilog: None,
            args: Vec::new(),
            error_handler: None,
            defaults: IndexMap::new(),
            subparsers: None,
        };
        parser.add_argument(
            Arg::option(&["-h", "--help"])
                .action(Action::Help)
                .default(ArgValue::Str(SUPPRESS.into()))
                .help("show this help message and exit"),
        );
        parser
    }

    /// `ArgumentParser(add_help=False)`.
    pub fn without_help(mut self) -> ArgumentParser {
        self.args.retain(|a| a.action != Action::Help);
        self
    }

    pub fn description(mut self, text: &str) -> ArgumentParser {
        self.description = Some(text.to_string());
        self
    }

    pub fn epilog(mut self, text: &str) -> ArgumentParser {
        self.epilog = Some(text.to_string());
        self
    }

    pub fn usage(mut self, text: &str) -> ArgumentParser {
        self.usage = Some(text.to_string());
        self
    }

    /// `parser.add_argument(...)`. Without `default=`, an earlier
    /// `set_defaults` value for its `dest` is its default, as in Python.
    pub fn add_argument(&mut self, arg: Arg) {
        let mut arg = arg;
        // Positionals with `?`/`*` are not required; the others are.
        if arg.is_positional() {
            arg.required = !matches!(arg.nargs, Nargs::Optional | Nargs::ZeroOrMore);
        }
        // Converted crates are edition 2021: no `if let` chains here.
        let earlier = self.defaults.get(&arg.dest).filter(|_| !arg.default_given);
        if let Some(value) = earlier {
            arg.default = value.clone();
        }
        self.args.push(arg);
    }

    /// The override of `error()` a subclass defines (`class
    /// CliParser(ArgumentParser): def error(self, message): ...`). It
    /// should end the program (`parser.exit(2, ...)`); if it returns, the
    /// program exits with 2 as Python's `parse_args` would fail on.
    /// Commands' parsers get it too, made before or after: Python makes
    /// them with the subclass.
    pub fn set_error_handler(&mut self, handler: impl Fn(&ArgumentParser, &str) + 'static) {
        self.share_error_handler(Rc::new(handler));
    }

    fn share_error_handler(&mut self, handler: ErrorHandler) {
        if let Some(set) = &mut self.subparsers {
            for parser in &mut set.parsers {
                parser.share_error_handler(Rc::clone(&handler));
            }
        }
        self.error_handler = Some(handler);
    }

    #[cfg(test)]
    pub(crate) fn has_error_handler(&self) -> bool {
        self.error_handler.is_some()
    }

    /// `parser.set_defaults(dest=value)`: a value for `dest` whatever the
    /// arguments are; an argument with that `dest` gets it as its default
    /// (one added later too, unless it gives `default=`). A command's
    /// parser sets its values only when its command is given
    /// (`run.set_defaults(mode="run")`), over the parent's.
    /// `set_defaults(func=cmd_add)` on a command's parser: put the
    /// handler's name, `set_default("func", "cmd_add")`, and call the
    /// handler that name picks.
    pub fn set_default(&mut self, dest: &str, value: impl Into<ArgValue>) {
        let value = value.into();
        for a in &mut self.args {
            if a.dest == dest {
                a.default = value.clone();
            }
        }
        self.defaults.insert(dest.to_string(), value);
    }

    /// `parser.add_subparsers(...)`: commands (`git add`, `git commit`).
    /// Call it once, after the arguments that come before the command,
    /// then [`ArgumentParser::add_parser`] for each command. The command
    /// and every string after it go to that command's parser, whose values
    /// join this namespace; options of this parser must come before the
    /// command.
    ///
    /// Python's subparsers object has no Rust value of its own:
    /// `sub = parser.add_subparsers(dest="command")` then
    /// `sub.add_parser("add", help="...")` is
    /// `parser.add_subparsers(Subparsers::new().dest("command"))` then
    /// `parser.add_parser("add", SubParser::new().help("..."))`, and a
    /// function that takes `sub` takes `&mut ArgumentParser` (the parser).
    /// Keep the original's `dest` (or none): it names the command in error
    /// messages (`argument {add,rm}:` without one). For
    /// `set_defaults(func=handler)` see [`ArgumentParser::set_default`].
    pub fn add_subparsers(&mut self, spec: Subparsers) {
        assert!(
            self.subparsers.is_none(),
            "argparse: cannot have multiple subparser arguments"
        );
        let positionals: Vec<&Arg> = self
            .visible()
            .into_iter()
            .filter(|a| a.is_positional())
            .collect();
        let prog_prefix = self
            .usage_body("", &positionals, width())
            .trim()
            .to_string();
        let mut arg = Arg::base(
            vec![],
            spec.dest.clone().unwrap_or_else(|| SUPPRESS.to_string()),
        );
        arg.command = true;
        arg.required = spec.required;
        arg.help = spec.help;
        arg.metavar = spec.metavar;
        arg.choices = Some(Vec::new());
        arg.default = match spec.dest {
            Some(_) => ArgValue::None,
            None => ArgValue::Str(SUPPRESS.into()),
        };
        self.args.push(arg);
        let titled = spec.title.is_some() || spec.description.is_some();
        self.subparsers = Some(SubparserSet {
            action: self.args.len() - 1,
            prog_prefix,
            title: titled.then(|| spec.title.unwrap_or_else(|| "subcommands".into())),
            description: spec.description,
            parsers: Vec::new(),
            names: IndexMap::new(),
            listed: Vec::new(),
        });
    }

    /// `subparsers.add_parser(name, help=..., aliases=[...])`: the new
    /// command's parser, to add its arguments to. Its `prog` is this
    /// parser's `prog`, the positionals before the command and the name
    /// (`notes add`). An `error()` override
    /// ([`ArgumentParser::set_error_handler`]) carries over, as Python
    /// makes the command's parser with the same class.
    pub fn add_parser(&mut self, name: &str, spec: SubParser) -> &mut ArgumentParser {
        let handler = self.error_handler.clone();
        let set = self
            .subparsers
            .as_mut()
            .expect("argparse: add_parser before add_subparsers");
        for n in std::iter::once(name).chain(spec.aliases.iter().map(String::as_str)) {
            assert!(
                !set.names.contains_key(n),
                "argparse: conflicting subparser: {n}"
            );
        }
        let mut parser = ArgumentParser::new(Some(&format!("{} {name}", set.prog_prefix)));
        if !spec.add_help {
            parser = parser.without_help();
        }
        parser.description = spec.description;
        parser.epilog = spec.epilog;
        parser.error_handler = handler;
        if let Some(help) = spec.help {
            let shown = if spec.aliases.is_empty() {
                name.to_string()
            } else {
                format!("{name} ({})", spec.aliases.join(", "))
            };
            set.listed.push((shown, help));
        }
        let index = set.parsers.len();
        set.parsers.push(parser);
        set.names.insert(name.to_string(), index);
        for alias in &spec.aliases {
            set.names.insert(alias.clone(), index);
        }
        let choices: Vec<ArgValue> = set
            .names
            .keys()
            .map(|n| ArgValue::from(n.as_str()))
            .collect();
        let action = set.action;
        self.args[action].choices = Some(choices);
        self.subparser_mut(name)
    }

    /// The parser [`ArgumentParser::add_parser`] made for `name` (or an
    /// alias), to add more arguments to it later.
    pub fn subparser_mut(&mut self, name: &str) -> &mut ArgumentParser {
        let set = self
            .subparsers
            .as_mut()
            .expect("argparse: no add_subparsers");
        let index = *set
            .names
            .get(name)
            .unwrap_or_else(|| panic!("argparse: no command {name}"));
        &mut set.parsers[index]
    }

    /// The parser of a command; `None` when there is no such command.
    pub fn subparser(&self, name: &str) -> Option<&ArgumentParser> {
        let set = self.subparsers.as_ref()?;
        set.names.get(name).map(|i| &set.parsers[*i])
    }

    /// The parser `path` names: the commands from this parser down.
    fn at(&self, path: &[String]) -> &ArgumentParser {
        let mut parser = self;
        for name in path {
            match parser.subparser(name) {
                Some(sub) => parser = sub,
                None => break,
            }
        }
        parser
    }

    /// The commands the help lists under the command argument.
    fn listed(&self) -> &[(String, String)] {
        self.subparsers
            .as_ref()
            .map(|s| s.listed.as_slice())
            .unwrap_or(&[])
    }

    /// `parser.parse_args(args)`; `None` reads `sys.argv[1:]`. Errors go
    /// through [`ArgumentParser::error`]; `-h` prints the help and exits 0.
    pub fn parse_args(&self, args: Option<&[String]>) -> Namespace {
        let argv: Vec<String> = match args {
            Some(a) => a.to_vec(),
            None => sys::argv().into_iter().skip(1).collect(),
        };
        match self.parse(&argv) {
            Ok(ns) => ns,
            Err(stop) => match self.ending(stop) {
                (_, Ending::Print(text)) => {
                    sys::stdout_write(&text);
                    sys::exit(0)
                }
                (parser, Ending::Error(message)) => parser.error(&message),
            },
        }
    }

    /// How parsing that stopped ends, and in which parser: a command's
    /// `-h` and errors are that command parser's.
    fn ending(&self, stop: Stop) -> (&ArgumentParser, Ending) {
        let parser = self.at(&stop.path);
        let ending = match stop.kind {
            StopKind::Help => Ending::Print(parser.format_help()),
            StopKind::Version(text) => Ending::Print(format!("{text}\n")),
            StopKind::Error(message) => Ending::Error(message),
        };
        (parser, ending)
    }

    /// Parses without printing or exiting: the namespace, or the message
    /// `error()` would get.
    pub fn try_parse_args(&self, args: &[String]) -> Result<Namespace, String> {
        self.parse(args).map_err(|stop| match stop.kind {
            StopKind::Help => "help".to_string(),
            StopKind::Version(_) => "version".to_string(),
            StopKind::Error(message) => message,
        })
    }

    /// rustport's own tests: what `parse_args` prints and exits with, in
    /// the parser that ends it, without exiting: the namespace, or the
    /// status and stdout then stderr. An `error()` override is not run.
    #[cfg(test)]
    pub(crate) fn simulate(&self, args: &[String]) -> Result<Namespace, (i64, String)> {
        self.parse(args).map_err(|stop| match self.ending(stop) {
            (_, Ending::Print(text)) => (0, text),
            (parser, Ending::Error(message)) => (
                2,
                format!(
                    "{}{}: error: {message}\n",
                    parser.format_usage(),
                    parser.prog
                ),
            ),
        })
    }

    /// `parser.error(message)`: the override if one is set, else the usage
    /// and `prog: error: message` on stderr, exit 2.
    pub fn error(&self, message: &str) -> ! {
        if let Some(handler) = &self.error_handler {
            handler(self, message);
            sys::exit(2);
        }
        sys::stderr_write(&self.format_usage());
        self.exit(2, Some(&format!("{}: error: {message}\n", self.prog)))
    }

    /// `parser.exit(status, message)`: the message on stderr.
    pub fn exit(&self, status: i64, message: Option<&str>) -> ! {
        if let Some(m) = message {
            sys::stderr_write(m);
        }
        sys::exit(status)
    }

    /// `parser.print_usage()` (stdout).
    pub fn print_usage(&self) {
        sys::stdout_write(&self.format_usage());
    }

    /// `parser.print_help()` (stdout).
    pub fn print_help(&self) {
        sys::stdout_write(&self.format_help());
    }

    fn visible(&self) -> Vec<&Arg> {
        self.args.iter().filter(|a| !a.suppressed()).collect()
    }

    /// `parser.format_usage()`: `usage: ...` and a newline.
    pub fn format_usage(&self) -> String {
        format!("{}\n", self.usage_text(width()).trim_end_matches('\n'))
    }

    /// `usage: ...` and a blank line, wrapped as `HelpFormatter` does.
    fn usage_text(&self, width: usize) -> String {
        let prefix = "usage: ";
        if let Some(custom) = &self.usage {
            return format!("{prefix}{}\n\n", custom.replace("%(prog)s", &self.prog));
        }
        let actions = self.visible();
        format!("{prefix}{}\n\n", self.usage_body(prefix, &actions, width))
    }

    /// `_format_usage` without a custom usage: `prog` and the arguments of
    /// `actions`, wrapped to the width below `prefix`.
    fn usage_body(&self, prefix: &str, actions: &[&Arg], width: usize) -> String {
        let mut optionals = Vec::new();
        let mut positionals = Vec::new();
        for a in actions {
            if a.is_positional() {
                positionals.push(a.format_args(&a.dest));
            } else {
                let part = if a.nargs == Nargs::Zero {
                    a.option_strings[0].clone()
                } else {
                    format!(
                        "{} {}",
                        a.option_strings[0],
                        a.format_args(&a.default_metavar())
                    )
                };
                optionals.push(if a.required {
                    part
                } else {
                    format!("[{part}]")
                });
            }
        }
        let prog = self.prog.clone();
        let mut all = vec![prog.clone()];
        all.extend(optionals.iter().cloned());
        all.extend(positionals.iter().cloned());
        let all: Vec<String> = all.into_iter().filter(|p| !p.is_empty()).collect();
        let mut usage = all.join(" ");
        let text_width = width;
        if prefix.len() + len(&usage) > text_width {
            let get_lines = |parts: &[String], indent: &str, prefix: Option<&str>| -> Vec<String> {
                let mut lines: Vec<String> = Vec::new();
                let mut line: Vec<String> = Vec::new();
                let indent_len = len(indent);
                let mut line_len = match prefix {
                    Some(p) => len(p) as isize - 1,
                    None => indent_len as isize - 1,
                };
                for part in parts {
                    let part_len = len(part) as isize;
                    if line_len + 1 + part_len > text_width as isize && !line.is_empty() {
                        lines.push(format!("{indent}{}", line.join(" ")));
                        line.clear();
                        line_len = indent_len as isize - 1;
                    }
                    line.push(part.clone());
                    line_len += part_len + 1;
                }
                if !line.is_empty() {
                    lines.push(format!("{indent}{}", line.join(" ")));
                }
                if prefix.is_some() && !lines.is_empty() {
                    lines[0] = lines[0].chars().skip(indent_len).collect();
                }
                lines
            };
            let lines = if (prefix.len() + len(&prog)) as f64 <= 0.75 * text_width as f64 {
                let indent = " ".repeat(prefix.len() + len(&prog) + 1);
                if !optionals.is_empty() {
                    let mut first = vec![prog.clone()];
                    first.extend(optionals.iter().cloned());
                    let mut lines = get_lines(&first, &indent, Some(prefix));
                    lines.extend(get_lines(&positionals, &indent, None));
                    lines
                } else if !positionals.is_empty() {
                    let mut first = vec![prog.clone()];
                    first.extend(positionals.iter().cloned());
                    get_lines(&first, &indent, Some(prefix))
                } else {
                    vec![prog.clone()]
                }
            } else {
                let indent = " ".repeat(prefix.len());
                let mut parts = optionals.clone();
                parts.extend(positionals.iter().cloned());
                let mut lines = get_lines(&parts, &indent, None);
                if lines.len() > 1 {
                    lines = get_lines(&optionals, &indent, None);
                    lines.extend(get_lines(&positionals, &indent, None));
                }
                let mut out = vec![prog.clone()];
                out.extend(lines);
                out
            };
            usage = lines.join("\n");
        }
        usage
    }

    /// `parser.format_help()`.
    pub fn format_help(&self) -> String {
        let width = width();
        let max_help_position = 24.min(width.saturating_sub(20).max(4));
        let actions = self.visible();
        // The longest invocation, indented by the section's 2 spaces; the
        // commands under the command argument by 2 more.
        let mut action_max = 0;
        for a in &actions {
            action_max = action_max.max(len(&a.invocation()) + 2);
            if a.command {
                for (shown, _) in self.listed() {
                    action_max = action_max.max(len(shown) + 4);
                }
            }
        }
        let help_position = (action_max + 2).min(max_help_position);
        let mut parts: Vec<String> = vec![self.usage_text(width)];
        if let Some(d) = &self.description {
            parts.push(format_text(&d.replace("%(prog)s", &self.prog), width));
        }
        // With a title the commands have their own section, after the
        // options (an argument group).
        let titled = self.subparsers.as_ref().filter(|s| s.title.is_some());
        for (heading, positional) in [("positional arguments", true), ("options", false)] {
            let items: Vec<String> = actions
                .iter()
                .filter(|a| a.is_positional() == positional)
                .filter(|a| titled.is_none() || !a.command)
                .map(|a| self.format_action(a, 2, help_position, width))
                .collect();
            if items.is_empty() {
                continue;
            }
            parts.push(format!("\n{heading}:\n{}\n", items.join("")));
        }
        if let Some(set) = titled {
            let mut items = String::new();
            if let Some(d) = &set.description {
                items.push_str(&indented_text(d, width, 2));
            }
            let a = &self.args[set.action];
            if !a.suppressed() {
                items.push_str(&self.format_action(a, 2, help_position, width));
            }
            if !items.is_empty() {
                let title = set.title.as_deref().unwrap_or_default();
                parts.push(format!("\n{title}:\n{items}\n"));
            }
        }
        if let Some(e) = &self.epilog {
            parts.push(format_text(&e.replace("%(prog)s", &self.prog), width));
        }
        let mut help = parts.join("");
        while help.contains("\n\n\n") {
            help = help.replace("\n\n\n", "\n\n");
        }
        format!("{}\n", help.trim_matches('\n'))
    }

    fn format_action(&self, a: &Arg, indent: usize, help_position: usize, width: usize) -> String {
        let mut out = self.format_one(a, indent, help_position, width);
        // The commands added with a `help=`, 2 spaces further in.
        if a.command {
            for (shown, help) in self.listed() {
                let command = Arg::positional(shown).help(help);
                out.push_str(&self.format_one(&command, indent + 2, help_position, width));
            }
        }
        out
    }

    fn format_one(&self, a: &Arg, indent: usize, help_position: usize, width: usize) -> String {
        let help_width = width.saturating_sub(help_position).max(11);
        let action_width = help_position.saturating_sub(indent + 2);
        let header = a.invocation();
        let help = a.help.as_deref().unwrap_or("");
        if help.is_empty() {
            return format!("{}{header}\n", " ".repeat(indent));
        }
        let mut out = String::new();
        let indent_first = if len(&header) <= action_width {
            out.push_str(&format!(
                "{}{header}{}  ",
                " ".repeat(indent),
                " ".repeat(action_width - len(&header))
            ));
            0
        } else {
            out.push_str(&format!("{}{header}\n", " ".repeat(indent)));
            help_position
        };
        if !help.trim().is_empty() {
            let text = self.expand_help(a);
            if !text.is_empty() {
                let lines = wrap(&text, help_width);
                if let Some(first) = lines.first() {
                    out.push_str(&format!("{}{first}\n", " ".repeat(indent_first)));
                }
                for line in lines.iter().skip(1) {
                    out.push_str(&format!("{}{line}\n", " ".repeat(help_position)));
                }
            }
        } else if !out.ends_with('\n') {
            out.push('\n');
        }
        out
    }

    /// `%(default)s`, `%(prog)s`, `%(choices)s`, `%(dest)s`, `%(type)s`,
    /// `%(metavar)s`, `%(required)s` and `%%` in a help text.
    fn expand_help(&self, a: &Arg) -> String {
        let help = a.help.clone().unwrap_or_default();
        if !help.contains('%') {
            return help;
        }
        let choices = a
            .choices
            .as_ref()
            .map(|c| c.iter().map(PyStr::py_str).collect::<Vec<_>>().join(", "));
        let values: Vec<(&str, String)> = vec![
            ("default", a.default.py_str()),
            ("prog", self.prog.clone()),
            ("dest", a.dest.clone()),
            ("choices", choices.unwrap_or_else(|| "None".into())),
            ("type", a.type_name.clone().unwrap_or_else(|| "None".into())),
            (
                "metavar",
                a.metavar.clone().unwrap_or_else(|| "None".into()),
            ),
            ("required", if a.required { "True" } else { "False" }.into()),
            ("help", help.clone()),
        ];
        let mut out = String::new();
        let mut rest = help.as_str();
        while let Some(at) = rest.find('%') {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            if let Some(r) = rest.strip_prefix("%%") {
                out.push('%');
                rest = r;
                continue;
            }
            let found = values.iter().find_map(|(name, value)| {
                rest.strip_prefix(&format!("%({name})s"))
                    .map(|r| (value.clone(), r))
            });
            match found {
                Some((value, r)) => {
                    out.push_str(&value);
                    rest = r;
                }
                None => {
                    out.push('%');
                    rest = &rest[1..];
                }
            }
        }
        out.push_str(rest);
        out
    }

    // ------------------------------------------------------------ parsing

    fn find_option(&self, s: &str) -> Option<usize> {
        self.args
            .iter()
            .position(|a| a.option_strings.iter().any(|o| o == s))
    }

    fn has_negative_number_options(&self) -> bool {
        self.args
            .iter()
            .flat_map(|a| a.option_strings.iter())
            .any(|o| looks_negative(o))
    }

    /// `_parse_optional`: `None` for a positional string, else the
    /// matching options as (arg index or `None` for an unknown option,
    /// option string, explicit argument).
    #[allow(clippy::type_complexity)]
    fn parse_optional(
        &self,
        s: &str,
    ) -> Option<Vec<(Option<usize>, String, Option<String>, bool)>> {
        if s.is_empty() || !s.starts_with('-') {
            return None;
        }
        if let Some(i) = self.find_option(s) {
            return Some(vec![(Some(i), s.to_string(), None, false)]);
        }
        if s.chars().count() == 1 {
            return None;
        }
        if let Some((opt, value)) = s.split_once('=') {
            if let Some(i) = self.find_option(opt) {
                return Some(vec![(
                    Some(i),
                    opt.to_string(),
                    Some(value.to_string()),
                    true,
                )]);
            }
        }
        let tuples = self.option_tuples(s);
        if !tuples.is_empty() {
            return Some(tuples);
        }
        if looks_negative(s) && !self.has_negative_number_options() {
            return None;
        }
        if s.contains(' ') {
            return None;
        }
        Some(vec![(None, s.to_string(), None, false)])
    }

    #[allow(clippy::type_complexity)]
    fn option_tuples(&self, s: &str) -> Vec<(Option<usize>, String, Option<String>, bool)> {
        let mut out = Vec::new();
        let chars: Vec<char> = s.chars().collect();
        let double = chars.len() > 1 && chars[1] == '-';
        let (prefix, explicit) = match s.split_once('=') {
            Some((p, v)) => (p.to_string(), Some(v.to_string())),
            None => (s.to_string(), None),
        };
        for (i, a) in self.args.iter().enumerate() {
            for o in &a.option_strings {
                if double {
                    if o.starts_with(&prefix) {
                        out.push((Some(i), o.clone(), explicit.clone(), explicit.is_some()));
                    }
                } else {
                    let short: String = chars[..2].iter().collect();
                    let rest: String = chars[2..].iter().collect();
                    if *o == short {
                        out.push((Some(i), o.clone(), Some(rest), false));
                    } else if o.starts_with(&prefix) {
                        out.push((Some(i), o.clone(), explicit.clone(), explicit.is_some()));
                    }
                }
            }
        }
        out
    }

    /// `parse_args` without printing or exiting: strings no argument took
    /// are an error here.
    fn parse(&self, argv: &[String]) -> Result<Namespace, Stop> {
        let (ns, extras) = self.parse_known(argv)?;
        if !extras.is_empty() {
            return Err(Stop::here(StopKind::Error(format!(
                "unrecognized arguments: {}",
                extras.join(" ")
            ))));
        }
        Ok(ns)
    }

    /// `parse_known_args`: the namespace and the strings no argument took
    /// (this parser's, then its command's), or where parsing stopped.
    fn parse_known(&self, argv: &[String]) -> Result<(Namespace, Vec<String>), Stop> {
        let mut ns = Namespace::default();
        for a in &self.args {
            if a.default != ArgValue::Str(SUPPRESS.into()) && !ns.values.contains_key(&a.dest) {
                ns.values.insert(a.dest.clone(), a.default.clone());
            }
        }
        for (dest, value) in &self.defaults {
            if !ns.values.contains_key(dest) {
                ns.values.insert(dest.clone(), value.clone());
            }
        }
        // What the command's parser did not take.
        let mut command_extras: Vec<String> = Vec::new();
        // The pattern: O for an option, A for an argument, - for `--`.
        let mut pattern = String::new();
        let mut options = IndexMap::new();
        let mut after_dashes = false;
        for (i, s) in argv.iter().enumerate() {
            if after_dashes {
                pattern.push('A');
            } else if s == "--" {
                pattern.push('-');
                after_dashes = true;
            } else {
                match self.parse_optional(s) {
                    None => pattern.push('A'),
                    Some(tuples) => {
                        options.insert(i, tuples);
                        pattern.push('O');
                    }
                }
            }
        }
        let pattern: Vec<char> = pattern.chars().collect();
        let mut seen: Vec<usize> = Vec::new();
        let mut extras: Vec<String> = Vec::new();
        let mut positionals: Vec<usize> = (0..self.args.len())
            .filter(|i| self.args[*i].is_positional())
            .collect();
        let max_option = options.keys().copied().max();
        let mut start = 0usize;

        let consume_positionals = |start: usize,
                                   positionals: &mut Vec<usize>,
                                   ns: &mut Namespace,
                                   seen: &mut Vec<usize>,
                                   command_extras: &mut Vec<String>|
         -> Result<usize, Stop> {
            let acts: Vec<&Arg> = positionals.iter().map(|i| &self.args[*i]).collect();
            let counts = match_partial(&acts, &pattern[start..]);
            let mut at = start;
            for (k, count) in counts.iter().enumerate() {
                let index = positionals[k];
                let mut args: Vec<String> = argv[at..at + count].to_vec();
                // The command keeps a `--` after its name for its parser.
                let strip = if self.args[index].command {
                    pattern.get(at) == Some(&'-')
                } else {
                    pattern[at..at + count].contains(&'-')
                };
                if strip {
                    if let Some(p) = args.iter().position(|a| a == "--") {
                        args.remove(p);
                    }
                }
                at += count;
                seen.push(index);
                self.take(index, &args, None, ns, command_extras)?;
            }
            positionals.drain(..counts.len());
            Ok(at)
        };

        if let Some(max_option) = max_option {
            while start <= max_option {
                let mut next = start;
                while next <= max_option && !options.contains_key(&next) {
                    next += 1;
                }
                if start != next {
                    let end = consume_positionals(
                        start,
                        &mut positionals,
                        &mut ns,
                        &mut seen,
                        &mut command_extras,
                    )?;
                    if end > start {
                        start = end;
                        continue;
                    }
                    start = end;
                }
                if !options.contains_key(&start) {
                    extras.extend(argv[start..next].iter().cloned());
                    start = next;
                }
                // consume_optional
                let tuples = &options[&start];
                if tuples.len() > 1 {
                    let names: Vec<String> = tuples.iter().map(|t| t.1.clone()).collect();
                    return Err(ParseError {
                        argument: None,
                        message: format!(
                            "ambiguous option: {} could match {}",
                            argv[start],
                            names.join(", ")
                        ),
                    }
                    .into());
                }
                let (mut index, mut option, mut explicit, mut sep) = tuples[0].clone();
                let mut taken: Vec<(usize, Vec<String>, String)> = Vec::new();
                let stop;
                loop {
                    let Some(i) = index else {
                        extras.push(argv[start].clone());
                        stop = start + 1;
                        break;
                    };
                    let a = &self.args[i];
                    if let Some(arg) = explicit.clone() {
                        let count = match_option(a, &['A']).ok_or_else(|| self.count_error(a))?;
                        let second = option.chars().nth(1).unwrap_or('-');
                        if count == 0 && second != '-' && !arg.is_empty() {
                            if sep || arg.starts_with('-') {
                                return Err(ParseError {
                                    argument: Some(a.name()),
                                    message: format!(
                                        "ignored explicit argument {}",
                                        repr_str(&arg)
                                    ),
                                }
                                .into());
                            }
                            taken.push((i, vec![], option.clone()));
                            let first = arg.chars().next().unwrap_or('-');
                            let next_option = format!("-{first}");
                            match self.find_option(&next_option) {
                                Some(j) => {
                                    index = Some(j);
                                    option = next_option;
                                    let rest: String = arg.chars().skip(1).collect();
                                    if rest.is_empty() {
                                        explicit = None;
                                        sep = false;
                                    } else if let Some(r) = rest.strip_prefix('=') {
                                        explicit = Some(r.to_string());
                                        sep = true;
                                    } else {
                                        explicit = Some(rest);
                                        sep = false;
                                    }
                                }
                                None => {
                                    extras.push(format!("-{arg}"));
                                    stop = start + 1;
                                    break;
                                }
                            }
                        } else if count == 1 {
                            taken.push((i, vec![arg], option.clone()));
                            stop = start + 1;
                            break;
                        } else {
                            return Err(ParseError {
                                argument: Some(a.name()),
                                message: format!("ignored explicit argument {}", repr_str(&arg)),
                            }
                            .into());
                        }
                    } else {
                        let from = start + 1;
                        let count =
                            match_option(a, &pattern[from..]).ok_or_else(|| self.count_error(a))?;
                        taken.push((i, argv[from..from + count].to_vec(), option.clone()));
                        stop = from + count;
                        break;
                    }
                }
                for (i, args, opt) in taken {
                    seen.push(i);
                    self.take(i, &args, Some(&opt), &mut ns, &mut command_extras)?;
                }
                start = stop;
            }
        }
        let stop = consume_positionals(
            start,
            &mut positionals,
            &mut ns,
            &mut seen,
            &mut command_extras,
        )?;
        extras.extend(argv[stop..].iter().cloned());

        let mut required = Vec::new();
        for (i, a) in self.args.iter().enumerate() {
            if seen.contains(&i) {
                continue;
            }
            if a.required {
                required.push(a.name());
            } else if let ArgValue::Str(s) = &a.default {
                if s != SUPPRESS && ns.get(&a.dest) == &a.default && a.type_fn.is_some() {
                    let value = self.convert(a, s)?;
                    ns.values.insert(a.dest.clone(), value);
                }
            }
        }
        if !required.is_empty() {
            return Err(ParseError {
                argument: None,
                message: format!(
                    "the following arguments are required: {}",
                    required.join(", ")
                ),
            }
            .into());
        }
        extras.extend(command_extras);
        Ok((ns, extras))
    }

    fn count_error(&self, a: &Arg) -> ParseError {
        let message = match a.nargs {
            Nargs::One => "expected one argument".to_string(),
            Nargs::Optional => "expected at most one argument".to_string(),
            Nargs::OneOrMore => "expected at least one argument".to_string(),
            Nargs::Exactly(1) => "expected 1 argument".to_string(),
            Nargs::Exactly(n) => format!("expected {n} arguments"),
            Nargs::ZeroOrMore | Nargs::Zero => "expected one argument".to_string(),
        };
        ParseError {
            argument: Some(a.name()),
            message,
        }
    }

    fn convert(&self, a: &Arg, s: &str) -> Result<ArgValue, ParseError> {
        match &a.type_fn {
            None => Ok(ArgValue::Str(s.to_string())),
            Some(f) => f(s).map_err(|e| ParseError {
                argument: Some(a.name()),
                message: match e {
                    TypeError::Message(m) => m,
                    TypeError::Invalid => format!(
                        "invalid {} value: {}",
                        a.type_name.clone().unwrap_or_default(),
                        repr_str(s)
                    ),
                },
            }),
        }
    }

    fn check_choice(&self, a: &Arg, value: &ArgValue) -> Result<(), ParseError> {
        let Some(choices) = &a.choices else {
            return Ok(());
        };
        if choices.contains(value) {
            return Ok(());
        }
        let shown: Vec<String> = choices.iter().map(|c| repr_str(&c.py_str())).collect();
        Err(ParseError {
            argument: Some(a.name()),
            message: format!(
                "invalid choice: {} (choose from {})",
                repr_str(&value.py_str()),
                shown.join(", ")
            ),
        })
    }

    /// Converts and stores an argument's strings; stops at `--help` and
    /// `--version`.
    fn take(
        &self,
        i: usize,
        args: &[String],
        _option: Option<&str>,
        ns: &mut Namespace,
        command_extras: &mut Vec<String>,
    ) -> Result<(), Stop> {
        let a = &self.args[i];
        if a.command {
            return self.take_command(a, args, ns, command_extras);
        }
        let value = if args.is_empty() && a.nargs == Nargs::Optional {
            let v = if a.is_positional() {
                a.default.clone()
            } else {
                a.constant.clone()
            };
            match &v {
                ArgValue::Str(s) => self.convert(a, s)?,
                _ => v,
            }
        } else if args.is_empty() && a.nargs == Nargs::ZeroOrMore && a.is_positional() {
            match &a.default {
                ArgValue::None => ArgValue::List(vec![]),
                other => other.clone(),
            }
        } else if args.len() == 1 && matches!(a.nargs, Nargs::One | Nargs::Optional) {
            let v = self.convert(a, &args[0])?;
            self.check_choice(a, &v)?;
            v
        } else if a.nargs == Nargs::Zero {
            ArgValue::None
        } else {
            let mut items = Vec::new();
            for s in args {
                let v = self.convert(a, s)?;
                self.check_choice(a, &v)?;
                items.push(v);
            }
            ArgValue::List(items)
        };
        match &a.action {
            Action::Store => {
                ns.values.insert(a.dest.clone(), value);
            }
            Action::StoreConst => {
                ns.values.insert(a.dest.clone(), a.constant.clone());
            }
            Action::StoreTrue => {
                ns.values.insert(a.dest.clone(), ArgValue::Bool(true));
            }
            Action::StoreFalse => {
                ns.values.insert(a.dest.clone(), ArgValue::Bool(false));
            }
            Action::Count => {
                let n = match ns.get(&a.dest) {
                    ArgValue::Int(n) => *n,
                    _ => 0,
                };
                ns.values.insert(a.dest.clone(), ArgValue::Int(n + 1));
            }
            Action::Append => {
                let mut items = match ns.get(&a.dest) {
                    ArgValue::List(items) => items.clone(),
                    _ => Vec::new(),
                };
                items.push(value);
                ns.values.insert(a.dest.clone(), ArgValue::List(items));
            }
            Action::Help => return Err(Stop::here(StopKind::Help)),
            Action::Version(text) => {
                return Err(Stop::here(StopKind::Version(
                    text.replace("%(prog)s", &self.prog),
                )));
            }
        }
        Ok(())
    }

    /// The command (`_SubParsersAction`): checks its name, keeps it in
    /// `dest`, and parses the strings after it with the command's parser
    /// into a namespace whose values go over this one's; what that parser
    /// did not take comes back as unrecognized. A stop in the command's
    /// parser (its `-h`, its errors) is that parser's.
    fn take_command(
        &self,
        a: &Arg,
        args: &[String],
        ns: &mut Namespace,
        command_extras: &mut Vec<String>,
    ) -> Result<(), Stop> {
        let name = args.first().cloned().unwrap_or_default();
        self.check_choice(a, &ArgValue::from(name.as_str()))?;
        if a.dest != SUPPRESS {
            ns.values
                .insert(a.dest.clone(), ArgValue::from(name.as_str()));
        }
        let Some(parser) = self.subparser(&name) else {
            return Ok(());
        };
        match parser.parse_known(&args[1..]) {
            Ok((values, extras)) => {
                for (dest, value) in values.values {
                    ns.values.insert(dest, value);
                }
                command_extras.extend(extras);
                Ok(())
            }
            Err(mut stop) => {
                stop.path.insert(0, name);
                Err(stop)
            }
        }
    }
}

/// `-1`, `-.5`: a string Python reads as a negative number.
fn looks_negative(s: &str) -> bool {
    let mut chars = s.chars();
    if chars.next() != Some('-') {
        return false;
    }
    match chars.next() {
        Some(c) if c.is_ascii_digit() => true,
        Some('.') => chars.next().is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    }
}

fn len(s: &str) -> usize {
    s.chars().count()
}

/// The output width: `COLUMNS` when set, else 80; less 2. rustport's own
/// tests compare against CPython run with `COLUMNS=80`, so there it is 78
/// whatever the shell running `cargo test` exports.
fn width() -> usize {
    if cfg!(test) {
        return width_for(Some("80"));
    }
    width_for(std::env::var("COLUMNS").ok().as_deref())
}

/// [`width`] for a given `COLUMNS` value.
fn width_for(columns: Option<&str>) -> usize {
    let columns = columns
        .and_then(|c| c.trim().parse::<usize>().ok())
        .filter(|c| *c > 0)
        .unwrap_or(80);
    columns.saturating_sub(2)
}

#[cfg(test)]
#[test]
fn the_width_comes_from_columns() {
    assert_eq!(width_for(None), 78);
    assert_eq!(width_for(Some(" 40 ")), 38);
    assert_eq!(width_for(Some("0")), 78);
    assert_eq!(width_for(Some("wide")), 78);
    assert_eq!(width(), 78);
}

/// How many strings an option takes from `pattern` (`_match_argument`),
/// or `None` when its `nargs` cannot be met.
fn match_option(a: &Arg, pattern: &[char]) -> Option<usize> {
    let leading_a = pattern.iter().take_while(|c| **c == 'A').count();
    match a.nargs {
        Nargs::Zero => Some(0),
        Nargs::One => (leading_a >= 1).then_some(1),
        Nargs::Optional => Some(leading_a.min(1)),
        Nargs::ZeroOrMore => Some(leading_a),
        Nargs::OneOrMore => (leading_a >= 1).then_some(leading_a),
        Nargs::Exactly(n) => {
            let ok = pattern.len() >= n && pattern[..n].iter().all(|c| *c == 'A' || *c == 'O');
            ok.then_some(n)
        }
    }
}

/// The lengths a positional can take at the start of `pattern`, longest
/// first (the order Python's greedy pattern tries them).
fn positional_lengths(a: &Arg, pattern: &[char]) -> Vec<usize> {
    let dashes = |from: usize| pattern[from..].iter().take_while(|c| **c == '-').count();
    let mut out = Vec::new();
    if a.command {
        // `-*A[-AO]*`: the command's name and everything after it.
        let lead = dashes(0);
        if pattern.get(lead) == Some(&'A') {
            out.extend((lead + 1..=pattern.len()).rev());
        }
        return out;
    }
    match a.nargs {
        Nargs::One | Nargs::Exactly(_) => {
            let n = match a.nargs {
                Nargs::Exactly(n) => n,
                _ => 1,
            };
            let mut at = 0;
            for _ in 0..n {
                at += dashes(at);
                if pattern.get(at) != Some(&'A') {
                    return out;
                }
                at += 1;
            }
            let tail = dashes(at);
            out.extend((at..=at + tail).rev());
        }
        Nargs::Optional => {
            let lead = dashes(0);
            if pattern.get(lead) == Some(&'A') {
                let at = lead + 1;
                let tail = dashes(at);
                out.extend((at..=at + tail).rev());
            }
            out.extend((0..=lead).rev());
        }
        Nargs::ZeroOrMore => {
            let run = pattern
                .iter()
                .take_while(|c| **c == 'A' || **c == '-')
                .count();
            out.extend((0..=run).rev());
        }
        Nargs::OneOrMore => {
            let lead = dashes(0);
            if pattern.get(lead) == Some(&'A') {
                let run = pattern[lead + 1..]
                    .iter()
                    .take_while(|c| **c == 'A' || **c == '-')
                    .count();
                out.extend((lead + 1..=lead + 1 + run).rev());
            }
        }
        Nargs::Zero => out.push(0),
    }
    out
}

fn match_all(acts: &[&Arg], pattern: &[char], at: usize, counts: &mut Vec<usize>) -> bool {
    let Some((first, rest)) = acts.split_first() else {
        return true;
    };
    for n in positional_lengths(first, &pattern[at..]) {
        counts.push(n);
        if match_all(rest, pattern, at + n, counts) {
            return true;
        }
        counts.pop();
    }
    false
}

/// `_match_arguments_partial`: as many positionals as can match, with
/// their lengths.
fn match_partial(acts: &[&Arg], pattern: &[char]) -> Vec<usize> {
    for i in (1..=acts.len()).rev() {
        let mut counts = Vec::new();
        if match_all(&acts[..i], pattern, 0, &mut counts) {
            let end: usize = counts.iter().sum();
            if end < pattern.len() && pattern[end] == 'O' {
                while counts.last() == Some(&0) {
                    counts.pop();
                }
            }
            return counts;
        }
    }
    Vec::new()
}

/// A description or epilog: whitespace collapsed, wrapped to the width,
/// then a blank line.
fn format_text(text: &str, width: usize) -> String {
    let lines = wrap(text, width.max(11));
    format!("{}\n\n", lines.join("\n"))
}

/// A section's description (`_format_text` inside a section): wrapped to
/// the width less the indent, each line indented (`textwrap.fill` with
/// the indent counted in its width), then a blank line.
fn indented_text(text: &str, width: usize, indent: usize) -> String {
    let text_width = width.saturating_sub(indent).max(11);
    let pad = " ".repeat(indent);
    let lines: Vec<String> = wrap(text, text_width.saturating_sub(indent).max(1))
        .into_iter()
        .map(|line| format!("{pad}{line}"))
        .collect();
    format!("{}\n\n", lines.join("\n"))
}

/// `textwrap.wrap(text, width)` after collapsing whitespace: words, breaks
/// after a hyphen inside a word, and words longer than a line cut.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut chunks: Vec<String> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        if i > 0 {
            chunks.push(" ".into());
        }
        chunks.extend(hyphen_chunks(word));
    }
    chunks.reverse();
    let mut lines: Vec<String> = Vec::new();
    while !chunks.is_empty() {
        let mut line: Vec<String> = Vec::new();
        let mut cur = 0usize;
        if chunks.last().is_some_and(|c| c.trim().is_empty()) && !lines.is_empty() {
            chunks.pop();
        }
        while let Some(chunk) = chunks.last() {
            let l = len(chunk);
            if cur + l <= width {
                cur += l;
                line.push(chunks.pop().unwrap_or_default());
            } else {
                break;
            }
        }
        if chunks.last().is_some_and(|c| len(c) > width) {
            let chunk = chunks.pop().unwrap_or_default();
            let space = width.saturating_sub(cur).max(1);
            let cs: Vec<char> = chunk.chars().collect();
            let mut end = space;
            if cs.len() > space {
                if let Some(h) = cs[..space].iter().rposition(|c| *c == '-') {
                    if h > 0 && cs[..h].iter().any(|c| *c != '-') {
                        end = h + 1;
                    }
                }
            }
            let end = end.min(cs.len());
            line.push(cs[..end].iter().collect());
            let rest: String = cs[end..].iter().collect();
            if !rest.is_empty() {
                chunks.push(rest);
            }
        }
        if line.last().is_some_and(|c| c.trim().is_empty()) {
            line.pop();
        }
        if !line.is_empty() {
            lines.push(line.concat());
        }
    }
    lines
}

/// A word split after its inner hyphens where `textwrap` may break
/// (`well-known` gives `well-` and `known`): letters on both sides.
fn hyphen_chunks(word: &str) -> Vec<String> {
    let cs: Vec<char> = word.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    for i in 0..cs.len() {
        if cs[i] != '-' || i + 1 >= cs.len() {
            continue;
        }
        let letter = |c: char| c.is_alphabetic();
        let before_two = i >= 2 && letter(cs[i - 1]) && letter(cs[i - 2]);
        let before_pair = i >= 3 && letter(cs[i - 1]) && cs[i - 2] == '-' && letter(cs[i - 3]);
        // Python's lookahead: a letter, maybe a hyphen, a letter.
        let at = |k: usize| cs.get(k).copied().is_some_and(letter);
        let after = at(i + 1) && (at(i + 2) || (cs.get(i + 2) == Some(&'-') && at(i + 3)));
        if (before_two || before_pair) && after && i + 1 > start {
            out.push(cs[start..=i].iter().collect());
            start = i + 1;
        }
    }
    out.push(cs[start..].iter().collect());
    out
}
