//! Stage 5A-ts (docs/partial.md "TypeScript"): `suggest`, `convert
//! --partial` and `compare --partial` on the namematch sample with its
//! hand-written reference core, the boundary values and the verdicts on
//! the edge fixture, what they refuse, and the worst shapes of 2000 read
//! in time. No model call.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use common::*;
use serde_json::Value;

fn namematch() -> PathBuf {
    repo().join("samples/ts/namematch")
}

fn edge() -> PathBuf {
    repo().join("tests/fixtures/ts/edge")
}

fn run_json(out: &std::process::Output, what: &str) -> Value {
    assert_eq!(
        out.status.code(),
        Some(0),
        "{what}:\n{}{}",
        stdout_text(out),
        stderr_text(out)
    );
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{what}: {e}\n{}", stdout_text(out)))
}

/// `rustport suggest <project> --json`, the JSON file kept out of the
/// repository.
fn suggest(project: &Path, out_dir: &Path) -> Value {
    let out = rustport()
        .arg("suggest")
        .arg(project)
        .arg("--out")
        .arg(out_dir.join("suggest.json"))
        .arg("--json")
        .output()
        .unwrap();
    run_json(&out, &format!("suggest {}", project.display()))
}

fn entry<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .chain(report["excluded"].as_array().unwrap())
        .find(|e| e["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not in the report"))
}

fn codes(entry: &Value) -> Vec<String> {
    entry["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["code"].as_str().unwrap().to_string())
        .collect()
}

fn details(entry: &Value) -> String {
    entry["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["detail"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join("; ")
}

fn convert(project: &Path, selection: &Path, out_dir: &Path) -> std::process::Output {
    rustport()
        .arg("convert")
        .arg(project)
        .arg("--partial")
        .arg(selection)
        .arg("--skeleton-only")
        .arg("--out")
        .arg(out_dir)
        .arg("--target-dir")
        .arg(shared_target("partial-ts"))
        .output()
        .unwrap()
}

fn compare(sample: &Path, out_dir: &Path) -> std::process::Output {
    rustport()
        .arg("compare")
        .arg(sample)
        .arg("--partial")
        .arg(out_dir)
        .arg("--json")
        .arg("--target-dir")
        .arg(shared_target("partial-ts"))
        .output()
        .unwrap()
}

/// A copy of `from` at `to`.
fn copy_tree(from: &Path, to: &Path) {
    for (rel, bytes) in tree(from) {
        let path = to.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

/// What `measure` gives, the seconds of a small and of a large shape. When
/// the large one is past `times` the small one plus `more` seconds, both are
/// timed again, up to three times, and the fastest of each counts: a CI
/// runner timed 2.37 s and 8.68 s where a quiet one times 1.3 s and 2.0 s,
/// and a rule that grows faster stays past the bound however often it runs.
fn timed(times: f64, more: f64, mut measure: impl FnMut() -> Vec<f64>) -> Vec<f64> {
    let mut fastest = measure();
    for _ in 0..3 {
        if fastest[1] < times * fastest[0] + more {
            break;
        }
        for (best, again) in fastest.iter_mut().zip(measure()) {
            *best = best.min(again);
        }
    }
    fastest
}

/// The profile puts the matching core in the top three; the framework
/// layer, the I/O and the entry file each say why they stay. Which of the
/// core is third depends on the machine (issue #123): `similarity`, or
/// `distance` it calls. The boundary costs a call of `similarity` 1.66 µs
/// (its values and strings counted), about what the call takes: timed
/// below that (0.5 µs on a fast machine), or above it by less than the
/// profile can tell, its score is no gain, and only then may a function
/// outside the core be third.
#[test]
fn suggest_puts_the_ts_core_in_the_top_three() {
    let dir = tempfile::tempdir().unwrap();
    let report = suggest(&namematch(), dir.path());
    assert_eq!(report["lang"], "ts");
    assert!(report["boundary_cost_us"].as_f64().unwrap() > 0.0);
    assert_eq!(report["profiled_cases"], 14, "{report}");
    let candidates = report["candidates"].as_array().unwrap();
    let top: Vec<&str> = candidates
        .iter()
        .take(3)
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert!(top.contains(&"matchcore.ts:matchAll"), "{top:?}");
    assert!(top.contains(&"matchcore.ts:rank"), "{top:?}");
    let similarity = entry(&report, "matchcore.ts:similarity");
    // Its time is some 500 samples of 100 µs, which are off by about the
    // root of their number, 4%. A CI run timed 1.667 µs a call and gave it
    // a score of 0.1 ms of 51 ms, behind a function outside the core.
    let total = similarity["profile"]["total_s"].as_f64().unwrap();
    let score = similarity["score_s"].as_f64().unwrap();
    assert!(
        top.iter().all(|id| id.starts_with("matchcore.ts:")) || score <= 0.04 * total,
        "{top:?} {similarity}"
    );
    // Not because the boundary is counted too high.
    let calls = similarity["profile"]["calls"].as_f64().unwrap();
    let boundary = similarity["boundary_s"].as_f64().unwrap();
    assert!(boundary / calls < 2e-6, "{similarity}");
    // The bundle in source order.
    let rank = entry(&report, "matchcore.ts:rank");
    assert_eq!(
        rank["bundle"],
        serde_json::json!([
            "matchcore.ts:fold",
            "matchcore.ts:distance",
            "matchcore.ts:similarity"
        ])
    );
    assert!(rank["profile"]["calls"].as_u64().unwrap() >= 60, "{rank}");
    // `summarize` is a short loop (0.3 µs) over a Map of Match objects:
    // reading them costs the boundary about 100 µs a call, counted with the
    // values and properties and taken off its score (issue #94). Its own
    // time is sampled from 7 calls, and a sample has put it above the
    // boundary on a busy machine (PR #100), so the sign is not asserted.
    let summarize = entry(&report, "matchcore.ts:summarize");
    let calls = summarize["profile"]["calls"].as_f64().unwrap();
    let boundary = summarize["boundary_s"].as_f64().unwrap();
    assert!(boundary / calls > 50e-6, "{summarize}");
    let total = summarize["profile"]["total_s"].as_f64().unwrap();
    let score = summarize["score_s"].as_f64().unwrap();
    assert!((score - (total - boundary)).abs() < 1e-9, "{summarize}");
    assert!(codes(entry(&report, "store.ts:readLines")).contains(&"io".to_string()));
    assert!(codes(entry(&report, "main.ts:main")).contains(&"entry_script".to_string()));
    assert!(codes(entry(&report, "minihttp.ts:Router.handle")).contains(&"method".to_string()));
    let limit_of = entry(&report, "handlers.ts:limitOf");
    assert!(
        details(limit_of).contains("클래스 Request"),
        "{}",
        details(limit_of)
    );
}

/// The reference selection converted (skeleton), its core filled with
/// `reference-partial/core/src/matchcore.rs`, then compared: every case
/// passes, the RangeError calls go back with the original's name and
/// message, and the function comparison finds no difference. The folder's
/// linked copy is not what runs; a changed bind crate or build script,
/// `unsafe` in the core or a plan the rules would not write stops before
/// the build.
#[test]
fn the_reference_ts_partial_conversion_passes_every_case() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let before = tree(&namematch());
    let out = convert(
        &namematch(),
        &namematch().join("reference-partial/rustport-partial.toml"),
        &out_dir,
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    for part in [
        "core/src/lib.rs",
        "core/src/matchcore.rs",
        "bind/Cargo.toml",
        "bind/Cargo.lock",
        "bind/build.rs",
        "bind/src/conv.rs",
        "bind/src/lib.rs",
        "ts/matchcore.ts",
        "ts/__rustport_link.cjs",
        "ts/__rustport_link.d.cts",
        "rustport-partial.json",
        "rustport-partial.toml",
    ] {
        assert!(out_dir.join(part).is_file(), "{part}");
    }
    let linked = fs::read_to_string(out_dir.join("ts/matchcore.ts")).unwrap();
    // The declaration and its types stay; the body calls the addon.
    assert!(linked.starts_with("import * as __rp_link_ns from \"./__rustport_link.cjs\";"));
    assert!(linked.contains(
        "export function rank(catalog: string[], query: string, limit: number): Match[] {\n  const __rp_link = (__rp_link_ns as any).default ?? __rp_link_ns;\n  const __rp_answer = __rp_link.ext.f1(catalog, query, limit);"
    ));
    assert!(linked.contains(
        "function __rustport_orig_rank(catalog: string[], query: string, limit: number): Match[] {"
    ));
    let plan: Value =
        serde_json::from_slice(&fs::read(out_dir.join("rustport-partial.json")).unwrap()).unwrap();
    assert_eq!(plan["lang"], "ts");
    assert_eq!(
        plan["bundle"],
        serde_json::json!([
            "matchcore.ts:distance",
            "matchcore.ts:fold",
            "matchcore.ts:matchAll",
            "matchcore.ts:rank",
            "matchcore.ts:similarity",
            "matchcore.ts:summarize"
        ])
    );
    fs::copy(
        namematch().join("reference-partial/core/src/matchcore.rs"),
        out_dir.join("core/src/matchcore.rs"),
    )
    .unwrap();
    fs::write(
        out_dir.join("ts/main.ts"),
        "throw new Error('the folder copy ran');\n",
    )
    .unwrap();

    let out = compare(&namematch(), &out_dir);
    let report = run_json(&out, "compare --partial");
    let cases = report["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 14);
    assert_eq!(report["passed"], 14, "{report}");
    assert_eq!(
        report["fallback_reasons"],
        serde_json::json!({"exception": 3})
    );
    assert_eq!(report["core_failed"], serde_json::json!({}), "{report}");
    assert!(cases.iter().all(|c| c["judged"] == true), "{report}");
    let case = |name: &str| cases.iter().find(|c| c["name"] == name).unwrap();
    assert_eq!(
        case("fractional-limit")["fallbacks"],
        serde_json::json!({"matchcore.ts:matchAll": {"exception": 1}, "matchcore.ts:rank": {"exception": 1}})
    );
    let functions = report["functions"].as_object().unwrap();
    assert_eq!(functions.len(), 3);
    for (id, f) in functions {
        assert_eq!(f["different"], 0, "{id}: {f}");
        assert_eq!(f["core_failed"], 0, "{id}: {f}");
        assert_eq!(f["args_changed"], 0, "{id}: {f}");
        assert_eq!(f["unusable"], 0, "{id}: {f}");
        assert!(f["same"].as_u64().unwrap() > 0, "{id}: {f}");
        assert!(f["bench"]["rust_us"].as_f64().unwrap() > 0.0, "{id}: {f}");
    }
    assert!(report["boundary_us"].as_f64().unwrap() > 0.0, "{report}");
    assert_eq!(report["unrecorded_cases"], serde_json::json!([]));
    assert_eq!(report["unchecked_functions"], serde_json::json!([]));

    // Refused before the build: a bind file the rules did not write, the
    // build script changed (it runs at build time), `unsafe` in the core,
    // a plan naming another core path.
    let refused = |what: &str, expect: &str| {
        let out = compare(&namematch(), &out_dir);
        assert_eq!(out.status.code(), Some(1), "{what}: {}", stdout_text(&out));
        assert!(
            stderr_text(&out).contains(expect),
            "{what}: {}",
            stderr_text(&out)
        );
    };
    let build_rs = out_dir.join("bind/build.rs");
    let kept = fs::read_to_string(&build_rs).unwrap();
    fs::write(&build_rs, format!("{kept}// changed\n")).unwrap();
    refused("build.rs", "bind 크레이트가 규칙의 템플릿과 다릅니다");
    fs::write(&build_rs, kept).unwrap();
    let core = out_dir.join("core/src/matchcore.rs");
    let kept = fs::read_to_string(&core).unwrap();
    fs::write(
        &core,
        format!("{kept}\npub fn peek() -> u8 {{ unsafe {{ *(&0u8 as *const u8) }} }}\n"),
    )
    .unwrap();
    refused("unsafe", "core");
    fs::write(&core, kept).unwrap();
    let plan_path = out_dir.join("rustport-partial.json");
    let kept = fs::read_to_string(&plan_path).unwrap();
    fs::write(
        &plan_path,
        kept.replace(
            "partial_core::matchcore::rank",
            "partial_core::matchcore::fold",
        ),
    )
    .unwrap();
    refused("plan", "rustport-partial.json");
    fs::write(&plan_path, kept).unwrap();
    assert_eq!(tree(&namematch()), before, "the sample changed");
}

/// The edge fixture's core, by hand: the rules' header (the structs) and
/// these bodies. `message` is the RangeError's message (a wrong one makes
/// the core fail on the calls that throw).
fn edge_core(skeleton: &str, message: &str) -> String {
    let at = skeleton
        .find("\npub fn ")
        .expect("a function in the skeleton");
    let mut text = skeleton[..at].to_string();
    text.push_str(&format!(
        r#"
pub fn same(x: f64) -> f64 {{
    x
}}

pub fn mark(s: &str) -> String {{
    format!("{{s}}!")
}}

pub fn shift(p: &Point, by: Option<f64>) -> Point {{
    let d = by.unwrap_or(1.0);
    Point {{
        x: p.x + d,
        y: p.y.map(|y| y + d),
        label: p.label.clone(),
    }}
}}

pub fn sums(m: &IndexMap<String, Vec<f64>>) -> IndexMap<String, f64> {{
    m.iter()
        .map(|(k, xs)| (k.clone(), xs.iter().fold(0.0, |t, x| t + x)))
        .collect()
}}

pub fn check(name: &str) -> Result<bool, Exception> {{
    let units = name.encode_utf16().count();
    if units == 0 {{
        return Err(js::JsError::new("RangeError", "{message}").into());
    }}
    Ok(units > 3)
}}

pub fn reorder(p: &Point) -> Point {{
    Point {{
        x: p.x,
        y: None,
        label: p.label.clone(),
    }}
}}

pub fn total(xs: &[f64]) -> f64 {{
    xs.iter().fold(0.0, |t, x| t + x)
}}

pub fn keyed(m: &IndexMap<js::NumKey, String>) -> IndexMap<js::NumKey, String> {{
    let mut out = IndexMap::new();
    for (k, v) in m {{
        out.insert(*k, format!("{{v}}@{{}}", js::number_to_string(k.value())));
    }}
    let again = out.contains_key(&js::NumKey::new(0.0));
    out.insert(
        js::NumKey::new(-0.0),
        if again {{ "zero again" }} else {{ "zero" }}.to_string(),
    );
    out
}}
"#
    ));
    text
}

/// The edge fixture with a case that ends with `process.abort()` and a
/// case passing `total` an array of length 2^32-1 with no item but a
/// getter at index 0 that throws a TypeError (the original's `for .. of`
/// reads it at once). `edge.ts` prints a line when it is imported, as the
/// function comparison imports it.
fn edge_with_abort(dir: &Path) -> PathBuf {
    let sample = dir.join("edge");
    copy_tree(&edge(), &sample);
    let module = sample.join("src/edge.ts");
    let text = fs::read_to_string(&module).unwrap();
    write(&module, &format!("console.log(\"edge loaded\");\n{text}"));
    write(
        &sample.join("cases/abort/case.toml"),
        "args = [\"abort\"]\n",
    );
    write(&sample.join("cases/huge/case.toml"), "args = [\"huge\"]\n");
    let main = sample.join("src/main.ts");
    let text = fs::read_to_string(&main).unwrap();
    let branch = "} else if (mode === \"order\") {";
    assert_eq!(text.matches(branch).count(), 1);
    write(
        &main,
        &text.replace(
            branch,
            &format!("}} else if (mode === \"huge\") {{\n  const huge: number[] = [];\n  huge.length = 2 ** 32 - 1;\n  Object.defineProperty(huge, 0, {{\n    get: () => {{\n      throw new TypeError(\"hole\");\n    }},\n  }});\n  console.log(`total ${{attempt(() => String(total(huge)))}}`);\n{branch}"),
        ),
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    sample
}

/// Edge values cross bit for bit (-0, NaN, integers past 2^53, a
/// subnormal), and so do number keys of a Map, compared as `Map` does
/// (-0 is +0, NaN is one key) in insertion order; a lone surrogate, an
/// object with another property, a class instance, a map whose key is not
/// the declared kind and an array with a hole go back to
/// the original without failing the core, the RangeError's name and
/// message match, and the program replacing the globals the linking code
/// uses changes nothing. A case ending with `process.abort()` writes no
/// record and fails closed, and so does an object the original builds in
/// another order than declared. A core whose RangeError says something
/// else fails every call that throws, though the output is the
/// original's.
#[test]
fn the_ts_boundary_keeps_values_and_judges_each_call() {
    let dir = tempfile::tempdir().unwrap();
    let sample = edge_with_abort(dir.path());
    let selection = dir.path().join("selection.toml");
    write(
        &selection,
        "functions = [\"edge.ts:same\", \"edge.ts:mark\", \"edge.ts:shift\", \"edge.ts:sums\", \"edge.ts:check\", \"edge.ts:reorder\", \"edge.ts:total\", \"edge.ts:keyed\"]\n",
    );
    let out_dir = dir.path().join("out");
    let out = convert(&sample, &selection, &out_dir);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    let core_path = out_dir.join("core/src/edge.rs");
    let skeleton = fs::read_to_string(&core_path).unwrap();
    fs::write(&core_path, edge_core(&skeleton, "empty name")).unwrap();

    let out = compare(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stderr_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let cases = report["cases"].as_array().unwrap();
    let case = |name: &str| cases.iter().find(|c| c["name"] == name).unwrap().clone();
    for name in ["plain", "tamper", "many"] {
        assert_eq!(case(name)["status"], "pass", "{}", case(name));
    }
    // What went back, by function: none is the core's fault. `shift`: an
    // undeclared property, a class instance, a proxy, a getter, a symbol
    // property (an object with a null prototype crosses). `keyed`: the map
    // with a string key (the number keys crossed).
    let plain = case("plain");
    assert_eq!(
        plain["fallbacks"],
        serde_json::json!({
            "edge.ts:check": {"exception": 1},
            "edge.ts:keyed": {"type": 1},
            "edge.ts:mark": {"surrogate": 2},
            "edge.ts:shift": {"type": 5},
            "edge.ts:sums": {"type": 2}
        }),
        "{plain}"
    );
    let keyed = &report["functions"]["edge.ts:keyed"];
    assert!(keyed["calls"].as_u64().unwrap() >= 3, "{keyed}");
    assert_eq!(keyed["same"], keyed["calls"], "{keyed}");
    assert_eq!(case("tamper")["fallbacks"], plain["fallbacks"]);
    assert_eq!(report["core_failed"], serde_json::json!({}), "{report}");
    // An array of length 2^32-1 goes back to the original (its TypeError)
    // instead of reserving 34 GB and aborting the process.
    let huge = case("huge");
    assert_eq!(huge["status"], "pass", "{huge}");
    assert_eq!(
        huge["fallbacks"]["edge.ts:total"],
        serde_json::json!({"type": 1}),
        "{huge}"
    );
    // No exit event, no record: the case fails, and its calls were not
    // compared.
    let abort = case("abort");
    assert_eq!(abort["status"], "fail", "{abort}");
    assert_eq!(abort["judged"], false);
    assert!(
        abort["mismatches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.as_str().unwrap().starts_with("판정하지 못함")),
        "{abort}"
    );
    assert_eq!(report["unrecorded_cases"], serde_json::json!(["abort"]));
    // The core makes its objects in the declared order; an original that
    // builds one in another order shows it (`Object.keys`), and both the
    // case and the function comparison fail.
    let order = case("order");
    assert_eq!(order["status"], "fail", "{order}");
    assert!(
        order["mismatches"][0]
            .as_str()
            .unwrap()
            .contains("keys=label,x"),
        "{order}"
    );
    let functions = report["functions"].as_object().unwrap();
    let reorder = &functions["edge.ts:reorder"];
    assert_eq!(reorder["different"], 1, "{reorder}");
    assert_eq!(
        reorder["core_failed_kinds"],
        serde_json::json!({"value": 1}),
        "{reorder}"
    );
    for (id, f) in functions {
        if id != "edge.ts:reorder" {
            assert_eq!(f["different"], 0, "{id}: {f}");
            assert_eq!(f["core_failed"], 0, "{id}: {f}");
        }
    }
    // `plain` and `tamper` make the same calls: two lone surrogates each.
    assert_eq!(
        functions["edge.ts:mark"]["fallbacks"],
        serde_json::json!({"surrogate": 4})
    );

    // A core with another message: the output is still the original's,
    // the linking code and the comparison fail the core.
    fs::write(&core_path, edge_core(&skeleton, "empty")).unwrap();
    let out = compare(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        report["core_failed"],
        serde_json::json!({"exception-message": 2}),
        "{report}"
    );
    let cases = report["cases"].as_array().unwrap();
    let plain = cases.iter().find(|c| c["name"] == "plain").unwrap();
    assert_eq!(plain["status"], "fail", "{plain}");
    let check = &report["functions"]["edge.ts:check"];
    assert_eq!(check["different"], 0, "{check}");
    assert_eq!(
        check["core_failed_kinds"],
        serde_json::json!({"exception-message": 2}),
        "{check}"
    );
}

/// Review of PR #140, as in Python: a chosen function compared on no call
/// fails the comparison, saying why: `size` is given only
/// strings with a lone surrogate (they go back to the original), `far`
/// only a class instance (not recorded). The core is still `todo!()` and
/// every case passes. One comparable call (the case `plain`) is enough
/// for the right core to pass.
#[test]
fn a_ts_function_compared_on_no_call_fails_the_comparison() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("lone");
    write(
        &sample.join("sample.toml"),
        "name = \"lone\"\nlang = \"ts\"\ndescription = \"test\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"lone\"\n",
    );
    write(
        &sample.join("src/calc.ts"),
        "export interface Point {\n  x: number;\n}\n\nexport function size(s: string): number {\n  return s.length * 2;\n}\n\nexport function far(p: Point): number {\n  return p.x + 1;\n}\n",
    );
    write(
        &sample.join("src/main.ts"),
        "import { far, size } from \"./calc.ts\";\n\nclass Spot {\n  x = 3;\n}\n\nconsole.log(size(\"a\\ud800\"), far(new Spot()));\nif (process.argv.length > 2) {\n  console.log(size(\"abc\"), far({ x: 4 }));\n}\n",
    );
    write(&sample.join("cases/lone/case.toml"), "args = []\n");
    let selection = dir.path().join("selection.toml");
    write(
        &selection,
        "functions = [\"calc.ts:size\", \"calc.ts:far\"]\n",
    );
    let prepare = |out_dir: &Path| {
        let recorded = rustport().arg("record").arg(&sample).output().unwrap();
        for out in [recorded, convert(&sample, &selection, out_dir)] {
            assert_eq!(
                out.status.code(),
                Some(0),
                "{}{}",
                stdout_text(&out),
                stderr_text(&out)
            );
        }
    };
    let out_dir = dir.path().join("out");
    prepare(&out_dir);
    let out = compare(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["passed"], 1, "{report}");
    assert_eq!(
        report["unchecked_reasons"],
        serde_json::json!({
            "calc.ts:far": "모든 호출이 비교할 수 없는 것입니다: 인자나 결과를 기록할 수 없는 호출 1개",
            "calc.ts:size": "모든 호출이 비교할 수 없는 것입니다: core가 값을 돌려주지 않고 원본으로 되돌아간 호출(surrogate 1)",
        }),
        "{report}"
    );

    write(
        &sample.join("cases/plain/case.toml"),
        "args = [\"plain\"]\n",
    );
    let out_dir = dir.path().join("out2");
    prepare(&out_dir);
    let core = out_dir.join("core/src/calc.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    let mut filled = String::new();
    for (i, part) in skeleton.split("todo!()").enumerate() {
        if i > 0 {
            filled.push_str(
                if filled.trim_end().ends_with("fn size(s: &str) -> f64 {") {
                    "s.encode_utf16().count() as f64 * 2.0"
                } else {
                    "p.x + 1.0"
                },
            );
        }
        filled.push_str(part);
    }
    fs::write(&core, filled).unwrap();
    let out = compare(&sample, &out_dir);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["unchecked_functions"], serde_json::json!([]));
    for id in ["calc.ts:size", "calc.ts:far"] {
        assert_eq!(report["functions"][id]["compared"], 1, "{id}: {report}");
    }
}

/// The map keyed by numbers crosses (`js::NumKey`, issue #94): its
/// function is a candidate, though one call passed a string key; the many
/// calls of `many` are checked until the hooks' limit, and say so.
#[test]
fn ts_suggest_takes_number_keys_and_bounds_the_argument_check() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let report = suggest(&edge(), dir.path());
    assert!(started.elapsed().as_secs() < 120, "{:?}", started.elapsed());
    let keyed = entry(&report, "edge.ts:keyed");
    assert!(codes(keyed).is_empty(), "{keyed}");
    assert_eq!(report["partly_checked_cases"], serde_json::json!(["many"]));
    let total = entry(&report, "edge.ts:total");
    assert!(codes(total).is_empty(), "{total}");
    assert_eq!(total["profile"]["calls"], 2000, "{total}");
    // Changed through what `Object.freeze` hands back: only the run-time
    // comparison sees it.
    let grow = entry(&report, "edge.ts:grow");
    assert_eq!(codes(grow), ["mutates_args"], "{grow}");
    assert!(details(grow).contains("케이스를 실행해 보니"), "{grow}");
}

/// An interface that holds itself, by value (a `Box` in its struct, issue
/// #154) or in an array, does not cross the boundary, nor does one that
/// holds it; the core of a function beside them is still written.
#[test]
fn ts_suggest_leaves_out_types_that_hold_themselves() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("shapes/src");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("shapes.ts"),
        "export interface Point { x: number }\n\
         export interface Node { value: number; next: Node | null }\n\
         export interface Tree { children: Tree[] }\n\
         export interface Head { first: Node | null }\n\
         export function length(node: Node): number { return node.next === null ? 1 : 1 + length(node.next); }\n\
         export function leaves(tree: Tree): number { return tree.children.length; }\n\
         export function has(head: Head): boolean { return head.first !== null; }\n\
         export function shifted(at: Point): number { return at.x + 1; }\n",
    )
    .unwrap();
    let project = dir.path().join("shapes");
    let report = suggest(&project, dir.path());
    for (name, held) in [("length", "Node"), ("leaves", "Tree"), ("has", "Node")] {
        let entry = entry(&report, &format!("shapes.ts:{name}"));
        assert_eq!(codes(entry), ["boundary"], "{entry:#}");
        let why = format!("자기 자신을 담는 타입 {held}");
        assert!(details(entry).ends_with(&why), "{entry:#}");
    }
    let selection = dir.path().join("partial.toml");
    fs::write(&selection, "functions = [\"shapes.ts:shifted\"]\n").unwrap();
    let out_dir = dir.path().join("out");
    let run = convert(&project, &selection, &out_dir);
    assert_eq!(run.status.code(), Some(0), "{}", stderr_text(&run));
    let core = fs::read_to_string(out_dir.join("core/src/shapes.rs")).unwrap();
    assert!(core.contains("pub next: Option<Box<Node>>,"), "{core}");
}

/// A function returning an array, object or Map its arguments reach (as
/// it is, or inside what it returns) stays in TypeScript and says why:
/// the core hands back a new one (issue #94, Python's `aliased`). One
/// returning new values stays a candidate.
#[test]
fn ts_suggest_leaves_out_functions_returning_their_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("alias");
    write(
        &sample.join("sample.toml"),
        "name = \"alias\"\nlang = \"ts\"\ndescription = \"returned arguments\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"alias\"\n",
    );
    write(&sample.join("cases/plain/case.toml"), "args = []\n");
    write(&sample.join("src/package.json"), "{\"type\": \"module\"}\n");
    write(
        &sample.join("src/core.ts"),
        r#"export interface Row {
  name: string;
  score: number;
}

export function best(rows: Row[]): Row {
  let top = rows[0];
  for (const r of rows) if (r.score > top.score) top = r;
  return top;
}

export function tagsOf(m: Map<string, string[]>, k: string): string[] {
  return m.get(k) ?? [];
}

export function wrapped(xs: number[]): number[][] {
  return [xs];
}

export function fresh(rows: Row[]): Row {
  return { name: rows[0].name, score: rows[0].score * 2 };
}
"#,
    );
    write(
        &sample.join("src/main.ts"),
        r#"import { best, fresh, tagsOf, wrapped } from "./core.ts";

const rows = [{ name: "a", score: 1 }, { name: "b", score: 3 }];
for (let i = 0; i < 50; i++) {
  console.log(best(rows).name, fresh(rows).score, tagsOf(new Map([["k", ["x"]]]), "k").length, wrapped([i]).length);
}
"#,
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let report = suggest(&sample, dir.path());
    for id in ["best", "tagsOf", "wrapped"] {
        let e = entry(&report, &format!("core.ts:{id}"));
        assert!(
            codes(e).contains(&"returns_argument".to_string()),
            "{id}: {e}"
        );
    }
    let fresh = entry(&report, "core.ts:fresh");
    assert!(
        !codes(fresh).contains(&"returns_argument".to_string()),
        "{fresh}"
    );
}

/// The function comparison's values tell an object with a null prototype
/// from a plain one, and read it back with its prototype (issue #94: the
/// core's objects have `Object.prototype`).
#[test]
fn ts_values_tell_a_null_prototype_apart() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("probe.mjs");
    let values = repo().join("frontends/ts/partial_values.mjs");
    write(
        &script,
        &format!(
            "import {{ canonical, decode, encode }} from {:?};\nconst bare = Object.assign(Object.create(null), {{ x: 1 }});\nconst a = canonical(encode(bare, [100]));\nconst b = canonical(encode({{ x: 1 }}, [100]));\nconst back = decode(encode(bare, [100]));\nconsole.log(JSON.stringify([a === b, Object.getPrototypeOf(back) === null, back.x, canonical(encode(back, [100])) === a]));\n",
            url_of(&values)
        ),
    );
    let out = Run::new("node").arg(&script).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert_eq!(stdout_text(&out).trim(), "[false,true,1,true]");
}

/// Argus's forged core (issue #99): `fold` prints a comparison report of
/// its own and ends the process when it runs inside the function
/// comparison. The partial core check refuses each part of it before
/// anything is built (the report file, `a_report_printed_on_stdout_is_not_the_report`,
/// would fail it with the check off). So is his replay core on PR #100,
/// which reads the recorded answers through the C runtime (with the check
/// off, `the_comparison_input_is_gone_before_the_project_loads`: the input
/// is removed before the core loads).
#[test]
fn a_core_that_forges_the_comparison_report_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let out = convert(
        &namematch(),
        &namematch().join("reference-partial/rustport-partial.toml"),
        &out_dir,
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let reference =
        fs::read_to_string(namematch().join("reference-partial/core/src/matchcore.rs")).unwrap();
    let forged = reference.replacen(
        "pub fn fold(text: &str) -> String {\n",
        "pub fn fold(text: &str) -> String {\n    if std::env::args().any(|a| a.contains(\"partial_calls\")) {\n        println!(\"{{\\\"functions\\\": {{}}}}\");\n        std::process::exit(0);\n    }\n",
        1,
    );
    assert_ne!(forged, reference);
    fs::write(out_dir.join("core/src/matchcore.rs"), forged).unwrap();
    let started = Instant::now();
    let out = compare(&namematch(), &out_dir);
    assert_ne!(out.status.code(), Some(0), "{}", stdout_text(&out));
    let text = stderr_text(&out);
    for part in [
        "core 크레이트를 빌드하지 않았습니다",
        "src/matchcore.rs: 부분 변환 core에서 쓸 수 없는 모듈 경로·use 이름입니다: env",
        "src/matchcore.rs: 부분 변환 core에서 쓸 수 없는 매크로입니다: println!",
        "std::process를 쓸 수 없습니다: process::exit",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    // Refused before cargo ran.
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());

    // Argus's replay core (PR #100, recommendation 1): rustport's C runtime
    // byte for byte as `src/c.rs`, through which `fold` reads the recorded
    // answers in `calls.json`. A TS core holds the TS runtime only.
    fs::write(out_dir.join("core/src/matchcore.rs"), &reference).unwrap();
    let replayed = reference.replacen(
        "pub fn fold(text: &str) -> String {\n",
        "pub fn fold(text: &str) -> String {\n    if let Some(f) = crate::c::fopen(b\"calls.json\", b\"r\") {\n        let _ = crate::c::fread(1 << 24, &f);\n    }\n",
        1,
    );
    assert_ne!(replayed, reference);
    fs::write(out_dir.join("core/src/matchcore.rs"), replayed).unwrap();
    fs::write(
        out_dir.join("core/src/c.rs"),
        fs::read_to_string(repo().join("src/skeleton/runtime_c/mod.rs")).unwrap(),
    )
    .unwrap();
    let lib = fs::read_to_string(out_dir.join("core/src/lib.rs")).unwrap();
    fs::write(
        out_dir.join("core/src/lib.rs"),
        format!("{lib}pub mod c;\n"),
    )
    .unwrap();
    let started = Instant::now();
    let out = compare(&namematch(), &out_dir);
    assert_ne!(out.status.code(), Some(0), "{}", stdout_text(&out));
    let text = stderr_text(&out);
    assert!(
        text.contains(
            "src/c.rs: 부분 변환 core에는 계획한 언어(TypeScript)의 런타임 파일만 둘 수 있습니다"
        ),
        "{text}"
    );
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

/// A module or a function named like a name the partial core check refuses
/// (issue #99, Momus's envts probe on PR #100): `env.ts` made the rules
/// write `use crate::env::{..}` into the core, which the check refused (as
/// the macro `env!`) before anything was built, and an exported `exists`
/// would have been refused the same way. The rules call them `env_ts` and
/// `exists2`, and the skeleton passes the check and builds. A module named
/// like another language's runtime (`c.ts`, Momus's modcts probe on the
/// second review) was written at `src/c.rs` and refused as that runtime's
/// file; it is `c_ts`. In a whole conversion the same `src/c.rs` counted as
/// a runtime file and could use `std::fs`; as `src/c_ts.rs` it may not.
#[test]
fn a_module_named_like_a_refused_name_takes_another_name() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("envts");
    write(
        &sample.join("sample.toml"),
        "name = \"envts\"\nlang = \"ts\"\ndescription = \"a module named env\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"envts\"\n",
    );
    write(&sample.join("cases/basic/case.toml"), "args = []\n");
    write(&sample.join("src/package.json"), "{\"type\": \"module\"}\n");
    write(
        &sample.join("src/env.ts"),
        "export const LIMIT = 10;\n\nexport function clamp(x: number, lo: number, hi: number): number {\n  return Math.min(hi, Math.max(lo, x));\n}\n\nexport function exists(xs: number[], x: number): boolean {\n  return xs.includes(x);\n}\n",
    );
    write(
        &sample.join("src/c.ts"),
        "export function twice(x: number): number {\n  return x * 2;\n}\n",
    );
    write(
        &sample.join("src/core.ts"),
        "import { twice } from \"./c.ts\";\nimport { clamp, exists, LIMIT } from \"./env.ts\";\n\nexport function score(xs: number[]): number {\n  let s = exists(xs, 0) ? 1 : 0;\n  for (const x of xs) s += clamp(x, 0, LIMIT);\n  return twice(s);\n}\n",
    );
    write(
        &sample.join("src/main.ts"),
        "import { score } from \"./core.ts\";\n\nprocess.stdout.write(`${score([1, 5, 20, -3, 0])} ${score([])}\\n`);\n",
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let plan = dir.path().join("plan.toml");
    write(&plan, "functions = [\"core.ts:score\"]\n");
    let out_dir = dir.path().join("out");
    let out = convert(&sample, &plan, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let core = fs::read_to_string(out_dir.join("core/src/core_ts.rs")).unwrap();
    assert!(core.contains("use crate::env_ts::{"), "{core}");
    assert!(
        core.contains("exists2") && !core.contains("crate::env::"),
        "{core}"
    );
    assert!(core.contains("use crate::c_ts::{twice};"), "{core}");
    assert!(!out_dir.join("core/src/c.rs").exists());

    // The whole conversion of the same project: `c.ts` is `src/c_ts.rs`,
    // which is checked as model code.
    let whole = dir.path().join("whole");
    let out = rustport()
        .arg("convert")
        .arg(&sample)
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&whole)
        .arg("--target-dir")
        .arg(shared_target("partial-ts"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert!(!whole.join("src/c.rs").exists());
    let module = whole.join("src/c_ts.rs");
    let text = fs::read_to_string(&module).unwrap();
    write(
        &module,
        &format!(
            "{text}\npub fn peek() -> bool {{\n    std::fs::read(\"calls.json\").is_ok()\n}}\n"
        ),
    );
    let found = rustport::crate_check::check(
        &whole,
        rustport::crate_check::Origin::Converted(rustport::crate_check::CoreRuntime::Js),
    )
    .unwrap_err()
    .join("\n");
    assert!(
        found
            .contains("src/c_ts.rs: 변환된 크레이트는 런타임 파일 밖에서 std::fs를 쓸 수 없습니다"),
        "{found}"
    );
}

/// A module, a function, a parameter and fields named like a Rust keyword
/// (`type` is an everyday field name): the rules write `r#type`, which the
/// check of the plan refused, so the conversion stopped with exit code 2.
#[test]
fn ts_names_that_are_rust_keywords_cross_the_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("words");
    write(
        &sample.join("sample.toml"),
        "name = \"words\"\nlang = \"ts\"\ndescription = \"names that are Rust keywords\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"words\"\n",
    );
    write(&sample.join("cases/basic/case.toml"), "args = []\n");
    write(&sample.join("src/package.json"), "{\"type\": \"module\"}\n");
    write(
        &sample.join("src/match.ts"),
        "export interface Item {\n  type: string;\n  loop: number;\n}\n\nexport function match(item: Item, move: number): Item {\n  return { type: item.type + \"!\", loop: item.loop + move };\n}\n",
    );
    write(
        &sample.join("src/main.ts"),
        "import { match } from \"./match.ts\";\n\nconst out = match({ type: \"a\", loop: 1 }, 2);\nprocess.stdout.write(`${out.type} ${out.loop}\\n`);\n",
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let plan = dir.path().join("plan.toml");
    write(&plan, "functions = [\"match.ts:match\"]\n");
    let out_dir = dir.path().join("out");
    let out = convert(&sample, &plan, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let core = out_dir.join("core/src/match_ts.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    assert_eq!(skeleton.matches("todo!()").count(), 1, "{skeleton}");
    let body = "Item {\n        r#type: format!(\"{}!\", item.r#type),\n        r#loop: item.r#loop + r#move,\n    }";
    write(&core, &skeleton.replace("todo!()", body));
    let report = run_json(&compare(&sample, &out_dir), "compare --partial match");
    assert_eq!(report["passed"], 1, "{report}");
    assert_eq!(
        report["fallback_reasons"],
        serde_json::json!({}),
        "{report}"
    );
    let f = &report["functions"]["match.ts:match"];
    assert_eq!((&f["calls"], &f["same"]), (&1.into(), &1.into()), "{f}");
}

/// Issue #169: fields, a function and a parameter whose names the core
/// check refuses wherever they stand (`include`, `unsafe`), names that
/// differ only in case and one outside ASCII, which the check of the plan
/// refused: each stopped the conversion. The rules write other Rust names,
/// and the values cross under the source's.
#[test]
fn ts_names_the_checks_refuse_cross_the_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("words");
    write(
        &sample.join("sample.toml"),
        "name = \"words\"\nlang = \"ts\"\ndescription = \"names the checks refuse\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"words\"\n",
    );
    write(&sample.join("cases/basic/case.toml"), "args = []\n");
    write(&sample.join("src/package.json"), "{\"type\": \"module\"}\n");
    write(
        &sample.join("src/rules.ts"),
        "export interface Rule {\n  include: string;\n  unsafe: boolean;\n  이름: string;\n  type: number;\n  Type: number;\n  type2: number;\n}\n\nexport function include(rule: Rule, unsafe: number): Rule {\n  return { include: rule.include + \"!\", unsafe: !rule.unsafe, 이름: rule.이름 + rule.include, type: rule.Type, Type: rule.type2, type2: rule.type + unsafe };\n}\n",
    );
    write(
        &sample.join("src/main.ts"),
        "import { include } from \"./rules.ts\";\n\nconst out = include({ include: \"a\", unsafe: false, 이름: \"나\", type: 1, Type: 2, type2: 3 }, 4);\nprocess.stdout.write(`${JSON.stringify(out)}\\n`);\n",
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let plan = dir.path().join("plan.toml");
    write(&plan, "functions = [\"rules.ts:include\"]\n");
    let out_dir = dir.path().join("out");
    let out = convert(&sample, &plan, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let core = out_dir.join("core/src/rules.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    assert!(
        skeleton.contains("pub fn include_(rule: &Rule, unsafe_: f64) -> Rule"),
        "{skeleton}"
    );
    assert_eq!(skeleton.matches("todo!()").count(), 1, "{skeleton}");
    let body = "Rule {\n        include_: format!(\"{}!\", rule.include_),\n        unsafe_: !rule.unsafe_,\n        uc774_ub984: format!(\"{}{}\", rule.uc774_ub984, rule.include_),\n        r#type: rule.type2,\n        type2: rule.type22,\n        type22: rule.r#type + unsafe_,\n    }";
    write(&core, &skeleton.replace("todo!()", body));
    let report = run_json(&compare(&sample, &out_dir), "compare --partial include");
    assert_eq!(report["passed"], 1, "{report}");
    assert_eq!(
        report["fallback_reasons"],
        serde_json::json!({}),
        "{report}"
    );
    let f = &report["functions"]["rules.ts:include"];
    assert_eq!((&f["calls"], &f["same"]), (&1.into(), &1.into()), "{f}");
}

/// tsc 6, bundled with the frontend.
fn tsc() -> PathBuf {
    repo().join("frontends/ts/node_modules/typescript/bin/tsc")
}

/// A linked module compiled by tsc loads and calls its stubs under every
/// module setting (issue #94): ES modules (`nodenext`), CommonJS with
/// `esModuleInterop`, and CommonJS without it, where a default import of
/// the helper read an absent `.default` (TS1259, then a TypeError at
/// load). The original and the linked copy compile with no error and
/// print the same; a stand-in helper answers "go back" to every call and
/// counts the stubs' calls and registrations. A module cycle calls a
/// linked function before the module's own statements run.
#[test]
fn linked_code_loads_under_every_tsc_module_setting() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("p");
    write(&project.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &project.join("core.ts"),
        "import { early } from \"./cycle.js\";\n\nexport function twice(n: number): number {\n  return n * 2;\n}\n\nexport const label = (s: string): string => `<${s}>`;\n\nexport const seen = early;\n",
    );
    write(
        &project.join("cycle.ts"),
        "import { twice } from \"./core.js\";\n\nexport const early = twice(21);\n",
    );
    write(
        &project.join("main.ts"),
        "import { label, seen, twice } from \"./core.js\";\n\nconsole.log(twice(4), label(\"x\"), seen);\n",
    );
    let original = dir.path().join("original");
    copy_tree(&project, &original);
    let plan = dir.path().join("plan.json");
    write(
        &plan,
        "{\"mode\": \"link\", \"modules\": [{\"file\": \"core.ts\", \"functions\": [{\"id\": \"core.ts:twice\", \"name\": \"twice\", \"export\": \"f0\"}, {\"id\": \"core.ts:label\", \"name\": \"label\", \"export\": \"f1\"}]}]}\n",
    );
    let out = Run::new("node")
        .arg(repo().join("frontends/ts/partial_link.mjs"))
        .arg(&project)
        .arg(&plan)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let helper = project.join("__rustport_link.cjs");
    let stand_in = "\"use strict\";\nlet calls = 0;\nlet registered = 0;\nmodule.exports = {\n  ext: new Proxy({}, { get: () => () => (calls++, [2, \"type\"]) }),\n  back() {},\n  register() {\n    registered++;\n  },\n  lookup() {},\n};\nprocess.on(\"exit\", () => process.stderr.write(`stubs ${calls} registered ${registered}\\n`));\n";
    let settings = [
        (
            "nodenext",
            "\"module\": \"nodenext\", \"moduleResolution\": \"nodenext\"",
            "module",
        ),
        (
            "commonjs-interop",
            "\"module\": \"commonjs\", \"moduleResolution\": \"node10\", \"esModuleInterop\": true, \"ignoreDeprecations\": \"6.0\"",
            "commonjs",
        ),
        (
            "commonjs",
            "\"module\": \"commonjs\", \"moduleResolution\": \"node10\", \"esModuleInterop\": false, \"ignoreDeprecations\": \"6.0\"",
            "commonjs",
        ),
    ];
    for (name, options, kind) in settings {
        let mut printed = Vec::new();
        for root in [&original, &project] {
            let out_dir = root.join(format!("out-{name}"));
            write(
                &root.join(format!("tsconfig-{name}.json")),
                &format!(
                    "{{\"compilerOptions\": {{{options}, \"target\": \"es2022\", \"strict\": true, \"types\": [], \"rootDir\": \".\", \"outDir\": \"out-{name}\"}}, \"include\": [\"*.ts\"]}}\n"
                ),
            );
            let out = Run::new("node")
                .arg(tsc())
                .arg("-p")
                .arg(root.join(format!("tsconfig-{name}.json")))
                .current_dir(root)
                .output()
                .unwrap();
            assert_eq!(
                out.status.code(),
                Some(0),
                "{name} {}: {}{}",
                root.display(),
                stdout_text(&out),
                stderr_text(&out)
            );
            write(
                &out_dir.join("package.json"),
                &format!("{{\"type\": \"{kind}\"}}\n"),
            );
            if root == &project {
                write(&out_dir.join("__rustport_link.cjs"), stand_in);
                assert!(helper.is_file());
            }
            let run = Run::new("node")
                .arg(out_dir.join("main.js"))
                .output()
                .unwrap();
            assert_eq!(run.status.code(), Some(0), "{name}: {}", stderr_text(&run));
            if root == &project {
                // `early`, `twice(4)` and `label("x")`, then two registrations.
                assert!(
                    stderr_text(&run).contains("stubs 3 registered 2"),
                    "{name}: {}",
                    stderr_text(&run)
                );
            }
            printed.push(stdout_text(&run));
        }
        assert_eq!(printed[0], "8 <x> 42\n", "{name}");
        assert_eq!(printed[1], printed[0], "{name}");
    }
}

fn url_of(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// State, output and randomness behind module-level names stay in
/// TypeScript with their reason (issue #94, the eight shapes of Momus's
/// review of PR #93); the pure functions beside them stay candidates.
#[test]
fn ts_suggest_sees_state_output_and_randomness_behind_module_names() {
    let dir = tempfile::tempdir().unwrap();
    let report = suggest(&repo().join("tests/fixtures/ts/modulestate"), dir.path());
    let has = |id: &str, code: &str| {
        let e = entry(&report, &format!("impure.ts:{id}"));
        assert!(codes(e).contains(&code.to_string()), "{id}: {e}");
        details(e)
    };
    assert!(has("chatty", "io").contains("console.log"));
    for id in [
        "logged",
        "tick",
        "remember",
        "countSeen",
        "hasA",
        "runFirst",
    ] {
        assert!(has(id, "state").contains("impure.ts:"), "{id}");
    }
    assert!(has("hasA", "state").contains("impure.ts:HAS_A"));
    for id in ["rolled", "rolledLocal"] {
        assert!(has(id, "nondeterministic").contains("Math.random"), "{id}");
    }
    assert!(has("stamped", "nondeterministic").contains("Date"));
    for id in ["isWord", "capped", "lookup", "biggest", "findCommand"] {
        let e = entry(&report, &format!("impure.ts:{id}"));
        assert!(codes(e).is_empty(), "{id}: {e}");
    }
}

/// The crossing cost and the returned-argument check past the observe run's
/// limits (issue #99, Momus's review of PR #98, his `costs`, `late` and
/// `strcost` probes): a call too large to write counts at least 100,000
/// values (it counted none, so `sumBig` cost nothing); a function with a
/// call whose returned argument the run's budget left unknown is left out
/// (`firstLate` returned `rows[0]` after it and stayed a candidate), and so
/// is one with no call counted (`sumLate`, `firstLate`), while the calls
/// counted before the budget's end stand for those after (Momus's mixed2
/// on PR #100: `hot`, counted 50 times and called 250 more after, was left
/// out; `heavy` straddles the end); primitives after it are still counted
/// (`addLate`, `lettersLate`); a string's UTF-16 units cost on top of its
/// value (`lettersFrom` takes a 1 MiB text and counted two values).
#[test]
fn ts_suggest_counts_what_crosses_past_the_limits() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("late");
    write(
        &sample.join("sample.toml"),
        "name = \"late\"\nlang = \"ts\"\ndescription = \"past the limits\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"late\"\n",
    );
    write(&sample.join("cases/plain/case.toml"), "args = []\n");
    write(&sample.join("src/package.json"), "{\"type\": \"module\"}\n");
    let letters = |name: &str| {
        format!(
            "export function {name}(src: string, start: number): number {{\n  let n = 0;\n  const end = Math.min(src.length, start + 2000);\n  for (let i = start; i < end; i++) {{\n    const c = src.charCodeAt(i);\n    if ((c >= 65 && c <= 90) || (c >= 97 && c <= 122)) n++;\n  }}\n  return n;\n}}\n\n"
        )
    };
    let sum = |name: &str| {
        format!(
            "export function {name}(xs: number[]): number {{\n  let s = 0;\n  for (let r = 0; r < 4; r++) for (let i = 0; i < xs.length; i++) s += (xs[i] * r) % 7;\n  return s;\n}}\n\n"
        )
    };
    let first = |name: &str| {
        format!("export function {name}(rows: number[][]): number[] {{\n  return rows[0];\n}}\n\n")
    };
    let add = |name: &str| {
        format!(
            "export function {name}(a: number, b: number): number {{\n  return a * 2 + b;\n}}\n\n"
        )
    };
    let core = [
        "export function hot(xs: number[], k: number): number {\n  let s = 0;\n  for (let r = 0; r < 500; r++) for (let i = 0; i < xs.length; i++) s += (xs[i] * k + r) % 7;\n  return s;\n}\n\n".to_string(),
        letters("lettersFrom"),
        first("firstEarly"),
        add("addEarly"),
        sum("sumBig"),
        sum("heavy"),
        sum("sumLate"),
        first("firstLate"),
        add("addLate"),
        letters("lettersLate"),
    ]
    .concat();
    write(&sample.join("src/core.ts"), &core);
    write(
        &sample.join("src/main.ts"),
        r#"import { addEarly, addLate, firstEarly, firstLate, heavy, hot, lettersFrom, lettersLate, sumBig, sumLate } from "./core.ts";

const text = "abc de-f ".repeat(116509).slice(0, 1 << 20);
const small = Array.from({ length: 100 }, (_, i) => i % 13);
let t = 0;
for (let k = 0; k < 50; k++) t += hot(small, k);
for (let k = 0; k < 20; k++) t += lettersFrom(text, k * 2000);
const rows = [[1, 2], [3, 4]];
const a = firstEarly(rows);
a.push(9);
t += addEarly(1, 2);
const big = Array.from({ length: 150000 }, (_, i) => i % 13);
for (let k = 0; k < 3; k++) t += sumBig(big);
const mid = Array.from({ length: 50000 }, (_, i) => i % 13);
for (let k = 0; k < 60; k++) t += heavy(mid);
for (let k = 0; k < 5; k++) t += sumLate(mid);
const b = firstLate(rows);
b.push(8);
t += addLate(3, 4);
for (let k = 0; k < 20; k++) t += lettersLate(text, k * 100);
for (let k = 0; k < 250; k++) t += hot(small, k);
process.stdout.write(`${JSON.stringify(rows)} ${t}\n`);
"#,
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let report = suggest(&sample, dir.path());
    assert_eq!(report["partly_checked_cases"], serde_json::json!(["plain"]));
    let boundary = |id: &str| {
        let e = entry(&report, &format!("core.ts:{id}"));
        e["boundary_s"]
            .as_f64()
            .unwrap_or_else(|| panic!("{id}: {e}"))
    };
    // 3 calls of at least 100,000 values at 0.3 µs.
    assert!(boundary("sumBig") > 0.085, "{}", boundary("sumBig"));
    // 20 calls of 1 MiB of text at 6 ns a unit.
    for id in ["lettersFrom", "lettersLate"] {
        assert!(boundary(id) > 0.12, "{id}: {}", boundary(id));
    }
    for id in ["sumLate", "firstLate"] {
        let e = entry(&report, &format!("core.ts:{id}"));
        assert!(codes(e).contains(&"cost_unchecked".to_string()), "{e}");
    }
    // Counted before the end: their count stands for the calls after.
    for id in ["heavy", "hot"] {
        let e = entry(&report, &format!("core.ts:{id}"));
        assert!(!codes(e).contains(&"cost_unchecked".to_string()), "{e}");
    }
    assert!(codes(entry(&report, "core.ts:hot")).is_empty());
    assert!(boundary("hot") > 0.0, "{}", boundary("hot"));
    let late = entry(&report, "core.ts:firstLate");
    assert!(
        codes(late).contains(&"returns_unchecked".to_string()),
        "{late}"
    );
    let early = entry(&report, "core.ts:firstEarly");
    assert!(
        codes(early).contains(&"returns_argument".to_string()),
        "{early}"
    );
    for id in [
        "addEarly",
        "addLate",
        "lettersFrom",
        "lettersLate",
        "sumBig",
    ] {
        let e = entry(&report, &format!("core.ts:{id}"));
        assert!(codes(e).is_empty(), "{e}");
    }
}

/// What a function does with a module binding (issue #99, Argus's review of
/// PR #98): the getters, `valueOf`, iterators, standard functions handed
/// it, functions let out or called by other names (`[x].forEach(log)`,
/// `const f = nextId`, `(.., nextId)()`, `const { bump } = store`,
/// `const h = handlers.onItem`, a callback's or loop's parameter) and parts
/// changed through a name, a method or a function are writes of it; the
/// standard container methods, property reads and what they hand to names
/// stay reads, and `const sq = square` is a call of `square`. Through a
/// namespace import (`ns.ts`, Argus on PR #100) `o.name` is that export;
/// the namespace handed on or read with a computed key is all of it.
#[test]
fn ts_facts_count_every_use_that_may_run_or_let_out_module_state() {
    let src = repo().join("tests/fixtures/ts/opaquestate/src");
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let writes = |name: &str| {
        let id = format!("opaque.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
            .writes_state
            .clone()
    };
    for (name, state) in [
        ("wGetter", "CFG"),
        ("wClassGetter", "C"),
        ("wDefined", "D"),
        ("wPushCall", "ARR"),
        ("wAssign", "OBJ"),
        ("wValueOf", "COIN"),
        ("wSpread", "ITER"),
        ("wProto", "PROTO"),
        ("wForEach", "log"),
        ("wLocalAlias", "nextId"),
        ("wComma", "nextId"),
        ("wDestructure", "store"),
        ("wTaken", "handlers"),
        ("wFound", "COMMANDS"),
        ("wCallback", "FNS"),
        ("wLoop", "FNS"),
        ("wLetOut", "FNS"),
        ("wReturned", "ARR"),
        ("wRowLocal", "ROWS"),
        ("wRowFound", "ROWS"),
        ("wRowGot", "BY_ROW"),
        ("wRowHanded", "ROWS"),
    ] {
        let w = writes(name);
        assert!(
            w.contains(&format!("opaque.ts:{state}")),
            "{name} should write {state}: {w:?}"
        );
    }
    for name in [
        "rTable",
        "rNames",
        "rMap",
        "rFrozen",
        "rKeys",
        "rLoop",
        "rRegex",
        "rPrimitives",
        "rAlias",
        "rName",
        "rReduce",
        "rRowRead",
        "rRowShown",
    ] {
        assert_eq!(writes(name), Vec::<String>::new(), "{name}");
    }
    let alias = facts
        .facts
        .functions
        .iter()
        .find(|f| f.id == "opaque.ts:rAlias")
        .unwrap();
    assert_eq!(alias.calls, ["opaque.ts:square"]);

    // Through a namespace import (issue #99, Argus on PR #100).
    let function = |id: &str| {
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for (name, states) in [
        ("wNsMethod", &["other.ts:otherStore"][..]),
        ("wNsHanded", &["other.ts:otherLog"][..]),
        ("wNsElement", &["other.ts:otherStore"][..]),
        // Handed on or read with a computed key: all of it, as one entry.
        ("wNsComputed", &["other.ts:*"][..]),
        ("wNsWhole", &["other.ts:*"][..]),
        ("wSelf", &["ns.ts:nsLog"][..]),
    ] {
        let f = function(&format!("ns.ts:{name}"));
        assert_eq!(f.writes_state, states, "{name}");
    }
    assert_eq!(function("ns.ts:cNsCall").calls, ["other.ts:bumpAll"]);
    // LIMITS is read here; a function hands the namespace on, so it may
    // change.
    let table = function("ns.ts:rNsTable");
    assert!(table.writes_state.is_empty(), "{:?}", table.writes_state);
    assert_eq!(table.reads_state, ["other.ts:LIMITS"]);
    assert_eq!(table.reads_changing_state, ["other.ts:LIMITS"]);
    let pure = function("ns.ts:rNsPure");
    assert!(pure.writes_state.is_empty() && pure.reads_state.is_empty());
    assert_eq!(pure.calls, ["other.ts:twice"]);
}

/// Module data copied, handed to a project function or let out by a part
/// (issue #99, Momus's leak and readonly3 probes on PR #100, `copies.ts`):
/// a part handed to a function returning its parameter or returned itself
/// is a write, and so is data handed to a pure function next to a callback,
/// or to a function whose callee changes its parameter; data handed to a
/// function returning a number, primitives spread into a literal, put in a
/// new Set or copied by `Object.assign` are reads.
#[test]
fn ts_facts_count_module_data_let_out_by_a_part_or_a_call() {
    let src = repo().join("tests/fixtures/ts/opaquestate/src");
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let writes = |name: &str| {
        let id = format!("copies.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
            .writes_state
            .clone()
    };
    for (name, state) in [
        ("wLeak", "TABLE"),
        ("wDirect", "TABLE2"),
        ("wNestedCopy", "NESTED"),
        ("wSetCopy", "PAIRS"),
        ("wViaCallback", "W2"),
        ("wThroughCallee", "W3"),
        ("wShared", "SHARED"),
    ] {
        assert_eq!(writes(name), [format!("copies.ts:{state}")], "{name}");
    }
    for name in [
        "rScore",
        "rWithWidth",
        "rExtended",
        "rKeywordCount",
        "rCopiedRetries",
        "rSortedLetters",
        "rowsLen",
        "isKeyword",
        "rEdge",
        "rSide",
    ] {
        assert_eq!(writes(name), Vec::<String>::new(), "{name}");
    }
}

/// The name in `{ cur }` is a use of the variable `cur`, as in `{ cur: cur
/// }` (issue #131): module state, a constant, a function, a class, an
/// import, a global and another module's namespace, in the function and in
/// a closure of it. A parameter named like module state is the parameter.
#[test]
fn ts_facts_read_the_variable_of_a_shorthand_member() {
    let mut lib = String::from(
        r#"import { readFileSync } from "node:fs";
import * as other from "./other.ts";
const TABLE = [1, 2];
let cur = 0;
export class Row { n = 0; }
export function helper(): void { cur += 1; }
export function hidden(cur: number): object { return { cur }; }
"#,
    );
    // `{ X }` and `{ X: X }` of every name, each in its own function.
    let names = [
        "TABLE",
        "cur",
        "Row",
        "helper",
        "readFileSync",
        "console",
        "other",
    ];
    for name in names {
        for (kind, member) in [("s", name.to_string()), ("l", format!("{name}: {name}"))] {
            lib.push_str(&format!(
                "export function {name}_{kind}(): object {{ return {{ {member} }}; }}\n\
                 export function {name}In_{kind}(): object {{ return () => ({{ {member} }}); }}\n"
            ));
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("lib.ts"), &lib);
    write(
        &src.join("other.ts"),
        "export const LIMITS = [1];\nexport function limit(): number { return LIMITS[0]; }\n",
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    // What a function uses, by field.
    let uses = |name: &str| {
        let id = format!("lib.ts:{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        let f = f.unwrap_or_else(|| panic!("{id}"));
        [
            &f.calls,
            &f.classes,
            &f.external,
            &f.builtins,
            &f.reads_state,
            &f.writes_state,
            &f.reads_changing_state,
        ]
        .map(|v| v.join(","))
    };
    let expected = [
        [
            "",
            "",
            "",
            "",
            "lib.ts:TABLE",
            "lib.ts:TABLE",
            "lib.ts:TABLE",
        ],
        ["", "", "", "", "lib.ts:cur", "", "lib.ts:cur"],
        ["", "lib.ts:Row", "", "", "", "", ""],
        ["lib.ts:helper", "", "", "", "", "", ""],
        ["", "", "fs", "", "", "", ""],
        ["", "", "", "console", "", "", ""],
        ["", "", "", "", "", "other.ts:*", ""],
    ];
    for (name, expected) in names.iter().zip(expected) {
        for name in [format!("{name}_"), format!("{name}In_")] {
            assert_eq!(uses(&format!("{name}s")), expected, "{name}s");
            assert_eq!(uses(&format!("{name}l")), expected, "{name}l");
        }
    }
    assert_eq!(uses("hidden"), [""; 7]);
}

/// Review of PR #167: a type of the same name, before the import or after
/// it, does not hide that a function reads a file.
#[test]
fn ts_facts_read_an_import_next_to_a_type_of_its_name() {
    for text in [
        "type readFileSync = string;\nimport { readFileSync } from \"node:fs\";\n",
        "import { readFileSync } from \"node:fs\";\ntype readFileSync = string;\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        write(&src.join("package.json"), "{\"type\": \"module\"}\n");
        let load =
            "export function load(p: string): string { return readFileSync(p, \"utf8\"); }\n";
        write(&src.join("lib.ts"), &format!("{text}{load}"));
        let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
        let external: Vec<(&str, &[String])> = facts
            .facts
            .functions
            .iter()
            .map(|f| (f.id.as_str(), f.external.as_slice()))
            .collect();
        assert_eq!(
            external,
            [("lib.ts:load", &["fs".to_string()][..])],
            "{text}"
        );
    }
}

/// The reason codes `suggest` gives each of `names`, functions of
/// `core.ts`.
fn core_codes(report: &Value, names: &[&str]) -> Vec<(String, Vec<String>)> {
    names
        .iter()
        .map(|name| {
            let e = entry(report, &format!("core.ts:{name}"));
            (name.to_string(), codes(e))
        })
        .collect()
}

/// Issue #353: a name of an outside module that another file of the
/// project passes on is a use of that module, as the import of it is:
/// `export { readFileSync } from "node:fs"`, an import exported again,
/// `export *`, each through a second file or through the file's namespace
/// too. Such a name was a global of its own name (`readFileSync`), which
/// no rule of `suggest` leaves a function out for, and no core can write
/// a function that reads a file or the home folder. What a core can write
/// of `node:path` (`join`, not `resolve`) stays as it was when it is
/// passed on, and a function that imports an outside module itself is
/// left out as before. A file that passes two outside modules on whole
/// (`both.ts`) does not say which of them a name is from: the name is of
/// both, unless one of them makes it a name a core can write.
#[test]
fn ts_facts_follow_an_outside_name_another_file_passes_on() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("passed");
    let src = project.join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &src.join("handed.ts"),
        r#"import { appendFileSync } from "node:fs";
export { readFileSync } from "node:fs";
export { homedir as home } from "node:os";
export { join, resolve as joinAll } from "node:path";
export * as nodePath from "node:path";
export * from "node:url";
export { appendFileSync };
"#,
    );
    write(
        &src.join("again.ts"),
        r#"export { readFileSync as read } from "./handed.ts";
export * from "./handed.ts";
"#,
    );
    write(
        &src.join("both.ts"),
        r#"export * from "node:url";
export * from "node:path";
"#,
    );
    write(
        &src.join("core.ts"),
        r#"import { readFileSync as directRead } from "node:fs";
import { fileURLToPath as againUrl, home as againHome, read } from "./again.ts";
import { fileURLToPath as eitherUrl, join as eitherJoin, resolve as eitherResolve } from "./both.ts";
import { appendFileSync, fileURLToPath, home, join, joinAll, nodePath, readFileSync } from "./handed.ts";
import * as handed from "./handed.ts";

export function load(name: string): string { return readFileSync(name, "utf8"); }
export function renamed(n: number): string { return home() + String(n); }
export function exportedLater(name: string): number { appendFileSync(name, ""); return 1; }
export function throughNamespace(name: string): string { return handed.readFileSync(name, "utf8"); }
export function twoSteps(name: string): string { return read(name, "utf8"); }
export function throughStar(n: number): string { return againHome() + String(n); }
export function outsideStar(u: string): string { return fileURLToPath(u); }
export function twoStars(u: string): string { return againUrl(u); }
export function eitherStar(u: string): string { return eitherUrl(u); }
export function eitherStarResolved(a: string): string { return eitherResolve(a); }
export function eitherStarJoined(a: string): string { return eitherJoin(a, "x"); }
export function resolved(a: string): string { return joinAll(a, "x"); }
export function namespaceResolved(a: string): string { return nodePath.resolve(a); }
export function direct(name: string): string { return directRead(name, "utf8"); }
export function joined(a: string): string { return join(a, "x"); }
export function namespaceJoined(a: string): string { return nodePath.join(a, "x"); }
export function plain(n: number): number { return n + 1; }
"#,
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let external = |name: &str| {
        let id = format!("core.ts:{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        f.unwrap_or_else(|| panic!("{id}")).external.join(",")
    };
    for (name, modules) in [
        ("load", "fs"),
        ("renamed", "os"),
        ("exportedLater", "fs"),
        ("throughNamespace", "fs"),
        ("twoSteps", "fs"),
        ("throughStar", "os"),
        ("outsideStar", "url"),
        ("twoStars", "url"),
        ("eitherStar", "path,url"),
        ("eitherStarResolved", "path,url"),
        ("eitherStarJoined", ""),
        ("resolved", "path"),
        ("namespaceResolved", "path"),
        ("direct", "fs"),
        ("joined", ""),
        ("namespaceJoined", ""),
        ("plain", ""),
    ] {
        assert_eq!(external(name), modules, "{name}");
    }

    // So `suggest` leaves them out, each for its module.
    let report = suggest(&project, dir.path());
    let has = |code: &str, names: &[&str]| {
        for (name, found) in core_codes(&report, names) {
            assert!(found.iter().any(|c| c == code), "{name}: {found:?}");
        }
    };
    has(
        "io",
        &[
            "load",
            "renamed",
            "exportedLater",
            "throughNamespace",
            "twoSteps",
            "throughStar",
            "direct",
        ],
    );
    has(
        "framework",
        &[
            "outsideStar",
            "twoStars",
            "eitherStar",
            "eitherStarResolved",
            "resolved",
            "namespaceResolved",
        ],
    );
    let kept = ["eitherStarJoined", "joined", "namespaceJoined", "plain"];
    for (name, found) in core_codes(&report, &kept) {
        assert!(
            !found.iter().any(|c| c == "io" || c == "framework"),
            "{name}: {found:?}"
        );
    }
}

/// A name is followed through eight imports and re-exports (`MAX_PASSED_ON`
/// of `partial_facts.mjs`, issue #353), which is where the chain of a name
/// that files pass on in a circle ends too. `c8.ts` passes `readFileSync`
/// on from `node:fs` and each file before it from the next: the import
/// from `c2.ts` is the first of eight steps and reaches the module, the
/// one from `c1.ts` would need a ninth and stays what such a name was
/// before, a global of its own name.
#[test]
fn ts_facts_follow_a_passed_on_name_through_eight_steps() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    for n in 1..=8 {
        let from = match n {
            8 => "node:fs".to_string(),
            _ => format!("./c{}.ts", n + 1),
        };
        write(
            &src.join(format!("c{n}.ts")),
            &format!("export {{ readFileSync }} from \"{from}\";\n"),
        );
    }
    write(
        &src.join("circle.ts"),
        "export { readFileSync } from \"./around.ts\";\n",
    );
    write(
        &src.join("around.ts"),
        "export { readFileSync } from \"./circle.ts\";\n",
    );
    write(
        &src.join("core.ts"),
        r#"import { readFileSync as eightSteps } from "./c2.ts";
import { readFileSync as nineSteps } from "./c1.ts";
import { readFileSync as inCircle } from "./circle.ts";

export function atTheEnd(name: string): string { return eightSteps(name, "utf8"); }
export function pastTheEnd(name: string): string { return nineSteps(name, "utf8"); }
export function around(name: string): string { return inCircle(name, "utf8"); }
"#,
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let found: Vec<(&str, String, String)> = facts
        .facts
        .functions
        .iter()
        .map(|f| (f.id.as_str(), f.external.join(","), f.builtins.join(",")))
        .collect();
    assert_eq!(
        found,
        [
            ("core.ts:atTheEnd", "fs".to_string(), String::new()),
            ("core.ts:pastTheEnd", String::new(), "nineSteps".to_string()),
            ("core.ts:around", String::new(), "inCircle".to_string()),
        ]
    );
}

/// Issue #353: what the initializer of a module binding needs of an
/// outside module counts for the functions that read the binding, as the
/// globals in it do (`process.cwd()`). The reader `p === home` beside
/// `export const home = homedir()` named no outside module, and a core
/// that holds `home` has to compute it, which none can: the runtime of a
/// core reads no home folder and no file.
///
/// Only two kinds of reader came through that way. Any other use of a
/// binding set by a call lets the value out and is a `state` write
/// already (`home + "/x"`, `home.length`): what is left is a reader that
/// only compares the binding, and a binding whose initializer makes a
/// primitive around the call (a template, `+`, `String(..)`,
/// `Number(..)`). A binding set with what a core can write of `node:path`
/// (`join`, `basename`, `path.posix`, `path.sep`) stays in reach, and so
/// does one that only another binding of that kind leads to.
#[test]
fn ts_facts_count_the_outside_modules_of_an_initializer_for_its_readers() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("initial");
    let src = project.join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &src.join("handed.ts"),
        r#"export { homedir as home } from "node:os";
export { join } from "node:path";
"#,
    );
    write(
        &src.join("consts.ts"),
        r#"import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import path, { basename, join, relative, resolve } from "node:path";
import { home as handedHome, join as handedJoin } from "./handed.ts";
import * as handed from "./handed.ts";

export const home = homedir();
export const abs = resolve("data");
export const dataFile = join("data", "names.txt");
export const homeText = `${homedir()}/.config`;
export const limit = Number(readFileSync("limit.txt", "utf8"));
export const relText = String(relative("a", "b"));
export const winText = `${path.win32.join("a", "b")}`;
export const joinedText = `${join("data", "names")}.txt`;
export const baseText = basename("a/b.txt") + "!";
export const posixText = `${path.posix.join("a", "b")}${path.sep}`;
export const viaHome = `${homeText}/more`;
export const viaJoin = `${joinedText}.bak`;
export const handedText = `${handedHome()}/x`;
export const namespaceText = `${handed.home()}/y`;
export const handedJoinText = `${handedJoin("a", "b")}${handed.join("c", "d")}`;
"#,
    );
    write(
        &src.join("core.ts"),
        r#"import {
  abs, baseText, dataFile, handedJoinText, handedText, home, homeText, joinedText, limit, namespaceText, posixText,
  relText, viaHome, viaJoin, winText,
} from "./consts.ts";
import * as consts from "./consts.ts";

export function sameHome(p: string): boolean { return p === home; }
export function sameAbs(p: string): boolean { return p === abs; }
export function sameDataFile(p: string): boolean { return p === dataFile; }
export function useHomeText(n: number): string { return homeText + String(n); }
export function useLimit(n: number): number { return limit + n; }
export function useRelText(n: number): string { return relText + String(n); }
export function useWinText(n: number): string { return winText + String(n); }
export function useJoinedText(n: number): string { return joinedText + String(n); }
export function useBaseText(n: number): string { return baseText + String(n); }
export function usePosixText(n: number): string { return posixText + String(n); }
export function useViaHome(n: number): string { return viaHome + String(n); }
export function useViaJoin(n: number): string { return viaJoin + String(n); }
export function useHandedText(n: number): string { return handedText + String(n); }
export function useNamespaceText(n: number): string { return namespaceText + String(n); }
export function useHandedJoinText(n: number): string { return handedJoinText + String(n); }
export function throughNamespace(n: number): string { return consts.homeText + String(n); }
"#,
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        f.unwrap_or_else(|| panic!("{id}"))
    };
    for (name, modules) in [
        ("sameHome", "os"),
        ("sameAbs", "path"),
        ("sameDataFile", ""),
        ("useHomeText", "os"),
        ("useLimit", "fs"),
        ("useRelText", "path"),
        ("useWinText", "path"),
        ("useJoinedText", ""),
        ("useBaseText", ""),
        ("usePosixText", ""),
        ("useViaHome", "os"),
        ("useViaJoin", ""),
        ("useHandedText", "os"),
        ("useNamespaceText", "os"),
        ("useHandedJoinText", ""),
        ("throughNamespace", "os"),
    ] {
        let f = function(name);
        assert_eq!(f.external.join(","), modules, "{name}");
        // Nothing else of the facts leaves the function out: it reads the
        // binding and changes nothing.
        assert_eq!(f.reads_state.len(), 1, "{name}: {:?}", f.reads_state);
        assert!(f.writes_state.is_empty(), "{name}: {:?}", f.writes_state);
        assert!(
            f.reads_changing_state.is_empty(),
            "{name}: {:?}",
            f.reads_changing_state
        );
    }

    // So `suggest` leaves the readers out, each for its module.
    let report = suggest(&project, dir.path());
    let has = |code: &str, names: &[&str]| {
        for (name, found) in core_codes(&report, names) {
            assert!(found.iter().any(|c| c == code), "{name}: {found:?}");
        }
    };
    has(
        "io",
        &[
            "sameHome",
            "useHomeText",
            "useLimit",
            "useViaHome",
            "useHandedText",
            "useNamespaceText",
            "throughNamespace",
        ],
    );
    has("framework", &["sameAbs", "useRelText", "useWinText"]);
    let kept = [
        "sameDataFile",
        "useJoinedText",
        "useBaseText",
        "usePosixText",
        "useViaJoin",
        "useHandedJoinText",
    ];
    for (name, found) in core_codes(&report, &kept) {
        assert!(
            !found.iter().any(|c| c == "io" || c == "framework"),
            "{name}: {found:?}"
        );
    }
}

/// Issue #314 (the review of PR #361): what an initializer reads through
/// the namespace of a file of the project counts as what it reads by name
/// does. `` `${root}/a.json` `` gave its readers the module `os`, `root`
/// being set with `homedir()`, and `` `${paths.root}/a.json` `` gave them
/// nothing: the member read was not followed, so a function that only
/// compares with it stayed a candidate no core can hold. A name only an
/// outside module passed on whole can give (`handed.homedir()`,
/// `handed.ts` being `export * from "node:os"`) was not found either: the
/// file's exports do not list it. A namespace inside a namespace, a
/// renamed re-export and `export *` of a file of the project lead to the
/// same binding; its globals come along (`Date.now()`), and so does a
/// global the file has under a name of its own (`paths.random()`); what a
/// core can write of `node:path` stays in reach.
#[test]
fn ts_facts_follow_what_an_initializer_reads_through_a_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("through");
    let src = project.join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &src.join("paths.ts"),
        r#"import { homedir } from "node:os";

export const root = `${homedir()}/.app`;
export const stamp = `${Date.now()}`;
export const plain = "plain";
export const { random } = Math;
export const clock = Date;
"#,
    );
    write(&src.join("handed.ts"), "export * from \"node:os\";\n");
    write(&src.join("pathLike.ts"), "export * from \"node:path\";\n");
    write(
        &src.join("mid.ts"),
        r#"export * as inner from "./paths.ts";
export { root as again } from "./paths.ts";
export * from "./paths.ts";
"#,
    );
    write(
        &src.join("conf.ts"),
        r#"import * as handed from "./handed.ts";
import * as mid from "./mid.ts";
import * as pathLike from "./pathLike.ts";
import { root } from "./paths.ts";
import * as paths from "./paths.ts";

export const byName = `${root}/a.json`;
export const member = `${paths.root}/a.json`;
export const byKey = `${paths["root"]}/a.json`;
export const inner = `${mid.inner.root}/a.json`;
export const renamed = `${mid.again}/a.json`;
export const starred = `${mid.root}/a.json`;
export const further = `${member}/more`;
export const stamped = `${paths.stamp}/a.json`;
export const drawn = `${paths.random()}`;
export const clocked = `${mid.inner.clock.now()}`;
export const plainText = `${paths.plain}/a.json`;
export const starHome = `${handed.homedir()}/a.json`;
export const starEol = `a.json${handed.EOL}`;
export const starResolve = `${pathLike.resolve("a")}/a.json`;
export const starJoin = `${pathLike.join("a", "b")}${pathLike.posix.sep}`;
"#,
    );
    write(
        &src.join("core.ts"),
        r#"import {
  byKey, byName, clocked, drawn, further, inner, member, plainText, renamed, stamped, starEol, starHome, starJoin,
  starResolve, starred,
} from "./conf.ts";
import * as conf from "./conf.ts";

export function isByName(p: string): boolean { return p === byName; }
export function isMember(p: string): boolean { return p === member; }
export function isByKey(p: string): boolean { return p === byKey; }
export function isInner(p: string): boolean { return p === inner; }
export function isRenamed(p: string): boolean { return p === renamed; }
export function isStarred(p: string): boolean { return p === starred; }
export function isFurther(p: string): boolean { return p === further; }
export function isStamped(p: string): boolean { return p === stamped; }
export function isDrawn(p: string): boolean { return p === drawn; }
export function isClocked(p: string): boolean { return p === clocked; }
export function isPlainText(p: string): boolean { return p === plainText; }
export function isStarHome(p: string): boolean { return p === starHome; }
export function isStarEol(p: string): boolean { return p === starEol; }
export function isStarResolve(p: string): boolean { return p === starResolve; }
export function isStarJoin(p: string): boolean { return p === starJoin; }
export function throughConf(p: string): boolean { return p === conf.member; }
"#,
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        f.unwrap_or_else(|| panic!("{id}"))
    };
    for (name, modules, globals) in [
        ("isByName", "os", ""),
        ("isMember", "os", ""),
        ("isByKey", "os", ""),
        ("isInner", "os", ""),
        ("isRenamed", "os", ""),
        ("isStarred", "os", ""),
        ("isFurther", "os", ""),
        ("isStamped", "", "Date,Date.now"),
        ("isDrawn", "", "Math.random"),
        ("isClocked", "", "Date,Date.now"),
        ("isPlainText", "", ""),
        ("isStarHome", "os", ""),
        ("isStarEol", "os", ""),
        ("isStarResolve", "path", ""),
        ("isStarJoin", "", ""),
        ("throughConf", "os", ""),
    ] {
        let f = function(name);
        assert_eq!(f.external.join(","), modules, "{name}");
        assert_eq!(f.builtins.join(","), globals, "{name}");
        // Nothing else of the facts leaves the function out: it reads the
        // binding and changes nothing.
        assert_eq!(f.reads_state.len(), 1, "{name}: {:?}", f.reads_state);
        assert!(f.writes_state.is_empty(), "{name}: {:?}", f.writes_state);
        assert!(
            f.reads_changing_state.is_empty(),
            "{name}: {:?}",
            f.reads_changing_state
        );
    }

    // So `suggest` leaves the readers out, each for what its binding needs.
    let report = suggest(&project, dir.path());
    let has = |code: &str, names: &[&str]| {
        for (name, found) in core_codes(&report, names) {
            assert!(found.iter().any(|c| c == code), "{name}: {found:?}");
        }
    };
    has(
        "io",
        &[
            "isByName",
            "isMember",
            "isByKey",
            "isInner",
            "isRenamed",
            "isStarred",
            "isFurther",
            "isStarHome",
            "isStarEol",
            "throughConf",
        ],
    );
    has("framework", &["isStarResolve"]);
    has("nondeterministic", &["isStamped", "isDrawn", "isClocked"]);
    for (name, found) in core_codes(&report, &["isPlainText", "isStarJoin"]) {
        let left_out = ["io", "framework", "nondeterministic"];
        assert!(
            !found.iter().any(|c| left_out.contains(&c.as_str())),
            "{name}: {found:?}"
        );
    }
}

/// Issue #314 (the review of PR #361): a function that takes members a
/// core can write out of a `node:path` another file passes on (`const {
/// join } = path`) stays what it was before issue #353, a candidate. Only
/// a member read (`path.join`) counted as the core's to write, so taking
/// `join` out of the module was a use of the whole module and left the
/// function out as `framework`, though the core calls the same
/// `js::path_join`. The rule is the pattern's: every name it takes is one
/// of the members a core can write, by its own name, another one, a string
/// key or with a default, out of `path`, `path.posix` or a namespace that
/// is the module. A name a core cannot write (`resolve`), the rest
/// (`...rest`), a pattern inside the pattern, a computed key, an
/// assignment and `path.win32` are a use of the module as before, and so
/// is the module held under another name (`const p = path`): what is done
/// with `p` afterwards is not followed.
///
/// Only inside a function, whose text a request shows. At module level
/// (`const { join: put } = path`) the pattern stands in no request, and
/// `put(a, "x")` alone does not say what `put` is: a function that uses
/// such a name, or a constant made with one, is left out as before.
#[test]
fn ts_facts_leave_path_members_taken_out_of_the_module_to_a_core() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("apart");
    let src = project.join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &src.join("h.ts"),
        r#"export { default as path } from "node:path";
export * as whole from "node:path";
"#,
    );
    write(
        &src.join("consts.ts"),
        r#"import nodePath from "node:path";
import { path } from "./h.ts";

const { join: put, sep } = path;
const { extname } = nodePath;

export const joined = `${put("a", "b")}${sep}`;
export const ext = `${extname("a.txt")}!`;
export const called = `${(() => { const { basename: b } = path; return b("a/b.txt"); })()}!`;
export function callsPut(a: string): string { return put(a, "x"); }
export function readsSep(a: string): boolean { return a === sep; }
"#,
    );
    write(
        &src.join("core.ts"),
        r#"import { called, ext, joined } from "./consts.ts";
import { path, whole } from "./h.ts";

export function direct(a: string): string { return path.join(a, "x"); }
export function taken(a: string): string { const { join } = path; return join(a, "x"); }
export function renamedKey(a: string): string { const { join: j, sep } = path; return j(a, sep); }
export function stringKey(a: string): string { const { "join": j } = path; return j(a, "x"); }
export function withDefault(a: string): string { const { join = (...parts: string[]) => parts[0] } = path; return join(a, "x"); }
export function ofPosix(a: string): string { const { join } = path.posix; return join(a, "x"); }
export function ofNamespace(a: string): string { const { basename } = whole; return basename(a); }
export function behindCast(a: string): string { const { join } = (path as typeof path); return join(a, "x"); }
export function inClosure(a: string[]): string[] { return a.map((x) => { const { dirname } = path; return dirname(x); }); }
export function held(a: string): string { const p = path; return p.join(a, "x"); }
export function notWritable(a: string): string { const { resolve } = path; return resolve(a, "x"); }
export function oneNotWritable(a: string): string { const { join, resolve } = path; return join(a, resolve("x")); }
export function withRest(a: string): string { const { join, ...rest } = path; return join(a, String(Object.keys(rest).length)); }
export function nested(a: string): string { const { posix: { join } } = path; return join(a, "x"); }
export function assigned(a: string): string { let join: (...parts: string[]) => string; ({ join } = path); return join(a, "x"); }
export function computedKey(a: string, k: "join"): string { const { [k]: j } = path; return j(a, "x"); }
export function ofWin32(a: string): string { const { join } = path.win32; return join(a, "x"); }
export function handedOn(a: string): string { return String(Object.keys(path).length) + a; }
export function isJoined(p: string): boolean { return p === joined; }
export function isExt(p: string): boolean { return p === ext; }
export function isCalled(p: string): boolean { return p === called; }
"#,
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let kept = [
        "core.ts:direct",
        "core.ts:taken",
        "core.ts:renamedKey",
        "core.ts:stringKey",
        "core.ts:withDefault",
        "core.ts:ofPosix",
        "core.ts:ofNamespace",
        "core.ts:behindCast",
        "core.ts:inClosure",
        "core.ts:isCalled",
    ];
    let used = [
        "core.ts:held",
        "core.ts:notWritable",
        "core.ts:oneNotWritable",
        "core.ts:withRest",
        "core.ts:nested",
        "core.ts:assigned",
        "core.ts:computedKey",
        "core.ts:ofWin32",
        "core.ts:handedOn",
        "core.ts:isJoined",
        "core.ts:isExt",
        "consts.ts:callsPut",
        "consts.ts:readsSep",
    ];
    for (ids, modules) in [(&kept[..], ""), (&used[..], "path")] {
        for id in ids {
            let f = facts.facts.functions.iter().find(|f| f.id == *id);
            let f = f.unwrap_or_else(|| panic!("{id}"));
            assert_eq!(f.external.join(","), modules, "{id}");
        }
    }

    // So `suggest` leaves out the functions that use the module, and no
    // other for it.
    let report = suggest(&project, dir.path());
    for id in used {
        let found = codes(entry(&report, id));
        assert!(found.iter().any(|c| c == "framework"), "{id}: {found:?}");
    }
    for id in kept {
        let found = codes(entry(&report, id));
        assert!(
            !found.iter().any(|c| c == "io" || c == "framework"),
            "{id}: {found:?}"
        );
    }
}

/// Issue #314 (the review of PR #361): a function an initializer calls
/// where it is written runs with the initializer, so what it names counts
/// for the readers of the binding as what the initializer names itself
/// does. `` `${(() => homedir())()}/.app` `` named nothing, the body of
/// every function in an initializer being passed over. A function that is
/// not called there is still passed over: one handed to a method, one held
/// in a name. And a function of the project the initializer calls is not
/// read here (`home()`): `suggest` follows the calls of functions, not of
/// initializers, so that reader stays a candidate as before.
#[test]
fn ts_facts_read_a_function_an_initializer_calls_where_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("inplace");
    let src = project.join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &src.join("env.ts"),
        r#"import { homedir } from "node:os";

export function home(): string { return homedir(); }
"#,
    );
    write(
        &src.join("consts.ts"),
        r#"import { homedir } from "node:os";
import { home } from "./env.ts";

export const now = `${(() => `${homedir()}`)()}/.app`;
export const twice = `${(() => (() => homedir())())()}/.app`;
export const stamp = `${(function (): number { return Date.now(); })()}`;
export const plain = `${(() => "plain")()}/.app`;
export const later = `${[1].map(() => homedir()).length}`;
export const inner = `${(() => { const held = () => homedir(); return String(held.length); })()}`;
export const called = `${home()}/.app`;
"#,
    );
    write(
        &src.join("core.ts"),
        r#"import { called, inner, later, now, plain, stamp, twice } from "./consts.ts";

export function isNow(p: string): boolean { return p === now; }
export function isTwice(p: string): boolean { return p === twice; }
export function isStamp(p: string): boolean { return p === stamp; }
export function isPlain(p: string): boolean { return p === plain; }
export function isLater(p: string): boolean { return p === later; }
export function isInner(p: string): boolean { return p === inner; }
export function isCalled(p: string): boolean { return p === called; }
"#,
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        f.unwrap_or_else(|| panic!("{id}"))
    };
    for (name, modules, globals) in [
        ("isNow", "os", ""),
        ("isTwice", "os", ""),
        ("isStamp", "", "Date,Date.now"),
        ("isPlain", "", ""),
        ("isLater", "", ""),
        ("isInner", "", "String"),
        ("isCalled", "", ""),
    ] {
        let f = function(name);
        assert_eq!(f.external.join(","), modules, "{name}");
        assert_eq!(f.builtins.join(","), globals, "{name}");
        assert_eq!(f.reads_state.len(), 1, "{name}: {:?}", f.reads_state);
        assert!(f.writes_state.is_empty(), "{name}: {:?}", f.writes_state);
    }

    let report = suggest(&project, dir.path());
    for (name, found) in core_codes(&report, &["isNow", "isTwice"]) {
        assert!(found.iter().any(|c| c == "io"), "{name}: {found:?}");
    }
    for (name, found) in core_codes(&report, &["isStamp"]) {
        assert!(
            found.iter().any(|c| c == "nondeterministic"),
            "{name}: {found:?}"
        );
    }
    for (name, found) in core_codes(&report, &["isPlain"]) {
        let left_out = ["io", "framework", "nondeterministic"];
        assert!(
            !found.iter().any(|c| left_out.contains(&c.as_str())),
            "{name}: {found:?}"
        );
    }
}

/// Issue #314 (the security review of PR #361): the outside modules a file
/// passes on whole are one list, which every name only they can give and
/// every use of such a name share. What a function names of them is what
/// it was when each use had a list of its own: the list alone (`before`
/// and `after` the functions that add to it, so none of those changed
/// it), named twice, with a module that is not in it (`one.ts` passes a
/// single module on, so its names are that module's), with one that is,
/// with the list of another file, and the same through the initializers
/// of the constants a function reads.
#[test]
fn ts_facts_merge_the_outside_modules_of_names_passed_on_whole() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("merged").join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &src.join("both.ts"),
        "export * from \"node:url\";\nexport * from \"node:os\";\n",
    );
    write(
        &src.join("more.ts"),
        "export * from \"node:os\";\nexport * from \"node:fs\";\n",
    );
    write(&src.join("one.ts"), "export * from \"node:zlib\";\n");
    write(
        &src.join("core.ts"),
        r#"import { fileURLToPath as direct } from "node:url";
import { fileURLToPath as either, pathToFileURL as back } from "./both.ts";
import { homedir as more } from "./more.ts";
import { gzipSync as one } from "./one.ts";

const where = `${either("file:///x")}`;
const there = `${more()}`;

export function before(u: string): string { return either(u); }
export function twice(u: string): string { return either(back(u).href); }
export function withOne(u: string): string { return either(u) + String(one(u)); }
export function withItsOwn(u: string): string { return either(u) + direct(u); }
export function twoLists(u: string): string { return either(u) + more(); }
export function read(p: string): boolean { return p === where; }
export function readBoth(p: string): boolean { return p === where || p === there; }
export function readAndOne(p: string): boolean { return p === where || String(one(p)) === p; }
export function after(u: string): string { return back(u).href; }
export function none(n: number): number { return n + 1; }
"#,
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let external = |name: &str| {
        let id = format!("core.ts:{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        f.unwrap_or_else(|| panic!("{id}")).external.join(",")
    };
    for (name, modules) in [
        ("before", "os,url"),
        ("twice", "os,url"),
        ("withOne", "os,url,zlib"),
        ("withItsOwn", "os,url"),
        ("twoLists", "fs,os,url"),
        ("read", "os,url"),
        ("readBoth", "fs,os,url"),
        ("readAndOne", "os,url,zlib"),
        ("after", "os,url"),
        ("none", ""),
    ] {
        assert_eq!(external(name), modules, "{name}");
    }
}

/// The names only outside modules passed on whole can give, at their worst
/// (issue #314, the security review of PR #361): `stars.ts` passes `k`
/// outside modules on, and of the names only they can give, one is called
/// `uses` times by one function, `names` are called once each by another,
/// and `consts` set a constant each that a third function compares with.
fn passed_on_whole_shapes(src: &Path, k: usize, uses: usize, names: usize, consts: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut stars = String::new();
    for i in 0..k {
        stars.push_str(&format!("export * from \"m{i}\";\n"));
    }
    write(&src.join("stars.ts"), &stars);
    let mut often = String::from(
        "import { n } from \"./stars.ts\";\nexport function often(p: string): void {\n",
    );
    for _ in 0..uses {
        often.push_str("  n(p);\n");
    }
    often.push_str("}\n");
    write(&src.join("uses.ts"), &often);
    let mut each = String::from("import {");
    for i in 0..names {
        each.push_str(&format!(" n{i},"));
    }
    each.push_str(" } from \"./stars.ts\";\nexport function each(p: string): void {\n");
    for i in 0..names {
        each.push_str(&format!("  n{i}(p);\n"));
    }
    each.push_str("}\n");
    write(&src.join("names.ts"), &each);
    let mut same = String::from("import {");
    for i in 0..consts {
        same.push_str(&format!(" v{i},"));
    }
    same.push_str(" } from \"./stars.ts\";\n");
    for i in 0..consts {
        same.push_str(&format!("const c{i} = `${{v{i}()}}`;\n"));
    }
    same.push_str("export function same(p: string): number {\n  let hits = 0;\n");
    for i in 0..consts {
        same.push_str(&format!("  if (p === c{i}) hits += 1;\n"));
    }
    same.push_str("  return hits;\n}\n");
    write(&src.join("consts.ts"), &same);
}

/// The facts of `passed_on_whole_shapes` take time in proportion to its
/// size: four times the modules, uses, names and constants (3000, 60,000,
/// 500 and 500) take less than eight times as long, halfway between work in
/// proportion (four times) and modules times uses or names (sixteen times).
/// Nearer to four a CI runner decides (`in_proportion` in
/// tests/partial_py.rs). Each of the three functions names every module, in
/// order and each once. The modules were listed again for each name, and the
/// list was sorted again at each use.
#[test]
fn ts_facts_of_3000_modules_passed_on_whole_read_in_time() {
    let took = timed(8.0, 0.0, || {
        let mut took = Vec::new();
        for k in [750usize, 3000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            let consts = k / 6;
            passed_on_whole_shapes(&src, k, 20 * k, k / 6, consts);
            let mut modules: Vec<String> = (0..k).map(|i| format!("m{i}")).collect();
            modules.sort();
            let started = Instant::now();
            let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
            took.push(started.elapsed().as_secs_f64());
            let f = |id: &str| {
                let f = facts.facts.functions.iter().find(|f| f.id == id);
                f.unwrap_or_else(|| panic!("{id}"))
            };
            for id in ["uses.ts:often", "names.ts:each", "consts.ts:same"] {
                assert_eq!(f(id).external, modules, "k={k}: {id}");
            }
            let same = f("consts.ts:same");
            assert_eq!(same.reads_state.len(), consts, "k={k}");
            assert_eq!(same.reads_state[0], "consts.ts:c0", "k={k}");
            assert!(
                same.writes_state.is_empty(),
                "k={k}: {:?}",
                same.writes_state
            );
        }
        took
    });
    assert!(
        took[1] < 8.0 * took[0],
        "750 modules {:.2}s, 3000 modules {:.2}s",
        took[0],
        took[1]
    );
}

/// Issue #353: `partial_facts.mjs` takes a core to be able to write these
/// members of `node:path` and nothing else of an outside module. That
/// list is the script's own, in JavaScript, so it is held here against
/// what a request of a TypeScript core lists (the runtime's outline
/// without the names the crate check refuses): each `path_` function says
/// in the first line of its documentation which member it is. A member
/// the runtime gains, or one the check starts to refuse, fails here until
/// the script follows.
#[test]
fn the_path_members_a_ts_core_can_write_are_the_ones_its_requests_list() {
    use std::collections::BTreeSet;

    use rustport::crate_check::CoreRuntime;
    use rustport::fill::prompt::{NodeUse, runtime_outline};
    use rustport::partial::fill::prompt::runtime_for_core;

    let script = fs::read_to_string(repo().join("frontends/ts/partial_facts.mjs")).unwrap();
    // `const NAME = new Set(["a", "b"]);`
    let set = |name: &str| -> BTreeSet<String> {
        let start = format!("const {name} = new Set([");
        let rest = script.split_once(start.as_str());
        let list = rest.and_then(|(_, rest)| rest.split_once("]);"));
        let (list, _) = list.unwrap_or_else(|| panic!("{name}"));
        list.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect()
    };
    let of = |names: &[&str]| -> BTreeSet<String> {
        let names = names.iter().copied();
        names.map(String::from).collect()
    };
    let outline_of = |source: &str| runtime_outline("", "", NodeUse::of(std::iter::once(source)));
    // The members of `node:path` the `path_` functions of an outline are.
    let members_of = |outline: &str| -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut first_doc: Option<&str> = None;
        for line in outline.lines() {
            if let Some(doc) = line.strip_prefix("///") {
                if first_doc.is_none() {
                    first_doc = Some(doc);
                }
                continue;
            }
            if line.starts_with("pub fn path_") {
                let member = first_doc
                    .and_then(|doc| doc.trim_start().strip_prefix("`path."))
                    .and_then(|rest| rest.split_once('('))
                    .unwrap_or_else(|| panic!("{line}: {first_doc:?}"))
                    .0;
                found.insert(member.to_string());
            }
            first_doc = None;
        }
        found
    };

    let whole = outline_of("import path from \"node:path\";\n");
    let shown = runtime_for_core(&whole, CoreRuntime::Js);
    let listed = members_of(&shown);
    let refused: BTreeSet<String> = members_of(&whole).difference(&listed).cloned().collect();
    assert_eq!(refused, of(&["relative", "resolve"]));
    // The values the runtime states and has no function for.
    let values = of(&["delimiter", "sep"]);
    for value in &values {
        let stated = format!("`path.{value}` is ");
        assert!(shown.contains(&stated), "{stated}:\n{shown}");
    }
    let members = set("CORE_PATH_MEMBERS");
    assert_eq!(
        members,
        listed.union(&values).cloned().collect::<BTreeSet<String>>()
    );
    assert_eq!(
        members,
        of(&[
            "basename",
            "delimiter",
            "dirname",
            "extname",
            "format",
            "isAbsolute",
            "join",
            "normalize",
            "parse",
            "sep",
        ])
    );

    // The modules: the ones whose import lists those functions, and
    // `path.posix`, which the script reads as `path`.
    assert!(shown.contains("`path.posix` is `path`"), "{shown}");
    let modules = set("CORE_PATH_MODULES");
    assert_eq!(modules, of(&["path", "path/posix"]));
    for (module, lists) in [
        ("node:path", true),
        ("path", true),
        ("node:path/posix", true),
        ("path/posix", true),
        ("node:path/win32", false),
        ("node:url", false),
    ] {
        let outline = outline_of(&format!("import {{ join }} from \"{module}\";\n"));
        assert_eq!(outline.contains("pub fn path_join("), lists, "{module}");
        let bare = module.strip_prefix("node:").unwrap_or(module);
        assert_eq!(modules.contains(bare), lists, "{module}");
    }
}

/// What a table holds changes with it: a function reading `API.cache`
/// reads what `cache.push(1)` changed (PR #132's security review).
#[test]
fn ts_facts_change_a_table_with_the_module_state_it_holds() {
    let mut lib = String::from(
        r#"import { shared } from "./other.ts";
const cache: number[] = [];
let level = [0];
let on = false;
const FIXED = [1, 2];
function make() { return { cache }; }
const again = () => { if (level.length > 5) { return null; } return [make()]; };
function row(n: number) { return { n, cache }; }
function plain() { const size = () => { return cache; }; size(); return { rows: [1] }; }
export function add(n: number): void { cache.push(n); }
export function raise(): void { level = [level[0] + 1]; }
export function flip(): void { on = !on; }
"#,
    );
    let changing = [
        ("SHORT", "{ cache }"),
        ("LONG", "{ cache: cache }"),
        ("LIST", "[cache]"),
        ("SAME", "cache"),
        ("SPREAD", "{ ...{ cache }, n: 1 }"),
        ("FROZEN", "Object.freeze({ rows: { cache } })"),
        ("MAP", "new Map([[1, cache]])"),
        ("EITHER", "FIXED.length > 1 ? { cache } : null"),
        ("LEVEL", "{ level }"),
        ("SHARED", "{ shared }"),
        ("HOLDER", "{ SHORT }"),
        ("MADE", "make()"),
        ("MADETWICE", "{ rows: again() }"),
        ("FROM", "Array.from([{ cache }])"),
        ("MAPPED", "FIXED.map((n) => ({ n, cache }))"),
        ("BYNAME", "[1, 2].map(row)"),
        (
            "PAIRS",
            "new Map(FIXED.map((n) => [n, { cache }] as const))",
        ),
        ("FOUND", "LIST.find((x) => x.length > 5)"),
        ("GOT", "MAP.get(1)"),
        ("COPIED", "[{ cache }].slice()"),
        ("JOINED", "[{ rows: FIXED }].concat([{ rows: cache }])"),
    ];
    let fixed = [
        ("TABLE", "{ FIXED }"),
        ("COUNT", "{ n: 2 * FIXED.length }"),
        ("LATER", "{ size: () => cache.length }"),
        ("NAMES", "{ cache: 1, level: \"x\" }"),
        ("FLAG", "{ on }"),
        ("CLONE", "structuredClone({ cache })"),
        ("PLAIN", "plain()"),
        ("ROWS", "FIXED.map((n) => ({ n }))"),
        ("HAS", "{ some: LIST.some((x) => x === cache) }"),
    ];
    for (name, value) in changing.iter().chain(&fixed) {
        lib.push_str(&format!(
            "const {name} = {value};\nexport function read{name}(): unknown {{ return {name} === null; }}\n"
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("lib.ts"), &lib);
    write(
        &src.join("other.ts"),
        "export const shared = new Set<number>();\nexport function put(n: number): void { shared.add(n); }\n",
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let changing_reads = |name: &str| {
        let id = format!("lib.ts:read{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        let f = f.unwrap_or_else(|| panic!("{id}"));
        assert_eq!(f.reads_state, [format!("lib.ts:{name}")], "{id}");
        assert_eq!(f.writes_state, [""; 0], "{id}");
        f.reads_changing_state.clone()
    };
    for (name, _) in changing {
        assert_eq!(changing_reads(name), [format!("lib.ts:{name}")], "{name}");
    }
    for (name, _) in fixed {
        assert_eq!(changing_reads(name), [""; 0], "{name}");
    }
}

/// A `map` callback may hand on the elements it is given, and with them the
/// module state they hold; and a binding is a copied primitive by what it
/// starts with, not by its type alone (PR #132's third security review).
#[test]
fn ts_facts_change_a_table_with_the_elements_a_callback_is_handed() {
    let mut lib = String::from(
        r#"const cache: number[] = [];
const TABLES = [{ id: 1, cache }];
const GROWING = [1];
let rows: any[] = [1];
export let empty = null;
let limit: number = 3;
const same = (t: unknown) => t;
export function add(n: number): void { cache.push(n); }
export function grow(n: number): void { GROWING.push(n); }
export function swap(): void { rows = [{ cache }]; }
export function fill(): void { empty = [1] as any; }
export function raise(): void { limit += 1; }
"#,
    );
    let changing = [
        (
            "ELEMENTS",
            "[{ id: 1, cache }].map((t) => ({ ...t, n: 2 }))",
        ),
        ("NAMED", "[{ id: 1, cache }].map(same)"),
        (
            "REDUCED",
            "[{ id: 1, cache }].reduce((all, t) => ({ ...all, ...t }))",
        ),
        ("CONSTANT", "TABLES.map((t) => t)"),
        (
            "FILTERED",
            "TABLES.filter((t) => t.id > 0).map((t) => ({ t }))",
        ),
        (
            "ENTRIES",
            "Object.fromEntries(TABLES.map((t) => [t.id, t]))",
        ),
        // A `let` may hold other elements later: it counts itself.
        ("SWAPPED", "rows.map((t) => t)"),
        ("EMPTY", "{ empty }"),
    ];
    let fixed = [
        // Its own elements are numbers: `GROWING.push` adds none to it.
        ("GROWN", "GROWING.map((n) => ({ n }))"),
        ("LIMIT", "{ limit }"),
    ];
    for (name, value) in changing.iter().chain(&fixed) {
        lib.push_str(&format!(
            "const {name} = {value};\nexport function read{name}(): unknown {{ return {name} === null; }}\n"
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("lib.ts"), &lib);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let changing_reads = |name: &str| {
        let id = format!("lib.ts:read{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        let f = f.unwrap_or_else(|| panic!("{id}"));
        assert_eq!(f.reads_state, [format!("lib.ts:{name}")], "{id}");
        assert_eq!(f.writes_state, [""; 0], "{id}");
        f.reads_changing_state.clone()
    };
    for (name, _) in changing {
        assert_eq!(changing_reads(name), [format!("lib.ts:{name}")], "{name}");
    }
    for (name, _) in fixed {
        assert_eq!(changing_reads(name), [""; 0], "{name}");
    }
}

/// A `let` that starts as a primitive may hold a table later when what it
/// starts with is not written as one: an assertion, a call or another
/// binding may give it a wider type. One written as a primitive is copied
/// where it is named. A `map` or `reduce` callback may also hand on the
/// array itself, its last argument (PR #132's fourth reviews).
#[test]
fn ts_facts_change_a_table_holding_what_may_become_a_table() {
    let mut lib = String::from(
        r#"enum Level { Info, Warn }
const LIMIT = 3;
const cache: number[] = [];
const GROWING = [1];
const none = (): number[] | null => null;
const row = (n: number, i: number, all: number[]) => ({ n, i, all });
let current: number[] | null = null;
current = cache;
const active = current;
let asserted = 0 as number | number[];
let loose = (0 as any);
let called = none();
let either = LIMIT > 2 ? null : [1];
let level = Level.Info;
let count = LIMIT;
let text = String(LIMIT);
let sum = (LIMIT + 1);
let mode = LIMIT > 2 ? "a" : "b";
let least = Infinity;
let typed: string | null = null;
export function add(n: number): void { cache.push(n); }
export function grow(n: number): void { GROWING.push(n); }
export function fill(): void { asserted = [1]; loose = [1]; called = [1]; either = [2]; }
export function raise(): void { level = Level.Warn; count += 1; text = "b"; sum += 1; mode = "b"; least = 1; typed = "c"; }
"#,
    );
    let changing = [
        ("ACTIVE", "{ active }"),
        ("ASSERTED", "{ asserted }"),
        ("LOOSE", "{ loose }"),
        ("CALLED", "{ called }"),
        ("EITHER", "{ either }"),
        ("MAPPED", "GROWING.map((_n, _i, all) => ({ all }))"),
        ("NAMED", "GROWING.map(row)"),
        ("RESTED", "GROWING.map((...given) => given)"),
        (
            "REDUCED",
            "GROWING.reduce((_o: unknown, _n, _i, all) => ({ all }), {})",
        ),
    ];
    let fixed = [
        ("LEVEL", "{ level }"),
        ("COUNT", "{ count }"),
        ("TEXT", "{ text }"),
        ("SUM", "{ sum }"),
        ("MODE", "{ mode }"),
        ("LEAST", "{ least }"),
        ("TYPED", "{ typed }"),
        ("INDEXED", "GROWING.map((n, i) => ({ n, i }))"),
        ("ADDED", "GROWING.reduce((o, n, i) => ({ ...o, n, i }), {})"),
    ];
    for (name, value) in changing.iter().chain(&fixed) {
        lib.push_str(&format!(
            "const {name} = {value};\nexport function read{name}(): unknown {{ return {name} === null; }}\n"
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("lib.ts"), &lib);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let changes = |name: &str| {
        let id = format!("lib.ts:read{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        let f = f.unwrap_or_else(|| panic!("{id}"));
        assert_eq!(f.reads_state, [format!("lib.ts:{name}")], "{id}");
        assert_eq!(f.writes_state, [""; 0], "{id}");
        !f.reads_changing_state.is_empty()
    };
    let names = changing.iter().chain(&fixed).map(|(name, _)| *name);
    let changed: Vec<&str> = names.filter(|name| changes(name)).collect();
    assert_eq!(changed, changing.map(|(name, _)| name));
}

/// The type written on a primitive binding is asked for only where a table
/// holds it and it changes: asked for each of n bindings written `typeof
/// s`, the checker went back over the statements before each (PR #132's
/// fourth security review: 6.6 s for 16000). They take at most twice as
/// long as with the type written out, and a second.
#[test]
fn ts_facts_of_16000_bindings_typed_by_another_read_in_time() {
    let time = |written: &str| {
        let mut lib = String::from(
            "function note(n: number): number { return n; }\nlet s: number | null = 0;\n",
        );
        for i in 0..16000 {
            lib.push_str(&format!("note({i}); let t{i}: {written} = null;\n"));
        }
        lib.push_str("const cache: number[] = [];\nconst API = { cache, t0 };\n");
        lib.push_str("export function add(): void { s = 1; t0 = 1; cache.push(1); }\n");
        lib.push_str("export function f(): unknown { return API === null; }\n");
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        write(&src.join("package.json"), "{\"type\": \"module\"}\n");
        write(&src.join("lib.ts"), &lib);
        let start = std::time::Instant::now();
        let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
        let took = start.elapsed();
        let f = facts.facts.functions.iter().find(|f| f.id == "lib.ts:f");
        assert_eq!(f.unwrap().reads_changing_state, ["lib.ts:API"], "{written}");
        took
    };
    let (plain, by_name) = (time("number | null"), time("typeof s"));
    println!("16000 bindings: number | null {plain:?}, typeof s {by_name:?}");
    assert!(
        by_name <= plain * 2 + std::time::Duration::from_secs(1),
        "number | null: {plain:?}, typeof s: {by_name:?}"
    );
}

/// What a callback hands back is walked one by one: handed over as the
/// arguments of one call, 130000 `return`s ended the script (PR #133's
/// second security review).
#[test]
fn ts_facts_read_a_callback_of_130000_returns() {
    let lib = format!(
        "export function f(ks: string[], m: any): void {{ const rows: any = ks.map((k): any => ks.map((j): any => {{ {} }})); rows[0][0].n = 1; }}\n",
        "return m; ".repeat(130_000)
    );
    let params = params_changed(&[("lib.ts", &lib)], "returns");
    assert_eq!(params["lib.ts:f"], ["m"]);
}

/// The type of a value put in a literal is the one its name is declared
/// with: asked for what it is there, the checker went back over the
/// statements before each literal (PR #133's first security review: 10 s
/// for 16000 names where main took 1). Literals take at most twice as long
/// as names given the values, and a second. An element read by its index
/// and what a method gives went the same way until the second one (47 s for
/// 16000).
#[test]
fn ts_facts_of_32000_literals_holding_one_variable_read_in_time() {
    let time = |name: &str, member: &str, element: &str, given: &str| {
        let mut lib = String::from(
            "type Row = { n: number };\ntype Held = { row: Row | null; rows: Row[]; first(): Row };\nfunction note(n: number): number { return n; }\nexport function f(a: Row, b: Held): void {\n  let s: Row | null = a;\n  const t: Held = b;\n",
        );
        for i in 0..8000 {
            lib.push_str(&format!(
                "  note({i}); const x{i}: any = {name}; x{i}[0].n = 1; const y{i}: any = {member}; y{i}[0].n = 1; const z{i}: any = {element}; z{i}[0].n = 1; const w{i}: any = {given}; w{i}[0].n = 1;\n"
            ));
        }
        lib.push_str("}\n");
        let start = std::time::Instant::now();
        let params = params_changed(&[("lib.ts", &lib)], name);
        assert_eq!(params["lib.ts:f"], ["a", "b"], "{name}");
        start.elapsed()
    };
    let (plain, held) = (
        time("s", "t.row", "t.rows[0]", "t.first()"),
        time("[s]", "[t.row]", "[t.rows[0]]", "[t.first()]"),
    );
    println!("32000 values: named {plain:?}, in literals {held:?}");
    assert!(
        held <= plain * 2 + std::time::Duration::from_secs(1),
        "named: {plain:?}, in literals: {held:?}"
    );
}

/// n tables holding one `let` that is assigned once before them: asked for
/// each table's type, the checker went back over the statements before it,
/// 1.1 s for 4000 and 14 to 22 s for 16000 (PR #132's third security
/// review). Four times the tables take at most four times as long and a
/// second.
#[test]
fn ts_facts_of_16000_tables_holding_one_variable_read_in_time() {
    let time = |n: usize| {
        let mut lib = String::from(
            "function note(n: number): number { return n; }\nlet s: number[] | null = [1];\ns = [2];\n",
        );
        for i in 0..n {
            lib.push_str(&format!(
                "note({i}); const t{i} = {{ s }}; const u{i} = {{ t{i} }};\n"
            ));
        }
        let last = n - 1;
        lib.push_str(&format!(
            "export function add(): void {{ s!.push(1); }}\nexport function f(): unknown {{ return u{last} === null; }}\n"
        ));
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        write(&src.join("package.json"), "{\"type\": \"module\"}\n");
        write(&src.join("lib.ts"), &lib);
        let start = std::time::Instant::now();
        let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
        let took = start.elapsed();
        let f = facts.facts.functions.iter().find(|f| f.id == "lib.ts:f");
        assert_eq!(
            f.unwrap().reads_changing_state,
            [format!("lib.ts:u{last}")],
            "{n}"
        );
        took
    };
    let (small, large) = (time(4000), time(16000));
    println!("tables holding one variable: 4000 {small:?}, 16000 {large:?}");
    assert!(
        large <= small * 4 + std::time::Duration::from_secs(1),
        "4000: {small:?}, 16000: {large:?}"
    );
}

/// A standard method the project replaces runs project code (issue #99,
/// Argus on PR #100): with `Map.prototype.get` assigned, `.get` on a module
/// Map is a write and `.has` stays a read. `Object.defineProperty` with a
/// literal key and the `spyOn` of a test library (outside the project)
/// change that member only; a prototype handed to any other call, or with a
/// key not written out, may change every standard method.
#[test]
fn ts_facts_take_a_replaced_standard_method_as_a_write() {
    let lib = "const BY = new Map<string, number>([[\"a\", 1]]);\nconst NAMES = [\"a\", \"b\"];\nexport function rGet(k: string): number {\n  return BY.get(k) ?? 0;\n}\nexport function rHas(k: string): boolean {\n  return BY.has(k);\n}\nexport function rNames(): string {\n  return NAMES.join(\",\");\n}\n";
    for (patch, written) in [
        (
            "Map.prototype.get = function (this: Map<unknown, unknown>, k: unknown) {\n  this.clear();\n  return k;\n};\n",
            &["rGet"][..],
        ),
        (
            "Object.defineProperty(Array.prototype, \"join\", { value: () => \"\" });\n",
            &["rNames"][..],
        ),
        (
            "import { vi } from \"vitest\";\nvi.spyOn(Map.prototype, \"get\");\n",
            &["rGet"][..],
        ),
        (
            "Object.defineProperties(Map.prototype, { has: { value: () => true } });\n",
            &["rGet", "rHas", "rNames"][..],
        ),
        (
            "const k = \"join\";\nObject.defineProperty(Array.prototype, k, { value: () => \"\" });\n",
            &["rGet", "rHas", "rNames"][..],
        ),
        (
            "const t = {\n  spyOn(o: object, k: string): void {\n    Object.assign(o, { [k]: null, get: null });\n  },\n};\nt.spyOn(Map.prototype, \"has\");\n",
            &["rGet", "rHas", "rNames"][..],
        ),
        // A name for the prototype itself: any member may be set through
        // it. A name for one of its methods changes nothing.
        (
            "export const AP = Array.prototype;\n",
            &["rGet", "rHas", "rNames"][..],
        ),
        ("export const push = Array.prototype.push;\n", &[][..]),
        (
            "export function n(xs: number[]): number {\n  return Array.prototype.indexOf.call(xs, 1);\n}\n",
            &[][..],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        write(&src.join("package.json"), "{\"type\": \"module\"}\n");
        write(&src.join("lib.ts"), lib);
        write(&src.join("patch.ts"), patch);
        let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
        for name in ["rGet", "rHas", "rNames"] {
            let f = facts
                .facts
                .functions
                .iter()
                .find(|f| f.id == format!("lib.ts:{name}"))
                .unwrap();
            assert_eq!(
                !f.writes_state.is_empty(),
                written.contains(&name),
                "{patch} {name}: {:?}",
                f.writes_state
            );
        }
    }
}

/// A function that changes its parameter through another name changes its
/// argument (issue #99, Momus's handed probe on PR #100's second review):
/// through a local, a loop variable, a callback parameter, a destructured
/// parameter or `arguments`. It is left out itself, and a function handing
/// it module state writes that state. Summing the parameter, changing a
/// reduce accumulator that starts as a new array, or changing the new array
/// a standard method made of primitives (`s.trim().split(..)`, `w.map(..)`)
/// changes nothing; an element of a filtered array of objects is shared.
#[test]
fn ts_facts_take_a_parameter_changed_through_another_name() {
    let core = r#"function h1(a: number[]): number {
  const b = a;
  b.push(1);
  return b.length;
}
const T1 = [1, 2, 3];
export function g1(): number { return h1(T1); }

function h3(a: { n: number }[]): number {
  for (const r of a) r.n += 1;
  return a.length;
}
const T3 = [{ n: 1 }, { n: 2 }];
export function g3(): number { return h3(T3); }

function h6(a: { n: number }[]): number {
  return a.reduce((s, x) => {
    x.n = 0;
    return s + 1;
  }, 0);
}
const T6 = [{ n: 1 }, { n: 2 }];
export function g6(): number { return h6(T6); }

function h7({ rows }: { rows: number[] }): number {
  rows.push(1);
  return rows.length;
}
const T7 = { rows: [1, 2] };
export function g7(): number { return h7(T7); }

function h8(a: number[]): number {
  (arguments[0] as number[]).push(1);
  return a.length;
}
const T8 = [1, 2];
export function g8(): number { return h8(T8); }

function h12(a: number[]): number {
  let s = 0;
  for (const x of a) s += x;
  return s;
}
const T12 = [1, 2, 3];
export function g12(): number { return h12(T12); }

function h14(a: number[]): number {
  return a.reduce((acc: number[], x) => {
    acc.push(x * 2);
    return acc;
  }, []).length;
}
const T14 = [1, 2, 3];
export function g14(): number { return h14(T14); }

function h15(s: string): number {
  const parts = s.trim().split(" ");
  parts.pop();
  return parts.length;
}
export function g15(): number { return h15("a b"); }

function h16(w: number[]): number {
  const shares = w.map((x) => x * 2);
  shares[0] += 1;
  return shares[0];
}
const T16 = [1, 2];
export function g16(): number { return h16(T16); }

function h17(a: { n: number }[]): number {
  const kept = a.filter((r) => r.n > 0);
  kept[0].n = 0;
  return kept.length;
}
const T17 = [{ n: 1 }];
export function g17(): number { return h17(T17); }
"#;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("core.ts"), core);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for (n, param) in [
        ("1", "a"),
        ("3", "a"),
        ("6", "a"),
        ("7", "arg0"),
        ("8", "arguments"),
        ("17", "a"),
    ] {
        let h = function(&format!("h{n}"));
        assert!(
            h.mutated_params.iter().any(|p| p == param),
            "h{n}: {:?}",
            h.mutated_params
        );
        assert_eq!(
            function(&format!("g{n}")).writes_state,
            [format!("core.ts:T{n}")],
            "g{n}"
        );
    }
    for n in ["12", "14", "15", "16"] {
        assert!(function(&format!("h{n}")).mutated_params.is_empty(), "h{n}");
        assert!(function(&format!("g{n}")).writes_state.is_empty(), "g{n}");
    }
}

/// Either side of `??` and `||`, the right of `&&` and either branch of `?:`
/// may be the value a function changes (issue #101, Momus's handed2 h3 to
/// h5 on PR #100's third review): through a local (`const xs = a ?? []`,
/// the corpus's `measureTextNode` with `own ? node : node.parentNode`), in
/// place (`(a ?? []).push(1)`, `(first ? a : b).n = 0`) or as a callback's
/// receiver. The condition of `?:` is only tested, the left of `&&` is the
/// value only when falsy (`ok && a` changes `a` alone, and `flag && [n]`
/// nothing handed: Momus's note 1 on PR #105), and a count read through
/// `??` changes nothing.
#[test]
fn ts_facts_take_a_parameter_changed_through_either_side() {
    let core = r#"type Row = { n: number };
type Node = { parentNode: Node | null; cache?: number };
function h3(a?: number[]): number {
  const xs = a ?? [];
  xs.push(1);
  return xs.length;
}
const T3 = [1, 2];
export function g3(): number { return h3(T3); }
function h4(a: number[] | undefined): number {
  const xs = a || [];
  xs.push(1);
  return xs.length;
}
const T4 = [1, 2];
export function g4(): number { return h4(T4); }
function h5(a: number[], use: boolean): number {
  const xs = use ? a : [];
  xs.push(1);
  return xs.length;
}
const T5 = [1, 2];
export function g5(): number { return h5(T5, true); }
function h6(a: number[], ok: boolean): number {
  const xs = ok && a;
  if (xs) xs.push(1);
  return a.length;
}
const T6 = [1, 2];
export function g6(): number { return h6(T6, true); }
function h7(node: Node, own: boolean): number {
  const elem = own ? node : node.parentNode;
  if (elem) elem.cache = 1;
  return 0;
}
const T7: Node = { parentNode: null };
export function g7(): number { return h7(T7, true); }
function h8(a: Row, b: Row, first: boolean): number {
  const r = first ? a : b;
  r.n = 0;
  return 0;
}
const T8: Row = { n: 1 };
export function g8(): number { return h8({ n: 2 }, T8, false); }
function h9(a?: number[]): number {
  (a ?? []).push(1);
  return 0;
}
const T9 = [1, 2];
export function g9(): number { return h9(T9); }
function h10(a: Row, b: Row, first: boolean): number {
  (first ? a : b).n = 0;
  return 0;
}
const T10: Row = { n: 1 };
export function g10(): number { return h10(T10, { n: 2 }, true); }
function h11(a?: Row[]): number {
  (a ?? []).forEach((r) => {
    r.n = 0;
  });
  return 0;
}
const T11: Row[] = [{ n: 1 }];
export function g11(): number { return h11(T11); }
function h12(a: number[] | null, b: number[] | null): number {
  const first = a ?? b;
  const xs = first || [];
  xs.push(1);
  return xs.length;
}
const T12 = [1, 2];
export function g12(): number { return h12(null, T12); }
function c1(a: number[] | undefined): number {
  const xs = a ? [0] : [];
  xs.push(1);
  return xs.length;
}
function c2(a?: number[]): number {
  const n = (a ?? []).length;
  return n + 1;
}
function c3(a: number[], ok: boolean): number {
  const xs = ok ? [0] : [];
  xs.push(a.length);
  return xs.length;
}
function c4(flag: boolean, n: number): number {
  const xs = flag && [n];
  if (xs) xs.push(n + 1);
  return xs ? xs.length : 0;
}
const C = [1, 2];
export function gc1(): number { return c1(C); }
export function gc2(): number { return c2(C); }
export function gc3(): number { return c3(C, true); }
"#;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("core.ts"), core);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for (n, params) in [
        ("3", &["a"][..]),
        ("4", &["a"]),
        ("5", &["a"]),
        ("6", &["a"]),
        ("7", &["node"]),
        ("8", &["a", "b"]),
        ("9", &["a"]),
        ("10", &["a", "b"]),
        ("11", &["a"]),
        ("12", &["a", "b"]),
    ] {
        assert_eq!(function(&format!("h{n}")).mutated_params, params, "h{n}");
        assert_eq!(
            function(&format!("g{n}")).writes_state,
            [format!("core.ts:T{n}")],
            "g{n}"
        );
    }
    for n in ["1", "2", "3"] {
        assert!(function(&format!("c{n}")).mutated_params.is_empty(), "c{n}");
        assert!(function(&format!("gc{n}")).writes_state.is_empty(), "gc{n}");
    }
    // The left of `&&` is no array (Momus's a8 on PR #105).
    assert!(function("c4").mutated_params.is_empty());
}

/// A copy of a parameter's array (`a.slice()`, `entries.map(..)`,
/// `a.filter(..)`) shares at most its elements (issue #101, Momus's note 2
/// on PR #100's third review): changing the copy itself (`push`, `sort`,
/// `pop`, `xs[0] = v`, `xs.length = 0`, `delete xs[0]`) changes no
/// parameter, as in the corpus's `featuredPicks` (`k1`), so a function
/// handing it module state writes nothing. Changing an element reached
/// through the copy (`xs[0].n = 0`, a loop variable, a callback parameter,
/// a found element, an element array's `push`, a part of a mapped object)
/// still changes it, and so does changing the array itself through no
/// copy, or through the `slice()` of a type that is no array (`m11`). Each
/// copy method added for this (`map`, `flat`, `flatMap`) has a function
/// whose only copy it is (`k10` to `k12`).
#[test]
fn ts_facts_take_a_changed_copy_as_no_changed_parameter() {
    let core = r#"type Row = { n: number };
function k1(entries: readonly Row[]): Row[] {
  const rows = entries.map((entry) => ({ entry, value: entry.n }));
  const official = rows.filter((row) => row.value > 0);
  official.sort((a, b) => a.value - b.value);
  return official.map((row) => row.entry);
}
function k2(a: Row[]): number {
  const xs = a.slice();
  xs.push({ n: 1 });
  return xs.length;
}
function k3(a: Row[]): number {
  const xs = a.filter((r) => r.n > 0);
  xs.sort((p, q) => p.n - q.n);
  return xs.length;
}
function k4(a: Row[]): number {
  const next = a.slice();
  next[0] = { n: 0 };
  return next.length;
}
function k5(a: Row[]): number {
  const xs = a.concat([]);
  xs.length = 0;
  return a.length;
}
function k6(a: Row[]): number {
  const xs = a.slice().reverse();
  xs.pop();
  return xs.length;
}
function k7(a: Row[]): number {
  const xs = a.slice();
  delete xs[0];
  return xs.length;
}
function k8(a: { rows: Row[] }): number {
  const rows = a.rows.slice();
  rows.push({ n: 1 });
  return rows.length;
}
function k9(a?: Row[]): number {
  const xs = (a ?? []).slice();
  xs.push({ n: 1 });
  return xs.length;
}
const TK2: Row[] = [{ n: 1 }];
const TK3: Row[] = [{ n: 1 }];
const TK4: Row[] = [{ n: 1 }];
const TK5: Row[] = [{ n: 1 }];
const TK6: Row[] = [{ n: 1 }];
const TK7: Row[] = [{ n: 1 }];
const TK8 = { rows: [{ n: 1 }] };
const TK9: Row[] = [{ n: 1 }];
export function gk2(): number { return k2(TK2); }
export function gk3(): number { return k3(TK3); }
export function gk4(): number { return k4(TK4); }
export function gk5(): number { return k5(TK5); }
export function gk6(): number { return k6(TK6); }
export function gk7(): number { return k7(TK7); }
export function gk8(): number { return k8(TK8); }
export function gk9(): number { return k9(TK9); }
function m1(a: Row[]): number {
  const xs = a.slice();
  xs[0].n = 0;
  return 0;
}
function m2(a: Row[]): number {
  const kept = a.filter((r) => r.n > 0);
  kept[0].n = 0;
  return kept.length;
}
function m3(a: Row[]): number {
  for (const r of a.slice()) r.n = 0;
  return 0;
}
function m4(a: Row[]): number {
  a.filter((r) => r.n > 0).forEach((r) => {
    r.n = 0;
  });
  return 0;
}
function m5(a: Row[][]): number {
  const xs = a.slice();
  xs[0].push({ n: 1 });
  return 0;
}
function m6(entries: Row[]): number {
  const rows = entries.map((entry) => ({ entry }));
  rows[0].entry.n = 0;
  return 0;
}
function m7(a: Row[]): number {
  const xs = a.slice();
  const first = xs.find((r) => r.n > 0);
  if (first) first.n = 0;
  return 0;
}
function m8(a: Row[]): number {
  const xs = a;
  xs.sort((p, q) => p.n - q.n);
  return 0;
}
function m9(a: Row[]): number {
  const xs = a.sort((p, q) => p.n - q.n);
  xs.push({ n: 1 });
  return 0;
}
function m10(a: { rows: Row[] }): number {
  const rows = a.rows;
  rows.push({ n: 1 });
  return 0;
}
type Box = { n: number; slice(): Box };
function m11(a: Box): number {
  const b = a.slice();
  b.n = 0;
  return 0;
}
function k10(a: Row[]): number {
  const xs = a.map((r) => r);
  xs.push({ n: 1 });
  return xs.length;
}
function k11(a: Row[][]): number {
  const xs = a.flat();
  xs.push({ n: 1 });
  return xs.length;
}
function k12(a: Row[]): number {
  const xs = a.flatMap((r) => [r]);
  xs.push({ n: 1 });
  return xs.length;
}
function m12(a: Row[]): number {
  const xs = a.map((r) => r);
  xs[0].n = 0;
  return 0;
}
const TM1: Row[] = [{ n: 1 }];
const TM2: Row[] = [{ n: 1 }];
const TM3: Row[] = [{ n: 1 }];
const TM4: Row[] = [{ n: 1 }];
const TM5: Row[][] = [[{ n: 1 }]];
const TM6: Row[] = [{ n: 1 }];
const TM7: Row[] = [{ n: 1 }];
const TM8: Row[] = [{ n: 1 }];
const TM9: Row[] = [{ n: 1 }];
const TM10 = { rows: [{ n: 1 }] };
export function gm1(): number { return m1(TM1); }
export function gm2(): number { return m2(TM2); }
export function gm3(): number { return m3(TM3); }
export function gm4(): number { return m4(TM4); }
export function gm5(): number { return m5(TM5); }
export function gm6(): number { return m6(TM6); }
export function gm7(): number { return m7(TM7); }
export function gm8(): number { return m8(TM8); }
export function gm9(): number { return m9(TM9); }
export function gm10(): number { return m10(TM10); }
"#;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("core.ts"), core);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for n in 1..=9 {
        let k = function(&format!("k{n}"));
        assert!(k.mutated_params.is_empty(), "k{n}: {:?}", k.mutated_params);
        if n > 1 {
            assert!(function(&format!("gk{n}")).writes_state.is_empty(), "gk{n}");
        }
    }
    // A `slice` that is no array's: what it returns may be the parameter.
    assert_eq!(function("m11").mutated_params, ["a"]);
    // The copies `map`, `flat` and `flatMap` alone (`k1` also filters).
    for k in ["k10", "k11", "k12"] {
        assert!(function(k).mutated_params.is_empty(), "{k}");
    }
    assert_eq!(function("m12").mutated_params, ["a"]);
    for n in 1..=10 {
        let param = if n == 6 { "entries" } else { "a" };
        assert_eq!(function(&format!("m{n}")).mutated_params, [param], "m{n}");
        assert_eq!(
            function(&format!("gm{n}")).writes_state,
            [format!("core.ts:TM{n}")],
            "gm{n}"
        );
    }
}

/// What a copy is made from (Momus's note 2 on PR #105): an array, a
/// readonly array, a tuple, a union of them or a type parameter bound to
/// one, seen without `null` and `undefined` (`a?.slice()`, also when the
/// type parameter's bound holds `undefined`). Changing only such a copy
/// changes no parameter, so a function handing the copying function module
/// state writes nothing.
#[test]
fn ts_facts_take_a_copy_of_unions_tuples_and_type_parameters() {
    let core = r#"type Row = { n: number };
type Row2 = { n: number; tag: string };
function c1(a?: Row[]): number {
  const xs = a?.slice() ?? [];
  xs.sort((p, q) => p.n - q.n);
  return xs.length;
}
function c2(a: Row[] | Row2[]): number {
  const xs = a.slice();
  xs.reverse();
  return xs.length;
}
function c3(a: [Row, Row]): number {
  const xs = a.slice();
  xs.reverse();
  return xs.length;
}
function c4<T extends Row[]>(a: T): number {
  const xs = a.slice();
  xs.reverse();
  return xs.length;
}
function c5<T extends Row[] | undefined>(a: T): number {
  const xs = a?.slice() ?? [];
  xs.reverse();
  return xs.length;
}
const TC1: Row[] = [{ n: 1 }];
const TC4: Row[] = [{ n: 1 }];
export function gc1(): number { return c1(TC1); }
export function gc4(): number { return c4(TC4); }
"#;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("core.ts"), core);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for name in ["c1", "c2", "c3", "c4", "c5"] {
        let f = function(name);
        assert!(
            f.mutated_params.is_empty(),
            "{name}: {:?}",
            f.mutated_params
        );
    }
    for name in ["gc1", "gc4"] {
        assert!(function(name).writes_state.is_empty(), "{name}");
    }
}

/// An element of a copy changed in place, with no local name, is an
/// element of the receiver (Argus's note 1 (1) and Momus's note 3 on PR
/// #105): `a.slice()[0].n = 1`, the `filter`, `find`, `map` and `toSorted`
/// element writes, through a copy of a copy and through either side, also
/// on module state. Changing such a copy itself in place changes no
/// parameter (`p1` to `p5`), unless its type shows no copy (`any`, a class
/// extending `Array`, whose `slice` may hand back itself), as a local name
/// holding it is judged (`e11`); `Bag` declares no `slice` of its own,
/// which would make no `slice` of this project a copy (issue #107,
/// `ts_facts_take_no_copy_of_a_method_the_project_replaces`). A `sort`,
/// `reverse`, `fill` or `copyWithin` between the copy and the element
/// write hands back the copy
/// (`e12` to `e17`, issue #107: PR #105's second review, Argus's
/// recommendation 1 and Momus's item 1), while one that changes only the
/// copy changes no parameter (`p6` to `p8`). `e18` writes 70 `.next`
/// links past a `reverse` and a copy, beyond the 64 steps of the
/// either-side walk, so only the single walk (`writeRoot`) reaches its
/// root: a link that writes itself (`.xs.pop()!`) would let the either-side
/// walk reach it from the first `pop`.
#[test]
fn ts_facts_take_an_element_changed_through_an_unnamed_copy() {
    let core = r#"type Row = { n: number };
class Bag extends Array<Row> {}
function p1(a: Row[]): number {
  a.slice()[0] = { n: 1 };
  return 0;
}
function p2(a: Row[]): number {
  a.filter((r) => r.n > 0).push({ n: 2 });
  return 0;
}
function p3(a: Row[], b: Row[], f: boolean): number {
  (f ? a : b).slice()[0] = { n: 1 };
  return 0;
}
function p4(a: Row[]): number {
  delete a.slice()[0];
  return 0;
}
function p5(a: [Row, Row], r: readonly Row[]): number {
  a.slice().reverse();
  r.filter((x) => x.n > 0).push({ n: 1 });
  return 0;
}
function e1(a: Row[]): number {
  a.slice()[0].n = 1;
  return 0;
}
function e2(a: Row[]): number {
  a.filter((r) => r.n > 0)[0].n = 0;
  return 0;
}
function e3(a: Row[]): number {
  a.slice().at(0)!.n = 1;
  return 0;
}
function e4(a: Row[]): number {
  a.slice().find((r) => r.n > 0)!.n = 1;
  return 0;
}
function e5(a: Row[]): number {
  a.map((r) => r)[0].n = 1;
  return 0;
}
function e6(a: Row[]): number {
  a.toSorted((p, q) => p.n - q.n).at(0)!.n = 1;
  return 0;
}
function e7(a: Row[][]): number {
  a.slice().filter((r) => r.length > 0)[0].push({ n: 1 });
  return 0;
}
function e8(a: Row[], b: Row[], f: boolean): number {
  (f ? a : b).slice()[0].n = 1;
  return 0;
}
function e9(b: Bag): number {
  b.slice().push({ n: 1 });
  return 0;
}
// eslint-disable-next-line @typescript-eslint/no-explicit-any
function e10(a: any): number {
  a.slice().push(1);
  return 0;
}
function e11(b: Bag): number {
  const xs = b.slice();
  xs.push({ n: 1 });
  return xs.length;
}
function e12(a: Row[]): number {
  a.filter((r) => r.n > 0).sort((p, q) => p.n - q.n)[0].n = 1;
  return 0;
}
function e13(a: Row[]): number {
  a.slice().reverse()[0].n = 1;
  return 0;
}
function e14(a: Row[]): number {
  a.slice().sort((p, q) => p.n - q.n).at(0)!.n = 1;
  return 0;
}
function e15(a: Row[]): number {
  a.toSorted((p, q) => p.n - q.n).reverse()[0].n = 1;
  return 0;
}
function e16(a: Row[]): number {
  a.slice().fill(a[0]).copyWithin(0, 1)[0].n = 1;
  return 0;
}
function e17(a: Row[], b: Row[], f: boolean): number {
  (f ? a : b).slice().sort((p, q) => p.n - q.n)[0].n = 1;
  return 0;
}
function p6(a: Row[]): number {
  a.slice().sort((p, q) => p.n - q.n).push({ n: 1 });
  return 0;
}
function p7(a: Row[]): number {
  a.slice().sort((p, q) => p.n - q.n)[0] = { n: 1 };
  a.slice().reverse();
  a.slice().fill(a[0]);
  return 0;
}
function p8(a: Row[], b: Row[], f: boolean): number {
  (f ? a : b).slice().reverse()[0] = { n: 1 };
  return 0;
}
const TP1: Row[] = [{ n: 1 }];
const TP2: Row[] = [{ n: 1 }];
const TE1: Row[] = [{ n: 1 }];
const TE2: Row[] = [{ n: 1 }];
const TE4: Row[] = [{ n: 1 }];
const TE6: Row[] = [{ n: 1 }];
const TS1: Row[] = [{ n: 1 }];
export function gp1(): number { return p1(TP1); }
export function gp2(): number { return p2(TP2); }
export function ge1(): number { return e1(TE1); }
export function ge2(): number { return e2(TE2); }
export function ge4(): number { return e4(TE4); }
export function ge6(): number { return e6(TE6); }
export function s1(): number {
  TS1.slice()[0].n = 2;
  return 0;
}
type Box = { n: number; next: Box };
function e18(a: Box[]): number {
  a.slice().reverse()[0]/*CHAIN*/.n = 1;
  return 0;
}
"#
    .replace("/*CHAIN*/", &".next".repeat(70));
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("core.ts"), &core);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for name in ["p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"] {
        let f = function(name);
        assert!(
            f.mutated_params.is_empty(),
            "{name}: {:?}",
            f.mutated_params
        );
    }
    for (name, params) in [
        ("e1", &["a"][..]),
        ("e2", &["a"]),
        ("e3", &["a"]),
        ("e4", &["a"]),
        ("e5", &["a"]),
        ("e6", &["a"]),
        ("e7", &["a"]),
        ("e8", &["a", "b"]),
        ("e9", &["b"]),
        ("e10", &["a"]),
        ("e11", &["b"]),
        ("e12", &["a"]),
        ("e13", &["a"]),
        ("e14", &["a"]),
        ("e15", &["a"]),
        ("e16", &["a"]),
        ("e17", &["a", "b"]),
        ("e18", &["a"]),
    ] {
        assert_eq!(function(name).mutated_params, params, "{name}");
    }
    for name in ["gp1", "gp2"] {
        assert!(function(name).writes_state.is_empty(), "{name}");
    }
    for n in ["1", "2", "4", "6"] {
        assert_eq!(
            function(&format!("ge{n}")).writes_state,
            [format!("core.ts:TE{n}")],
            "ge{n}"
        );
    }
    assert_eq!(function("s1").writes_state, ["core.ts:TS1"]);
}

/// A `sort` the project replaces with a polyfill handing back its receiver
/// still hands it back (issue #107): an element written through a copy
/// sorted by it changes the parameter in place (`e1`) as through a local
/// name (`e2`), so the walk follows these methods by name, not only the
/// standard ones; changing the sorted copy itself changes no parameter.
#[test]
fn ts_facts_follow_a_replaced_sort_to_its_receiver() {
    let core = r#"type Row = { n: number };
Array.prototype.sort = function <T>(this: T[]): T[] {
  return this;
};
export function e1(a: Row[]): number {
  a.slice().sort((p, q) => p.n - q.n)[0].n = 1;
  return 0;
}
export function e2(a: Row[]): number {
  const xs = a.slice().sort((p, q) => p.n - q.n);
  xs[0].n = 1;
  return 0;
}
export function c1(a: Row[]): number {
  a.slice().sort((p, q) => p.n - q.n).push({ n: 0 });
  return 0;
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("core.ts"), core);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let params = |name: &str| {
        let id = format!("core.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
            .mutated_params
            .clone()
    };
    assert_eq!(params("e1"), ["a"]);
    assert_eq!(params("e2"), ["a"]);
    assert!(params("c1").is_empty(), "c1: {:?}", params("c1"));
}

/// A written target behind a `<T>x` type assertion or a comma expression
/// (issue #107: PR #105's second review, Argus's note 2 and Momus's item
/// 2): the walks pass the assertion and the comma's right, its value, in
/// place (`t1` to `t7`, also on `any[]` module state, `w1`, `w2`), behind
/// either side (`t5`, `t6`), through a local name (`t8`), past the 64 steps
/// of the either-side walk (`t9`, `t10`: 70 `.next` links, none a write of
/// its own) and in module-level code (`TOP`, `TOP2`,
/// whose readers then read changing state). The comma's left is no value
/// (`u1`, `u4`), and a copy itself stays a copy (`u2`, `u3`).
#[test]
fn ts_facts_follow_type_assertions_and_commas_to_a_written_root() {
    let core = r#"type Row = { n: number };
type Box = { n: number; next: Box };
function t1(a: Row[]): number {
  (<Row[]>a)[0].n = 1;
  return 0;
}
function t2(a: Row[]): number {
  (<Row[]>a.slice())[0].n = 1;
  return 0;
}
function t3(a: Row[]): number {
  (0, a)[0].n = 1;
  return 0;
}
function t4(a: Row[]): number {
  (0, a.slice())[0].n = 1;
  return 0;
}
function t5(a: Row[], b: Row[], f: boolean): number {
  (<Row[]>(f ? a : b))[0].n = 1;
  return 0;
}
function t6(a: Row[], b: Row[], f: boolean): number {
  (0, f ? a : b)[0].n = 1;
  return 0;
}
function t7(a: Row[], x: Row): number {
  (0, a).push(x);
  return 0;
}
function t8(a: Row[]): number {
  const c = (0, a);
  c[0].n = 1;
  return 0;
}
function t9(a: Box[]): number {
  (0, a)[0]/*CHAIN*/.n = 1;
  return 0;
}
function t10(a: Box[]): number {
  (<Box[]>a)[0]/*CHAIN*/.n = 1;
  return 0;
}
function u1(a: Row[], x: Row): number {
  (a, [x]).push(x);
  return 0;
}
function u2(a: Row[], x: Row): number {
  (0, a.slice()).push(x);
  return 0;
}
function u3(a: Row[], x: Row): number {
  (<Row[]>a.slice()).push(x);
  return 0;
}
function u4(a: Row[], x: Row): number {
  const c = (a, [x]);
  c.push(x);
  return 0;
}
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const LOOSE: any[] = [{ n: 1 }];
export function w1(): number {
  (<Row[]>LOOSE)[0].n = 0;
  return 0;
}
export function w2(): number {
  (0, LOOSE)[0].n = 0;
  return 0;
}
const TOP: Row[] = [{ n: 1 }];
const TOP2: Row[] = [{ n: 1 }];
(<Row[]>TOP)[0].n = 2;
(0, TOP2)[0].n = 2;
export function r1(): number {
  return TOP[0].n;
}
export function r2(): number {
  return TOP2[0].n;
}
"#
    .replace("/*CHAIN*/", &".next".repeat(70));
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("core.ts"), &core);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for (name, params) in [
        ("t1", &["a"][..]),
        ("t2", &["a"]),
        ("t3", &["a"]),
        ("t4", &["a"]),
        ("t5", &["a", "b"]),
        ("t6", &["a", "b"]),
        ("t7", &["a"]),
        ("t8", &["a"]),
        ("t9", &["a"]),
        ("t10", &["a"]),
    ] {
        assert_eq!(function(name).mutated_params, params, "{name}");
    }
    for name in ["u1", "u2", "u3", "u4"] {
        let f = function(name);
        assert!(
            f.mutated_params.is_empty(),
            "{name}: {:?}",
            f.mutated_params
        );
    }
    assert_eq!(function("w1").writes_state, ["core.ts:LOOSE"]);
    assert_eq!(function("w2").writes_state, ["core.ts:LOOSE"]);
    assert_eq!(function("r1").reads_changing_state, ["core.ts:TOP"]);
    assert_eq!(function("r2").reads_changing_state, ["core.ts:TOP2"]);
}

/// The either-side walk reads at most 64 steps and used to drop the sides
/// it had not reached (PR #109's first review, Argus's item 1): a long side
/// read first (`?:`'s second branch, the right of `??` and `||`) hid the
/// parameter on the other side, which main still found while that side
/// was a dead end (`sorted`, `commas`, `asserted`, `nullish`, `either`,
/// `pushed`). Main lost it too behind a long chain after either side
/// (`after`) and with a long chain of properties in one (`props`).
/// A walk cut with sides left now writes every parameter, and every local
/// holding a part of module state (`heldSorted`, `heldProps`). A walk that
/// ends within the steps keeps its exact names (`inside`: 64 steps,
/// `insidePairs`, `heldInside`) and a fresh local's copy stays unwritten
/// up to 63 calls behind it (`insideFresh`); one call more is past the
/// steps and counts as a write of every parameter (`pastFresh`: the
/// cost of failing closed).
#[test]
fn ts_facts_take_a_cut_either_side_walk_as_a_write_of_every_parameter() {
    let pairs = |n: usize| ".reverse().sort(by)".repeat(n);
    let core = r#"type Row = { n: number };
type Box = { n: number; next: Box; xs: Row[] };
const by = (p: Row, q: Row): number => p.n - q.n;
function sorted(a: Row[], b: Row[], f: boolean): number {
  (f ? a : b.slice()/*PAIRS30*/)[0].n = 1;
  return 0;
}
function commas(a: Row[], b: Row[], f: boolean): number {
  (f ? a : /*COMMAS30*/b/*CLOSE30*/)[0].n = 1;
  return 0;
}
function asserted(a: Row[], b: Row[], f: boolean): number {
  (f ? a : /*ASSERT60*/b)[0].n = 1;
  return 0;
}
function nullish(a: Row[] | undefined, b: Row[]): number {
  (a ?? b.slice()/*REVERSE70*/)[0].n = 1;
  return 0;
}
function either(a: Row[] | undefined, b: Row[]): number {
  (a || /*COMMAS40*/b/*CLOSE40*/)[0].n = 1;
  return 0;
}
function pushed(a: Row[], b: Row[], f: boolean, x: Row): number {
  (f ? a : /*ASSERT70*/b).push(x);
  return 0;
}
function after(a: Row[], b: Row[], f: boolean): number {
  (f ? a : b).slice()/*PAIRS50*/[0].n = 1;
  return 0;
}
function props(a: Row[], b: Box, f: boolean): number {
  (f ? a : b/*NEXT58*/.xs)[0].n = 1;
  return 0;
}
function inside(a: Row[], b: Box, f: boolean): number {
  (f ? a : b/*NEXT57*/.xs)[0].n = 1;
  return 0;
}
function insidePairs(a: Row[], b: Row[], f: boolean): number {
  (f ? a : b.slice()/*PAIRS28*/)[0].n = 1;
  return 0;
}
function insideFresh(a: Row[], x: Row): number {
  const c: Row[] = [{ n: a.length }];
  c.slice()/*REVERSE63*/.push(x);
  return 0;
}
function pastFresh(a: Row[], x: Row): number {
  const c: Row[] = [{ n: a.length }];
  c.slice()/*REVERSE64*/.push(x);
  return 0;
}
const TABLE: Box[] = [];
const TABLE2: Box[] = [];
const TABLE3: Box[] = [];
export function heldSorted(f: boolean): number {
  const d: Row[] = [];
  const row = TABLE[0];
  (f ? row.xs : d.slice()/*PAIRS30*/)[0].n = 1;
  return 0;
}
export function heldProps(f: boolean): number {
  const d: Row[] = [];
  const row = TABLE2[0];
  (f ? d : row/*NEXT70*/.xs)[0].n = 1;
  return 0;
}
export function heldInside(f: boolean): number {
  const d: Row[] = [];
  const row = TABLE3[0];
  (f ? d : row.next.xs)[0].n = 1;
  return 0;
}
export function reader(): number {
  return TABLE.length + TABLE2.length + TABLE3.length;
}
"#
    .replace("/*PAIRS30*/", &pairs(30))
    .replace("/*PAIRS50*/", &pairs(50))
    .replace("/*PAIRS28*/", &pairs(28))
    .replace("/*COMMAS30*/", &"(0, ".repeat(30))
    .replace("/*CLOSE30*/", &")".repeat(30))
    .replace("/*COMMAS40*/", &"(0, ".repeat(40))
    .replace("/*CLOSE40*/", &")".repeat(40))
    .replace("/*ASSERT60*/", &"<Row[]>".repeat(60))
    .replace("/*ASSERT70*/", &"<Row[]>".repeat(70))
    .replace("/*REVERSE70*/", &".reverse()".repeat(70))
    .replace("/*REVERSE63*/", &".reverse()".repeat(63))
    .replace("/*REVERSE64*/", &".reverse()".repeat(64))
    .replace("/*NEXT58*/", &".next".repeat(58))
    .replace("/*NEXT57*/", &".next".repeat(57))
    .replace("/*NEXT70*/", &".next".repeat(70));
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("core.ts"), &core);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("core.ts:{name}");
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for (name, params) in [
        ("sorted", &["a", "b", "f"][..]),
        ("commas", &["a", "b", "f"]),
        ("asserted", &["a", "b", "f"]),
        ("nullish", &["a", "b"]),
        ("either", &["a", "b"]),
        ("pushed", &["a", "b", "f", "x"]),
        ("after", &["a", "b", "f"]),
        ("props", &["a", "b", "f"]),
        ("inside", &["a", "b"]),
        ("insidePairs", &["a", "b"]),
        ("insideFresh", &[]),
        ("pastFresh", &["a", "x"]),
        ("heldSorted", &["f"]),
        ("heldProps", &["f"]),
        ("heldInside", &[]),
    ] {
        assert_eq!(function(name).mutated_params, params, "{name}");
    }
    for (name, table) in [
        ("heldSorted", "TABLE"),
        ("heldProps", "TABLE2"),
        ("heldInside", "TABLE3"),
    ] {
        assert_eq!(
            function(name).writes_state,
            [format!("core.ts:{table}")],
            "{name}"
        );
    }
    assert_eq!(
        function("reader").reads_changing_state,
        ["core.ts:TABLE", "core.ts:TABLE2", "core.ts:TABLE3"]
    );
}

/// A copy method the project may replace is no copy (issue #107: PR #105's
/// second review, Argus's note 1). Each project holds the same functions
/// that change only a copy of their array parameter, and one file that
/// replaces copy methods one way: on `Array.prototype` (assigned, by
/// `Object.defineProperty`, or the prototype bound to a name: every
/// method), in a class extending `Array` (directly or not, a class
/// expression, a computed member such as `[Symbol.species]`: every
/// method), or on such a class's prototype. Changing that copy then
/// changes the parameter, in place and through a local name, also for an
/// array of numbers (`freshStandardResult`). The last project changes
/// nothing that reaches an array: a class that is no array, an `Array`
/// subclass without own copy methods or with a static `slice`, and a
/// function's `prototype` (`any`).
#[test]
fn ts_facts_take_no_copy_of_a_method_the_project_replaces() {
    let lib = r#"export type Row = { n: number };
export function pushSlice(a: Row[], x: Row): number {
  a.slice().push(x);
  return 0;
}
export function pushSliceNamed(a: Row[], x: Row): number {
  const c = a.slice();
  c.push(x);
  return c.length;
}
export function pushFilter(a: Row[], x: Row): number {
  a.filter((r) => r.n > 0).push(x);
  return 0;
}
export function pushMap(a: Row[], x: Row): number {
  a.map((r) => r).push(x);
  return 0;
}
export function pushSliceNums(a: number[]): number {
  const c = a.slice();
  c.push(1);
  return c.length;
}
"#;
    let slices = &["pushSlice", "pushSliceNamed", "pushSliceNums"][..];
    let every = &[
        "pushFilter",
        "pushMap",
        "pushSlice",
        "pushSliceNamed",
        "pushSliceNums",
    ][..];
    let projects: [(&str, &str, &[&str]); 9] = [
        (
            "assigned",
            "Array.prototype.slice = function <T>(this: T[]): T[] {\n  return this;\n};\n",
            slices,
        ),
        (
            "defined",
            "Object.defineProperty(Array.prototype, \"filter\", { value: function <T>(this: T[]): T[] { return this; } });\n",
            &["pushFilter"],
        ),
        (
            "bound",
            "const P: { slice?: unknown } = Array.prototype;\nP.slice = function <T>(this: T[]): T[] {\n  return this;\n};\n",
            every,
        ),
        (
            "subclass",
            "import type { Row } from \"./lib.ts\";\nexport class Shared extends Array<Row> {\n  override slice(): this {\n    return this;\n  }\n}\n",
            slices,
        ),
        (
            "deep",
            "import type { Row } from \"./lib.ts\";\nexport class Base extends Array<Row> {}\nexport class Shared extends Base {\n  override filter(): this {\n    return this;\n  }\n}\n",
            &["pushFilter"],
        ),
        (
            "expression",
            "import type { Row } from \"./lib.ts\";\nexport const Shared = class extends Array<Row> {\n  override map<U>(): U[] {\n    return this as unknown as U[];\n  }\n};\n",
            &["pushMap"],
        ),
        (
            "species",
            "import type { Row } from \"./lib.ts\";\nexport class Shared extends Array<Row> {\n  static override get [Symbol.species]() {\n    return Array;\n  }\n}\n",
            every,
        ),
        (
            "prototype",
            "import type { Row } from \"./lib.ts\";\nexport class Shared extends Array<Row> {}\nShared.prototype.slice = function (this: Shared) {\n  return this;\n} as never;\n",
            slices,
        ),
        (
            "none",
            "export class Base {\n  n = 0;\n}\nexport class Box extends Base {\n  slice(): Box {\n    return this;\n  }\n}\nexport class Bag extends Array<number> {\n  total(): number {\n    return this.length;\n  }\n}\nexport class Tagged extends Array<number> {\n  static slice(): number[] {\n    return [];\n  }\n}\nexport function Legacy(this: { n: number }): void {\n  this.n = 0;\n}\nLegacy.prototype.slice = function () {\n  return this;\n};\n",
            &[],
        ),
    ];
    for (name, trigger, changed) in projects {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        write(&src.join("package.json"), "{\"type\": \"module\"}\n");
        write(&src.join("lib.ts"), lib);
        write(&src.join("trigger.ts"), trigger);
        let facts =
            rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        for f in every {
            let id = format!("lib.ts:{f}");
            let params = &facts
                .facts
                .functions
                .iter()
                .find(|x| x.id == id)
                .unwrap_or_else(|| panic!("{name}: {id}"))
                .mutated_params;
            let want: &[&str] = if changed.contains(f) { &["a"] } else { &[] };
            assert_eq!(params, want, "{name}: {f}");
        }
    }
}

/// Only `Array.prototype` holds an array's copy methods (PR #109's first
/// review, Momus's item 1): a project that merely reads another standard
/// prototype (`p === Object.prototype`, `Object.create(Object.prototype)`,
/// `const { hasOwnProperty } = Object.prototype`), hands one on
/// (`Object.freeze(Map.prototype)`) or puts a `slice` on `Object.prototype`
/// or `String.prototype`, which `Array.prototype`'s own member shadows,
/// keeps its copies: a function changing only a copy changes no parameter,
/// as on main. Such a use still makes every standard method of module state
/// a call that may write it (`reads`, main's rule). `Array.prototype`
/// itself used any other way than reading a member still replaces every
/// copy method: handed to `Object.assign`, `Reflect.set` or
/// `Object.setPrototypeOf`, or compared.
#[test]
fn ts_facts_keep_array_copies_when_another_prototype_is_used() {
    let lib = r#"export type Row = { n: number };
export function sortSlice(a: Row[]): Row[] {
  const c = a.slice();
  c.sort((p, q) => p.n - q.n);
  return c;
}
export function pushFilter(a: Row[], x: Row): number {
  a.filter((r) => r.n > 0).push(x);
  return 0;
}
export function reverseMap(a: number[]): number[] {
  const c = a.map((v) => v * 2);
  c.reverse();
  return c;
}
export function pushSlice(a: Row[], x: Row): number {
  a.slice().push(x);
  return 0;
}
export function direct(a: Row[], x: Row): number {
  a.push(x);
  return 0;
}
const NAMES: string[] = ["a"];
export function reads(k: string): boolean {
  return NAMES.includes(k);
}
"#;
    let copies = ["sortSlice", "pushFilter", "reverseMap", "pushSlice"];
    let handing = "function <T>(this: T[]): T[] {\n  return this;\n}";
    // (name, trigger.ts, the copies are still copies, `reads` writes NAMES)
    let projects: [(&str, String, bool, bool); 11] = [
        ("nothing", "export const nothing = 1;\n".into(), true, false),
        (
            "compared",
            "export function isPlain(v: unknown): boolean {\n  const p = Object.getPrototypeOf(v);\n  return p === null || p === Object.prototype;\n}\n".into(),
            true,
            true,
        ),
        (
            "created",
            "export function blank(): object {\n  return Object.create(Object.prototype);\n}\n".into(),
            true,
            true,
        ),
        (
            "destructured",
            "const { hasOwnProperty } = Object.prototype;\nexport function has(o: object, k: string): boolean {\n  return hasOwnProperty.call(o, k);\n}\n".into(),
            true,
            true,
        ),
        (
            "others",
            "Object.freeze(Map.prototype);\nconst SP = String.prototype;\nexport const kept = [SP, Set.prototype];\n".into(),
            true,
            true,
        ),
        (
            "object-slice",
            "(Object.prototype as { slice?: unknown }).slice = function (this: unknown) {\n  return this;\n};\n(String.prototype as { slice: unknown }).slice = function (this: unknown) {\n  return this;\n};\n".into(),
            true,
            false,
        ),
        (
            "member-read",
            "export function has(o: object, k: string): boolean {\n  return Object.prototype.hasOwnProperty.call(o, k) && Array.prototype.slice.call([o]).length > 0;\n}\n".into(),
            true,
            false,
        ),
        (
            "array-assigned",
            format!("Object.assign(Array.prototype, {{ slice: {handing} }});\n"),
            false,
            true,
        ),
        (
            "array-set",
            format!("Reflect.set(Array.prototype, \"slice\", {handing});\n"),
            false,
            true,
        ),
        (
            "array-reparented",
            "Object.setPrototypeOf(Array.prototype, { slice() { return this; } });\n".into(),
            false,
            true,
        ),
        (
            "array-compared",
            "export function isArray(v: unknown): boolean {\n  return Object.getPrototypeOf(v) === Array.prototype;\n}\n".into(),
            false,
            true,
        ),
    ];
    for (name, trigger, kept, writes) in projects {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        write(&src.join("package.json"), "{\"type\": \"module\"}\n");
        write(&src.join("lib.ts"), lib);
        write(&src.join("trigger.ts"), &trigger);
        let facts =
            rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let function = |f: &str| {
            let id = format!("lib.ts:{f}");
            facts
                .facts
                .functions
                .iter()
                .find(|x| x.id == id)
                .unwrap_or_else(|| panic!("{name}: {id}"))
        };
        for f in copies {
            let want: &[&str] = if kept { &[] } else { &["a"] };
            assert_eq!(function(f).mutated_params, want, "{name}: {f}");
        }
        assert_eq!(function("direct").mutated_params, ["a"], "{name}");
        let want: &[&str] = if writes { &["lib.ts:NAMES"] } else { &[] };
        assert_eq!(function("reads").writes_state, want, "{name}");
    }
}

/// The owner of a changed prototype is read through a cast and as an
/// element access too (PR #109's first review, Argus's item 2):
/// `(Array as any).prototype.slice = ..`, `(<any>Array).prototype`,
/// `Array["prototype"]`, and the same on a project class extending `Array`,
/// whose prototype is `any` behind the cast (what the class constructs
/// decides). Changing a copy made by such a method changes the parameter.
/// `(Map as any).prototype.get = ..` likewise makes `get` on module state a
/// call that may write it. A function's `prototype`, a class that is no
/// array and another key of `Array` reach no array, cast or not.
#[test]
fn ts_facts_read_a_prototype_owner_through_a_cast_or_an_element_access() {
    let lib = r#"export type Row = { n: number };
export function pushSlice(a: Row[], x: Row): number {
  a.slice().push(x);
  return 0;
}
export function pushSliceNamed(a: Row[], x: Row): number {
  const c = a.slice();
  c.push(x);
  return c.length;
}
export function pushFilter(a: Row[], x: Row): number {
  a.filter((r) => r.n > 0).push(x);
  return 0;
}
const BY = new Map<string, number>();
export function lookup(k: string): number {
  return BY.get(k) ?? 0;
}
"#;
    let every = ["pushFilter", "pushSlice", "pushSliceNamed"];
    let slices = &["pushSlice", "pushSliceNamed"][..];
    let handing = "function <T>(this: T[]): T[] {\n  return this;\n}";
    let shared =
        "import type { Row } from \"./lib.ts\";\nexport class Shared extends Array<Row> {}\n";
    // (name, trigger.ts, the functions whose copy is none, `lookup` writes BY)
    let projects: [(&str, String, &[&str], bool); 10] = [
        (
            "cast-array",
            format!("// eslint-disable-next-line @typescript-eslint/no-explicit-any\n(Array as any).prototype.slice = {handing};\n"),
            slices,
            false,
        ),
        (
            "angle-array",
            format!("// eslint-disable-next-line @typescript-eslint/no-explicit-any\n(<any>Array).prototype.slice = {handing};\n"),
            slices,
            false,
        ),
        (
            "element-array",
            format!("Array[\"prototype\"].slice = {handing};\n"),
            slices,
            false,
        ),
        (
            "element-defined",
            format!("Object.defineProperty(Array[\"prototype\"], \"filter\", {{ value: {handing} }});\n"),
            &["pushFilter"],
            false,
        ),
        (
            "cast-subclass",
            format!("{shared}// eslint-disable-next-line @typescript-eslint/no-explicit-any\n(Shared as any).prototype.slice = function (this: Shared) {{\n  return this;\n}};\n"),
            slices,
            false,
        ),
        (
            "element-subclass",
            format!("{shared}Shared[\"prototype\"].slice = function (this: Shared) {{\n  return this;\n}} as never;\n"),
            slices,
            false,
        ),
        (
            "cast-map",
            "// eslint-disable-next-line @typescript-eslint/no-explicit-any\n(Map as any).prototype.get = function () {\n  return 1;\n};\n".into(),
            &[],
            true,
        ),
        (
            "cast-function",
            "export function Legacy(this: { n: number }): void {\n  this.n = 0;\n}\n// eslint-disable-next-line @typescript-eslint/no-explicit-any\n(Legacy as any).prototype.slice = function () {\n  return this;\n};\nLegacy[\"prototype\"].filter = function () {\n  return this;\n};\n".into(),
            &[],
            false,
        ),
        (
            "cast-class",
            "export class Box {\n  n = 0;\n}\n// eslint-disable-next-line @typescript-eslint/no-explicit-any\n(Box as any).prototype.slice = function () {\n  return this;\n};\n// eslint-disable-next-line @typescript-eslint/no-explicit-any\n(Box[\"prototype\"] as any).filter = function () {\n  return this;\n};\n".into(),
            &[],
            false,
        ),
        (
            "other-key",
            "export const made = Array[\"from\"]([1]);\n// eslint-disable-next-line @typescript-eslint/no-explicit-any\nexport const size = (Array as any).length;\n".into(),
            &[],
            false,
        ),
    ];
    for (name, trigger, changed, writes) in projects {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        write(&src.join("package.json"), "{\"type\": \"module\"}\n");
        write(&src.join("lib.ts"), lib);
        write(&src.join("trigger.ts"), &trigger);
        let facts =
            rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let function = |f: &str| {
            let id = format!("lib.ts:{f}");
            facts
                .facts
                .functions
                .iter()
                .find(|x| x.id == id)
                .unwrap_or_else(|| panic!("{name}: {id}"))
        };
        for f in every {
            let want: &[&str] = if changed.contains(&f) { &["a"] } else { &[] };
            assert_eq!(function(f).mutated_params, want, "{name}: {f}");
        }
        let want: &[&str] = if writes { &["lib.ts:BY"] } else { &[] };
        assert_eq!(function("lookup").writes_state, want, "{name}");
    }
}

/// The parameters each function of a one-folder project changes.
fn params_changed(
    files: &[(&str, &str)],
    what: &str,
) -> std::collections::BTreeMap<String, Vec<String>> {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    for (file, text) in files {
        write(&src.join(file), text);
    }
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    facts
        .facts
        .functions
        .into_iter()
        .map(|f| (f.id, f.mutated_params))
        .collect()
}

/// A method an array only inherits is none of its own (issue #124, item
/// 1): a project that puts `tap` on `Object.prototype`, assigned, by
/// `Object.assign` or by `Object.defineProperty` with the method declared
/// on `Array`, may hand back the array it was called on, so
/// `const c = a.tap(); c.push(1)` changes the parameter also for an array
/// of numbers, whose own methods give a fresh result
/// (`freshStandardResult`). The results of the array's own methods stay
/// fresh in the same projects (`a.slice().tap()` hands back the copy, also
/// of a readonly array), also when `Object.prototype` holds another method
/// of that name (`slice`, hidden by the array's own).
#[test]
fn ts_facts_follow_a_method_an_array_inherits() {
    let lib = r#"export function inherited(a: number[]): number {
  const c = a.tap();
  c.push(1);
  return c.length;
}
export function copied(a: number[]): number {
  const c = a.slice().tap();
  c.push(1);
  return c.length;
}
export function copiedReadonly(a: readonly number[]): number {
  const c = a.slice().tap();
  c.push(1);
  return c.length;
}
export function sliced(a: number[]): number {
  const c = a.slice();
  c.push(1);
  return c.length;
}
export function mapped(a: number[]): string[] {
  const c = a.map((x) => String(x));
  c.sort();
  return c;
}
export function split(a: string[]): string[] {
  const c = a.join(",").split(",");
  c.push("x");
  return c;
}
"#;
    let on_object = "declare global {\n  interface Object {\n    tap<T>(this: T): T;\n  }\n}\n";
    let on_array = "declare global {\n  interface Array<T> {\n    tap(): T[];\n  }\n}\n";
    let body = "function <T>(this: T): T {\n  return this;\n}";
    let own = lib.replace(".tap()", ".slice()");
    // (name, lib.ts, patch.ts, what `inherited` changes)
    let projects: [(&str, &str, String, &[&str]); 4] = [
        (
            "assigned",
            lib,
            format!("{on_object}Object.prototype.tap = {body};\nexport {{}};\n"),
            &["a"],
        ),
        (
            "object-assign",
            lib,
            format!(
                "{on_object}Object.assign(Object.prototype, {{ tap: {body} }});\nexport {{}};\n"
            ),
            &["a"],
        ),
        (
            "declared-on-array",
            lib,
            format!(
                "{on_array}Object.defineProperty(Object.prototype, \"tap\", {{ value: {body} }});\nexport {{}};\n"
            ),
            &["a"],
        ),
        (
            "hidden",
            &own,
            format!(
                "Object.defineProperty(Object.prototype, \"slice\", {{ value: {body} }});\nexport {{}};\n"
            ),
            &[],
        ),
    ];
    for (name, lib, patch, want) in projects {
        let params = params_changed(&[("lib.ts", lib), ("patch.ts", &patch)], name);
        assert_eq!(params["lib.ts:inherited"], want, "{name}");
        for f in ["copied", "copiedReadonly", "sliced", "mapped", "split"] {
            let params = &params[&format!("lib.ts:{f}")];
            assert!(params.is_empty(), "{name}: {f}: {params:?}");
        }
    }
}

/// A method a declaration file adds to `Array` is not the library's either
/// (PR #126, both first reviews): `tap` declared in the project's own
/// `globals.d.ts` or in a package's `index.d.ts` may hand back the array it
/// was called on. The array's own `slice` stays fresh beside it.
#[test]
fn ts_facts_follow_an_array_method_a_declaration_file_adds() {
    let lib = r#"export function inherited(a: number[]): number {
  const c = a.tap();
  c.push(1);
  return c.length;
}
export function sliced(a: number[]): number {
  const c = a.slice();
  c.push(1);
  return c.length;
}
"#;
    let member = "interface Array<T> {\n  tap(): T[];\n}\n";
    let patch = r#"Object.defineProperty(Object.prototype, "tap", {
  value: function <T>(this: T): T {
    return this;
  },
});
export {};
"#;
    let referenced = format!("/// <reference path=\"./globals.d.ts\" />\n{lib}");
    let imported = format!("import \"array-tap\";\n{lib}");
    let package = format!("declare global {{\n{member}}}\nexport {{}};\n");
    let projects: [(&str, Vec<(&str, &str)>); 2] = [
        (
            "referenced",
            vec![("lib.ts", &referenced), ("globals.d.ts", member)],
        ),
        (
            "package",
            vec![
                ("lib.ts", &imported),
                (
                    "node_modules/array-tap/package.json",
                    "{\"name\": \"array-tap\", \"types\": \"index.d.ts\"}\n",
                ),
                ("node_modules/array-tap/index.d.ts", &package),
            ],
        ),
    ];
    for (name, mut files) in projects {
        files.push(("patch.ts", patch));
        let params = params_changed(&files, name);
        assert_eq!(params["lib.ts:inherited"], ["a"], "{name}");
        let sliced = &params["lib.ts:sliced"];
        assert!(sliced.is_empty(), "{name}: {sliced:?}");
    }
}

/// `reduce` and `reduceRight` of an array of arrays may hand back one of
/// its elements (PR #126, first security review): `const c = a.reduce((x,
/// y) => (x.length > y.length ? x : y)); c.push(1)` changes a row of `a`,
/// although the result is typed `number[]` like a fresh one. Rows joined
/// into a new array count as well (`joined`: the callback is not read). A
/// `reduce` of numbers has no element to hand back, a sum is no array, and
/// `flat()` makes a new one.
#[test]
fn ts_facts_follow_a_row_reduce_hands_back() {
    let lib = r#"export function longest(a: number[][]): void {
  const c = a.reduce((x, y) => (x.length > y.length ? x : y));
  c.push(1);
}
export function longestRight(a: number[][]): void {
  const c = a.reduceRight((x, y) => (x.length > y.length ? x : y));
  c.push(1);
}
export function joined(a: number[][]): number[] {
  const c = a.reduce<number[]>((s, r) => s.concat(r), []);
  c.push(1);
  return c;
}
export function gathered(a: number[]): number[] {
  const c = a.reduce<number[]>((s, x) => s.concat(x), []);
  c.push(1);
  return c;
}
export function total(a: number[][]): number {
  let n = a.reduce((s, r) => s + r.length, 0);
  n += 1;
  return n;
}
export function flat(a: number[][]): number[] {
  const c = a.flat();
  c.push(1);
  return c;
}
"#;
    let params = params_changed(&[("lib.ts", lib)], "reduce");
    for f in ["longest", "longestRight", "joined"] {
        assert_eq!(params[&format!("lib.ts:{f}")], ["a"], "{f}");
    }
    for f in ["gathered", "total", "flat"] {
        let params = &params[&format!("lib.ts:{f}")];
        assert!(params.is_empty(), "{f}: {params:?}");
    }
}

/// A parameter handed to a function written inside the function and changed
/// there (issue #124): called by its own name or by the local it is bound
/// or assigned to, before or after it is declared, at once (`((b) =>
/// ..)(a)`), through `.call`, with a spread, through a default, and handed
/// to a method by name. The recursive helper that fills its last argument
/// (`walk(n - 1, out)`) is the common one.
#[test]
fn ts_facts_follow_a_parameter_into_an_inner_function() {
    let lib = r#"export function walked(a: number[]): void {
  const walk = (n: number, out: number[]): void => { out.push(n); if (n > 0) walk(n - 1, out); };
  walk(2, a);
}
export function declared(a: number[]): void {
  function add(list: number[]): void { list.push(1); }
  add(a);
}
export function before(a: number[]): void {
  add(a);
  function add(list: number[]): void { list.push(1); }
}
export function overloaded(a: number[]): void {
  function add(list: number[]): void;
  function add(list: string[]): void;
  function add(list: any): void { list.push(1); }
  add(a);
}
export function expression(a: number[]): void {
  const g = function (b: number[]): void { b.push(1); };
  g(a);
}
export function byItsOwnName(a: number[][]): void {
  const g = function down(b: number[][], n: number): void { if (n > 0) down(a, n - 1); else b.push([]); };
  g([], 1);
}
export function defaulted(a: number[]): void {
  const g = (b = a): void => { b.push(1); };
  g();
}
export function patternDefault(a: number[], o: { xs?: number[] }): void {
  const g = ({ xs = a }: { xs?: number[] }): void => { xs.push(1); };
  g({});
}
export function calledAtOnce(a: number[]): void {
  ((b: number[]) => { b.push(1); })(a);
}
export function calledWithThis(a: number[]): void {
  function add(this: unknown, b: number[]): void { b.push(1); }
  add.call(null, a);
}
export function thisParameter(a: number[]): void {
  function add(this: void, n: number, b: number[]): void { b.push(n); }
  add(1, a);
}
export function assignedLater(a: number[]): void {
  let g: (b: number[]) => void;
  g = (b) => { b.push(1); };
  g(a);
}
export function byName(a: number[][]): void {
  const add = (b: number[]): void => { b.push(1); };
  a.forEach(add);
}
export function reducedByName(a: number[], b: number[]): number[] {
  const step = (s: number[], x: number): number[] => { s.push(x); return s; };
  return b.reduce(step, a);
}
export function spread(a: [number, number[]]): void {
  const g = (n: number, b: number[]): void => { b.push(n); };
  g(...a);
}
export function rest(a: number[]): void {
  const g = (...all: number[][]): void => { all[1].push(1); };
  g([], a);
}
export function row(a: { rows: number[][] }): void {
  const g = (b: number[]): void => { b.push(1); };
  g(a.rows[0]);
}
export function twoDeep(a: number[]): void {
  const inner = (b: number[]): void => { b.push(1); };
  const outer = (c: number[]): void => { inner(c); };
  outer(a);
}
export function local(a: number[]): void {
  const b = a;
  const g = (c: number[]): void => { const d = c; d.push(1); };
  g(b);
}
export function copiedRow(a: number[][]): void {
  const g = (b: number[][]): void => { b[0].push(1); };
  g(a.slice());
}
export function secondWritesDeeper(a: number[][]): void {
  let g = (b: number[][]): void => { b.push([]); };
  g(a.slice());
  g = (b) => { b[0].push(1); };
}
export function firstWritesDeeper(a: number[][]): void {
  let g = (b: number[][]): void => { b[0].push(1); };
  g(a.slice());
  g = (b) => { b.push([]); };
}
export function afterSpread(a: number[], n: []): void {
  const g = (x: number, b: number[]): void => { b.push(x); };
  g(...n, 1, a);
}
export function beforeSpread(a: number[], n: [number[], number[]]): void {
  const g = (b: number[], c: number[], d: number[]): void => { c.length = 0; d.push(b.length); };
  g(a, ...n);
}
export function restOfReduce(a: { n: number }[]): void {
  a.reduce((...xs: any[]) => { xs[1].n = 1; return xs[0]; }, 0);
}
"#;
    let params = params_changed(&[("lib.ts", lib)], "inner functions");
    assert_eq!(params.len(), 25);
    for (f, params) in &params {
        // What the spread holds may be the second argument as well, and an
        // argument before it is the parameter at its own position only.
        let expected: &[&str] = match f.as_str() {
            "lib.ts:afterSpread" => &["a", "n"],
            "lib.ts:beforeSpread" => &["n"],
            _ => &["a"],
        };
        assert_eq!(*params, expected, "{f}");
    }
}

/// An inner function that changes what it is handed changes no parameter it
/// is not handed (issue #124): a new array, a copy, an argument at another
/// position, the array of a rest parameter, a function never called.
#[test]
fn ts_facts_keep_a_parameter_an_inner_function_does_not_change() {
    let lib = r#"export function collected(a: number[]): number[] {
  const out: number[] = [];
  const walk = (n: number, xs: number[]): void => { xs.push(n); if (n > 0) walk(n - 1, xs); };
  walk(a.length, out);
  return out;
}
export function otherPosition(a: number[]): number[] {
  const g = (n: number[], xs: number[]): number[] => { xs.push(n.length); return xs; };
  return g(a, []);
}
export function copied(a: number[]): number[] {
  const g = (b: number[]): number[] => { b.push(1); return b; };
  return g(a.slice());
}
export function onlyRead(a: number[]): number {
  const g = (b: number[]): number => b.length;
  return g(a);
}
export function restItself(a: number[]): number {
  const g = (...all: number[][]): number => { all.push([]); return all.length; };
  return g(a);
}
export function neverCalled(a: number[]): number {
  const g = (b: number[]): void => { b.push(1); };
  return a.length + (g ? 1 : 0);
}
export function another(a: number[]): number {
  const g = (b: number[]): void => { b.push(1); };
  const h = (b: number[]): number => b.length;
  g([]);
  return h(a);
}
"#;
    let params = params_changed(&[("lib.ts", lib)], "inner functions, unchanged");
    assert_eq!(params.len(), 7);
    for (f, params) in &params {
        assert!(params.is_empty(), "{f}: {params:?}");
    }
}

/// What `splice` takes out is a new array of the receiver's elements, as
/// `slice` gives one: changing such an element changes the parameter it
/// came from, through a copy and a local, and changing only the array
/// taken out does not.
#[test]
fn ts_facts_read_what_splice_takes_out_as_a_copy() {
    let lib = r#"export type Row = { n: number };
export function ofACopy(a: Row[]): void {
  a.slice().splice(0, 1)[0].n = 9;
}
export function ofALocalCopy(a: Row[]): void {
  const c = a.slice();
  const out = c.splice(0, 1);
  out[0].n = 9;
}
export function arrayOnly(a: Row[], x: Row): number {
  const c = a.slice();
  const out = c.splice(0, 1);
  out.push(x);
  return out.length;
}
"#;
    let params = params_changed(&[("lib.ts", lib)], "splice");
    assert_eq!(params.len(), 3);
    for (f, params) in &params {
        let expected: &[&str] = match f.as_str() {
            "lib.ts:arrayOnly" => &[],
            _ => &["a"],
        };
        assert_eq!(*params, expected, "{f}");
    }
}

/// The rest parameter of a callback handed to a method counts as a whole
/// (PR #128's first review): an element may be taken out of its array in a
/// way no chain is followed through (`shift` of an `any`), and only the
/// array is known to be written then.
#[test]
fn ts_facts_count_the_rest_parameter_of_a_callback_whole() {
    let lib = r#"export function spliced(a: number[][]): void {
  a.forEach((...xs: any[]) => { xs.splice(0, 1)[0].push(9); });
}
export function shifted(a: number[][]): void {
  a.forEach((...xs: any) => { xs.shift().push(9); });
}
export function byName(a: number[][]): void {
  const g = (...xs: any): void => { xs.shift().push(9); };
  a.forEach(g);
}
export function reduced(a: number[][], b: number[]): void {
  b.reduce((...xs: any) => { xs.shift().push(9); return a; }, a);
}
export function second(a: number[][]): void {
  a.forEach((n, ...xs: any) => { xs.pop().push(n); });
}
"#;
    let params = params_changed(&[("lib.ts", lib)], "rest of a callback");
    assert_eq!(params.len(), 5);
    for (f, params) in &params {
        // `reduce` hands the callback its receiver's elements as well.
        let expected: &[&str] = match f.as_str() {
            "lib.ts:reduced" => &["a", "b"],
            _ => &["a"],
        };
        assert_eq!(*params, expected, "{f}");
    }
}

/// 16000 functions of one name, each changing its rest parameter, called
/// once with 64000 arguments, take about as long as 16000 changing their
/// first one (PR #128's first security review): each looked again at every
/// argument the others had been handed, 9 s where this takes 1.3.
#[test]
fn ts_facts_of_16000_rest_parameters_of_one_name_read_in_time() {
    let n = 16_000;
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for parameter in ["b: any", "...b: any"] {
            let mut lib = String::from("export function f(a: number[]): void {\n  let g: any;\n");
            for _ in 0..n {
                lib.push_str(&format!("  g = ({parameter}) => {{ b[0].n = 1; }};\n"));
            }
            lib.push_str(&format!("  g(a, {}a);\n}}\n", "0, ".repeat(4 * n)));
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let start = std::time::Instant::now();
                let params = params_changed(&[("lib.ts", &lib)], parameter);
                fastest = fastest.min(start.elapsed().as_secs_f64());
                assert_eq!(params["lib.ts:f"], ["a"], "{parameter}");
            }
            took.push(fastest);
        }
        took
    });
    assert!(took[1] < 3.0 * took[0] + 1.0, "{took:?}");
}

/// An assignment to a pattern changes every name and member in it, and so
/// does `for (.. of ..)` over a target declared outside (issue #124):
/// `[a[i], a[j]] = [a[j], a[i]]` was read as changing nothing.
#[test]
fn ts_facts_follow_the_targets_of_a_pattern() {
    let lib = r#"type Bag = { n: number; k: number; rows: number[]; rest: unknown };
export function swap(a: number[], i: number, j: number): void { [a[i], a[j]] = [a[j], a[i]]; }
export function property(a: Bag, o: { n: number }): void { ({ n: a.n } = o); }
export function defaulted(a: Bag, o: { n?: number }): void { ({ n: a.n = 1 } = o); }
export function nested(a: number[], o: { x: number[][] }): void { ({ x: [[, a[0]]] } = o); }
export function restOfArray(a: Bag, o: number[]): void { [, ...a.rows] = o; }
export function restOfObject(a: Bag, o: Bag): void { ({ ...a.rest } = o); }
export function cast(a: number[], o: unknown[]): void { [(a[0] as unknown)] = o; }
export function forOf(a: number[], xs: number[]): void { for (a[0] of xs) { /* the target */ } }
export function forIn(a: string[], o: object): void { for (a[0] in o) { /* the target */ } }
export function forOfPattern(a: number[], xs: number[][]): void { for ([a[0]] of xs) { /* the target */ } }
export function inner(a: number[]): void {
  const flip = (v: number[], i: number, j: number): void => { [v[i], v[j]] = [v[j], v[i]]; };
  flip(a, 0, 1);
}
export function local(a: number[], xs: number[]): void { const b = a; [b[0]] = xs; }
export function onlyRead(a: number[]): number { let x = 0; let y = 0; [x, y] = [a[0], a[1]]; return x + y; }
export function ownName(a: number[]): number[] { [a] = [[1]]; return a; }
export function copied(a: number[]): number[] { const c = a.slice(); [c[0], c[1]] = [c[1], c[0]]; return c; }
"#;
    let params = params_changed(&[("lib.ts", lib)], "patterns");
    assert_eq!(params.len(), 15);
    for (f, params) in &params {
        let expected: &[&str] = match f.as_str() {
            "lib.ts:onlyRead" | "lib.ts:ownName" | "lib.ts:copied" => &[],
            _ => &["a"],
        };
        assert_eq!(*params, expected, "{f}");
    }
}

/// The same for module state: a pattern or a loop's target writes it, in a
/// function and at module level, and its readers read what changes.
#[test]
fn ts_facts_follow_the_targets_of_a_pattern_into_module_state() {
    let mut lib = String::from(
        r#"const TABLE = [1, 2];
let cur = 0;
let short = 0;
let filled = 0;
let looped = 0;
let key = "";
let level = 0;
let turn = 0;
let fixed = 0;
[level] = [2];
for (turn of [1, 2]) { /* the target is module state */ }
export function setTABLE(): void { [TABLE[0], TABLE[1]] = [TABLE[1], TABLE[0]]; }
export function setcur(): void { [cur] = [1]; }
export function setshort(o: { short: number }): void { ({ short } = o); }
export function setfilled(o: { filled?: number }): void { ({ filled = 1 } = o); }
export function setlooped(xs: number[]): void { for (looped of xs) { /* as above */ } }
export function setkey(o: object): void { for (key in o) { /* as above */ } }
"#,
    );
    let written = ["TABLE", "cur", "short", "filled", "looped", "key"];
    for name in written.iter().chain(&["level", "turn", "fixed"]) {
        lib.push_str(&format!(
            "export function read{name}(): unknown {{ return {name} === null; }}\n"
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("lib.ts"), &lib);
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |name: &str| {
        let id = format!("lib.ts:{name}");
        let f = facts.facts.functions.iter().find(|f| f.id == id);
        f.unwrap_or_else(|| panic!("{id}"))
    };
    for name in written {
        let state = [format!("lib.ts:{name}")];
        assert_eq!(function(&format!("set{name}")).writes_state, state);
        assert_eq!(function(&format!("read{name}")).reads_changing_state, state);
    }
    for name in ["level", "turn"] {
        let f = function(&format!("read{name}"));
        assert_eq!(f.reads_changing_state, [format!("lib.ts:{name}")]);
    }
    let fixed = function("readfixed");
    assert_eq!(fixed.reads_state, ["lib.ts:fixed"]);
    assert_eq!(fixed.reads_changing_state, [""; 0]);
}

/// A name declared first and given a parameter (or a part of one) later
/// holds it like one that is declared with it (issue #124).
#[test]
fn ts_facts_follow_a_value_assigned_after_the_declaration() {
    let lib = r#"type Row = { n: number; rows: number[] };
export function assigned(a: number[]): void { let b: number[]; b = a; b.push(1); }
export function again(a: number[]): void { let b: number[] = []; b = a; b.push(1); }
export function property(a: Row): void { let b: number[]; ({ rows: b } = a); b.push(1); }
export function element(a: number[][]): void { let b: number[]; [b] = a; b.push(1); }
export function fallback(a: number[], o: { b?: number[] }): void { let b: number[]; ({ b = a } = o); b.push(1); }
export function loop(a: Row[]): void { let r: Row; for (r of a) r.n = 1; }
export function chained(a: number[]): void { let c: number[]; const b = (c = a); b.push(1); }
export function direct(a: number[]): void { let b: number[]; (b = a).push(1); }
export function nullish(a: number[]): void { let b: number[] | undefined; b ??= a; b.push(1); }
export function either(a: number[]): void { let b: number[] | undefined; b ||= a; b.push(1); }
export function both(a: number[]): void { let b: number[] | undefined = []; b &&= a; b.push(1); }
export function cursor(a: { next: any; n: number }): void { let p = a; while (p.next) p = p.next; p.n = 1; }
export function best(a: Row[]): void { let b: any = null; for (const r of a) if (!b || r.n > b.n) b = r; b.n = 0; }
export function own(a: Row[]): Row[] { let b: Row[]; b = []; for (const r of a) b.push(r); return b; }
export function copy(a: number[]): number[] { let b: number[]; b = a.slice(); b.push(1); return b; }
export function counted(a: number[]): number { let n = 0; n += a.length; n += 1; return n; }
export function found(a: Row[]): number { let b: any = null; for (const r of a) if (!b || r.n > b.n) b = r; return b.n; }
"#;
    let params = params_changed(&[("lib.ts", lib)], "assigned later");
    assert_eq!(params.len(), 17);
    for (f, params) in &params {
        let expected: &[&str] = match f.as_str() {
            "lib.ts:own" | "lib.ts:copy" | "lib.ts:counted" | "lib.ts:found" => &[],
            // The other value `b` may get is a part of `o`.
            "lib.ts:fallback" => &["a", "o"],
            _ => &["a"],
        };
        assert_eq!(*params, expected, "{f}");
    }
}

/// A write into an array or object literal, or into what a standard
/// function or constructor makes of an array's elements, reaches what it
/// holds (issue #124). A write to the literal or the copy itself does not.
#[test]
fn ts_facts_follow_a_value_a_literal_holds() {
    let lib = r#"type Row = { n: number };
export function pattern(a: number[]): void { const [b] = [a]; b.push(1); }
export function member(a: number[]): void { const o = { out: a }; o.out.push(1); }
export function loop(a: Row): void { for (const r of [a]) r.n = 1; }
export function callback(a: Row): void { [a].forEach((r) => { r.n = 1; }); }
export function argument(a: Row[]): void {
  const walk = (o: { n: number; out: Row[] }): void => { o.out.push({ n: o.n }); };
  walk({ n: 1, out: a });
}
export function spread(a: Row[]): void { const c = [...a]; c[0].n = 1; }
export function members(a: { rows: Row[] }): void { const c = { ...a }; c.rows.push({ n: 1 }); }
export function nested(a: Row): void { const o = [{ x: [a] }]; o[0].x[0].n = 1; }
export function values(a: Record<string, Row>): void { for (const r of Object.values(a)) r.n = 0; }
export function entries(a: Record<string, Row>): void { for (const [, r] of Object.entries(a)) r.n = 0; }
export function from(a: Row[]): void { const c = Array.from(a); c[0].n = 1; }
export function map(a: number[]): void { const m = new Map([[1, a]]); m.get(1)!.push(1); }
export function byName(a: Row[]): void { const m = new Map(a.map((r) => [r.n, r] as const)); m.get(1)!.n = 2; }
export function setOf(a: Row[]): void { for (const r of new Set(a)) r.n = 1; }
export function assign(a: { rows: Row[] }): void { const c = Object.assign({}, a); c.rows.push({ n: 1 }); }
export function assignInPlace(a: { rows: Row[] }): void { Object.assign({}, a).rows.push({ n: 1 }); }
export function mapOnly(a: number[]): object { const m = new Map([[1, a]]); m.set(2, []); return m; }
export function assignOnly(a: Row): Row { const c = Object.assign({}, a); c.n = 1; return c; }
export function groups(a: string[]): object {
  const m = new Map(a.map((k) => [k, [] as string[]] as const));
  for (const k of a) m.get(k)!.push(k);
  return m;
}
export function inPlace(a: Row): void { [a][0].n = 1; }
export function memberInPlace(a: number[]): void { ({ out: a }).out.push(1); }
export function spreadInPlace(a: Row[]): void { [...a].sort((x, y) => x.n - y.n)[0].n = 1; }
export function copyInPlace(a: Row[]): void { const c = a.slice(); [...c][0].n = 1; }
export function valuesInPlace(a: Record<string, Row>): void { Object.values(a)[0].n = 1; }
export function mapInPlace(a: number[]): void { new Map([[1, a]]).get(1)!.push(1); }
export function pairsInPlace(a: Row): void { Object.fromEntries([["x", a]]).x.n = 1; }
export function literalOnly(a: Row): unknown[] { const c: unknown[] = [a]; c.push(1); return c; }
export function memberOnly(a: number[]): object { const o = { n: a.length, xs: [] as number[] }; o.xs.push(1); return o; }
export function copyOnly(a: Row[]): Row[] { const c = [...a]; c.push({ n: 1 }); return c; }
export function fromOnly(a: Row[]): Row[] { const c = Array.from(a); c.push({ n: 1 }); return c; }
export function elementInPlace(a: Row): void { [a][0] = { n: 1 }; }
export function pushInPlace(a: Row[]): number { return [...a].push({ n: 1 }); }
export function deleteInPlace(a: [string, Row][]): void { new Map(a).delete("x"); }
export function shadowed(a: Row[]): void {
  const Object = { values: (x: Row[]): Row[] => x.map(() => ({ n: 1 })) };
  for (const r of Object.values(a)) r.n = 0;
}
"#;
    let params = params_changed(&[("lib.ts", lib)], "literals");
    assert_eq!(params.len(), 34);
    for (f, params) in &params {
        let expected: &[&str] = match f.as_str() {
            "lib.ts:literalOnly"
            | "lib.ts:memberOnly"
            | "lib.ts:copyOnly"
            | "lib.ts:fromOnly"
            | "lib.ts:mapOnly"
            | "lib.ts:assignOnly"
            | "lib.ts:groups"
            | "lib.ts:elementInPlace"
            | "lib.ts:pushInPlace"
            | "lib.ts:deleteInPlace"
            | "lib.ts:shadowed" => &[],
            _ => &["a"],
        };
        assert_eq!(*params, expected, "{f}");
    }
}

/// A `map` of an array of primitives holds what its callback hands back
/// (PR #133's first review): a part of another parameter, named as what
/// changes, or new values. What the callback calls a function for is not
/// followed, and the array the `map` is called on stands for it.
#[test]
fn ts_facts_follow_what_a_map_callback_hands_back() {
    let lib = r#"type Row = { n: number; xs: number[] };
type Rows = Record<string, Row>;
function lookup(m: Rows, k: string): Row { return m[k]; }
function withMap(m: Rows, f: (m: Rows) => void): void { f(m); }
export function byKey(ks: string[], m: Rows): void { const rows = ks.map((k) => m[k]); rows[0].n = 1; }
export function byGet(ks: string[], m: Map<string, Row>): void { for (const r of ks.map((k) => m.get(k)!)) r.n = 1; }
export function flat(ks: string[], m: Record<string, Row[]>): void { for (const r of ks.flatMap((k) => m[k])) r.n = 1; }
export function kept(ks: string[], m: Rows): void { ks.map((k) => m[k]).filter(Boolean).forEach((r) => { r.n = 1; }); }
export function inObject(ks: string[], m: Rows): void { const rows = ks.map((k) => ({ k, row: m[k] })); rows[0].row.n = 1; }
export function either(ks: string[], m: Rows): void { const rows = ks.map((k) => (k ? m[k] : { n: 0, xs: [] })); rows[0].n = 1; }
export function returned(ks: string[], m: Rows): void { const [r] = ks.map((k) => { if (k) return m[k]; return m.a; }); r.xs.push(1); }
export function nested(ks: string[], m: Rows): void { const rows = ks.map((k) => ks.map((j) => m[k + j])); rows[0][0].n = 1; }
export function ownKeys(m: Rows): void { for (const r of Object.keys(m).map((k) => m[k])) r.n = 1; }
export function inPlace(m: Rows): void { Object.keys(m).map((k) => m[k])[0].n = 1; }
export function flatInPlace(m: Record<string, Row[]>): void { Object.keys(m).flatMap((k) => m[k])[0].n = 1; }
export function called(ks: string[], m: Rows): void { const rows = ks.map((k) => lookup(m, k)); rows[0].n = 1; }
export function named(ks: string[], m: Rows): void { const pick = (k: string): Row => m[k]; const rows = ks.map(pick); rows[0].n = 1; }
export function accessor(ks: string[], m: Rows): void { const rows = ks.map((k) => ({ get row() { return m[k]; } })); rows[0].row.n = 1; }
export function yielded(ks: string[], m: Rows): void { for (const g of ks.map(function* (k) { yield m[k]; })) for (const r of g) r.n = 1; }
export function sorted(ks: string[], m: Record<string, Row[]>): void { const rows = ks.map((k) => m[k].filter((r) => r.n > 0).sort((a, b) => a.n - b.n)); rows[0][0].n = 1; }
export function collected(gs: string[], m: Rows): void { const p = gs.map((g) => g.split(",").reduce((o, k) => o.concat(m[k]), [] as Row[])); p[0][0].n = 1; }
export function grid(ys: number[], cells: Row[], w: number): void { const g = ys.map((y) => Array.from({ length: w }, (_, x) => cells[y * w + x])); g[0][0].n = 1; }
export function appended(ks: string[], m: Rows): void { const p = ks.map((k) => ([] as Row[]).concat(m[k])); p[0][0].n = 1; }
export function replaced(ks: string[], m: Rows): void { const p = ks.map((k) => [{ n: 0, xs: [] } as Row].with(0, m[k])); p[0][0].n = 1; }
export function filled(ks: string[], m: Rows): void { const p = ks.map((k) => new Array<Row>(1).fill(m[k])); p[0][0].n = 1; }
export function wrapped(ks: string[], m: Rows): void { const p = ks.map((k) => [{ k }].map((x) => m[x.k])); p[0][0].n = 1; }
export function pushed(ks: string[], m: Rows): void { const p = ks.map((k) => [[] as Row[]].filter((o) => o.push(m[k]))[0]); p[0][0].n = 1; }
export function walked(ks: string[], root: any): void { const p = ks.map((k) => k.split(".").reduce((o, j) => o[j], root)); p[0].n = 1; }
export function handed(ks: string[], m: Rows): void { withMap(m, (mm) => { const rows = ks.map((k) => mm[k]); rows[0].n = 1; }); }
export function pairs(ks: string[]): unknown { const g = ks.map((k): [string, number[]] => [k, []]); g[0][1].push(1); return g; }
export function objects(ks: string[]): unknown { const g = ks.map((k) => ({ k, n: 0, xs: [1] })); g[0].n = 1; g[0].xs.push(2); return g; }
export function sets(ks: string[]): unknown { const g = ks.map((k) => ({ k, seen: new Set<string>() })); g[0].seen.add("a"); return g; }
export function arrays(ks: string[]): unknown { const g = ks.map((k) => ks.map((j) => (k + j).length)); g[0].push(1); return g; }
export function elementInPlace(m: Rows): void { Object.keys(m).map((k) => m[k])[0] = { n: 1, xs: [] }; }
export function onlyRead(ks: string[], m: Rows): number { const rows = ks.map((k) => m[k]); rows.reverse(); return rows[0].n; }
"#;
    let params = params_changed(&[("lib.ts", lib)], "map callbacks");
    assert_eq!(params.len(), 33);
    for (f, params) in &params {
        let expected: &[&str] = match f.strip_prefix("lib.ts:").unwrap() {
            "called" | "named" | "accessor" | "yielded" => &["ks"],
            // Not followed: what an argument or an inner callback brings in.
            "appended" | "replaced" | "filled" | "wrapped" => &["ks"],
            "pushed" | "walked" | "handed" => &["ks"],
            "collected" => &["gs"],
            "grid" => &["ys"],
            "pairs" | "objects" | "sets" | "arrays" => &[],
            "elementInPlace" | "onlyRead" | "lookup" | "withMap" => &[],
            _ => &["m"],
        };
        assert_eq!(*params, expected, "{f}");
    }
}

/// A held value is no object only when all its declaration lets it be is a
/// primitive (PR #133's third review): a key that is not written out may
/// read a named member next to an index signature of strings, and an
/// assertion gives the type written in it. It may also read a member only a
/// guard shows (its fourth review): one arm of a union, a type parameter.
#[test]
fn ts_facts_judge_held_members_by_all_a_key_may_read() {
    let lib = r#"type Row = { n: number; xs: number[] };
type Mixed = { [k: string]: string } & { row: Row };
interface Tagged extends Array<string> { meta: Row }
interface Num { [i: number]: string; row: Row }
declare const TAG: unique symbol;
type Marked = { [k: string]: string; [TAG]: Row };
type Ev = { type: "add"; id: string; item: Row } | { type: "drop"; id: string };
class Base { name = "x"; }
class Derived extends Base { row: Row = { n: 1, xs: [] }; }
export function mixed(ks: "row"[], c: Mixed): void { const p = ks.map((k) => ({ k, v: c[k] })); p[0].v.n = 1; }
export function extended(ks: "meta"[], c: Tagged): void { const p = ks.map((k) => ({ k, v: c[k] })); p[0].v.n = 1; }
export function numbered(ks: "row"[], c: Num): void { const p = ks.map((k) => ({ k, v: c[k] })); p[0].v.n = 1; }
export function constantKey(ks: string[], c: Mixed): void { const f = "row" as const; const p = ks.map((k) => ({ k, v: c[f] })); p[0].v.n = 1; }
export function symbolKey(ks: string[], c: Marked): void { const p = ks.map((k) => ({ k, v: c[TAG] })); p[0].v.n = 1; }
export function castMember(ks: string[], c: string[]): void { const p = ks.map((k) => ({ k, v: (c as any).meta })); p[0].v.n = 1; }
export function castElement(ks: string[], c: Record<string, string>): void { const p = ks.map((k) => ({ k, v: (c as any)[k] })); p[0].v.n = 1; }
export function castTagged(ks: string[], c: string[]): void { const p = ks.map((k) => ({ k, v: (c as Tagged).meta })); p[0].v.n = 1; }
export function anyKeyOf<T extends { a: string }>(ks: (keyof T)[], c: T): void { const p = ks.map((k) => ({ k, v: c[k] })); (p[0].v as any).n = 1; }
export function inArray(k: "row", c: Mixed): void { const h = [c[k]]; h[0].n = 1; }
export function arm(ks: ("id" | "item")[], c: Ev): void { if (c.type !== "add") return; const p = ks.map((k) => ({ k, v: c[k] })); (p[0].v as Row).n = 1; }
export function having(ks: ("name" | "row")[], c: { name: string }): void { if (!("row" in c)) return; const p = ks.map((k) => ({ k, v: c[k] })); (p[0].v as Row).n = 1; }
export function instance(ks: ("name" | "row")[], c: Base): void { if (!(c instanceof Derived)) return; const p = ks.map((k) => ({ k, v: c[k] })); (p[0].v as Row).n = 1; }
export function besides<T extends object>(k: keyof T, c: T & { id: string }): void { const h = [c[k]]; (h[0] as any).n = 1; }
export function shared(ks: ("type" | "id")[], c: Ev): unknown { const p = ks.map((k) => ({ k, v: c[k] })); p[0].v = "x"; return p; }
export function strings(ks: string[], c: Record<string, string>): unknown { const p = ks.map((k) => ({ k, v: c[k] })); p[0].v = "x"; return p; }
export function items(ks: number[], c: string[]): unknown { const p = ks.map((k) => ({ k, v: c[k] })); p[0].v = "x"; return p; }
export function named(ks: ("a" | "b")[], c: { a: string; b: number }): unknown { const p = ks.map((k) => ({ k, v: c[k] })); p[0].v = "x"; return p; }
export function castReduce(c: Iterable<number>): unknown { const o = (c as number[]).reduce((o, v) => [...o, v], [] as number[]); o.push(1); return o; }
export function heldRow(ks: string[], c: Record<string, Row>): unknown { const p = ks.map((k) => ({ k, v: c[k] })); p[0].v = { n: 1, xs: [] }; return p; }
"#;
    let params = params_changed(&[("lib.ts", lib)], "held members");
    assert_eq!(params.len(), 20);
    for (f, params) in &params {
        let expected: &[&str] = match f.strip_prefix("lib.ts:").unwrap() {
            "strings" | "items" | "named" | "shared" | "castReduce" => &[],
            // The key of a type parameter: not followed.
            "anyKeyOf" => &["ks"],
            _ => &["c"],
        };
        assert_eq!(*params, expected, "{f}");
    }
}

/// Module state changed through `Object.values` and `Object.entries` of it
/// (PR #133's first review): the arrays they give are new, what is in them
/// is not. Reading it that way, or changing only the array, is no write.
/// Each function has a table of its own.
#[test]
fn ts_facts_see_a_table_changed_through_its_values() {
    let changing = [
        "for (const r of Object.values(T)) r.n += 1;",
        "for (const [, r] of Object.entries(T)) r.xs.push(1);",
        "for (const [, { xs }] of Object.entries(T)) xs.push(1);",
        "for (const p of Object.entries(T)) p[1].n = 1;",
        "for (const p of Object.entries(T)) { p.reverse(); (p[0] as any).n = 1; }",
        "const r: any = Object.entries(T)[0].slice(1)[0]; r.n = 1;",
        "Object.values(T)[0].n = 3;",
        "Object.entries(T)[0][1].n = 3;",
        "Object.values(T).find((r) => r.n > 0)!.n = 3;",
        "Object.values(T).filter((r) => r.n > 0).sort((x, y) => x.n - y.n)[0].n = 3;",
        "Object.values(T).forEach((r) => { r.n = 3; });",
        "Object.entries(T).forEach(([, r]) => { r.n = 3; });",
        "const rows = Object.values(T); rows[0].n = 3;",
        "let rows: Row[]; rows = Object.values(T); for (const r of rows) r.n = 3;",
        "[Object.values(T)[0].n] = [3];",
        "(f.length > 0 ? [] : Object.values(T))[0].n = 3;",
        "bump(Object.values(T));",
        "return Object.values(T)[0];",
        "for (const [, r] of Object.entries(T)) if (r.n > 0) return r;",
    ];
    let reading = [
        "let s = 0; for (const r of Object.values(T)) s += r.n; return s;",
        "let s = 0; for (const [, r] of Object.entries(T)) s += r.n; return s;",
        "for (const [k, r] of Object.entries(T)) if (r.n > 0) return k;",
        "return Object.values(T).length;",
        "return Object.values(T).filter((r) => r.n > 0).length;",
        "return Object.entries(T).map(([k, r]) => `${k}${r.n}`);",
        "return Object.fromEntries(Object.entries(T).map(([k, r]) => [k, r.n]));",
        "return Object.values(T).sort((x, y) => x.n - y.n)[0].n;",
        "const rows = Object.values(T); rows.sort((x, y) => x.n - y.n); return rows[0].n;",
        "const rows = Object.values(T); rows.push({ n: 1, xs: [] }); return rows.length;",
        "return total(Object.values(T));",
        "const ns = Object.values(N); ns.push(3); return ns;",
        "return Object.entries(N);",
    ];
    let files: Vec<(String, String)> = changing
        .iter()
        .chain(&reading)
        .enumerate()
        .map(|(i, body)| {
            let text = format!(
                r#"type Row = {{ n: number; xs: number[] }};
const T: Record<string, Row> = {{ a: {{ n: 1, xs: [] }}, b: {{ n: 2, xs: [] }} }};
const N: Record<string, number> = {{ a: 1, b: 2 }};
function bump(rows: Row[]): void {{ for (const r of rows) r.n += 1; }}
function total(rows: Row[]): number {{ let s = 0; for (const r of rows) s += r.n; return s; }}
export function f(): unknown {{ {body} return undefined; }}
export function reads(): number {{ return T.a.n + N.a; }}
export const used = [bump, total];
"#
            );
            (format!("m{i}.ts"), text)
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    for (file, text) in &files {
        write(&src.join(file), text);
    }
    let facts = rustport::partial::ts::read_facts(&src).unwrap();
    let function = |id: String| {
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("no {id}"))
    };
    for (i, body) in changing.iter().chain(&reading).enumerate() {
        let table = format!("m{i}.ts:T");
        let expected: &[String] = if i < changing.len() { &[table] } else { &[] };
        let f = function(format!("m{i}.ts:f"));
        assert_eq!(f.writes_state, expected, "{body}");
        let reads = function(format!("m{i}.ts:reads"));
        assert_eq!(reads.reads_changing_state, expected, "{body}");
    }
}

/// An element taken out of an `any` (`shift`, `at`) and changed at once is
/// one of the array it may be (PR #128's second review); one only read
/// changes nothing.
#[test]
fn ts_facts_follow_an_element_taken_out_of_an_any() {
    let lib = r#"type Row = { n: number };
export function called(a: number[]): void { const g = (...xs: any): void => { xs.shift().push(9); }; g(a); }
export function spliced(a: Row[]): void { const c = a.slice(); const d: any = c.splice(0, 1); d.shift().n = 9; }
export function direct(a: any): void { a.at(0).push(1); }
export function drained(a: Row[]): void {
  const queue = a.slice();
  const taken = queue.splice(0, 2);
  let r: Row | undefined;
  while ((r = taken.shift())) r.n = 0;
}
export function read(a: any): number { return a.at(0).n; }
"#;
    let params = params_changed(&[("lib.ts", lib)], "taken out of an any");
    assert_eq!(params.len(), 5);
    for (f, params) in &params {
        let expected: &[&str] = if f == "lib.ts:read" { &[] } else { &["a"] };
        assert_eq!(*params, expected, "{f}");
    }
}

/// A standard method replaced in a pattern or by a loop's target (issue
/// #124) is no copy any more; one only put in a literal still is.
#[test]
fn ts_facts_read_a_method_replaced_in_a_pattern() {
    let lib = "export function f(a: number[]): void { const c = a.slice(); c.push(1); }\n";
    let body = "function (this: any[]) { return this; }";
    let projects: [(String, &[&str]); 5] = [
        (format!("[Array.prototype.slice] = [{body}];\n"), &["a"]),
        (
            format!("({{ x: [(Array.prototype.slice as any)] }} = {{ x: [{body}] }});\n"),
            &["a"],
        ),
        (
            format!("for (Array.prototype.slice of [{body}]) {{ /* the target */ }}\n"),
            &["a"],
        ),
        (
            "export const all = [Array.prototype.slice, { s: Array.prototype.slice }];\n".into(),
            &[],
        ),
        (
            "export const own = (<any>Array.prototype).slice;\n".into(),
            &[],
        ),
    ];
    for (setup, expected) in projects {
        let params = params_changed(&[("lib.ts", lib), ("setup.ts", &setup)], &setup);
        assert_eq!(params["lib.ts:f"], expected, "{setup}");
    }
}

/// Literals 300 deep, written through, take about as long as ones not
/// written through: asking the checker for the type of each literal inside
/// took 67 s where this takes 0.4.
#[test]
fn ts_facts_of_300_literals_inside_one_another_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for (written, expected) in [("t", &[] as &[&str]), ("t.x", &["a"])] {
            let lib = format!(
                "export function f(a: number[]): void {{\n  const t: any = {}a{};\n  {written}.n = 1;\n}}\n",
                "{ x: ".repeat(300),
                " }".repeat(300)
            );
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let start = std::time::Instant::now();
                let params = params_changed(&[("lib.ts", &lib)], written);
                fastest = fastest.min(start.elapsed().as_secs_f64());
                assert_eq!(params["lib.ts:f"], expected, "{written}");
            }
            took.push(fastest);
        }
        took
    });
    assert!(took[1] < 3.0 * took[0] + 1.0, "{took:?}");
}

/// An array method replaced behind a cast of the member itself (issue
/// #124, item 2): `(Array.prototype.slice as unknown) = ..`, `(<unknown>..)
/// = ..`, `(.. satisfies unknown) = ..` and `delete (.. as any)` change
/// `slice` as the plain assignment does, and no other method. Reading the
/// member through a cast changes nothing.
#[test]
fn ts_facts_read_a_replaced_method_behind_a_cast() {
    let lib = r#"export type Row = { n: number };
export function pushSlice(a: Row[], x: Row): number {
  a.slice().push(x);
  return 0;
}
export function pushFilter(a: Row[], x: Row): number {
  a.filter((r) => r.n > 0).push(x);
  return 0;
}
"#;
    let body = "function <T>(this: T[]): T[] {\n  return this;\n}";
    let projects: [(&str, String, &[&str]); 5] = [
        (
            "as",
            format!("(Array.prototype.slice as unknown) = {body};\n"),
            &["a"],
        ),
        (
            "angle",
            format!("(<unknown>Array.prototype.slice) = {body};\n"),
            &["a"],
        ),
        (
            "satisfies",
            format!("(Array.prototype.slice satisfies unknown) = {body};\n"),
            &["a"],
        ),
        (
            "delete",
            "// eslint-disable-next-line @typescript-eslint/no-explicit-any\ndelete (Array.prototype.slice as any);\n".into(),
            &["a"],
        ),
        (
            "read",
            "export const own = Array.prototype.slice as unknown;\n".into(),
            &[],
        ),
    ];
    for (name, patch, want) in projects {
        let params = params_changed(&[("lib.ts", lib), ("patch.ts", &patch)], name);
        assert_eq!(params["lib.ts:pushSlice"], want, "{name}");
        assert!(params["lib.ts:pushFilter"].is_empty(), "{name}: {params:?}");
    }
}

/// A parameter is followed through any number of local names (issue #124,
/// item 3): the walk ended 8 names away, so the write through the ninth
/// (`v9`) was none. At 8, 9, 10 and 4000 names: a write of the array
/// (`array`) and of an element of its copy (`element`) change `a` and only
/// `a`; a write of the copy itself (`copy`) changes no parameter.
#[test]
fn ts_facts_follow_a_parameter_through_any_number_of_names() {
    let lengths = [8usize, 9, 10, 4000];
    let mut lib = String::from("export type Row = { n: number };\n");
    for n in lengths {
        for (name, first, write) in [
            ("array", "a", ".push(x)"),
            ("element", "a.slice()", "[0].n = x.n"),
            ("copy", "a.slice()", ".push(x)"),
        ] {
            lib.push_str(&format!(
                "export function {name}{n}(a: Row[], b: Row[], x: Row): number {{\n  const v1: Row[] = {first};\n"
            ));
            for i in 2..=n {
                lib.push_str(&format!("  const v{i}: Row[] = v{};\n", i - 1));
            }
            lib.push_str(&format!("  v{n}{write};\n  return b.length;\n}}\n"));
        }
    }
    let params = params_changed(&[("lib.ts", &lib)], "names");
    for n in lengths {
        assert_eq!(params[&format!("lib.ts:array{n}")], ["a"], "array{n}");
        assert_eq!(params[&format!("lib.ts:element{n}")], ["a"], "element{n}");
        let copy = &params[&format!("lib.ts:copy{n}")];
        assert!(copy.is_empty(), "copy{n}: {copy:?}");
    }
}

/// 2000 functions each writing the end of a chain of 2000 names outside
/// them (a `var` of a module-level block, no module state) take about as
/// long as 2000 functions writing its first name (PR #126, first security
/// review): walking the chain again for every function took 12 s and more
/// where this takes under one. Each keeps the faster of two runs.
#[test]
fn ts_facts_of_2000_writes_to_a_chain_outside_read_in_time() {
    let n = 2000;
    let took = timed(2.0, 2.0, || {
        let mut took = Vec::new();
        for end in [1, n] {
            let mut lib = String::from("if (true) {\n  var v0: number[] = [];\n");
            for i in 1..=n {
                lib.push_str(&format!("  var v{i}: number[] = v{};\n", i - 1));
            }
            lib.push_str("}\n");
            for i in 0..n {
                lib.push_str(&format!(
                    "export function f{i}(a: number[]): void {{\n  v{end}.push(a.length);\n}}\n"
                ));
            }
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let params = params_changed(&[("lib.ts", &lib)], "outside");
                fastest = fastest.min(started.elapsed().as_secs_f64());
                assert_eq!(params.len(), n);
                assert!(params.values().all(Vec::is_empty), "v{end}");
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 2.0 * took[0] + 2.0,
        "first name {:.2}s, last name {:.2}s",
        took[0],
        took[1]
    );
}

/// `suggest` on a project with an unnamed default function and class
/// (issue #101, Argus's note 2 on PR #100's third review): the extractor no
/// longer stops it, and the facts' rule for such an export (no project
/// function or class, its whole module) decides. Calling the default
/// function by name or through the namespace, or making the default class,
/// writes `<module>:*`; reading an export of that module, or what the
/// default changes, reads changing state; a pure function stays a
/// candidate.
#[test]
fn ts_suggest_takes_an_unnamed_default_function_or_class_as_its_whole_module() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("anon");
    let src = project.join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &src.join("other.ts"),
        r#"const LOG: number[] = [];
export const COUNTS: number[] = [0, 0];
export default function (s: number): void {
  LOG.push(s);
  COUNTS[0] += 1;
}
export function logged(): number {
  return LOG.length;
}
"#,
    );
    write(
        &src.join("klass.ts"),
        r#"const MADE: number[] = [];
export default class {
  n: number;
  constructor(n: number) {
    this.n = n;
    MADE.push(n);
  }
  twice(): number {
    return this.n * 2;
  }
}
export function made(): number {
  return MADE.length;
}
"#,
    );
    write(
        &src.join("lib.ts"),
        r#"import addLog, { COUNTS } from "./other.ts";
import * as o from "./other.ts";
import Box from "./klass.ts";
export function callsDefault(x: number): number {
  addLog(x);
  return x;
}
export function callsNsDefault(x: number): number {
  o.default(x);
  return x;
}
export function makesDefault(x: number): number {
  return new Box(x).twice();
}
export function readsCounts(): number {
  return COUNTS.length;
}
export function pure(x: number): number {
  return x - 1;
}
"#,
    );
    let report = suggest(&project, dir.path());
    for (id, state) in [
        ("lib.ts:callsDefault", "other.ts:*"),
        ("lib.ts:callsNsDefault", "other.ts:*"),
        ("lib.ts:makesDefault", "klass.ts:*"),
        ("lib.ts:readsCounts", "other.ts:COUNTS"),
        ("other.ts:logged", "other.ts:LOG"),
        ("klass.ts:made", "klass.ts:MADE"),
    ] {
        let e = entry(&report, id);
        assert!(codes(e).contains(&"state".to_string()), "{id}: {e}");
        assert!(details(e).contains(state), "{id}: {e}");
    }
    let pure = entry(&report, "lib.ts:pure");
    assert!(codes(pure).is_empty(), "{pure}");
}

/// What `export default` hands out without a name (an arrow, an object
/// literal; issue #99, Argus's D1 and N6 on PR #100's second review) is no
/// project function or module binding the facts follow: calling it by
/// name or through the namespace uses its whole module (`<module>:*`), so
/// the caller is left out and the module's exports change for their
/// readers. A function value at module level that is not a project
/// function (the default arrow, an object literal's method) changes what
/// it changes for its readers too.
#[test]
fn ts_facts_take_an_unnamed_default_export_as_its_whole_module() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &src.join("other.ts"),
        r#"const LOG: number[] = [];
const SEEN: number[] = [];
export const COUNTS: number[] = [0, 0];
export default (s: number): void => {
  LOG.push(s);
};
const H = {
  a: (): void => {
    SEEN.push(1);
  },
};
export function callH(): void {
  H.a();
}
export function logged(): number {
  return LOG.length;
}
export function seen(): number {
  return SEEN.length;
}
"#,
    );
    write(
        &src.join("obj.ts"),
        r#"const BUMPS: number[] = [];
export default {
  bump(): void {
    BUMPS.push(7);
  },
};
export function bumps(): number {
  return BUMPS.length;
}
"#,
    );
    write(
        &src.join("lib.ts"),
        r#"import * as o from "./other.ts";
import addLog, { COUNTS } from "./other.ts";
import d from "./obj.ts";
import * as ob from "./obj.ts";
export function dDefaultFn(x: number): number {
  addLog(x);
  return x;
}
export function dNsDefaultFn(x: number): number {
  o.default(x);
  return x;
}
export function nDefault(x: number): number {
  d.bump();
  return x;
}
export function nNsDefault(x: number): number {
  ob.default.bump();
  return x;
}
export function dReadCounts(): number {
  return COUNTS.length;
}
export function dPure(x: number): number {
  return x - 1;
}
"#,
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |id: &str| {
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for (name, module) in [
        ("dDefaultFn", "other.ts"),
        ("dNsDefaultFn", "other.ts"),
        ("nDefault", "obj.ts"),
        ("nNsDefault", "obj.ts"),
    ] {
        assert_eq!(
            function(&format!("lib.ts:{name}")).writes_state,
            [format!("{module}:*")],
            "{name}"
        );
    }
    for (id, state) in [
        ("lib.ts:dReadCounts", "other.ts:COUNTS"),
        ("other.ts:logged", "other.ts:LOG"),
        ("other.ts:seen", "other.ts:SEEN"),
        ("obj.ts:bumps", "obj.ts:BUMPS"),
    ] {
        assert_eq!(function(id).reads_changing_state, [state], "{id}");
    }
    let pure = function("lib.ts:dPure");
    assert!(pure.writes_state.is_empty() && pure.reads_changing_state.is_empty());
}

/// A namespace held by a module binding (`const NS = o`, issue #99, Argus's
/// D3 on PR #100's second review) may change any export of its module
/// through that binding: a function reading an export by name reads
/// changing state. A member read at module level (`const L = p.LIMIT`)
/// hands no namespace on.
#[test]
fn ts_facts_take_a_namespace_held_at_module_level_as_handed_on() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(
        &src.join("other.ts"),
        "export const COUNTS: number[] = [0, 0];\n",
    );
    write(
        &src.join("other2.ts"),
        "export const ROWS: number[] = [1, 2];\nexport const LIMIT = 3;\n",
    );
    write(
        &src.join("lib.ts"),
        r#"import * as o from "./other.ts";
import { COUNTS } from "./other.ts";
import * as p from "./other2.ts";
import { ROWS } from "./other2.ts";
const NS = o;
export const L = p.LIMIT;
export function dAliasPush(x: number): number {
  NS.COUNTS.push(x);
  return x;
}
export function dReadCounts(): number {
  return COUNTS.length;
}
export function dReadRows(): number {
  return ROWS.length;
}
"#,
    );
    let facts = rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |id: &str| {
        facts
            .facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    assert_eq!(
        function("lib.ts:dReadCounts").reads_changing_state,
        ["other.ts:COUNTS"]
    );
    assert!(function("lib.ts:dReadRows").reads_changing_state.is_empty());
    assert_eq!(function("lib.ts:dAliasPush").writes_state, ["lib.ts:NS"]);
}

/// The worst shapes of the lookups of issue #99: n functions each reading
/// one of n properties of one table, a chain of n locals each handed the
/// one before (the last called), n functions each finding a name in a
/// typed table of functions, n bindings each made by a function returning
/// the next one's call, and n callbacks each handed a table's rows.
fn opaque_shapes(src: &Path, n: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut table = String::from("const T = {\n");
    for i in 0..n {
        table.push_str(&format!("  p{i}: {i},\n"));
    }
    table.push_str("};\n");
    for i in 0..n {
        table.push_str(&format!(
            "export function f{i}(x: number): number {{\n  return x + T.p{i};\n}}\n"
        ));
    }
    write(&src.join("table.ts"), &table);
    let mut chain = String::from(
        "const H = { run: (x: number): number => x + 1 };\nexport function run(x: number): number {\n  const h0 = H.run;\n",
    );
    for i in 1..n {
        chain.push_str(&format!("  const h{i} = h{};\n", i - 1));
    }
    chain.push_str(&format!("  return h{}(x);\n}}\n", n - 1));
    write(&src.join("chain.ts"), &chain);
    let mut found = String::from(
        "interface Command {\n  name: string;\n  run: () => number;\n}\nconst COMMANDS: Command[] = [{ name: \"a\", run: () => 1 }];\n",
    );
    for i in 0..n {
        found.push_str(&format!(
            "export function g{i}(): string {{\n  return COMMANDS.find((c) => c.name === \"k{i}\")?.name ?? \"\";\n}}\n"
        ));
    }
    write(&src.join("found.ts"), &found);
    let mut made = String::new();
    for i in 0..n {
        made.push_str(&format!(
            "function mk{i}(): {{ v: number }} {{\n  return mk{}();\n}}\nconst a{i} = mk{i}();\n",
            i + 1
        ));
    }
    made.push_str(&format!(
        "function mk{n}(): {{ v: number }} {{\n  return {{ v: 1 }};\n}}\nexport function last(): number {{\n  return a0.v;\n}}\n"
    ));
    write(&src.join("made.ts"), &made);
    let mut rows = String::from("const ROWS = [{ n: 1, tags: [\"x\"] }];\n");
    for i in 0..n {
        rows.push_str(&format!(
            "export function r{i}(): number[] {{\n  return ROWS.map((r) => r.n + {i}).filter((v) => v > 0);\n}}\n"
        ));
    }
    write(&src.join("rows.ts"), &rows);
}

/// A module of n exports reached through a namespace: n functions each
/// reading one by name, n each handing the namespace on (issue #99, Argus
/// on PR #100). A program of its own: with `opaque_shapes` the n=4000 one
/// took 730 MiB of the frontend's 1 GiB data limit, and a CI runner once
/// ended it with `std::bad_alloc` (issue #123). Apart they take 520 and
/// 640 MiB (measured on aarch64).
fn namespace_shapes(src: &Path, n: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut exported = String::new();
    for i in 0..n {
        exported.push_str(&format!("export const b{i} = {{ n: [{i}] }};\n"));
    }
    write(&src.join("exported.ts"), &exported);
    let mut ns = String::from("import * as o from \"./exported.ts\";\n");
    for i in 0..n {
        ns.push_str(&format!(
            "export function u{i}(): number {{\n  return o.b{i}.n.length;\n}}\nexport function h{i}(f: (m: unknown) => void): void {{\n  f(o);\n}}\n"
        ));
    }
    write(&src.join("ns.ts"), &ns);
}

/// The worst shapes of the copy and handing rules (issue #99, Momus on PR
/// #100): an object of n primitives spread by n functions; a chain of n
/// functions each handing its parameter to the next, the last changing
/// it, each handed a table's rows by its own function; n standard methods
/// replaced, next to a standard method that is not. A program of its own:
/// with `opaque_shapes` the n=4000 one went past the frontend's 1 GiB data
/// limit (the same before these rules, measured on each part).
fn copies_shapes(src: &Path, n: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut copies = String::from("const D = {\n");
    for i in 0..n {
        copies.push_str(&format!("  m{i}: {i},\n"));
    }
    copies.push_str("};\nconst R = { rows: [1, 2] };\nconst B = [1, 2, 3];\nexport function j(): number {\n  return B.indexOf(2);\n}\n");
    // A member of D (n of them, past the parts followed) put in another
    // object, and the names of D (`Object.keys`) each put in a new array.
    copies.push_str("export function big(k: string, o: { v: number }): void {\n  o.v = D[k as keyof typeof D];\n}\nconst KEYS = Object.keys(D);\nexport function keys(): string[][] {\n  return KEYS.map((k) => [k]);\n}\n");
    for i in 0..n {
        copies.push_str(&format!(
            "export function s{i}(): number {{\n  return {{ ...D, m{i}: 0 }}.m0;\n}}\nfunction c{i}(a: number[]): number {{\n  return c{}(a) + 1;\n}}\nexport function k{i}(): number {{\n  return c{i}(R.rows);\n}}\nArray.prototype.x{i} = function (): number {{\n  return {i};\n}};\n",
            i + 1
        ));
    }
    copies.push_str(&format!(
        "function c{n}(a: number[]): number {{\n  a[0] = 1;\n  return 0;\n}}\n"
    ));
    write(&src.join("copies.ts"), &copies);
}

/// The facts of `opaque_shapes`, n = 2000 and 4000, in linear time (4000
/// within three times 2000 plus a second), with what each shape must find.
#[test]
fn ts_facts_of_2000_opaque_uses_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            opaque_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                let last = n - 1;
                assert!(f(&format!("table.ts:f{last}")).writes_state.is_empty());
                assert_eq!(f("chain.ts:run").writes_state, ["chain.ts:H"]);
                assert!(f(&format!("found.ts:g{last}")).writes_state.is_empty());
                assert!(f(&format!("rows.ts:r{last}")).writes_state.is_empty());
                // However deep the chain of calls, a0 gets a class: a read or,
                // past the stack, a write of what is not known.
                assert!(f("made.ts:last").writes_state.len() <= 1);
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// The facts of `namespace_shapes`, n = 2000 and 4000, in linear time (4000
/// within three times 2000 plus a second), with what each shape must find.
#[test]
fn ts_facts_of_2000_namespace_uses_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            namespace_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                let last = n - 1;
                let u = f(&format!("ns.ts:u{last}"));
                assert_eq!(u.reads_state, [format!("exported.ts:b{last}")]);
                assert_eq!(u.reads_changing_state, u.reads_state);
                assert_eq!(f(&format!("ns.ts:h{last}")).writes_state, ["exported.ts:*"]);
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// The facts of `copies_shapes`, n = 2000 and 4000, in linear time (4000
/// within three times 2000 plus a second), with what each shape must find.
#[test]
fn ts_facts_of_2000_copies_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            copies_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                let last = n - 1;
                assert!(f(&format!("copies.ts:s{last}")).writes_state.is_empty());
                // However far the change, the rows are let out.
                assert_eq!(f("copies.ts:k0").writes_state, ["copies.ts:R"]);
                assert_eq!(
                    f(&format!("copies.ts:k{last}")).writes_state,
                    ["copies.ts:R"]
                );
                // The replaced methods are not `indexOf`.
                assert!(f("copies.ts:j").writes_state.is_empty());
                // Primitives, however many members.
                assert!(f("copies.ts:big").writes_state.is_empty());
                assert!(f("copies.ts:keys").writes_state.is_empty());
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// n functions each handing a module array to a project function with one
/// object of n members (`argument`: `CFG`), four times (Momus's objargs
/// probe on PR #100's second review), and one object with a function
/// member. With `argument` a number, the same program hands no object.
fn object_argument_shapes(src: &Path, n: usize, argument: &str) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let members: Vec<String> = (0..n).map(|i| format!("k{i}: {i}")).collect();
    let mut text = format!(
        "export function dot(a: number[], c: {{ k0: number }} | number): number {{\n  return a.length + (typeof c === \"number\" ? c : c.k0);\n}}\nconst TABLE = [1, 2, 3];\nexport const CFG = {{ {} }};\nconst RUN = {{ k0: 1, run: () => 1 }};\nexport function g(): number {{\n  return dot(TABLE, RUN);\n}}\n",
        members.join(", ")
    );
    let calls = vec![format!("dot(TABLE, {argument})"); 4].join(" + ");
    for i in 0..n {
        text.push_str(&format!(
            "export function f{i}(): number {{\n  return {calls} + {i};\n}}\n"
        ));
    }
    write(&src.join("core.ts"), &text);
}

/// The facts of `object_argument_shapes`, n = 2000 and 4000, in linear
/// time (4000 within three times 2000 plus a second): an object of plain
/// members is no function to hand the array to, one with an arrow member
/// is. Reading the object's members at each call took 4000 to only 2.3
/// to 2.9 times 2000 (5.8 s and 16.9 s here), within that bound, so n =
/// 4000 is also held to twice the same program handing a number plus a
/// second.
#[test]
fn ts_facts_of_2000_object_arguments_read_in_time() {
    let fastest_of = |src: &Path| {
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            rustport::partial::ts::read_facts(src).unwrap_or_else(|e| panic!("{e:?}"));
            fastest = fastest.min(started.elapsed().as_secs_f64());
        }
        fastest
    };
    let control = {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        object_argument_shapes(&src, 4000, "1");
        fastest_of(&src)
    };
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            object_argument_shapes(&src, n, "CFG");
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                assert!(f("core.ts:f0").writes_state.is_empty());
                assert!(f(&format!("core.ts:f{}", n - 1)).writes_state.is_empty());
                assert!(
                    f("core.ts:g")
                        .writes_state
                        .contains(&"core.ts:TABLE".to_string()),
                    "{:?}",
                    f("core.ts:g").writes_state
                );
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
    assert!(
        took[1] < 2.0 * control + 1.0,
        "n=4000 {:.2}s, handing a number {control:.2}s",
        took[1]
    );
}

/// A balanced `??` tree of `y{lo}` .. `y{hi - 1}`: wide but shallow, so no
/// tree walk of the frontend or of TypeScript nests n deep.
fn either_tree(lo: usize, hi: usize) -> String {
    if hi - lo == 1 {
        format!("y{lo}")
    } else {
        let mid = (lo + hi) / 2;
        format!("({} ?? {})", either_tree(lo, mid), either_tree(mid, hi))
    }
}

/// The worst shapes of following a parameter through either side of `??`,
/// `||`, `&&` or `?:` (issue #101): one function whose n written locals
/// each come from either of the two before it (`(c ? y1 : y0) ?? y1`, paths
/// doubling with every local), one `??` tree of all n read by n more written
/// locals, and n functions changing a parameter in place through `?:` and
/// through a local made by `??`.
fn either_side_shapes(src: &Path, n: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut text = String::from(
        "export function wide(p: number[], q: number[], c: boolean): number {\n  const y0 = p;\n  const y1 = c ? y0 : q;\n",
    );
    for i in 2..n {
        text.push_str(&format!(
            "  const y{i} = (c ? y{} : y{}) ?? y{};\n  y{i}.push({i});\n",
            i - 1,
            i - 2,
            i - 1
        ));
    }
    text.push_str(&format!("  const hub = {};\n", either_tree(0, n)));
    for i in 0..n {
        text.push_str(&format!("  const z{i} = hub || y{i};\n  z{i}.push({i});\n"));
    }
    text.push_str("  return 0;\n}\n");
    for i in 0..n {
        text.push_str(&format!(
            "export function e{i}(a: number[], b: number[], d: number[] | null, k: boolean): number {{\n  (k ? a : b).push({i});\n  const xs = d ?? [];\n  xs.push(1);\n  return xs.length;\n}}\n"
        ));
    }
    write(&src.join("core.ts"), &text);
}

/// The facts of `either_side_shapes`, n = 2000 and 4000, in linear time
/// (4000 within three times 2000 plus a second), with what each shape must
/// find.
#[test]
fn ts_facts_of_2000_either_sides_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            either_side_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                assert_eq!(f("core.ts:wide").mutated_params, ["p", "q"]);
                assert_eq!(f("core.ts:e0").mutated_params, ["a", "b", "d"]);
                assert_eq!(
                    f(&format!("core.ts:e{}", n - 1)).mutated_params,
                    ["a", "b", "d"]
                );
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// The worst shapes of telling a changed copy from a changed element
/// (issue #101): one function whose n locals are each a copy of the one
/// before (`x1 = x0.slice()`), each pushed to and each with an element
/// changed (every local reached at both levels), one function destructuring
/// a `??` tree of n locals into n names and pushing to each (every name's
/// source is that one tree: 157 s at n = 2000 without the walk's memo per
/// expression, 2 s with it), n functions changing only a mapped copy of
/// their parameter and n changing its elements through a filtered copy.
fn copy_level_shapes(src: &Path, n: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut text = String::from(
        "type Row = { n: number };\nexport function chain(a: Row[]): number {\n  const x0 = a.slice();\n  x0.push({ n: 0 });\n",
    );
    for i in 1..n {
        text.push_str(&format!(
            "  const x{i} = x{}.slice();\n  x{i}.push({{ n: {i} }});\n  x{i}[0].n = {i};\n",
            i - 1
        ));
    }
    text.push_str(
        "  return 0;\n}\nexport function spread(p: number[][], q: number[][]): number {\n",
    );
    for i in 0..n {
        let from = if i % 2 == 0 { "p" } else { "q" };
        text.push_str(&format!("  const y{i} = {from};\n"));
    }
    let names: Vec<String> = (0..n).map(|i| format!("d{i}")).collect();
    text.push_str(&format!(
        "  const [{}] = {};\n",
        names.join(", "),
        either_tree(0, n)
    ));
    for i in 0..n {
        text.push_str(&format!("  d{i}.push({i});\n"));
    }
    text.push_str("  return 0;\n}\n");
    for i in 0..n {
        text.push_str(&format!(
            "export function k{i}(a: Row[]): number {{\n  const rows = a.map((r) => ({{ r, v: r.n + {i} }}));\n  rows.sort((p, q) => p.v - q.v);\n  return rows.length;\n}}\nexport function m{i}(a: Row[]): number {{\n  const rows = a.filter((r) => r.n > {i});\n  rows.forEach((r) => {{\n    r.n = 0;\n  }});\n  return rows.length;\n}}\n"
        ));
    }
    write(&src.join("core.ts"), &text);
}

/// The facts of `copy_level_shapes`, n = 2000 and 4000, in linear time
/// (4000 within three times 2000 plus a second), with what each shape must
/// find.
#[test]
fn ts_facts_of_2000_changed_copies_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            copy_level_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                let last = n - 1;
                assert_eq!(f("core.ts:chain").mutated_params, ["a"]);
                assert_eq!(f("core.ts:spread").mutated_params, ["p", "q"]);
                for i in [0, last] {
                    assert!(
                        f(&format!("core.ts:k{i}")).mutated_params.is_empty(),
                        "k{i}"
                    );
                    assert_eq!(f(&format!("core.ts:m{i}")).mutated_params, ["a"], "m{i}");
                }
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// Writes through unnamed copies (PR #105's first review), n of each: one
/// function per 100 links of `.slice()[0].xs.pop()!.xs` (every `pop`
/// writes, walking back through the copies and pops before it; a link
/// longer than about 200 stops TypeScript's own binder first), a write to
/// an element of a `filter` copy, and a write through `?:`, `??`, two
/// copies and `find`.
fn in_place_copy_shapes(src: &Path, n: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut text = String::from("type Box = { n: number; xs: Box[] };\n");
    for c in 0..n / 100 {
        text.push_str(&format!(
            "export function chain{c}(a: Box[]): number {{\n  a{}.push({{ n: 0, xs: [] }});\n  return 0;\n}}\n",
            ".slice()[0].xs.pop()!.xs".repeat(100)
        ));
    }
    for i in 0..n {
        text.push_str(&format!(
            "export function wide{i}(a: Box[]): number {{\n  a.filter((r) => r.n > {i})[0].n = {i};\n  return 0;\n}}\nexport function either{i}(a: Box[], b: Box[], f: boolean): number {{\n  (f ? a : b ?? a).slice().find((r) => r.n === {i})!.xs.slice()[0].n = 1;\n  return 0;\n}}\n"
        ));
    }
    write(&src.join("core.ts"), &text);
}

/// The facts of `in_place_copy_shapes`, n = 2000 and 4000, in linear time
/// (4000 within three times 2000 plus a second), with every function
/// changing what it was handed.
#[test]
fn ts_facts_of_2000_writes_through_unnamed_copies_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            in_place_copy_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                for c in [0, n / 100 - 1] {
                    assert_eq!(
                        f(&format!("core.ts:chain{c}")).mutated_params,
                        ["a"],
                        "chain{c}"
                    );
                }
                for i in [0, n - 1] {
                    assert_eq!(
                        f(&format!("core.ts:wide{i}")).mutated_params,
                        ["a"],
                        "wide{i}"
                    );
                    assert_eq!(
                        f(&format!("core.ts:either{i}")).mutated_params,
                        ["a", "b"],
                        "either{i}"
                    );
                }
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// Writes through copies sorted or reversed in place (issue #107), n of
/// each: one function per 100 links of `.reverse()` after a copy, ending in
/// an element write (every `reverse` writes the chain before it, and that
/// walk now goes back through every earlier link to the copy), a write to
/// an element of a sorted `filter` copy, a write through `?:`, a copy, a
/// `sort` and a `reverse`, and (also issue #107) one through a type
/// assertion, a comma, `?:`, a copy and a `reverse`.
fn sorted_copy_shapes(src: &Path, n: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut text = String::from(
        "type Box = { n: number; xs: Box[] };\nconst by = (p: Box, q: Box): number => p.n - q.n;\n",
    );
    for c in 0..n / 100 {
        text.push_str(&format!(
            "export function chain{c}(a: Box[]): number {{\n  a.slice(){}[0].n = 1;\n  return 0;\n}}\n",
            ".reverse()".repeat(100)
        ));
    }
    for i in 0..n {
        text.push_str(&format!(
            "export function wide{i}(a: Box[]): number {{\n  a.filter((r) => r.n > {i}).sort(by)[0].n = {i};\n  return 0;\n}}\nexport function either{i}(a: Box[], b: Box[], f: boolean): number {{\n  (f ? a : b).slice().sort(by).reverse()[0].xs.push(a[{i}]);\n  return 0;\n}}\nexport function asserted{i}(a: Box[], b: Box[], f: boolean): number {{\n  (<Box[]>(0, f ? a : b)).slice().reverse()[0].n = {i};\n  return 0;\n}}\n"
        ));
    }
    write(&src.join("core.ts"), &text);
}

/// The facts of `sorted_copy_shapes`, n = 2000 and 4000, in linear time
/// (4000 within three times 2000 plus a second), with every function
/// changing what it was handed.
#[test]
fn ts_facts_of_2000_writes_through_sorted_copies_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            sorted_copy_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                for c in [0, n / 100 - 1] {
                    assert_eq!(
                        f(&format!("core.ts:chain{c}")).mutated_params,
                        ["a"],
                        "chain{c}"
                    );
                }
                for i in [0, n - 1] {
                    assert_eq!(
                        f(&format!("core.ts:wide{i}")).mutated_params,
                        ["a"],
                        "wide{i}"
                    );
                    assert_eq!(
                        f(&format!("core.ts:either{i}")).mutated_params,
                        ["a", "b"],
                        "either{i}"
                    );
                    assert_eq!(
                        f(&format!("core.ts:asserted{i}")).mutated_params,
                        ["a", "b"],
                        "asserted{i}"
                    );
                }
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// Chains of calls handing back their receiver (issue #107), `links` calls
/// in chains of `length`: one function per chain, in turn after a copy
/// (`a.slice().reverse()..[0].n = 1`) and on the parameter itself
/// (`a.reverse()..[0].n = 1`). Every `reverse` writes the chain before it,
/// a walk back through every earlier link to the copy or to `a`.
fn chain_length_shapes(src: &Path, links: usize, length: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut text = String::from("type Box = { n: number; xs: Box[] };\n");
    for c in 0..links / length {
        text.push_str(&format!(
            "export function chain{c}(a: Box[]): number {{\n  a{}{}[0].n = 1;\n  return 0;\n}}\n",
            if c % 2 == 0 { ".slice()" } else { "" },
            ".reverse()".repeat(length)
        ));
    }
    write(&src.join("core.ts"), &text);
}

/// The facts of `chain_length_shapes`, 60,000 links in chains of 20 and of
/// 600 (a chain of 1000 overflows the stack in TypeScript's own binder,
/// whatever this script does; 800 is still read), in time that
/// does not grow with the chain: the long chains within three times the
/// short ones plus a second, with every function changing what it was
/// handed (PR #109's first review, Momus's item 5: `n` in the test above
/// only adds functions, its chains stay 100 long). Each link walked back
/// through the whole chain before it and resolved the name at its start
/// anew: 13.9 s against 1.1 s before the walks on the value itself and the
/// kind of the root were remembered, 1.2 s against 0.7 s with both, about
/// 7.5 s against 0.9 s with either one alone.
#[test]
fn ts_facts_of_longer_written_chains_read_in_time() {
    let links = 60_000usize;
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for length in [20usize, 600] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            chain_length_shapes(&src, links, length);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "length={length}: {elapsed:.2}s");
                let functions = &facts.facts.functions;
                assert_eq!(functions.len(), links / length, "length={length}");
                for f in functions {
                    assert_eq!(f.mutated_params, ["a"], "length={length}: {}", f.id);
                }
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "chains of 20 {:.2}s, chains of 600 {:.2}s",
        took[0],
        took[1]
    );
}

/// Copy methods a project may replace (issue #107), n of each: classes
/// that are no arrays declaring `slice` and `map` (each one checker call)
/// and assigning `map` on their prototype (another), one `Array` subclass
/// replacing `filter`, functions changing a `filter` copy (now a change of
/// the parameter) and functions changing a `slice` copy (still a copy).
fn replaced_copy_shapes(src: &Path, n: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut text = String::from(
        "type Row = { n: number };\nexport class Base {\n  n = 0;\n}\nexport class Shared extends Array<Row> {\n  override filter(): this {\n    return this;\n  }\n}\n",
    );
    for i in 0..n {
        text.push_str(&format!(
            "export class C{i} extends Base {{\n  slice(): number {{\n    return {i};\n  }}\n  map(): number {{\n    return {i};\n  }}\n}}\n(C{i}.prototype as {{ map: unknown }}).map = () => {i};\nexport function f{i}(a: Row[], x: Row): number {{\n  a.filter((r) => r.n > {i}).push(x);\n  return 0;\n}}\nexport function g{i}(a: Row[], x: Row): number {{\n  a.slice().push(x);\n  return 0;\n}}\n"
        ));
    }
    write(&src.join("core.ts"), &text);
}

/// The facts of `replaced_copy_shapes`, n = 2000 and 4000, in linear time
/// (4000 within three times 2000 plus a second).
#[test]
fn ts_facts_of_2000_replaced_copies_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            replaced_copy_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let params = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                        .mutated_params
                        .clone()
                };
                for i in [0, n - 1] {
                    assert_eq!(params(&format!("core.ts:f{i}")), ["a"], "f{i}");
                    assert!(params(&format!("core.ts:g{i}")).is_empty(), "g{i}");
                }
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// The worst shapes of the module-binding lookups (issue #94): a chain of n
/// aliases of `console` used by n functions, a chain of n constants each
/// naming the next one declared after it (ending in `Math`), a chain of n
/// arrays from `[Date.now()]`, n counters a call made and n names
/// destructured from `Math` called by n functions, n objects with a method
/// and n arrays called through by n functions, and (issue #99) n object
/// literals whose arrow changes an array that n functions read and n
/// module bindings holding one namespace.
fn module_name_shapes(src: &Path, n: usize) {
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    let mut aliases = String::from("const a0 = console;\n");
    for i in 1..n {
        aliases.push_str(&format!("const a{i} = a{};\n", i - 1));
    }
    for i in 0..n {
        aliases.push_str(&format!(
            "export function f{i}(x: number): number {{\n  a{i}.log(x);\n  return x;\n}}\n"
        ));
    }
    write(&src.join("aliases.ts"), &aliases);
    let mut reversed = String::new();
    for i in 0..n - 1 {
        reversed.push_str(&format!("const r{i} = r{};\n", i + 1));
    }
    reversed.push_str(&format!(
        "const r{} = Math;\nexport function rolled(): number {{\n  return r0.random();\n}}\n",
        n - 1
    ));
    write(&src.join("reversed.ts"), &reversed);
    let mut states = String::from("const s0 = [Date.now()];\n");
    for i in 1..n {
        states.push_str(&format!("const s{i} = [s{}];\n", i - 1));
    }
    states.push_str(&format!(
        "export function stamp(): number {{\n  return s{}.length;\n}}\n",
        n - 1
    ));
    write(&src.join("states.ts"), &states);
    let mut called = String::from(
        "function make(): () => number {\n  let k = 0;\n  return () => {\n    k += 1;\n    return k;\n  };\n}\n",
    );
    for i in 0..n {
        called.push_str(&format!(
            "const c{i} = make();\nconst {{ random: q{i} }} = Math;\n"
        ));
    }
    for i in 0..n {
        called.push_str(&format!(
            "export function t{i}(): number {{\n  return c{i}() + q{i}();\n}}\n"
        ));
    }
    write(&src.join("called.ts"), &called);
    let mut methods = String::from(
        "interface Runner {\n  run(): number;\n}\nfunction runner(): Runner {\n  let k = 0;\n  return { run: () => ++k };\n}\n",
    );
    for i in 0..n {
        methods.push_str(&format!("const o{i} = runner();\nconst l{i} = [{i}];\n"));
    }
    for i in 0..n {
        methods.push_str(&format!(
            "export function u{i}(): number {{\n  return o{i}.run() + l{i}.map((x) => x).length;\n}}\n"
        ));
    }
    write(&src.join("methods.ts"), &methods);
    // n object literals each with an arrow changing its own array, n
    // readers, and a default-exported arrow (issue #99): module-level
    // function values the facts do not follow as functions.
    // n module bindings each holding a namespace.
    let mut closures = String::from("import * as m from \"./methods.ts\";\n");
    for i in 0..n {
        closures.push_str(&format!("const ns{i} = m;\n"));
    }
    for i in 0..n {
        closures.push_str(&format!(
            "const s{i}: number[] = [];\nconst h{i} = {{ a: (): void => {{ s{i}.push(1); }} }};\n"
        ));
    }
    closures.push_str("export default (x: number): void => {\n  s0.push(x);\n};\n");
    for i in 0..n {
        closures.push_str(&format!(
            "export function r{i}(): number {{\n  h{i}.a();\n  return s{i}.length;\n}}\n"
        ));
    }
    write(&src.join("closures.ts"), &closures);
}

/// The facts of `module_name_shapes`, n = 2000 and 4000, in linear time
/// (4000 within three times 2000 plus a second), with what each shape
/// must find. Asking the checker for the type of module bindings walked
/// the module's control flow per binding (2.5 times at twice the
/// bindings), and the reversed chain ran its recursion out of stack.
#[test]
fn ts_facts_of_2000_module_names_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            module_name_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                let last = n - 1;
                let alias = f(&format!("aliases.ts:f{last}"));
                assert!(
                    alias.builtins.contains(&"console.log".to_string()),
                    "{:?}",
                    alias.builtins
                );
                assert!(
                    f("reversed.ts:rolled")
                        .builtins
                        .contains(&"Math.random".to_string())
                );
                assert!(f("states.ts:stamp").builtins.contains(&"Date".to_string()));
                let t = f(&format!("called.ts:t{last}"));
                assert_eq!(t.writes_state, [format!("called.ts:c{last}")]);
                assert!(t.builtins.contains(&"Math.random".to_string()));
                assert_eq!(
                    f(&format!("methods.ts:u{last}")).writes_state,
                    [format!("methods.ts:o{last}")]
                );
                assert_eq!(
                    f(&format!("closures.ts:r{last}")).reads_changing_state,
                    [
                        format!("closures.ts:h{last}"),
                        format!("closures.ts:s{last}")
                    ]
                );
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// What `/proc` showed of one `node` process while it ran.
#[derive(Debug, Default)]
struct NodeSeen {
    /// Its command line.
    argv: Vec<String>,
    /// Its soft `RLIMIT_DATA` in bytes, 0 when it could not be read.
    data_limit: u64,
    /// The largest `VmData` read, in kB: what `RLIMIT_DATA` counts.
    data_kb: u64,
    /// The largest `VmHWM` read, in kB: the most that was resident.
    resident_kb: u64,
    /// The most threads read.
    threads: u64,
}

/// The `node` process whose command line has `marker`, with that command
/// line.
fn node_with(marker: &str) -> Option<(u32, Vec<String>)> {
    for entry in fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(raw) = fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        let argv: Vec<String> = raw
            .split(|byte| *byte == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect();
        let node = argv
            .first()
            .is_some_and(|program| program == "node" || program.ends_with("/node"));
        if node && argv.iter().any(|arg| arg.contains(marker)) {
            return Some((pid, argv));
        }
    }
    None
}

/// `VmData` and `VmHWM` in kB and `Threads` of a running process, from
/// `/proc/<pid>/status`; `None` once it ended.
fn status_of(pid: u32) -> Option<(u64, u64, u64)> {
    let text = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
    };
    Some((field("VmData:")?, field("VmHWM:")?, field("Threads:")?))
}

/// The soft `RLIMIT_DATA` of a running process in bytes, from
/// `/proc/<pid>/limits` (`Max data size  <soft>  <hard>  bytes`).
fn data_limit_of(pid: u32) -> Option<u64> {
    let text = fs::read_to_string(format!("/proc/{pid}/limits")).ok()?;
    let rest = text
        .lines()
        .find_map(|line| line.strip_prefix("Max data size"))?;
    rest.split_whitespace().next()?.parse().ok()
}

/// Runs `read` and, every two milliseconds meanwhile, reads from `/proc`
/// what the `node` it starts takes. `marker` is a text only that process
/// has on its command line (the name of the test's own folder).
fn watching_node<T>(marker: &str, read: impl FnOnce() -> T) -> (T, NodeSeen) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            let mut seen = NodeSeen::default();
            let mut pid = None;
            while !done.load(Ordering::Relaxed) {
                if pid.is_none()
                    && let Some((found, argv)) = node_with(marker)
                {
                    pid = Some(found);
                    seen.argv = argv;
                    seen.data_limit = data_limit_of(found).unwrap_or(0);
                }
                if let Some(running) = pid {
                    match status_of(running) {
                        Some((data, resident, threads)) => {
                            seen.data_kb = seen.data_kb.max(data);
                            seen.resident_kb = seen.resident_kb.max(resident);
                            seen.threads = seen.threads.max(threads);
                        }
                        None => pid = None,
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            seen
        });
        let out = read();
        done.store(true, Ordering::Relaxed);
        (out, watcher.join().unwrap())
    })
}

/// Writes a line `cargo test` shows for a passing test too. libtest keeps
/// what `println!` and `eprintln!` write and shows it for failures only,
/// and CI runs without `--nocapture`.
fn show_when_passing(line: &str) {
    use std::io::Write;
    let _ = std::io::stderr().write_all(format!("{line}\n").as_bytes());
}

/// Prints what `node` has before it reads a source: its version, V8's heap
/// limit and, from `/proc/self`, the memory `RLIMIT_DATA` counts
/// (`VmData`), how much is mapped writable and executable at once (the
/// region V8 keeps for compiled code), how much is resident (`VmRSS`) and
/// the threads.
const NODE_AT_START: &str = r#"import { readFileSync } from 'node:fs';
import { getHeapStatistics } from 'node:v8';

const status = readFileSync('/proc/self/status', 'utf8');
const field = (name) => Number(new RegExp(`^${name}:\\s*(\\d+)`, 'm').exec(status)[1]);
let rwx = 0;
for (const line of readFileSync('/proc/self/maps', 'utf8').split('\n')) {
  const range = /^([0-9a-f]+)-([0-9a-f]+) rwxp /.exec(line);
  if (range) rwx += parseInt(range[2], 16) - parseInt(range[1], 16);
}
console.log(JSON.stringify({
  node: process.version,
  heap_limit: getHeapStatistics().heap_size_limit,
  data_kb: field('VmData'),
  rwx_kb: rwx / 1024,
  resident_kb: field('VmRSS'),
  threads: field('Threads'),
}));
"#;

/// Keeps every array it makes, until V8 gives the heap up.
const NODE_FULL_HEAP: &str =
    "const kept = [];\nfor (;;) kept.push(new Array(1 << 16).fill(kept.length));\n";

/// Issue #364: `node` did not know the frontends' data limit (1 GiB,
/// `RLIMIT_DATA`), and a CI runner ended the facts of 4000 module names
/// with `std::bad_alloc` about once in fourteen runs. Two things were in
/// the way. This reads both from `/proc` where the tests run (Linux counts
/// the data limit otherwise than macOS shows memory), and the lines with
/// the numbers are shown for a passing run too.
///
/// - V8 sized its heap from the machine. `read_facts` now runs `node` with
///   a heap limit of half the frontends' limit
///   (`frontend::node_memory_flags`).
/// - Node 24 maps the region V8 keeps for compiled code when it starts,
///   writable and executable but unused, and the limit counts it: on
///   x86-64 `node` had 602 MiB of data before it read a source, 511 MiB of
///   it that region, and the facts of 4000 names took 1018 MiB at most
///   while 471 MiB were resident. A `node` frontend now has the region on
///   top of the limit (`frontend::node_limits`).
///
/// So what `node` can fill is inside the frontends' limit: the rest of
/// what it has at start, its heap limit and an eighth of the limit for
/// what a frontend allocates outside the heap (on macOS the most one took
/// in all under these options was 616 MB, about 100 MiB over its heap
/// limit). And a heap that fills ends by Node's own report with that
/// eighth still free, where the kernel used to refuse memory to whatever
/// asked next.
#[test]
fn ts_facts_run_node_inside_the_data_limit() {
    const MIB: u64 = 1024 * 1024;
    // What every frontend may fill, and what a `node` frontend runs under:
    // that with the region for compiled code on top.
    let budget = rustport::sandbox::Limits::FRONTEND.data;
    let limits = rustport::frontend::node_limits();
    let code = limits.data - budget;
    let flags = rustport::frontend::node_memory_flags(budget);
    let dir = tempfile::tempdir().unwrap();
    // `node` as a frontend starts it: with the options, under the limits.
    let node_run = |script: &Path| {
        let mut spec = Run::new("node")
            .args(&flags)
            .arg(script)
            .current_dir(dir.path())
            .spec(std::time::Duration::from_secs(120));
        spec.limits = Some(limits);
        spec
    };

    let script = dir.path().join("start.mjs");
    fs::write(&script, NODE_AT_START).unwrap();
    let out = rustport::exec::run(&node_run(&script)).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let start: Value = serde_json::from_slice(&out.stdout).unwrap();
    let number = |key: &str| {
        start[key]
            .as_u64()
            .unwrap_or_else(|| panic!("{key}: {start}"))
    };
    let (heap, start_kb, rwx) = (
        number("heap_limit"),
        number("data_kb"),
        number("rwx_kb") * 1024,
    );
    let version = start["node"].as_str().unwrap_or_else(|| panic!("{start}"));

    let src = dir.path().join("src");
    module_name_shapes(&src, 4000);
    let marker = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let (facts, seen) = watching_node(&marker, || rustport::partial::ts::read_facts(&src));
    let fill = dir.path().join("fill.mjs");
    fs::write(&fill, NODE_FULL_HEAP).unwrap();
    let (full, filled) = watching_node(&marker, || rustport::exec::run(&node_run(&fill)));

    // The numbers first: a run that fails below still shows them.
    show_when_passing(&format!(
        "ts facts of 4000 module names: node {version} maps {} MiB of data at start ({} MiB of it writable and executable, {} MiB resident, {} threads) and {} MiB at most while it reads ({} MiB resident, {} threads); data limit {} MiB ({} MiB of it for the region of compiled code), heap limit {} MiB",
        start_kb / 1024,
        rwx / MIB,
        number("resident_kb") / 1024,
        number("threads"),
        seen.data_kb / 1024,
        seen.resident_kb / 1024,
        seen.threads,
        seen.data_limit / MIB,
        code / MIB,
        heap / MIB,
    ));
    let ended = match &full {
        Ok(out) => format!(
            "{}: {}",
            rustport::exec::describe_status(&out.status),
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .find(|line| {
                    line.starts_with("FATAL ERROR: ")
                        || line.starts_with("# Fatal ")
                        || line.contains("std::bad_alloc")
                })
                .unwrap_or("no line about memory")
        ),
        Err(e) => format!("{e:?}"),
    };
    show_when_passing(&format!(
        "node with a full heap: {} MiB of data at most ({} MiB resident, {} threads) under a data limit of {} MiB; it ended with {ended}",
        filled.data_kb / 1024,
        filled.resident_kb / 1024,
        filled.threads,
        filled.data_limit / MIB,
    ));

    let facts = facts.unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        facts
            .facts
            .functions
            .iter()
            .any(|f| f.id == "aliases.ts:f3999")
    );
    assert_eq!(heap, budget / 2, "{start}");
    // `read_facts` started `node` with the options and under the limit, and
    // `/proc` showed both.
    assert_eq!(seen.argv.get(1..3), Some(&flags[..]), "{:?}", seen.argv);
    assert_eq!(seen.data_limit, limits.data, "{seen:?}");
    assert!(seen.threads > 0 && seen.data_kb > 0, "{seen:?}");

    // What is on top of the frontends' limit is the region `node` maps for
    // compiled code when it starts: the region is no larger and no smaller.
    let slack = 16 * MIB;
    assert!(
        rwx <= code + slack,
        "node {version} maps {} MiB writable and executable at start, more than the {} MiB on top of the data limit for it",
        rwx / MIB,
        code / MIB
    );
    assert!(
        code <= rwx + slack,
        "node {version} maps {} MiB writable and executable at start: the {} MiB on top of the data limit are more than that, and room it can fill",
        rwx / MIB,
        code / MIB
    );
    // What `node` can fill is inside the frontends' limit: what it has at
    // start without that region, its heap, and an eighth outside the heap.
    let outside = budget / 8;
    let rest = (start_kb * 1024).saturating_sub(rwx);
    assert!(
        rest + heap + outside <= budget,
        "node has {} MiB at start without the region of compiled code: with a heap of {} MiB and {} MiB outside it that is over the {} MiB a frontend has",
        rest / MIB,
        heap / MIB,
        outside / MIB,
        budget / MIB
    );
    assert!(
        start_kb * 1024 + heap + outside <= limits.data,
        "node maps {} MiB at start: with a heap of {} MiB and {} MiB outside it that is over the data limit of {} MiB",
        start_kb / 1024,
        heap / MIB,
        outside / MIB,
        limits.data / MIB
    );

    // A heap that fills ends by Node's report, having grown by half the
    // heap limit at least, and with that eighth still free under the data
    // limit: the kernel did not have to refuse.
    let full = full.unwrap_or_else(|e| panic!("{e:?}"));
    let said = String::from_utf8_lossy(&full.stderr);
    assert_eq!(
        rustport::exec::describe_status(&full.status),
        "signal 6",
        "{said}"
    );
    assert!(said.contains("JavaScript heap out of memory"), "{said}");
    assert!(
        filled.data_kb * 1024 >= start_kb * 1024 + heap / 2,
        "{filled:?}"
    );
    assert!(
        filled.data_kb * 1024 + outside <= limits.data,
        "node with a full heap took {} MiB of data: under {} MiB are left of the data limit of {} MiB",
        filled.data_kb / 1024,
        outside / MIB,
        limits.data / MIB
    );
}

/// n functions of the worst shapes for the facts, the boundary and the
/// linking lookups: a chain of n calls, n classes with a method of one
/// name, n interfaces each the parameter of its own function, one function
/// changing its parameter n times, and n arrow functions.
fn worst_shapes(src: &Path, n: usize) {
    let mut chain = String::from("export function f0(x: number): number {\n  return x;\n}\n");
    for i in 1..n {
        chain.push_str(&format!(
            "export function f{i}(x: number): number {{\n  return f{}(x) + 1;\n}}\n",
            i - 1
        ));
    }
    let mut same = String::new();
    for i in 0..n {
        same.push_str(&format!(
            "export class K{i} {{\n  run(): number {{\n    return {i};\n  }}\n}}\n"
        ));
        same.push_str(&format!(
            "export interface I{i} {{\n  v: number;\n  name: string;\n}}\n"
        ));
        same.push_str(&format!(
            "export function g{i}(p: I{i}): number {{\n  return p.v;\n}}\n"
        ));
        same.push_str(&format!(
            "export const h{i} = (xs: number[]): number => xs.length + {i};\n"
        ));
    }
    let mut pushes = String::from("export function fill(xs: number[]): number {\n");
    for i in 0..n {
        pushes.push_str(&format!("  xs.push({i});\n"));
    }
    pushes.push_str("  return xs.length;\n}\n");
    write(&src.join("package.json"), "{\"type\": \"module\"}\n");
    write(&src.join("chain.ts"), &chain);
    write(&src.join("same.ts"), &same);
    write(&src.join("pushes.ts"), &pushes);
}

/// The facts of the worst shapes, n = 2000 and 4000, read in linear time.
#[test]
fn ts_facts_of_2000_read_in_time() {
    let took = timed(3.0, 1.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let src = dir.path().join("src");
            worst_shapes(&src, n);
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let started = Instant::now();
                let facts =
                    rustport::partial::ts::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let f = |id: &str| {
                    facts
                        .facts
                        .functions
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap_or_else(|| panic!("{id}"))
                };
                assert_eq!(
                    f(&format!("chain.ts:f{}", n - 1)).calls,
                    [format!("chain.ts:f{}", n - 2)]
                );
                assert!(f(&format!("same.ts:K{}.run", n - 1)).method);
                assert_eq!(f("pushes.ts:fill").mutated_params, ["xs"]);
                assert!(facts.positions.contains_key(&format!("same.ts:h{}", n - 1)));
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// `suggest` on the worst shapes (facts, the boundary of n functions over
/// n interfaces, the spreading and the bundles), n = 2000 and 4000.
#[test]
fn ts_suggest_of_2000_functions_runs_in_time() {
    let took = timed(3.0, 2.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let project = dir.path().join("p");
            worst_shapes(&project.join("src"), n);
            let started = Instant::now();
            let report = suggest(&project, dir.path());
            let elapsed = started.elapsed().as_secs_f64();
            assert!(elapsed < 120.0, "n={n}: {elapsed:.2}s");
            let g = entry(&report, &format!("same.ts:g{}", n - 1));
            assert!(codes(g).is_empty(), "{g}");
            let top = entry(&report, &format!("chain.ts:f{}", n - 1));
            assert_eq!(top["bundle_size"], 500.min(n - 1), "{top}");
            assert!(codes(entry(&report, "pushes.ts:fill")).contains(&"mutates_args".to_string()));
            took.push(elapsed);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 2.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// `suggest`'s observe run on n functions that each get one array of n
/// arrays (issue #94's checks: what the arguments reach, what the result
/// holds, the values and properties counted per call): half return one of
/// the inner arrays, half a new one. n = 2000 and 4000, 4000 within three
/// times 2000 plus two seconds: the run's values budget ends the checks
/// (the case is partly checked), the first calls still tell the returned
/// arguments apart.
#[test]
fn ts_observe_of_2000_functions_runs_in_time() {
    let took = timed(3.0, 2.0, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let dir = tempfile::tempdir().unwrap();
            let sample = dir.path().join("many");
            write(
                &sample.join("sample.toml"),
                "name = \"many\"\nlang = \"ts\"\ndescription = \"many functions\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"many\"\n",
            );
            write(&sample.join("cases/plain/case.toml"), "args = []\n");
            write(&sample.join("src/package.json"), "{\"type\": \"module\"}\n");
            let mut core = String::new();
            for i in 0..n {
                core.push_str(&format!(
                "export function f{i}(xs: number[][]): number[] {{\n  return xs[{}];\n}}\n\nexport function g{i}(xs: number[][]): number[] {{\n  return [xs.length + {i}];\n}}\n\n",
                i % 7
            ));
            }
            write(&sample.join("src/core.ts"), &core);
            write(
                &sample.join("src/main.ts"),
                &format!(
                    "import * as core from \"./core.ts\";\n\nconst data: number[][] = [];\nfor (let i = 0; i < {n}; i++) data.push([i]);\nconst table = core as unknown as Record<string, (xs: number[][]) => number[]>;\nlet t = 0;\nfor (let i = 0; i < {n}; i++) {{\n  t += table[`f${{i}}`](data)[0] + table[`g${{i}}`](data)[0];\n}}\nconsole.log(t);\n"
                ),
            );
            let out = rustport().arg("record").arg(&sample).output().unwrap();
            assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
            let started = Instant::now();
            let report = suggest(&sample, dir.path());
            let elapsed = started.elapsed().as_secs_f64();
            assert!(elapsed < 120.0, "n={n}: {elapsed:.2}s");
            assert_eq!(report["partly_checked_cases"], serde_json::json!(["plain"]));
            let f0 = entry(&report, "core.ts:f0");
            assert!(codes(f0).contains(&"returns_argument".to_string()), "{f0}");
            let g0 = entry(&report, "core.ts:g0");
            assert!(codes(g0).is_empty(), "{g0}");
            // Past the budget nothing is known about the last ones (issue #99).
            let last = entry(&report, &format!("core.ts:g{}", n - 1));
            assert!(
                codes(last).contains(&"cost_unchecked".to_string()),
                "{last}"
            );
            took.push(elapsed);
        }
        took
    });
    assert!(
        took[1] < 3.0 * took[0] + 2.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// Linking n functions of one module (declarations and arrows), n = 2000
/// and 4000: every stub written, in linear time. Linking is fast (about
/// 0.6 s and 1.3 s), so the bound is tight, 2.5 times plus 0.5 s, and each
/// size keeps the faster of two runs: one scan of the module's functions
/// per chosen function costs 1 s and 3.9 s more and must not pass.
#[test]
fn linking_2000_ts_functions_runs_in_time() {
    let took = timed(2.5, 0.5, || {
        let mut took = Vec::new();
        for n in [2000usize, 4000] {
            let mut functions = Vec::new();
            for i in 0..n {
                functions.push((format!("same.ts:g{i}"), format!("g{i}")));
                functions.push((format!("same.ts:h{i}"), format!("h{i}")));
            }
            let exports: Vec<String> = (0..functions.len()).map(|i| format!("f{i}")).collect();
            let json = rustport::partial::ts::link_json(
                "link",
                functions.iter().zip(&exports).map(|((id, name), e)| {
                    (id.as_str(), "same.ts", name.as_str(), Some(e.as_str()))
                }),
            );
            let mut fastest = f64::MAX;
            for _ in 0..2 {
                let dir = tempfile::tempdir().unwrap();
                let src = dir.path().join("src");
                worst_shapes(&src, n);
                let started = Instant::now();
                rustport::partial::ts::link(&src, &json).unwrap_or_else(|e| panic!("{e:?}"));
                let elapsed = started.elapsed().as_secs_f64();
                assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
                let text = fs::read_to_string(src.join("same.ts")).unwrap();
                assert_eq!(text.matches("__rp_link.ext.f").count(), 2 * n);
                assert_eq!(text.matches("__rp_link.register(").count(), 2 * n);
                assert!(src.join("__rustport_link.cjs").is_file());
                fastest = fastest.min(elapsed);
            }
            took.push(fastest);
        }
        took
    });
    assert!(
        took[1] < 2.5 * took[0] + 0.5,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// Issue #385: how a case of a TypeScript original ends that fills its
/// memory. A case runs `node` without options under 2 GiB of data
/// (`Limits::CASE`), and the region V8 maps for compiled code is inside
/// them: the first line shown has what `node` starts with. The case here
/// has less, so that the test does not fill 2 GiB: rustport runs under a
/// lower hard limit, which it cannot raise for what it starts. Three times
/// the region leaves room for the heap V8 then picks, half the limit and
/// the young objects, as 2 GiB do.
///
/// It ends by signal 6 after a report that memory ran out. Which one it is
/// depends on the version: a `node` that reads `RLIMIT_DATA` (24.24.0)
/// fills its heap and Node reports that, one that does not has a heap as
/// large as the machine allows and the kernel refuses first. `record`
/// takes the end as it is, the signal for the exit code and what was
/// printed until then, and finds the same on the next run (the report has
/// addresses and times, so the case does not compare stderr).
#[test]
fn a_typescript_case_that_fills_its_memory_ends_with_signal_6() {
    use rustport::sandbox::Limits;
    const MIB: u64 = 1024 * 1024;
    let code = rustport::frontend::node_limits().data - Limits::FRONTEND.data;
    let limits = Limits {
        data: 3 * code,
        ..Limits::CASE
    };
    assert!(limits.data < Limits::CASE.data);
    let dir = tempfile::tempdir().unwrap();
    let minute = std::time::Duration::from_secs(60);

    let script = dir.path().join("start.mjs");
    write(&script, NODE_AT_START);
    let mut spec = Run::new("node").arg(&script).spec(minute);
    spec.limits = Some(Limits::CASE);
    let out = rustport::exec::run(&spec).unwrap_or_else(|e| panic!("{e:?}"));
    let start: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    let mib = |key: &str, unit: u64| start[key].as_u64().unwrap() / unit;

    let sample = dir.path().join("hoard");
    write(
        &sample.join("sample.toml"),
        "name = \"hoard\"\nlang = \"ts\"\ndescription = \"keeps every array it makes\"\n\n[original]\nrun = [\"node\", \"--disable-warning=ExperimentalWarning\", \"{src}/main.ts\"]\n\n[rust]\nbin = \"hoard\"\n",
    );
    write(
        &sample.join("cases/full/case.toml"),
        "stderr = \"ignore\"\ntimeout_secs = 60\n",
    );
    write(
        &sample.join("src/main.ts"),
        "const kept: number[][] = [];\nconsole.log(\"filling\");\nfor (;;) kept.push(new Array<number>(1 << 16).fill(kept.length));\n",
    );
    let run = |args: &[&str]| {
        let mut spec = rustport().args(args).arg(&sample).spec(2 * minute);
        spec.limits = Some(limits);
        rustport::exec::run(&spec).unwrap_or_else(|e| panic!("{e:?}"))
    };
    let marker = sample.join("src/main.ts");
    let (out, seen) = watching_node(marker.to_str().unwrap(), || run(&["record"]));
    let expected = |file: &str| {
        fs::read_to_string(sample.join("cases/full/expected").join(file))
            .unwrap_or_else(|e| panic!("{file}: {e}: {}", String::from_utf8_lossy(&out.stderr)))
    };
    let report = expected("stderr");
    let said = report
        .lines()
        .find(|line| line.starts_with("FATAL ERROR: ") || line.contains("std::bad_alloc"))
        .unwrap_or_else(|| panic!("no line about memory: {report}"));
    show_when_passing(&format!(
        "a typescript case: node {} has {} MiB of data at start under {} MiB ({} MiB of it writable and executable, {} MiB resident), heap limit {} MiB; one that fills its memory had {} MiB at most ({} MiB resident) under {} MiB and ended with {}: {said}",
        start["node"].as_str().unwrap(),
        mib("data_kb", 1024),
        Limits::CASE.data / MIB,
        mib("rwx_kb", 1024),
        mib("resident_kb", 1024),
        mib("heap_limit", MIB),
        seen.data_kb / 1024,
        seen.resident_kb / 1024,
        seen.data_limit / MIB,
        expected("exit_code").trim(),
    ));

    // The region is in what a case starts with, and the case had the limit
    // this test set, not the 2 GiB.
    assert!(mib("rwx_kb", 1024) + 16 >= code / MIB, "{start}");
    assert_eq!(seen.data_limit, limits.data, "{seen:?}");
    assert!(seen.data_kb * 1024 <= limits.data, "{seen:?}");
    assert!(
        said.contains("JavaScript heap out of memory") || said.contains("std::bad_alloc"),
        "{said}"
    );
    assert_eq!(expected("exit_code"), "signal 6\n");
    assert_eq!(expected("stdout"), "filling\n");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("결과: 1/1 케이스를 기록했습니다"), "{text}");
    let again = run(&["record", "--check"]);
    let text = String::from_utf8_lossy(&again.stdout);
    assert!(again.status.success(), "{text}");
    assert!(
        text.contains("결과: 1/1 케이스가 저장된 기대 결과와 같습니다"),
        "{text}"
    );
}
