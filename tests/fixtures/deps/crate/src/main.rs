//! The Rust side of the `jsonsum` test sample: a crate with an allowed
//! dependency (`serde_json`), so a compare runs the lockfile and fetch steps
//! outside the sandbox and the `--frozen` build inside it.

use std::io::Read;
use std::process::ExitCode;

use serde_json::{Value, json};

fn summary(text: &str) -> Option<Value> {
    let order: Value = serde_json::from_str(text).ok()?;
    let mut names = Vec::new();
    let mut total: i64 = 0;
    for item in order.get("items")?.as_array()? {
        names.push(item.get("name")?.as_str()?.to_string());
        total += item.get("qty")?.as_i64()?;
    }
    names.sort();
    Some(json!({ "names": names, "total": total }))
}

fn read_order() -> std::io::Result<String> {
    match std::env::args_os().nth(1) {
        Some(path) => std::fs::read_to_string(path),
        None => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text)?;
            Ok(text)
        }
    }
}

fn main() -> ExitCode {
    match read_order().ok().and_then(|text| summary(&text)) {
        Some(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("error: invalid order");
            ExitCode::from(1)
        }
    }
}
