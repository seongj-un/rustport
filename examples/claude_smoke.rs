//! One real request through the `claude` CLI on this server's subscription:
//!
//! ```sh
//! cargo run --example claude_smoke -- [model]   # default model: haiku
//! ```
//!
//! It sends "Reply with exactly: OK" once and prints the answer and usage.
//! Tests and CI never run it; every bot on the server shares the same
//! subscription limit, so run it by hand only when the backend changed.

use std::process::ExitCode;

use rustport::llm::{ClaudeCliBackend, LlmBackend, LlmRequest};

fn main() -> ExitCode {
    let model = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "haiku".to_string());
    let request = LlmRequest {
        system: "You are a connectivity check. Follow the user's instruction exactly.".to_string(),
        prompt: "Reply with exactly: OK".to_string(),
        model,
    };
    match ClaudeCliBackend::new().complete(&request) {
        Ok(response) => {
            println!("text: {:?}", response.text);
            println!("usage: {:?}", response.usage);
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
