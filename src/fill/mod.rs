//! Filling the skeleton with the model (`docs/convert.md`).
//!
//! - [`Llm`] sends requests under the call limit, records them
//!   (`--record-llm`) and stops on the first failure; a rate limit (429) is
//!   never retried.
//! - [`prompt`] builds the prompts. The TypeScript source goes in the user
//!   prompt, which reaches `claude` on stdin; the system prompt holds only
//!   fixed rules (decision 9).
//! - [`accept`] reads and checks answers.

pub mod accept;
pub mod prompt;
mod runtime_java;

use std::time::Instant;

use serde::Serialize;

use crate::llm::{LlmBackend, LlmError, LlmRequest, LlmUsage, ReplayBackend};

/// Limits of one conversion (decision 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Limits {
    /// Requests to the model.
    pub max_calls: usize,
    /// Times the model is asked again about one function's compile errors.
    pub compile_retries: usize,
    /// Rounds of fixing after failed cases.
    pub fix_rounds: usize,
}

pub const DEFAULT_LIMITS: Limits = Limits {
    max_calls: 40,
    compile_retries: 3,
    fix_rounds: 3,
};

/// Why the conversion stopped asking the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// [`Limits::max_calls`] reached.
    CallLimit(usize),
    /// More modules to fill than [`Limits::max_calls`], so nothing was
    /// asked (issue #416). `instead` says what the user can do.
    TooManyModules {
        modules: usize,
        max_calls: usize,
        instead: &'static str,
    },
    /// The backend reported a rate limit (429); not retried.
    RateLimited(String),
    /// Any other backend failure; not retried.
    Backend(String),
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::CallLimit(n) => write!(f, "LLM 호출 상한({n}회)에 닿아 멈췄습니다"),
            Stop::TooManyModules {
                modules,
                max_calls,
                instead,
            } => write!(
                f,
                "채울 모듈이 {modules}개로 LLM 호출 상한({max_calls}회)보다 많아 모델을 부르지 않고 멈췄습니다(모듈마다 한 번은 물어야 합니다). {instead}"
            ),
            Stop::RateLimited(m) => write!(f, "사용 한도 오류(429)로 멈췄습니다: {m}"),
            Stop::Backend(m) => write!(f, "모델 호출이 실패해 멈췄습니다: {m}"),
        }
    }
}

/// One request, for the report.
#[derive(Debug, Clone, Serialize)]
pub struct CallRecord {
    /// `fill`, `retry`, `compile_fix`, `case_fix`.
    pub purpose: String,
    pub module: Option<String>,
    pub ok: bool,
    pub seconds: f64,
    pub prompt_chars: usize,
    pub answer_chars: usize,
    pub usage: Option<LlmUsage>,
    pub error: Option<String>,
}

/// Whether a backend error is a rate limit (HTTP 429 or the subscription's
/// usage limit). Only what `claude` said can be one: the error result it
/// printed, or its standard error when it ended with an error and without
/// a result. The other errors are sentences of this program (with a path,
/// a time limit or a column of the JSON parser) or the name of a login
/// method; the one for a missing recording holds the hash of the request
/// and a path, where `429` is no status (issue #185).
pub fn is_rate_limit(error: &LlmError) -> bool {
    let said = match error {
        LlmError::Reported { subtype, message } => format!("{subtype} {message}"),
        LlmError::Exit { stderr, .. } => stderr.clone(),
        LlmError::ReplayMissing { .. }
        | LlmError::ReplayInvalid { .. }
        | LlmError::Spawn(_)
        | LlmError::Timeout(_)
        | LlmError::BadOutput(_)
        | LlmError::NotSubscription(_) => return false,
    };
    let said = said.to_lowercase();
    [
        "rate limit",
        "rate_limit",
        "usage limit",
        "too many requests",
    ]
    .iter()
    .any(|w| said.contains(w))
        || names_status_429(&said)
}

/// Whether `text` has `429` as a number of its own: no ASCII letter or
/// digit right before or after it, and no digit joined to it by a `.` or
/// a `,` (`1,429 tokens`, `0.429 s`). `API Error: 429` and `(429)` have
/// it, a request id that holds the digits (`req_01h4299x`) does not. The
/// text is one line with its line breaks written as `\n`, whose `n` is no
/// letter before the number.
fn names_status_429(text: &str) -> bool {
    let joined = |near: Option<char>, beyond: Option<char>| match near {
        Some(c) if c.is_ascii_alphanumeric() => true,
        Some('.' | ',') => beyond.is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    };
    text.match_indices("429").any(|(at, found)| {
        let mut before = text[..at].chars().rev();
        let mut after = text[at + found.len()..].chars();
        let begins_a_line = text[..at].ends_with(r"\n");
        (begins_a_line || !joined(before.next(), before.next()))
            && !joined(after.next(), after.next())
    })
}

/// The model, with the call limit, the recorder and the call log.
pub struct Llm<'a> {
    backend: &'a dyn LlmBackend,
    model: String,
    recorder: Option<ReplayBackend>,
    max_calls: usize,
    /// The fixed system prompt of the source language ([`prompt::system`]).
    system: &'static str,
    pub calls: Vec<CallRecord>,
    /// Set once a call failed: no later call is made.
    pub stopped: Option<Stop>,
}

impl<'a> Llm<'a> {
    pub fn new(
        backend: &'a dyn LlmBackend,
        model: &str,
        recorder: Option<ReplayBackend>,
        max_calls: usize,
    ) -> Self {
        Llm {
            backend,
            model: model.to_string(),
            recorder,
            max_calls,
            system: prompt::SYSTEM,
            calls: Vec::new(),
            stopped: None,
        }
    }

    /// Uses another fixed system prompt (the Python one); TypeScript keeps
    /// [`prompt::SYSTEM`], which recorded replay keys depend on.
    pub fn with_system(mut self, system: &'static str) -> Self {
        self.system = system;
        self
    }

    /// Stops before the first request when `modules`, the modules that
    /// each take a request of their own, are more than the call limit
    /// (issue #416): the run could not end, and every call would be spent
    /// on it. As many modules as calls go on, though an answer that has to
    /// be asked for again then reaches the limit.
    pub fn expect_modules(&mut self, modules: usize, instead: &'static str) -> Result<(), Stop> {
        if modules <= self.max_calls {
            return Ok(());
        }
        let stop = Stop::TooManyModules {
            modules,
            max_calls: self.max_calls,
            instead,
        };
        self.stopped = Some(stop.clone());
        Err(stop)
    }

    /// Sends one prompt (with the fixed system prompt) and returns the
    /// answer text.
    pub fn ask(
        &mut self,
        purpose: &str,
        module: Option<&str>,
        prompt: String,
    ) -> Result<String, Stop> {
        if let Some(stop) = &self.stopped {
            return Err(stop.clone());
        }
        if self.calls.len() >= self.max_calls {
            let stop = Stop::CallLimit(self.max_calls);
            self.stopped = Some(stop.clone());
            return Err(stop);
        }
        let request = LlmRequest {
            system: self.system.to_string(),
            prompt,
            model: self.model.clone(),
        };
        let started = Instant::now();
        let result = self.backend.complete(&request);
        let mut record = CallRecord {
            purpose: purpose.to_string(),
            module: module.map(str::to_string),
            ok: result.is_ok(),
            seconds: (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
            prompt_chars: request.prompt.chars().count(),
            answer_chars: 0,
            usage: None,
            error: None,
        };
        match result {
            Ok(response) => {
                record.answer_chars = response.text.chars().count();
                record.usage = response.usage;
                self.calls.push(record);
                if let Some(recorder) = &self.recorder {
                    // The same request again is saved as its next file
                    // (`<key>-2.json`), so replay answers it the same way.
                    match recorder.save(&request, &response) {
                        Ok(_) => {}
                        Err(e) => {
                            let stop = Stop::Backend(format!("녹화를 저장하지 못했습니다: {e}"));
                            self.stopped = Some(stop.clone());
                            return Err(stop);
                        }
                    }
                }
                Ok(response.text)
            }
            Err(e) => {
                let stop = if is_rate_limit(&e) {
                    Stop::RateLimited(e.to_string())
                } else {
                    Stop::Backend(e.to_string())
                };
                record.error = Some(e.to_string());
                self.calls.push(record);
                self.stopped = Some(stop.clone());
                Err(stop)
            }
        }
    }

    /// Token counts summed over the calls that reported them.
    pub fn usage(&self) -> LlmUsage {
        let mut total = LlmUsage::default();
        for usage in self.calls.iter().filter_map(|c| c.usage) {
            total.input_tokens += usage.input_tokens;
            total.output_tokens += usage.output_tokens;
            total.cache_creation_input_tokens += usage.cache_creation_input_tokens;
            total.cache_read_input_tokens += usage.cache_read_input_tokens;
        }
        total
    }
}

#[cfg(test)]
mod tests;
