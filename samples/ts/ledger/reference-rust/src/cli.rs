//! Command-line parsing for the ledger tool (hand-written, no dependencies).

use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Balance,
    Register,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Balance,
    Count,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub command: Command,
    /// `None`: read standard input.
    pub file: Option<String>,
    pub json: bool,
    pub out: Option<String>,
    pub sort: Option<SortKey>,
    pub account: Option<String>,
}

pub enum ParseResult {
    Help,
    Run(Options),
}

#[derive(Debug)]
pub struct UsageError(pub String);

pub const HELP: &str = concat!(
    "usage: ledger <balance|register> [options] [FILE]\n",
    "Reads \"DATE | KIND | ACCOUNT | AMOUNT | MEMO\" lines from FILE or stdin (\"-\").\n",
    "options: --sort name|balance|count, --account NAME, --json, --out FILE, -h/--help\n",
);

fn parse_command(value: &str) -> Option<Command> {
    match value {
        "balance" => Some(Command::Balance),
        "register" => Some(Command::Register),
        _ => None,
    }
}

fn parse_sort_key(value: &str) -> Option<SortKey> {
    match value {
        "name" => Some(SortKey::Name),
        "balance" => Some(SortKey::Balance),
        "count" => Some(SortKey::Count),
        _ => None,
    }
}

/// `inline ?? argv[++i]`, rejecting a missing or empty value.
fn value_of(
    argv: &[String],
    i: &mut usize,
    name: &str,
    inline: Option<&str>,
) -> Result<String, UsageError> {
    let value = match inline {
        Some(v) => Some(v.to_string()),
        None => {
            *i += 1;
            argv.get(*i).cloned()
        }
    };
    match value {
        Some(v) if !v.is_empty() => Ok(v),
        _ => Err(UsageError(format!("option {name} needs a value"))),
    }
}

pub fn parse_args(argv: &[String]) -> Result<ParseResult, UsageError> {
    let mut positional: Vec<String> = Vec::new();
    let mut json = false;
    let mut out = None;
    let mut sort = None;
    let mut account = None;

    let mut i = 0;
    while i < argv.len() {
        let arg = argv[i].as_str();
        if arg == "--" {
            positional.extend(argv[i + 1..].iter().cloned());
            break;
        }
        if arg == "-h" || arg == "--help" {
            return Ok(ParseResult::Help);
        }
        if arg == "-" || !arg.starts_with('-') {
            positional.push(arg.to_string());
            i += 1;
            continue;
        }
        let (name, inline) = match arg.find('=') {
            Some(eq) => (&arg[..eq], Some(&arg[eq + 1..])),
            None => (arg, None),
        };
        match name {
            "--json" => {
                if inline.is_some() {
                    return Err(UsageError("option --json takes no value".to_string()));
                }
                json = true;
            }
            "--out" => out = Some(value_of(argv, &mut i, name, inline)?),
            "--account" => account = Some(value_of(argv, &mut i, name, inline)?),
            "--sort" => {
                let key = value_of(argv, &mut i, name, inline)?;
                match parse_sort_key(&key) {
                    Some(k) => sort = Some(k),
                    None => {
                        return Err(UsageError(format!("unknown sort key {}", js::quote(&key))))
                    }
                }
            }
            _ => return Err(UsageError(format!("unknown option {name}"))),
        }
        i += 1;
    }

    let mut rest = positional.into_iter();
    let command = match rest.next() {
        None => return Err(UsageError("missing command".to_string())),
        Some(c) => c,
    };
    let command = match parse_command(&command) {
        Some(c) => c,
        None => {
            return Err(UsageError(format!(
                "unknown command {}",
                js::quote(&command)
            )))
        }
    };
    let file = rest.next();
    if let Some(extra) = rest.next() {
        return Err(UsageError(format!(
            "unexpected argument {}",
            js::quote(&extra)
        )));
    }
    if sort.is_some() && command != Command::Balance {
        return Err(UsageError("--sort only works with balance".to_string()));
    }
    Ok(ParseResult::Run(Options {
        command,
        file: file.filter(|f| f != "-"),
        json,
        out,
        sort,
        account,
    }))
}
