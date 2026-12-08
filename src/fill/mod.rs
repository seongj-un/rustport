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
    /// The backend reported a rate limit (429); not retried.
    RateLimited(String),
    /// Any other backend failure; not retried.
    Backend(String),
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::CallLimit(n) => write!(f, "LLM 호출 상한({n}회)에 닿아 멈췄습니다"),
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
/// usage limit).
pub fn is_rate_limit(error: &LlmError) -> bool {
    let text = error.to_string().to_lowercase();
    [
        "429",
        "rate limit",
        "rate_limit",
        "usage limit",
        "too many requests",
    ]
    .iter()
    .any(|w| text.contains(w))
}

/// The model, with the call limit, the recorder and the call log.
pub struct Llm<'a> {
    backend: &'a dyn LlmBackend,
    model: String,
    recorder: Option<ReplayBackend>,
    max_calls: usize,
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
            calls: Vec::new(),
            stopped: None,
        }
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
            system: prompt::SYSTEM.to_string(),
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
                    match recorder.save(&request, &response) {
                        Ok(_) => {}
                        // The same request twice: the first recording answers
                        // both on replay, which is only right when the
                        // answers are the same.
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                            if recorder.recorded_text(&request).as_deref()
                                != Some(response.text.as_str())
                            {
                                let stop = Stop::Backend(
                                    "같은 요청에 녹화와 다른 응답이 와서 녹화로 재현할 수 없습니다(--record-llm은 빈 폴더에 다시 녹화해 주세요)"
                                        .to_string(),
                                );
                                self.stopped = Some(stop.clone());
                                return Err(stop);
                            }
                        }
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
