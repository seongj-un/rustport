use std::cell::RefCell;

use super::*;
use crate::llm::{LlmResponse, LlmUsage};
use crate::text::escape_controls;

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

/// Issue #185: a replay without a recording was reported as a rate limit
/// when the hash of the request or the path held `429`. Only what `claude`
/// said can be a rate limit.
#[test]
fn a_missing_recording_whose_key_holds_429_is_no_rate_limit() {
    let key = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    let missing = || LlmError::ReplayMissing {
        key: key.into(),
        path: format!("replay/429/{key}.json").into(),
        detail: format!("  요청을 남겼습니다: replay/429/{key}.missed.json"),
    };
    // The key holds `4298` and the folder is named `429`.
    assert!(missing().to_string().contains("429"));
    assert!(!is_rate_limit(&missing()));
    let backend = Scripted::new(vec![Err(missing()), Ok("never".into())]);
    let mut llm = Llm::new(&backend, "sonnet", None, 40);
    let stop = llm.ask("fill", None, "p".into()).unwrap_err();
    assert!(matches!(stop, Stop::Backend(_)), "{stop:?}");
    assert!(
        stop.to_string()
            .starts_with("모델 호출이 실패해 멈췄습니다: 녹화된 응답이 없습니다"),
        "{stop}"
    );
    // It stops as a rate limit does: nothing more is asked.
    assert!(matches!(
        llm.ask("fill", None, "p".into()),
        Err(Stop::Backend(_))
    ));
    assert_eq!(backend.seen.borrow().len(), 1);

    // The other sentences of this program are none either, whatever they
    // hold: a path, a time limit, a column of the JSON parser.
    for own in [
        LlmError::ReplayInvalid {
            path: "replay/429.json".into(),
            reason: "429".into(),
        },
        LlmError::Spawn("실행하지 못했습니다: /opt/429/claude: No such file".into()),
        LlmError::Spawn("rate limit".into()),
        LlmError::Timeout(std::time::Duration::from_secs(429)),
        LlmError::BadOutput("expected value at line 1 column 429".into()),
        LlmError::NotSubscription("429".into()),
    ] {
        assert!(!is_rate_limit(&own), "{own}");
    }
    // What `claude` said is one by its words, or by the number on its own.
    let reported = |message: &str| LlmError::Reported {
        subtype: "error".into(),
        message: message.into(),
    };
    let exited = |stderr: &str| LlmError::Exit {
        status: "1".into(),
        stderr: stderr.into(),
    };
    for limit in [
        reported("API Error: 429 rate_limit_error"),
        reported("HTTP 429"),
        reported("(429)"),
        reported("429"),
        reported("failed with 429."),
        reported("429, try again later"),
        // `claude` said it at the start of a line.
        reported(&escape_controls("failed\n429 Too many tokens")),
        exited(&escape_controls("failed\r\n429\nretry later")),
        reported("Rate limit reached"),
        exited("status=429"),
        exited("Too Many Requests"),
        exited("Claude AI usage limit reached"),
    ] {
        assert!(is_rate_limit(&limit), "{limit}");
    }
    // The digits inside a longer number or a name are no status, and
    // neither is the exit status of `claude`.
    for other in [
        reported("request req_01h4299x failed"),
        reported("took 14290 ms"),
        reported("error429"),
        reported(&escape_controls("failed\nn429")),
        reported("429x"),
        reported("used 1,429 tokens"),
        reported("took 0.429 s"),
        reported("version 429.1"),
        reported("limit of requests"),
        exited(""),
        LlmError::Exit {
            status: "429".into(),
            stderr: "killed".into(),
        },
    ] {
        assert!(!is_rate_limit(&other), "{other}");
    }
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
    let outline = prompt::runtime_outline(
        "",
        "export function f(m: Map<string, number>): number {}",
        prompt::NodeUse::default(),
    );
    for name in [
        "pub fn number_to_string(n: f64) -> String;",
        "pub fn console_log(s: &str);",
        "pub struct JsError",
    ] {
        assert!(outline.contains(name), "{name}\n{outline}");
    }
    assert!(!outline.contains("fn decode"), "private items stay out");
    // `NumKey` shows only where the crate uses it: the other prompts, and
    // the recordings keyed by them, stay as they were (issue #94).
    assert!(!outline.contains("NumKey"), "{outline}");
    let keyed = prompt::runtime_outline(
        "pub fn tally(m: &IndexMap<js::NumKey, f64>) -> f64;",
        "",
        prompt::NodeUse::default(),
    );
    assert!(keyed.contains("pub struct NumKey"), "{keyed}");
    assert!(
        keyed.contains("impl NumKey { pub fn new(n: f64) -> NumKey; }"),
        "{keyed}"
    );
    assert!(keyed.contains("SameValueZero"), "{keyed}");
    // A function that keeps a number-keyed Map only in its body (issue
    // #99, Momus's note 3 on PR #98): its signature names no NumKey.
    for ts in [
        "function count(xs: number[]): number {\n  const seen = new Map<number, number>();\n  return seen.size;\n}",
        "let byId: ReadonlyMap< number , string>;",
    ] {
        let shown = prompt::runtime_outline(
            "pub fn count(xs: &[f64]) -> f64;",
            ts,
            prompt::NodeUse::default(),
        );
        assert_eq!(shown, keyed, "{ts}");
    }
    for ts in [
        "const m = new Map<string, number>();",
        "type NumberMap = Map<numbers, T>;",
        "const h = new HashMap<number, T>();",
        "const r: XReadonlyMap<number, T>;",
        "// Map\n",
    ] {
        assert_eq!(
            prompt::runtime_outline("", ts, prompt::NodeUse::default()),
            outline,
            "{ts}"
        );
    }
}

/// Issue #189: only a program where a JSON.parse result becomes one of its
/// object types gets the line on the reader that applies, and with both
/// kinds which type takes which; the runtime's outline never names them, so
/// every other prompt stays as it was.
#[test]
fn typescript_prompts_name_the_json_reader_only_where_json_gets_a_type() {
    use crate::skeleton::{self, Filled};
    let sources = std::collections::BTreeMap::new();
    let first_prompt = |fixture: &str, unseen: Option<bool>| {
        let path = format!("tests/fixtures/ts/{fixture}/ir.json");
        let ir =
            std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
                .unwrap();
        let mut program = crate::ir::Program::from_json(&ir).unwrap();
        for read in &mut program.json_reads {
            read.keys_unseen = unseen.unwrap_or(read.keys_unseen);
        }
        let s = skeleton::generate(&program, fixture);
        let slot = &s.slots[0];
        prompt::fill(&s, &Filled::default(), &slot.module, &sources, &[slot], &[])
    };
    let rule = |unseen: Option<bool>| {
        let prompt = first_prompt("jsonreads", unseen);
        let lines: Vec<&str> = prompt
            .lines()
            .filter(|l| l.contains("js::json_as"))
            .collect();
        assert_eq!(lines.len(), 1, "{prompt}");
        lines[0].to_string()
    };
    let whole = rule(Some(false));
    assert!(
        whole.contains("js::json_as::<T>(js::json_parse(&text)?)"),
        "{whole}"
    );
    assert!(!whole.contains("json_as_declared"), "{whole}");
    let declared = rule(Some(true));
    assert!(
        declared.contains("js::json_as_declared::<T>(js::json_parse(&text)?)"),
        "{declared}"
    );
    assert!(
        !declared.contains("json_as::") && !declared.contains("json_as ends"),
        "{declared}"
    );
    // The types JSON cannot give (`Cart`, `Order`, `Dated`) are in neither.
    let both = rule(None);
    assert!(
        both.contains(
            " For `Page<Todo>`, `Store`, `Todo`, `Todo[]`, `Wood` write js::json_as_declared::<T>(value) instead, with the same signature; js::json_as is for `Shape`, `T`, `{ a, b }` and any type not named here. "
        ),
        "{both}"
    );
    // A text type of the program neither ends the code it is in nor turns
    // the line around.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let ir = std::fs::read_to_string(path.join("tests/fixtures/ts/jsonreads/ir.json")).unwrap();
    let mut program = crate::ir::Program::from_json(&ir).unwrap();
    let text = crate::ir::Type::Literal {
        value: serde_json::json!("a` b\n\u{202e}c"),
    };
    let ty = crate::ir::Type::Record {
        key: Box::new(text),
        value: Box::new(program.json_reads[0].ty.clone()),
    };
    program.json_reads[0].ty = ty;
    program.json_reads[0].keys_unseen = true;
    let s = skeleton::generate(&program, "jsonreads");
    let slot = &s.slots[0];
    let prompt = prompt::fill(&s, &Filled::default(), &slot.module, &sources, &[slot], &[]);
    assert!(
        prompt.contains(r#"`Record<"a\u{60} b\n\u{202e}c", "#),
        "{prompt}"
    );
    // `flow` calls `JSON.parse` and gives the result no type.
    for fixture in ["flow", "types"] {
        assert!(
            !first_prompt(fixture, None).contains("json_as"),
            "{fixture}"
        );
    }
    let outline = prompt::runtime_outline("", "", prompt::NodeUse::default());
    assert!(!outline.contains("json_as") && !outline.contains("json_given"));
}

/// The runtime's locale and date-text functions show only in the prompts
/// whose TypeScript calls what they stand for (issue #183): every other
/// prompt, and the recordings keyed by it, stay as they were.
#[test]
fn locale_and_date_text_functions_show_where_they_are_used() {
    let plain = prompt::runtime_outline("", "const d = new Date(0);", prompt::NodeUse::default());
    let shown = |ts: &str| -> Vec<&str> {
        let outline = prompt::runtime_outline("", ts, prompt::NodeUse::default());
        let found: Vec<&str> = [
            "locale_compare",
            "locale_compare_with",
            "to_locale_string",
            "to_locale_string_with",
            "date_parse",
        ]
        .into_iter()
        .filter(|name| outline.contains(&format!("pub fn {name}(")))
        .collect();
        assert_eq!(found.is_empty(), outline == plain, "{ts}");
        found
    };
    for ts in [
        "",
        "const now = new Date();",
        "new Date( 86400000 )",
        "class Report extends DateRange {} new DateRange(text)",
        "words.sort()",
    ] {
        assert!(shown(ts).is_empty(), "{ts}");
    }
    let compare = ["locale_compare", "locale_compare_with"];
    let format = ["to_locale_string", "to_locale_string_with"];
    assert_eq!(shown("a.localeCompare(b)"), compare);
    assert_eq!(shown("n.toLocaleString()"), format);
    assert_eq!(shown("new Intl.NumberFormat(\"en-US\").format(n)"), format);
    assert_eq!(shown("new Date( text )"), ["date_parse"]);
    assert_eq!(shown("Date.parse(text)"), ["date_parse"]);
    let outline = prompt::runtime_outline("", "a.localeCompare(b)", prompt::NodeUse::default());
    assert!(
        outline.contains("js::ordering(js::locale_compare(a, b))"),
        "{outline}"
    );
}

/// The runtime's `node:path` functions, `cwd` and `homedir` show in every
/// prompt of a program that uses them (issue #266), also for a function that
/// does not say where its `join` is from; all other prompts, and the
/// recordings keyed by them, stay as they were.
#[test]
fn node_paths_show_in_the_prompts_of_a_program_that_uses_them() {
    let body = "function file(name: string): string {\n  return join(dir, name);\n}";
    let plain = prompt::runtime_outline("", body, prompt::NodeUse::default());
    let paths = [
        "path_join",
        "path_normalize",
        "path_resolve",
        "path_relative",
        "path_is_absolute",
        "path_dirname",
        "path_basename",
        "path_basename_without",
        "path_extname",
        "path_parse",
        "path_format",
    ];
    let shown = |sources: &[&str]| -> Vec<&str> {
        let node = prompt::NodeUse::of(sources.iter().copied());
        let outline = prompt::runtime_outline("", body, node);
        let mut found: Vec<&str> = ["cwd", "homedir"]
            .into_iter()
            .chain(paths)
            .filter(|name| outline.contains(&format!("pub fn {name}(")))
            .collect();
        assert_eq!(found.is_empty(), outline == plain, "{sources:?}");
        let has_parts = outline.contains("pub struct PathParts");
        assert_eq!(has_parts, found.contains(&"path_parse"), "{sources:?}");
        assert!(!outline.contains("path_resolve_from"), "{outline}");
        if found.ends_with(&paths) {
            found.truncate(found.len() - paths.len());
            found.push("path");
        }
        found
    };
    for source in [
        "import path from \"node:path\";",
        "import * as path from 'path';",
        "import { join, posix } from \"node:path/posix\";",
        "const path = require(\"path\");",
        "const { join } = await import( 'path' );",
    ] {
        assert_eq!(shown(&["let a = 1;", source]), ["path"], "{source}");
    }
    assert_eq!(shown(&["console.log(process.cwd());"]), ["cwd"]);
    assert_eq!(
        shown(&["import { homedir as home } from \"os\";"]),
        ["homedir"]
    );
    for source in [
        "",
        "function save(path: string): void {}",
        "const o = { \"path\": 1 }; o[\"path\"];",
        "import { x } from \"./path\";",
        "// the \"path\" of a file",
    ] {
        assert!(shown(&[source]).is_empty(), "{source}");
    }
    let outline =
        prompt::runtime_outline("", body, prompt::NodeUse::of(["from \"path\""].into_iter()));
    assert!(outline.contains("`Path::join` keeps `..`"), "{outline}");
}

/// Issue #268: `js::Shown` and `js::format_log` show in every prompt of a
/// program that prints more than one text, and the function that prints is
/// told how Node shows the values; all other prompts, and the recordings
/// keyed by them, stay as they were.
#[test]
fn printed_values_show_in_the_prompts_of_a_program_that_prints_them() {
    use crate::skeleton::{self, Filled};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let program = |fixture: &str| {
        let file = path.join(format!("tests/fixtures/ts/{fixture}/ir.json"));
        crate::ir::Program::from_json(&std::fs::read_to_string(file).unwrap()).unwrap()
    };
    let prompts = |program: &crate::ir::Program| -> Vec<String> {
        let s = skeleton::generate(program, "printed");
        let sources = std::collections::BTreeMap::new();
        let prompt = |slot: &skeleton::Slot| {
            prompt::fill(&s, &Filled::default(), &slot.module, &sources, &[slot], &[])
        };
        s.slots.iter().map(prompt).collect()
    };
    let mut printed = program("jsonreads");
    let shape = |text: &str, shape: &str| crate::ir::PrintedShape {
        text: text.to_string(),
        shape: shape.to_string(),
    };
    assert_eq!(printed.prints[0].line, 105);
    printed.prints[0].shapes = vec![
        shape("todo", "Todo { id: number, note?: string }"),
        shape("say(`a`)\n\u{202e}", "string | undefined"),
    ];
    printed.prints[1].shapes = vec![
        shape("undo", "Todo { id: number, note?: string }"),
        shape("todo", "Todo { id: number, note?: string }"),
    ];
    let hint = "The console calls in lines 105, 106, 107, 108, 109 print something other than one text: write them as js::console_log(&js::format_log(&[..])) (js::console_error for error and warn), one js::Shown for each argument and for each item of `...x`. Node shows `say(\\u{60}a\\u{60})\\n\\u{202e}` as `string | undefined`; `todo`, `undo` as `Todo { id: number, note?: string }`.";
    let all = prompts(&printed);
    for prompt in &all {
        assert!(prompt.contains("pub struct Shown"), "{prompt}");
        assert!(prompt.contains("impl Shown { pub fn array(items: Vec<Shown>) -> Shown; }"));
        assert!(prompt.contains("pub fn format_log(values: &[Shown]) -> String;"));
    }
    let told: Vec<&String> = all.iter().filter(|p| p.contains(hint)).collect();
    assert_eq!(told.len(), 1, "{}", all.join("\n=====\n"));

    let mut silent = printed.clone();
    silent.prints.clear();
    for prompt in prompts(&silent).iter().chain(&prompts(&program("flow"))) {
        assert!(
            !prompt.contains("Shown") && !prompt.contains("format_log"),
            "{prompt}"
        );
    }
}

/// The number-keyed Map lookup over the TypeScript a prompt shows (issue
/// #99), n = 2000 and 4000 functions of near misses (`Map  <  numbers`,
/// `Map<string`) and one hit at the end: 4000 within four times 2000 plus a
/// second.
#[test]
fn the_number_map_lookup_of_2000_functions_runs_in_time() {
    let mut took = Vec::new();
    for n in [2000usize, 4000] {
        let mut ts = String::new();
        for i in 0..n {
            ts.push_str(&format!(
                "function f{i}(): number {{\n  const a = new Map  <  numbers{i}, T>();\n  const b = new Map<string, number>();\n  return a.size + b.size;\n}}\n"
            ));
        }
        ts.push_str("const last = new Map<number, string>();\n");
        let started = std::time::Instant::now();
        let shown = prompt::runtime_outline("", &ts, prompt::NodeUse::default());
        took.push(started.elapsed().as_secs_f64());
        assert!(shown.contains("pub struct NumKey"));
    }
    assert!(
        took[1] < 4.0 * took[0] + 1.0,
        "n=2000 {:.3}s, n=4000 {:.3}s",
        took[0],
        took[1]
    );
}

/// A Python fixture's intermediate representation, with the lines that name
/// the built-in `input` replaced by `inputs`.
fn python_fixture(fixture: &str, inputs: Vec<crate::ir::SourceLine>) -> crate::ir::Program {
    let path = format!("tests/fixtures/py/{fixture}/ir.json");
    let ir = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path));
    let mut program = crate::ir::Program::from_json(&ir.unwrap()).unwrap();
    program.inputs = inputs;
    program
}

fn first_prompt_of(s: &crate::skeleton::Skeleton) -> String {
    let slot = &s.slots[0];
    let sources = std::collections::BTreeMap::new();
    let filled = crate::skeleton::Filled::default();
    prompt::fill(s, &filled, &slot.module, &sources, &[slot], &[])
}

/// The first prompt of a [`python_fixture`].
fn first_python_prompt(fixture: &str, inputs: Vec<crate::ir::SourceLine>) -> String {
    let program = python_fixture(fixture, inputs);
    first_prompt_of(&crate::skeleton::generate(&program, fixture))
}

/// Issue #250: only a program that names the built-in `input` gets the
/// paragraph on `py::input`, right after the runtime's outline, which does
/// not name it. Every other prompt stays as it was.
#[test]
fn python_prompts_name_the_input_helper_only_where_input_is_called() {
    let without = first_python_prompt("commands", Vec::new());
    for text in ["py::input", "fn input("] {
        assert!(!without.contains(text), "{text}");
        assert!(!prompt::runtime_outline_py(&[]).contains(text), "{text}");
    }
    let line = crate::ir::SourceLine {
        file: "main.py".into(),
        line: 3,
    };
    let with = first_python_prompt("commands", vec![line]);
    assert_eq!(with.matches(prompt::PY_INPUT).count(), 1, "{with}");
    assert_eq!(with.replace(prompt::PY_INPUT, ""), without);
    let after = with.split(prompt::PY_INPUT).nth(1).unwrap();
    assert!(after.starts_with("The crate: every module"), "{after}");
}

/// A partial core is refused `py::input`, so its prompt does not offer it,
/// also not when a function of a file it takes from calls `input()`.
#[test]
fn the_prompt_of_a_partial_core_does_not_name_the_input_helper() {
    use crate::partial::{bind_py, core_crate};
    let file = "notes_cli.py".to_string();
    let line = crate::ir::SourceLine {
        file: file.clone(),
        line: 3,
    };
    let program = python_fixture("commands", vec![line]);
    let keep = [(file, ["add_common".to_string()].into())].into();
    let core = core_crate::prune(&program, &keep, &std::collections::BTreeSet::new());
    let core = crate::skeleton::generate_partial(&core, bind_py::CORE_LIB);
    assert_eq!(core.slots[0].ts_name, "add_common");
    let shown = first_prompt_of(&core);
    assert!(!shown.contains("py::input"), "{shown}");
}

/// Issue #188: only a program that may add floats with the built-in `sum`
/// gets the line on `py::sum`; the runtime's outline names neither it nor
/// what `main` calls, so every other prompt stays as it was.
#[test]
fn python_prompts_name_the_sum_helper_only_for_float_sums() {
    let first_prompt = |fixture: &str| first_python_prompt(fixture, Vec::new());
    let with = first_prompt("sums");
    let lines: Vec<usize> = (0..)
        .zip(with.lines())
        .filter(|(_, l)| l.contains("py::sum("))
        .map(|(n, _)| n)
        .collect();
    let at = |text: &str| with.lines().position(|l| l.starts_with(text)).unwrap();
    assert_eq!(lines.len(), 1, "{with}");
    assert!(at("The runtime module `crate::py`") < lines[0]);
    assert!(lines[0] < at("The crate: every module"));
    let without = first_prompt("commands");
    for name in ["py::sum", "fn sum<", "set_python_minor"] {
        assert!(!without.contains(name), "{name}");
        assert!(!prompt::runtime_outline_py(&[]).contains(name), "{name}");
    }
}

#[test]
fn python_prompts_speak_python_and_show_the_py_runtime() {
    use crate::skeleton::{self, Filled};
    let ir = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/py/flow/ir.json"),
    )
    .unwrap();
    let s = skeleton::generate(&crate::ir::Program::from_json(&ir).unwrap(), "flow");
    assert_eq!(prompt::system(&s), prompt::SYSTEM_PY);
    for rule in [
        "CPython (python3)",
        "Do not use std::process at all",
        "py::str(&x)",
        "py::format(&x, spec)",
        "py::floor_div",
        "py::sorted",
        "py::print",
        "e.is_instance(\"X\")",
        "include_str!",
    ] {
        assert!(prompt::SYSTEM_PY.contains(rule), "{rule}");
    }
    assert!(!prompt::SYSTEM_PY.contains("TypeScript"));
    assert!(!prompt::SYSTEM_PY.contains("js::"));

    let outline = prompt::runtime_outline_py(&[]);
    for name in [
        "// crate::py (src/py.rs)",
        "// crate::py::sys",
        "pub fn exit(code: i64) -> !;",
        "// crate::py::csv (src/py/csv.rs)",
        "pub fn format<T: PyFormat + ?Sized>(x: &T, spec: &str) -> Result<String, PyErr>;",
        "impl PyStr for f64 {}",
        "pub enum Num",
        "pub trait PyOrd",
        "pub fn writerow(&mut self, row: &[String]) -> Result<(), PyErr>;",
        "pub struct ArgumentParser",
        // Commands (`add_subparsers`), with how Python's subparsers
        // object maps to the parser.
        "pub struct Subparsers",
        "pub struct SubParser",
        "pub fn add_subparsers(&mut self, spec: Subparsers);",
        "pub fn add_parser(&mut self, name: &str, spec: SubParser) -> &mut ArgumentParser;",
        "pub fn set_default(&mut self, dest: &str, value: impl Into<ArgValue>);",
        "function that takes `sub` takes `&mut ArgumentParser`",
    ] {
        assert!(outline.contains(name), "{name}\n{outline}");
    }
    // The pattern type and the functions of `os.makedirs` (issue #182), of
    // `os.path` and `time.sleep` (issue #256) only for a crate whose
    // functions use them: every other prompt is as it was.
    for module in ["py::pattern", "py::folders", "py::ospath", "py::time"] {
        assert!(!outline.contains(module), "{module}\n{outline}");
    }
    for (hint, module, next, shown, hidden) in [
        (
            "`os.path.exists(p)` is `py::ospath::exists(&p)`",
            "ospath",
            "re",
            &[
                "pub fn exists(path: &str) -> bool;",
                "pub fn join(path: &str, parts: &[&str]) -> String;",
                "pub fn splitext(path: &str) -> (String, String);",
                "// crate::py::ospath::env",
                "pub fn getsize(path: &str) -> Result<i64, PyErr>;",
            ][..],
            "text_of",
        ),
        (
            "`time.sleep(s)` is `py::time::sleep(s)`",
            "time",
            "",
            &[
                "pub fn sleep(seconds: impl Into<Num>) -> Result<(), PyErr>;",
                "// crate::py::time::stdout",
                "pub fn flush();",
            ][..],
            "ospath",
        ),
    ] {
        let with = prompt::runtime_outline_py(&[hint]);
        for name in shown {
            assert!(with.contains(name), "{name}\n{with}");
        }
        assert!(!with.contains(hidden), "{with}");
        // Without its part the outline is the one every other crate gets.
        let at = with.find(&format!("// crate::py::{module} (")).unwrap();
        let end = match next {
            "" => with.len(),
            next => with.find(&format!("// crate::py::{next} (")).unwrap(),
        };
        assert_eq!(format!("{}{}", &with[..at], &with[end..]), outline);
    }
    let folders = prompt::runtime_outline_py(&[
        "`os.makedirs(p)` is `py::folders::rt_makedirs(&p, false, None)`",
    ]);
    assert!(folders.contains("pub fn rt_makedirs(path: &str, exist_ok: bool, mode: Option<u32>) -> Result<(), PyErr>;"), "{folders}");
    assert!(!folders.contains("py::pattern"), "{folders}");
    let with = prompt::runtime_outline_py(&[
        "the static `LINE_RE`: call its methods (`crate::py::pattern`)",
    ]);
    let at = with.find("// crate::py::pattern (").unwrap();
    let end = with.find("// crate::py::re (").unwrap();
    assert_eq!(format!("{}{}", &with[..at], &with[end..]), outline);
    for name in [
        "// crate::py::pattern (src/py/pattern.rs)",
        "pub struct Pattern",
        "pub fn match_(&self, text: &str) -> Option<Match>;",
        "pub fn sub(&self, repl: &str, text: &str, count: i64) -> String;",
        "pub fn group_named(&self, name: &str) -> Option<&str>;",
    ] {
        assert!(with.contains(name), "{name}\n{with}");
    }
    // Private and test-only items stay out.
    assert!(!outline.contains("fn write_stream"), "{outline}");
    assert!(!outline.contains("fn captured"), "{outline}");

    let sources = std::collections::BTreeMap::from([(
        "util.py".to_string(),
        "def total(xs: list[int]) -> int:\n    return sum(xs)\n".to_string(),
    )]);
    let slot = s
        .slots
        .iter()
        .find(|slot| slot.id == "util::total")
        .unwrap();
    let text = prompt::fill(&s, &Filled::default(), "util", &sources, &[slot], &[]);
    assert!(text.contains("Python `util.py`:\n\n```python\n"), "{text}");
    assert!(text.contains("(free function, Python `total`)"), "{text}");
    assert!(!text.contains("TypeScript"), "{text}");
    // The runtime comes first: the same in every prompt of a conversion.
    let runtime = text.find("The runtime module `crate::py`").unwrap();
    let crate_outline = text.find("The crate: every module").unwrap();
    assert!(runtime < crate_outline);
}

/// Issue #169: a local variable is the model's to name. Where the source
/// uses a name the checks refuse wherever it stands, the slot's line says
/// what to write; every other prompt stays as it was (recordings key on
/// the text), and C's `#include` and `extern` are no such names.
#[test]
fn a_slot_with_a_refused_name_is_told_the_name_to_write() {
    let ir = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/py/flow/ir.json"),
    )
    .unwrap();
    let program = crate::ir::Program::from_json(&ir).unwrap();
    let s = crate::skeleton::generate(&program, "flow");
    let mut slot = s.slots[0].clone();
    slot.ts_source = "const included = xs.include2 + $include;".into();
    let plain = prompt::describe_slot(&slot);
    assert!(!plain.contains("may be named"), "{plain}");
    slot.ts_source = "const include = 1, unsafe = include;".into();
    let rule = "No variable, parameter, field or function may be named `unsafe`, `include` in the Rust code: write `unsafe_`, `include_`, as the crate's own names do.";
    assert_eq!(prompt::describe_slot(&slot), format!("{plain} {rule}"));

    let c = "extern int n;\n#include <stdio.h>\n# include \"a.h\"\n";
    assert_eq!(prompt::refused_names(c, "C"), None);
    let told = prompt::refused_names(&format!("{c}int macro = 1;\n"), "C").unwrap();
    assert!(
        told.contains("named `macro` in") && told.contains("write `macro_`,"),
        "{told}"
    );
    assert!(prompt::refused_names("extern := 1", "Go").is_some());
}

/// Issue #157: the crate has the trait of an interface and the `impl` for
/// each class, which call the class's own methods; those are the model's to
/// write, and the `impl` is not.
#[test]
fn a_class_behind_a_trait_is_filled_by_its_own_methods() {
    let method = serde_json::json!({
        "function": {"name": "go", "exported": false, "type_params": [], "params": [],
            "returns": {"kind": "void"}, "generator": false, "is_async": false, "arrow": false,
            "throws": false,
            "snippet": {"span": {"line": 2, "column": 1, "end_line": 2}, "source": "go(): void { this.n += 1; }"}},
        "is_static": false, "private": false, "mutates_this": true,
    });
    let snippet = |line: u32| serde_json::json!({"span": {"line": line, "column": 1, "end_line": line}, "source": "-"});
    let program = serde_json::json!({
        "schema_version": 2, "lang": "typescript", "frontend": "test", "unsupported": [],
        "modules": [{"file": "a.ts", "imports": [], "statements": [], "items": [
            {"item": "interface", "name": "Step", "exported": true, "type_params": [], "fields": [],
             "methods": [method], "objects": {"classes": [{"name": "Job", "file": "a.ts"}], "changed": []},
             "snippet": snippet(1)},
            {"item": "class", "name": "Job", "exported": true, "type_params": [], "extends": null,
             "error_chain": [], "constructor": null, "methods": [method],
             "fields": [{"name": "n", "ty": {"kind": "number"}, "optional": false, "readonly": false,
                "is_static": false, "private": false, "initializer": "0"}],
             "snippet": snippet(2)},
        ]}],
    });
    let program = crate::ir::Program::from_json(&program.to_string()).unwrap();
    let s = crate::skeleton::generate(&program, "demo");
    let wanted = std::collections::BTreeSet::from(["a::Job::go".to_string()]);
    let ask = accept::Ask {
        skeleton: &s,
        default_module: Some("a"),
        wanted: &wanted,
        require_all: true,
    };
    let own = "impl Job {\n    pub fn go(&mut self) {\n        self.n += 1.0;\n    }\n}\n";
    let answer = accept::read(&ask, &format!("```rust\n{own}```\n"));
    let problems: Vec<&str> = answer.problems.iter().map(|p| p.message.as_str()).collect();
    assert_eq!(problems, Vec::<&str>::new());
    let outline = s.outline(&crate::skeleton::Filled::default());
    for expect in [
        "pub trait Step {\n    fn go(&mut self);\n}",
        "`Rc::new(std::cell::RefCell::new(object))`",
        "impl Step for Job {\n    fn go(&mut self) {\n        Job::go(self)\n    }\n}",
        "impl Job { pub fn go(&mut self) { ... } }",
    ] {
        assert!(outline.contains(expect), "{expect}\n{outline}");
    }
    let whole = "impl Step for Job {\n    fn go(&mut self) {\n        Job::go(self)\n    }\n}\n";
    let answer = accept::read(&ask, &format!("```rust\n{own}{whole}```\n"));
    assert_eq!(answer.problems.len(), 1, "the crate has this impl already");
}

/// Issue #146: the line of a function shows its name in the source and, for
/// one without a signature, the types the rules could not map. A newline in
/// either (a method whose string name goes on in the next line after a
/// backslash) made lines of the prompt of its own.
#[test]
fn a_function_is_one_line_of_the_prompt_whatever_its_name_holds() {
    let ir = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/py/flow/ir.json"),
    )
    .unwrap();
    let program = crate::ir::Program::from_json(&ir).unwrap();
    let s = crate::skeleton::generate(&program, "flow");
    let mut slot = s.slots[0].clone();
    slot.name = "run".into();
    slot.ts_name = "run`:\n- `x\u{202e}".into();
    slot.signature = Some("pub fn run()".into());
    let typed = prompt::describe_slot(&slot);
    assert!(
        typed.starts_with("- `pub fn run()` (")
            && typed.contains("TypeScript `run`:\\n- `x\\u{202e}`)"),
        "{typed}"
    );
    slot.signature = None;
    slot.unmapped = Some("매개변수 a: { \"b\nc\": 1 }".into());
    let untyped = prompt::describe_slot(&slot);
    assert!(
        untyped.contains("(매개변수 a: { \"b\\nc\": 1 })"),
        "{untyped}"
    );
    for line in [typed, untyped] {
        assert!(!line.contains(['\n', '\u{202e}']), "{line}");
    }
}
