use std::cell::RefCell;

use super::*;
use crate::llm::{LlmResponse, LlmUsage};

/// Answers from a list, one per request, and keeps the requests.
struct Scripted {
    answers: RefCell<Vec<Result<String, LlmError>>>,
    seen: RefCell<Vec<LlmRequest>>,
}

impl Scripted {
    fn new(answers: Vec<Result<String, LlmError>>) -> Self {
        Scripted {
            answers: RefCell::new(answers.into_iter().rev().collect()),
            seen: RefCell::new(Vec::new()),
        }
    }
}

impl LlmBackend for Scripted {
    fn complete(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        self.seen.borrow_mut().push(request.clone());
        match self.answers.borrow_mut().pop() {
            Some(Ok(text)) => Ok(LlmResponse {
                text,
                usage: Some(LlmUsage {
                    input_tokens: 10,
                    output_tokens: 5,
                    ..LlmUsage::default()
                }),
            }),
            Some(Err(e)) => Err(e),
            None => Err(LlmError::BadOutput("no more answers".into())),
        }
    }
}

#[test]
fn the_call_limit_stops_before_the_backend_is_asked() {
    let backend = Scripted::new(vec![Ok("a".into()), Ok("b".into()), Ok("c".into())]);
    let mut llm = Llm::new(&backend, "sonnet", None, 2);
    assert_eq!(llm.ask("fill", Some("m"), "p1".into()).unwrap(), "a");
    assert_eq!(llm.ask("fill", Some("m"), "p2".into()).unwrap(), "b");
    assert_eq!(
        llm.ask("fill", Some("m"), "p3".into()),
        Err(Stop::CallLimit(2))
    );
    assert_eq!(backend.seen.borrow().len(), 2);
    assert_eq!(llm.usage().input_tokens, 20);
    // The source goes in the prompt; the system prompt is the fixed rules.
    let seen = backend.seen.borrow();
    assert_eq!(seen[0].prompt, "p1");
    assert_eq!(seen[0].system, prompt::SYSTEM);
    assert_eq!(seen[0].model, "sonnet");
}

#[test]
fn a_rate_limit_stops_everything_without_a_retry() {
    let backend = Scripted::new(vec![
        Err(LlmError::Reported {
            subtype: "error".into(),
            message: "API Error: 429 rate_limit_error".into(),
        }),
        Ok("never".into()),
    ]);
    let mut llm = Llm::new(&backend, "sonnet", None, 40);
    let stop = llm.ask("fill", None, "p".into()).unwrap_err();
    assert!(matches!(stop, Stop::RateLimited(_)), "{stop:?}");
    assert!(stop.to_string().contains("429"));
    assert!(matches!(
        llm.ask("fill", None, "p".into()),
        Err(Stop::RateLimited(_))
    ));
    assert_eq!(backend.seen.borrow().len(), 1);
    assert_eq!(llm.calls.len(), 1);
    assert!(!llm.calls[0].ok);
    // Other failures stop too, as backend errors.
    let backend = Scripted::new(vec![Err(LlmError::Timeout(
        std::time::Duration::from_secs(1),
    ))]);
    let mut llm = Llm::new(&backend, "sonnet", None, 40);
    assert!(matches!(
        llm.ask("fill", None, "p".into()),
        Err(Stop::Backend(_))
    ));
    assert!(is_rate_limit(&LlmError::Exit {
        status: "1".into(),
        stderr: "Claude AI usage limit reached".into()
    }));
}

#[test]
fn answers_are_recorded_for_replay() {
    let dir = tempfile::tempdir().unwrap();
    // The same request twice with another answer the second time: both
    // are kept, and replay gives them back in order.
    let backend = Scripted::new(vec![Ok("first".into()), Ok("again".into())]);
    let mut llm = Llm::new(&backend, "sonnet", Some(ReplayBackend::new(dir.path())), 40);
    assert_eq!(llm.ask("fill", None, "same".into()).unwrap(), "first");
    assert_eq!(llm.ask("fill", None, "same".into()).unwrap(), "again");
    assert!(llm.stopped.is_none());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);

    let replay = ReplayBackend::new(dir.path());
    let mut again = Llm::new(&replay, "sonnet", None, 40);
    assert_eq!(again.ask("fill", None, "same".into()).unwrap(), "first");
    assert_eq!(again.ask("fill", None, "same".into()).unwrap(), "again");
}

#[test]
fn the_system_prompt_has_the_include_rule_and_no_code() {
    assert!(prompt::SYSTEM.contains("include_str!"));
    assert!(prompt::SYSTEM.contains("relative string literals"));
    let outline = prompt::runtime_outline();
    for name in [
        "pub fn number_to_string(n: f64) -> String;",
        "pub fn console_log(s: &str);",
        "pub struct JsError",
    ] {
        assert!(outline.contains(name), "{name}\n{outline}");
    }
    assert!(!outline.contains("fn decode"), "private items stay out");
}
