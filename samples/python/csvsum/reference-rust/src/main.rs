//! csvsum: group the rows of a CSV file by one column and summarize another.
//! Hand translation of `src/main.py`, including the parts of argparse it relies on.

mod aggregate;
mod csv;
mod report;

use std::fs;
use std::io::{self, Read, Write};
use std::process::ExitCode;

use aggregate::{summarize, CsvSumError, Summary};
use report::{render_json, render_text, sort_groups, SORT_KEYS};

const PROG: &str = "csvsum";

/// `parser.format_help()` as Python 3.12 prints it (COLUMNS unset, not a tty).
const HELP: &str = "\
usage: csvsum [-h] [-g COLUMN] [-v COLUMN] [-i COLUMN]
              [-s {avg,count,name,total}] [--top N] [-f {text,json}] [-o FILE]
              file

Group CSV rows by a column and summarize a numeric column.

positional arguments:
  file                  input CSV file, or '-' to read standard input

options:
  -h, --help            show this help message and exit
  -g COLUMN, --group-by COLUMN
                        column to group rows by (default: region)
  -v COLUMN, --value COLUMN
                        numeric column to summarize (default: amount)
  -i COLUMN, --item COLUMN
                        also show the top value of this column in each group
  -s {avg,count,name,total}, --sort {avg,count,name,total}
                        group order (default: total)
  --top N               show only the first N groups
  -f {text,json}, --format {text,json}
  -o FILE, --output FILE
                        write the report to FILE instead of standard output
";

/// The parsed command line (the argparse Namespace).
pub struct Args {
    pub file: String,
    pub group_by: String,
    pub value: String,
    pub item: Option<String>,
    pub sort: String,
    pub top: Option<usize>,
    pub format: String,
    /// `str(Path(value))` of `--output`.
    pub output: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Dest {
    Help,
    GroupBy,
    Value,
    Item,
    Sort,
    Top,
    Format,
    Output,
}

/// One `add_argument` call for an option.
struct OptSpec {
    short: Option<&'static str>,
    long: &'static str,
    dest: Dest,
    choices: &'static [&'static str],
}

static OPTIONS: [OptSpec; 8] = [
    OptSpec {
        short: Some("-h"),
        long: "--help",
        dest: Dest::Help,
        choices: &[],
    },
    OptSpec {
        short: Some("-g"),
        long: "--group-by",
        dest: Dest::GroupBy,
        choices: &[],
    },
    OptSpec {
        short: Some("-v"),
        long: "--value",
        dest: Dest::Value,
        choices: &[],
    },
    OptSpec {
        short: Some("-i"),
        long: "--item",
        dest: Dest::Item,
        choices: &[],
    },
    OptSpec {
        short: Some("-s"),
        long: "--sort",
        dest: Dest::Sort,
        choices: &SORT_KEYS,
    },
    OptSpec {
        short: None,
        long: "--top",
        dest: Dest::Top,
        choices: &[],
    },
    OptSpec {
        short: Some("-f"),
        long: "--format",
        dest: Dest::Format,
        choices: &["text", "json"],
    },
    OptSpec {
        short: Some("-o"),
        long: "--output",
        dest: Dest::Output,
        choices: &[],
    },
];

impl OptSpec {
    /// argparse names an option in errors by all its strings joined with "/".
    fn name(&self) -> String {
        match self.short {
            Some(short) => format!("{short}/{}", self.long),
            None => self.long.to_string(),
        }
    }
}

enum Parsed {
    Run(Args),
    Help,
}

/// argparse's `_parse_optional`: `None` for a positional argument, otherwise
/// the matching option (or `None` for an unknown one) and an attached value.
fn parse_optional(arg: &str) -> Option<(Option<&'static OptSpec>, Option<String>)> {
    if !arg.starts_with('-') {
        return None;
    }
    let exact = |s: &str| OPTIONS.iter().find(|o| o.long == s || o.short == Some(s));
    if let Some(spec) = exact(arg) {
        return Some((Some(spec), None));
    }
    if arg.len() == 1 {
        return None;
    }
    if let Some((name, value)) = arg.split_once('=') {
        if let Some(spec) = exact(name) {
            return Some((Some(spec), Some(value.to_string())));
        }
    }
    if arg.starts_with("--") {
        // Unique prefix of a long option; the long options all differ in their first letter.
        let (prefix, value) = match arg.split_once('=') {
            Some((p, v)) => (p, Some(v.to_string())),
            None => (arg, None),
        };
        let found: Vec<&OptSpec> = OPTIONS
            .iter()
            .filter(|o| o.long.starts_with(prefix))
            .collect();
        if found.len() == 1 {
            return Some((Some(found[0]), value));
        }
    } else if let Some(short) = arg.get(..2) {
        // A short option with its value attached: "-gregion".
        if let Some(spec) = OPTIONS.iter().find(|o| o.short == Some(short)) {
            return Some((Some(spec), Some(arg[2..].to_string())));
        }
    }
    if is_negative_number(arg) || arg.contains(' ') {
        return None;
    }
    Some((None, None))
}

/// argparse's `^-\d+$|^-\d*\.\d+$`.
fn is_negative_number(arg: &str) -> bool {
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    let Some(rest) = arg.strip_prefix('-') else {
        return false;
    };
    match rest.split_once('.') {
        None => !rest.is_empty() && digits(rest),
        Some((int, frac)) => digits(int) && !frac.is_empty() && digits(frac),
    }
}

/// `int(text)`: surrounding whitespace, a sign and "_" between digits are allowed.
fn py_int(text: &str) -> Option<i128> {
    let s = text.trim();
    let (negative, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let chars: Vec<char> = body.chars().collect();
    let mut value: i128 = 0;
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' && i > 0 && i + 1 < chars.len() && chars[i - 1] != '_' && chars[i + 1] != '_' {
            continue;
        }
        let digit = c.to_digit(10).filter(|_| c.is_ascii_digit())?;
        value = value.saturating_mul(10).saturating_add(i128::from(digit));
    }
    if chars.is_empty() {
        return None;
    }
    Some(if negative { -value } else { value })
}

/// `positive_int` from main.py, used as the argparse `type` of `--top`.
fn positive_int(text: &str) -> Result<usize, String> {
    let value = py_int(text).unwrap_or(0);
    if value < 1 {
        return Err(format!(
            "expected a positive integer, got {}",
            aggregate::py_repr(text)
        ));
    }
    Ok(usize::try_from(value).unwrap_or(usize::MAX))
}

/// `str(pathlib.Path(text))`: drops "." parts and repeated or trailing slashes.
fn path_str(text: &str) -> String {
    let root = if text.starts_with("//") && !text.starts_with("///") {
        "//"
    } else if text.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<&str> = text
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    let joined = format!("{root}{}", parts.join("/"));
    if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

/// The subset of `ArgumentParser.parse_args` that csvsum's parser uses.
fn parse_args(argv: &[String]) -> Result<Parsed, String> {
    let mut args = Args {
        file: String::new(),
        group_by: "region".to_string(),
        value: "amount".to_string(),
        item: None,
        sort: "total".to_string(),
        top: None,
        format: "text".to_string(),
        output: None,
    };
    let mut file = None;
    let mut extras: Vec<String> = Vec::new();
    let mut only_positionals = false;
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        i += 1;
        if !only_positionals && arg == "--" {
            only_positionals = true;
            continue;
        }
        let option = if only_positionals {
            None
        } else {
            parse_optional(arg)
        };
        let Some((spec, attached)) = option else {
            if file.is_none() {
                file = Some(arg.clone());
            } else {
                extras.push(arg.clone());
            }
            continue;
        };
        let Some(spec) = spec else {
            extras.push(arg.clone());
            continue;
        };
        if spec.dest == Dest::Help {
            return Ok(Parsed::Help);
        }
        let value = match attached {
            Some(value) => value,
            None => match argv.get(i) {
                Some(next)
                    if next != "--" && (only_positionals || parse_optional(next).is_none()) =>
                {
                    i += 1;
                    next.clone()
                }
                _ => return Err(format!("argument {}: expected one argument", spec.name())),
            },
        };
        if !spec.choices.is_empty() && !spec.choices.contains(&value.as_str()) {
            let choices: Vec<String> = spec.choices.iter().map(|c| format!("'{c}'")).collect();
            return Err(format!(
                "argument {}: invalid choice: {} (choose from {})",
                spec.name(),
                aggregate::py_repr(&value),
                choices.join(", ")
            ));
        }
        match spec.dest {
            Dest::GroupBy => args.group_by = value,
            Dest::Value => args.value = value,
            Dest::Item => args.item = Some(value),
            Dest::Sort => args.sort = value,
            Dest::Top => {
                let top = positive_int(&value).map_err(|msg| format!("argument --top: {msg}"))?;
                args.top = Some(top);
            }
            Dest::Format => args.format = value,
            Dest::Output => args.output = Some(path_str(&value)),
            Dest::Help => unreachable!("handled above"),
        }
    }
    let Some(file) = file else {
        return Err("the following arguments are required: file".to_string());
    };
    if !extras.is_empty() {
        return Err(format!("unrecognized arguments: {}", extras.join(" ")));
    }
    args.file = file;
    Ok(Parsed::Run(args))
}

/// `exc.strerror` of an OSError: the C library message without Rust's " (os error N)".
fn strerror(err: &io::Error) -> String {
    let text = err.to_string();
    match text.rfind(" (os error ") {
        Some(pos) => text[..pos].to_string(),
        None => text,
    }
}

fn read_summary(args: &Args) -> Result<Summary, CsvSumError> {
    let source = if args.file == "-" {
        "<stdin>"
    } else {
        args.file.as_str()
    };
    let not_utf8 = |_| CsvSumError(format!("{source}: input is not valid UTF-8"));
    let text = if args.file == "-" {
        let mut bytes = Vec::new();
        io::stdin()
            .read_to_end(&mut bytes)
            .map_err(|e| CsvSumError(format!("cannot read {}: {}", args.file, strerror(&e))))?;
        // sys.stdin is a text stream with universal newlines.
        String::from_utf8(bytes)
            .map_err(not_utf8)?
            .replace("\r\n", "\n")
            .replace('\r', "\n")
    } else {
        let bytes = match fs::read(&args.file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(CsvSumError(format!("input file not found: {}", args.file)));
            }
            Err(e) => {
                return Err(CsvSumError(format!(
                    "cannot read {}: {}",
                    args.file,
                    strerror(&e)
                )))
            }
        };
        let text = String::from_utf8(bytes).map_err(not_utf8)?;
        // encoding="utf-8-sig" drops one leading byte order mark.
        match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_string(),
            None => text,
        }
    };
    summarize(&text, &args.group_by, &args.value, args.item.as_deref())
}

fn write_report(text: &str, output: &str, count: usize) -> Result<(), CsvSumError> {
    fs::write(output, text)
        .map_err(|e| CsvSumError(format!("cannot write {output}: {}", strerror(&e))))?;
    println!(
        "wrote {count} group{} to {output}",
        if count == 1 { "" } else { "s" }
    );
    Ok(())
}

fn run(args: &Args) -> Result<(), CsvSumError> {
    let summary = read_summary(args)?;
    let mut groups = sort_groups(&summary.groups, &args.sort);
    if let Some(top) = args.top {
        groups.truncate(top);
    }
    let text = if args.format == "json" {
        render_json(&summary, &groups, args)
    } else {
        render_text(&summary, &groups, args)
    };
    match &args.output {
        None => {
            let _ = io::stdout().lock().write_all(text.as_bytes());
        }
        Some(output) => write_report(&text, output, groups.len())?,
    }
    Ok(())
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("{PROG}: error: {message}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args = match parse_args(&argv) {
        Ok(Parsed::Run(args)) => args,
        Ok(Parsed::Help) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(message) => return usage_error(&message),
    };
    if args.group_by == args.value {
        return usage_error("--group-by and --value must name different columns");
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(CsvSumError(message)) => {
            eprintln!("{PROG}: error: {message}");
            ExitCode::from(1)
        }
    }
}
