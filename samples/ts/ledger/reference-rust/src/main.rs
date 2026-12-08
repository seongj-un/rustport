//! Entry point: argument handling, file I/O and exit codes.

mod cli;
mod js;
mod ledger;
mod report;

use std::io::{self, Read, Write};
use std::{env, fs, process};

use cli::{Command, Options, ParseResult, SortKey};
use js::Json;
use ledger::{Ledger, LedgerError};

/// `readFileSync(file ?? 0, "utf8")`: invalid UTF-8 becomes U+FFFD.
fn read_input(file: Option<&str>) -> Result<String, LedgerError> {
    let bytes = match file {
        Some(path) => fs::read(path),
        None => {
            let mut buf = Vec::new();
            io::stdin().read_to_end(&mut buf).map(|_| buf)
        }
    };
    match bytes {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(_) => Err(LedgerError::new(format!(
            "cannot read {}",
            file.unwrap_or("standard input")
        ))),
    }
}

fn write_output(path: &str, content: &str) -> Result<(), LedgerError> {
    fs::write(path, content).map_err(|_| LedgerError::new(format!("cannot write {path}")))
}

fn run(options: &Options) -> Result<String, LedgerError> {
    let ledger = Ledger::parse(&read_input(options.file.as_deref())?)?;
    let only = options.account.as_deref();
    let summary = report::build_summary(&ledger, options.sort.unwrap_or(SortKey::Name), only)?;
    let output = match options.command {
        Command::Balance if options.json => report::to_json(&summary.to_json()),
        Command::Balance => report::render_balances(&summary),
        Command::Register => {
            let rows = report::register_rows(&ledger, only);
            if options.json {
                report::to_json(&Json::Arr(
                    rows.iter().map(report::register_entry).collect(),
                ))
            } else {
                report::render_register(&rows)
            }
        }
    };
    if let Some(out) = &options.out {
        write_output(out, &report::to_json(&summary.to_json()))?;
    }
    Ok(output)
}

fn real_main(argv: &[String]) -> i32 {
    let options = match cli::parse_args(argv) {
        Ok(ParseResult::Help) => {
            let _ = io::stdout().write_all(cli::HELP.as_bytes());
            return 0;
        }
        Ok(ParseResult::Run(options)) => options,
        Err(err) => {
            let _ = writeln!(io::stderr(), "ledger: {} (see --help)", err.0);
            return 2;
        }
    };
    match run(&options) {
        Ok(output) => {
            let _ = io::stdout().write_all(output.as_bytes());
            if let Some(out) = &options.out {
                let _ = writeln!(io::stderr(), "ledger: wrote {out}");
            }
            0
        }
        Err(err) => {
            let _ = writeln!(io::stderr(), "ledger: {}", err.0);
            1
        }
    }
}

fn main() {
    let argv: Vec<String> = env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let code = real_main(&argv);
    let _ = io::stdout().flush();
    process::exit(code);
}
