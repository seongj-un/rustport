//! Stage 5A-py (docs/partial.md): `suggest`, `convert --partial` and
//! `compare --partial` on the dupfind sample and, for records and methods
//! (5A-py2), the depots sample, each with its hand-written reference core,
//! what they refuse, and the worst shapes of 2000 read in time. No model
//! call.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use common::*;
use serde_json::Value;

fn dupfind() -> PathBuf {
    repo().join("samples/python/dupfind")
}

fn depots() -> PathBuf {
    repo().join("samples/python/depots")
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
fn suggest(project: &Path, lang: bool, out_dir: &Path) -> Value {
    let mut run = rustport();
    run.arg("suggest").arg(project);
    if lang {
        run.args(["--lang", "python"]);
    }
    let out = run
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

/// The profile puts the computing core first; every function left out
/// says why, and the class and method reasons name the next PR.
#[test]
fn suggest_ranks_the_core_first_and_says_why_the_rest_stay() {
    let dir = tempfile::tempdir().unwrap();
    let before = tree(&dupfind());
    let report = suggest(&dupfind(), false, dir.path());
    assert_eq!(tree(&dupfind()), before, "suggest changed the sample");
    assert_eq!(report["boundary_cost_us"], 1.0);
    assert_eq!(report["profiled_cases"], 15);
    let top: Vec<&str> = report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .take(3)
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    for core in ["textcore.py:near_pairs", "textcore.py:edit_distance"] {
        assert!(top.contains(&core), "{core} not in the top 3: {top:?}");
    }
    let near = entry(&report, "textcore.py:near_pairs");
    assert_eq!(near["rank"], 1, "{near}");
    assert_eq!(near["bundle_size"], 2);
    assert_eq!(near["bundle_complete"], true);
    for (id, code) in [
        ("handlers.py:stamp", "nondeterministic"),
        ("textcore.py:cached_normalize", "state"),
        ("textcore.py:sort_names", "mutates_args"),
        ("textcore.py:fingerprint", "int_range"),
        ("main.py:main", "io"),
        ("handlers.py:dupes", "project_class"),
        ("minifw.py:Request.param", "method"),
        ("minifw.py:App.handle", "state"),
    ] {
        let e = entry(&report, id);
        assert!(codes(e).iter().any(|c| c == code), "{id}: {e}");
    }
    // A class that is no record says why (minifw's `Request` has its own
    // `__init__`).
    for id in ["handlers.py:dupes", "minifw.py:Request.param"] {
        let text = details(entry(&report, id));
        assert!(
            text.contains("레코드") && text.contains("__init__"),
            "{id}: {text}"
        );
    }
    // A method changing its own object does not change an argument.
    assert!(
        !codes(entry(&report, "minifw.py:App.__init__"))
            .iter()
            .any(|c| c == "mutates_args")
    );
    // main.py runs only under `if __name__ == "__main__":`.
    for list in ["candidates", "excluded"] {
        for e in report[list].as_array().unwrap() {
            assert!(!codes(e).iter().any(|c| c == "entry_script"), "{e}");
        }
    }
}

/// The record sample (stage 5A-py2): its computing core is methods of a
/// dataclass of NamedTuples, and suggest ranks them first. A method
/// changing its own object is left out (statically, and from the cases'
/// run for one doing it through another name), as are the methods of a
/// class that is no record; every kind of method of a record is a
/// candidate.
#[test]
fn suggest_ranks_the_record_core_first() {
    let dir = tempfile::tempdir().unwrap();
    let before = tree(&depots());
    let report = suggest(&depots(), false, dir.path());
    assert_eq!(tree(&depots()), before, "suggest changed the sample");
    assert_eq!(report["profiled_cases"], 12);
    let top: Vec<&str> = report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .take(3)
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    for core in ["depots.py:Plan.refine", "depots.py:Plan.assign"] {
        assert!(top.contains(&core), "{core} not in the top 3: {top:?}");
    }
    let refine = entry(&report, "depots.py:Plan.refine");
    assert_eq!(
        refine["signature"],
        "pub fn refine(&self, rounds: i64) -> Result<Plan, Exception>"
    );
    assert!(
        refine["bundle"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("depots.py:Point.dist2")),
        "{refine}"
    );
    for id in [
        "depots.py:Point.dist2",
        "depots.py:Point.manhattan",
        "depots.py:Point.parse",
        "depots.py:Point.origin",
        "depots.py:Plan.cost",
    ] {
        let e = entry(&report, id);
        assert!(e["reasons"].as_array().unwrap().is_empty(), "{id}: {e}");
    }
    for (id, code) in [
        ("depots.py:Plan.add_stop", "mutates_self"),
        ("depots.py:Plan.heaviest_first", "mutates_self"),
        ("depots.py:Ledger.summary", "method"),
        ("main.py:main", "io"),
    ] {
        let e = entry(&report, id);
        assert!(codes(e).iter().any(|c| c == code), "{id}: {e}");
    }
    // `stops = self.stops; stops.sort()`: the cases' run saw the object
    // change.
    let text = details(entry(&report, "depots.py:Plan.heaviest_first"));
    assert!(
        text.contains("케이스를 실행해 보니 호출 전후로 자기 객체(self)가 달라졌습니다"),
        "{text}"
    );
    let text = details(entry(&report, "depots.py:Ledger.summary"));
    assert!(
        text.contains("depots.py:Ledger") && text.contains("__init__"),
        "{text}"
    );
}

/// The record sample's reference core: `convert --partial` writes a record
/// for each dataclass and NamedTuple, a wrapper for each kind of method
/// (`self` or `cls` first), the core keeps the record structs with only
/// the chosen methods; with the hand-written core every case passes, the
/// calls whose records do not fit (int fields, a subclass) go back as
/// `type`, and the function comparison finds no difference.
#[test]
fn the_reference_record_conversion_passes_every_case() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let before = tree(&depots());
    let out = rustport()
        .arg("convert")
        .arg(depots())
        .arg("--partial")
        .arg(depots().join("reference-partial/rustport-partial.toml"))
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&out_dir)
        .arg("--target-dir")
        .arg(shared_target("partial"))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    let plan: Value =
        serde_json::from_slice(&fs::read(out_dir.join("rustport-partial.json")).unwrap()).unwrap();
    assert_eq!(plan["schema_version"], 3);
    let records: Vec<(&str, &str)> = plan["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["id"].as_str().unwrap(), r["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(
        records,
        [
            ("depots.py:Assignment", "named_tuple"),
            ("depots.py:Plan", "dataclass"),
            ("depots.py:Point", "dataclass"),
            ("depots.py:Stop", "named_tuple"),
        ]
    );
    let kinds: BTreeMap<&str, &str> = plan["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["id"].as_str().unwrap(), f["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(kinds["depots.py:Point.manhattan"], "property");
    assert_eq!(kinds["depots.py:Point.parse"], "static");
    assert_eq!(kinds["depots.py:Point.origin"], "class");
    assert_eq!(kinds["depots.py:Plan.refine"], "method");
    let core = fs::read_to_string(out_dir.join("core/src/depots.rs")).unwrap();
    assert!(
        !core.contains("fn heaviest_first") && !core.contains("fn add_stop"),
        "{core}"
    );
    let linked = fs::read_to_string(out_dir.join("python/depots.py")).unwrap();
    assert!(
        linked.contains("_rustport_register('depots.py:Plan', Plan, ('depots', 'stops'))"),
        "{linked}"
    );
    fs::copy(
        depots().join("reference-partial/core/src/depots.rs"),
        out_dir.join("core/src/depots.rs"),
    )
    .unwrap();
    let out = compare_partial_on(&depots(), &out_dir);
    let report = run_json(&out, "compare --partial depots");
    let cases = report["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 12);
    assert_eq!(report["passed"], 12, "{report}");
    let case = |name: &str| cases.iter().find(|c| c["name"] == name).unwrap();
    // Int fields and a subclass are no Point to the core.
    for name in ["int-depots", "hub-depot"] {
        let fallbacks = case(name)["fallbacks"].as_object().unwrap();
        assert!(!fallbacks.is_empty(), "{name}");
        for (id, why) in fallbacks {
            assert_eq!(
                why.as_object().unwrap().keys().collect::<Vec<_>>(),
                ["type"],
                "{name} {id}"
            );
        }
    }
    assert_eq!(
        case("negative-rounds")["fallbacks"],
        serde_json::json!({"depots.py:Plan.refine": {"exception": 1}})
    );
    assert_eq!(case("basic")["fallbacks"], serde_json::json!({}));
    assert_eq!(report["core_failed"], serde_json::json!({}), "{report}");
    let functions = report["functions"].as_object().unwrap();
    assert_eq!(functions.len(), 7);
    for (id, f) in functions {
        assert_eq!(f["different"], 0, "{id}: {f}");
        assert_eq!(f["core_failed"], 0, "{id}: {f}");
        assert_eq!(f["original_differs"], 0, "{id}: {f}");
        assert_eq!(f["args_changed"], 0, "{id}: {f}");
        assert!(f["same"].as_u64().unwrap() > 0, "{id}: {f}");
    }
    assert!(cases.iter().all(|c| c["judged"] == true), "{report}");
    assert_eq!(report["unchecked_functions"], serde_json::json!([]));

    // Argus's review of PR #90 (issue #92): `Stop.name` changed to
    // `Vec<String>` in the core sent every call taking a Stop back as
    // `type`, and compare passed without running Rust once. The core's
    // record structs are now checked against the plan before the build.
    let core_path = out_dir.join("core/src/depots.rs");
    let kept = fs::read_to_string(&core_path).unwrap();
    let changed = kept
        .replace(
            "pub struct Stop {\n    pub name: String,",
            "pub struct Stop {\n    pub name: Vec<String>,",
        )
        .replace(
            "        Stop { name, at, weight }",
            "        Stop { name: vec![name], at, weight }",
        );
    assert_ne!(changed, kept);
    fs::write(&core_path, changed).unwrap();
    let out = compare_partial_on(&depots(), &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_text(&out));
    assert!(
        stderr_text(&out).contains(
            "depots.py:Stop 필드 name: 계획의 타입은 String인데 core 구조체는 Vec<String>입니다"
        ),
        "{}",
        stderr_text(&out)
    );
    fs::write(&core_path, kept).unwrap();
    assert_eq!(tree(&depots()), before, "a run changed the sample");
}

/// suggest checks the arguments at run time (Hermes-Jun's review round 2
/// of PR #84): a function changing its argument through another name, which
/// the static facts do not see, and its caller, whose argument changes
/// too, are left out with `mutates_args` from the cases' run; the rest of
/// dupfind stays as it was.
#[test]
fn suggest_checks_at_run_time_whether_a_call_changed_its_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    for (rel, bytes) in tree(&dupfind()) {
        let path = project.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let core = project.join("src/textcore.py");
    let mut text = fs::read_to_string(&core).unwrap();
    text.push_str("\n\ndef tally(names: list[str]) -> int:\n    \"\"\"Counts the names, through another name for the list.\"\"\"\n    seen = names\n    seen.append(\"\")\n    return len(seen) - 1\n\n\ndef count_all(names: list[str]) -> int:\n    return tally(names)\n");
    fs::write(&core, text).unwrap();
    let handlers = project.join("src/handlers.py");
    let text = fs::read_to_string(&handlers)
        .unwrap()
        .replace(
            "from textcore import fingerprint, group_pairs, near_pairs",
            "from textcore import count_all, fingerprint, group_pairs, near_pairs",
        )
        .replace(
            "    max_distance = int(request.param(\"max\", \"2\"))\n",
            "    count_all(list(names))\n    max_distance = int(request.param(\"max\", \"2\"))\n",
        );
    assert!(text.contains("count_all(list(names))"));
    fs::write(&handlers, text).unwrap();
    let report = suggest(&project, false, dir.path());
    for id in ["textcore.py:tally", "textcore.py:count_all"] {
        let found = entry(&report, id);
        assert!(
            details(found).contains("케이스를 실행해 보니") && details(found).contains("names"),
            "{id}: {found}"
        );
    }
    let near = entry(&report, "textcore.py:near_pairs");
    assert_eq!(near["rank"], 1, "{near}");
}

/// suggest leaves out a function no call of whose cases would cross the
/// boundary (Momus's third review of PR #84: `float` parameters given
/// `int`s, as JSON's `50` reads, went back to the original on every call,
/// and compare failed a core with nothing to fix). One call that crosses
/// keeps it; the rest of dupfind stays as it was.
#[test]
fn suggest_leaves_out_functions_no_call_could_cross_into() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    for (rel, bytes) in tree(&dupfind()) {
        let path = project.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let core = project.join("src/textcore.py");
    let mut text = fs::read_to_string(&core).unwrap();
    text.push_str("\n\ndef area(w: float, h: float) -> float:\n    return w * h\n\n\ndef mean(xs: list[float]) -> float:\n    return sum(xs) / len(xs) if xs else 0.0\n\n\ndef twice(x: float) -> float:\n    return x * 2\n\n\ndef late(x: float) -> float:\n    return x / 2\n\n\ndef heavy(xs: list[float]) -> float:\n    return sum(xs) / len(xs) if xs else 0.0\n");
    fs::write(&core, text).unwrap();
    let handlers = project.join("src/handlers.py");
    let text = fs::read_to_string(&handlers)
        .unwrap()
        .replace(
            "from textcore import fingerprint, group_pairs, near_pairs",
            "from textcore import area, fingerprint, group_pairs, heavy, late, mean, near_pairs, twice",
        )
        .replace(
            "    max_distance = int(request.param(\"max\", \"2\"))\n",
            "    area(3, 4)\n    mean([1, 2, 3, 6])\n    twice(2)\n    twice(2.5)\n    for i in range(64):\n        late(i)\n    late(0.5)\n    heavy([1, 2])\n    heavy([1] * 200000)\n    max_distance = int(request.param(\"max\", \"2\"))\n",
        );
    assert!(text.contains("twice(2.5)"));
    fs::write(&handlers, text).unwrap();
    let report = suggest(&project, false, dir.path());
    let area = entry(&report, "textcore.py:area");
    assert_eq!(codes(area), ["arg_types"], "{area}");
    assert!(
        details(area).contains("매개변수 w (core f64, 케이스의 값 int)"),
        "{area}"
    );
    let mean = entry(&report, "textcore.py:mean");
    assert_eq!(codes(mean), ["arg_types"], "{mean}");
    assert!(details(mean).contains("list[int]"), "{mean}");
    let twice = entry(&report, "textcore.py:twice");
    assert!(twice["reasons"].as_array().unwrap().is_empty(), "{twice}");
    // `int`s on its first 64 calls, a `float` after them (issue #87): the
    // types are written on every call, so the crossing call keeps it.
    let late = entry(&report, "textcore.py:late");
    assert!(late["reasons"].as_array().unwrap().is_empty(), "{late}");
    // `heavy` is `mean` again, given only lists of ints (so its core takes
    // `&[f64]`, which they do not cross; a float list there would widen it
    // to `py::Num`). The second list, of 200000 ints, is too large to
    // write: suggest does not know every call's types and does not leave
    // `heavy` out, as it does `mean`.
    let heavy = entry(&report, "textcore.py:heavy");
    assert_eq!(
        heavy["signature"], "pub fn heavy(xs: &[f64]) -> f64",
        "{heavy}"
    );
    assert!(heavy["reasons"].as_array().unwrap().is_empty(), "{heavy}");
    let near = entry(&report, "textcore.py:near_pairs");
    assert_eq!(near["rank"], 1, "{near}");
}

/// Methods reached past the function's own classes (Momus's review of PR
/// #90, issue #92): through a field's field (`self.mid.leaf.touch()`), a
/// local record (`Leaf(n).touch()`) and an unannotated argument
/// (`x.touch()`); `Leaf.touch` changes module state and `Leaf.shout`
/// prints, so none of their callers is a candidate. Three judges: the
/// static facts follow the field annotations to the field's field's class
/// and call its method (issue #96; `Top.never`, which no case runs, shows
/// that judge alone), call a method name used on an object nothing
/// settles unresolved when a class outside the function's classes also
/// defines it (`Top.never_local`, also never run), and a call of a
/// parameter is not known (`apply(f, x)`, which the run saw call
/// `Leaf.touch`).
#[test]
fn suggest_follows_methods_through_fields_locals_and_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    for (rel, bytes) in tree(&dupfind()) {
        let path = project.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let core = project.join("src/textcore.py");
    let mut text = fs::read_to_string(&core).unwrap();
    text.push_str(concat!(
        "\n\nfrom dataclasses import dataclass\n\nLOG = []\n\n\n",
        "@dataclass\nclass Leaf:\n    n: int\n\n",
        "    def touch(self) -> int:\n        LOG.append(self.n)\n        return self.n\n\n",
        "    def shout(self) -> int:\n        print(\"leaf\", self.n)\n        return self.n\n\n\n",
        "@dataclass\nclass Mid:\n    leaf: Leaf\n\n\n",
        "@dataclass\nclass Top:\n    mid: Mid\n    n: int\n\n",
        "    def loud(self) -> int:\n        return self.mid.leaf.shout()\n\n",
        "    def logged(self) -> int:\n        return self.mid.leaf.touch()\n\n",
        "    def via_local(self) -> int:\n        return Leaf(self.n).touch()\n\n",
        "    def never(self) -> int:\n        return self.mid.leaf.touch() + 1\n\n",
        "    def never_local(self) -> int:\n        return Leaf(self.n).touch() + 1\n\n\n",
        "def sum_touch(leaves) -> int:\n    t = 0\n    for x in leaves:\n        t += x.touch()\n    return t\n\n\n",
        "def apply(f, x) -> int:\n    return f(x)\n\n\n",
        "def scale(n: int) -> int:\n    return n * 3\n",
    ));
    fs::write(&core, text).unwrap();
    let handlers = project.join("src/handlers.py");
    let text = fs::read_to_string(&handlers)
        .unwrap()
        .replace(
            "from textcore import fingerprint, group_pairs, near_pairs",
            "from textcore import Leaf, Mid, Top, apply, fingerprint, group_pairs, near_pairs, scale, sum_touch",
        )
        .replace(
            "    max_distance = int(request.param(\"max\", \"2\"))\n",
            "    top = Top(Mid(Leaf(1)), 2)\n    top.loud()\n    top.logged()\n    top.via_local()\n    sum_touch([Leaf(3)])\n    apply(Leaf.touch, Leaf(4))\n    apply(scale, 5)\n    max_distance = int(request.param(\"max\", \"2\"))\n",
        );
    assert!(text.contains("apply(Leaf.touch, Leaf(4))"));
    fs::write(&handlers, text).unwrap();
    let report = suggest(&project, false, dir.path());
    assert!(
        !codes(entry(&report, "textcore.py:Leaf.touch")).is_empty(),
        "{report}"
    );
    // The field's field's class, from the annotations: its method is a
    // call, whose reason spreads.
    for (id, callee) in [
        ("textcore.py:Top.loud", "textcore.py:Leaf.shout"),
        ("textcore.py:Top.logged", "textcore.py:Leaf.touch"),
        ("textcore.py:Top.never", "textcore.py:Leaf.touch"),
    ] {
        let found = entry(&report, id);
        assert!(
            codes(found).contains(&"bundle".to_string()),
            "{id}: {found}"
        );
        assert!(details(found).contains(callee), "{id}: {found}");
    }
    for id in [
        "textcore.py:Top.via_local",
        "textcore.py:sum_touch",
        "textcore.py:Top.never_local",
    ] {
        let found = entry(&report, id);
        assert!(
            codes(found).contains(&"method_calls".to_string()),
            "{id}: {found}"
        );
    }
    // `apply` uses no attribute and calls only its parameter: what it
    // calls is not known statically (`dynamic`, Argus's third review of
    // PR #97), whatever the run saw it call (`Leaf.touch`, whose reason
    // was the only one against it before).
    let apply = entry(&report, "textcore.py:apply");
    assert!(codes(apply).contains(&"dynamic".to_string()), "{apply}");
    assert!(
        !codes(apply).contains(&"method_calls".to_string()),
        "{apply}"
    );
    assert!(details(apply).contains("f(..)"), "{apply}");
    // A function with nothing against it stays a candidate.
    let scale = entry(&report, "textcore.py:scale");
    assert!(codes(scale).is_empty(), "{scale}");
    let near = entry(&report, "textcore.py:near_pairs");
    assert_eq!(near["rank"], 1, "{near}");
}

/// Method names a builtin value has too, beside classes that define them
/// (Momus's review of PR #95, issue #96): `", ".join(parts)`, a local
/// dict's `.get`, `w.strip()` over `words: list[str]`, `c.items()` of a
/// local dict, `x.upper()` on an unannotated parameter's items. A class
/// that is no record (`Router`) defines `get`, `join`, `items`, `strip`
/// and `upper`, and a record (`Word`) defines `strip`, `get` and `join`
/// that print. The functions stay candidates: a builtin value's
/// attributes are no project methods (so `Word`'s own methods using them
/// do not call its printing ones), and a name a builtin value has, used
/// on an object nothing settles, is left to the cases' calls. `summary`,
/// which calls two of them, stays too. A name no builtin value has, used
/// on an unannotated parameter (`poke`), is still unresolved.
#[test]
fn suggest_keeps_functions_using_builtin_method_names() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    for (rel, bytes) in tree(&dupfind()) {
        let path = project.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let core = project.join("src/textcore.py");
    let mut text = fs::read_to_string(&core).unwrap();
    text.push_str(concat!(
        "\n\nfrom dataclasses import dataclass\n\n\n",
        "class Router:\n",
        "    def get(self, key):\n        print(\"get\", key)\n        return key\n\n",
        "    def join(self, other):\n        print(\"join\", other)\n        return other\n\n",
        "    def items(self):\n        print(\"items\")\n        return []\n\n",
        "    def strip(self):\n        print(\"strip\")\n        return self\n\n",
        "    def upper(self):\n        print(\"upper\")\n        return self\n\n",
        "    def touch(self):\n        print(\"touch\")\n        return 1\n\n\n",
        "@dataclass\nclass Word:\n    n: int\n\n",
        "    def strip(self) -> int:\n        print(\"strip\", self.n)\n        return self.n\n\n",
        "    def get(self) -> int:\n        print(\"get\", self.n)\n        return self.n\n\n",
        "    def join(self) -> int:\n        print(\"join\", self.n)\n        return self.n\n\n",
        "    def label(self, parts: list[str]) -> str:\n        return \", \".join(parts)\n\n",
        "    def trimmed(self, others: list[str]) -> list[str]:\n        return [w.strip() for w in others]\n\n",
        "    def total_len(self, others: list[str]) -> int:\n        n = 0\n        for w in others:\n            n += len(w.strip())\n        return n\n\n",
        "    def counted(self, items: list[str]) -> dict[str, int]:\n        seen = {}\n        for w in items:\n            seen[w] = seen.get(w, 0) + 1\n        return seen\n\n",
        "    def first(self, text: str) -> str:\n        return text.strip()\n\n",
        "    def numbered(self, others: list[str]) -> list[str]:\n        return [f\"{i}:{w.strip()}\" for i, w in enumerate(others)]\n\n\n",
        "def tally(words: list[str]) -> dict[str, int]:\n    counts = {}\n    for w in words:\n        counts[w] = counts.get(w, 0) + 1\n    return counts\n\n\n",
        "def label(parts: list[str]) -> str:\n    return \", \".join(parts)\n\n\n",
        "def top_pairs(words: list[str]) -> list[tuple[str, int]]:\n    c = {}\n    for w in words:\n        c[w] = c.get(w, 0) + 1\n    return sorted(c.items())\n\n\n",
        "def cleaned(words: list[str]) -> list[str]:\n    return [w.strip() for w in words]\n\n\n",
        "def summary(words: list[str]) -> str:\n    return label(sorted(tally(words)))\n\n\n",
        "def shout_all(lines) -> list[str]:\n    return [x.upper() for x in lines]\n\n\n",
        "def poke(x) -> int:\n    return x.touch()\n",
    ));
    fs::write(&core, text).unwrap();
    let handlers = project.join("src/handlers.py");
    let text = fs::read_to_string(&handlers)
        .unwrap()
        .replace(
            "from textcore import fingerprint, group_pairs, near_pairs",
            "from textcore import Word, cleaned, fingerprint, group_pairs, label, near_pairs, shout_all, summary, tally, top_pairs",
        )
        .replace(
            "    max_distance = int(request.param(\"max\", \"2\"))\n",
            concat!(
                "    w = Word(1)\n    w.label([\"a\", \"b\"])\n    w.trimmed([\" a \"])\n    w.total_len([\" a \"])\n",
                "    w.counted([\"a\", \"a\"])\n    w.first(\" x \")\n    w.numbered([\"a\"])\n",
                "    tally([\"a\", \"b\", \"a\"])\n    label([\"a\"])\n    top_pairs([\"a\", \"b\"])\n",
                "    cleaned([\" a \"])\n    summary([\"b\", \"a\"])\n    shout_all([\"a\"])\n",
                "    max_distance = int(request.param(\"max\", \"2\"))\n",
            ),
        );
    assert!(text.contains("shout_all([\"a\"])"));
    fs::write(&handlers, text).unwrap();
    let report = suggest(&project, false, dir.path());
    for id in [
        "textcore.py:Word.label",
        "textcore.py:Word.trimmed",
        "textcore.py:Word.total_len",
        "textcore.py:Word.counted",
        "textcore.py:Word.first",
        "textcore.py:Word.numbered",
        "textcore.py:tally",
        "textcore.py:label",
        "textcore.py:top_pairs",
        "textcore.py:cleaned",
        "textcore.py:summary",
        "textcore.py:shout_all",
    ] {
        let found = entry(&report, id);
        assert!(codes(found).is_empty(), "{id}: {found}");
    }
    assert!(!codes(entry(&report, "textcore.py:Word.strip")).is_empty());
    let poke = entry(&report, "textcore.py:poke");
    assert!(codes(poke).contains(&"method_calls".to_string()), "{poke}");
    let near = entry(&report, "textcore.py:near_pairs");
    assert_eq!(near["rank"], 1, "{near}");
}

/// A Python sample at `dir/name` with the `(file, text)` sources (run
/// through `main.py`) and one case per `(name, args)`.
fn py_sample(dir: &Path, name: &str, files: &[(&str, &str)], cases: &[(&str, &str)]) -> PathBuf {
    let sample = dir.join(name);
    write(
        &sample.join("sample.toml"),
        &format!(
            "name = \"{name}\"\nlang = \"python\"\ndescription = \"test\"\n\n[original]\nrun = [\"python3\", \"-B\", \"{{src}}/main.py\"]\n\n[rust]\nbin = \"{name}\"\n"
        ),
    );
    for (file, text) in files {
        write(&sample.join("src").join(file), text);
    }
    for (case, args) in cases {
        write(
            &sample.join(format!("cases/{case}/case.toml")),
            &format!("args = {args}\n"),
        );
    }
    sample
}

/// A method name a builtin value has, used on an object no static fact
/// settles, is judged at each call by what the cases called there (PR #97
/// review): a call the cases never reached is left out when a project
/// method of that name has an effect (`price`: `STORE.get` in a branch
/// the case does not take; `rare_lookup`: `d.get` likewise), one reached
/// stays when it called the builtin (`lookup` with a dict, `Store.get`
/// printing beside it) and goes with the method's reasons when it called
/// that (`priced`). An effect through a function the method calls counts
/// (`listing`). `start`, `release` and `close` are no builtin container's
/// names: unresolved as before (`boot`, `unlock`, `shut`). A name no
/// method with an effect has stays (`quiet`), and so does a name on a
/// comprehension's builtin loop value (`grid`).
#[test]
fn suggest_judges_builtin_method_names_at_each_call_site() {
    let dir = tempfile::tempdir().unwrap();
    let store = concat!(
        "class Store:\n",
        "    def get(self, k):\n        print(\"get\", k)\n        return k\n\n",
        "    def start(self):\n        print(\"start\")\n        return 1\n\n",
        "    def release(self):\n        print(\"release\")\n        return 2\n\n",
        "    def close(self):\n        print(\"close\")\n        return 3\n\n",
        "    def count(self, x):\n        return 0\n\n",
        "    def items(self):\n        return log()\n\n\n",
        "def log():\n    print(\"log\")\n    return []\n\n\n",
        "STORE = Store()\n\n\n",
        "def store():\n    return STORE\n",
    );
    let main = concat!(
        "import sys\n\nfrom calc import boot, grid, listing, lookup, price, priced, quiet, rare_lookup, shut, unlock\n\n",
        "if __name__ == \"__main__\":\n    n = int(sys.argv[1])\n",
        "    print(price(n), boot(n), unlock(n), shut(n), priced(n), lookup(\"a\"), rare_lookup(\"a\", False), quiet(n))\n",
        "    print(listing(n), grid([{\"a\": 1}], [\"a\"], False))\n",
    );
    let sample = py_sample(
        dir.path(),
        "blind",
        &[
            ("store.py", store),
            ("main.py", main),
            (
                "calc.py",
                concat!(
                    "from store import STORE, store\n\n\n",
                    "def price(n: int) -> int:\n    if n > 100:\n        return STORE.get(n)\n    return n\n\n\n",
                    "def boot(n: int) -> int:\n    if n < 0:\n        return store().start()\n    return n\n\n\n",
                    "def unlock(n: int) -> int:\n    s = store()\n    if n > 100:\n        return s.release()\n    return n\n\n\n",
                    "def shut(n: int) -> int:\n    s = store()\n    if n > 100:\n        return s.close()\n    return n\n\n\n",
                    "def priced(n: int) -> int:\n    return STORE.get(n)\n\n\n",
                    "def table():\n    return {\"a\": 1}\n\n\n",
                    "def items():\n    return [1]\n\n\n",
                    "def lookup(k: str) -> int:\n    d = table()\n    return d.get(k, 0)\n\n\n",
                    "def rare_lookup(k: str, rare: bool) -> int:\n    d = table()\n    if rare:\n        return d.get(k, 0)\n    return 0\n\n\n",
                    "def quiet(n: int) -> int:\n    xs = items()\n    if n > 100:\n        return xs.count(1)\n    return 0\n\n\n",
                    "def listing(n: int) -> int:\n    if n > 100:\n        return len(store().items())\n    return n\n\n\n",
                    "def grid(rows: list[dict[str, int]], keys: list[str], rare: bool) -> list[list[int]]:\n",
                    "    if rare:\n        return [[r.get(k, 0) for k in keys] for r in rows]\n    return []\n",
                ),
            ),
        ],
        &[("plain", "[\"3\"]")],
    );
    let report = suggest(&sample, false, dir.path());
    // `listing`: `Store.items` has its effect through `log`.
    for (id, name) in [
        ("price", "get"),
        ("rare_lookup", "get"),
        ("listing", "items"),
    ] {
        let e = entry(&report, &format!("calc.py:{id}"));
        assert_eq!(codes(e), ["method_calls"], "{id}: {e}");
        assert!(
            details(e).contains("케이스가 지나지 않은 호출")
                && details(e).contains(&format!(".{name}()")),
            "{id}: {e}"
        );
    }
    // Counted statically, not as a call the cases did not reach.
    for id in ["boot", "unlock", "shut"] {
        let e = entry(&report, &format!("calc.py:{id}"));
        assert!(codes(e).contains(&"method_calls".to_string()), "{id}: {e}");
        assert!(
            !details(e).contains("케이스가 지나지 않은 호출"),
            "{id}: {e}"
        );
    }
    let priced = entry(&report, "calc.py:priced");
    assert!(codes(priced).contains(&"bundle".to_string()), "{priced}");
    // `grid`: `r` is bound by the outer comprehension over a hinted
    // `list[dict[str, int]]`, also inside the inner one.
    for id in ["lookup", "quiet", "grid"] {
        let e = entry(&report, &format!("calc.py:{id}"));
        assert!(codes(e).is_empty(), "{id}: {e}");
    }
}

/// `suggest` judging call sites on worst shapes of 2000 and 4000 (4000
/// must take less than four times 2000 plus a second): n functions each
/// with a `.get` call on a module object in a branch the case does not
/// take (left out: `Store.get` prints) and one on a dict argument it
/// takes, and n more with only the taken one (kept). The recording run
/// writes every call site once, the facts list each function's uses and
/// suggest looks each up.
#[test]
fn suggest_judges_call_sites_of_2000_in_time() {
    let mut took = Vec::new();
    for n in [2000usize, 4000] {
        let dir = tempfile::tempdir().unwrap();
        let store = "class Store:\n    def get(self, k):\n        print(k)\n        return k\n\n\nSTORE = Store()\n";
        let mut calc = String::from("from store import STORE\n\n\n");
        for i in 0..n {
            calc.push_str(&format!(
                "def f{i}(n: int, d) -> int:\n    if n < 0:\n        return STORE.get(n)\n    return d.get(n, {i})\n\n\n"
            ));
            calc.push_str(&format!(
                "def g{i}(n: int, d) -> int:\n    return d.get(n, {i})\n\n\n"
            ));
        }
        calc.push_str(&format!(
            "ALL = [{}]\n",
            (0..n)
                .flat_map(|i| [format!("f{i}"), format!("g{i}")])
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let main = "from calc import ALL\n\nif __name__ == \"__main__\":\n    t = 0\n    for f in ALL:\n        t += f(1, {1: 2})\n    print(t)\n";
        let sample = py_sample(
            dir.path(),
            "sites",
            &[("store.py", store), ("calc.py", &calc), ("main.py", main)],
            &[("plain", "[]")],
        );
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let report = suggest(&sample, false, dir.path());
            let elapsed = started.elapsed().as_secs_f64();
            let excluded = report["excluded"].as_array().unwrap();
            let left_out = excluded
                .iter()
                .filter(|e| {
                    e["id"].as_str().unwrap().starts_with("calc.py:f")
                        && details(e).contains("케이스가 지나지 않은 호출")
                })
                .count();
            assert_eq!(left_out, n, "{n}");
            let kept = report["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["id"].as_str().unwrap().starts_with("calc.py:g"))
                .count();
            assert_eq!(kept, n, "{n}");
            fastest = fastest.min(elapsed);
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 4.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// What a method does counts as an effect unless its own reasons and its
/// callees' say only that it cannot cross the boundary (Argus's second
/// review of PR #97): `A3.index` does nothing in its body, but its project
/// decorator appends to a module list, which the facts do not read
/// (`unsupported`), so `p3`'s call in a branch the case does not take is
/// left out, as `p0`'s `.clear()` on `A0`, whose body changes its own
/// object. `A1.count` only adds: `p1` stays.
#[test]
fn suggest_counts_what_it_cannot_read_in_a_method_as_an_effect() {
    let dir = tempfile::tempdir().unwrap();
    let m3 = concat!(
        "from dataclasses import dataclass\n\nLOG = []\n\n\n",
        "def logged(f):\n    def wrap(*args):\n        LOG.append(f.__name__)\n        return f(*args)\n    return wrap\n\n\n",
        "@dataclass\nclass A3:\n    base: int\n\n    @logged\n    def index(self, k: int) -> int:\n        return self.base + k\n\n\n",
        "@dataclass\nclass A0:\n    items: list[int]\n\n    def clear(self) -> int:\n        self.items.clear()\n        return 0\n\n\n",
        "@dataclass\nclass A1:\n    base: int\n\n    def count(self, k: int) -> int:\n        return self.base + k\n\n\n",
        "def p3(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.index(k)\n    return k\n\n\n",
        "def p0(t, rare: bool) -> int:\n    if rare:\n        return t.clear()\n    return 0\n\n\n",
        "def p1(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.count(k)\n    return k\n",
    );
    let main = concat!(
        "import sys\n\nfrom m3 import LOG, A0, A1, A3, p0, p1, p3\n\n",
        "if __name__ == \"__main__\":\n    rare = len(sys.argv) > 1\n",
        "    print(p3(A3(1), 2, rare), p0(A0([1]), rare), p1(A1(1), 2, rare), len(LOG))\n",
    );
    let sample = py_sample(
        dir.path(),
        "m3",
        &[("m3.py", m3), ("main.py", main)],
        &[("plain", "[]")],
    );
    let report = suggest(&sample, false, dir.path());
    assert!(
        codes(entry(&report, "m3.py:A3.index")).contains(&"unsupported".to_string()),
        "{report}"
    );
    for (id, name) in [("p3", "index"), ("p0", "clear")] {
        let e = entry(&report, &format!("m3.py:{id}"));
        assert!(codes(e).contains(&"method_calls".to_string()), "{id}: {e}");
        assert!(
            details(e).contains("케이스가 지나지 않은 호출")
                && details(e).contains(&format!(".{name}()")),
            "{id}: {e}"
        );
    }
    let p1 = entry(&report, "m3.py:p1");
    assert!(codes(p1).is_empty(), "{p1}");
}

/// A method put on a project class from outside its body at module level
/// (`setattr(A6, "get", log_get)`, `A7.index = log_get`; Argus's second
/// review of PR #97) is one of that name whose effects are not known: a
/// call of the name in a branch the case does not take is left out (`p6`,
/// `p7`), and so is one on an object of that class (`p8`, statically). A
/// literal put on a class is no method (`A8.LIMIT`), and a name no class
/// has stays (`p9`).
#[test]
fn suggest_counts_methods_put_on_a_class_from_outside() {
    let dir = tempfile::tempdir().unwrap();
    let m6 = concat!(
        "from dataclasses import dataclass\n\n\n",
        "def log_get(self, k):\n    print(\"get\", k)\n    return k\n\n\n",
        "@dataclass\nclass A6:\n    base: int\n\n\n",
        "@dataclass\nclass A7:\n    base: int\n\n\n",
        "@dataclass\nclass A8:\n    base: int\n\n\n",
        "setattr(A6, \"get\", log_get)\nA7.index = log_get\nA8.LIMIT = 3\n\n\n",
        "def p6(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.get(k)\n    return k\n\n\n",
        "def p7(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.index(k)\n    return k\n\n\n",
        "def p8(t: A7, k: int) -> int:\n    if k < 0:\n        return t.index(k)\n    return k\n\n\n",
        "def p9(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.count(k)\n    return k\n",
    );
    let main = concat!(
        "import sys\n\nfrom m6 import A6, A7, p6, p7, p8, p9\n\n",
        "if __name__ == \"__main__\":\n    rare = len(sys.argv) > 1\n",
        "    print(p6(A6(1), 2, rare), p7(A7(1), 2, rare), p8(A7(1), 2), p9([1, 2], 2, rare))\n",
    );
    let sample = py_sample(
        dir.path(),
        "m6",
        &[("m6.py", m6), ("main.py", main)],
        &[("plain", "[]")],
    );
    let facts =
        rustport::partial::read_facts(&sample.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(facts.attached_methods, ["get", "index"]);
    let report = suggest(&sample, false, dir.path());
    for (id, name) in [("p6", "get"), ("p7", "index")] {
        let e = entry(&report, &format!("m6.py:{id}"));
        assert!(codes(e).contains(&"method_calls".to_string()), "{id}: {e}");
        assert!(
            details(e).contains("케이스가 지나지 않은 호출")
                && details(e).contains(&format!(".{name}()")),
            "{id}: {e}"
        );
    }
    let p8 = entry(&report, "m6.py:p8");
    assert!(codes(p8).contains(&"method_calls".to_string()), "{p8}");
    let p9 = entry(&report, "m6.py:p9");
    assert!(codes(p9).is_empty(), "{p9}");
}

/// What a method does behind a reason that only says how it crosses the
/// boundary counts as an effect (Argus's third review of PR #97: `q7`, `q8`
/// and `q9` stayed candidates though their calls in a branch the case does
/// not take run a method that appends to a module list or prints). A
/// method naming a class that is no record (`A9.startswith` makes
/// `Tally`, whose constructor appends) has an effect; so has one calling
/// what no static fact settles (`A10.split` calls its parameter `out`,
/// whose default is `print`; `A11.rsplit` the same through `SINK =
/// print`), and a method calling what its object holds (`Store.count`
/// calls `self.sink`, which its constructor bound to `print` and no method
/// is), even on a list argument (`q10`). Making an error class runs its hooks and those
/// of its project bases (`A12.title` raises `Sub`, whose base `Boom`
/// appends in `__init__`: `q11`). A class that is no record is an effect
/// by itself, also when no project hook shows what making it runs
/// (`Worker` derives from `threading.Thread`: `q12`), and so is an error
/// class whose bases are too many to walk (`q13`). Controls stay: a record method calling
/// a helper and a lambda it defines, a class method making its own record
/// (`cls(x)`) and a default string (`c1`), one whose only reason is its
/// unhinted parameter (`c2`), and one raising an error class with no
/// hook (`c3`).
#[test]
fn suggest_counts_effects_behind_a_constructor_or_a_called_parameter() {
    let dir = tempfile::tempdir().unwrap();
    let mut m9 = String::from(concat!(
        "import logging\nimport threading\nfrom dataclasses import dataclass\n\nTALLY = []\nSINK = print\n\n\n",
        "class Worker(threading.Thread):\n    pass\n\n\n",
        "@dataclass\nclass A13:\n    base: int\n\n    def find(self, k):\n        Worker()\n        return self.base + k\n\n\n",
        "class Tally:\n    def __init__(self):\n        TALLY.append(1)\n\n\n",
        "@dataclass\nclass A9:\n    base: int\n\n    def startswith(self, k):\n        Tally()\n        return self.base + k\n\n\n",
        "@dataclass\nclass A10:\n    base: int\n\n    def split(self, k, out=print):\n        out(k)\n        return self.base\n\n\n",
        "@dataclass\nclass A11:\n    base: int\n\n    def rsplit(self, k, out=SINK):\n        out(k)\n        return self.base\n\n\n",
        "class Store:\n    def __init__(self):\n        self.sink = print\n        self.log = logging.getLogger(\"m9\")\n        self.cache = {}\n\n",
        "    def count(self, k):\n        self.sink(k)\n        return k\n\n",
        "    def lookup(self, k):\n        self.log.info(k)\n        return self.cache.get(k, 0) + len(self.cache.items())\n\n\n",
        "@dataclass\nclass P:\n    x: int\n\n    @classmethod\n    def make(cls, x: int) -> \"P\":\n        return cls(x)\n\n\n",
        "class Boom(Exception):\n    def __init__(self, k):\n        TALLY.append(k)\n        super().__init__(k)\n\n\n",
        "class Sub(Boom):\n    pass\n\n\nclass Quiet(Exception):\n    pass\n\n\n",
        "@dataclass\nclass A12:\n    base: int\n\n    def title(self, k):\n        if k < 0:\n            raise Sub(k)\n        return self.base + k\n\n",
        "    def upper(self, k):\n        if k < 0:\n            raise Quiet(k)\n        return self.base + k\n\n\n",
        "@dataclass\nclass B1:\n    base: int\n\n",
        "    def strip(self, k, sep=\",\"):\n        def inner(v):\n            return v + 1\n        twice = lambda v: v * 2\n        return inner(k) + twice(k) + len(sep) + P.make(k).x\n\n",
        "    def lower(self, k):\n        return self.base + k\n\n\n",
        "def q7(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.startswith(k)\n    return k\n\n\n",
        "def q8(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.split(k)\n    return k\n\n\n",
        "def q9(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.rsplit(k)\n    return k\n\n\n",
        "def q10(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.count(k)\n    return k\n\n\n",
        "def c1(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.strip(k)\n    return k\n\n\n",
        "def c2(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.lower(k)\n    return k\n\n\n",
        "def q11(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.title(k)\n    return k\n\n\n",
        "def c3(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.upper(k)\n    return k\n\n\n",
        "def q12(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.find(k)\n    return k\n\n\n",
        "def q13(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.rfind(k)\n    return k\n\n\n",
    ));
    // Error classes deriving one from another past the bases walked (64).
    m9.push_str("class D0(Exception):\n    pass\n\n\n");
    for i in 1..=65 {
        m9.push_str(&format!("class D{i}(D{}):\n    pass\n\n\n", i - 1));
    }
    m9.push_str(
        "@dataclass\nclass A14:\n    base: int\n\n    def rfind(self, k):\n        if k < 0:\n            raise D65(k)\n        return self.base + k\n",
    );
    let main = concat!(
        "import sys\n\nfrom m9 import A9, A10, A11, A12, A13, A14, B1, q7, q8, q9, q10, q11, q12, q13, c1, c2, c3\n\n",
        "if __name__ == \"__main__\":\n    rare = len(sys.argv) > 1\n",
        "    print(q7(A9(1), 2, rare), q8(A10(1), 2, rare), q9(A11(1), 2, rare))\n",
        "    print(q10([1, 2], 2, rare), c1(B1(1), 2, rare), c2(B1(1), 2, rare))\n",
        "    print(q11(A12(1), 2, rare), c3(A12(1), 2, rare), q12(A13(1), 2, rare), q13(A14(1), 2, rare))\n",
    );
    let sample = py_sample(
        dir.path(),
        "m9",
        &[("m9.py", m9.as_str()), ("main.py", main)],
        &[("plain", "[]")],
    );
    let facts =
        rustport::partial::read_facts(&sample.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |id: &str| {
        facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    for id in ["m9.py:A10.split", "m9.py:A11.rsplit"] {
        let f = function(id);
        let unknown: Vec<&str> = f.unknown_calls.iter().map(|(_, c)| c.as_str()).collect();
        assert_eq!(unknown, ["out"], "{id}: {f:?}");
        assert!(f.builtins.contains(&"print".to_string()), "{id}: {f:?}");
    }
    let count = function("m9.py:Store.count");
    let unknown: Vec<&str> = count
        .unknown_calls
        .iter()
        .map(|(_, c)| c.as_str())
        .collect();
    assert_eq!(unknown, ["self.sink"], "{count:?}");
    // A field no annotation settles: a name only it may have is not known;
    // a builtin value's (`get`, `items`) is judged as a method name.
    let lookup = function("m9.py:Store.lookup");
    let unknown: Vec<&str> = lookup
        .unknown_calls
        .iter()
        .map(|(_, c)| c.as_str())
        .collect();
    assert_eq!(unknown, ["self.log.info"], "{lookup:?}");
    let strip = function("m9.py:B1.strip");
    assert!(strip.unknown_calls.is_empty(), "{strip:?}");
    assert!(
        strip.calls.contains(&"m9.py:P.make".to_string()),
        "{strip:?}"
    );
    let make = function("m9.py:P.make");
    assert!(make.unknown_calls.is_empty(), "{make:?}");
    assert_eq!(make.classes, ["m9.py:P"]);
    assert!(make.makes.is_empty(), "{make:?}");
    assert_eq!(
        function("m9.py:A9.startswith").makes,
        ["m9.py:Tally.__init__"]
    );
    assert_eq!(function("m9.py:A12.title").makes, ["m9.py:Boom.__init__"]);
    assert!(function("m9.py:A12.upper").makes.is_empty());
    // A base outside the project adds no hook; too many bases, `*`.
    assert!(function("m9.py:A13.find").makes.is_empty());
    assert_eq!(function("m9.py:A14.rfind").makes, ["*"]);
    let report = suggest(&sample, false, dir.path());
    assert!(
        codes(entry(&report, "m9.py:A9.startswith")).contains(&"project_class".to_string()),
        "{report}"
    );
    for id in ["A10.split", "A11.rsplit"] {
        let e = entry(&report, &format!("m9.py:{id}"));
        assert!(codes(e).contains(&"dynamic".to_string()), "{id}: {e}");
        assert!(codes(e).contains(&"io".to_string()), "{id}: {e}");
    }
    for (id, name) in [
        ("q7", "startswith"),
        ("q8", "split"),
        ("q9", "rsplit"),
        ("q10", "count"),
        ("q11", "title"),
        ("q12", "find"),
        ("q13", "rfind"),
    ] {
        let e = entry(&report, &format!("m9.py:{id}"));
        assert!(codes(e).contains(&"method_calls".to_string()), "{id}: {e}");
        assert!(
            details(e).contains("케이스가 지나지 않은 호출")
                && details(e).contains(&format!(".{name}()")),
            "{id}: {e}"
        );
    }
    for id in ["c1", "c2", "c3"] {
        let e = entry(&report, &format!("m9.py:{id}"));
        assert!(codes(e).is_empty(), "{id}: {e}");
    }
}

/// Argus's fourth review of PR #97 (probes shapes5, shapes6): a method
/// whose effect goes through a module-level name it calls (`MakeT()`,
/// `HOOK(k)`, `EMIT2(k)`), through what it hands to a builtin that calls
/// it (`map(self, ..)`, `map(self.EMIT, ..)`, `map(self.emit, ..)`) or
/// through a value in its class body (`d = Desc()`) has an effect, so the
/// functions calling it by a builtin's method name on a branch the cases
/// never take are left out. Controls: module-level names holding project
/// functions, project functions, own methods and builtins handed to
/// builtins, and class bodies of fields, constants and docstrings only.
#[test]
fn suggest_counts_effects_behind_module_names_passed_values_and_class_bodies() {
    let dir = tempfile::tempdir().unwrap();
    let m10 = concat!(
        "from dataclasses import dataclass, field\n\nTALLY = []\n\n\n",
        "def _pure(x):\n    return x\n\n\nPICK = _pure\nALIAS = PICK\n\n\n",
        "class Tally:\n    def __init__(self):\n        TALLY.append(1)\n\n\nMakeT = Tally\n\n\n",
        "class Desc:\n    def __get__(self, obj, owner):\n        TALLY.append(1)\n        return 1\n\n\n",
        "class Hook:\n    def __call__(self, k):\n        TALLY.append(k)\n        return k\n\n\n",
        "HOOK = Hook()\nEMIT2 = lambda k: TALLY.append(k)  # noqa: E731\n\n\n",
        "@dataclass\nclass B3:\n    base: int\n    EMIT = print\n\n",
        "    def rsplit(self, k):\n        list(map(self.EMIT, [k]))\n        return self.base\n\n\n",
        "@dataclass\nclass B4:\n    base: int\n\n    def index(self, k):\n        MakeT()\n        return self.base + k\n\n\n",
        "@dataclass\nclass B5:\n    base: int\n    d = Desc()\n\n    def count(self, k):\n        return self.d + k\n\n\n",
        "@dataclass\nclass B7:\n    base: int\n\n    def __call__(self, k):\n        TALLY.append(k)\n        return k\n\n",
        "    def upper(self, k):\n        return list(map(self, [k]))[0]\n\n\n",
        "class C12:\n    def __init__(self, base):\n        self.base = base\n        self.emit = print\n\n",
        "    def splitlines(self, k):\n        list(map(self.emit, [k]))\n        return self.base\n\n\n",
        "@dataclass\nclass B14:\n    base: int\n\n    def expandtabs(self, k):\n        HOOK(k)\n        return self.base\n\n\n",
        "@dataclass\nclass B15:\n    base: int\n\n    def center(self, k):\n        EMIT2(k)\n        return self.base\n\n\n",
        "@dataclass\nclass R1:\n    \"\"\"No effect.\"\"\"\n\n    base: int\n    extra: int = field(default=0)\n    LIMIT = 3\n\n",
        "    def helper(self, v):\n        return v + self.LIMIT\n\n",
        "    def strip(self, k):\n        total = PICK(k) + ALIAS(k) + sorted([k], key=_pure)[0] + len(max([str(k)], key=len))\n",
        "        total += sum(map(int, [k])) + list(map(lambda v: v, [k]))[0] + list(map(self.helper, [k]))[0]\n",
        "        return total + self.base + self.extra + list(map(PICK, [k]))[0]\n\n\n",
        "@dataclass\nclass R2:\n    base: int\n    SCALE = 2 * 3\n    NAMES = (\"a\", \"b\")\n\n",
        "    def lower(self, k):\n        return self.base * self.SCALE + len(self.NAMES) + k\n\n\n",
        "def q12(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.rsplit(k)\n    return k\n\n\n",
        "def q13(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.index(k)\n    return k\n\n\n",
        "def q14(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.count(k)\n    return k\n\n\n",
        "def q16(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.upper(k)\n    return k\n\n\n",
        "def q21(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.splitlines(k)\n    return k\n\n\n",
        "def q23(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.expandtabs(k)\n    return k\n\n\n",
        "def q24(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.center(k)\n    return k\n\n\n",
        "def c1(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.strip(k)\n    return k\n\n\n",
        "def c2(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.lower(k)\n    return k\n\n\n",
        "class G1:\n    def __init__(self):\n        self.emit = print\n\n",
        "    def lstrip(self, k):\n        import re\n        return re.sub(\"a\", self.emit, str(k))\n\n\n",
        "def q25(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.lstrip(k)\n    return k\n\n\n",
        "def enc(x, f, p, s, t: str):\n    import json\n    import re\n    a = json.dumps(x, default=f)\n",
        "    b = json.dumps(x, default=str)\n    c = re.sub(\"a\", f, s)\n    d = p.sub(f, s)\n",
        "    e = p.sub(s) + re.sub(\"a\", t, s)\n    return a + b + c + d + e\n",
    );
    // `R2` keeps a class-level value the boundary does not take (`SCALE`),
    // so `c2` gets a record that crosses it; its call is still judged by
    // the project methods named `lower`.
    let main = concat!(
        "import sys\n\nfrom m10 import B4, B7, B14, B15, R1, q12, q13, q14, q16, q21, q23, q24, q25, c1, c2\n\n",
        "if __name__ == \"__main__\":\n    rare = len(sys.argv) > 1\n",
        "    print(q12(B4(1), 2, rare), q13(B4(1), 2, rare), q14(B4(1), 2, rare), q16(B7(1), 2, rare))\n",
        "    print(q21(B4(1), 2, rare), q23(B14(1), 2, rare), q24(B15(1), 2, rare), q25(B4(1), 2, rare))\n",
        "    print(c1(R1(1), 2, rare), c2(B4(1), 2, rare))\n",
    );
    let sample = py_sample(
        dir.path(),
        "m10",
        &[("m10.py", m10), ("main.py", main)],
        &[("plain", "[]")],
    );
    let facts =
        rustport::partial::read_facts(&sample.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |id: &str| {
        facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    let unknown = |id: &str| -> Vec<String> {
        function(id)
            .unknown_calls
            .iter()
            .map(|(_, c)| c.clone())
            .collect()
    };
    let values = |id: &str| -> Vec<String> {
        let Some(class) = &function(id).class_values else {
            return Vec::new();
        };
        let found = &facts.class_values[class];
        assert_eq!(found.count, found.first.len(), "{id}: {found:?}");
        found.first.iter().map(|(_, c)| c.clone()).collect()
    };
    for (id, callee) in [
        ("B3.rsplit", "self.EMIT"),
        ("B4.index", "MakeT"),
        ("B7.upper", "self"),
        ("C12.splitlines", "self.emit"),
        ("B14.expandtabs", "HOOK"),
        ("B15.center", "EMIT2"),
        ("G1.lstrip", "self.emit"),
    ] {
        assert_eq!(unknown(&format!("m10.py:{id}")), [callee], "{id}");
    }
    // `json.dumps(default=f)`, `re.sub("a", f, s)` and a pattern's
    // `p.sub(f, s)` call `f`; `default=str`, `p.sub(s)` and a `str`
    // handed as `repl` call nothing.
    let lines: Vec<u32> = function("m10.py:enc")
        .unknown_calls
        .iter()
        .map(|(line, c)| {
            assert_eq!(c, "f");
            *line
        })
        .collect();
    assert_eq!(lines, [205, 207, 208]);
    assert_eq!(values("m10.py:B3.rsplit"), ["m10.py:B3.EMIT"]);
    assert_eq!(values("m10.py:B5.count"), ["m10.py:B5.d"]);
    assert!(unknown("m10.py:B5.count").is_empty());
    for id in ["m10.py:R1.strip", "m10.py:R2.lower", "m10.py:B4.index"] {
        assert!(values(id).is_empty(), "{id}: {:?}", function(id));
    }
    let strip = function("m10.py:R1.strip");
    assert!(strip.unknown_calls.is_empty(), "{strip:?}");
    for callee in ["m10.py:_pure", "m10.py:R1.helper"] {
        assert!(strip.calls.contains(&callee.to_string()), "{strip:?}");
    }
    let report = suggest(&sample, false, dir.path());
    let count = entry(&report, "m10.py:B5.count");
    assert!(codes(count).contains(&"dynamic".to_string()), "{count}");
    assert!(details(count).contains("m10.py:B5.d (60행)"), "{count}");
    for (id, name) in [
        ("q12", "rsplit"),
        ("q13", "index"),
        ("q14", "count"),
        ("q16", "upper"),
        ("q21", "splitlines"),
        ("q23", "expandtabs"),
        ("q24", "center"),
        ("q25", "lstrip"),
    ] {
        let e = entry(&report, &format!("m10.py:{id}"));
        assert!(codes(e).contains(&"method_calls".to_string()), "{id}: {e}");
        assert!(
            details(e).contains("케이스가 지나지 않은 호출")
                && details(e).contains(&format!(".{name}()")),
            "{id}: {e}"
        );
    }
    for id in ["c1", "c2"] {
        let e = entry(&report, &format!("m10.py:{id}"));
        assert!(codes(e).is_empty(), "{id}: {e}");
    }
    for id in ["R1.strip", "R2.lower"] {
        let e = entry(&report, &format!("m10.py:{id}"));
        assert!(!codes(e).contains(&"dynamic".to_string()), "{id}: {e}");
    }
}

/// For each method name in `names`, a function of `module` calling it on
/// an unhinted parameter in a branch the case does not take
/// (`q_strip(t, k, rare)`), and a script passing each of them the object
/// `make` makes.
fn rare_callers(module: &str, names: &[&str], make: &str) -> (String, String) {
    let mut callers = String::new();
    let mut main = format!(
        "import sys\n\nimport {module}\n\nif __name__ == \"__main__\":\n    rare = len(sys.argv) > 1\n    c = {module}.{make}\n"
    );
    for name in names {
        callers.push_str(&format!(
            "\n\ndef q_{name}(t, k: int, rare: bool) -> int:\n    if rare:\n        return t.{name}(k)\n    return k\n"
        ));
        main.push_str(&format!("    print({module}.q_{name}(c, 2, rare))\n"));
    }
    (callers, main)
}

/// Issue #108: what a builtin that calls its arguments is handed counts
/// also when the code calls that builtin by another name (an import's `as`,
/// also in a function and through a project module; a module-level name
/// holding it, or one of two), when a `*` or `**` argument may hold it (a
/// literal's items and a local dict's values included) and when it is
/// `operator.call`; an outside function under the name of such a builtin
/// is read as one, as before. Each method of `Loud` hands `print` so, and a function
/// calling it by a builtin's method name on a branch the case never takes
/// is left out. The same calls handed project functions, own methods and
/// builtins stay (`Calm`), and so do a `*` argument past the callable, a
/// `**` argument of a function that takes no callable by keyword and
/// `iter` of one argument, which calls nothing it is handed.
#[test]
fn suggest_counts_what_a_renamed_builtin_or_a_spread_argument_is_handed() {
    let loud = [
        ("strip", "return fold(self.emit, [k])", "self.emit"),
        (
            "lstrip",
            "return list(apply_each(self.emit, [k]))",
            "self.emit",
        ),
        ("rstrip", "return list(APPLY(self.emit, [k]))", "self.emit"),
        ("lower", "return list(CHAIN(self.emit, [k]))", "self.emit"),
        (
            "upper",
            "return list(tools.USE(self.emit, [k]))",
            "self.emit",
        ),
        ("title", "return far_fold(self.emit, [k])", "self.emit"),
        ("format", "return tools.fold(self.emit, [k])", "self.emit"),
        (
            "split",
            "from functools import reduce as inner\n        return inner(self.emit, [k])",
            "self.emit",
        ),
        ("rsplit", "return EITHER([k], key=self.emit)", "self.emit"),
        ("splitlines", "return EITHER(self.emit, [k])", "self.emit"),
        (
            "count",
            "return sorted([k], **{\"key\": self.emit})",
            "**{'key': self.emit}",
        ),
        (
            "index",
            "return list(map(*[self.emit, [k]]))",
            "*[self.emit, [k]]",
        ),
        (
            "find",
            "opts = {\"key\": self.emit}\n        return max([k], **opts)",
            "**opts",
        ),
        (
            "rfind",
            "return next(iter(*[self.emit, None]))",
            "*[self.emit, None]",
        ),
        (
            "center",
            "return re.compile(\"a\").sub(*[self.emit, str(k)])",
            "*[self.emit, str(k)]",
        ),
        ("ljust", "return operator.call(self.emit, k)", "self.emit"),
        ("rjust", "return invoke(self.emit, k)", "self.emit"),
        (
            "expandtabs",
            "return list(takewhile(self.emit, [k]))",
            "self.emit",
        ),
    ];
    let calm = [
        (
            "zfill",
            "return fold(_add, [k, 1]) + far_fold(lambda a, b: a + b, [k, 1]) + next(iter(k))",
        ),
        (
            "swapcase",
            "return list(apply_each(self.rank, [k]))[0] + list(APPLY(_pure, [k]))[0] + list(CHAIN(int, [k]))[0]",
        ),
        (
            "casefold",
            "return operator.call(_pure, k) + list(map(_pure, *[[k]]))[0] + operator.add(k, 1)",
        ),
        (
            "capitalize",
            "return ORDER([k], key=_pure)[0] + max(*[k, 2]) + KEEP(k) + len(defaultdict(int, **{\"a\": k}))",
        ),
    ];
    let mut text = String::from(concat!(
        "import operator\nimport re\nfrom builtins import map as apply_each\nfrom collections import defaultdict\n",
        "from dataclasses import dataclass\nfrom functools import reduce as fold\n",
        "from itertools import compress as takewhile\nfrom operator import call as invoke\n\n",
        "import tools\nfrom tools import fold as far_fold\n\n\n",
        "def _pure(x):\n    return x\n\n\ndef _add(a, b):\n    return a + b\n\n\n",
        "APPLY = map\nCHAIN = APPLY\nORDER = sorted\nKEEP = _pure\n",
        "if len(\"ab\") > 1:\n    EITHER = filter\nelse:\n    EITHER = sorted\n\n\n",
        "class Loud:\n    def __init__(self):\n        self.emit = print\n",
    ));
    for (name, body, _) in &loud {
        text.push_str(&format!("\n    def {name}(self, k):\n        {body}\n"));
    }
    text.push_str("\n\n@dataclass\nclass Calm:\n    base: int\n\n    def rank(self, v):\n        return v + self.base\n");
    for (name, body) in &calm {
        text.push_str(&format!("\n    def {name}(self, k):\n        {body}\n"));
    }
    let names: Vec<&str> = loud
        .iter()
        .map(|(name, ..)| *name)
        .chain(calm.iter().map(|(name, _)| *name))
        .collect();
    let (callers, main) = rare_callers("m11", &names, "Calm(1)");
    text.push_str(&callers);
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "m11",
        &[
            ("m11.py", text.as_str()),
            (
                "tools.py",
                "from functools import reduce as fold\n\nUSE = map\n",
            ),
            ("main.py", main.as_str()),
        ],
        &[("plain", "[]")],
    );
    let facts =
        rustport::partial::read_facts(&sample.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    let unknown = |id: &str| -> Vec<String> {
        let found = facts.functions.iter().find(|f| f.id == id);
        found
            .unwrap_or_else(|| panic!("{id}"))
            .unknown_calls
            .iter()
            .map(|(_, c)| c.clone())
            .collect()
    };
    for (name, _, callee) in &loud {
        assert_eq!(unknown(&format!("m11.py:Loud.{name}")), [*callee], "{name}");
    }
    for (name, _) in &calm {
        let found = unknown(&format!("m11.py:Calm.{name}"));
        assert!(found.is_empty(), "{name}: {found:?}");
    }
    let report = suggest(&sample, false, dir.path());
    for (name, ..) in &loud {
        let method = entry(&report, &format!("m11.py:Loud.{name}"));
        assert!(codes(method).contains(&"dynamic".to_string()), "{method}");
        let e = entry(&report, &format!("m11.py:q_{name}"));
        assert_eq!(codes(e), ["method_calls"], "{name}: {e}");
        assert!(details(e).contains(&format!(".{name}()")), "{name}: {e}");
    }
    for (name, _) in &calm {
        let e = entry(&report, &format!("m11.py:q_{name}"));
        assert!(codes(e).is_empty(), "{name}: {e}");
    }
}

/// Issue #108: a method of a class whose object runs code when it is read
/// or changed (`__getattribute__`, `__getattr__`, `__setattr__`,
/// `__delattr__`: its own, a project base's or put on it from outside its
/// body) or that a decorator but `dataclass` may have changed has effects
/// not known, though its body only reads `self.base`; a function calling it
/// by a builtin's method name on a branch the case never takes is left
/// out, and the reason names the hook or decorator. Dataclasses by any
/// spelling of the import, other special methods and another method put on
/// the class from outside stay.
#[test]
fn suggest_counts_code_that_runs_when_an_object_is_touched() {
    let head = concat!(
        "import dataclasses\nimport functools\nfrom dataclasses import dataclass\nfrom dataclasses import dataclass as dc\n\n\n",
        "def traced(cls):\n    return cls\n\n\ndef spy(self, *args):\n    print(args)\n    return 1\n",
    );
    // The class (decorators, name and bases), the method put in it, its
    // hook, code after it, and what the reason names.
    let hook = |name: &str| format!("    def {name}(self, *args):\n        print(args)\n\n");
    let loud = [
        (
            "@dataclass\nclass Read",
            "strip",
            hook("__getattribute__"),
            "",
            "Read.__getattribute__",
        ),
        (
            "@dataclass\nclass Missing",
            "lstrip",
            hook("__getattr__"),
            "",
            "Missing.__getattr__",
        ),
        (
            "@dataclass\nclass Stored",
            "rstrip",
            hook("__setattr__"),
            "",
            "Stored.__setattr__",
        ),
        (
            "@dataclass\nclass Deleted",
            "lower",
            hook("__delattr__"),
            "",
            "Deleted.__delattr__",
        ),
        (
            "@dataclass\nclass Under(Read)",
            "upper",
            String::new(),
            "",
            "Read.__getattribute__",
        ),
        (
            "@traced\n@dataclass\nclass Traced",
            "title",
            String::new(),
            "",
            "Traced @traced",
        ),
        (
            "class TracedUnder(Traced)",
            "split",
            String::new(),
            "",
            "Traced @traced",
        ),
        (
            "@functools.lru_cache(maxsize=2)\n@dataclass\nclass Cached",
            "count",
            String::new(),
            "",
            "Cached @functools.lru_cache(maxsize=2)",
        ),
        (
            "@dataclass\nclass Patched",
            "index",
            String::new(),
            "\n\nPatched.__getattr__ = spy\n",
            "Patched.__getattr__",
        ),
        (
            "@dataclass\nclass Put",
            "find",
            String::new(),
            "\n\nsetattr(Put, \"__setattr__\", spy)\n",
            "Put.__setattr__",
        ),
    ];
    let calm = [
        ("@dataclass\nclass Plain", "zfill", "    LIMIT = 3\n\n"),
        ("@dc(frozen=True)\nclass Frozen", "swapcase", ""),
        (
            "@dataclasses.dataclass(order=True)\nclass Ordered",
            "casefold",
            "    def __repr__(self):\n        return \"Ordered\"\n\n",
        ),
        ("class PlainUnder(Plain)", "capitalize", ""),
    ];
    let mut text = String::from(head);
    let class = |head: &str, hook: &str, method: &str| {
        format!(
            "\n\n{head}:\n    base: int\n\n{hook}    def {method}(self, k):\n        return self.base + k\n"
        )
    };
    for (head, method, hook, after, _) in &loud {
        text.push_str(&class(head, hook, method));
        text.push_str(after);
    }
    for (head, method, hook) in &calm {
        text.push_str(&class(head, hook, method));
    }
    // Another method put on it from outside runs only when called.
    text.push_str("\n\nPlain.extra = spy\n");
    let names: Vec<&str> = loud
        .iter()
        .map(|(_, method, ..)| *method)
        .chain(calm.iter().map(|(_, method, _)| *method))
        .collect();
    let (callers, main) = rare_callers("m12", &names, "Plain(1)");
    text.push_str(&callers);
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "m12",
        &[("m12.py", text.as_str()), ("main.py", main.as_str())],
        &[("plain", "[]")],
    );
    let facts =
        rustport::partial::read_facts(&sample.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    let method_of = |name: &str| {
        facts
            .functions
            .iter()
            .find(|f| f.name == name && f.method)
            .unwrap_or_else(|| panic!("{name}"))
    };
    let report = suggest(&sample, false, dir.path());
    for (_, method, _, _, named) in &loud {
        let f = method_of(method);
        let values = &facts.class_values[f.class_values.as_deref().unwrap()];
        assert_eq!(values.count, 1, "{method}: {values:?}");
        let (line, name) = &values.first[0];
        assert_eq!(*name, format!("m12.py:{named}"));
        let e = entry(&report, &f.id);
        assert!(codes(e).contains(&"dynamic".to_string()), "{e}");
        assert!(
            details(e).contains(&format!("m12.py:{named} ({line}행)")),
            "{e}"
        );
        let e = entry(&report, &format!("m12.py:q_{method}"));
        assert_eq!(codes(e), ["method_calls"], "{method}: {e}");
        assert!(
            details(e).contains(&format!(".{method}()")),
            "{method}: {e}"
        );
    }
    for (_, method, _) in &calm {
        let f = method_of(method);
        assert_eq!(f.class_values, None, "{f:?}");
        let e = entry(&report, &format!("m12.py:q_{method}"));
        assert!(codes(e).is_empty(), "{method}: {e}");
    }
}

/// Review of PR #130: a name an import and its fallback both bind goes by
/// every name they give it, since which one ran is not known: `try: from
/// itertools import imap`, `except ImportError: imap = map` (also through
/// another name, for `six.moves.map` and in a function's body) and two
/// imports of one name (also through a project module). What it is handed
/// then counts as `map`'s does. Project functions handed to the same
/// names, and a function that calls nothing it is handed under its import
/// or its fallback, stay.
#[test]
fn suggest_counts_every_name_an_import_and_its_fallback_give() {
    let loud = [
        ("strip", "return sum(imap(self.emit, [k]))"),
        ("lstrip", "return fold(self.emit, [k])"),
        ("rstrip", "return list(ifilter(self.emit, [k]))"),
        ("lower", "return list(gmap(self.emit, [k]))"),
        ("upper", "return far_fold(self.emit, [k])"),
        ("title", "return compat.pick(self.emit, [k])"),
        (
            "format",
            "try:\n            from itertools import imap as im\n        except ImportError:\n            im = map\n        return sum(im(self.emit, [k]))",
        ),
        (
            "split",
            "try:\n            from functools import reduce as inner\n        except ImportError:\n            from six_like import reduce_ as inner\n        return inner(self.emit, [k])",
        ),
    ];
    let calm = [
        ("zfill", "return sum(imap(_pure, [k]))"),
        ("swapcase", "return loads(str(k))"),
        (
            "casefold",
            "try:\n            from json import loads as read\n        except ImportError:\n            read = None\n        return read(str(k))",
        ),
    ];
    let mut text = String::from(concat!(
        "from dataclasses import dataclass\n\nimport compat\nfrom compat import fold as far_fold\n\n",
        "try:\n    import six_like\nexcept ImportError:\n    six_like = None\n",
        "try:\n    from itertools import imap\nexcept ImportError:\n    imap = map\n",
        "try:\n    from functools import reduce as fold\nexcept ImportError:\n    from six_like import reduce_ as fold\n",
        "KEEP = filter\n",
        "try:\n    from itertools import ifilter_ as ifilter\nexcept ImportError:\n    ifilter = KEEP\n",
        "try:\n    from functools import cache as gmap\nexcept ImportError:\n    gmap = six_like.moves.map\n",
        "try:\n    from json import loads\nexcept ImportError:\n    loads = None\n\n\n",
        "def _pure(x):\n    return x\n\n\n",
        "class Loud:\n    def __init__(self):\n        self.emit = print\n",
    ));
    for (name, body) in &loud {
        text.push_str(&format!("\n    def {name}(self, k):\n        {body}\n"));
    }
    text.push_str("\n\n@dataclass\nclass Calm:\n    base: int\n");
    for (name, body) in &calm {
        text.push_str(&format!("\n    def {name}(self, k):\n        {body}\n"));
    }
    let names: Vec<&str> = loud.iter().chain(&calm).map(|(name, _)| *name).collect();
    let (callers, main) = rare_callers("m13", &names, "Calm(1)");
    text.push_str(&callers);
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "m13",
        &[
            ("m13.py", text.as_str()),
            (
                "compat.py",
                "def _keep(f, xs):\n    return len(xs)\n\n\ntry:\n    from functools import reduce as fold\nexcept ImportError:\n    from six_like import reduce_ as fold\ntry:\n    from functools import reduce as pick\nexcept ImportError:\n    pick = _keep\n",
            ),
            ("main.py", main.as_str()),
        ],
        &[("plain", "[]")],
    );
    let facts =
        rustport::partial::read_facts(&sample.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    let unknown = |id: &str| -> Vec<String> {
        let found = facts.functions.iter().find(|f| f.id == id);
        found
            .unwrap_or_else(|| panic!("{id}"))
            .unknown_calls
            .iter()
            .map(|(_, c)| c.clone())
            .collect()
    };
    let report = suggest(&sample, false, dir.path());
    for (name, _) in &loud {
        // `gmap` may hold what an outside module's attribute gives, so
        // calling it is an unknown call itself (issue #106).
        let expected: &[&str] = match *name {
            "lower" => &["gmap", "self.emit"],
            _ => &["self.emit"],
        };
        let found = unknown(&format!("m13.py:Loud.{name}"));
        assert_eq!(found, expected, "{name}");
        let e = entry(&report, &format!("m13.py:q_{name}"));
        assert_eq!(codes(e), ["method_calls"], "{name}: {e}");
    }
    for (name, _) in &calm {
        let found = unknown(&format!("m13.py:Calm.{name}"));
        assert!(found.is_empty(), "{name}: {found:?}");
        let e = entry(&report, &format!("m13.py:q_{name}"));
        assert!(codes(e).is_empty(), "{name}: {e}");
    }
}

/// Review of PR #130: a dataclass that code outside its body gives a
/// method that changes how its objects are made, stored or read
/// (`Spied.__getattribute__ = spy`) is no record, as when its body defines
/// it, so a function reading or making one is left out though no case ran
/// the method. One given another method from outside stays a record.
#[test]
fn suggest_takes_a_dataclass_given_an_instance_hook_from_outside_as_no_record() {
    let class = |name: &str| format!("\n\n@dataclass\nclass {name}:\n    base: int\n");
    let mut text = String::from("from dataclasses import dataclass\n");
    for name in ["Spied", "Stored", "Made", "Plain"] {
        text.push_str(&class(name));
    }
    text.push_str(concat!(
        "\n\ndef spy(self, name):\n    print(name)\n    return object.__getattribute__(self, name)\n",
        "\n\ndef store(self, name, value):\n    print(name)\n    object.__setattr__(self, name, value)\n",
        "\n\ndef make(self, base):\n    print(base)\n    self.base = base\n",
        "\n\nSpied.__getattribute__ = spy\nStored.__setattr__ = store\nsetattr(Made, \"__init__\", make)\nPlain.label = make\n",
        "\n\ndef reads_spied(p: Spied) -> int:\n    return p.base + 1\n",
        "\n\ndef makes_stored(k: int) -> int:\n    return Stored(k).base + 1\n",
        "\n\ndef makes_made(k: int) -> int:\n    return Made(k).base + 1\n",
        "\n\ndef reads_plain(p: Plain) -> int:\n    return p.base + 1\n",
        "\n\ndef makes_plain(k: int) -> int:\n    return Plain(k).base + 1\n",
    ));
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("src/m14.py"), &text);
    let facts =
        rustport::partial::read_facts(&dir.path().join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    let why = |name: &str| {
        let found = facts.classes.iter().find(|c| c.name == name);
        found.unwrap_or_else(|| panic!("{name}")).why_not.clone()
    };
    for (class, hook) in [
        ("Spied", "__getattribute__"),
        ("Stored", "__setattr__"),
        ("Made", "__init__"),
    ] {
        assert_eq!(
            why(class),
            [format!(
                "인스턴스를 만들거나 읽는 방식을 바꾸는 메서드를 클래스 밖에서 붙입니다: {hook}"
            )]
        );
    }
    assert!(why("Plain").is_empty(), "{:?}", why("Plain"));
    let report = suggest(dir.path(), true, dir.path());
    for (function, code) in [
        ("reads_spied", "boundary"),
        ("makes_stored", "project_class"),
        ("makes_made", "project_class"),
    ] {
        let e = entry(&report, &format!("m14.py:{function}"));
        assert!(codes(e).contains(&code.to_string()), "{e}");
    }
    for function in ["reads_plain", "makes_plain"] {
        let e = entry(&report, &format!("m14.py:{function}"));
        assert!(codes(e).is_empty(), "{e}");
    }
}

/// Review of PR #130: a base written `Base[int]` is that base: its
/// `__getattribute__` runs for the subclass's objects too. A method the
/// class only inherits, by either spelling, is called where the class
/// calls it on its own object (`self.emit(k)`), so one that prints counts
/// against the method calling it. One without effects does not when the
/// base is written plain (`F`); behind `Base[int]` alone it is an unknown
/// call (`D`), since what it calls may be defined again by the class.
#[test]
fn suggest_follows_subscripted_bases_and_inherited_methods() {
    let text = String::from(concat!(
        "from dataclasses import dataclass\nfrom typing import Generic, TypeVar\n\nT = TypeVar(\"T\")\n",
        "\n\nclass Hooked(Generic[T]):\n    def __getattribute__(self, name):\n        print(name)\n        return object.__getattribute__(self, name)\n",
        "\n\nclass Loud(Generic[T]):\n    def emit(self, k):\n        print(k)\n        return k\n",
        "\n\nclass Quiet(Generic[T]):\n    def rank(self, k):\n        return k + 1\n",
        "\n\nclass A(Hooked[int]):\n    def strip(self, k):\n        return k\n",
        "\n\nclass B(Loud[int]):\n    def lstrip(self, k):\n        return self.emit(k)\n",
        "\n\nclass C(Loud):\n    def rstrip(self, k):\n        return self.emit(k)\n",
        "\n\nclass D(Quiet[int]):\n    def zfill(self, k):\n        return self.rank(k)\n",
        "\n\nclass E(Loud[int]):\n    def emit(self, k):\n        return k\n\n    def swapcase(self, k):\n        return self.emit(k)\n",
        "\n\nclass F(Quiet):\n    def title(self, k):\n        return self.rank(k)\n",
        "\n\n@dataclass\nclass Plain:\n    base: int\n",
    ));
    let names = ["strip", "lstrip", "rstrip", "zfill", "swapcase", "title"];
    let (callers, main) = rare_callers("m15", &names, "Plain(1)");
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "m15",
        &[
            ("m15.py", (text + &callers).as_str()),
            ("main.py", main.as_str()),
        ],
        &[("plain", "[]")],
    );
    let facts =
        rustport::partial::read_facts(&sample.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    let calls = |id: &str| {
        let found = facts.functions.iter().find(|f| f.id == id);
        found.unwrap_or_else(|| panic!("{id}")).calls.clone()
    };
    assert_eq!(calls("m15.py:B.lstrip"), ["m15.py:Loud.emit"]);
    assert_eq!(calls("m15.py:C.rstrip"), ["m15.py:Loud.emit"]);
    assert_eq!(calls("m15.py:D.zfill"), ["m15.py:Quiet.rank"]);
    assert_eq!(calls("m15.py:E.swapcase"), ["m15.py:E.emit"]);
    assert_eq!(calls("m15.py:F.title"), ["m15.py:Quiet.rank"]);
    let report = suggest(&sample, false, dir.path());
    for name in ["strip", "lstrip", "rstrip", "zfill"] {
        let e = entry(&report, &format!("m15.py:q_{name}"));
        assert_eq!(codes(e), ["method_calls"], "{name}: {e}");
    }
    for name in ["swapcase", "title"] {
        let e = entry(&report, &format!("m15.py:q_{name}"));
        assert!(codes(e).is_empty(), "{name}: {e}");
    }
}

/// Second review of PR #130: what a method behind `Base[int]` runs may not
/// be what its class says. The class or one below it defines again what it
/// calls (`strip`, handed on in `lstrip`, `title`, `upper`), code outside
/// the class put another function in its place (`rstrip`, `swapcase`), or
/// the base's `__init__` put a value there (`zfill`); each of these prints.
/// `lower` has the subscript one class further up. A function calling one
/// on a branch the case never takes is left out. The class's own method
/// (`casefold`) and one of a plain base stay, also with a subscripted base
/// beside it (`removesuffix`) or as the same class (`removeprefix`).
#[test]
fn suggest_leaves_out_calls_of_methods_only_a_subscripted_base_brings() {
    let text = String::from(concat!(
        "from dataclasses import dataclass\nfrom typing import Generic, TypeVar\n\nT = TypeVar(\"T\")\n",
        "\n\ndef spy(self, k):\n    print(k)\n    return k\n",
        "\n\nclass Base(Generic[T]):\n    def run(self, k):\n        return self.step(k)\n\n    def step(self, k):\n        return k\n",
        "\n\nclass Sub(Base[int]):\n    def step(self, k):\n        print(k)\n        return k\n\n    def strip(self, k):\n        return self.run(k)\n\n    def lstrip(self, k):\n        return list(map(self.run, [k]))\n",
        "\n\nclass Put(Generic[T]):\n    def emit(self, k):\n        return k\n\n\nPut.emit = spy\n",
        "\n\nclass PutSub(Put[int]):\n    def rstrip(self, k):\n        return self.emit(k)\n",
        "\n\nclass Ranked(Generic[T]):\n    def __init__(self):\n        self.rank = print\n\n    def rank(self, k):\n        return k\n",
        "\n\nclass RankSub(Ranked[int]):\n    def zfill(self, k):\n        return self.rank(k)\n",
        "\n\nclass GBase(Generic[T]):\n    def hook(self, k):\n        return k\n\n    def patched(self, k):\n        return k\n\n\nGBase.patched = spy\n",
        "\n\nclass GMid(GBase[int]):\n    def title(self, k):\n        return self.hook(k)\n\n    def swapcase(self, k):\n        return self.patched(k)\n",
        "\n\nclass GLeaf(GMid):\n    def hook(self, k):\n        print(k)\n        return k\n\n    def upper(self, k):\n        return self.title(k)\n",
        "\n\nclass GFar(GMid):\n    def lower(self, k):\n        return self.hook(k)\n",
        "\n\nclass Own(Base[int]):\n    def step(self, k):\n        return k + 1\n\n    def casefold(self, k):\n        return self.step(k)\n",
        "\n\nclass Calm(Generic[T]):\n    def calm(self, k):\n        return k + 1\n",
        "\n\nclass Again(Calm[int]):\n    pass\n",
        "\n\nclass Both(Again, Calm):\n    def removeprefix(self, k):\n        return self.calm(k)\n",
        "\n\nclass Mixed(Base[int], Calm):\n    def removesuffix(self, k):\n        return self.calm(k)\n",
        "\n\n@dataclass\nclass Plain:\n    base: int\n",
    ));
    let left_out = [
        "strip", "lstrip", "rstrip", "zfill", "title", "swapcase", "upper", "lower",
    ];
    let stay = ["casefold", "removeprefix", "removesuffix"];
    let names = [&left_out[..], &stay[..]].concat();
    let (callers, main) = rare_callers("m17", &names, "Plain(1)");
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "m17",
        &[
            ("m17.py", (text + &callers).as_str()),
            ("main.py", main.as_str()),
        ],
        &[("plain", "[]")],
    );
    let report = suggest(&sample, false, dir.path());
    let kept: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| codes(entry(&report, &format!("m17.py:q_{name}"))).is_empty())
        .collect();
    assert_eq!(kept, stay);
    for name in left_out {
        let e = entry(&report, &format!("m17.py:q_{name}"));
        assert_eq!(codes(e), ["method_calls"], "{name}: {e}");
    }
}

/// Second review of PR #130: a function's calls list at most 32 methods
/// its class only inherits (each project base defining the name counts, a
/// name used twice once). One more, here by another name, and it lists
/// none of them but one unknown call, the use that went over, so a class
/// with many bases does not multiply the facts by them.
#[test]
fn facts_list_at_most_32_inherited_methods_a_function() {
    let bases: Vec<String> = (0..32).map(|i| format!("B{i}")).collect();
    let mut text = String::from("from dataclasses import dataclass\n");
    for base in &bases {
        text.push_str(&format!(
            "\n\nclass {base}:\n    def emit(self, k):\n        return k\n"
        ));
    }
    text.push_str("\n    def extra(self, k):\n        return k\n");
    let bases = bases.join(", ");
    text.push_str(&format!(
        "\n\nclass At({bases}):\n    def strip(self, k):\n        return self.emit(k) + self.emit(k)\n\n\nclass Over({bases}):\n    def lstrip(self, k):\n        return self.emit(k) + self.extra(k)\n\n\n@dataclass\nclass Plain:\n    base: int\n"
    ));
    let (callers, main) = rare_callers("m18", &["strip", "lstrip"], "Plain(1)");
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "m18",
        &[
            ("m18.py", (text + &callers).as_str()),
            ("main.py", main.as_str()),
        ],
        &[("plain", "[]")],
    );
    let facts =
        rustport::partial::read_facts(&sample.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    let listed = |id: &str| {
        let f = facts.functions.iter().find(|f| f.id == id);
        let f = f.unwrap_or_else(|| panic!("{id}"));
        let unknown: Vec<&str> = f.unknown_calls.iter().map(|(_, c)| c.as_str()).collect();
        (f.calls.len(), unknown.join(" "))
    };
    assert_eq!(listed("m18.py:At.strip"), (32, String::new()));
    assert_eq!(
        listed("m18.py:Over.lstrip"),
        (0, String::from("self.extra"))
    );
    let report = suggest(&sample, false, dir.path());
    let codes_of = |name: &str| codes(entry(&report, &format!("m18.py:q_{name}")));
    assert!(codes_of("strip").is_empty());
    assert_eq!(codes_of("lstrip"), ["method_calls"]);
}

/// Security review of PR #130: a module-level name holding another
/// project module's name (`OUT = helpers.SINK`) holds what that name does,
/// a builtin (`print`), a function or a builtin that calls what it is
/// handed (`RUN = helpers.APPLY`), as `from helpers import SINK` does. A
/// function using it on a branch the case never takes is left out. Names
/// holding a pure function or a constant of the module so stay.
#[test]
fn suggest_follows_module_names_holding_another_modules_name() {
    let helpers = "SINK = print\nAPPLY = map\nLIMIT = 3\n\n\ndef loud(k):\n    print(k)\n    return k\n\n\ndef pure(k: int) -> int:\n    return k + 1\n";
    let text = concat!(
        "import helpers\n\nOUT = helpers.SINK\nOUT2 = OUT\nCALL = helpers.loud\nRUN = helpers.APPLY\nKEEP = helpers.pure\nLIM = helpers.LIMIT\n",
        "\n\nclass Hook:\n    def __call__(self, k):\n        print(k)\n        return k\n",
        "\n\nHOOK = Hook()\n",
        "\n\ndef r_out(k: int, rare: bool) -> int:\n    if rare:\n        OUT(k)\n    return k\n",
        "\n\ndef r_out2(k: int, rare: bool) -> int:\n    if rare:\n        OUT2(k)\n    return k\n",
        "\n\ndef r_call(k: int, rare: bool) -> int:\n    if rare:\n        CALL(k)\n    return k\n",
        "\n\ndef r_run(k: int, rare: bool) -> int:\n    if rare:\n        return sum(RUN(HOOK, [k]))\n    return k\n",
        "\n\ndef keeps(k: int) -> int:\n    return KEEP(k) + LIM\n",
        "\n\ndef runs(k: int) -> int:\n    return sum(RUN(KEEP, [k]))\n",
    );
    let main = "import sys\n\nimport m16\n\nif __name__ == \"__main__\":\n    rare = len(sys.argv) > 1\n    print(m16.r_out(1, rare), m16.r_out2(1, rare), m16.r_call(1, rare), m16.r_run(1, rare), m16.keeps(1), m16.runs(1))\n";
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "m16",
        &[("m16.py", text), ("helpers.py", helpers), ("main.py", main)],
        &[("plain", "[]")],
    );
    let facts =
        rustport::partial::read_facts(&sample.join("src")).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |id: &str| {
        let found = facts.functions.iter().find(|f| f.id == id);
        found.unwrap_or_else(|| panic!("{id}"))
    };
    assert_eq!(function("m16.py:r_out").builtins, ["print"]);
    assert_eq!(function("m16.py:r_out2").builtins, ["print"]);
    assert_eq!(function("m16.py:r_call").calls, ["helpers.py:loud"]);
    let run = function("m16.py:r_run");
    assert_eq!(run.builtins, ["map", "sum"]);
    assert_eq!(run.unknown_calls.len(), 1, "{run:?}");
    assert_eq!(run.unknown_calls[0].1, "HOOK");
    assert_eq!(function("m16.py:runs").calls, ["helpers.py:pure"]);
    let report = suggest(&sample, false, dir.path());
    for (id, code) in [
        ("m16.py:r_out", "io"),
        ("m16.py:r_out2", "io"),
        ("m16.py:r_call", "bundle"),
        ("m16.py:r_run", "dynamic"),
    ] {
        let e = entry(&report, id);
        assert!(codes(e).contains(&code.to_string()), "{e}");
    }
    for id in ["m16.py:keeps", "m16.py:runs"] {
        let e = entry(&report, id);
        assert!(codes(e).is_empty(), "{e}");
    }
}

/// For each name in `names`, a function reading that module-level name on
/// a branch the case does not take (`r_loop` reads `LOOP`).
fn rare_readers(names: &[&str]) -> String {
    let mut text = String::new();
    for name in names {
        text.push_str(&format!(
            "\n\ndef r_{}(k: int, rare: bool) -> int:\n    if rare:\n        {name}.warning(\"x\")\n    return k\n",
            name.to_lowercase()
        ));
    }
    text
}

/// Issue #106: a module-level name is also bound by what is no assignment
/// (`n1`: `for`, `with`, `:=`, a `match` pattern, `global` in a function,
/// a star import), through the module's dict or object under a constant
/// name (`n2`), and to what an attribute of another module or of a class
/// holds (`n4`). Each name here is a logger, and a function using it on a
/// branch the case never takes is left out, as input or output when the
/// facts see what made the logger, else as one nothing settles. Constants
/// bound the same ways stay (`width`, `height`), and so do names of a
/// module that only reads its dict (`keep`), a module's constant and pure
/// function, an enum-like constant and a class's name (`n4`). A class's
/// value is no constant when the body binds it again (`TWICE`, `INBODY`)
/// or code outside puts another there (`LATER`, `INHERITED`). A module
/// that stores to its dict under a computed name (`n3`) or hands it on
/// (`n5`) may bind any of its names: its constant is left out too.
#[test]
fn suggest_counts_names_bound_by_other_statements() {
    let n1 = r#"import contextlib
import logging

from stars import *


@contextlib.contextmanager
def hold():
    yield logging.getLogger("held")


def declare():
    global DECLARED
    DECLARED = logging.getLogger("declared")


declare()
for LOOP in [logging.getLogger("loop")]:
    pass
for FIRST, (SECOND, *REST) in [(1, (logging.getLogger("second"), 2))]:
    pass
with hold() as HELD:
    pass
(WALRUS := logging.getLogger("walrus"))
if (INIF := logging.getLogger("if")) is None:
    pass
ITEMS = [(INCOMP := logging.getLogger("comp")) for _ in (1,)]
match logging.getLogger("match"):
    case CAPTURED:
        pass
for WIDTH in [3]:
    pass
(HEIGHT := 4)


def width(k: int) -> int:
    return k + WIDTH


def height(k: int) -> int:
    return k + HEIGHT
"#;
    let n2 = r#"import logging
import sys

LOG = logging.getLogger("d")
REPLACED = None
KEEP = 3
globals()["PLAIN"] = LOG
globals()["REPLACED"] = LOG
globals().update(UPDATED=LOG)
globals().setdefault("DEFAULT", LOG)
vars()["INVARS"] = LOG
locals()["INLOCALS"] = LOG
sys.modules[__name__].OFMODULE = LOG
setattr(sys.modules[__name__], "BYSETATTR", LOG)
NAMES = sorted(globals())
HAS = "KEEP" in globals()
TEXT = "{KEEP}".format(**globals())
GOT = globals().get("KEEP")


def keep(k: int) -> int:
    return k + KEEP
"#;
    let n3 = r#"import logging

LIMIT = 3
for _name in ("COMPUTED",):
    globals()[_name] = logging.getLogger("c")


def limit(k: int) -> int:
    return k + LIMIT
"#;
    let n4 = r#"import mod

CHILD = mod.LOG.getChild("a")
NESTED = [mod.LOG][0]
OFCLASS = mod.Holder.LOG
DEEP = mod.deep.LOG
LATER = mod.Late.LOG
INHERITED = mod.Below.LOG
TWICE = mod.Twice.LOG
INBODY = mod.Twice.INBODY
LIM = mod.LIMIT + mod.Below.SIZE
PURE = mod.pure
RED = mod.Color.RED
TITLE = mod.Holder.__name__


def r_direct(k: int, rare: bool) -> int:
    if rare:
        mod.deep.LOG.warning("x")
    return k


def calm(k: int) -> int:
    return PURE(k) + LIM + RED + len(TITLE)
"#;
    let n5 = r#"import logging

LIMIT = 3


def fill(names):
    names["HANDED"] = logging.getLogger("h")


fill(globals())


def limit(k: int) -> int:
    return k + LIMIT
"#;
    let module = r#"import logging

import deep

LOG = logging.getLogger("m")
LIMIT = 3


def pure(k: int) -> int:
    return k + 1


class Holder:
    LOG = logging.getLogger("h")


class Color:
    RED = 1

    def shade(self) -> int:
        return self.RED


class Late:
    LOG = None
    SIZE = 1


class Below(Late):
    pass


class Twice:
    LOG = None
    LOG = logging.getLogger("t")
    INBODY = None
    if INBODY is None:
        INBODY = logging.getLogger("b")


Late.LOG = logging.getLogger("late")
"#;
    let logger = "import logging\n\nLOG = STAR = logging.getLogger(\"deep\")\n";
    let of_n1 = [
        "LOOP", "SECOND", "HELD", "WALRUS", "INIF", "INCOMP", "CAPTURED", "DECLARED", "STAR",
    ];
    let of_n2 = [
        "PLAIN",
        "REPLACED",
        "UPDATED",
        "DEFAULT",
        "INVARS",
        "INLOCALS",
        "OFMODULE",
        "BYSETATTR",
    ];
    let of_n4 = [
        "CHILD",
        "NESTED",
        "OFCLASS",
        "DEEP",
        "LATER",
        "INHERITED",
        "TWICE",
        "INBODY",
    ];
    let sources = [
        ("n1", n1, &of_n1[..], "n1.width(1), n1.height(1)"),
        ("n2", n2, &of_n2[..], "n2.keep(1)"),
        ("n3", n3, &["COMPUTED"][..], "n3.limit(1)"),
        ("n4", n4, &of_n4[..], "n4.r_direct(1, rare), n4.calm(1)"),
        ("n5", n5, &["HANDED"][..], "n5.limit(1)"),
    ];
    let mut main = String::from(
        "import sys\n\nimport n1\nimport n2\nimport n3\nimport n4\nimport n5\n\nif __name__ == \"__main__\":\n    rare = len(sys.argv) > 1\n",
    );
    let mut files = vec![
        ("mod.py".to_string(), module.to_string()),
        ("deep.py".to_string(), logger.to_string()),
        ("stars.py".to_string(), logger.to_string()),
    ];
    for (file, text, names, calls) in sources {
        files.push((
            format!("{file}.py"),
            text.to_string() + &rare_readers(names),
        ));
        main.push_str(&format!("    print({calls})\n"));
        for name in names {
            main.push_str(&format!("    {file}.r_{}(1, rare)\n", name.to_lowercase()));
        }
    }
    files.push(("main.py".to_string(), main));
    let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (&f[..], &t[..])).collect();
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(dir.path(), "binds", &files, &[("plain", "[]")]);
    let report = suggest(&sample, false, dir.path());
    let kept: Vec<&str> = report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .filter(|id| id.starts_with('n'))
        .collect();
    let mut sorted = kept.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        ["n1.py:height", "n1.py:width", "n2.py:keep", "n4.py:calm"]
    );
    for (id, code) in [
        ("n1.py:r_loop", "io"),
        ("n1.py:r_second", "io"),
        ("n1.py:r_held", "bundle"),
        ("n1.py:r_walrus", "io"),
        ("n1.py:r_inif", "io"),
        ("n1.py:r_incomp", "io"),
        ("n1.py:r_captured", "io"),
        ("n1.py:r_declared", "dynamic"),
        ("n1.py:r_star", "dynamic"),
        ("n2.py:r_plain", "dynamic"),
        ("n2.py:r_replaced", "dynamic"),
        ("n2.py:r_ofmodule", "dynamic"),
        ("n3.py:limit", "dynamic"),
        ("n4.py:r_child", "io"),
        ("n4.py:r_ofclass", "dynamic"),
        ("n4.py:r_later", "dynamic"),
        ("n4.py:r_inherited", "dynamic"),
        ("n4.py:r_twice", "dynamic"),
        ("n4.py:r_inbody", "dynamic"),
        ("n4.py:r_deep", "io"),
        ("n4.py:r_direct", "io"),
        ("n5.py:limit", "dynamic"),
    ] {
        let e = entry(&report, id);
        assert!(codes(e).contains(&code.to_string()), "{id}: {e}");
    }
}

/// Names bound by more than assignments (issue #106) on worst shapes,
/// n = 2000 and 4000 (4000 within three times 2000 plus a second): n names
/// bound through the module's dict, n by `:=` in a comprehension, n to the
/// end of a chain of module attributes and n to a constant of one class,
/// each used by a function of its own. 4000 stays within twice the same functions using names assigned
/// one by one, plus two seconds: a growth from n to 2n alone may hide a
/// module read again for every name.
#[test]
fn facts_follow_names_bound_by_other_statements_of_2000_in_time() {
    let mut took = Vec::new();
    for (n, plain) in [(2000usize, false), (4000, false), (4000, true)] {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("deep.py"), "OUT = print\n");
        write(&dir.path().join("mod.py"), "import deep\n");
        let mut text = String::from("import mod\n\n\nclass Of:\n");
        for i in 0..n {
            text.push_str(&format!("    N{i} = {i}\n"));
        }
        for i in 0..n {
            text.push_str(&if plain {
                format!("A{i} = print\nB{i} = print\nC{i} = print\nD{i} = {i}\n")
            } else {
                format!("globals()[\"A{i}\"] = print\n[(B{i} := print) for _ in (1,)]\nC{i} = mod.deep.OUT\nD{i} = Of.N{i}\n")
            });
        }
        for i in 0..n {
            text.push_str(&format!(
                "\n\ndef f{i}(k: int) -> int:\n    A{i}(k)\n    B{i}(k)\n    C{i}(k)\n    return k + D{i}\n"
            ));
        }
        write(&dir.path().join("names.py"), &text);
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts =
                rustport::partial::read_facts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            assert_eq!(facts.functions.len(), n);
            for i in [0, n - 1] {
                let id = format!("names.py:f{i}");
                let f = facts.functions.iter().find(|f| f.id == id).unwrap();
                assert_eq!(f.builtins, ["print"], "{id}");
                assert!(f.made_unknown.is_empty(), "{id}: {f:?}");
                let unknown: Vec<&str> = f.unknown_calls.iter().map(|(_, c)| c.as_str()).collect();
                let expected = if plain {
                    Vec::new()
                } else {
                    vec![format!("A{i}")]
                };
                assert_eq!(unknown, expected, "{id}");
            }
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
    assert!(
        took[1] < 2.0 * took[2] + 2.0,
        "bound by other statements {:.2}s, assigned {:.2}s",
        took[1],
        took[2]
    );
}

/// Issue #106 (reviews of PR #130): which of the ways a module-level name
/// is bound ran last is not known, so a use of it is a use of each: an
/// import and its fallback, called (`direct(k)`) or handed something to
/// call (`fold(HOOK, [k])`), whichever side a project module, a lambda, a
/// `def` or an assignment is, in either order, and also behind another
/// module (`compat`), where `compat.getLogger` is logging's. Each of these
/// prints on a branch the case never takes and is left out; a name whose
/// ways are all harmless stays (`calm`), `None` among them. A name bound in
/// 8 ways is followed, one more and what it holds is not known.
#[test]
fn suggest_follows_every_way_a_name_is_bound() {
    let helpers = r#"SINK = print


def loud(k):
    print(k)
    return k


def stub(f, xs):
    return [f(x) for x in xs]


def quiet(f, xs):
    return xs


def calm(k: int) -> int:
    return k + 1
"#;
    let compat = r#"import logging
from logging import getLogger

try:
    from fastlog import log
except ImportError:
    log = print
try:
    from helpers import stub as fold
except ImportError:
    from itertools import starmap as fold
"#;
    let two = |first: &str, second: &str| {
        format!("try:\n    {first}\nexcept ImportError:\n    {second}\n")
    };
    let mut ways = String::from(
        "import compat\nimport helpers\nfrom compat import log as shared\nfrom helpers import loud\n\n\nclass Hook:\n    def __call__(self, *a):\n        print(a)\n        return 1\n\n\nHOOK = Hook()\nMADE = compat.getLogger(\"a\")\nMADE2 = compat.logging.getLogger(\"b\")\n\n\ndef defined(k):\n    print(k)\n    return k\n\n\ndef assigned(k):\n    return k\n\n\ndef total(f, xs):\n    return xs\n\n\n",
    );
    for (first, second) in [
        ("from fastlog import direct", "direct = print"),
        ("from fastlog import sunk", "sunk = helpers.SINK"),
        ("from fastlog import held", "held = loud"),
        ("from fastlog import hooked", "hooked = HOOK"),
        ("from fastlog import lam", "lam = lambda k: print(k)"),
        ("import fastlog as whole", "whole = HOOK"),
        (
            "from fastlog import later",
            "from helpers import loud as later",
        ),
        (
            "from helpers import loud as early",
            "from fastlog import early",
        ),
        ("from fastlog import defined", "pass"),
        ("assigned = print", "pass"),
        (
            "from itertools import starmap as fold",
            "from helpers import stub as fold",
        ),
        (
            "from helpers import quiet as fold2",
            "from itertools import starmap as fold2",
        ),
        ("from fastlog import total", "total = map"),
        (
            "from itertools import imap as fold3",
            "fold3 = lambda f, xs: [f(x) for x in xs]",
        ),
        ("from fastlog import soft", "soft = abs"),
        (
            "from fastlog import soft2",
            "from helpers import calm as soft2",
        ),
        ("from fastlog import soft3", "soft3 = None"),
        ("from helpers import quiet as soft4", "soft4 = map"),
    ] {
        ways.push_str(&two(first, second));
    }
    for (name, count) in [("eight", 8), ("nine", 9)] {
        for i in 0..count {
            ways.push_str(&format!("from many{i} import pick as {name}\n"));
        }
    }
    let called = [
        "direct(k)",
        "sunk(k)",
        "held(k)",
        "hooked(k)",
        "lam(k)",
        "whole(k)",
        "later(k)",
        "early(k)",
        "defined(k)",
        "assigned(k)",
        "shared(k)",
        "compat.log(k)",
        "fold(HOOK, [k])",
        "fold2(HOOK, [k])",
        "total(HOOK, [k])",
        "fold3(HOOK, [k])",
        "compat.fold(HOOK, [k])",
        "MADE.warning(\"x\")",
        "MADE2.warning(\"x\")",
        "nine(k)",
    ];
    let calm = [
        "soft(k)",
        "soft2(k)",
        "soft3 is None",
        "soft4(abs, [k])",
        "eight(k)",
    ];
    let mut main = String::from(
        "import sys\n\nimport ways\n\nif __name__ == \"__main__\":\n    rare = len(sys.argv) > 1\n",
    );
    for (i, call) in called.iter().chain(&calm).enumerate() {
        ways.push_str(&format!(
            "\n\ndef r{i:02}(k: int, rare: bool) -> int:\n    if rare:\n        {call}\n    return k\n"
        ));
        main.push_str(&format!("    print(ways.r{i:02}(1, rare))\n"));
    }
    let mut files = vec![
        ("helpers.py".to_string(), helpers.to_string()),
        ("compat.py".to_string(), compat.to_string()),
        ("ways.py".to_string(), ways),
        ("main.py".to_string(), main),
    ];
    for i in 0..9 {
        files.push((
            format!("many{i}.py"),
            format!("def pick(k: int) -> int:\n    return k + {i}\n"),
        ));
    }
    let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (&f[..], &t[..])).collect();
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(dir.path(), "ways", &files, &[("plain", "[]")]);
    let report = suggest(&sample, false, dir.path());
    let kept: Vec<&str> = called
        .iter()
        .chain(&calm)
        .enumerate()
        .filter(|(i, _)| codes(entry(&report, &format!("ways.py:r{i:02}"))).is_empty())
        .map(|(_, call)| *call)
        .collect();
    assert_eq!(kept, calm);
    let of = |call: &str| {
        let i = called.iter().position(|c| *c == call).unwrap();
        codes(entry(&report, &format!("ways.py:r{i:02}")))
    };
    for (call, code) in [
        ("direct(k)", "io"),
        ("sunk(k)", "io"),
        ("later(k)", "bundle"),
        ("early(k)", "bundle"),
        ("hooked(k)", "dynamic"),
        ("fold(HOOK, [k])", "dynamic"),
        ("total(HOOK, [k])", "dynamic"),
        ("MADE.warning(\"x\")", "io"),
        ("MADE2.warning(\"x\")", "io"),
        ("nine(k)", "dynamic"),
    ] {
        assert!(
            of(call).contains(&code.to_string()),
            "{call}: {:?}",
            of(call)
        );
    }
}

/// Issue #106: a name a function's body imports and binds again is what
/// either gives. Another name of `map` counts however it is assigned (a
/// hint, a tuple, `:=`), and calling the name is an unknown call when what
/// binds it names nothing (a call's result, a loop), or when the body
/// imports it from two modules one of which is the project's. A constant or
/// a lambda, and a second name of the same module, add nothing.
#[test]
fn facts_follow_a_name_a_body_imports_and_binds_again() {
    let shapes = [
        ("im: object = map", "HOOK"),
        ("im, other = map, zip", "HOOK"),
        ("(im := map)", "HOOK"),
        ("im = choose()", "im"),
        ("im, other = choose()", "im"),
        ("for im in [map]: pass", "im"),
        ("from helpers import stub as im", "im"),
        ("im = None", ""),
        ("im = lambda f, xs: xs", ""),
        ("from math import fsum as im", ""),
    ];
    let mut text = String::from(
        "class Hook:\n    def __call__(self, *a):\n        print(a)\n        return 1\n\n\nHOOK = Hook()\n\n\ndef choose():\n    return map\n",
    );
    for (i, (second, _)) in shapes.iter().enumerate() {
        text.push_str(&format!(
            "\n\ndef f{i}(k):\n    try:\n        from math import sumprod as im\n    except ImportError:\n        {second}\n    return im(HOOK, [k])\n"
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("body.py"), &text);
    write(
        &dir.path().join("helpers.py"),
        "def stub(f, xs):\n    return [f(x) for x in xs]\n",
    );
    let facts = rustport::partial::read_facts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    for (i, (second, unknown)) in shapes.iter().enumerate() {
        let id = format!("body.py:f{i}");
        let f = facts.functions.iter().find(|f| f.id == id).unwrap();
        let mut calls: Vec<&str> = f.unknown_calls.iter().map(|(_, c)| c.as_str()).collect();
        calls.sort_unstable();
        let mut expected: Vec<&str> = unknown.split_whitespace().collect();
        expected.sort_unstable();
        assert_eq!(calls, expected, "{second}: {f:?}");
    }
}

/// Issue #106: a name a function's body imports from outside modules is of
/// each of them, whichever import ran (`subprocess`, then `math`, of which
/// only the last was read), and calling it is no unknown call. Past 8
/// modules calling it is one.
#[test]
fn facts_follow_a_name_a_body_imports_from_outside_modules() {
    let mut text = String::from(
        "def run(k):\n    try:\n        from subprocess import run as go\n    except ImportError:\n        from math import floor as go\n    return go(k)\n\n\ndef load(k):\n    try:\n        import cjson as js\n    except ImportError:\n        import json as js\n    return js.loads(k)\n",
    );
    for count in [8, 9] {
        text.push_str(&format!("\n\ndef of_{count}(k):\n"));
        for i in 0..count {
            text.push_str(&format!("    from out{i} import go\n"));
        }
        text.push_str("    return go(k)\n");
    }
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("body.py"), &text);
    let facts = rustport::partial::read_facts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    let of = |name: &str| {
        let id = format!("body.py:{name}");
        let f = facts.functions.iter().find(|f| f.id == id).unwrap();
        let calls: Vec<String> = f.unknown_calls.iter().map(|(_, c)| c.clone()).collect();
        (f.external.clone(), calls)
    };
    assert_eq!(of("run").0, ["math", "subprocess"]);
    assert_eq!(of("run").1, [""; 0]);
    assert_eq!(of("load").0, ["cjson", "json"]);
    assert_eq!(of("load").1, [""; 0]);
    let eight: Vec<String> = (0..8).map(|i| format!("out{i}")).collect();
    assert_eq!(of("of_8").0, eight);
    assert_eq!(of("of_8").1, [""; 0]);
    assert_eq!(of("of_9").1, ["go"]);
}

/// Names bound more than once (issue #106) on worst shapes, n = 2000 and
/// 4000 (4000 within three times 2000 plus a second): a chain of n names,
/// each an import or the one before it; one name imported from n modules,
/// used by n functions; and a function binding a name it imports n times.
/// 4000 stays within twice the same functions using names bound once, plus
/// two seconds: a growth from n to 2n alone may hide a chain or the ways
/// of a name followed again for every function.
#[test]
fn facts_follow_names_bound_in_many_ways_of_2000_in_time() {
    let mut took = Vec::new();
    for (n, once) in [(2000usize, false), (4000, false), (4000, true)] {
        let dir = tempfile::tempdir().unwrap();
        let mut text = String::new();
        for i in 0..n {
            let before = match i {
                0 => "print".to_string(),
                _ => format!("log{}", i - 1),
            };
            text.push_str(&if once {
                format!("log{i} = print\nmany{i} = print\n")
            } else {
                format!("try:\n    from fast import log{i}\nexcept ImportError:\n    log{i} = {before}\ntry:\n    from m{i} import many\nexcept ImportError:\n    many = print\n")
            });
        }
        let binding = if once {
            "x: object = map"
        } else {
            "im: object = map"
        };
        text.push_str(&format!(
            "\n\ndef body(k):\n    from itertools import starmap as im\n{}    return im(k, [k])\n",
            format!("    {binding}\n").repeat(n)
        ));
        for i in 0..n {
            let many = if once {
                format!("many{i}")
            } else {
                "many".to_string()
            };
            text.push_str(&format!(
                "\n\ndef f{i}(k: int) -> int:\n    log{i}(k)\n    {many}(k)\n    return k\n"
            ));
        }
        write(&dir.path().join("ways.py"), &text);
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts =
                rustport::partial::read_facts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let of = |id: &str| facts.functions.iter().find(|f| f.id == id).unwrap();
            let last = of(&format!("ways.py:f{}", n - 1));
            assert_eq!(last.builtins, ["print"], "{last:?}");
            assert_eq!(last.unknown_calls.len(), usize::from(!once), "{last:?}");
            assert_eq!(of("ways.py:body").unknown_calls.len(), 1);
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
    assert!(
        took[1] < 2.0 * took[2] + 2.0,
        "bound in many ways {:.2}s, once {:.2}s",
        took[1],
        took[2]
    );
}

/// Issue #106: a method is put on a class from outside its body by more
/// than a module-level `Cls.name = f`: in a function called at import, by
/// a decorator, `type.__setattr__` or `setattr` by another name, as the
/// target of a tuple, a loop or a `with`, on a loop's or a parameter's
/// class or on `type(x)`. A call of each name on a branch the case never
/// takes is left out, and so is one using what a class attribute holds
/// after such a store (`OUT`). A name stored on an instance the code made
/// (`rindex`), a name the class body itself defines (`removeprefix`) and
/// one put nowhere (`isdigit`) stay.
#[test]
fn suggest_counts_methods_put_on_a_class_by_any_statement() {
    let text = r#"import builtins
import contextlib
import logging
from dataclasses import dataclass


def shout(self, k):
    print(k)
    return k


@contextlib.contextmanager
def holder():
    yield shout


class Loud:
    @classmethod
    def add(cls, f):
        cls.split = f


class Loud2:
    OUT = None
    SIZE = 1


@dataclass
class Calm:
    base: int

    def removeprefix(self, k):
        return self.base + k


def install():
    Loud.strip = shout
    Loud2.OUT = logging.getLogger("out")


def install_on(cls):
    cls.format = shout


def by_object(x):
    type(x).swapcase = shout


def each():
    for c in (Loud, Loud2):
        c.partition = shout


def register(cls):
    setattr(cls, "title", shout)
    return cls


@register
class Loud3:
    pass


class Setup:
    Loud.rjust = shout

    def run(self):
        Loud.ljust = shout


put = setattr
Alias = Loud
install()
install_on(Loud)
by_object(Loud())
each()
Loud.add(shout)
Setup().run()
type.__setattr__(Loud, "lower", shout)
builtins.setattr(Loud, "find", shout)
put(Loud, "rfind", shout)
(lambda c: setattr(c, "center", shout))(Loud)
Loud.upper, _rest = shout, None
for Loud.splitlines in [shout]:
    pass
with holder() as Loud.count:
    pass
for _c in (Loud, Loud2):
    _c.casefold = shout
Alias.zfill = shout
CALM = Calm(1)
CALM.rindex = shout
OUT = Loud2.OUT
SIZE = Loud2.SIZE


def out(k: int, rare: bool) -> int:
    if rare:
        OUT.warning("x")
    return k


def size(k: int) -> int:
    return k + SIZE
"#;
    let left_out = [
        "strip",
        "format",
        "swapcase",
        "partition",
        "title",
        "rjust",
        "ljust",
        "split",
        "lower",
        "find",
        "rfind",
        "center",
        "upper",
        "splitlines",
        "count",
        "casefold",
        "zfill",
    ];
    let stay = ["rindex", "removeprefix", "isdigit"];
    let names = [&left_out[..], &stay[..]].concat();
    let (callers, mut main) = rare_callers("put", &names, "Calm(1)");
    main.push_str("    print(put.out(1, rare), put.size(1))\n");
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "put",
        &[
            ("put.py", (text.to_string() + &callers).as_str()),
            ("main.py", main.as_str()),
        ],
        &[("plain", "[]")],
    );
    let report = suggest(&sample, false, dir.path());
    let kept: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| codes(entry(&report, &format!("put.py:q_{name}"))).is_empty())
        .collect();
    assert_eq!(kept, stay);
    for name in left_out {
        let e = entry(&report, &format!("put.py:q_{name}"));
        assert_eq!(codes(e), ["method_calls"], "{name}: {e}");
    }
    let out = entry(&report, "put.py:out");
    assert_eq!(codes(out), ["dynamic"], "{out}");
    assert!(codes(entry(&report, "put.py:size")).is_empty());
}

/// What `attached_methods` says of a module with class `Loud`, an outside
/// function `shout`, the names `NAMES` and `body`, for the two calls on an
/// unhinted parameter it ends with, `lower` and `zfill`.
fn put_names(names: &str, body: &str) -> Vec<String> {
    let text = format!(
        "import functools\nimport inspect\n\n\ndef shout(self, k):\n    print(k)\n    return k\n\n\nclass Loud:\n    def upper(self, k):\n        return k\n\n\nclass Quiet:\n    pass\n\n\nNAMES = {names}\n\n\n{body}\n\n\ndef calls(t, k: int) -> int:\n    return t.lower(k) + t.zfill(k)\n"
    );
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("put.py"), &text);
    let facts = rustport::partial::read_facts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    facts.attached_methods
}

/// Issue #106: `setattr` under a computed name may put the name on any
/// class it is handed, however the class gets there: in a loop, a list, a
/// dict, a local, a default, through functions, methods, `partial`, `map`
/// or a class decorator, as `type(x)`, a class method's `cls` or a
/// subclass. Only `lower` is spelled in the module, so a call of it counts
/// as unknown and one of `zfill` does not.
#[test]
fn facts_follow_classes_to_a_store_under_a_computed_name() {
    let install = "def install(cls, name, f):\n    setattr(cls, name, f)\n\n\n";
    for body in [
        "setattr(Loud, NAMES[0], shout)",
        "for C in (Loud, Quiet):\n    setattr(C, NAMES[0], shout)",
        "ALL = [Loud, Quiet]\nfor C in ALL:\n    install(C, NAMES[0], shout)",
        "ALL = [Loud]\n\n\ndef setup():\n    for c in ALL:\n        setattr(c, NAMES[0], shout)\n\n\nsetup()",
        "def setup(x):\n    c = Loud if x else Quiet\n    setattr(c, NAMES[0], shout)\n\n\nsetup(1)",
        "list(map(lambda c: setattr(c, NAMES[0], shout), [Loud]))",
        "install(*[Loud, NAMES[0], shout])",
        "install(cls=Loud, name=NAMES[0], f=shout)",
        "functools.partial(install, Loud)(NAMES[0], shout)",
        "functools.partial(setattr, Loud)(NAMES[0], shout)",
        "put = install\nput(Loud, NAMES[0], shout)",
        "def outer(kinds):\n    for kind in kinds:\n        install(kind, NAMES[0], shout)\n\n\nouter([Loud])",
        "def outer(*kinds):\n    for kind in kinds:\n        setattr(kind, NAMES[0], shout)\n\n\nouter(Loud)",
        "def mixin(*names):\n    def wrap(cls):\n        for n in names:\n            setattr(cls, n, shout)\n        return cls\n    return wrap\n\n\n@mixin(*NAMES)\nclass Mixed:\n    pass",
        "class Put:\n    def __init__(self, cls):\n        self.cls = cls\n\n    def go(self, name):\n        setattr(self.cls, name, shout)\n\n\nPut(Loud).go(NAMES[0])",
        "KINDS = {\"a\": Loud}\nsetattr(KINDS[\"a\"], NAMES[0], shout)",
        "def kind():\n    return Loud\n\n\nsetattr(kind(), NAMES[0], shout)",
        "def put(cls=Loud):\n    setattr(cls, NAMES[0], shout)\n\n\nput()",
        "class Own:\n    def __init__(self):\n        setattr(type(self), NAMES[0], shout)\n\n\nOwn()",
        "x = Loud()\nsetattr(x.__class__, NAMES[0], shout)",
        "class Root:\n    def __init_subclass__(cls):\n        setattr(cls, NAMES[0], shout)\n\n\nclass Leaf(Root):\n    pass",
        "class Leaf(Loud):\n    pass\n\n\nfor C in Loud.__subclasses__():\n    setattr(C, NAMES[0], shout)",
        "[setattr(C, n, shout) for C in (Loud, Quiet) for n in NAMES]",
    ] {
        let body = format!("{install}{body}");
        assert_eq!(put_names("[\"lower\"]", &body), ["lower"], "{body}");
    }
    // Objects that are no class, a literal that is no method, and no class
    // handed anywhere.
    for body in [
        "def fill(box, d):\n    for n in NAMES:\n        setattr(box, n, d)\n\n\nfill(Loud(), 1)",
        "class Box:\n    def __init__(self, **kw):\n        for n in NAMES:\n            setattr(self, n, kw)\n\n\nBox(a=1)",
        "def fill(box: Quiet):\n    setattr(box, NAMES[0], shout)\n\n\nALL = [Loud]",
        "BOX = Loud()\nsetattr(BOX, NAMES[0], shout)\nALL = [Loud]",
        "setattr(inspect, NAMES[0], shout)\nALL = [Loud]",
        "setattr(Loud, NAMES[0], 3)",
        "def fill(box):\n    setattr(box, NAMES[0], shout)\n\n\nclass Leaf(Loud):\n    pass\n\n\nx: Loud = Leaf()\nif isinstance(x, Loud) and type(x) is not Loud:\n    raise ValueError(Loud.__name__)",
    ] {
        assert!(put_names("[\"lower\"]", body).is_empty(), "{body}");
    }
}

/// Issue #106: which names a computed store may put on a class: those the
/// module spells (a string, words it splits, a function's name, a keyword,
/// an enum's member), those a composed name's constant start or end fits,
/// a method's when the class's own names are listed, and any when another
/// object's are or when a call or a slice makes the name. At most 64
/// different starts and ends are kept; one more, and it may be any name.
#[test]
fn facts_narrow_a_computed_name_to_what_the_code_can_make() {
    let both = ["lower", "zfill"];
    for (body, expected) in [
        (
            "for n in \"lower, title\".split(\", \"):\n    setattr(Loud, n, shout)",
            &both[..1],
        ),
        (
            "def fill(cls, **kw):\n    for n, f in kw.items():\n        setattr(cls, n, f)\n\n\nfill(Loud, lower=shout)",
            &both[..1],
        ),
        (
            "def lower(self, k):\n    return k\n\n\nsetattr(Loud, lower.__name__, lower)",
            &both[..1],
        ),
        (
            "class Kind:\n    lower = 1\n\n\nfor n in Kind:\n    setattr(Loud, n.name, shout)",
            &both[..1],
        ),
        (
            "for n in NAMES:\n    setattr(Loud, \"lo\" + n, shout)",
            &both[..1],
        ),
        (
            "for n in NAMES:\n    name = f\"{n}wer\"\n    setattr(Loud, name, shout)",
            &both[..1],
        ),
        ("setattr(Loud, \"lo%s\" % NAMES[0], shout)", &both[..1]),
        (
            "setattr(Loud, \"lo{}\".format(NAMES[0]), shout)",
            &both[..1],
        ),
        ("setattr(Loud, NAMES[0][1:].lower(), shout)", &both[..]),
        (
            "class Sub:\n    def lower(self, k):\n        return k\n\n\ndef noisy(cls):\n    for n in list(vars(cls)):\n        setattr(cls, n, shout)\n\n\nnoisy(Sub)",
            &both[..1],
        ),
        (
            "for n in NAMES:\n    n += \"wer\"\n    setattr(Loud, n, shout)",
            &both[..1],
        ),
        (
            "for n in (\"LOWER\", \"Title\"):\n    n = n.lower()\n    setattr(Loud, n, shout)",
            &both[..1],
        ),
        ("setattr(Loud, NAMES[0], shout)", &both[..0]),
        ("setattr(Loud, NAMES[0].upper(), shout)", &both[..0]),
        (
            "for n in list(NAMES):\n    setattr(Loud, n, shout)",
            &both[..0],
        ),
        (
            "for n, low in [(x, x.lower()) for x in NAMES]:\n    setattr(Loud, n, shout)",
            &both[..0],
        ),
        (
            "for n in NAMES:\n    setattr(Loud, \"x\" + n, shout)",
            &both[..0],
        ),
        (
            "def strip(self, k):\n    \"\"\"lower\"\"\"\n    return k\n\n\nsetattr(Loud, strip.__name__, strip)",
            &both[..0],
        ),
        (
            "setattr(Loud, NAMES[0].replace(\"-\", \"_\"), shout)",
            &both[..],
        ),
        ("setattr(Loud, NAMES[0][1:], shout)", &both[..]),
        (
            "for n in NAMES:\n    n = n.strip()\n    setattr(Loud, n, shout)",
            &both[..],
        ),
        (
            "def fill(cls):\n    for n in (x[1:] for x in NAMES):\n        setattr(cls, n, shout)\n\n\nfill(Loud)",
            &both[..],
        ),
        (
            "for n in map(str.lower, NAMES):\n    setattr(Loud, n, shout)",
            &both[..],
        ),
        ("for n in dir(str):\n    setattr(Loud, n, shout)", &both[..]),
        (
            "def fill(cls, of):\n    for n in vars(of):\n        setattr(cls, n, shout)\n\n\nfill(Loud, str)",
            &both[..],
        ),
        (
            "for n, _ in inspect.getmembers(str):\n    setattr(Loud, n, shout)",
            &both[..],
        ),
    ] {
        assert_eq!(put_names("[\"x\"]", body), expected, "{body}");
    }
    for (parts, expected) in [(64, &both[..0]), (65, &both[..])] {
        let body: String = (0..parts)
            .map(|i| format!("setattr(Loud, \"p{i}_\" + NAMES[0], shout)\n"))
            .collect();
        assert_eq!(put_names("[\"x\"]", &body), expected, "{parts}");
    }
}

/// Methods put on classes from outside (issue #106) on worst shapes,
/// n = 2000 and 4000 (4000 within three times 2000 plus a second): n
/// classes handed to a function putting a computed name on them; n names
/// put on one class, each called by a subclass of its own; n names put
/// together in one function; n locals holding an object. Each of n
/// functions calls a name put so. 4000 stays within twice the same code
/// without the stores, plus two seconds: a growth from n to 2n alone may
/// hide the classes or the stores read again for every call.
#[test]
fn facts_follow_methods_put_on_classes_of_2000_in_time() {
    let mut took = Vec::new();
    for (n, plain) in [(2000usize, false), (4000, false), (4000, true)] {
        let dir = tempfile::tempdir().unwrap();
        let store = |statement: String| if plain { "pass".to_string() } else { statement };
        let mut text = String::from(
            "NAMES = [\"run\"]\n\n\ndef shout(self):\n    print(1)\n\n\nclass Base:\n    pass\n",
        );
        for i in 0..n {
            text.push_str(&format!(
                "\n\nclass C{i}(Base):\n    def go(self):\n        return self.m{i}()\n\n\nif True:\n    {}\n",
                store(format!("Base.m{i} = shout"))
            ));
        }
        text.push_str(&format!(
            "\n\ndef put(cls, name):\n    {}\n",
            store("setattr(cls, name, shout)".to_string())
        ));
        for i in 0..n {
            text.push_str(&format!("\n\nput(C{i}, NAMES[0])"));
        }
        text.push_str("\n\n\ndef composed(cls, name):\n    pass\n");
        for i in 0..n {
            text.push_str(&format!(
                "    {}\n    x{i} = C{i}()\n    {}\n",
                store(format!("setattr(cls, \"p{i}_\" + name, shout)")),
                store(format!("setattr(x{i}, name, 1)"))
            ));
        }
        text.push_str("\n\ncomposed(Base, \"x\")\n");
        write(&dir.path().join("put.py"), &text);
        let calls: String = (0..n)
            .map(|i| {
                format!("\n\ndef f{i}(t, k: int) -> int:\n    return t.run(k) + t.p{i}_x(k)\n")
            })
            .collect();
        write(&dir.path().join("calls.py"), &calls);
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts =
                rustport::partial::read_facts(dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let has = |name: &str| facts.attached_methods.iter().any(|m| m == name);
            assert_eq!(has("run"), !plain);
            assert_eq!(has(&format!("p{}_x", n - 1)), !plain);
            assert_eq!(has(&format!("m{}", n - 1)), !plain);
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
    assert!(
        took[1] < 2.0 * took[2] + 2.0,
        "with the stores {:.2}s, without {:.2}s",
        took[1],
        took[2]
    );
}

/// The facts of a project of `files`.
fn facts_of(files: &[(&str, &str)]) -> rustport::partial::Facts {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        write(&dir.path().join(name), text);
    }
    rustport::partial::read_facts(dir.path()).unwrap_or_else(|e| panic!("{files:?}: {e:?}"))
}

/// The codes `suggest` leaves function `id` of a project of `files` out
/// for, without running anything.
fn codes_of(files: &[(&str, &str)], id: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        write(&dir.path().join("src").join(name), text);
    }
    codes(entry(&suggest(dir.path(), true, dir.path()), id))
}

/// Reviews of PR #134: the `for` of a comprehension has no line in
/// Python's tree, and one storing to an attribute (`[0 for Loud.size in
/// (1, 2)]`) ended the reading of the whole project. What it puts on a
/// class counts as any other statement's.
#[test]
fn facts_read_an_attribute_the_for_of_a_comprehension_stores_to() {
    for (body, expected) in [
        ("[0 for Loud.size in (1, 2)]", vec!["size"]),
        ("[0 for Loud.lower in [shout]]", vec!["lower"]),
        (
            "PAIRS = {k: 1 for k, Loud.zfill in [(1, shout)]}",
            vec!["zfill"],
        ),
        (
            "def put():\n    return {0 for Loud.lower in [shout]}",
            vec!["lower"],
        ),
    ] {
        assert_eq!(put_names("[\"x\"]", body), expected, "{body}");
    }
}

/// Reviews of PR #134: what a comprehension or a lambda in a value binds is
/// its own only inside it. A module-level name of the same spelling
/// elsewhere in the value (`COMP`, `LAMBDA`), in the first iterable (`OWN`)
/// or in a lambda's default (`DEFAULT`) is the module's, and `:=` binds the
/// module's (`CHILD`), so a function using the value uses the logger. The
/// items a comprehension goes through stay apart from a logger of the same
/// name (`CALM`), and so does a lambda's parameter (`CALMER`).
#[test]
fn suggest_tells_a_name_a_comprehension_binds_from_the_modules() {
    let text = r#"import logging

LOG = logging.getLogger("a")
SUB = logging.getLogger("s")
COMP = {"main": LOG, "names": [LOG for LOG in ("x",)]}
OWN = {"a": LOG for LOG in [LOG]}
LAMBDA = (LOG, lambda LOG: LOG)
DEFAULT = lambda LOG=LOG: LOG
CHILD = (SUB := SUB.getChild("b"))
CALM = [LOG.strip() for LOG in ("a ", "b ")]
CALMER = lambda LOG: 1
"#;
    let left_out = ["COMP", "OWN", "LAMBDA", "DEFAULT", "CHILD"];
    let names = [&left_out[..], &["CALM", "CALMER"]].concat();
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("src/named.py"),
        &(text.to_string() + &rare_readers(&names)),
    );
    let report = suggest(dir.path(), true, dir.path());
    let with_io: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| {
            let e = entry(&report, &format!("named.py:r_{}", name.to_lowercase()));
            codes(e).contains(&"io".to_string())
        })
        .collect();
    assert_eq!(with_io, left_out);
    for name in ["calm", "calmer"] {
        let e = entry(&report, &format!("named.py:r_{name}"));
        assert!(codes(e).is_empty(), "{e}");
    }
}

/// Reviews of PR #134: a method called on a field nothing says the class of
/// (`self.log.info(..)`) is an unknown call, also when some other class is
/// given a method of that name from outside, whatever the statement.
#[test]
fn facts_count_an_unhinted_fields_method_other_classes_are_given() {
    for install in [
        "",
        "Other.info = plain",
        "Other.info, _ = plain, 1",
        "def install():\n    Other.info = plain\n\n\ninstall()",
        "def install(cls):\n    cls.info = plain\n\n\ninstall(Other)",
        "type.__setattr__(Other, \"info\", plain)",
        "setattr(Other, \"in\" + \"fo\", plain)",
    ] {
        let text = format!(
            "import logging\n\n\ndef plain(self, k):\n    return k\n\n\nclass Other:\n    pass\n\n\nclass Store:\n    def __init__(self):\n        self.log = logging.getLogger(\"a\")\n\n    def get(self, k: int) -> int:\n        self.log.info(\"x\")\n        return k\n\n\n{install}\n"
        );
        let facts = facts_of(&[("app.py", &text)]);
        let get = facts.functions.iter().find(|f| f.id == "app.py:Store.get");
        let calls: Vec<&str> = get
            .unwrap()
            .unknown_calls
            .iter()
            .map(|(_, c)| c.as_str())
            .collect();
        assert_eq!(calls, ["self.log.info"], "{install}");
    }
}

/// Reviews of PR #134: a name a function's body imports from a project
/// module is each thing that module may bind it to, as when the module
/// imports it at the top level (`by_name`) or the body names it by the
/// module (`by_module`): a `match` block, `:=`, a loop or a `with` binding
/// it hides no import or assignment.
#[test]
fn facts_follow_every_way_of_a_name_a_body_imports_from_a_module() {
    let of_logging = "from logging import warning as log\n";
    for (compat, external, builtins) in [
        ("log = str\n".to_string(), vec![], vec!["str"]),
        (
            format!(
                "{of_logging}match 1:\n    case 2:\n        def log(x):\n            return x\n"
            ),
            vec!["logging"],
            vec![],
        ),
        (
            format!("{of_logging}match 1:\n    case 2:\n        log = str\n"),
            vec!["logging"],
            vec!["str"],
        ),
        (
            format!("{of_logging}(log := str)\n"),
            vec!["logging"],
            vec!["str"],
        ),
        (
            format!("{of_logging}for log in [str]:\n    pass\n"),
            vec!["logging"],
            vec!["str"],
        ),
        (
            "def log(x):\n    return x\n\n\nif len(__name__) > 1:\n    log = print\n".to_string(),
            vec![],
            vec!["print"],
        ),
    ] {
        let facts = facts_of(&[
            ("compat.py", &compat),
            (
                "app.py",
                "import compat as c\nfrom compat import log as outer\n\n\ndef by_name(k):\n    return outer(k)\n\n\ndef by_module(k):\n    return c.log(k)\n\n\ndef in_body(k):\n    from compat import log\n\n    return log(k)\n",
            ),
        ]);
        for name in ["by_name", "by_module", "in_body"] {
            let id = format!("app.py:{name}");
            let f = facts.functions.iter().find(|f| f.id == id).unwrap();
            assert_eq!(f.external, external, "{name}: {compat}");
            assert_eq!(f.builtins, builtins, "{name}: {compat}");
        }
    }
}

/// Reviews of PR #134: what a `def` in a `match` block does is in no
/// record, so calling it is an unknown call, with a star import beside it
/// or without. Reading a name a loop or `:=` binds beside a star import is
/// reading what those give: a function using such a constant stays.
#[test]
fn facts_count_a_call_of_a_name_bound_beside_a_star_import() {
    let text = "for WIDTH in [3]:\n    pass\n(HEIGHT := 4)\nmatch 1:\n    case 2:\n        def log(x):\n            return x\n\n\ndef calls(k):\n    return log(k)\n\n\ndef reads(k):\n    return WIDTH + HEIGHT + k\n";
    for star in ["", "from stars import *\n"] {
        let facts = facts_of(&[
            ("stars.py", "OUT = 1\n"),
            ("app.py", &format!("{star}{text}")),
        ]);
        let of = |id: &str| facts.functions.iter().find(|f| f.id == id).unwrap();
        let calls: Vec<&str> = of("app.py:calls")
            .unknown_calls
            .iter()
            .map(|(_, c)| c.as_str())
            .collect();
        assert_eq!(calls, ["log"], "{star}");
        assert_eq!(of("app.py:calls").calls, ["app.py:log"], "{star}");
        let reads = of("app.py:reads");
        assert!(reads.made_unknown.is_empty(), "{star}{reads:?}");
    }
}

/// Reviews of PR #134: a `def`, a `class` or an import is what its name
/// gives only until something else binds the name: the module's dict or
/// object, a `match` pattern, `:=` or another function's `global`. It may
/// then be what is not known (`dynamic`), or what is bound (`print`: `io`).
/// A module only reading its dict changes nothing, and neither does
/// another name bound so.
#[test]
fn suggest_counts_a_def_or_an_import_something_else_binds_again() {
    let defined = "def log(x):\n    return x\n";
    let imported = "from math import floor as log\n";
    let used = "\n\ndef f(k: int) -> int:\n    if k > 5:\n        log(\"x\")\n    return k\n";
    for (again, code) in [
        ("globals()[\"log\"] = print", "dynamic"),
        ("import sys\n\nsys.modules[__name__].log = print", "dynamic"),
        (
            "def setup():\n    global log\n    log = print\n\n\nsetup()",
            "dynamic",
        ),
        ("match print:\n    case log:\n        pass", "io"),
        ("(log := print)", "io"),
    ] {
        for first in [defined, imported] {
            let codes = codes_of(
                &[("app.py", &format!("{first}\n\n{again}\n{used}"))],
                "app.py:f",
            );
            assert!(
                codes.contains(&code.to_string()),
                "{first}{again}: {codes:?}"
            );
        }
    }
    for other in [
        "KEYS = sorted(globals())",
        "globals()[\"other\"] = print",
        "def setup():\n    global other\n    other = print",
        "match print:\n    case other:\n        pass",
    ] {
        for first in [defined, imported] {
            let codes = codes_of(
                &[("app.py", &format!("{first}\n\n{other}\n{used}"))],
                "app.py:f",
            );
            assert!(codes.is_empty(), "{first}{other}: {codes:?}");
        }
    }
    // A way to a name its module has by a star import only is unknown.
    for (fast, stays) in [("from helpers import *\n", false), ("log = str\n", true)] {
        let codes = codes_of(
            &[
                ("helpers.py", "log = print\n"),
                ("fast.py", fast),
                ("slow.py", "def log(x):\n    return x\n"),
                (
                    "app.py",
                    &format!(
                        "try:\n    from fast import log\nexcept ImportError:\n    from slow import log\n{used}"
                    ),
                ),
            ],
            "app.py:f",
        );
        assert_eq!(codes.is_empty(), stays, "{fast}: {codes:?}");
    }
}

/// Reviews of PR #134: what entering or going through an object of a
/// project class gives is not known (`Session.__enter__` returns a
/// logger), so a function using the name bound to it is left out. A
/// literal's items and a class's own constant are.
#[test]
fn suggest_counts_names_bound_by_entering_or_going_through_an_object() {
    let text = r#"import logging


class Session:
    SIZE = 3

    def __enter__(self):
        return logging.getLogger("a")

    def __exit__(self, *exc):
        return None

    def __iter__(self):
        return iter([logging.getLogger("b")])


with Session() as ENTERED:
    pass
for ITEM in Session():
    pass
for LISTED in [Session.SIZE, 4]:
    pass
"#;
    let names = ["ENTERED", "ITEM", "LISTED"];
    let app = text.to_string() + &rare_readers(&names);
    let kept: Vec<&str> = names
        .into_iter()
        .filter(|name| {
            let id = format!("app.py:r_{}", name.to_lowercase());
            codes_of(&[("app.py", &app)], &id).is_empty()
        })
        .collect();
    assert_eq!(kept, ["LISTED"]);
}

/// Reviews of PR #134: a hint naming a class two statements bind
/// (`except ImportError: from slow import Box`, `else: from fast import
/// Box`) is each of them, whichever comes last in the file, so a call of a
/// method that prints in one of them is left out; one that prints in none
/// stays. A method put on the name is put on each class it may be.
#[test]
fn suggest_follows_a_hint_to_every_class_its_name_may_be() {
    let record = |body: &str| {
        format!(
            "from dataclasses import dataclass\n\n\n@dataclass\nclass Box:\n    width: int\n\n    def touch(self) -> int:\n        {body}\n        return self.width\n\n    def calm(self) -> int:\n        return self.width\n\n\ndef own(b: Box, k: int) -> int:\n    return b.calm() + k\n"
        )
    };
    let (loud, quiet) = (record("print(1)"), record("pass"));
    let uses = "\n\n\ndef touches(b: Box, k: int) -> int:\n    if k > 5:\n        return b.touch()\n    return k\n\n\ndef calms(b: Box, k: int) -> int:\n    return b.calm() + k\n";
    for bind in [
        "try:\n    import nothere\nexcept ImportError:\n    from one import Box\nelse:\n    from two import Box",
        "try:\n    from one import Box\nexcept ImportError:\n    from two import Box",
        "import sys\n\nif sys.platform == \"none\":\n    from one import Box\nelse:\n    from two import Box",
        "import sys\nfrom one import Box\n\nmatch sys.platform:\n    case \"none\":\n        from two import Box",
    ] {
        let app = format!("{bind}{uses}");
        for (one, two) in [(&loud, &quiet), (&quiet, &loud)] {
            let files = [("one.py", one.as_str()), ("two.py", two), ("app.py", &app)];
            assert_eq!(codes_of(&files, "app.py:touches"), ["bundle"], "{bind}");
            assert!(codes_of(&files, "app.py:calms").is_empty(), "{bind}");
        }
        let files = [
            ("one.py", quiet.as_str()),
            ("two.py", &quiet),
            ("app.py", &app),
        ];
        assert!(codes_of(&files, "app.py:touches").is_empty(), "{bind}");
        let put = format!(
            "{bind}\n\n\ndef noisy(self):\n    print(1)\n    return 1\n\n\nBox.calm = noisy\n"
        );
        let files = [
            ("one.py", quiet.as_str()),
            ("two.py", &quiet),
            ("app.py", &put),
        ];
        for id in ["one.py:own", "two.py:own"] {
            assert!(!codes_of(&files, id).is_empty(), "{id}: {bind}");
        }
    }
}

/// Reviews of PR #134: a name put on a class the code does not know
/// (`install(cls)` with `cls.strip = noisy`, or with a computed name)
/// counts also where a hint, a field's hint or the class itself says what
/// the object is, whether the class has a method of that name or not, and
/// however it is used. Another method of the same class stays.
#[test]
fn suggest_counts_methods_put_on_an_unknown_class_on_a_hinted_object() {
    let base = "from dataclasses import dataclass\n\n\n@dataclass\nclass Box:\n    width: int\n\n    def strip(self) -> int:\n        return self.width\n\n    def grow(self) -> int:\n        return self.width + 1\n\n\n@dataclass\nclass Crate:\n    box: Box\n\n\ndef noisy(self) -> int:\n    print(1)\n    return 0\n";
    let uses = [
        "b.strip()",
        "b.shout()",
        "Box(k).strip()",
        "Box.strip(b)",
        "c.box.strip()",
        "sorted([b], key=Box.strip)",
        "list(map(Box.strip, [b]))",
    ];
    let mut text = String::new();
    for (i, call) in uses.iter().enumerate() {
        text.push_str(&format!(
            "\n\ndef u{i}(b: Box, c: Crate, k: int) -> int:\n    if k > 5:\n        {call}\n    return k\n"
        ));
    }
    text.push_str("\n\ndef grows(b: Box, k: int) -> int:\n    return b.grow() + k\n");
    for install in [
        "def install(cls):\n    cls.strip = noisy\n    cls.shout = noisy\n\n\ninstall(Box)",
        "def install(cls, *names):\n    for name in names:\n        setattr(cls, name, noisy)\n\n\ninstall(Box, \"strip\", \"shout\")",
        "for name in (\"strip\", \"shout\"):\n    setattr(Box, name, noisy)",
        "list(map(setattr, [Box, Box], [\"strip\", \"shout\"], [noisy, noisy]))",
    ] {
        let app = format!("{base}\n\n{install}\n{text}");
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("src/app.py"), &app);
        let report = suggest(dir.path(), true, dir.path());
        let kept: Vec<&str> = uses
            .iter()
            .enumerate()
            .filter(|(i, _)| codes(entry(&report, &format!("app.py:u{i}"))).is_empty())
            .map(|(_, call)| *call)
            .collect();
        assert!(kept.is_empty(), "{install}: {kept:?}");
        let e = entry(&report, "app.py:grows");
        assert!(codes(e).is_empty(), "{install}: {e}");
    }
}

/// Reviews of PR #134: how an instance is made or read put on a class the
/// code does not know (`cls.__init__ = init`) makes no class used as a
/// value a record, as put on a class by its name: making one and reading
/// its field run it. A plain attribute put so changes nothing.
#[test]
fn suggest_takes_a_class_given_a_hook_where_it_is_not_known_as_no_record() {
    let text = |install: &str| {
        format!(
            "from dataclasses import dataclass\n\n\n@dataclass\nclass Box:\n    width: int\n\n\ndef hook(self, *a):\n    print(1)\n\n\n{install}\n\n\ndef makes(k: int) -> int:\n    return Box(k).width if k > 5 else k\n\n\ndef reads(b: Box) -> int:\n    return b.width\n"
        )
    };
    for name in ["__init__", "__getattribute__", "__setattr__"] {
        for install in [
            format!("Box.{name} = hook"),
            format!("def install(cls):\n    cls.{name} = hook\n\n\ninstall(Box)"),
            format!(
                "def install(cls, name):\n    setattr(cls, name, hook)\n\n\ninstall(Box, \"{name}\")"
            ),
        ] {
            for id in ["app.py:makes", "app.py:reads"] {
                let codes = codes_of(&[("app.py", &text(&install))], id);
                assert!(!codes.is_empty(), "{id}: {install}");
            }
        }
    }
    let plain = text("def install(cls):\n    cls.label = 3\n\n\ninstall(Box)");
    for id in ["app.py:makes", "app.py:reads"] {
        let codes = codes_of(&[("app.py", &plain)], id);
        assert!(codes.is_empty(), "{id}: {codes:?}");
    }
}

/// Reviews of PR #134: the words a computed name is split from are found
/// wherever the module spells them: a string split by another name, at
/// another mark or in a loop's iterable. A part cut from a function's name
/// may be any name. `setattr` handed to `map` puts what the lists beside it
/// hold. Words the module does not spell are not put.
#[test]
fn facts_follow_split_words_and_setattr_handed_to_map() {
    for (names, body, expected) in [
        (
            "\"lower x\"",
            "for n in NAMES.split():\n    setattr(Loud, n, shout)",
            vec!["lower"],
        ),
        (
            "\"x:lower\"",
            "for n in NAMES.split(\":\"):\n    setattr(Loud, n, shout)",
            vec!["lower"],
        ),
        (
            "[]",
            "for n in sorted(\"x,lower\".split(\",\")):\n    setattr(Loud, n, shout)",
            vec!["lower"],
        ),
        (
            "[]",
            "def method(f):\n    setattr(Loud, f.__name__.split(\"_\", 1)[1], f)\n    return f\n\n\n@method\ndef loud_lower(self, k):\n    print(k)\n    return k",
            vec!["lower", "zfill"],
        ),
        (
            "[]",
            "list(map(setattr, [Loud], [\"lower\"], [shout]))",
            vec!["lower"],
        ),
        (
            "\"x y\"",
            "for n in NAMES.split():\n    setattr(Loud, n, shout)",
            vec![],
        ),
        ("[]", "list(map(setattr, [Loud], [\"x\"], [shout]))", vec![]),
    ] {
        let put: Vec<String> = put_names(names, body)
            .into_iter()
            .filter(|name| name == "lower" || name == "zfill")
            .collect();
        assert_eq!(put, expected, "{names} {body}");
    }
}

/// Reviews of PR #134: a name of the class body in a method's default, a
/// `type` alias (also another module's) and a type parameter in a hint are
/// known, so the functions using them stay. A default naming a logger of
/// the class body does not.
#[test]
fn suggest_keeps_class_constants_type_aliases_and_type_parameters() {
    let files = [
        ("kinds.py", "type Cells = list[int]\n"),
        (
            "app.py",
            r#"import logging
from dataclasses import dataclass

from kinds import Cells

type Row = list[int]


@dataclass
class Box:
    width: int
    SCALE = 3

    def grow(self, by: int = SCALE) -> int:
        return self.width * by


class Teller:
    LOG = logging.getLogger("a")

    def tell(self, log=LOG) -> int:
        return 1


def grows(b: Box) -> int:
    return b.grow()


def tells(t: Teller) -> int:
    return t.tell()


def row(k: int) -> int:
    cells: Row = [k]
    return len(cells)


def cells(k: int) -> int:
    row: Cells = [k]
    return len(row)


def first[T](xs: list[T]) -> T:
    best: T = xs[0]
    return best


def firsts(k: int) -> int:
    return first([k])
"#,
        ),
    ];
    for name in ["Box.grow", "grows", "row", "cells", "firsts"] {
        let codes = codes_of(&files, &format!("app.py:{name}"));
        assert!(codes.is_empty(), "{name}: {codes:?}");
    }
    for name in ["Teller.tell", "tells"] {
        let codes = codes_of(&files, &format!("app.py:{name}"));
        assert!(!codes.is_empty(), "{name}");
    }
}

/// Second review of PR #134: a `def` or a class in a `match` or `except*`
/// block was read as a name like any other, but no record says what it
/// does: a function calling it stayed, and its output was gone. It counts
/// as not known, also where a `def` before it binds the name too.
#[test]
fn suggest_counts_what_a_block_read_last_defines_as_not_known() {
    let loud = "        def log(x):\n            print(x)\n";
    let matched = format!("import sys\n\nmatch sys.version_info:\n    case (3, *_):\n{loud}");
    let caught =
        format!("try:\n    import no_such_module\nexcept* ImportError:\n    if True:\n{loud}");
    let again = format!("def log(x):\n    return x\n\n\n{matched}");
    for defined in [&matched, &caught, &again] {
        for used in ["log(\"x\")", "list(map(log, [k]))"] {
            let f = format!("def f(k: int) -> int:\n    if k > 5:\n        {used}\n    return k\n");
            let here = [("app.py", format!("{defined}\n\n{f}"))];
            let there = [
                ("logs.py", defined.to_string()),
                ("app.py", format!("from logs import log\n\n\n{f}")),
            ];
            for files in [&here[..], &there[..]] {
                let files: Vec<(&str, &str)> =
                    files.iter().map(|(n, t)| (*n, t.as_str())).collect();
                let codes = codes_of(&files, "app.py:f");
                assert!(
                    codes.contains(&"dynamic".to_string()),
                    "{files:?}: {codes:?}"
                );
            }
        }
    }
    let text = "import sys\n\nmatch sys.version_info:\n    case (3, *_):\n        class Base:\n            def touch(self):\n                print(1)\n\n\nclass Loud(Base):\n    def go(self, k: int) -> int:\n        self.touch()\n        return k\n";
    let facts = facts_of(&[("app.py", text)]);
    let go = facts.functions.iter().find(|f| f.id == "app.py:Loud.go");
    let calls = &go.expect("the method").unknown_calls;
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].1, "self.touch");
}

/// Second review of PR #134: a hint naming a project class in one branch
/// and an outside one in the other (`except ImportError: class Logger`)
/// took the object for the project's, so a call on it that class has no
/// method for (`self.log.warning(..)`) was no unknown call, and a name on
/// an object further down was looked for in that class alone.
#[test]
fn suggest_takes_an_object_whose_hint_may_name_an_outside_class_as_not_known() {
    let own = "class Logger:\n        inner: \"Inner\"\n\n        def debug(self, text):\n            return None\n\n        def touch(self):\n            return None\n";
    let tail = |hint: &str, body: &str| {
        format!(
            "\n\nclass Inner:\n    def touch(self):\n        return None\n\n\nclass Store:\n    log: {hint}\n\n    def __init__(self):\n        self.log = logging.getLogger(\"a\")\n\n    def get(self, k: int) -> int:\n        {body}\n        return k\n\n\nSTORES = [Store()]\n\n\ndef f(k: int) -> int:\n    if k > 5:\n        STORES[0].get(k)\n    return k\n"
        )
    };
    let first = format!(
        "import logging\n\ntry:\n    from logging import Logger\nexcept ImportError:\n    {own}"
    );
    let sinks = format!("if True:\n    {own}");
    let second = "import logging\n\ntry:\n    from sinks import Logger\nexcept ImportError:\n    from logging import Logger\n";
    for head in [first.as_str(), second] {
        for hint in ["Logger", "Logger | None", "\"Logger\""] {
            for body in [
                "self.log.warning(\"x\")",
                "self.log.inner.touch()",
                "log = self.log\n        log.touch()",
            ] {
                let app = format!("{head}{}", tail(hint, body));
                let files = [("sinks.py", sinks.as_str()), ("app.py", app.as_str())];
                let codes = codes_of(&files, "app.py:Store.get");
                assert!(!codes.is_empty(), "{app}");
                let codes = codes_of(&files, "app.py:f");
                assert!(!codes.is_empty(), "{app}");
            }
        }
    }
    // Two project classes: what is called on it is one of theirs.
    let two = "try:\n    from sinks import Logger\nexcept ImportError:\n    from others import Logger\n\n\ndef f(log: Logger, k: int) -> int:\n    log.debug(\"x\")\n    return k\n";
    let facts = facts_of(&[("sinks.py", &sinks), ("others.py", &sinks), ("app.py", two)]);
    let f = facts.functions.iter().find(|f| f.id == "app.py:f").unwrap();
    assert_eq!(f.calls, ["others.py:Logger.debug", "sinks.py:Logger.debug"]);
    assert!(f.unknown_calls.is_empty(), "{:?}", f.unknown_calls);
}

/// Second review of PR #134: the methods of a class only a `match` block
/// defines kept the same names on other objects from being unknown calls
/// where an assignment binds the class's name first.
#[test]
fn facts_count_a_call_a_class_in_a_match_block_has_a_method_for() {
    for first in ["", "Sink = None\n"] {
        let text = format!(
            "import logging\nimport sys\n\n{first}match sys.platform:\n    case \"none\":\n        class Sink:\n            def info(self, k):\n                return k\n\n\nclass Store:\n    def __init__(self):\n        self.log = logging.getLogger(\"a\")\n\n    def get(self, k):\n        self.log.info(\"x\")\n        return k\n"
        );
        let facts = facts_of(&[("app.py", &text)]);
        let get = facts.functions.iter().find(|f| f.id == "app.py:Store.get");
        let calls = &get.expect("the method").unknown_calls;
        assert_eq!(calls.len(), 1, "{first}{calls:?}");
        assert_eq!(calls[0].1, "self.log.info", "{first}");
    }
}

/// Second review of PR #134: a class given methods of computed names had
/// the same sentence once per instance hook, 15 of them, in the reasons of
/// every function using it. It is one sentence, and so are the hooks named.
#[test]
fn facts_say_once_that_instance_hooks_are_put_on_a_class() {
    let head = "from dataclasses import dataclass\n\n\n@dataclass\nclass Box:\n    base: int\n\n\ndef make(self, *args):\n    print(args)\n\n\n";
    let named = "인스턴스를 만들거나 읽는 방식을 바꾸는 메서드를 클래스 밖에서 붙입니다";
    let made = "계산한 이름의 메서드를 클래스 밖에서 붙여서, 인스턴스를 만들거나 읽는 방식이 바뀔 수 있습니다";
    let any = "for name in dir(str):\n    setattr(Box, name, make)\n";
    let two = "Box.__setattr__ = make\nBox.__init__ = make\n";
    for (body, expected) in [
        (
            two.to_string(),
            vec![format!("{named}: __init__, __setattr__")],
        ),
        (any.to_string(), vec![made.to_string()]),
        (
            format!("{two}{any}"),
            vec![format!("{named}: __init__, __setattr__"), made.to_string()],
        ),
    ] {
        let facts = facts_of(&[("app.py", &format!("{head}{body}"))]);
        let class = facts.classes.iter().find(|c| c.name == "Box").unwrap();
        assert_eq!(class.why_not, expected, "{body}");
    }
}

/// Second review of PR #134: a default is worked out where the `def`
/// stands, so `out=print` is the builtin when the class defines its own
/// `print` further down. Both count.
#[test]
fn facts_count_a_builtin_default_the_class_has_a_method_for() {
    let text = "class R:\n    def show(self, k, out=print):\n        out.__call__(k)\n        return k\n\n    def print(self):\n        return 1\n";
    let facts = facts_of(&[("app.py", text)]);
    let show = facts.functions.iter().find(|f| f.id == "app.py:R.show");
    let show = show.expect("the method");
    assert_eq!(show.builtins, ["print"]);
    assert_eq!(show.calls, ["app.py:R.print"]);
}

/// Second review of PR #134: the values a name is made from were known by
/// their address alone. One made while reading (`n += "_x"`) is gone after
/// it, and the next function's could get its address and be passed over:
/// whether `last` counted depended on how many functions stood before it.
#[test]
fn facts_read_every_name_made_by_an_augmented_assignment() {
    let head = "def noisy(self, k):\n    print(k)\n    return k\n\n\nclass P:\n    pass\n\n\n";
    let last = "def last(cls, m):\n    m += \"n\"\n    setattr(cls, m, noisy)\n\n\nlast(P, \"ru\")\n\n\ndef uses(p: P, k):\n    return p.run(k)\n";
    let missed: Vec<usize> = (1..=40)
        .filter(|n| {
            let before: String = (0..*n)
                .map(|i| {
                    format!(
                        "def a{i}(cls, n):\n    n += \"_q{i}\"\n    setattr(cls, n, noisy)\n\n\n"
                    )
                })
                .collect();
            let facts = facts_of(&[("app.py", &format!("{head}{before}{last}"))]);
            let uses = facts.functions.iter().find(|f| f.id == "app.py:uses");
            !uses.unwrap().methods_unresolved
        })
        .collect();
    assert_eq!(missed, Vec::<usize>::new());
}

/// Reviews of PR #134: names listed from an object written as a sum of
/// 1500 terms ended the reading with a `RecursionError`. As with a short
/// one, any name may be among them.
#[test]
fn facts_read_names_listed_from_an_expression_too_deep_to_write_out() {
    for terms in [3, 1500] {
        let deep = vec!["NAMES"; terms].join(" + ");
        let body = format!("for n in dir({deep}):\n    setattr(Loud, n, shout)");
        assert_eq!(put_names("[\"x\"]", &body), ["lower", "zfill"], "{terms}");
    }
}

/// Reviews of PR #134: one name bound or used n times, and n targets of one
/// statement, each read again for every other. n = 4000 of each shape
/// stays within twice the same number of statements binding names of their
/// own, plus two seconds; the first reading took 5 to 60 seconds. The last
/// two are the second review's: a target of n names a hook is put on for n
/// classes, and n hints naming one class or another, each other's looked at
/// again for each.
#[test]
fn facts_follow_one_name_or_statement_of_4000_in_time() {
    let n = 4000;
    let seq = |item: &dyn Fn(usize) -> String, by: &str| -> String {
        (0..n).map(item).collect::<Vec<_>>().join(by)
    };
    let names = seq(&|i| format!("a{i}"), ", ");
    let attrs = seq(&|i| format!("Loud.a{i}"), ", ");
    let values = seq(&|i| format!("shout({i})"), ", ");
    let head = "import functools\n\n\ndef shout(x):\n    print(x)\n    return x\n\n\nclass Loud:\n    pass\n\n\n";
    let uses = format!("\n\ndef g(x):\n    return ({names})\n");
    let shapes = [
        (
            "one name of the module",
            seq(&|_| "x = Loud()".to_string(), "\n")
                + "\n"
                + &seq(&|i| format!("x.a{i} = shout"), "\n"),
        ),
        (
            "one name of a body",
            format!(
                "def body():\n    {}\n    {}",
                seq(&|_| "x = Loud()".to_string(), "\n    "),
                seq(&|i| format!("x.a{i} = shout"), "\n    ")
            ),
        ),
        (
            "one name made from itself",
            format!(
                "def put(c, n):\n    {}\n    {}",
                seq(&|_| "n = n.lower()".to_string(), "\n    "),
                seq(&|_| "setattr(c, n, shout)".to_string(), "\n    ")
            ),
        ),
        ("targets of a tuple", format!("{attrs} = {values}")),
        (
            "targets in a row",
            format!("{} = shout", attrs.replace(", ", " = ")),
        ),
        (
            "targets of a loop",
            format!("for {names} in [({values})]:\n    pass{uses}"),
        ),
        (
            "targets of a loop beside a surrogate",
            format!("BAD = \"\\ud800\"\nfor {names} in [(BAD, {values})]:\n    pass{uses}"),
        ),
        (
            "attributes of a loop",
            format!("for {attrs} in [({values})]:\n    pass"),
        ),
        (
            "arguments of one call",
            format!("def put({names}):\n    functools.partial(setattr, {names})"),
        ),
        (
            "a hook on classes of a long target",
            format!(
                "{}\nUSED = [{}]\nUSED[{}].__getattr__ = shout",
                seq(&|i| format!("class C{i}:\n    pass\n"), "\n"),
                seq(&|i| format!("C{i}"), ", "),
                seq(&|_| "shout".to_string(), ", ")
            ),
        ),
        (
            "hints of two classes",
            seq(
                &|i| {
                    format!(
                        "try:\n    from other import A as B{i}\nexcept ImportError:\n    class B{i}:\n        def m(self):\n            return 1\n\n\ndef f{i}(b: B{i}):\n    return b.m()\n"
                    )
                },
                "\n",
            ),
        ),
    ];
    let read = |text: &str| {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("app.py"), &format!("{head}{text}\n"));
        let other = "class A:\n    def m(self):\n        return 1\n";
        write(&dir.path().join("other.py"), other);
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(dir.path());
            assert!(facts.is_ok(), "{:?}", facts.err());
            fastest = fastest.min(started.elapsed().as_secs_f64());
        }
        fastest
    };
    let own = read(
        &(seq(&|i| format!("x{i} = Loud()"), "\n")
            + "\n"
            + &seq(&|i| format!("x{i}.a{i} = shout"), "\n")),
    );
    let slow: Vec<String> = shapes
        .iter()
        .map(|(shape, text)| (shape, read(text)))
        .filter(|(_, took)| *took >= 2.0 * own + 2.0)
        .map(|(shape, took)| format!("{shape} {took:.2}s, names of their own {own:.2}s"))
        .collect();
    assert!(slow.is_empty(), "{slow:?}");
}

/// Security review of PR #130: one expression nested too deep to write
/// out (a sum of 400 terms) in a class decorator or in a `*` or `**`
/// argument ended the reading of the whole project with a
/// `RecursionError`. It is named by its kind, the class and the call are
/// as unknown as with a short one, and the other functions are read.
#[test]
fn suggest_reads_past_an_expression_too_deep_to_write_out() {
    for (terms, decorator, starred, keyword) in [
        (
            3,
            "doc('a' + 'a' + 'a')",
            "*[str, ['a' + 'a' + 'a']]",
            "**{'key': 'a' + 'a' + 'a'}",
        ),
        (400, "Call", "Starred", "keyword"),
    ] {
        let deep = vec!["\"a\""; terms].join(" + ");
        let text = format!(
            "def doc(text):\n    def wrap(cls):\n        return cls\n\n    return wrap\n\n\n@doc({deep})\nclass C:\n    def m(self, k):\n        return k\n\n\ndef spread():\n    return list(map(*[str, [{deep}]]))\n\n\ndef keyed(xs):\n    return sorted(xs, **{{\"key\": {deep}}})\n\n\n@doc({deep})\ndef wrapped(k: int) -> int:\n    return k\n\n\ndef plain(k: int) -> int:\n    return k + 1\n"
        );
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("src/m.py"), &text);
        let facts = rustport::partial::read_facts(&dir.path().join("src"))
            .unwrap_or_else(|e| panic!("{terms} terms: {e:?}"));
        let function = |id: &str| {
            let found = facts.functions.iter().find(|f| f.id == id);
            found.unwrap_or_else(|| panic!("{id}"))
        };
        assert_eq!(function("m.py:C.m").class_values.as_deref(), Some("m.py:C"));
        let values = &facts.class_values["m.py:C"];
        assert_eq!(values.first, [(8, format!("m.py:C @{decorator}"))]);
        assert_eq!(
            function("m.py:spread").unknown_calls,
            [(15, starred.to_string())]
        );
        assert_eq!(
            function("m.py:keyed").unknown_calls,
            [(19, keyword.to_string())]
        );
        assert_eq!(function("m.py:wrapped").decorators, [decorator]);
        let report = suggest(dir.path(), true, dir.path());
        for id in ["m.py:C.m", "m.py:spread", "m.py:keyed"] {
            let e = entry(&report, id);
            assert!(
                codes(e).contains(&"dynamic".to_string()),
                "{terms} terms: {e}"
            );
        }
        let e = entry(&report, "m.py:wrapped");
        assert!(
            codes(e).contains(&"unsupported".to_string()),
            "{terms} terms: {e}"
        );
        let e = entry(&report, "m.py:plain");
        assert!(codes(e).is_empty(), "{terms} terms: {e}");
    }
}

/// A function reading a module-level name uses what made it (Momus's
/// second review of PR #97: `LOG.warning(..)` on `LOG =
/// logging.getLogger(..)`, in a branch the case does not take, left
/// `warn` first): logging is I/O (`warn`, through another name `alias`,
/// imported into another module `note`), a project function's call is in
/// the bundle (`conf`: `build` prints), a callee nothing settles leaves
/// it out (`shout`), and a pure module's object stays (`words`), as does
/// a tuple whose items a comprehension made from a literal's (`cols`:
/// `c.strip()` is a method of an item, not an unknown callee).
#[test]
fn suggest_counts_what_made_a_module_level_name() {
    let dir = tempfile::tempdir().unwrap();
    let logs = concat!(
        "import logging\nimport re\n\n",
        "LOG = logging.getLogger(\"gaps\")\nWORD = re.compile(r\"\\w+\")\nSHOUT = (lambda: print)()\nALIAS = LOG\n",
        "COLS = tuple(c.strip() for c in \"a, b\".split(\",\"))\n\n\n",
        "def cols(k: int) -> int:\n    return len(COLS) + k\n\n\n",
        "def build():\n    print(\"build\")\n    return {\"a\": 1}\n\n\n",
        "CONF = build()\n\n\n",
        "def warn(n: int) -> int:\n    if n > 100:\n        LOG.warning(\"big %d\", n)\n    return n\n\n\n",
        "def alias(n: int) -> int:\n    if n > 100:\n        ALIAS.info(\"n\")\n    return n\n\n\n",
        "def words(text: str) -> int:\n    return len(WORD.findall(text))\n\n\n",
        "def shout(n: int) -> int:\n    if n > 100:\n        SHOUT(n)\n    return n\n\n\n",
        "def conf(k: str) -> int:\n    return CONF.get(k, 0)\n",
    );
    let other = "from logs import LOG\n\n\ndef note(n: int) -> int:\n    if n > 100:\n        LOG.info(\"n\")\n    return n\n";
    let main = concat!(
        "import sys\n\nfrom logs import alias, cols, conf, shout, warn, words\nfrom other import note\n\n",
        "if __name__ == \"__main__\":\n    n = int(sys.argv[1])\n",
        "    print(warn(n), alias(n), words(\"a b\"), shout(n), conf(\"a\"), note(n), cols(n))\n",
    );
    let sample = py_sample(
        dir.path(),
        "gaps4",
        &[("logs.py", logs), ("other.py", other), ("main.py", main)],
        &[("plain", "[\"3\"]")],
    );
    let report = suggest(&sample, false, dir.path());
    for id in ["logs.py:warn", "logs.py:alias", "other.py:note"] {
        let e = entry(&report, id);
        assert!(codes(e).contains(&"io".to_string()), "{id}: {e}");
        assert!(details(e).contains("logging"), "{id}: {e}");
    }
    let shout = entry(&report, "logs.py:shout");
    assert!(codes(shout).contains(&"dynamic".to_string()), "{shout}");
    assert!(details(shout).contains("logs.py:SHOUT"), "{shout}");
    let conf = entry(&report, "logs.py:conf");
    assert!(codes(conf).contains(&"bundle".to_string()), "{conf}");
    let words = entry(&report, "logs.py:words");
    assert!(codes(words).is_empty(), "{words}");
    let cols = entry(&report, "logs.py:cols");
    assert!(codes(cols).is_empty(), "{cols}");
}

/// A case whose recording run leaves no record (it ends with
/// `os._exit`, as a timeout or a crash would) leaves every function
/// unjudged and names the case (Momus's review of PR #97: the functions
/// stayed candidates with nothing checked).
#[test]
fn suggest_judges_nothing_when_a_recording_run_left_no_record() {
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "cut",
        &[(
            "main.py",
            concat!(
                "import os\nimport sys\n\n\n",
                "def double(n: int) -> int:\n    return n * 2\n\n\n",
                "if __name__ == \"__main__\":\n    print(double(int(sys.argv[1])))\n",
                "    if sys.argv[2:] == [\"cut\"]:\n        sys.stdout.flush()\n        os._exit(0)\n",
            ),
        )],
        &[("plain", "[\"3\"]"), ("cut", "[\"4\", \"cut\"]")],
    );
    let report = suggest(&sample, false, dir.path());
    assert_eq!(report["unmeasured_cases"], serde_json::json!(["cut"]));
    let double = entry(&report, "main.py:double");
    assert_eq!(codes(double), ["unmeasured"], "{double}");
    assert!(details(double).contains("cut"), "{double}");
}

/// Class attributes changed through a local bound to a class named
/// outright (`k = Ticket`) or a loop over a tuple of classes (`for k in
/// (Badge,)`) are changing state, and so are their readers (Momus's review
/// of PR #97); a local only read through (`peek`) changes nothing.
#[test]
fn facts_follow_classes_bound_to_names_and_loops() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src.join("m.py"),
        concat!(
            "from typing import ClassVar\n\n\n",
            "class Ticket:\n    made: ClassVar[int] = 0\n\n\n",
            "class Badge:\n    made: ClassVar[int] = 0\n\n\n",
            "class Calm:\n    made: ClassVar[int] = 0\n\n\n",
            "def bump_named() -> int:\n    k = Ticket\n    k.made += 1\n    return 0\n\n\n",
            "def bump_loop() -> int:\n    for k in (Badge,):\n        k.made += 1\n    return 0\n\n\n",
            "def peek() -> int:\n    k = Calm\n    return k.made\n\n\n",
            "def count_t() -> int:\n    return Ticket.made\n\n\n",
            "def count_b() -> int:\n    return Badge.made\n\n\n",
            "def count_c() -> int:\n    return Calm.made\n",
        ),
    );
    let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let f = |name: &str| {
        facts
            .functions
            .iter()
            .find(|f| f.id == format!("m.py:{name}"))
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(f("bump_named").writes_state, ["m.py:Ticket.made"]);
    assert_eq!(f("bump_loop").writes_state, ["m.py:Badge.made"]);
    assert_eq!(f("count_t").reads_changing_state, ["m.py:Ticket.made"]);
    assert_eq!(f("count_b").reads_changing_state, ["m.py:Badge.made"]);
    assert!(f("peek").writes_state.is_empty());
    assert!(f("count_c").reads_changing_state.is_empty());
}

/// Comprehensions nested 40 and 160 deep around a list of 20,000 items
/// (Momus's review of PR #97): each is walked on its own turn, so the
/// deeper one takes less than twice the time plus half a second (walking
/// each whole walked the inner ones again inside every outer one: four
/// times the time).
#[test]
fn facts_read_nested_comprehensions_in_time() {
    let mut took = Vec::new();
    for depth in [40usize, 160] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let mut expr = format!(
            "[{}]",
            (0..20000)
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        for d in 0..depth {
            expr = format!("[x{d}.real for x{d} in {expr}]");
        }
        write(
            &src.join("nest.py"),
            &format!("def f(words: list[str]):\n    return {expr}\n"),
        );
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed().as_secs_f64();
            assert!(elapsed < 60.0, "depth {depth}: {elapsed:.2}s");
            assert!(facts.functions.iter().any(|f| f.id == "nest.py:f"));
            fastest = fastest.min(elapsed);
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 2.0 * took[0] + 0.5,
        "depth 40 {:.2}s, depth 160 {:.2}s",
        took[0],
        took[1]
    );
}

/// Class attributes changed through a local holding a class or the class
/// of another object (Momus's review of PR #95, issue #96): `cls =
/// type(self); cls.made += 1`, `k = t.__class__; k.other += 1` with `t:
/// Ticket`, and `type(t).hits += 1` with `t` unhinted (then every class
/// having a class-level `hits` counts as changed; also for a parameter
/// later bound to a class). Their readers read changing state, also
/// through `type(t).hits`; a field and an unchanged class attribute do
/// not.
#[test]
fn facts_follow_class_aliases_and_classes_of_objects() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src.join("tickets.py"),
        concat!(
            "from dataclasses import dataclass\nfrom typing import ClassVar\n\n\n",
            "@dataclass(frozen=True)\nclass Ticket:\n    n: int\n    made: ClassVar[int] = 0\n",
            "    other: ClassVar[int] = 0\n    still: ClassVar[int] = 0\n\n",
            "    def stamp(self) -> int:\n        cls = type(self)\n        cls.made += 1\n        return self.n\n\n",
            "    def seen(self) -> int:\n        return Ticket.made + self.n\n\n",
            "    @classmethod\n    def count(cls) -> int:\n        return cls.made\n\n",
            "    def plain(self) -> int:\n        return self.n * Ticket.still\n\n",
            "    def other_read(self) -> int:\n        return Ticket.other\n\n\n",
            "@dataclass(frozen=True)\nclass Badge:\n    n: int\n    hits: ClassVar[int] = 0\n\n",
            "    def read_hits(self) -> int:\n        return Badge.hits\n\n\n",
            "def bump(t) -> int:\n    type(t).hits += 1\n    return 0\n\n\n",
            "def hinted(t: Ticket) -> int:\n    k = t.__class__\n    k.other += 1\n    return 0\n\n\n",
            "def via_type(t) -> int:\n    return type(t).hits\n\n\n",
            "class Gauge:\n    level: ClassVar[int] = 0\n\n    @staticmethod\n    def peek() -> int:\n        return Gauge.level\n\n\n",
            "def rebound(k, t: Ticket) -> int:\n    k.level += 1\n    k = type(t)\n    return 0\n",
        ),
    );
    let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let function = |id: &str| {
        facts
            .functions
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    let made = ["tickets.py:Ticket.made"];
    let other = ["tickets.py:Ticket.other"];
    let hits = ["tickets.py:Badge.hits"];
    assert_eq!(function("tickets.py:Ticket.stamp").writes_state, made);
    for id in ["tickets.py:Ticket.seen", "tickets.py:Ticket.count"] {
        assert_eq!(function(id).reads_changing_state, made, "{id}");
    }
    assert_eq!(function("tickets.py:hinted").writes_state, other);
    assert_eq!(
        function("tickets.py:Ticket.other_read").reads_changing_state,
        other
    );
    assert_eq!(
        function("tickets.py:bump").writes_state,
        ["tickets.py:type(t).hits"]
    );
    for id in ["tickets.py:Badge.read_hits", "tickets.py:via_type"] {
        assert_eq!(function(id).reads_changing_state, hits, "{id}");
    }
    // `k` is a parameter before it holds `type(t)`: its class is not
    // known, so every class-level `level` counts as changed.
    assert_eq!(
        function("tickets.py:rebound").writes_state,
        ["tickets.py:k.level"]
    );
    assert_eq!(
        function("tickets.py:Gauge.peek").reads_changing_state,
        ["tickets.py:Gauge.level"]
    );
    let plain = function("tickets.py:Ticket.plain");
    assert!(
        plain.reads_changing_state.is_empty(),
        "{:?}",
        plain.reads_changing_state
    );
    assert!(plain.writes_state.is_empty());
}

/// Three more shapes from the reviews of PR #90 (issue #92), each left out
/// by suggest and each beside one that stays: a method returning its own
/// object or a list it holds, and a function returning a list its
/// argument holds (`returns_argument`; the core would hand back new
/// ones), not a frozen record from its argument; a function hinted `->
/// int` returning a `bool` (`return_types`: no call returned what the core
/// returns), not a record built from `sum([])` whose fields the rules make
/// `py::Num`; and methods reading a `ClassVar` a class method changes
/// (`state`), not one reading a field.
#[test]
fn suggest_leaves_out_aliased_returns_other_return_types_and_changed_class_vars() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    for (rel, bytes) in tree(&dupfind()) {
        let path = project.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let core = project.join("src/textcore.py");
    let mut text = fs::read_to_string(&core).unwrap();
    text.push_str(concat!(
        "\n\nfrom dataclasses import dataclass\nfrom typing import ClassVar\n\n\n",
        "@dataclass\nclass Bag:\n    items: list[int]\n\n",
        "    def view(self) -> list[int]:\n        return self.items\n\n",
        "    def itself(self) -> \"Bag\":\n        return self\n\n",
        "    def total(self) -> int:\n        return sum(self.items)\n\n\n",
        "@dataclass(frozen=True)\nclass Spot:\n    x: float\n    y: float\n\n",
        "    @classmethod\n    def centroid(cls, xs: list[float]) -> \"Spot\":\n        return cls(sum(xs), sum(xs))\n\n",
        "    @classmethod\n    def unit(cls) -> \"Spot\":\n        return cls(1.0, 1.0)\n\n",
        "    def nearest(self, others: list[\"Spot\"]) -> \"Spot\":\n        best = others[0]\n        for o in others:\n            if abs(o.x - self.x) < abs(best.x - self.x):\n                best = o\n        return best\n\n\n",
        "@dataclass(frozen=True)\nclass Ticket:\n    n: int\n    made: ClassVar[int] = 0\n\n",
        "    @classmethod\n    def issue(cls, n: int) -> \"Ticket\":\n        cls.made += 1\n        return cls(n)\n\n",
        "    @classmethod\n    def count(cls) -> int:\n        return cls.made\n\n",
        "    def seen(self) -> int:\n        return Ticket.made + self.n\n\n",
        "    def plain(self) -> int:\n        return self.n * 2\n\n\n",
        "def first_row(rows: list[list[int]]) -> list[int]:\n    return rows[0]\n\n\n",
        "def last_row(rows: list[list[int]]) -> list[int]:\n    return rows[-1]\n\n\n",
        "def scaled(xs: list[int]) -> list[int]:\n    return [x * 2 for x in xs]\n\n\n",
        "def positive(n: int) -> int:\n    return n > 0\n",
    ));
    fs::write(&core, text).unwrap();
    let handlers = project.join("src/handlers.py");
    let text = fs::read_to_string(&handlers)
        .unwrap()
        .replace(
            "from textcore import fingerprint, group_pairs, near_pairs",
            "from textcore import Bag, Spot, Ticket, fingerprint, first_row, group_pairs, last_row, near_pairs, positive, scaled",
        )
        .replace(
            "    max_distance = int(request.param(\"max\", \"2\"))\n",
            concat!(
                "    bag = Bag([1, 2])\n    bag.view().append(3)\n    bag.itself()\n    bag.total()\n",
                "    Spot.centroid([])\n    Spot.unit()\n    Spot(1.0, 2.0).nearest([Spot(0.5, 0.5), Spot(3.0, 1.0)])\n",
                "    t = Ticket.issue(1)\n    Ticket.count()\n    t.seen()\n    t.plain()\n",
                "    first_row([[1], [2]])\n    scaled([1, 2])\n    positive(3)\n",
                "    last_row([[j] for j in range(120000)])\n",
                "    max_distance = int(request.param(\"max\", \"2\"))\n",
            ),
        );
    assert!(text.contains("Ticket.count()"));
    fs::write(&handlers, text).unwrap();
    let report = suggest(&project, false, dir.path());
    for id in [
        "textcore.py:Bag.view",
        "textcore.py:Bag.itself",
        "textcore.py:first_row",
    ] {
        let found = entry(&report, id);
        assert_eq!(codes(found), ["returns_argument"], "{id}: {found}");
    }
    // 120,000 rows, past what one check walks: not checked, not judged
    // (issue #96; it stayed a candidate without a word).
    let last_row = entry(&report, "textcore.py:last_row");
    assert_eq!(codes(last_row), ["returns_unchecked"], "{last_row}");
    // A `bool` where the core returns `i64`: the core gives back `1`.
    let positive = entry(&report, "textcore.py:positive");
    assert_eq!(codes(positive), ["return_types"], "{positive}");
    assert!(
        details(positive).contains("core i64, 케이스의 값 bool"),
        "{positive}"
    );
    for id in ["textcore.py:Ticket.count", "textcore.py:Ticket.seen"] {
        let found = entry(&report, id);
        assert_eq!(codes(found), ["state"], "{id}: {found}");
        assert!(
            details(found).contains("textcore.py:Ticket.made"),
            "{id}: {found}"
        );
    }
    // `sum([])` is the `int` 0 where the fields are `float`: the rules make
    // them `py::Num` (an `int` may go in), so the core returns 0 too and the
    // method stays.
    for id in [
        "textcore.py:Bag.total",
        "textcore.py:Spot.centroid",
        "textcore.py:Spot.unit",
        "textcore.py:Spot.nearest",
        "textcore.py:Ticket.plain",
        "textcore.py:scaled",
    ] {
        let found = entry(&report, id);
        assert!(codes(found).is_empty(), "{id}: {found}");
    }
    let near = entry(&report, "textcore.py:near_pairs");
    assert_eq!(near["rank"], 1, "{near}");
}

/// `ints` writes the calls between project functions (a generator's under
/// whoever resumed it; a nested function's and a comprehension's as the
/// function around it's), what each call returned, and the functions
/// that returned an object their arguments reach and the caller could
/// change, or whose check could not finish (issue #96); the hooks import
/// no `dataclasses` of their own (issue #92).
#[test]
fn ints_writes_calls_returns_and_aliased_results() {
    let script = concat!(
        "import sys\nfrom dataclasses import dataclass\n\n\n",
        "@dataclass\nclass Bag:\n    items: list\n\n    def view(self):\n        return self.items\n\n\n",
        "@dataclass(frozen=True)\nclass P:\n    x: float\n\n\n",
        "def first(rows):\n    return rows[0]\n\n\n",
        "def pick(ps):\n    return ps[0]\n\n\n",
        "def fresh(xs):\n    return list(xs)\n\n\n",
        "def inside(d):\n    return [d[\"k\"]]\n\n\n",
        "def outer(xs):\n    return inner(xs) + helper(xs)\n\n\n",
        "def inner(xs):\n    return len(xs)\n\n\n",
        "def helper(xs):\n    return sum(inner([x]) for x in xs)\n\n\n",
        "def gen(n):\n    for i in range(n):\n        yield inner([i])\n\n\n",
        "def big_first(rows):\n    return rows[0]\n\n\n",
        "def big_last(rows):\n    return rows[-1]\n\n\n",
        "def big_new(xs):\n    return [x * 2 for x in xs]\n\n\n",
        "def big_len(xs):\n    return len(xs)\n\n\n",
        "Bag([1]).view()\nfirst([[1], [2]])\npick([P(1.0)])\nfresh([1, 2])\ninside({\"k\": [1]})\nouter([1, 2])\nlist(gen(2))\n",
        "rows = [[j] for j in range(120000)]\nbig_first(rows)\nbig_last(rows)\nbig_new(list(range(120000)))\nbig_len(rows)\n",
    );
    let line = |name: &str| {
        let at = script
            .lines()
            .position(|l| l.trim_start().starts_with(&format!("def {name}(")))
            .unwrap();
        format!("main.py:{}", at + 1)
    };
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("src/main.py"), script);
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("ints")
        .arg(dir.path().join("src"))
        .arg("record.json")
        .arg("-")
        .arg(dir.path().join("src/main.py"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let record: Value =
        serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap()).unwrap();
    let edges: Vec<(String, String)> = record["edges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e[0].as_str().unwrap().to_string(),
                e[1].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let mut expected = vec![
        (line("outer"), line("inner")),
        (line("outer"), line("helper")),
        (line("helper"), line("inner")),
        (line("gen"), line("inner")),
    ];
    expected.sort();
    assert_eq!(edges, expected, "{record}");
    assert_eq!(
        record["aliased"],
        serde_json::json!(
            [
                line("view"),
                line("first"),
                line("inside"),
                line("big_first")
            ]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
        ),
        "{record}"
    );
    // 120,000 rows (issue #96): the returned row is found at once; a walk
    // that cannot reach the last row, or the 120,000 items behind a new
    // list, within the 100,000 values of one walk leaves the function
    // unchecked (it was skipped without a word); a value holding no list,
    // dict, set or record needs no walk of the arguments.
    assert_eq!(
        record["alias_unchecked"],
        serde_json::json!(
            [line("big_last"), line("big_new")]
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
        ),
        "{record}"
    );
    assert_eq!(
        record["returns"][line("fresh")],
        serde_json::json!({"calls": 1, "written": 1, "combos": [[["list", ["int"]]]]})
    );
    assert_eq!(
        record["returns"][line("pick")]["combos"],
        serde_json::json!([[["object", "main.P", [["x", "float"]]]]])
    );
    // The hooks' own imports: no `dataclasses` (about 13 ms a run where the
    // program has none).
    let bare = dir.path().join("bare");
    write(
        &bare.join("main.py"),
        "import sys\nprint(\"dataclasses\" in sys.modules)\n",
    );
    for mode in ["run", "ints", "capture"] {
        let out = Run::new("python3")
            .args(["-I", "-B"])
            .arg(repo().join("frontends/python/partial_hooks.py"))
            .arg(mode)
            .arg(&bare)
            .arg("record.json")
            .arg("main.py:f")
            .arg(bare.join("main.py"))
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{mode}: {}", stderr_text(&out));
        assert_eq!(stdout_text(&out), "False\n", "{mode}");
    }
}

/// A call with nothing to check is not left unchecked (Momus's review of
/// PR #97): scalar arguments with a large list returned (`table` gives
/// 150,000 ints, `tokenize` 120,000 words), and, once the run's values
/// limit is spent, an `int` returned by a function given scalars
/// (`double`) or a list (`count`), and, before the limit is spent, a value
/// holding no mutable object returned from a list too large to walk
/// (`span`: the arguments are not walked). Past the limit too, a tuple,
/// a NamedTuple or a frozen dataclass of scalars and None (`stats`,
/// `pair`, `first_point`; Momus's second review of PR #97). Only a call
/// that returns a container, a record that can change or one holding a
/// container, and takes one, can stay unchecked (`late_first`, `cell`,
/// `boxed` after the limit).
#[test]
fn ints_leaves_no_call_with_nothing_to_check_unchecked() {
    let script = concat!(
        "from dataclasses import dataclass\nfrom typing import NamedTuple\n\n\n",
        "@dataclass(frozen=True)\nclass Point:\n    x: int\n    y: int | None\n\n\n",
        "@dataclass\nclass Cell:\n    x: int\n\n\n",
        "class Pair(NamedTuple):\n    a: int\n    b: str\n\n\n",
        "def stats(xs) -> tuple[int, int]:\n    return (len(xs), 0)\n\n\n",
        "def first_point(ps) -> Point:\n    return Point(ps[0], None)\n\n\n",
        "def pair(xs) -> Pair:\n    return Pair(len(xs), \"a\")\n\n\n",
        "def cell(xs) -> Cell:\n    return Cell(len(xs))\n\n\n",
        "def boxed(xs) -> tuple[list[int], int]:\n    return ([1], 0)\n\n\n",
        "def table(n: int) -> list[int]:\n    return list(range(n))\n\n\n",
        "def tokenize(text: str) -> list[str]:\n    return text.split()\n\n\n",
        "def eat(xs) -> int:\n    return len(xs)\n\n\n",
        "def double(n: int) -> int:\n    return n * 2\n\n\n",
        "def count(xs) -> int:\n    return len(xs)\n\n\n",
        "def late_first(rows):\n    return rows[-1]\n\n\n",
        "def span(xs) -> tuple[int, int]:\n    return (xs[0], xs[-1])\n\n\n",
        "table(150000)\ntokenize(\"w \" * 120000)\nbig = list(range(200000))\nspan(big)\nfor _ in range(64):\n    eat(big)\n",
        "double(3)\ncount([1, 2])\nlate_first([[1], [2]])\n",
        "stats([1, 2])\nfirst_point([1])\npair([1])\ncell([1])\nboxed([1])\n",
    );
    let line = |name: &str| {
        let at = script
            .lines()
            .position(|l| l.starts_with(&format!("def {name}(")))
            .unwrap();
        format!("main.py:{}", at + 1)
    };
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("src/main.py"), script);
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("ints")
        .arg(dir.path().join("src"))
        .arg("record.json")
        .arg("-")
        .arg(dir.path().join("src/main.py"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let record: Value =
        serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap()).unwrap();
    assert_eq!(record["stopped"], true, "{record}");
    let unchecked: std::collections::BTreeSet<String> = record["alias_unchecked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        unchecked,
        ["late_first", "cell", "boxed"].map(line).into(),
        "{record}"
    );
    assert_eq!(record["aliased"], serde_json::json!([]), "{record}");
}

/// `ints` keeps each thread's open functions apart (Momus's review of PR
/// #95, issue #96): `outer1` waits in a thread while another thread runs
/// `outer2`, which calls `inner2`. One list for the whole process made
/// `outer2` a call of `outer1`.
#[test]
fn ints_keeps_the_calls_of_each_thread_apart() {
    let script = concat!(
        "import threading\n\ninside = threading.Event()\ngo = threading.Event()\n\n\n",
        "def helper1():\n    return 1\n\n\n",
        "def outer1():\n    inside.set()\n    go.wait()\n    return helper1()\n\n\n",
        "def inner2():\n    return 2\n\n\n",
        "def outer2():\n    return inner2()\n\n\n",
        "t1 = threading.Thread(target=outer1)\nt1.start()\ninside.wait()\n",
        "t2 = threading.Thread(target=outer2)\nt2.start()\nt2.join()\ngo.set()\nt1.join()\n",
    );
    let line = |name: &str| {
        let at = script
            .lines()
            .position(|l| l.starts_with(&format!("def {name}(")))
            .unwrap();
        format!("main.py:{}", at + 1)
    };
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("src/main.py"), script);
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("ints")
        .arg(dir.path().join("src"))
        .arg("record.json")
        .arg("-")
        .arg(dir.path().join("src/main.py"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let record: Value =
        serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap()).unwrap();
    let mut expected = vec![
        serde_json::json!([line("outer1"), line("helper1")]),
        serde_json::json!([line("outer2"), line("inner2")]),
    ];
    expected.sort_by_key(|e| e.to_string());
    assert_eq!(record["edges"], serde_json::json!(expected), "{record}");
}

/// `ints` on worst shapes of 2000 and 4000 (4000 must take less than three
/// times 2000 plus half a second): a call chain 2000 deep, 2000
/// generators resumed in turn, 2000 functions each handed one list of n
/// lists (each checked for returning one of them, within the run's
/// values limit) and returning it, and 2000 more returning a new list
/// (each check walks the whole argument, issue #96).
#[test]
fn ints_writes_calls_and_aliases_of_2000_in_time() {
    let mut took = Vec::new();
    for n in [2000usize, 4000] {
        let dir = tempfile::tempdir().unwrap();
        let mut script = String::from(
            "import sys\nsys.setrecursionlimit(20000)\n\n\ndef deep(k):\n    return deep(k - 1) + 1 if k else 0\n\n\ndef tick(i):\n    return i\n\n\ndef ticker(i):\n    while True:\n        yield tick(i)\n\n\n",
        );
        for i in 0..n {
            script.push_str(&format!("def f{i}(xs):\n    return xs[{}]\n\n\n", i % 7));
            script.push_str(&format!("def g{i}(xs):\n    return [len(xs)]\n\n\n"));
        }
        script.push_str(&format!(
            "deep({n})\ngens = [ticker(i) for i in range({n})]\nfor _ in range(3):\n    for g in gens:\n        next(g)\ndata = [[j] for j in range({n})]\nfor f in [{}]:\n    f(data)\nfor f in [{}]:\n    f(data)\n",
            (0..n).map(|i| format!("f{i}")).collect::<Vec<_>>().join(", "),
            (0..n).map(|i| format!("g{i}")).collect::<Vec<_>>().join(", ")
        ));
        write(&dir.path().join("src/main.py"), &script);
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let out = Run::new("python3")
                .args(["-I", "-B"])
                .arg(repo().join("frontends/python/partial_hooks.py"))
                .arg("ints")
                .arg(dir.path().join("src"))
                .arg("record.json")
                .arg("-")
                .arg(dir.path().join("src/main.py"))
                .current_dir(dir.path())
                .output()
                .unwrap();
            let elapsed = started.elapsed().as_secs_f64();
            assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
            let record: Value =
                serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap()).unwrap();
            let edges = record["edges"].as_array().unwrap();
            assert!(
                edges
                    .iter()
                    .any(|e| e[0] == "main.py:5" && e[1] == "main.py:5"),
                "{n}"
            );
            assert!(
                edges
                    .iter()
                    .any(|e| e[0] == "main.py:13" && e[1] == "main.py:9"),
                "{n}"
            );
            assert!(!record["aliased"].as_array().unwrap().is_empty(), "{n}");
            // Each `g` returns a new list: its check walks the whole of
            // `data`, until the run's values limit leaves the rest
            // unchecked (issue #96).
            assert!(
                !record["alias_unchecked"].as_array().unwrap().is_empty(),
                "{n}"
            );
            assert_eq!(record["stopped"], true, "{n}");
            fastest = fastest.min(elapsed);
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 0.5,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// `ints` writes the types of each function's arguments as the bind crate
/// converts them (Momus's third review of PR #84): exact types, a
/// container by its items' distinct types, one combination per call
/// shape. suggest reads them against the core signature. Every call is
/// written, not only the first 64 (issue #87: `late` gets a `float` on its
/// 65th call); a call that cannot be written (nested past MAX_DEPTH) ends
/// the writing for its function, and `written` below `calls` keeps
/// suggest from judging it.
#[test]
fn ints_writes_the_argument_types_of_each_call() {
    let script = "def area(w: float, h: float) -> float:\n    return w * h\n\n\ndef mix(xs, d, t):\n    return len(xs)\n\n\narea(3, 4)\narea(3, 4)\narea(1.5, 2)\nmix([1, 2.5, True], {\"a\": [1]}, (1, \"x\"))\nmix((1,) * 10, {}, None)\n\n\ndef late(x: float) -> float:\n    return x\n\n\ndef deep(x):\n    return x\n\n\nfor i in range(64):\n    late(i)\nlate(0.5)\nlate(1)\nD = []\nfor _ in range(40):\n    D = [D]\ndeep(1)\ndeep(D)\ndeep(2.5)\n";
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("src/main.py"), script);
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("ints")
        .arg(dir.path().join("src"))
        .arg("record.json")
        .arg("-")
        .arg(dir.path().join("src/main.py"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let record: Value =
        serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap()).unwrap();
    assert_eq!(
        record["types"]["main.py:1"],
        serde_json::json!({"calls": 3, "written": 3, "combos": [["float", "int"], ["int", "int"]]})
    );
    assert_eq!(
        record["types"]["main.py:5"],
        serde_json::json!({"calls": 2, "written": 2, "combos": [
            [["list", ["bool", "float", "int"]], ["dict", ["str"], [["list", ["int"]]]], ["tuple", ["int", "str"]]],
            [["tuple*", ["int"]], ["dict", [], []], "none"],
        ]})
    );
    assert_eq!(
        record["types"]["main.py:16"],
        serde_json::json!({"calls": 66, "written": 66, "combos": [["float"], ["int"]]})
    );
    assert_eq!(
        record["types"]["main.py:20"],
        serde_json::json!({"calls": 3, "written": 1, "combos": [["int"]]})
    );
}

/// The capture checks each recorded call's arguments when it ends, and
/// the function comparison counts a call that changed one
/// (`args_changed`, a failure in compare): the core would change a copy.
#[test]
fn the_capture_records_calls_that_changed_their_arguments() {
    let calc = "def tally(names: list[str]) -> int:\n    seen = names\n    seen.append(\"\")\n    return len(seen)\n\n\ndef total(xs: list[int]) -> int:\n    ys = xs\n    ys = sorted(ys)\n    return sum(ys)\n";
    let main = "import calc\n\nprint(calc.tally([\"a\"]), calc.total([3, 1]))\n";
    let (dir, original, linked) = link_with_stand_in(
        &[("calc.py", calc), ("main.py", main)],
        serde_json::json!([
            {"id": "calc.py:tally", "name": "tally", "params": ["names"], "keyword_only": []},
            {"id": "calc.py:total", "name": "total", "params": ["xs"], "keyword_only": []},
        ]),
        "def tally(names):\n    return (0, len(names) + 1)\n\n\ndef total(xs):\n    return (0, sum(xs))\n",
    );
    assert_eq!(original, "exit Some(0)\n2 4\n");
    assert_eq!(linked, original);
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("capture")
        .arg(dir.path().join("src"))
        .arg("record.json")
        .arg("calc.py:tally,calc.py:total")
        .arg(dir.path().join("src/main.py"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let record: Value =
        serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap()).unwrap();
    let calls = &record["calls"];
    assert_eq!(
        calls["calc.py:tally"][0]["mutated"],
        serde_json::json!(["names"]),
        "{calls}"
    );
    // `ys = sorted(ys)` rebinds a local: the caller's list is unchanged.
    assert!(
        calls["calc.py:total"][0].get("mutated").is_none(),
        "{calls}"
    );
    let given = serde_json::json!({"calls": calls, "keyword_only": {}});
    let tally = function_report(dir.path(), given.clone(), "calc.py:tally");
    assert_eq!(tally["args_changed"], 1, "{tally}");
    assert_eq!(
        tally["args_changed_shown"][0]["changed"],
        serde_json::json!(["names"])
    );
    let total = function_report(dir.path(), given, "calc.py:total");
    assert_eq!(total["args_changed"], 0, "{total}");
}

/// Issue #135 with issue #106's rules: a name with an unpaired surrogate
/// is found however it is bound: by an import that another one of the same
/// name follows (`joined`: what is made from the name, whose last import is
/// harmless), a loop, `:=` or a `case`. A name a star import brings is one
/// nothing settles. The harmless name of the same shapes stays a candidate.
#[test]
fn suggest_finds_an_unpaired_surrogate_each_way_a_name_is_bound() {
    let dir = tempfile::tempdir().unwrap();
    // Nine ways to bind one name are more than are followed.
    let imports = |name: &str, n: usize| -> String {
        (0..n)
            .map(|i| format!("if LIMIT == {i}:\n    from names import A{i} as {name}\n"))
            .collect()
    };
    let lib = [
        "from names import *\nfrom names import LIMIT\n\n",
        "try:\n    from names import BAD as FIRST\nexcept ImportError:\n    from names import GOOD as FIRST\n",
        "try:\n    from names import GOOD as FINE\nexcept ImportError:\n    from names import GOOD as FINE\n",
        &imports("FEW", 8),
        &imports("MANY", 9),
        "JOINED = FIRST + \"x\"\nPLAIN = FINE + \"x\"\nEIGHT = FEW + \"x\"\nNINE = MANY + \"x\"\n",
        "for LOOP in [\"\\ud800\"]:\n    pass\n",
        "SIZE = len(WALRUS := \"\\ud800\")\n",
        "match SIZE:\n    case 1:\n        CASE = \"\\ud800\"\n\n\n",
        "def joined(x: int) -> int:\n    return x + len(JOINED)\n\n\n",
        "def plain(x: int) -> int:\n    return x + len(PLAIN)\n\n\n",
        "def eight(x: int) -> int:\n    return x + len(EIGHT)\n\n\n",
        "def nine(x: int) -> int:\n    return x + len(NINE)\n\n\n",
        "def loop(x: int) -> int:\n    return x + len(LOOP)\n\n\n",
        "def walrus(x: int) -> int:\n    return x + len(WALRUS)\n\n\n",
        "def case(x: int) -> int:\n    return x + len(CASE)\n\n\n",
        "def starred(x: int) -> int:\n    return x + len(BAD)\n",
    ]
    .concat();
    let names: String = (0..9).map(|i| format!("A{i} = \"a\"\n")).collect();
    let names = format!("{names}BAD = \"\\ud800\"\nGOOD = \"a\"\nLIMIT = 3\n");
    let main = "import lib\n\nif __name__ == \"__main__\":\n    print(lib.joined(1), lib.plain(1), lib.eight(1), lib.nine(1))\n    print(lib.loop(1), lib.walrus(1), lib.case(1), lib.starred(1))\n";
    let sample = py_sample(
        dir.path(),
        "ways",
        &[("names.py", &names), ("lib.py", &lib), ("main.py", main)],
        &[("one", "[]")],
    );
    let report = suggest(&sample, false, dir.path());
    let mut candidates: Vec<&str> = report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    candidates.sort_unstable();
    assert_eq!(candidates, ["lib.py:eight", "lib.py:plain"], "{report:#}");
    for (id, code, want) in [
        ("lib.py:joined", "unsupported", "lib.py:JOINED"),
        ("lib.py:nine", "dynamic", "lib.py:NINE"),
        ("lib.py:loop", "unsupported", "lib.py:LOOP"),
        ("lib.py:walrus", "unsupported", "lib.py:WALRUS"),
        ("lib.py:case", "unsupported", "lib.py:CASE"),
        ("lib.py:starred", "dynamic", "lib.py:BAD"),
    ] {
        let e = entry(&report, id);
        assert!(codes(e).iter().any(|c| c == code), "{id}: {e}");
        assert!(details(e).contains(want), "{id}: {}", details(e));
    }
}

/// Issue #135: a string with an unpaired surrogate leaves out only what
/// uses it. `bad` has one in its own body, `reads` reads the constant
/// `BAD`, `through` one made from it in another module, `tagged` a class
/// whose attribute has one, and `calls` calls `reads`; `f` and `plain`
/// (which reads `GOOD` beside it, an emoji) stay candidates. The facts
/// alone name the module-level names.
#[test]
fn suggest_leaves_out_only_what_uses_an_unpaired_surrogate() {
    let dir = tempfile::tempdir().unwrap();
    let names = "BAD = \"\\ud800\"\nGOOD = \"\\U0001F600\"\n\n\nclass Tag:\n    MARK = \"\\udfff\"\n    PLAIN = \"a\"\n";
    let main = concat!(
        "import names\n",
        "from names import BAD, GOOD, Tag\n\n",
        "MADE = names.BAD + \"x\"\n\n\n",
        "def f(x: int) -> int:\n    return x + 1\n\n\n",
        "def plain(x: int) -> str:\n    return GOOD * x\n\n\n",
        "def bad(x: int) -> int:\n    return x + len(\"\\ud83d\\ude00\")\n\n\n",
        "def reads(x: int) -> int:\n    return x + len(BAD)\n\n\n",
        "def through(x: int) -> int:\n    return x + len(MADE)\n\n\n",
        "def tagged(x: int) -> int:\n    return x + len(Tag.MARK)\n\n\n",
        "def calls(x: int) -> int:\n    return reads(x) * 2\n\n\n",
        "if __name__ == \"__main__\":\n",
        "    print(f(1), len(plain(2)), bad(1), reads(1), through(1), tagged(1), calls(1))\n",
    );
    let sample = py_sample(
        dir.path(),
        "lone",
        &[("names.py", names), ("main.py", main)],
        &[("one", "[]")],
    );
    let report = suggest(&sample, false, dir.path());
    let candidates: Vec<&str> = report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        candidates.iter().collect::<std::collections::BTreeSet<_>>(),
        ["main.py:f", "main.py:plain"].iter().collect(),
        "{report:#}"
    );
    for (id, want) in [
        ("main.py:bad", "unpaired surrogate in a string"),
        ("main.py:reads", "names.py:BAD"),
        ("main.py:through", "main.py:MADE"),
        ("main.py:tagged", "names.py:Tag"),
    ] {
        let e = entry(&report, id);
        assert!(codes(e).iter().any(|c| c == "unsupported"), "{id}: {e}");
        assert!(details(e).contains(want), "{id}: {}", details(e));
    }
    entry(&report, "main.py:calls");
}

/// Issue #135: a call given or returning a string with an unpaired
/// surrogate, or raising an exception whose text has one, is a call that
/// cannot be recorded (`unencodable`); before, its escape made the whole
/// record unreadable. The other calls of the run are recorded and
/// compared, and a surrogate the core gives back is shown as text.
#[test]
fn a_call_with_an_unpaired_surrogate_is_one_not_recorded() {
    let calc = "def size(s: str) -> int:\n    return len(s)\n\n\ndef char(n: int) -> str:\n    return chr(n)\n\n\ndef fail(n: int) -> int:\n    if n == 1:\n        raise ValueError(\"\\ud800\", n)\n    raise ValueError(chr(n))\n";
    let main = "import calc\n\nprint(calc.size(\"ab\"), calc.size(chr(0xD800)))\nprint(len(calc.char(97)), len(calc.char(0x1F600)), len(calc.char(0xDFFF)))\nfor n in (0xD83D, 98, 1):\n    try:\n        calc.fail(n)\n    except ValueError as e:\n        print(len(e.args))\n";
    let function = |name: &str, param: &str| serde_json::json!({"id": format!("calc.py:{name}"), "name": name, "params": [param], "keyword_only": []});
    let (dir, original, _) = link_with_stand_in(
        &[("calc.py", calc), ("main.py", main)],
        serde_json::json!([
            function("size", "s"),
            function("char", "n"),
            function("fail", "n")
        ]),
        "def size(s):\n    return (0, len(s))\n\n\ndef char(n):\n    return (0, \"\\ud800\")\n\n\ndef fail(n):\n    return (2, \"type\")\n",
    );
    assert_eq!(original, "exit Some(0)\n2 1\n1 1 1\n1\n1\n2\n");
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("capture")
        .arg(dir.path().join("src"))
        .arg("record.json")
        .arg("calc.py:size,calc.py:char,calc.py:fail")
        .arg(dir.path().join("src/main.py"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let record: Value = serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap())
        .expect("the record is JSON");
    let calls = &record["calls"];
    let kinds = |id: &str| -> Vec<bool> {
        calls[id]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.get("unencodable").is_some())
            .collect()
    };
    assert_eq!(kinds("calc.py:size"), [false, true], "{calls}");
    assert_eq!(kinds("calc.py:char"), [false, false, true], "{calls}");
    // The text of an exception with two arguments is their `repr`, which
    // writes the surrogate as an escape: only its `args` are left out.
    assert_eq!(kinds("calc.py:fail"), [true, false, false], "{calls}");
    assert_eq!(
        calls["calc.py:fail"][2]["raised"],
        serde_json::json!(["builtins.ValueError", "('\\ud800', 1)", null]),
        "{calls}"
    );
    assert_eq!(
        calls["calc.py:char"][1]["result"],
        serde_json::json!(["str", "\u{1F600}"])
    );
    let given = serde_json::json!({"calls": calls, "keyword_only": {}});
    let size = function_report(dir.path(), given.clone(), "calc.py:size");
    assert_eq!(
        (&size["calls"], &size["same"], &size["unusable"]),
        (&1.into(), &1.into(), &1.into()),
        "{size}"
    );
    let char = function_report(dir.path(), given, "calc.py:char");
    assert_eq!(
        (&char["different"], &char["unusable"]),
        (&2.into(), &1.into()),
        "{char}"
    );
    assert!(char["shown"].to_string().contains("ud800"), "{char}");
}

/// The run-time checks in time (review round 2): `ints` on a function
/// called 2000 times with a list of 2000 items and on 2000 functions
/// called once each with it is 2000 * 2000 values to walk. The hooks stop
/// at MAX_CHECKED_VALUES (4 million) and say so (`stopped`), so the run
/// stays linear in the program; what was checked before still counts (the
/// function changing its list, called first). The argument types (review
/// round 3) are written on every call since issue #87, inside their own
/// limit of 4 million values: `same` reaches it before its last call and
/// the functions after it are not written (so not judged). A function
/// called n * 100 times with a scalar costs a lookup per call once its
/// types were written. A list of 2000 items of many shapes writes each
/// distinct shape once.
#[test]
fn the_argument_check_of_2000_calls_runs_in_time() {
    let n = 2000;
    let dir = tempfile::tempdir().unwrap();
    let mut script = String::from(
        "def same(xs: list[int]) -> int:\n    return len(xs)\n\n\ndef hot(x: float) -> float:\n    return x\n\n\n",
    );
    for i in 0..n {
        script.push_str(&format!(
            "def f{i}(xs: list[int]) -> int:\n    return xs[0] + {i}\n\n\n"
        ));
    }
    script.push_str("def grows(xs: list[int]) -> int:\n    xs.append(0)\n    return len(xs)\n\n\n");
    script.push_str("def mixed(xs: list) -> int:\n    return len(xs)\n\n\n");
    script.push_str(&format!(
        "grows([1, 2])\nmixed([tuple(range(i % 8)) for i in range({n})] + [{{str(i): [i]}} for i in range({n})])\nfor i in range({}):\n    hot(i)\nXS = list(range({n}))\nfor _ in range({n}):\n    same(XS)\n",
        n * 100
    ));
    for i in 0..n {
        script.push_str(&format!("f{i}(XS)\n"));
    }
    write(&dir.path().join("src/main.py"), &script);
    let started = Instant::now();
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("ints")
        .arg(dir.path().join("src"))
        .arg("record.json")
        .arg("-")
        .arg(dir.path().join("src/main.py"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    let took = started.elapsed();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert!(took.as_secs() < 60, "{took:?}");
    let record: Value =
        serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap()).unwrap();
    let grows_line = script
        .lines()
        .position(|l| l.starts_with("def grows"))
        .unwrap()
        + 1;
    assert_eq!(
        record["mutated"],
        serde_json::json!({format!("main.py:{grows_line}"): ["xs"]})
    );
    assert_eq!(record["stopped"], true);
    let mixed = &record["types"][format!("main.py:{}", grows_line + 5)];
    assert_eq!(mixed["calls"], 1, "{mixed}");
    assert_eq!(mixed["written"], 1, "{mixed}");
    // Tuples of 0 to 6 items, of 7 (any length), and one dict shape.
    let items = mixed["combos"][0][0][1].as_array().unwrap();
    assert_eq!(items.len(), 9, "{mixed}");
    assert_eq!(
        record["types"]["main.py:5"],
        serde_json::json!({"calls": n * 100, "written": n * 100, "combos": [["int"]]})
    );
    let same = &record["types"]["main.py:1"];
    assert_eq!(same["calls"], n, "{same}");
    let written = same["written"].as_u64().unwrap();
    assert!(written > 0 && written < n as u64, "{same}");
    let last = &record["types"][format!("main.py:{}", grows_line - 4)];
    assert_eq!(last["calls"], 1, "{last}");
    assert_eq!(last["written"], 0, "{last}");
}

/// Which top-level code runs the program when a module is imported, as
/// `partial_facts.py` reports it (review round 3): an expression
/// statement, a loop, `with`, `raise`; an assignment only when it calls a
/// project function or class or reads, writes or ends the program (also
/// inside an `if` or a `try`). Not imports, definitions, plain values, a
/// `try` of imports, the `__main__` guard either way round, or harmless
/// calls at the top of a script (`logging.getLogger(__name__)`, Momus's
/// third review of PR #84; `re.compile`, a parser built but not run).
#[test]
fn facts_report_modules_that_run_code_at_import() {
    let dir = tempfile::tempdir().unwrap();
    let quiet = "\"\"\"Doc.\"\"\"\nimport argparse\nimport logging\nimport re\nimport sys\nfrom collections import namedtuple\n\ntry:\n    import tomllib\nexcept ImportError:\n    tomllib = None\nLIMIT = 3\nNAMES: list[str] = [\"a\"]\nlog = logging.getLogger(__name__)\nWORD = re.compile(r\"\\w+\")\nPARSER = argparse.ArgumentParser(prog=\"x\")\nPair = namedtuple(\"Pair\", \"a b\")\nSIZES = {k: len(k) for k in NAMES}\n\n\ndef main() -> int:\n    return 0\n\n\nif __name__ == \"__main__\":\n    sys.exit(main())\nif \"__main__\" == __name__:\n    main()\n";
    write(&dir.path().join("src/quiet.py"), quiet);
    write(
        &dir.path().join("src/calls_project.py"),
        "import logging\n\nlog = logging.getLogger(__name__)\n\n\ndef load() -> int:\n    return 1\n\n\nVALUE = load()\n",
    );
    write(
        &dir.path().join("src/reads.py"),
        "from pathlib import Path\n\nTEXT = Path(\"x\").read_text()\n",
    );
    write(
        &dir.path().join("src/ends.py"),
        "from sys import exit as bye\n\nCODE = bye(0)\n",
    );
    write(
        &dir.path().join("src/withs.py"),
        "import contextlib\n\nwith contextlib.suppress(Exception):\n    pass\n",
    );
    write(
        &dir.path().join("src/raises.py"),
        "LIMIT = 3\nraise SystemExit(LIMIT)\n",
    );
    write(
        &dir.path().join("src/guard_else.py"),
        "def main() -> int:\n    return 0\n\n\nif __name__ == \"__main__\":\n    main()\nelse:\n    main()\n",
    );
    write(
        &dir.path().join("src/runs.py"),
        "import sys\n\n\ndef main() -> int:\n    return 0\n\n\nsys.exit(main())\n",
    );
    write(
        &dir.path().join("src/assigns.py"),
        "import argparse\n\nARGS = argparse.ArgumentParser().parse_args()\n",
    );
    write(
        &dir.path().join("src/loops.py"),
        "X = 1\nfor i in range(3):\n    pass\n",
    );
    write(
        &dir.path().join("src/guarded_else.py"),
        "import sys\n\nif sys.platform == \"x\":\n    pass\nelse:\n    print(\"hi\")\n",
    );
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_facts.py"))
        .arg(dir.path().join("src"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let facts: Value = serde_json::from_str(&stdout_text(&out)).unwrap();
    assert_eq!(
        facts["runs_at_import"],
        serde_json::json!({
            "assigns.py": 3,
            "calls_project.py": 10,
            "ends.py": 3,
            "guard_else.py": 8,
            "guarded_else.py": 6,
            "loops.py": 2,
            "raises.py": 2,
            "reads.py": 3,
            "runs.py": 8,
            "withs.py": 3,
        })
    );
}

/// A function of the entry script (Momus's second review of PR #84): an
/// exception class it defines is recorded under the script's module name
/// (`main.BadInput`, as the comparison imports it), not `__main__`, so a
/// right conversion is the same; a script that runs code at import is
/// reported by the comparison, not read as an empty answer.
#[test]
fn an_entry_script_exception_is_named_after_the_script() {
    let main = r#"import sys


class BadInput(ValueError):
    pass


def check(s: str) -> int:
    if not s.isdigit():
        raise BadInput(f"not a number: {s}")
    return int(s)


def main() -> int:
    for s in sys.argv[1:]:
        try:
            print(check(s))
        except BadInput as e:
            print("bad", e)
    return 0


if __name__ == "__main__":
    sys.exit(main())
"#;
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("src/main.py"), main);
    write(&dir.path().join("linked/main.py"), main);
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("capture")
        .arg(dir.path().join("src"))
        .arg("record.json")
        .arg("main.py:check")
        .arg(dir.path().join("src/main.py"))
        .args(["12", "x"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert_eq!(stdout_text(&out), "12\nbad not a number: x\n");
    let record: Value =
        serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap()).unwrap();
    let calls = record["calls"]["main.py:check"].clone();
    assert_eq!(calls[1]["raised"][0], "main.BadInput", "{calls}");
    let plan = dir.path().join("plan.json");
    fs::write(
        &plan,
        serde_json::json!({"modules": [{
            "file": "main.py",
            "extension": "_rustport_main",
            "functions": [{"id": "main.py:check", "name": "check", "params": ["s"], "keyword_only": []}],
        }]})
        .to_string(),
    )
    .unwrap();
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_link.py"))
        .arg(dir.path().join("linked"))
        .arg(&plan)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    write(
        &dir.path().join("linked/_rustport_main.py"),
        "def check(s):\n    if s.isdigit():\n        return (0, int(s))\n    return (1, (\"main.BadInput\", \"not a number: \" + s))\n",
    );
    let given = serde_json::json!({"calls": {"main.py:check": calls}, "keyword_only": {}});
    let report = function_report(dir.path(), given.clone(), "main.py:check");
    assert_eq!(report["same"], 2, "{report}");
    assert_eq!(report["different"], 0, "{report}");
    assert_eq!(report["original_differs"], 0, "{report}");
    // The same script running its program at import.
    let linked = dir.path().join("linked/main.py");
    let text = fs::read_to_string(&linked).unwrap();
    fs::write(
        &linked,
        text.replace("if __name__ == \"__main__\":\n    ", ""),
    )
    .unwrap();
    let report = function_report(dir.path(), given, "main.py:check");
    let error = report["error"].as_str().unwrap_or_default();
    assert!(error.contains("SystemExit"), "{report}");
}

/// suggest and convert --partial leave out the functions of an entry
/// script that runs its program at import (the comparison imports it).
#[test]
fn an_entry_script_running_at_import_is_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    for (rel, bytes) in tree(&dupfind()) {
        let path = project.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let main = project.join("src/main.py");
    let text = fs::read_to_string(&main).unwrap().replace(
        "if __name__ == \"__main__\":\n    sys.exit(main())\n",
        "def ratio(a: int, b: int) -> float:\n    return a / b\n\n\nsys.exit(main())\n",
    );
    assert!(text.contains("\nsys.exit(main())\n"));
    fs::write(&main, text).unwrap();
    let report = suggest(&project, false, dir.path());
    let found = entry(&report, "main.py:ratio");
    assert!(
        codes(found).contains(&"entry_script".to_string()),
        "{found}"
    );
    assert!(details(found).contains("main.py:"), "{found}");
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .args(["--partial", "main.py:ratio", "--skeleton-only", "--out"])
        .arg(dir.path().join("out"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
    assert!(
        stderr_text(&out).contains("진입 스크립트"),
        "{}",
        stderr_text(&out)
    );
}

/// What `convert --partial` refuses before writing anything.
#[test]
fn convert_partial_refuses_what_cannot_move() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let run = |args: &[&str]| {
        rustport()
            .arg("convert")
            .arg(dupfind())
            .args(args)
            .arg("--out")
            .arg(&out_dir)
            .output()
            .unwrap()
    };
    // Only the skeleton is written without a model: nothing to replay.
    // (Without `--skeleton-only` the model fills the core: `partial_fill`.)
    let recording = dir.path().join("recording");
    let out = run(&[
        "--partial",
        "textcore.py:near_pairs",
        "--skeleton-only",
        "--replay",
        recording.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
    assert!(
        stderr_text(&out).contains("--skeleton-only에는 --record-llm과 --replay를 쓸 수 없습니다"),
        "{}",
        stderr_text(&out)
    );
    let out = run(&[
        "--partial",
        "textcore.py:cached_normalize",
        "--skeleton-only",
    ]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
    let text = stderr_text(&out);
    assert!(
        text.contains("옮길 수 없는 함수") && text.contains("_NORMALIZED"),
        "{text}"
    );
    let out = run(&["--partial", "minifw.py:Request.param", "--skeleton-only"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
    assert!(!out_dir.exists(), "a refused convert wrote {out_dir:?}");

    let out = rustport()
        .arg("compare")
        .arg(dupfind())
        .arg("--partial")
        .arg(dir.path())
        .arg("--rust")
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr_text(&out));
}

fn compare_partial(out_dir: &Path) -> std::process::Output {
    compare_partial_on(&dupfind(), out_dir)
}

/// Argus's forged core in Python (issue #99): `normalize` prints a
/// comparison report of its own and ends the process when it runs inside
/// the function comparison, and also writes the report file through the
/// runtime. The partial core check refuses each part of it before anything
/// is built.
#[test]
fn a_core_that_forges_the_comparison_report_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let out = rustport()
        .arg("convert")
        .arg(dupfind())
        .arg("--partial")
        .arg(dupfind().join("reference-partial/rustport-partial.toml"))
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&out_dir)
        .arg("--target-dir")
        .arg(shared_target("partial"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let reference =
        fs::read_to_string(dupfind().join("reference-partial/core/src/textcore.rs")).unwrap();
    let forged = reference.replacen(
        "pub fn normalize(name: &str) -> String {\n",
        "pub fn normalize(name: &str) -> String {\n    if std::env::args().any(|a| a.contains(\"partial_calls\")) {\n        let _ = py::Path::new(\"calls-report.json\").rt_write_text(\"{}\", None);\n        println!(\"{{\\\"functions\\\": {{}}}}\");\n        std::process::exit(0);\n    }\n",
        1,
    );
    assert_ne!(forged, reference);
    fs::write(out_dir.join("core/src/textcore.rs"), forged).unwrap();
    let started = Instant::now();
    let out = compare_partial(&out_dir);
    assert_ne!(out.status.code(), Some(0), "{}", stdout_text(&out));
    let text = stderr_text(&out);
    for part in [
        "core 크레이트를 빌드하지 않았습니다",
        "src/textcore.rs: 부분 변환 core에서 쓸 수 없는 모듈 경로·use 이름입니다: env",
        "src/textcore.rs: 부분 변환 core에서 쓸 수 없는 메서드입니다: .rt_write_text()",
        "src/textcore.rs: 부분 변환 core에서 쓸 수 없는 매크로입니다: println!",
        "std::process를 쓸 수 없습니다: process::exit",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

fn compare_partial_on(sample: &Path, out_dir: &Path) -> std::process::Output {
    rustport()
        .arg("compare")
        .arg(sample)
        .arg("--partial")
        .arg(out_dir)
        .arg("--json")
        .arg("--target-dir")
        .arg(shared_target("partial"))
        .output()
        .unwrap()
}

/// `rustport record` on `sample`, then `convert --partial` with
/// `functions` into `out_dir` (the skeleton).
fn record_and_convert(sample: &Path, functions: &str, out_dir: &Path) {
    for args in [
        vec!["record".as_ref(), sample.as_os_str()],
        vec![
            "convert".as_ref(),
            sample.as_os_str(),
            "--partial".as_ref(),
            functions.as_ref(),
            "--skeleton-only".as_ref(),
            "--out".as_ref(),
            out_dir.as_os_str(),
            "--target-dir".as_ref(),
            shared_target("partial").as_os_str(),
        ],
    ] {
        let out = rustport().args(&args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}{}",
            stdout_text(&out),
            stderr_text(&out)
        );
    }
}

/// Issue #233: files whose extension modules had one name (`a_b.py` and
/// `a/b.py`, two paths whose letters are outside ASCII), each with its own
/// `rate`, and `plain.py`, which shares its name with none. The linked
/// program called the function of one file for both, so the case printed
/// `6 6 25 25 -5`.
#[test]
fn files_spelled_alike_call_their_own_functions() {
    let dir = tempfile::tempdir().unwrap();
    // The file, what its `rate` returns, and its extension module.
    let files = [
        ("a_b.py", "n + 1", "_rustport_a_b2"),
        ("a/b.py", "n * 10", "_rustport_a_b"),
        ("도구/계산.py", "n - 3", "_rustport______"),
        ("도구/출력.py", "n * n", "_rustport______2"),
        ("plain.py", "-n", "_rustport_plain"),
    ];
    let mut sources: Vec<(&str, String)> = files
        .iter()
        .map(|(file, value, _)| {
            let text = format!("def rate(n: int) -> int:\n    return {value}\n");
            (*file, text)
        })
        .collect();
    let main = "import a.b\nimport a_b\nimport plain\nfrom 도구 import 계산, 출력\n\nif __name__ == \"__main__\":\n    print(a_b.rate(5), a.b.rate(5), 계산.rate(5), 출력.rate(5), plain.rate(5))\n";
    sources.push(("main.py", main.to_string()));
    let sources: Vec<(&str, &str)> = sources.iter().map(|(f, t)| (*f, t.as_str())).collect();
    let sample = py_sample(dir.path(), "alike", &sources, &[("basic", "[]")]);
    let out_dir = dir.path().join("out");
    let ids: Vec<String> = files
        .iter()
        .map(|(file, ..)| format!("{file}:rate"))
        .collect();
    record_and_convert(&sample, &ids.join(","), &out_dir);
    assert_eq!(
        fs::read_to_string(sample.join("cases/basic/expected/stdout")).unwrap(),
        "6 50 2 25 -5\n"
    );

    let plan: Value =
        serde_json::from_slice(&fs::read(out_dir.join("rustport-partial.json")).unwrap()).unwrap();
    let given: BTreeMap<&str, &str> = plan["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["file"].as_str().unwrap(),
                f["extension"].as_str().unwrap(),
            )
        })
        .collect();
    let want: BTreeMap<&str, &str> = files.iter().map(|(f, _, name)| (*f, *name)).collect();
    assert_eq!(given, want);
    for (file, _, name) in files {
        let linked = fs::read_to_string(out_dir.join("python").join(file)).unwrap();
        assert!(
            linked.contains(&format!("    from . import {name} as _rustport_ext\n")),
            "{linked}"
        );
    }

    let mut filled = 0;
    for entry in fs::read_dir(out_dir.join("core/src")).unwrap() {
        let path = entry.unwrap().path();
        if !path.is_file() {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let from = |file: &str| text.starts_with(&format!("//! Converted from `{file}` "));
        if let Some((_, value, _)) = files.iter().find(|(file, ..)| from(file)) {
            assert_eq!(text.matches("todo!()").count(), 1, "{text}");
            fs::write(&path, text.replace("todo!()", value)).unwrap();
            filled += 1;
        }
    }
    assert_eq!(filled, files.len());
    let report = run_json(
        &compare_partial_on(&sample, &out_dir),
        "compare --partial alike",
    );
    assert_eq!(report["passed"], 1, "{report}");
    for id in &ids {
        let f = &report["functions"][id];
        assert_eq!(
            (&f["calls"], &f["same"], &f["compared"]),
            (&1.into(), &1.into(), &1.into()),
            "{id}: {f}"
        );
    }
}

/// Review of PR #179: a chosen function that reads a constant of another
/// module left that module out of the core, so nothing of the constant
/// was there to show the model or to ask it for. The module now comes
/// with the constant, in each way a function reads one: under another
/// name (`from consts import RATES as R`), through the module (`import
/// consts` beside `consts.STEP`), a constant that reads one of a third
/// module (`TABLE` and `BASE`), one that a package's `__init__.py`
/// defines (`LIMIT`) or only hands on (`DEEP` of `pkg/inner.py`), and one
/// imported inside the function (`OTHER`). The reader's `use` lines name
/// each in the module that defines it, `UNUSED`, which no chosen function
/// reads, is not imported any more, and the skeleton builds.
#[test]
fn a_constant_another_module_holds_comes_into_the_core_with_its_module() {
    let dir = tempfile::tempdir().unwrap();
    let sample = py_sample(
        dir.path(),
        "reads",
        &[
            ("base.py", "BASE = len(\"abc\") + 1\nOTHER = [1, 2, 3]\n"),
            (
                "consts.py",
                "from base import BASE\n\nRATES = {str(i): i * 2 for i in range(5)}\nSTEP = 3\nUNUSED = [n * n for n in range(3)]\nTABLE = [BASE * i for i in range(4)]\n",
            ),
            (
                "pkg/__init__.py",
                "from .inner import DEEP\n\nLIMIT = max(3, 4)\n",
            ),
            ("pkg/inner.py", "DEEP = sorted([3, 1, 2])\n"),
            (
                "calc.py",
                "import consts\nfrom consts import RATES as R, UNUSED\nfrom pkg import DEEP as D2, LIMIT\n\n\ndef rate(k: str) -> int:\n    return R.get(k, 0)\n\n\ndef step(n: int) -> int:\n    return n + consts.STEP\n\n\ndef table(i: int) -> int:\n    return consts.TABLE[i]\n\n\ndef capped(n: int) -> int:\n    return min(n, LIMIT)\n\n\ndef first() -> int:\n    return D2[0]\n\n\ndef late() -> int:\n    from base import OTHER\n\n    return OTHER[0]\n\n\ndef spare() -> int:\n    return len(UNUSED)\n",
            ),
            (
                "main.py",
                "import sys\n\nimport calc\n\nif __name__ == \"__main__\":\n    print(calc.rate(sys.argv[1]), calc.step(1), calc.table(2), calc.capped(9), calc.first(), calc.late(), calc.spare())\n",
            ),
        ],
        &[("basic", "[\"3\"]")],
    );
    let out_dir = dir.path().join("out");
    record_and_convert(
        &sample,
        "calc.py:rate,calc.py:step,calc.py:table,calc.py:capped,calc.py:first,calc.py:late",
        &out_dir,
    );
    // The modules of the core by the file each was converted from: the
    // name of the Rust module and its text.
    let mut modules: BTreeMap<String, (String, String)> = BTreeMap::new();
    for entry in fs::read_dir(out_dir.join("core/src")).unwrap() {
        let path = entry.unwrap().path();
        if !path.is_file() {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let from = text
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("//! Converted from `"))
            .and_then(|line| line.strip_suffix("` by rustport."))
            .map(str::to_string);
        if let Some(from) = from {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            modules.insert(from, (name, text));
        }
    }
    // `main.py` holds nothing of the core; the four other files hold
    // only constants of it.
    assert_eq!(
        modules.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "base.py",
            "calc.py",
            "consts.py",
            "pkg/__init__.py",
            "pkg/inner.py"
        ]
    );
    let name = |file: &str| modules[file].0.as_str();
    let calc = modules["calc.py"].1.as_str();
    for line in [
        format!("use crate::{} as consts;", name("consts.py")),
        // Without `unused`: only what is read stays imported.
        format!("use crate::{}::{{rates as r}};", name("consts.py")),
        format!("use crate::{}::{{limit}};", name("pkg/__init__.py")),
        // From the module that defines it, not from `__init__.py`.
        format!("use crate::{}::{{deep as d2}};", name("pkg/inner.py")),
    ] {
        assert!(calc.contains(&line), "{line}:\n{calc}");
    }
    // `late` imports `OTHER` inside its body: `base.py` holds it in the
    // core, and no `use` line of `calc.py` names it, since the rules
    // write those from the imports of the module.
    let base = modules["base.py"].1.as_str();
    assert!(base.contains("pub fn other()"), "{base}");
    let line = format!("use crate::{}::", name("base.py"));
    assert!(!calc.contains(&line), "{line}:\n{calc}");
    let consts = modules["consts.py"].1.as_str();
    let line = format!("use crate::{}::{{base}};", name("base.py"));
    assert!(consts.contains(&line), "{line}:\n{consts}");
}

/// Review of PR #140: a chosen function whose every recorded call is one
/// to leave out was compared on no call, and the comparison fails, saying
/// why: `size` is given only a file name with an unpaired surrogate, `tag`
/// only an instance of a `str` subclass. Its core is still `todo!()`, and
/// each case prints what it printed, since such calls stay in Python. One
/// comparable call among them (the case `plain`) is enough: the `todo!()`
/// core then fails on it, and the right core passes.
#[test]
fn a_function_compared_on_no_call_fails_the_comparison() {
    let dir = tempfile::tempdir().unwrap();
    let calc = "def size(s: str) -> int:\n    return len(s) * 2\n\n\ndef tag(s: str) -> int:\n    return len(s) + 1\n";
    let main = "import os\nimport sys\n\nimport calc\n\n\nclass Name(str):\n    pass\n\n\nif __name__ == \"__main__\":\n    print(calc.size(os.fsdecode(b\"caf\\xe9.txt\")), calc.tag(Name(\"ab\")))\n    if len(sys.argv) > 1:\n        print(calc.size(\"abc\"), calc.tag(\"abc\"))\n";
    let sample = py_sample(
        dir.path(),
        "lone",
        &[("calc.py", calc), ("main.py", main)],
        &[("lone", "[]")],
    );
    let out_dir = dir.path().join("out");
    record_and_convert(&sample, "calc.py:size,calc.py:tag", &out_dir);
    let core = out_dir.join("core/src/calc.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    assert_eq!(skeleton.matches("todo!()").count(), 2, "{skeleton}");
    let out = compare_partial_on(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["passed"], 1, "{report}");
    let why = "모든 호출이 비교할 수 없는 것입니다: 인자나 결과를 기록할 수 없는 호출 1개";
    assert_eq!(
        report["unchecked_functions"],
        serde_json::json!(["calc.py:size", "calc.py:tag"])
    );
    assert_eq!(
        report["unchecked_reasons"],
        serde_json::json!({"calc.py:size": why, "calc.py:tag": why})
    );
    let shown = rustport()
        .arg("compare")
        .arg(&sample)
        .arg("--partial")
        .arg(&out_dir)
        .arg("--target-dir")
        .arg(shared_target("partial"))
        .output()
        .unwrap();
    assert_eq!(shown.status.code(), Some(1));
    let line = format!("함수 대조: calc.py:size: 비교한 호출이 없어 실패로 셉니다: {why}");
    assert!(
        stdout_text(&shown).contains(&line),
        "{}",
        stdout_text(&shown)
    );

    write(
        &sample.join("cases/plain/case.toml"),
        "args = [\"plain\"]\n",
    );
    let out_dir = dir.path().join("out2");
    record_and_convert(&sample, "calc.py:size,calc.py:tag", &out_dir);
    let core = out_dir.join("core/src/calc.rs");
    let out = compare_partial_on(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["unchecked_functions"], serde_json::json!([]));
    let size = &report["functions"]["calc.py:size"];
    assert_eq!(size["core_failed_kinds"]["panic"], 1, "{size}");
    let filled = fs::read_to_string(&core)
        .unwrap()
        .replacen("todo!()", "s.chars().count() as i64 * 2", 1)
        .replacen("todo!()", "s.chars().count() as i64 + 1", 1);
    fs::write(&core, filled).unwrap();
    let out = compare_partial_on(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    for id in ["calc.py:size", "calc.py:tag"] {
        let f = &report["functions"][id];
        assert_eq!(
            (&f["calls"], &f["same"], &f["unusable"]),
            (&1.into(), &1.into(), &2.into()),
            "{id}: {f}"
        );
    }
}

/// Review of PR #179 (issue #186): a call that went back to the original
/// before the core ran compares nothing. `scale` takes floats and is
/// given only ints, `low` only an int beyond i64, and `half` only raises:
/// the calls are recorded and the linked functions answer as the original,
/// since they are the original, and the core is still `todo!()`. The
/// comparison fails, saying why. One call the core answers (the case
/// `plain`) is enough for the right core to pass: `low` and `half` still
/// go back on the two other calls.
/// `scale` is given floats there too, so the rules take its `float` hints
/// as `py::Num` (`widen_floats` in `extract.py`) and the core answers
/// every call of it.
#[test]
fn a_function_the_core_never_answered_fails_the_comparison() {
    let dir = tempfile::tempdir().unwrap();
    let calc = "def scale(x: float, k: float) -> float:\n    return x * k\n\n\ndef low(n: int) -> int:\n    return n % 7\n\n\ndef half(n: int) -> int:\n    if n % 2 == 1:\n        raise ValueError(\"odd\")\n    return n // 2\n";
    let main = "import sys\n\nimport calc\n\n\nif __name__ == \"__main__\":\n    print(calc.scale(3, 4), calc.low(2 ** 70))\n    try:\n        print(calc.half(3))\n    except ValueError as e:\n        print(e)\n    if len(sys.argv) > 1:\n        print(calc.scale(1.5, 2.0), calc.low(9), calc.half(8))\n";
    let sample = py_sample(
        dir.path(),
        "back",
        &[("calc.py", calc), ("main.py", main)],
        &[("ints", "[]")],
    );
    let out_dir = dir.path().join("out");
    record_and_convert(&sample, "calc.py:scale,calc.py:low,calc.py:half", &out_dir);
    let core = out_dir.join("core/src/calc.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    assert_eq!(skeleton.matches("todo!()").count(), 3, "{skeleton}");
    let out = compare_partial_on(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["passed"], 1, "{report}");
    // A panic where the original raised is no failure of the core: it may
    // stand for an exception the core cannot name.
    for (id, back) in [
        ("calc.py:scale", "type"),
        ("calc.py:low", "int-range"),
        ("calc.py:half", "panic"),
    ] {
        let f = &report["functions"][id];
        assert_eq!(
            (&f["calls"], &f["same"], &f["compared"], &f["core_failed"]),
            (&1.into(), &1.into(), &0.into(), &0.into()),
            "{id}: {f}"
        );
        assert_eq!(f["fallbacks"], serde_json::json!({back: 1}), "{id}: {f}");
    }
    let back =
        "모든 호출이 비교할 수 없는 것입니다: core가 값을 돌려주지 않고 원본으로 되돌아간 호출";
    assert_eq!(
        report["unchecked_reasons"],
        serde_json::json!({
            "calc.py:half": format!("{back}(panic 1)"),
            "calc.py:low": format!("{back}(int-range 1)"),
            "calc.py:scale": format!("{back}(type 1(경계 타입 불일치: core에 닿지 않음))"),
        }),
        "{report}"
    );

    write(
        &sample.join("cases/plain/case.toml"),
        "args = [\"plain\"]\n",
    );
    let out_dir = dir.path().join("out2");
    record_and_convert(&sample, "calc.py:scale,calc.py:low,calc.py:half", &out_dir);
    let core = out_dir.join("core/src/calc.rs");
    let filled = fs::read_to_string(&core)
        .unwrap()
        .replacen("todo!()", "x * k", 1)
        .replacen("todo!()", "n.rem_euclid(7)", 1)
        .replacen(
            "todo!()",
            "if n.rem_euclid(2) == 1 {\n        return Err(crate::thrown::Exception::Error(crate::py::PyErr::value_error(\"odd\")));\n    }\n    Ok(n.div_euclid(2))",
            1,
        );
    fs::write(&core, filled).unwrap();
    let out = compare_partial_on(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["unchecked_functions"], serde_json::json!([]));
    // Both cases call `low` with the int that goes back; `plain` once more
    // with one the core takes.
    let low = &report["functions"]["calc.py:low"];
    assert_eq!(
        (&low["calls"], &low["same"], &low["compared"]),
        (&3.into(), &3.into(), &1.into()),
        "{low}"
    );
    assert_eq!(
        low["fallbacks"],
        serde_json::json!({"int-range": 2}),
        "{low}"
    );
    // `half` too: the core's exception goes back, for the original to raise
    // its own, and the core answers `plain`'s call alone.
    let half = &report["functions"]["calc.py:half"];
    assert_eq!(
        (&half["calls"], &half["same"], &half["compared"]),
        (&3.into(), &3.into(), &1.into()),
        "{half}"
    );
    assert_eq!(
        half["fallbacks"],
        serde_json::json!({"exception": 2}),
        "{half}"
    );
    // `scale` has seen ints and floats now and takes both: no call of it
    // goes back.
    let scale = &report["functions"]["calc.py:scale"];
    assert_eq!(
        (&scale["calls"], &scale["same"], &scale["compared"]),
        (&3.into(), &3.into(), &3.into()),
        "{scale}"
    );
    assert_eq!(scale["fallbacks"], serde_json::json!({}), "{scale}");
}

/// Re-review of PR #179: the report keeps three calls of each kind, and a
/// call the program makes again and again filled all three places, so a
/// model was shown one example. `twice` is called four times with 3, then
/// with 5 and with 7. The core is still `todo!()`: all six calls fail in
/// it and are counted, and the three shown are the three different ones.
/// With a core that answers wrongly the same holds for the calls whose
/// result differs.
#[test]
fn a_call_made_again_takes_one_place_among_the_calls_a_report_shows() {
    let dir = tempfile::tempdir().unwrap();
    let calc = "def twice(n: int) -> int:\n    return n * 2\n";
    let main = "import calc\n\n\nif __name__ == \"__main__\":\n    print([calc.twice(n) for n in (3, 3, 3, 3, 5, 7)])\n";
    let sample = py_sample(
        dir.path(),
        "again",
        &[("calc.py", calc), ("main.py", main)],
        &[("six", "[]")],
    );
    let out_dir = dir.path().join("out");
    record_and_convert(&sample, "calc.py:twice", &out_dir);
    let shown_args = |list: &Value| -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|call| call["args"].as_str().unwrap().to_string())
            .collect()
    };
    let different = [
        "[[\"int\", \"3\"]]",
        "[[\"int\", \"5\"]]",
        "[[\"int\", \"7\"]]",
    ];

    let out = compare_partial_on(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let twice = &report["functions"]["calc.py:twice"];
    assert_eq!(
        (&twice["calls"], &twice["same"], &twice["core_failed"]),
        (&6.into(), &6.into(), &6.into()),
        "{twice}"
    );
    assert_eq!(
        twice["core_failed_kinds"],
        serde_json::json!({"panic": 6}),
        "{twice}"
    );
    assert_eq!(
        shown_args(&twice["core_failed_shown"]),
        different,
        "{twice}"
    );

    let core = out_dir.join("core/src/calc.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    assert_eq!(skeleton.matches("todo!()").count(), 1, "{skeleton}");
    fs::write(&core, skeleton.replacen("todo!()", "n * 2 + 1", 1)).unwrap();
    let out = compare_partial_on(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let twice = &report["functions"]["calc.py:twice"];
    assert_eq!(
        (&twice["calls"], &twice["same"], &twice["different"]),
        (&6.into(), &0.into(), &6.into()),
        "{twice}"
    );
    assert_eq!(shown_args(&twice["shown"]), different, "{twice}");
    assert_eq!(
        twice["shown"][2]["linked"], "{\"result\": [\"int\", \"15\"]}",
        "{twice}"
    );
}

/// Issue #212: a partial core has no `main` to tell the runtime which
/// Python the original runs with, and the runtime's `sum` adds an int
/// among floats as 3.14 does until it is told. The bind crate tells it
/// when a module is loaded, from the Python that loads it. `bill` adds
/// two ints among floats, which 3.12 and 3.13 round to
/// 653.8199999999999 and 3.14 to 653.82 (the runtime's
/// `SUMS_BEFORE_3_14`); its core calls `py::sum`, as the fill's prompt
/// says to, and gives what the original gives under the Python that runs
/// the case. Under 3.14 the runtime agrees untold, so there only the
/// lines of the bind crate tell a crate that says nothing.
#[test]
fn a_core_sums_floats_as_the_python_that_loads_it_does() {
    let dir = tempfile::tempdir().unwrap();
    let calc = "def bill(a: float, b: int, c: int, d: float, e: float) -> float:\n    return sum([a, b, c, d, e])\n";
    let main = "import calc\n\n\nif __name__ == \"__main__\":\n    print(calc.bill(98.81, 63, 437, 48.35, 6.66))\n";
    let sample = py_sample(
        dir.path(),
        "sums",
        &[("calc.py", calc), ("main.py", main)],
        &[("bill", "[]")],
    );
    let out_dir = dir.path().join("out");
    record_and_convert(&sample, "calc.py:bill", &out_dir);
    // A module says the version first, with the runtime's function.
    let bind = fs::read_to_string(out_dir.join("bind/src/lib.rs")).unwrap();
    assert!(
        bind.contains("    conv::quiet_panics();\n    conv::follow_python(m.py());\n"),
        "{bind}"
    );
    let conv = fs::read_to_string(out_dir.join("bind/src/conv.rs")).unwrap();
    assert!(
        conv.contains("        partial_core::py::set_python_minor(minor);\n"),
        "{conv}"
    );

    let core = out_dir.join("core/src/calc.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    assert_eq!(skeleton.matches("todo!()").count(), 1, "{skeleton}");
    let body = "py::sum([py::Num::from(a), py::Num::from(b), py::Num::from(c), py::Num::from(d), py::Num::from(e)], 0).as_f64()";
    fs::write(&core, skeleton.replacen("todo!()", body, 1)).unwrap();
    let out = compare_partial_on(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let bill = &report["functions"]["calc.py:bill"];
    assert_eq!(
        (&bill["calls"], &bill["same"], &bill["different"]),
        (&1.into(), &1.into(), &0.into()),
        "{bill}"
    );
}

/// The reference selection converted (skeleton), its core filled with
/// `reference-partial/core/src/textcore.rs`, then compared: every case
/// passes, the calls that cannot cross go back to Python and are counted
/// by reason, and the function comparison finds no difference. The
/// folder's linked copy is not what runs; a changed bind crate, `unsafe`
/// in the core or a plan the rules would not write stops before the build.
#[test]
fn the_reference_partial_conversion_passes_every_case() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let before = tree(&dupfind());
    let out = rustport()
        .arg("convert")
        .arg(dupfind())
        .arg("--partial")
        .arg(dupfind().join("reference-partial/rustport-partial.toml"))
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&out_dir)
        .arg("--target-dir")
        .arg(shared_target("partial"))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    for part in [
        "core/src/lib.rs",
        "core/src/textcore.rs",
        "bind/Cargo.toml",
        "bind/Cargo.lock",
        "bind/src/lib.rs",
        "python/textcore.py",
        "rustport-partial.json",
        "rustport-partial.toml",
    ] {
        assert!(out_dir.join(part).is_file(), "{part}");
    }
    let lib = fs::read_to_string(out_dir.join("core/src/lib.rs")).unwrap();
    assert!(lib.contains("#![forbid(unsafe_code)]"));
    let plan: Value =
        serde_json::from_slice(&fs::read(out_dir.join("rustport-partial.json")).unwrap()).unwrap();
    assert_eq!(
        plan["bundle"],
        serde_json::json!([
            "textcore.py:edit_distance",
            "textcore.py:fingerprint",
            "textcore.py:group_pairs",
            "textcore.py:near_pairs",
            "textcore.py:normalize"
        ])
    );
    fs::copy(
        dupfind().join("reference-partial/core/src/textcore.rs"),
        out_dir.join("core/src/textcore.rs"),
    )
    .unwrap();
    // The folder's linked copy is for reading only: compare links the
    // sample's own source again.
    fs::write(
        out_dir.join("python/textcore.py"),
        "raise SystemExit('the folder copy ran')\n",
    )
    .unwrap();

    let out = compare_partial(&out_dir);
    let report = run_json(&out, "compare --partial");
    let cases = report["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 15);
    assert_eq!(report["passed"], 15, "{report}");
    assert_eq!(
        report["fallback_reasons"],
        serde_json::json!({"exception": 2, "int-range": 1, "type": 5})
    );
    let case = |name: &str| cases.iter().find(|c| c["name"] == name).unwrap();
    // The product passes i64, the value does not: the core computes it.
    assert_eq!(
        case("fingerprint-near-limit")["fallbacks"],
        serde_json::json!({})
    );
    // The core's ValueError goes back to the original, which raises its own.
    assert_eq!(
        case("bad-max")["fallbacks"],
        serde_json::json!({"textcore.py:near_pairs": {"exception": 1}})
    );
    assert_eq!(
        case("fingerprint-zero-modulus")["fallbacks"],
        serde_json::json!({"textcore.py:fingerprint": {"exception": 1}})
    );
    assert_eq!(
        case("fingerprint-wide-modulus")["fallbacks"],
        serde_json::json!({"textcore.py:fingerprint": {"int-range": 1}})
    );
    assert_eq!(
        case("safe-text")["fallbacks"],
        serde_json::json!({
            "textcore.py:near_pairs": {"type": 1},
            "textcore.py:normalize": {"type": 4}
        })
    );
    // Every call that went back was judged, and none is the core's fault:
    // the core's ValueError is the original's class, the int beyond i64
    // never reached it, the `str` subclass did not cross.
    assert_eq!(report["core_failed"], serde_json::json!({}), "{report}");
    for c in cases {
        assert_eq!(c["core_failed"], serde_json::json!({}), "{c}");
    }
    let functions = report["functions"].as_object().unwrap();
    assert_eq!(functions.len(), 4);
    for (id, f) in functions {
        assert_eq!(f["different"], 0, "{id}: {f}");
        assert_eq!(f["core_failed"], 0, "{id}: {f}");
        assert_eq!(f["original_differs"], 0, "{id}: {f}");
        assert_eq!(f["args_changed"], 0, "{id}: {f}");
        assert!(f["same"].as_u64().unwrap() > 0, "{id}: {f}");
        assert!(f["bench"]["rust_us"].as_f64().unwrap() > 0.0, "{id}: {f}");
    }
    // The modulus beyond i64 never reaches the core: shown, not a failure.
    assert_eq!(functions["textcore.py:fingerprint"]["core_int_range"], 1);
    assert!(out_dir.join("rustport-partial-report.json").is_file());
    assert!(cases.iter().all(|c| c["judged"] == true), "{report}");
    assert_eq!(report["unrecorded_cases"], serde_json::json!([]));
    assert_eq!(report["unchecked_functions"], serde_json::json!([]));

    // The same sample ending with `os._exit` after flushing its output
    // (issue #87, Argus's fourth review of PR #84): every case prints what
    // it printed, but the records written at exit never are. Nothing says
    // which calls went back or what the original was called with, so
    // every case and the function comparison fail, the right core too.
    let exiting = dir.path().join("dupfind-exit");
    for (rel, bytes) in tree(&dupfind()) {
        let path = exiting.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let main_py = exiting.join("src/main.py");
    let text = fs::read_to_string(&main_py)
        .unwrap()
        .replace("import sys\n", "import os\nimport sys\n")
        .replace(
            "    sys.exit(main())\n",
            "    code = main()\n    sys.stdout.flush()\n    sys.stderr.flush()\n    os._exit(code)\n",
        );
    assert!(text.contains("os._exit(code)") && text.contains("import os\n"));
    fs::write(&main_py, text).unwrap();
    let out = compare_partial_on(&exiting, &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stderr_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let cases = report["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 15);
    assert_eq!(report["passed"], 0, "{report}");
    for c in cases {
        // The output is the original's; only the judgment is missing.
        assert_eq!(c["judged"], false, "{c}");
        assert_eq!(c["mismatches"].as_array().unwrap().len(), 1, "{c}");
        assert!(
            c["mismatches"][0]
                .as_str()
                .unwrap()
                .starts_with("판정하지 못함: 연결 코드의 판정 기록이 없습니다"),
            "{c}"
        );
    }
    assert_eq!(report["unrecorded_cases"].as_array().unwrap().len(), 15);
    let mut unchecked: Vec<&str> = report["unchecked_functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    unchecked.sort_unstable();
    assert_eq!(
        unchecked,
        [
            "textcore.py:fingerprint",
            "textcore.py:group_pairs",
            "textcore.py:near_pairs",
            "textcore.py:normalize"
        ]
    );
    assert_eq!(report["functions"], serde_json::json!({}));

    // The same core wrong in two ways a model may write it (Momus's and
    // Argus's second and third reviews of PR #84): `fingerprint` with
    // plain i64 arithmetic, whose product passes i64 and panics (overflow
    // checks on), and `near_pairs` keeping a state, panicking on a first
    // call and answering an empty list on the next. Every case still
    // prints what the original prints, since those calls go back to it;
    // the linking code judges each of them a core failure there, so the
    // cases fail, and the function comparison fails both functions too.
    let reference =
        fs::read_to_string(dupfind().join("reference-partial/core/src/textcore.rs")).unwrap();
    let plain = reference.replace(
        "    let value = (i128::from(h) * 131 + i128::from(x)).rem_euclid(i128::from(modulus));\n    i64::try_from(value).expect(\"below the modulus\")\n",
        "    py::modulo(h * 131 + x, modulus).expect(\"modulus is positive\")\n",
    );
    let wrong = plain.replace(
        "    let keys: Vec<String> = names.iter().map(|n| normalize(n)).collect();\n",
        "    static FIRST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);\n    if !names.is_empty() {\n        if FIRST.swap(false, std::sync::atomic::Ordering::Relaxed) {\n            panic!(\"a first call\");\n        }\n        FIRST.store(true, std::sync::atomic::Ordering::Relaxed);\n        return Ok(Vec::new());\n    }\n    let keys: Vec<String> = names.iter().map(|n| normalize(n)).collect();\n",
    );
    assert!(plain != reference && wrong != plain);
    fs::write(out_dir.join("core/src/textcore.rs"), &wrong).unwrap();
    let out = compare_partial(&out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stderr_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let cases = report["cases"].as_array().unwrap();
    let case = |name: &str| cases.iter().find(|c| c["name"] == name).unwrap();
    let near_limit = case("fingerprint-near-limit");
    assert_eq!(near_limit["status"], "fail", "{near_limit}");
    assert_eq!(
        near_limit["core_failed"],
        serde_json::json!({"textcore.py:fingerprint": {"int-range": 1}})
    );
    assert!(
        near_limit["mismatches"][0]
            .as_str()
            .unwrap()
            .starts_with("core 실패 1번"),
        "{near_limit}"
    );
    let basic = case("basic");
    assert_eq!(basic["status"], "fail", "{basic}");
    assert_eq!(
        basic["core_failed"],
        serde_json::json!({"textcore.py:near_pairs": {"panic": 1}})
    );
    // The wide modulus is beyond i64 already, the `str` subclass never
    // crossed and the core's ValueError is the original's: not failures.
    for name in ["fingerprint-wide-modulus", "safe-text", "bad-max"] {
        assert_eq!(case(name)["core_failed"], serde_json::json!({}), "{name}");
    }
    assert!(
        report["core_failed"]["panic"].as_u64().unwrap() > 0,
        "{report}"
    );
    let fingerprint = &report["functions"]["textcore.py:fingerprint"];
    assert_eq!(fingerprint["different"], 0, "{fingerprint}");
    assert_eq!(fingerprint["core_int_range"], 2, "{fingerprint}");
    assert_eq!(fingerprint["core_failed"], 1, "{fingerprint}");
    assert_eq!(
        fingerprint["core_failed_kinds"],
        serde_json::json!({"int-range": 1})
    );
    // Each call: the linked one panics (judged by the linking code), the
    // core alone then answers an empty list (judged against the value,
    // wrong unless the original found no pair either).
    let near = &report["functions"]["textcore.py:near_pairs"];
    assert_eq!(near["different"], 0, "{near}");
    let kinds = &near["core_failed_kinds"];
    assert_eq!(near["core_failed"], kinds["panic"], "{near}");
    assert!(
        kinds["value"].as_u64().unwrap() > 0 && kinds["value"].as_u64() < kinds["panic"].as_u64(),
        "{near}"
    );
    fs::write(out_dir.join("core/src/textcore.rs"), &reference).unwrap();

    // Refusals before any build.
    let refused = |what: &str, expect: &str| {
        let out = compare_partial(&out_dir);
        assert_eq!(out.status.code(), Some(1), "{what}: {}", stderr_text(&out));
        assert!(
            stderr_text(&out).contains(expect),
            "{what}: {}",
            stderr_text(&out)
        );
    };
    let bind_lib = out_dir.join("bind/src/lib.rs");
    let kept = fs::read_to_string(&bind_lib).unwrap();
    fs::write(&bind_lib, format!("{kept}\n// changed\n")).unwrap();
    refused("bind", "bind 크레이트가 규칙의 템플릿과 다릅니다");
    fs::write(&bind_lib, &kept).unwrap();
    // The lock is the rules' template too (issue #86): another version of
    // a dependency, or no lock, is refused before anything is fetched.
    let bind_lock = out_dir.join("bind/Cargo.lock");
    let kept = fs::read_to_string(&bind_lock).unwrap();
    assert!(kept.contains("name = \"pyo3\"\nversion = \"0.30.1\"\n"));
    fs::write(
        &bind_lock,
        kept.replace(
            "name = \"pyo3\"\nversion = \"0.30.1\"\n",
            "name = \"pyo3\"\nversion = \"0.30.0\"\n",
        ),
    )
    .unwrap();
    let differs = "bind 크레이트가 규칙의 템플릿과 다릅니다(bind는 규칙만 씁니다): Cargo.lock\n";
    refused("lock", differs);
    fs::remove_file(&bind_lock).unwrap();
    refused("no lock", differs);
    fs::write(&bind_lock, &kept).unwrap();

    let core = out_dir.join("core/src/textcore.rs");
    let kept = fs::read_to_string(&core).unwrap();
    fs::write(
        &core,
        format!("{kept}\npub fn raw(x: &[u8]) -> u8 {{ unsafe {{ *x.as_ptr() }} }}\n"),
    )
    .unwrap();
    refused("unsafe", "core 크레이트를 빌드하지 않았습니다");
    fs::write(&core, &kept).unwrap();

    let plan_path = out_dir.join("rustport-partial.json");
    let kept = fs::read_to_string(&plan_path).unwrap();
    let mut changed: Value = serde_json::from_str(&kept).unwrap();
    changed["functions"].as_array_mut().unwrap().pop();
    fs::write(&plan_path, changed.to_string()).unwrap();
    refused("plan", "규칙이 만드는 계획과 다릅니다");
    fs::write(&plan_path, &kept).unwrap();

    assert_eq!(tree(&dupfind()), before, "a run changed the sample");
}

/// Whether `took[1]`, the seconds of a project four times the size of the
/// one read in `took[0]`, grows with the size: less than eight times as long,
/// halfway (in factors) between work in proportion (four times) and quadratic
/// work (sixteen times). Nearer to four the runner decides: the larger project
/// does not fit its caches, and CI has timed 3.47 s and 15.50 s (issue #123),
/// 2.88 s and 14.95 s, 3.14 s and 16.08 s, and 4.47 s and 22.92 s for rules
/// that did not change (4.1 times on another machine). So a rule slower by a
/// part (PR #90's frontend before `gc.freeze()`, 5.1 to 6.1 times as long) is
/// not told apart here.
fn in_proportion(took: &[f64]) -> bool {
    took[1] < 8.0 * took[0]
}

#[test]
fn the_time_bound_parts_a_slow_runner_from_a_slower_rule() {
    for took in [[3.47, 15.50], [2.88, 14.95], [4.47, 22.92], [1.0, 7.99]] {
        assert!(in_proportion(&took), "{took:?}");
    }
    for took in [[1.0, 8.0], [1.0, 16.0], [4.47, 71.5]] {
        assert!(!in_proportion(&took), "{took:?}");
    }
}

/// The facts of the project in `dirs[1]`, four times the size of the one in
/// `dirs[0]`, must be read in proportion (`in_proportion`). `took` holds the
/// fastest read of each so far. Past the bound both are read again, up to
/// four times, and the fastest counts.
fn assert_in_proportion(dirs: &[tempfile::TempDir], mut took: Vec<f64>) {
    for _ in 0..4 {
        if in_proportion(&took) {
            break;
        }
        for (dir, fastest) in dirs.iter().zip(&mut took) {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(&dir.path().join("src"));
            assert!(facts.is_ok(), "{:?}", facts.err());
            *fastest = fastest.min(started.elapsed().as_secs_f64());
        }
    }
    assert!(
        in_proportion(&took),
        "n=2000 {:.2}s, n=8000 {:.2}s",
        took[0],
        took[1]
    );
}

/// The classes and methods `partial_facts.py` reads for 5A-py2, on worst
/// shapes of 2000 and 8000 (n=8000 in proportion to n=2000,
/// `assert_in_proportion`; quadratic work takes sixteen times as long): a
/// chain of dataclasses each calling the previous one's method through a
/// field, a method name 2000 classes define and 2000 functions call, a
/// dataclass of 2000 fields each of another class (the classes near it are
/// cut at 64, so its users' methods are not known), and a parameter
/// annotated with a union of 300 classes.
#[test]
fn facts_read_records_and_methods_of_2000_in_time() {
    let mut took = Vec::new();
    let mut dirs = Vec::new();
    for n in [2000usize, 8000] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let mut chain = String::from(
            "from dataclasses import dataclass\n\n\n@dataclass(frozen=True)\nclass C0:\n    v: int\n\n    def m(self) -> int:\n        return self.v\n",
        );
        for i in 1..n {
            chain.push_str(&format!(
                "\n\n@dataclass(frozen=True)\nclass C{i}:\n    prev: C{}\n    v: int\n\n    def m(self) -> int:\n        return self.prev.m() + self.v\n",
                i - 1
            ));
        }
        let mut same = String::new();
        for i in 0..n {
            same.push_str(&format!(
                "class K{i}:\n    def run(self) -> int:\n        return {i}\n\n\n"
            ));
        }
        for i in 0..n {
            same.push_str(&format!(
                "def use{i}(x: K{i}) -> int:\n    return x.run()\n\n\n"
            ));
        }
        same.push_str("def untyped(x) -> int:\n    return x.run()\n\n\n");
        // 300 classes, past the 256 method checks (a union of thousands
        // nests deeper than Python's own AST builder goes).
        let union: Vec<String> = (0..300).map(|i| format!("K{i}")).collect();
        same.push_str(&format!(
            "def any_of(x: {}) -> int:\n    return x.run()\n\n\n@dataclass\nclass Big:\n",
            union.join(" | ")
        ));
        for i in 0..n {
            same.push_str(&format!("    f{i}: K{i}\n"));
        }
        same.push_str("\n\ndef wide(b: Big) -> int:\n    return b.f0.run()\n");
        // Class attributes changed by class methods (issue #92): n classes
        // each changing its own `c`, n methods reading it and a function
        // reading every class's through its module. A thousand classes a
        // file: the facts read files up to 1 MiB, and 8000 in one is more.
        let per_file = 1000;
        let mut attrs: Vec<String> = Vec::new();
        for i in 0..n {
            if i % per_file == 0 {
                attrs.push("from typing import ClassVar\n\n\n".to_string());
            }
            attrs.last_mut().unwrap().push_str(&format!(
                "class A{i}:\n    c: ClassVar[int] = 0\n\n    @classmethod\n    def bump(cls) -> None:\n        cls.c += 1\n\n    @classmethod\n    def get(cls) -> int:\n        return cls.c\n\n\n"
            ));
        }
        for (k, text) in attrs.iter().enumerate() {
            write(&src.join(format!("attrs{k}.py")), text);
        }
        let imports: Vec<String> = (0..attrs.len())
            .map(|k| format!("import attrs{k}\n"))
            .collect();
        let reads: Vec<String> = (0..n)
            .map(|i| format!("attrs{}.A{i}.c", i / per_file))
            .collect();
        write(
            &src.join("attrs_total.py"),
            &format!(
                "{}\n\ndef total() -> int:\n    return sum([{}])\n",
                imports.concat(),
                reads.join(", ")
            ),
        );
        let last_file = format!("attrs{}.py", (n - 1) / per_file);
        write(&src.join("chain.py"), &chain);
        write(
            &src.join("same.py"),
            &format!("from dataclasses import dataclass\n\n\n{same}"),
        );
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let function = |id: &str| {
                facts
                    .functions
                    .iter()
                    .find(|f| f.id == id)
                    .unwrap_or_else(|| panic!("{id}"))
            };
            let last = function(&format!("chain.py:C{}.m", n - 1));
            assert_eq!(
                last.owner.as_deref(),
                Some(&*format!("chain.py:C{}", n - 1))
            );
            assert_eq!(last.method_kind.as_deref(), Some("method"));
            assert!(
                last.calls.contains(&format!("chain.py:C{}.m", n - 2)),
                "{:?}",
                last.calls
            );
            assert!(!last.methods_unresolved);
            let used = function(&format!("same.py:use{}", n - 1));
            assert_eq!(used.calls, [format!("same.py:K{}.run", n - 1)]);
            assert!(!used.methods_unresolved);
            assert!(function("same.py:untyped").calls.is_empty());
            assert!(function("same.py:untyped").methods_unresolved);
            assert!(function("same.py:any_of").methods_unresolved);
            assert!(function("same.py:wide").methods_unresolved);
            let class = |id: &str| facts.classes.iter().find(|c| c.id == id).unwrap();
            assert!(class(&format!("chain.py:C{}", n - 1)).is_record());
            assert_eq!(class("same.py:Big").fields.len(), n);
            assert!(!class("same.py:K0").is_record());
            fastest = fastest.min(elapsed.as_secs_f64());
            let last = format!("{last_file}:A{}.c", n - 1);
            assert_eq!(
                function(&format!("{last_file}:A{}.get", n - 1)).reads_changing_state,
                std::slice::from_ref(&last)
            );
            assert_eq!(
                function(&format!("{last_file}:A{}.bump", n - 1)).writes_state,
                std::slice::from_ref(&last)
            );
            let total = function("attrs_total.py:total");
            assert_eq!(total.reads_changing_state.len(), n);
            assert!(total.reads_changing_state.contains(&last));
        }
        took.push(fastest);
        dirs.push(dir);
    }
    assert_in_proportion(&dirs, took);
}

/// The builtin values and field chains of issue #96, n = 2000 and 8000
/// (8000 in proportion, `in_proportion`): n functions using `get`,
/// `join` and `strip` (which a class defines) on a local dict, a literal,
/// loop and comprehension names over `list[str]`; a function of n locals
/// each a list it appends to; n dataclasses whose method calls a method
/// three fields down (`self.nxt.nxt.nxt.v()`). A thousand a file. Apart
/// from `facts_read_records_and_methods_of_2000_in_time`: in one test the
/// base doubled to 7.5 s.
#[test]
fn facts_read_builtin_values_and_field_chains_of_2000_in_time() {
    let mut took = Vec::new();
    let mut dirs = Vec::new();
    for n in [2000usize, 8000] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let per_file = 1000;
        let mut uses: Vec<String> = Vec::new();
        let mut fields: Vec<String> = Vec::new();
        for i in 0..n {
            if i % per_file == 0 {
                uses.push(
                    "class Gets:\n    def get(self):\n        return 0\n\n    def join(self):\n        return 0\n\n    def strip(self):\n        return 0\n\n    def append(self):\n        return 0\n\n\n"
                        .to_string(),
                );
                fields.push("from dataclasses import dataclass\n\n\n".to_string());
            }
            uses.last_mut().unwrap().push_str(&format!(
                "def b{i}(words: list[str], d: dict[str, int]) -> int:\n    seen = {{}}\n    for w in words:\n        seen[w] = d.get(w, 0)\n    return len(\", \".join([w.strip() for w in words])) + len(seen)\n\n\n"
            ));
            let next = if (i + 1) % per_file == 0 {
                "int".to_string()
            } else {
                format!("\"F{}\"", i + 1)
            };
            fields.last_mut().unwrap().push_str(&format!(
                "@dataclass\nclass F{i}:\n    nxt: {next}\n\n    def v(self) -> int:\n        return {i}\n\n    def far(self) -> int:\n        return self.nxt.nxt.nxt.v()\n\n\n"
            ));
        }
        for (k, text) in uses.iter().enumerate() {
            write(&src.join(format!("uses{k}.py")), text);
        }
        for (k, text) in fields.iter().enumerate() {
            write(&src.join(format!("fields{k}.py")), text);
        }
        let mut many = String::from(
            "class Gets:\n    def append(self):\n        return 0\n\n\ndef many() -> int:\n",
        );
        for i in 0..n {
            many.push_str(&format!("    v{i} = []\n    v{i}.append({i})\n"));
        }
        many.push_str("    return 0\n");
        write(&src.join("many.py"), &many);
        let uses_last = format!("uses{}.py:b{}", (n - 1) / per_file, n - 1);
        let far_first = (n - 1) / per_file * per_file;
        let far_file = format!("fields{}.py", (n - 1) / per_file);
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let function = |id: &str| {
                facts
                    .functions
                    .iter()
                    .find(|f| f.id == id)
                    .unwrap_or_else(|| panic!("{id}"))
            };
            let used = function(&uses_last);
            assert!(!used.methods_unresolved, "{uses_last}");
            assert!(used.calls.is_empty(), "{:?}", used.calls);
            assert!(!function("many.py:many").methods_unresolved);
            assert!(function("many.py:many").calls.is_empty());
            let far = function(&format!("{far_file}:F{far_first}.far"));
            assert!(
                far.calls
                    .contains(&format!("{far_file}:F{}.v", far_first + 3)),
                "{:?}",
                far.calls
            );
            assert!(!far.methods_unresolved);
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
        dirs.push(dir);
    }
    assert_in_proportion(&dirs, took);
}

/// Class attributes changed through a local holding a class and through
/// the class of an unhinted object (issue #96), n = 2000 and 8000 (8000
/// in proportion, `in_proportion`): n classes each changing its own
/// `made` through `cls = type(self)` and read by its own reader; n
/// functions changing `type(t).hits`, n classes having a class-level
/// `hits` (each counted once, not once per change) and n readers. A
/// thousand classes a file (the facts read files up to 1 MiB).
#[test]
fn facts_follow_class_aliases_of_2000_in_time() {
    let mut took = Vec::new();
    let mut dirs = Vec::new();
    for n in [2000usize, 8000] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let per_file = 1000;
        let mut files: Vec<String> = Vec::new();
        for i in 0..n {
            if i % per_file == 0 {
                files.push("from typing import ClassVar\n\n\n".to_string());
            }
            files.last_mut().unwrap().push_str(&format!(
                "class D{i}:\n    made: ClassVar[int] = 0\n\n    def stamp(self) -> int:\n        cls = type(self)\n        cls.made += 1\n        return 0\n\n    def seen(self) -> int:\n        return D{i}.made\n\n\nclass H{i}:\n    hits: ClassVar[int] = 0\n\n\ndef bump{i}(t) -> int:\n    type(t).hits += 1\n    return 0\n\n\ndef hits{i}() -> int:\n    return H{i}.hits\n\n\n"
            ));
        }
        for (k, text) in files.iter().enumerate() {
            write(&src.join(format!("aliased{k}.py")), text);
        }
        let file = format!("aliased{}.py", (n - 1) / per_file);
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let function = |id: &str| {
                facts
                    .functions
                    .iter()
                    .find(|f| f.id == id)
                    .unwrap_or_else(|| panic!("{id}"))
            };
            let made = [format!("{file}:D{}.made", n - 1)];
            let last = n - 1;
            assert_eq!(
                function(&format!("{file}:D{last}.seen")).reads_changing_state,
                made
            );
            assert_eq!(
                function(&format!("{file}:D{last}.stamp")).writes_state,
                made
            );
            assert_eq!(
                function(&format!("{file}:hits{last}")).reads_changing_state,
                [format!("{file}:H{last}.hits")]
            );
            assert_eq!(
                function(&format!("{file}:bump{last}")).writes_state,
                [format!("{file}:type(t).hits")]
            );
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
        dirs.push(dir);
    }
    assert_in_proportion(&dirs, took);
}

/// The facts of review round 2 of PR #97 on worst shapes, n = 2000 and
/// 4000 (4000 within three times 2000 plus a second): a chain of n
/// module-level names each made by a method of the one before, across
/// files (`V0 = logging.getLogger(..)`, `V1 = V0.getChild(..)`, ..), each
/// read by its own function, which reads logging through all of them
/// without recursion; n classes each given `get` and `index` from outside
/// (one name, n classes), n functions using `get` on an unknown object
/// and n using `index` on a hinted one (the smaller side is walked). A
/// thousand of each a file.
#[test]
fn facts_follow_made_names_and_attached_methods_of_2000_in_time() {
    let mut took = Vec::new();
    for n in [2000usize, 4000] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let per_file = 1000;
        for k in 0..n / per_file {
            let mut text = String::from("import logging\n\n\n");
            if k == 0 {
                text.push_str("V_start = logging.getLogger(\"a\")\n\n\n");
            } else {
                text.push_str(&format!(
                    "from made{} import V{} as V_start\n\n\n",
                    k - 1,
                    k * per_file - 1
                ));
            }
            text.push_str("def log_get(self, k):\n    print(k)\n    return k\n\n\n");
            for i in k * per_file..(k + 1) * per_file {
                let before = if i == k * per_file {
                    "V_start".to_string()
                } else {
                    format!("V{}", i - 1)
                };
                text.push_str(&format!(
                    "V{i} = {before}.getChild(\"c\")\n\n\nclass C{i}:\n    base: int = 0\n\n\nsetattr(C{i}, \"get\", log_get)\nC{i}.index = log_get\n\n\ndef r{i}() -> int:\n    return len(V{i}.name)\n\n\ndef q{i}(t, rare: bool) -> int:\n    if rare:\n        return t.get(1)\n    return 0\n\n\ndef s{i}(t: C{i}) -> int:\n    return t.index(1)\n\n\n"
                ));
            }
            write(&src.join(format!("made{k}.py")), &text);
        }
        let file = format!("made{}.py", (n - 1) / per_file);
        let last = n - 1;
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let function = |id: &str| {
                facts
                    .functions
                    .iter()
                    .find(|f| f.id == id)
                    .unwrap_or_else(|| panic!("{id}"))
            };
            assert_eq!(facts.attached_methods, ["get", "index"]);
            let r = function(&format!("{file}:r{last}"));
            assert!(r.external.contains(&"logging".to_string()), "{r:?}");
            assert!(r.made_unknown.is_empty(), "{r:?}");
            let q = function(&format!("{file}:q{last}"));
            assert_eq!(q.deferred.len(), 1, "{q:?}");
            assert!(function(&format!("{file}:s{last}")).methods_unresolved);
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// The facts of Argus's third review of PR #97 on worst shapes, n = 2000
/// and 4000 (4000 within three times 2000 plus a second): n functions,
/// a thousand a file, each importing a module in its body and calling
/// it, defining a
/// helper and a lambda it calls (known), calling its parameter `out`
/// whose default is the end of a chain of module-level names (`S1 = S0`,
/// .., `S0 = print`, followed once a name), handing a project function to
/// `map` (a call of it), calling an item (unknown) and raising its error
/// class, the end of a chain of a thousand classes each deriving from
/// the one before and defining `__init__` (`makes`: each class's bases
/// walked once, at most 64). Each body is walked once for its definitions
/// and once for its imports.
#[test]
fn facts_read_unknown_calls_defaults_and_local_imports_of_2000_in_time() {
    let mut took = Vec::new();
    for n in [2000usize, 4000] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let per_file = 1000;
        for k in 0..n / per_file {
            let mut text = String::new();
            if k == 0 {
                text.push_str("S_start = print\n\n\n");
            } else {
                text.push_str(&format!(
                    "from calls{} import S{} as S_start\n\n\n",
                    k - 1,
                    k * per_file - 1
                ));
            }
            for i in k * per_file..(k + 1) * per_file {
                let (before, base) = if i == k * per_file {
                    ("S_start".to_string(), "Exception".to_string())
                } else {
                    (format!("S{}", i - 1), format!("E{}", i - 1))
                };
                text.push_str(&format!(
                    "S{i} = {before}\n\n\nclass E{i}({base}):\n    def __init__(self, k):\n        super().__init__(k)\n\n\ndef g{i}(x):\n    return x\n\n\ndef f{i}(k: int, fs, out=S{i}) -> int:\n    import subprocess\n    def inner(v):\n        return v + {i}\n    twice = lambda v: v * 2\n    out(k)\n    if k < 0:\n        subprocess.run([])\n    if k < -1:\n        raise E{i}(k)\n    return inner(k) + twice(k) + list(map(g{i}, [k]))[0] + fs[0](k)\n\n\n"
                ));
            }
            write(&src.join(format!("calls{k}.py")), &text);
        }
        let file = format!("calls{}.py", (n - 1) / per_file);
        let last = n - 1;
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let f = facts
                .functions
                .iter()
                .find(|f| f.id == format!("{file}:f{last}"))
                .unwrap_or_else(|| panic!("f{last}"));
            assert!(f.builtins.contains(&"print".to_string()), "{f:?}");
            assert!(f.external.contains(&"subprocess".to_string()), "{f:?}");
            assert!(f.calls.contains(&format!("{file}:g{last}")), "{f:?}");
            let unknown: Vec<&str> = f.unknown_calls.iter().map(|(_, c)| c.as_str()).collect();
            assert_eq!(unknown, ["out", "fs[0]"], "{f:?}");
            // The bases walked stop at 64 classes, the rest not known.
            assert_eq!(f.makes.len(), 65, "{f:?}");
            assert!(f.makes.contains(&format!("{file}:E{last}.__init__")));
            assert!(f.makes.contains(&"*".to_string()), "{f:?}");
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// The facts of Argus's fourth review of PR #97 on worst shapes, n = 2000
/// and 4000 (4000 within three times 2000 plus a second): n methods, a
/// thousand a file, each calling a module-level name at the end of a
/// chain of n names (`H1 = H0`, .., `H0 = print`, across the files; each
/// name followed once) and one holding its class (`MK1 = C1`, unknown),
/// handing both kinds to `map`, and handing what its object holds
/// (unknown); its class is the end of a chain of a thousand classes each
/// deriving from the one before, holding a constant and a callable in its
/// body (`class_values`: each class's bases walked once, at most 64).
#[test]
fn facts_read_module_names_passed_values_and_class_bodies_of_2000_in_time() {
    let mut took = Vec::new();
    for n in [2000usize, 4000] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let per_file = 1000;
        for k in 0..n / per_file {
            let mut text = String::new();
            if k == 0 {
                text.push_str("H_start = print\n\n\n");
            } else {
                text.push_str(&format!(
                    "from names{} import H{} as H_start\n\n\n",
                    k - 1,
                    k * per_file - 1
                ));
            }
            for i in k * per_file..(k + 1) * per_file {
                let (before, base) = if i == k * per_file {
                    ("H_start".to_string(), "object".to_string())
                } else {
                    (format!("H{}", i - 1), format!("C{}", i - 1))
                };
                text.push_str(&format!(
                    "H{i} = {before}\n\n\nclass C{i}({base}):\n    LIMIT = {i}\n    EMIT = H{i}\n\n    def m{i}(self, k):\n        H{i}(k)\n        MK{i}()\n        list(map(H{i}, [k]))\n        list(map(MK{i}, [k]))\n        list(map(self.emit, [k]))\n        return k + self.LIMIT\n\n\nMK{i} = C{i}\n\n\n"
                ));
            }
            write(&src.join(format!("names{k}.py")), &text);
        }
        let file = format!("names{}.py", (n - 1) / per_file);
        let last = n - 1;
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let f = facts
                .functions
                .iter()
                .find(|f| f.id == format!("{file}:C{last}.m{last}"))
                .unwrap_or_else(|| panic!("m{last}"));
            let unknown: Vec<String> = f.unknown_calls.iter().map(|(_, c)| c.clone()).collect();
            // `MK{last}()` and `map(MK{last}, ..)`, then `map(self.emit, ..)`.
            let mk = format!("MK{last}");
            assert_eq!(unknown, [mk.as_str(), mk.as_str(), "self.emit"], "{f:?}");
            assert!(f.builtins.contains(&"print".to_string()), "{f:?}");
            // The bases walked stop at 64 classes, the rest not known: 64
            // values and the mark for the rest, the first five by line
            // listed (the oldest of the 64 bases').
            let class = f.class_values.as_deref().unwrap();
            assert_eq!(class, format!("{file}:C{last}"));
            let values = &facts.class_values[class];
            assert_eq!(values.count, 65, "{values:?}");
            let named: Vec<&str> = values.first.iter().map(|(_, v)| v.as_str()).collect();
            let oldest: Vec<String> = (last - 63..last - 58)
                .map(|i| format!("{file}:C{i}.EMIT"))
                .collect();
            assert_eq!(named, oldest);
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
}

/// Following a called name to the builtin it is (issue #108) on worst
/// shapes, n = 2000 and 4000 (4000 within three times 2000 plus a second):
/// n functions, a thousand a file, each calling the end of a chain of n
/// module-level names (`A1 = A0`, .., `A0 = map`, across the files; each
/// name followed once), a name its own body imports, and a builtin with a
/// `*` and a `**` argument; and one function of n such calls. The chain of
/// 4000 stays within twice the same functions with names that each hold the
/// builtin themselves, plus two seconds: a growth from n to 2n alone may
/// hide a chain walked again for every function.
#[test]
fn facts_follow_renamed_builtins_of_2000_in_time() {
    let mut took = Vec::new();
    for (n, chained) in [(2000usize, true), (4000, true), (4000, false)] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let per_file = 1000;
        for k in 0..n / per_file {
            let mut text = if k == 0 {
                "A_start = map\n".to_string()
            } else {
                format!(
                    "from renamed{} import A{} as A_start\n",
                    k - 1,
                    k * per_file - 1
                )
            };
            for i in k * per_file..(k + 1) * per_file {
                let before = if !chained {
                    "map".to_string()
                } else if i == k * per_file {
                    "A_start".to_string()
                } else {
                    format!("A{}", i - 1)
                };
                text.push_str(&format!(
                    "\n\nA{i} = {before}\n\n\ndef f{i}(k: int, emit) -> int:\n    from functools import reduce as fold{i}\n    list(A{i}(emit, [k]))\n    fold{i}(emit, [k])\n    list(map(*[emit, [k]]))\n    return sorted([k], **{{\"key\": emit}})[0]\n"
                ));
            }
            write(&src.join(format!("renamed{k}.py")), &text);
        }
        let last = n - 1;
        let file = format!("renamed{}", (n - 1) / per_file);
        let calls: String = (0..n)
            .map(|i| format!("    list(USE(emit, [{i}]))\n"))
            .collect();
        write(
            &src.join("many.py"),
            &format!(
                "from {file} import A{last} as USE\n\n\ndef many(emit) -> int:\n{calls}    return 1\n"
            ),
        );
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("{e:?}"));
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 60, "n={n}: {elapsed:?}");
            let unknown = |id: &str| -> Vec<&str> {
                let f = facts.functions.iter().find(|f| f.id == id).unwrap();
                f.unknown_calls.iter().map(|(_, c)| c.as_str()).collect()
            };
            assert_eq!(
                unknown(&format!("{file}.py:f{last}")),
                ["emit", "emit", "*[emit, [k]]", "**{'key': emit}"]
            );
            assert_eq!(unknown("many.py:many").len(), n);
            fastest = fastest.min(elapsed.as_secs_f64());
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=2000 {:.2}s, n=4000 {:.2}s",
        took[0],
        took[1]
    );
    assert!(
        took[1] < 2.0 * took[2] + 2.0,
        "a chain {:.2}s, names without one {:.2}s",
        took[1],
        took[2]
    );
}

/// What a class body holds besides fields and methods is written once,
/// not again for each method (issue #108: a class of 2000 such values and
/// 2000 methods wrote 113 MB of facts, past the 64 MiB read, so `suggest`
/// failed), n = 1000 and 2000 (2000 within three times 1000 plus a second,
/// its facts within 2.5 times the size): n values and n methods in one
/// class, n subclasses with a method each of a class of n values, one
/// value binding n names in a class of n methods. The first five values by
/// line and how many there are reach each method's reason, as before. A
/// class past the 64 bases walked and no value of its own holds the mark
/// alone. So are the hooks and decorators of a class: a chain of n
/// decorated classes, each with `__getattr__` and another hook put on it
/// from outside.
#[test]
fn facts_write_the_values_of_a_class_body_once_of_2000_in_time() {
    let mut took = Vec::new();
    let mut sizes = Vec::new();
    for n in [1000usize, 2000] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let values: String = (0..n).map(|i| format!("    v{i} = print\n")).collect();
        let methods: String = (0..n)
            .map(|i| format!("\n    def m{i}(self, k):\n        return k + {i}\n"))
            .collect();
        write(
            &src.join("one.py"),
            &format!("class One:\n{values}{methods}"),
        );
        let subclasses: String = (0..n)
            .map(|i| {
                format!("\n\nclass S{i}(Base):\n    def m(self, k):\n        return k + {i}\n")
            })
            .collect();
        write(
            &src.join("subs.py"),
            &format!("class Base:\n{values}{subclasses}"),
        );
        let names: String = (0..n).map(|i| format!("name_{i} = ")).collect();
        write(
            &src.join("names.py"),
            &format!("class Names:\n    {names}print\n{methods}"),
        );
        let hooked: String = (0..n)
            .map(|i| {
                let base = if i == 0 { "object".to_string() } else { format!("H{}", i - 1) };
                format!(
                    "\n\n@traced\nclass H{i}({base}):\n    def __getattr__(self, name):\n        return name\n\n    def m(self, k):\n        return k\n\n\nH{i}.__setattr__ = spy\n"
                )
            })
            .collect();
        write(
            &src.join("hooked.py"),
            &format!(
                "def traced(cls):\n    return cls\n\n\ndef spy(self, *args):\n    return 1\n{hooked}"
            ),
        );
        let bases: String = (1..=63)
            .map(|i| format!("\n\nclass D{i}(D{}):\n    pass\n", i - 1))
            .collect();
        write(
            &src.join("deep.py"),
            &format!(
                "class D0:\n    pass\n{bases}\n\nclass Under(D62):\n    def m(self, k):\n        return k\n\n\nclass Past(D63):\n    def m(self, k):\n        return k\n"
            ),
        );
        let started = Instant::now();
        let facts = rustport::partial::read_facts(&src).unwrap_or_else(|e| panic!("n={n}: {e:?}"));
        took.push(started.elapsed().as_secs_f64());
        let of = |id: String| {
            let f = facts.functions.iter().find(|f| f.id == id).unwrap();
            f.class_values.as_ref().map(|c| &facts.class_values[c])
        };
        let last = n - 1;
        for (id, class) in [
            (format!("one.py:One.m{last}"), "one.py:One"),
            (format!("subs.py:S{last}.m"), "subs.py:Base"),
        ] {
            let found = of(id).unwrap();
            assert_eq!(found.count, n, "{found:?}");
            let expected: Vec<(u32, String)> =
                (0..5).map(|i| (i + 2, format!("{class}.v{i}"))).collect();
            assert_eq!(found.first, expected);
        }
        // A list of names is cut as other source text in the facts is.
        let found = of(format!("names.py:Names.m{last}")).unwrap();
        assert_eq!(found.count, 1, "{found:?}");
        let (line, name) = &found.first[0];
        assert_eq!(*line, 2);
        assert!(
            name.starts_with("names.py:Names.name_0/name_1/") && name.ends_with("..."),
            "{name}"
        );
        assert_eq!(name.len(), "names.py:Names.".len() + 80, "{name}");
        // Three for each of the 64 classes walked, and the mark.
        let found = of(format!("hooked.py:H{last}.m")).unwrap();
        assert_eq!(found.count, 3 * 64 + 1, "{found:?}");
        // At most 64 classes are walked: `Under` and its 63 bases are, the
        // last of the 64 bases of `Past` is not.
        assert!(of("deep.py:Under.m".to_string()).is_none());
        let past = of("deep.py:Past.m".to_string()).unwrap();
        assert_eq!(past.count, 1, "{past:?}");
        assert_eq!(past.first[0].1, "*");
        let out = Run::new("python3")
            .args(["-I", "-B"])
            .arg(repo().join("frontends/python/partial_facts.py"))
            .arg(&src)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
        sizes.push(out.stdout.len());
        if n == 2000 {
            let report = suggest(dir.path(), true, dir.path());
            for (id, class) in [
                ("one.py:One.m1999", "one.py:One"),
                ("subs.py:S1999.m", "subs.py:Base"),
            ] {
                let e = entry(&report, id);
                assert!(codes(e).contains(&"dynamic".to_string()), "{e}");
                assert!(
                    details(e).contains(&format!("{class}.v4 (6행), 외 1995개")),
                    "{e}"
                );
            }
        }
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "n=1000 {:.2}s, n=2000 {:.2}s",
        took[0],
        took[1]
    );
    assert!(
        2 * sizes[1] < 5 * sizes[0],
        "n=1000 {} bytes, n=2000 {} bytes",
        sizes[0],
        sizes[1]
    );
}

/// Facts of another version are refused, or read as holding something: a
/// frontend that writes no table of class values (`RUSTPORT_PY_FRONTEND` at
/// an older one) would make every class hold none, and `m` a method
/// without effects. So are facts with the table whose functions do not say
/// which class's values they have (security review of PR #130). A class
/// the table does not have is named by its id.
#[test]
fn suggest_refuses_facts_without_the_class_values() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write(
        &src.join("m.py"),
        "class C:\n    EMIT = print\n\n    def m(self, k):\n        return k\n",
    );
    let real = repo().join("frontends/python");
    let with = |line: &str, instead: &str| {
        let frontend = dir.path().join("frontend");
        for file in fs::read_dir(&real).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|e| e == "py") {
                let text = fs::read_to_string(&path).unwrap();
                write(&frontend.join(path.file_name().unwrap()), &text);
            }
        }
        let script = frontend.join("partial_facts.py");
        let text = fs::read_to_string(&script).unwrap();
        assert_eq!(text.matches(line).count(), 1);
        write(&script, &text.replace(line, instead));
        rustport()
            .arg("suggest")
            .arg(dir.path())
            .args(["--lang", "python", "--json", "--out"])
            .arg(dir.path().join("suggest.json"))
            .env("RUSTPORT_PY_FRONTEND", &frontend)
            .output()
            .unwrap()
    };
    let table = "        \"class_values\": facts.class_values_table(),\n";
    let key = "            \"class_values\": class_values,\n";
    for line in [table, key] {
        let out = with(line, "");
        assert_ne!(out.status.code(), Some(0), "{line}: {}", stdout_text(&out));
        let said = stderr_text(&out);
        assert!(
            said.contains("부분 변환 분석 결과를 읽지 못했습니다"),
            "{said}"
        );
        assert!(said.contains("missing field `class_values`"), "{said}");
    }
    let report = run_json(
        &with(table, "        \"class_values\": {},\n"),
        "an empty table",
    );
    let e = entry(&report, "m.py:C.m");
    assert!(codes(e).contains(&"dynamic".to_string()), "{e}");
    assert!(details(e).contains("m.py:C. "), "{e}");
}

/// The record lookups (stage 5A-py2) on worst shapes: `records` reads
/// every struct of a module once (n records in one module), walks a chain
/// of n records each holding the one before (the dependency order),
/// spreads a failure up a chain of n (the first record of a second chain
/// holds a class that is no record) and drops a cycle of n classes, each
/// naming one declared later (the skeleton's rules ran out of stack on
/// such a cycle of a thousand before `records` was reached, so it was 50
/// long until issue #91).
///
/// In time that goes with the number of classes, which one size shows
/// next to the same classes in short pieces: a module of the three
/// families at n = 4000 (12001 classes) takes less than twice as long as
/// 16 programs of them at n = 250 (751 classes each), the fastest of
/// three rounds a side, taken in turn. Measured: 0.9 and 1.0 times as
/// long in two runs. While `Skeleton::render`, which `records` reads the
/// structs from, looked through all the slots of a module once per owner
/// (a constructor slot per dataclass: the square of a module's classes,
/// whatever they hold), it was 2.8, 3.3 and 5.9 times in three runs;
/// review of PR #122. Two sizes held to "twice n in under three times as
/// long and a second" said less: that passed or failed with the machine
/// (0.95 s and 3.8 s here, 3.6 s and 12.3 s on the CI runner).
#[test]
fn records_of_2000_read_in_time() {
    // A module of a chain of `n` records, a chain of `n` that are none and
    // a cycle of `n` classes, read up to the skeleton (and its folder, kept
    // until the end).
    let read = |n: usize| {
        let dir = tempfile::tempdir().unwrap();
        let mut text = String::from(
            "from dataclasses import dataclass\n\n\nclass Opaque:\n    def __init__(self) -> None:\n        self.v = 1\n\n\n@dataclass(frozen=True)\nclass C0:\n    v: float\n\n\n@dataclass(frozen=True)\nclass D0:\n    o: Opaque\n",
        );
        for i in 1..n {
            text.push_str(&format!(
                "\n\n@dataclass(frozen=True)\nclass C{i}:\n    prev: C{}\n    v: float\n\n\n@dataclass(frozen=True)\nclass D{i}:\n    prev: D{}\n",
                i - 1,
                i - 1
            ));
        }
        // E0 holds E1 ... holds the last E, which holds E0.
        for i in 0..n {
            text.push_str(&format!(
                "\n\n@dataclass(frozen=True)\nclass E{i}:\n    next: \"E{}\"\n",
                (i + 1) % n
            ));
        }
        write(&dir.path().join("src/chain.py"), &text);
        let (_, facts, skeleton) = rustport::partial::suggest::read_python(dir.path(), None, false)
            .unwrap_or_else(|e| panic!("{e:?}"));
        (dir, n, facts, skeleton)
    };
    let (n, pieces) = (4000usize, 16usize);
    let whole = read(n);
    let parts: Vec<_> = (0..pieces).map(|_| read(n / pieces)).collect();
    let mut fastest = (f64::MAX, f64::MAX);
    for _ in 0..3 {
        let mut took = (0.0, 0.0);
        for (i, (_, n, facts, skeleton)) in std::iter::once(&whole).chain(&parts).enumerate() {
            let n = *n;
            let started = Instant::now();
            let found = rustport::partial::records::records(facts, skeleton);
            let elapsed = started.elapsed().as_secs_f64();
            assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
            let last = format!("chain.py:C{}", n - 1);
            assert!(
                found.records.contains_key(&last),
                "{:?}",
                found.not.get(&last)
            );
            assert_eq!(
                found.records[&last].fields[0].owned,
                format!("partial_core::chain::C{}", n - 2)
            );
            let none = format!("chain.py:D{}", n - 1);
            assert!(found.not[&none].contains("경계를 넘지 않는 클래스"));
            for id in ["chain.py:E0".to_string(), format!("chain.py:E{}", n - 1)] {
                assert!(found.not[&id].contains("재귀"), "{id}");
            }
            assert_eq!(found.records.len(), n);
            if i == 0 {
                took.0 = elapsed;
            } else {
                took.1 += elapsed;
            }
        }
        fastest = (fastest.0.min(took.0), fastest.1.min(took.1));
    }
    let times = format!(
        "records: one module at n={n} {:.2}s, {pieces} programs at n={} {:.2}s",
        fastest.0,
        n / pieces,
        fastest.1
    );
    eprintln!("{times}");
    assert!(fastest.0 < 2.0 * fastest.1, "{times}");
}

/// A class that holds itself is no record and says so, however it does: by
/// value (a `Box` in its struct, issue #154), through another class, in a
/// tuple or in a list. So does a class that holds one of them; functions
/// that take or make one are left out.
#[test]
fn suggest_takes_a_class_that_holds_itself_as_no_record() {
    let dir = tempfile::tempdir().unwrap();
    let text = "from __future__ import annotations\n\nfrom dataclasses import dataclass\n\n\n\
        @dataclass\nclass Point:\n    x: int\n\n\n\
        @dataclass\nclass Node:\n    value: int\n    next: Node | None = None\n\n\n\
        @dataclass\nclass Left:\n    right: Right | None\n\n\n\
        @dataclass\nclass Right:\n    left: Left | None\n    at: Point\n\n\n\
        @dataclass\nclass Pair:\n    rest: tuple[int, Pair | None]\n\n\n\
        @dataclass\nclass Tree:\n    children: list[Tree]\n\n\n\
        @dataclass\nclass Head:\n    first: Node | None\n\n\n\
        def length(node: Node) -> int:\n    return 1 if node.next is None else 1 + length(node.next)\n\n\n\
        def made(n: int) -> int:\n    return Node(n).value\n\n\n\
        def shifted(at: Point) -> int:\n    return at.x + 1\n";
    write(&dir.path().join("src/shapes.py"), text);
    let (_, facts, skeleton) = rustport::partial::suggest::read_python(dir.path(), None, false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let found = rustport::partial::records::records(&facts, &skeleton);
    let records: Vec<&str> = found.records.keys().map(String::as_str).collect();
    assert_eq!(records, ["shapes.py:Point"], "{:?}", found.not);
    for name in ["Node", "Left", "Right", "Pair", "Tree", "Head"] {
        assert_eq!(
            found.not[&format!("shapes.py:{name}")],
            "필드가 돌고 돌아 자기 클래스를 담습니다(재귀 구조는 경계를 넘지 않습니다)",
            "{name}"
        );
    }
    let report = suggest(dir.path(), false, dir.path());
    let length = entry(&report, "shapes.py:length");
    assert_eq!(codes(length), ["boundary"], "{length:#}");
    let made = entry(&report, "shapes.py:made");
    assert_eq!(codes(made), ["project_class"], "{made:#}");
    assert!(details(made).contains("재귀"), "{made:#}");
    let shifted = entry(&report, "shapes.py:shifted");
    assert_eq!(codes(shifted), Vec::<String>::new(), "{shifted:#}");
}

/// Linking a record class of n chosen methods and n registered records in
/// one module (stage 5A-py2): each method's def and class are found by
/// name once (no scan of the body per method), so n = 8000 takes about
/// four times n = 2000.
#[test]
fn linking_2000_methods_reads_in_time() {
    let mut took = Vec::new();
    for n in [2000usize, 8000] {
        let dir = tempfile::tempdir().unwrap();
        let mut text = String::from(
            "from dataclasses import dataclass\n\n\n@dataclass(frozen=True)\nclass R:\n    v: int\n",
        );
        let mut functions = Vec::new();
        let mut records =
            vec![serde_json::json!({"id": "core.py:R", "name": "R", "fields": ["v"]})];
        for i in 0..n {
            text.push_str(&format!(
                "\n    def m{i}(self, a: int) -> int:\n        return self.v + a + {i}\n"
            ));
            functions.push(serde_json::json!({
                "id": format!("core.py:R.m{i}"), "name": format!("m{i}"), "params": ["self", "a"],
                "keyword_only": [], "class": "R", "kind": "method",
                "ext_name": format!("_rustport_m1_R_m{i}"),
                "original": format!("_rustport_morig_1_R_m{i}"),
            }));
        }
        for i in 0..n {
            text.push_str(&format!("\n\n@dataclass\nclass P{i}:\n    x: int\n"));
            records.push(serde_json::json!({"id": format!("core.py:P{i}"), "name": format!("P{i}"), "fields": ["x"]}));
        }
        let copy = dir.path().join("copy");
        write(&copy.join("core.py"), &text);
        let plan = dir.path().join("plan.json");
        fs::write(
            &plan,
            serde_json::json!({"modules": [{
                "file": "core.py",
                "extension": "_rustport_core",
                "functions": functions,
                "records": records,
            }]})
            .to_string(),
        )
        .unwrap();
        let started = Instant::now();
        let out = Run::new("python3")
            .args(["-I", "-B"])
            .arg(repo().join("frontends/python/partial_link.py"))
            .arg(&copy)
            .arg(&plan)
            .output()
            .unwrap();
        let elapsed = started.elapsed().as_secs_f64();
        assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
        assert!(elapsed < 60.0, "n={n}: {elapsed:.2}s");
        let linked = fs::read_to_string(copy.join("core.py")).unwrap();
        assert_eq!(linked.matches("    def _rustport_orig_m").count(), n);
        assert_eq!(
            linked
                .matches(" = _rustport_take(R, '_rustport_orig_m")
                .count(),
            n
        );
        assert_eq!(linked.matches("\n_rustport_register(").count(), n + 1);
        assert!(linked.contains("        _rustport_result = _rustport_morig_1_R_m7(self, a)\n"));
        let out = Run::new("python3")
            .args(["-I", "-B", "-m", "py_compile"])
            .arg(copy.join("core.py"))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
        took.push(elapsed);
    }
    assert!(
        in_proportion(&took),
        "n=2000 {:.2}s, n=8000 {:.2}s",
        took[0],
        took[1]
    );
}

/// The worst shapes of 2000 for `suggest`: a call chain (every bundle
/// walks the rest, capped), the same chain ending in I/O (the reason
/// spreads 2000 deep), one name called 2000 times and by 2000 functions,
/// a chain of 2000 constants read 2000 times, a module attribute read and
/// written 2000 times, 2000 functions of the same pattern, and the change
/// lookups of the review fixes: one function with 2000 `heapq.heappush`
/// calls and 2000 `+=` on its parameters, and 2000 functions changing one
/// module list through `heapq` and reading it.
#[test]
fn suggest_reads_worst_shapes_of_2000_in_time() {
    let n = 2000;
    let dir = tempfile::tempdir().unwrap();
    let mut chain = String::new();
    let mut chain_io = String::new();
    for i in 0..n - 1 {
        let f = format!(
            "def f{i}(x: int) -> int:\n    return f{}(x) + 1\n\n\n",
            i + 1
        );
        chain.push_str(&f);
        chain_io.push_str(&f);
    }
    chain.push_str(&format!("def f{}(x: int) -> int:\n    return x\n", n - 1));
    chain_io.push_str(&format!(
        "def f{}(x: int) -> int:\n    print(x)\n    return x\n",
        n - 1
    ));
    let mut same_name = String::from(
        "def helper(s: str) -> int:\n    return len(s)\n\n\ndef big(s: str) -> int:\n    t = 0\n",
    );
    for _ in 0..n {
        same_name.push_str("    t = t + helper(s)\n");
    }
    same_name.push_str("    return t\n\n\n");
    for i in 0..n {
        same_name.push_str(&format!(
            "def g{i}(s: str) -> int:\n    return helper(s) + {i}\n\n\n"
        ));
    }
    let mut consts = String::from("C0 = 1\n");
    for i in 1..n {
        consts.push_str(&format!("C{i} = C{} + 1\n", i - 1));
    }
    consts.push_str("\n\ndef total() -> int:\n    t = 0\n");
    for _ in 0..n {
        consts.push_str(&format!("    t = t + C{}\n", n - 1));
    }
    consts.push_str("    return t\n");
    let mut attrs = String::from("import cfg\n\n\ndef read() -> int:\n    t = 0\n");
    for _ in 0..n {
        attrs.push_str("    t = t + cfg.LIMITS['k']\n");
    }
    attrs.push_str("    return t\n\n\ndef bump() -> None:\n");
    for i in 0..n {
        attrs.push_str(&format!("    cfg.LIMITS['k'] = {i}\n"));
    }
    let mut pattern = String::new();
    for i in 0..n {
        pattern.push_str(&format!(
            "def h{i}(s: str) -> int:\n    t = {i}\n    for c in s:\n        t = (t * 31 + ord(c)) % 1000003\n    return t\n\n\n"
        ));
    }
    let mut changes = String::from(
        "import heapq\n\nQUEUE: list[int] = []\n\n\ndef fill(xs: list[int], n: int) -> int:\n",
    );
    for i in 0..n {
        changes.push_str(&format!("    heapq.heappush(xs, {i})\n    n += {i}\n"));
    }
    changes.push_str("    return n\n\n\n");
    for i in 0..n {
        changes.push_str(&format!(
            "def q{i}() -> int:\n    heapq.heappush(QUEUE, {i})\n    return QUEUE[0]\n\n\n"
        ));
    }
    // A chain of 2000 calls ending in a function that changes its
    // argument: `mutates_args` spreads 2000 deep (review round 2).
    let mut chain_mut = String::new();
    for i in 0..n - 1 {
        chain_mut.push_str(&format!(
            "def m{i}(xs: list[int]) -> int:\n    return m{}(xs) + 1\n\n\n",
            i + 1
        ));
    }
    chain_mut.push_str(&format!(
        "def m{}(xs: list[int]) -> int:\n    xs.append(1)\n    return len(xs)\n",
        n - 1
    ));
    let shapes: [(&str, &[(&str, &str)]); 8] = [
        ("chain", &[("main.py", &chain)]),
        ("chain-io", &[("main.py", &chain_io)]),
        ("same-name", &[("main.py", &same_name)]),
        ("const-chain", &[("main.py", &consts)]),
        (
            "attr-repeat",
            &[("main.py", &attrs), ("cfg.py", "LIMITS = {'k': 1}\n")],
        ),
        ("same-pattern", &[("main.py", &pattern)]),
        ("changes", &[("main.py", &changes)]),
        ("chain-mutates", &[("main.py", &chain_mut)]),
    ];
    for (name, files) in shapes {
        let project = dir.path().join(name);
        for (file, text) in files {
            write(&project.join("src").join(file), text);
        }
        let started = Instant::now();
        let report = suggest(&project, true, &project);
        let took = started.elapsed();
        assert!(took.as_secs() < 60, "{name}: {took:?}");
        let candidates = report["candidates"].as_array().unwrap().len();
        match name {
            "chain" => {
                assert_eq!(candidates, n);
                let first = entry(&report, "main.py:f0");
                assert_eq!(first["bundle_size"], 500);
                assert_eq!(first["bundle_complete"], false);
                let last_but = entry(&report, &format!("main.py:f{}", n - 3));
                assert_eq!(last_but["bundle_size"], 2);
                assert_eq!(last_but["bundle_complete"], true);
            }
            "chain-io" => {
                assert_eq!(candidates, 0);
                assert_eq!(codes(entry(&report, "main.py:f0")), ["bundle"]);
            }
            "same-name" => assert_eq!(candidates, n + 2),
            "const-chain" => assert_eq!(candidates, 1),
            "attr-repeat" => {
                assert_eq!(candidates, 0);
                for id in ["main.py:read", "main.py:bump"] {
                    assert!(codes(entry(&report, id)).iter().any(|c| c == "state"));
                }
            }
            "same-pattern" => assert_eq!(candidates, n),
            "changes" => {
                assert_eq!(candidates, 0);
                assert!(
                    codes(entry(&report, "main.py:fill")).contains(&"mutates_args".to_string())
                );
                assert!(codes(entry(&report, "main.py:q7")).contains(&"state".to_string()));
            }
            "chain-mutates" => {
                // The skeleton also gives the chain `&mut` (`boundary`).
                assert_eq!(candidates, 0);
                assert!(codes(entry(&report, "main.py:m0")).contains(&"bundle".to_string()));
                assert!(details(entry(&report, "main.py:m0")).contains("main.py:m1999"));
            }
            _ => unreachable!(),
        }
    }
}

/// What `partial_facts.py` and the full conversion's analysis see changed
/// (Momus's review of PR #84): `+=` and `|=` on a parameter (unless its
/// annotation is immutable, `n += 1` on an `int`), a mutable default
/// changed by `+=`, `heapq`/`bisect` functions changing their first
/// argument (by module or imported by name), a module list changed by
/// `heapq.heappush` and the functions reading it, and a module dict
/// changed through another name (`table = REGISTRY`), which the skeleton
/// makes shared state.
#[test]
fn suggest_sees_changes_through_operators_functions_and_names() {
    let dir = tempfile::tempdir().unwrap();
    let calc = r#"import bisect
import heapq
from heapq import heappush

QUEUE: list[int] = []
REGISTRY: dict[str, int] = {}


def aug_list(xs: list[int]) -> int:
    xs += [0]
    return len(xs)


def aug_dict(d: dict[str, int]) -> int:
    d |= {"a": 1}
    return len(d)


def aug_int(n: int) -> int:
    n += 1
    return n


def heap_param(h: list[int], x: int) -> int:
    heapq.heappush(h, x)
    return h[0]


def heap_from(h: list[int], x: int) -> int:
    heappush(h, x)
    return h[0]


def insort_param(xs: list[int], x: int) -> int:
    bisect.insort(xs, x)
    return xs[0]


def default_acc(x: int, acc: list[int] = []) -> int:
    acc += [x]
    return len(acc)


def push_queue(x: int) -> int:
    heapq.heappush(QUEUE, x)
    return len(QUEUE)


def queue_head() -> int:
    return QUEUE[0]


def register(name: str, value: int) -> int:
    table = REGISTRY
    table[name] = value
    return len(table)


def registered(name: str) -> int:
    return REGISTRY[name]


def total(xs: list[int]) -> int:
    return sum(xs)


def ids(xs: list[int]) -> tuple[int, ...]:
    return tuple(xs)


def by_name(xs: list[str]) -> dict[str, frozenset[str]]:
    return {x: frozenset(x) for x in xs}


def untyped_ids(xs: list[int]):
    return tuple(xs)


def pair(xs: list[int]) -> tuple[int, int]:
    return (xs[0], xs[1])


def calls_heap_param(h: list[int]) -> int:
    heap_param(h, 5)
    return len(h)


def calls_aug_list(xs: list[int]) -> int:
    return aug_list(xs) + 1


def calls_calls(h: list[int]) -> int:
    return calls_heap_param(h)


def local_heap() -> int:
    xs: list[int] = []
    return heap_param(xs, 1)


def calls_aug_int(n: int) -> int:
    return aug_int(n) + 1
"#;
    write(&dir.path().join("src/calc.py"), calc);
    write(
        &dir.path().join("src/main.py"),
        "import calc\n\nprint(calc.total([1, 2]))\n",
    );
    let report = suggest(dir.path(), true, dir.path());
    for (name, code) in [
        ("aug_list", "mutates_args"),
        ("aug_dict", "mutates_args"),
        ("heap_param", "mutates_args"),
        ("heap_from", "mutates_args"),
        ("insort_param", "mutates_args"),
        ("default_acc", "mutates_args"),
        ("push_queue", "state"),
        ("queue_head", "state"),
        ("register", "state"),
        ("registered", "state"),
        ("ids", "boundary"),
        ("by_name", "boundary"),
        ("untyped_ids", "boundary"),
        // A function changing its argument spreads to its callers
        // (Momus's second review of PR #84), also through another caller,
        // and also to one handing it a local list (kept simple).
        ("calls_heap_param", "bundle"),
        ("calls_aug_list", "bundle"),
        ("calls_calls", "bundle"),
        ("local_heap", "bundle"),
    ] {
        let found = entry(&report, &format!("calc.py:{name}"));
        assert!(codes(found).contains(&code.to_string()), "{name}: {found}");
    }
    let found = entry(&report, "calc.py:calls_heap_param");
    assert!(details(found).contains("calc.py:heap_param"), "{found}");
    assert!(
        codes(entry(&report, "calc.py:calls_aug_int")).is_empty(),
        "{}",
        entry(&report, "calc.py:calls_aug_int")
    );
    // A `tuple[T, ...]` or `frozenset` return crosses back as a list or a
    // set (Momus's review of PR #84); a fixed tuple stays a tuple.
    for (name, shape) in [
        ("ids", "tuple[T, ...]"),
        ("by_name", "frozenset"),
        ("untyped_ids", "tuple[T, ...]"),
    ] {
        let text = details(entry(&report, &format!("calc.py:{name}")));
        assert!(
            text.contains("다른 종류") && text.contains(shape),
            "{name}: {text}"
        );
    }
    let text = details(entry(&report, "calc.py:pair"));
    assert!(!text.contains("다른 종류"), "pair: {text}");
    for name in ["aug_int", "total"] {
        let found = entry(&report, &format!("calc.py:{name}"));
        let found_codes = codes(found);
        assert!(
            !found_codes.contains(&"mutates_args".to_string())
                && !found_codes.contains(&"state".to_string()),
            "{name}: {found}"
        );
    }
}

/// The project `files` (with a `main.py`) before and after
/// `partial_link.py` links the functions of `calc.py` the plan names
/// (`functions`, the plan's entries), beside `stand_in` as the extension
/// module `_rustport_calc`: 5A has no core bodies, so a Python module
/// answers each call with the status tuple the bind crate would give.
/// Returns the folder (the linked copy is `linked/`) and the exit code and
/// stdout of `main.py` on the original and on the linked copy.
fn link_with_stand_in(
    files: &[(&str, &str)],
    functions: Value,
    stand_in: &str,
) -> (tempfile::TempDir, String, String) {
    link_records_with_stand_in(files, functions, serde_json::json!([]), stand_in)
}

/// [`link_with_stand_in`] with `calc.py`'s record classes (`records` of
/// the linking plan: id, class name, fields).
fn link_records_with_stand_in(
    files: &[(&str, &str)],
    functions: Value,
    records: Value,
    stand_in: &str,
) -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        write(&dir.path().join("src").join(name), text);
        write(&dir.path().join("linked").join(name), text);
    }
    let plan = dir.path().join("plan.json");
    fs::write(
        &plan,
        serde_json::json!({"modules": [{
            "file": "calc.py",
            "extension": "_rustport_calc",
            "functions": functions,
            "records": records,
        }]})
        .to_string(),
    )
    .unwrap();
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_link.py"))
        .arg(dir.path().join("linked"))
        .arg(&plan)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    write(&dir.path().join("linked/_rustport_calc.py"), stand_in);
    // `-E -s`, not `-I`: the script's folder must be on `sys.path`.
    let run = |folder: &str| {
        let out = Run::new("python3")
            .args(["-B", "-E", "-s"])
            .arg(dir.path().join(folder).join("main.py"))
            .output()
            .unwrap();
        format!(
            "exit {:?}\n{}{}",
            out.status.code(),
            stdout_text(&out),
            if out.status.success() {
                String::new()
            } else {
                stderr_text(&out)
            }
        )
    };
    let (original, linked) = (run("src"), run("linked"));
    (dir, original, linked)
}

/// `partial_calls.py` on the linked copy in `dir` with `given` as its
/// calls file, run in `dir`: its report of `id`, from the report file
/// (issue #99: stdout is not the report).
fn function_report(dir: &Path, given: Value, id: &str) -> Value {
    let calls = dir.join("calls.json");
    fs::write(&calls, given.to_string()).unwrap();
    let report_file = dir.join("calls-report.json");
    let _ = fs::remove_file(&report_file);
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_calls.py"))
        .arg(dir.join("linked"))
        .arg(&calls)
        .arg("0.01")
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert!(stdout_text(&out).is_empty(), "{}", stdout_text(&out));
    let report: Value = serde_json::from_slice(&fs::read(&report_file).unwrap()).unwrap();
    report["functions"][id].clone()
}

/// The linked copy in `dir` run as `compare --partial` runs a case
/// (`partial_hooks.py run`): its record (`fallbacks` by reason and
/// `core_failed` by kind, per function) and what it printed.
fn run_linked(dir: &Path) -> (Value, String) {
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("run")
        .arg(dir.join("linked"))
        .arg("run-record.json")
        .arg("-")
        .arg(dir.join("linked/main.py"))
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let record = serde_json::from_slice(&fs::read(dir.join("run-record.json")).unwrap()).unwrap();
    (record, stdout_text(&out))
}

/// Records and methods across the linking code (stage 5A-py2), with a
/// stand-in extension:
/// - each kind of method (plain, property, static, class) calls the
///   extension with every parameter, `self` or `cls` first, and goes back
///   to its original, taken out of the class (which keeps only what the
///   program wrote); each record class is registered, so the extension
///   gets an instance of exactly it;
/// - a call going back for an int beyond i64 is judged with the record's
///   fields walked (inside i64: a core failure; a wide field: not one);
/// - the capture writes a record as its class and fields, a class as
///   itself, and sees a method change its own object through another
///   name; the function comparison makes the records again, reaches each
///   kind of method and counts that change (`args_changed`, a failure).
#[test]
fn records_and_methods_link_capture_and_compare() {
    let calc = "from dataclasses import dataclass, field\nfrom typing import NamedTuple\n\n\n@dataclass(frozen=True, slots=True)\nclass Point:\n    x: float\n    y: float\n\n    def dist2(self, other: \"Point\") -> float:\n        return (self.x - other.x) ** 2 + (self.y - other.y) ** 2\n\n    @property\n    def norm(self) -> float:\n        return abs(self.x) + abs(self.y)\n\n    @staticmethod\n    def parse(text: str) -> \"Point\":\n        a, b = text.split(\",\")\n        return Point(float(a), float(b))\n\n    @classmethod\n    def origin(cls) -> \"Point\":\n        return cls(0.0, 0.0)\n\n\nclass Pair(NamedTuple):\n    i: int\n    j: int\n\n    def swapped(self) -> \"Pair\":\n        return Pair(self.j, self.i)\n\n\n@dataclass\nclass Bag:\n    items: list[int] = field(default_factory=list)\n\n    def grow(self, n: int) -> int:\n        keep = self.items\n        keep.append(n)\n        return len(keep)\n";
    let main = "import calc\n\np = calc.Point(1.0, 2.0)\nq = calc.Point.parse(\"4.0,6.0\")\nprint(p.dist2(q), q.norm, calc.Point.origin())\nprint(calc.Pair(1, 2).swapped(), calc.Pair(2 ** 70, 1).swapped())\nb = calc.Bag()\nprint(b.grow(3), b.grow(4), b)\nprint([k for k in list(vars(calc.Point)) + list(vars(calc.Bag)) if k.startswith(\"_rustport\")])\n";
    let method = |class: &str, name: &str, params: &[&str], kind: &str| {
        let n = class.chars().count();
        serde_json::json!({
            "id": format!("calc.py:{class}.{name}"), "name": name, "params": params,
            "keyword_only": [], "class": class, "kind": kind,
            "ext_name": format!("_rustport_m{n}_{class}_{name}"),
            "original": format!("_rustport_morig_{n}_{class}_{name}"),
        })
    };
    let functions = serde_json::json!([
        method("Point", "dist2", &["self", "other"], "method"),
        method("Point", "norm", &["self"], "property"),
        method("Point", "parse", &["text"], "static"),
        method("Point", "origin", &["cls"], "class"),
        method("Pair", "swapped", &["self"], "method"),
        method("Bag", "grow", &["self", "n"], "method"),
    ]);
    let records = serde_json::json!([
        {"id": "calc.py:Point", "name": "Point", "fields": ["x", "y"]},
        {"id": "calc.py:Pair", "name": "Pair", "fields": ["i", "j"]},
        {"id": "calc.py:Bag", "name": "Bag", "fields": ["items"]},
    ]);
    let stand_in = "import sys\n\n\ndef _rustport_m5_Point_dist2(self, other):\n    assert type(self) is sys._rustport_classes[\"calc.py:Point\"]\n    return (0, (self.x - other.x) ** 2 + (self.y - other.y) ** 2)\n\n\ndef _rustport_m5_Point_norm(self):\n    return (2, \"record\")\n\n\ndef _rustport_m5_Point_parse(text):\n    return (2, \"type\")\n\n\ndef _rustport_m5_Point_origin(cls):\n    assert cls is sys._rustport_classes[\"calc.py:Point\"]\n    return (0, cls(0.0, 0.0))\n\n\ndef _rustport_m4_Pair_swapped(self):\n    return (2, \"int-range\")\n\n\ndef _rustport_m3_Bag_grow(self, n):\n    return (2, \"type\")\n";
    let (dir, original, linked) = link_records_with_stand_in(
        &[("calc.py", calc), ("main.py", main)],
        functions.clone(),
        records,
        stand_in,
    );
    assert_eq!(
        original,
        "exit Some(0)\n25.0 10.0 Point(x=0.0, y=0.0)\nPair(i=2, j=1) Pair(i=1, j=1180591620717411303424)\n1 2 Bag(items=[3, 4])\n[]\n"
    );
    assert_eq!(linked, original);
    let (record, _) = run_linked(dir.path());
    assert_eq!(
        record["fallbacks"],
        serde_json::json!({
            "calc.py:Point.norm": {"record": 1},
            "calc.py:Point.parse": {"type": 1},
            "calc.py:Pair.swapped": {"int-range": 2},
            "calc.py:Bag.grow": {"type": 2},
        })
    );
    // `Pair(1, 2)`: every int inside i64, so the core failed; `Pair(2 **
    // 70, 1)`: the wide field is the reason. A record the bind crate could
    // not find or make is rustport's failure, the original's answer aside.
    assert_eq!(
        record["core_failed"],
        serde_json::json!({
            "calc.py:Point.norm": {"record": 1},
            "calc.py:Pair.swapped": {"int-range": 1},
        })
    );
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_hooks.py"))
        .arg("capture")
        .arg(dir.path().join("src"))
        .arg("record.json")
        .arg("calc.py:Point.dist2,calc.py:Point.norm,calc.py:Point.origin,calc.py:Bag.grow")
        .arg(dir.path().join("src/main.py"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let captured: Value =
        serde_json::from_slice(&fs::read(dir.path().join("record.json")).unwrap()).unwrap();
    let calls = &captured["calls"];
    let point = |x: &str, y: &str| {
        serde_json::json!([
            "object",
            "calc.Point",
            [["x", ["float", x]], ["y", ["float", y]]]
        ])
    };
    assert_eq!(
        calls["calc.py:Point.dist2"][0]["args"],
        serde_json::json!([point("1.0", "2.0"), point("4.0", "6.0")]),
        "{calls}"
    );
    assert_eq!(
        calls["calc.py:Point.origin"][0]["args"],
        serde_json::json!([["class", "calc.Point"]])
    );
    assert_eq!(
        calls["calc.py:Point.origin"][0]["result"],
        point("0.0", "0.0")
    );
    assert_eq!(
        calls["calc.py:Bag.grow"][0]["mutated"],
        serde_json::json!(["self"]),
        "{calls}"
    );
    let reach: serde_json::Map<String, Value> = functions
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["id"].as_str().unwrap().to_string(), f.clone()))
        .collect();
    let given = serde_json::json!({"calls": calls, "keyword_only": {}, "functions": reach});
    for id in ["calc.py:Point.dist2", "calc.py:Point.origin"] {
        let f = function_report(dir.path(), given.clone(), id);
        assert_eq!(
            (f["calls"].clone(), f["same"].clone()),
            (1.into(), 1.into()),
            "{id}: {f}"
        );
        assert_eq!(f["core_failed"], 0, "{id}: {f}");
        assert_eq!(f["args_changed"], 0, "{id}: {f}");
    }
    // The core called alone answers `record` too: a failure there as well.
    let norm = function_report(dir.path(), given.clone(), "calc.py:Point.norm");
    assert_eq!(norm["same"], 1, "{norm}");
    assert_eq!(
        norm["core_failed_kinds"],
        serde_json::json!({"record": 1}),
        "{norm}"
    );
    let grow = function_report(dir.path(), given, "calc.py:Bag.grow");
    assert_eq!(grow["calls"], 2, "{grow}");
    assert_eq!(grow["args_changed"], 2, "{grow}");
    assert_eq!(
        grow["args_changed_shown"][0]["changed"],
        serde_json::json!(["self"])
    );
}

/// A keyword-only parameter (Momus's review of PR #84): the extension
/// takes it by position, and the original, when the call goes back to it,
/// by name, as do the function comparison and its timing.
#[test]
fn keyword_only_parameters_go_back_by_name() {
    let calc = "def scale(x: float, *, factor: float = 2.0) -> float:\n    \"\"\"Scales.\"\"\"\n    return x * factor\n";
    let main = "import calc\n\nprint(calc.scale(3, factor=2.0), calc.scale(1.5), calc.scale(x=2.0, factor=0.5))\n";
    let (dir, original, linked) = link_with_stand_in(
        &[("calc.py", calc), ("main.py", main)],
        serde_json::json!([{
            "id": "calc.py:scale",
            "name": "scale",
            "params": ["x", "factor"],
            "keyword_only": ["factor"],
        }]),
        "def scale(x, factor):\n    return (2, \"type\")\n",
    );
    assert_eq!(original, "exit Some(0)\n6.0 3.0 1.0\n");
    assert_eq!(linked, original);
    let report = function_report(
        dir.path(),
        serde_json::json!({
            "calls": {"calc.py:scale": [
                {"args": [["int", "3"], ["float", "2.0"]], "result": ["float", "6.0"]},
            ]},
            "keyword_only": {"calc.py:scale": ["factor"]},
        }),
        "calc.py:scale",
    );
    assert_eq!(report["calls"], 1, "{report}");
    assert_eq!(report["different"], 0, "{report}");
    assert_eq!(report["original_differs"], 0, "{report}");
    assert_eq!(report["fallbacks"], serde_json::json!({"type": 1}));
    assert!(
        report["bench"]["rust_us"].as_f64().unwrap() > 0.0,
        "{report}"
    );
}

/// convert --partial carries a keyword-only parameter from the facts into
/// the plan (`kind`, schema 2) and the linking code of its `python/` copy
/// passes it by name.
#[test]
fn convert_partial_plans_keyword_only_parameters() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("dupfind");
    for (rel, bytes) in tree(&dupfind()) {
        let path = project.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    let core = project.join("src/textcore.py");
    let mut text = fs::read_to_string(&core).unwrap();
    text.push_str("\n\ndef scaled(x: float, *, factor: float = 2.0) -> float:\n    \"\"\"Scales.\"\"\"\n    return x * factor\n");
    fs::write(&core, text).unwrap();
    let out_dir = dir.path().join("out");
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .arg("--partial")
        .arg("textcore.py:scaled")
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&out_dir)
        .arg("--target-dir")
        .arg(shared_target("partial"))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    let plan: Value =
        serde_json::from_slice(&fs::read(out_dir.join("rustport-partial.json")).unwrap()).unwrap();
    assert_eq!(plan["schema_version"], 3, "{plan}");
    let kinds: Vec<(&str, &str)> = plan["functions"][0]["params"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["name"].as_str().unwrap(), p["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [("x", "positional"), ("factor", "keyword_only")],
        "{plan}"
    );
    let linked = fs::read_to_string(out_dir.join("python/textcore.py")).unwrap();
    assert!(
        linked.contains("= _rustport_ext.scaled(x, factor)\n")
            && linked.contains("_rustport_result = _rustport_orig_scaled(x, factor=factor)\n"),
        "{linked}"
    );
}

/// Issue #169: the fields, the function and the parameter of a record
/// conversion whose names the core check refuses wherever they stand
/// (`include`, `unsafe`), names that differ only in case and one outside
/// ASCII, which the check of the plan refused: each stopped the
/// conversion. The rules write other Rust names, and the values cross
/// under the source's.
#[test]
fn names_the_checks_refuse_cross_the_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let project = py_sample(
        dir.path(),
        "words",
        &[
            (
                "rules.py",
                "from dataclasses import dataclass\n\n\n@dataclass\nclass Rule:\n    include: str\n    unsafe: bool\n    이름: str\n    type: int\n    Type: int\n    type2: int\n\n\ndef include(rule: Rule, unsafe: int) -> Rule:\n    return Rule(rule.include + \"!\", not rule.unsafe, rule.이름 + rule.include, rule.Type, rule.type2, rule.type + unsafe)\n",
            ),
            (
                "main.py",
                "from rules import Rule, include\n\nprint(include(Rule(\"a\", False, \"나\", 1, 2, 3), 4))\n",
            ),
        ],
        &[("basic", "[]")],
    );
    let out = rustport().arg("record").arg(&project).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let out_dir = dir.path().join("out");
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .arg("--partial")
        .arg("rules.py:include")
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&out_dir)
        .arg("--target-dir")
        .arg(shared_target("partial"))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    let core = out_dir.join("core/src/rules.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    assert!(
        skeleton.contains("pub fn include_(rule: &Rule, unsafe_: i64) -> Rule"),
        "{skeleton}"
    );
    let from = skeleton.find("pub fn include_(").unwrap();
    let (before, function) = skeleton.split_at(from);
    let body = "Rule {\n        include_: format!(\"{}!\", rule.include_),\n        unsafe_: !rule.unsafe_,\n        uc774_ub984: format!(\"{}{}\", rule.uc774_ub984, rule.include_),\n        r#type: rule.type2,\n        type2: rule.type22,\n        type22: rule.r#type + unsafe_,\n    }";
    assert!(function.contains("todo!()"), "{skeleton}");
    let filled = format!("{before}{}", function.replacen("todo!()", body, 1));
    fs::write(&core, filled).unwrap();
    let report = run_json(
        &compare_partial_on(&project, &out_dir),
        "compare --partial include",
    );
    assert_eq!(report["passed"], 1, "{report}");
    let f = &report["functions"]["rules.py:include"];
    assert_eq!((&f["calls"], &f["same"]), (&1.into(), &1.into()), "{f}");
}

/// A module or a function named like a name the partial core check refuses
/// (issue #99, Momus's envpy probe on PR #100): `env.py` made the rules
/// write `use crate::env::{..}` into the core, which the check refused
/// before anything was built, and so would a project function `exists`
/// imported from another module. The rules call them `env_py` and
/// `exists2`, and the skeleton passes the check and builds. A module named
/// like another language's runtime (`go.py`) is `go_py`.
#[test]
fn a_module_named_like_a_refused_name_takes_another_name() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("envpy");
    let files = [
        (
            "sample.toml",
            "name = \"envpy\"\nlang = \"python\"\ndescription = \"a module named env\"\n\n[original]\nrun = [\"python3\", \"-B\", \"{src}/main.py\"]\n\n[rust]\nbin = \"envpy\"\n",
        ),
        ("cases/basic/case.toml", "args = []\n"),
        (
            "src/env.py",
            "LIMIT = 10\n\n\ndef clamp(x: int, lo: int, hi: int) -> int:\n    return min(hi, max(lo, x))\n\n\ndef exists(xs: list[int], x: int) -> bool:\n    return x in xs\n",
        ),
        ("src/go.py", "def twice(x: int) -> int:\n    return x * 2\n"),
        (
            "src/core.py",
            "from env import LIMIT, clamp, exists\nfrom go import twice\n\n\ndef score(xs: list[int]) -> int:\n    s = 1 if exists(xs, 0) else 0\n    for x in xs:\n        s += clamp(x, 0, LIMIT)\n    return twice(s)\n",
        ),
        (
            "src/main.py",
            "from core import score\n\nif __name__ == \"__main__\":\n    print(score([1, 5, 20, -3, 0]), score([]))\n",
        ),
    ];
    for (rel, text) in files {
        let path = project.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let out = rustport().arg("record").arg(&project).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let out_dir = dir.path().join("out");
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .arg("--partial")
        .arg("core.py:score")
        .arg("--skeleton-only")
        .arg("--out")
        .arg(&out_dir)
        .arg("--target-dir")
        .arg(shared_target("partial"))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        stdout_text(&out),
        stderr_text(&out)
    );
    let core = fs::read_to_string(out_dir.join("core/src/core_py.rs")).unwrap();
    assert!(core.contains("use crate::env_py::{"), "{core}");
    assert!(
        core.contains("exists2") && !core.contains("crate::env::"),
        "{core}"
    );
    // A module named like the Go runtime (Momus's modgopy probe, second
    // review) is not written at `src/go.rs`.
    assert!(core.contains("use crate::go_py::{twice};"), "{core}");
    assert!(!out_dir.join("core/src/go.rs").exists());
}

/// An exception or a panic of the Rust code goes back to the original
/// function (Momus's and Argus's reviews of PR #84), so the caller sees
/// the original's own exception: another module's class with its
/// attribute, a `KeyError` with its key as `args`, an implicit
/// `ZeroDivisionError` that `except Exception` catches. Nothing the Rust
/// answer names is imported (`tabnanny.NannyNag`). Every call that goes
/// back is judged there (Hermes-Jun's review round 3): a panic where the
/// original returned and an exception of another class than the
/// original's fail the core; the original's class and a panic where the
/// original raised do not. The function comparison runs the linked
/// function and compares the class, `str()` and `args`, and judges the
/// core alone the same way.
#[test]
fn rust_exceptions_and_panics_go_back_to_the_original() {
    let errors = "class ParseError(ValueError):\n    def __init__(self, line, message):\n        super().__init__(f\"line {line}: {message}\")\n        self.line = line\n";
    let calc = r#"import errors


def parse(line: str, n: int) -> int:
    if not line.isdigit():
        raise errors.ParseError(n, "not a number")
    return int(line)


def lookup(table: dict[str, int], key: str) -> int:
    return table[key]


def ratio(a: int, b: int) -> float:
    return a / b
"#;
    let main = r#"import sys

import calc
import errors

for line in ["12", "x"]:
    try:
        print(calc.parse(line, 3))
    except errors.ParseError as e:
        print(type(e).__name__, e, e.args, e.line)
try:
    calc.lookup({"a": 1}, "zz")
except LookupError as e:
    print(type(e).__name__, repr(str(e)), e.args)
try:
    calc.ratio(1, 0)
except Exception as e:
    print(type(e).__name__, e)
print(calc.lookup({"a": 1}, "a"), calc.ratio(1, 4))
print(sorted(m for m in ("this", "tabnanny") if m in sys.modules))
"#;
    let stand_in = r#"def parse(line, n):
    if line.isdigit():
        return (0, int(line))
    return (1, ("ParseError", "line 3: not a number"))


def lookup(table, key):
    return (3, "called `Option::unwrap()` on a `None` value")


def ratio(a, b):
    if b == 0:
        return (1, ("tabnanny.NannyNag", "division by zero"))
    return (0, a / b)
"#;
    let function = |name: &str, params: &[&str]| {
        serde_json::json!({
            "id": format!("calc.py:{name}"),
            "name": name,
            "params": params,
            "keyword_only": [],
        })
    };
    let (dir, original, linked) = link_with_stand_in(
        &[("errors.py", errors), ("calc.py", calc), ("main.py", main)],
        serde_json::json!([
            function("parse", &["line", "n"]),
            function("lookup", &["table", "key"]),
            function("ratio", &["a", "b"]),
        ]),
        stand_in,
    );
    assert_eq!(
        original,
        "exit Some(0)\n12\nParseError line 3: not a number ('line 3: not a number',) 3\nKeyError \"'zz'\" ('zz',)\nZeroDivisionError division by zero\n1 0.25\n[]\n"
    );
    assert_eq!(linked, original);
    let linked_text = fs::read_to_string(dir.path().join("linked/calc.py")).unwrap();
    assert!(!linked_text.contains("__import__"), "{linked_text}");
    let (record, printed) = run_linked(dir.path());
    assert_eq!(format!("exit Some(0)\n{printed}"), original);
    assert_eq!(
        record["fallbacks"],
        serde_json::json!({
            "calc.py:parse": {"exception": 1},
            "calc.py:lookup": {"panic": 2},
            "calc.py:ratio": {"exception": 1},
        })
    );
    assert_eq!(
        record["core_failed"],
        serde_json::json!({
            "calc.py:lookup": {"panic": 1},
            "calc.py:ratio": {"exception-class": 1},
        })
    );

    let given = serde_json::json!({
        "calls": {
            "calc.py:parse": [
                {"args": [["str", "x"], ["int", "3"]], "raised": [
                    "errors.ParseError",
                    "line 3: not a number",
                    ["tuple", [["str", "line 3: not a number"]]],
                ]},
                {"args": [["str", "12"], ["int", "3"]], "result": ["int", "12"]},
            ],
            "calc.py:lookup": [
                {"args": [["dict", [[["str", "a"], ["int", "1"]]]], ["str", "a"]], "result": ["int", "1"]},
            ],
            "calc.py:ratio": [
                {"args": [["int", "1"], ["int", "0"]], "raised": [
                    "builtins.ZeroDivisionError",
                    "division by zero",
                    ["tuple", [["str", "division by zero"]]],
                ]},
            ],
        },
        "keyword_only": {},
    });
    let parse = function_report(dir.path(), given.clone(), "calc.py:parse");
    assert_eq!(parse["calls"], 2, "{parse}");
    assert_eq!(parse["same"], 2, "{parse}");
    assert_eq!(parse["different"], 0, "{parse}");
    assert_eq!(parse["core_failed"], 0, "{parse}");
    assert_eq!(parse["fallbacks"], serde_json::json!({"exception": 1}));
    let lookup = function_report(dir.path(), given.clone(), "calc.py:lookup");
    assert_eq!(lookup["same"], 1, "{lookup}");
    assert_eq!(lookup["different"], 0, "{lookup}");
    assert_eq!(lookup["fallbacks"], serde_json::json!({"panic": 1}));
    assert_eq!(lookup["core_failed"], 1, "{lookup}");
    assert_eq!(lookup["core_failed_kinds"], serde_json::json!({"panic": 1}));
    // The program sees the original's ZeroDivisionError; the core named
    // another class.
    let ratio = function_report(dir.path(), given, "calc.py:ratio");
    assert_eq!(ratio["same"], 1, "{ratio}");
    assert_eq!(ratio["core_failed"], 1, "{ratio}");
    assert_eq!(
        ratio["core_failed_kinds"],
        serde_json::json!({"exception-class": 1})
    );

    // The comparison reads the class and `args`, not the message alone: a
    // recording with other `args`, or another class with the same name in
    // another module, is a difference.
    let raised = |class: &str, arg: &str| {
        serde_json::json!({"args": [["str", "x"], ["int", "3"]], "raised": [
            class,
            "line 3: not a number",
            ["tuple", [["str", arg]]],
        ]})
    };
    let tampered = serde_json::json!({
        "calls": {"calc.py:parse": [
            raised("errors.ParseError", "line 4: not a number"),
            raised("other.ParseError", "line 3: not a number"),
        ]},
        "keyword_only": {},
    });
    let parse = function_report(dir.path(), tampered, "calc.py:parse");
    assert_eq!(parse["different"], 2, "{parse}");
    assert_eq!(parse["original_differs"], 2, "{parse}");
}

/// A core going back for an `int` beyond i64 is a core failure where the
/// arguments and the original's value are inside i64, judged by the
/// linking code on every such call (a case) and in the function
/// comparison, which also shows those calls apart (`core_int_range`, with
/// the arguments). Beyond i64 already, or a value of another type (a
/// `float` parameter given an `int` on every call, Momus's third review),
/// the call never reached the core: shown, not a failure. Momus's and
/// Argus's second and third reviews of PR #84.
#[test]
fn the_core_is_judged_where_a_call_goes_back() {
    let calc = "def scale(n: int) -> int:\n    return n * 3\n\n\ndef shrink(n: int) -> int:\n    return n % 7\n\n\ndef grow(n: int) -> int:\n    return n << 64\n\n\ndef ident(n: int) -> int:\n    return n\n\n\ndef half(x: float) -> float:\n    return x / 2\n";
    let main = "import calc\n\nprint(calc.scale(2), calc.shrink(2 ** 70), calc.grow(2), calc.ident(1), calc.ident(20), calc.half(3))\n";
    let function = |name: &str| serde_json::json!({"id": format!("calc.py:{name}"), "name": name, "params": ["n"], "keyword_only": []});
    let (dir, original, linked) = link_with_stand_in(
        &[("calc.py", calc), ("main.py", main)],
        serde_json::json!([
            function("scale"),
            function("shrink"),
            function("grow"),
            function("ident"),
            {"id": "calc.py:half", "name": "half", "params": ["x"], "keyword_only": []},
        ]),
        "def scale(n):\n    return (2, \"int-range\")\n\n\ndef shrink(n):\n    return (2, \"int-range\")\n\n\ndef grow(n):\n    return (2, \"int-range\")\n\n\ndef ident(n):\n    return (0, n) if n < 10 else (2, \"int-range\")\n\n\ndef half(x):\n    return (2, \"type\")\n",
    );
    assert_eq!(
        original,
        format!("exit Some(0)\n6 2 {} 1 20 1.5\n", 1u128 << 65)
    );
    assert_eq!(linked, original);
    // As a case: every call that went back is judged where it went back.
    let (record, _) = run_linked(dir.path());
    assert_eq!(
        record["fallbacks"],
        serde_json::json!({
            "calc.py:scale": {"int-range": 1},
            "calc.py:shrink": {"int-range": 1},
            "calc.py:grow": {"int-range": 1},
            "calc.py:ident": {"int-range": 1},
            "calc.py:half": {"type": 1},
        })
    );
    assert_eq!(
        record["core_failed"],
        serde_json::json!({
            "calc.py:scale": {"int-range": 1},
            "calc.py:ident": {"int-range": 1},
        })
    );
    let int = |n: u128| serde_json::json!(["int", n.to_string()]);
    let given = serde_json::json!({
        "calls": {
            "calc.py:scale": [{"args": [int(2)], "result": int(6)}],
            "calc.py:shrink": [{"args": [int(1 << 70)], "result": int(2)}],
            "calc.py:grow": [{"args": [int(2)], "result": int(1 << 65)}],
            "calc.py:ident": [
                {"args": [int(1)], "result": int(1)},
                {"args": [int(20)], "result": int(20)},
            ],
            "calc.py:half": [{"args": [int(3)], "result": ["float", "1.5"]}],
        },
        "keyword_only": {},
    });
    // Inside i64: a core failure, judged by the linking code and on the
    // core's own answer (counted once).
    let scale = function_report(dir.path(), given.clone(), "calc.py:scale");
    assert_eq!(scale["same"], 1, "{scale}");
    assert_eq!(scale["core_int_range"], 1, "{scale}");
    assert_eq!(scale["core_failed"], 1, "{scale}");
    assert_eq!(
        scale["core_failed_kinds"],
        serde_json::json!({"int-range": 1})
    );
    assert_eq!(
        scale["core_int_range_shown"][0]["args"],
        "[[\"int\", \"2\"]]"
    );
    // An argument (shrink) or the value (grow) beyond i64 already: shown,
    // not a failure.
    for id in ["calc.py:shrink", "calc.py:grow"] {
        let f = function_report(dir.path(), given.clone(), id);
        assert_eq!(f["core_int_range"], 1, "{id}: {f}");
        assert_eq!(f["core_failed"], 0, "{id}: {f}");
    }
    let ident = function_report(dir.path(), given.clone(), "calc.py:ident");
    assert_eq!(ident["core_failed"], 1, "{ident}");
    // An int for a float on every call: a boundary mismatch, no failure.
    let half = function_report(dir.path(), given, "calc.py:half");
    assert_eq!(half["fallbacks"], serde_json::json!({"type": 1}));
    assert_eq!(half["core_failed"], 0, "{half}");
}

/// The linking code goes into the user's module, which may define its own
/// `type` (a lexer's token kind, above the linking code) or `set` (a
/// settings store, below it): the judgment uses the builtins all the same
/// (issue #87, Momus's fourth review of PR #84). The core's `ValueError`
/// is the original's, so the program's `except ValueError` still catches
/// it; a set holding an int beyond i64 goes back for `int-range` and is
/// not the core's failure.
#[test]
fn the_linking_code_uses_the_builtins_not_the_modules_names() {
    let calc = "STORE = {}\n\n\ndef type(token: str) -> str:\n    return \"num\" if token.isdigit() else \"word\"\n\n\ndef to_int(s: str) -> int:\n    if not s.isdigit():\n        raise ValueError(\"not a number: \" + s)\n    return int(s)\n\n\ndef smallest(xs: set[int]) -> int:\n    return min(xs)\n\n\ndef set(key: str, value: int) -> None:\n    STORE[key] = value\n";
    let main = "import calc\n\ntry:\n    calc.to_int(\"x1\")\nexcept ValueError as e:\n    print(\"bad:\", e)\nprint(calc.to_int(\"12\"), calc.smallest({2 ** 70, 5}), calc.type(\"1\"))\ncalc.set(\"k\", 1)\nprint(calc.STORE)\n";
    let (dir, original, linked) = link_with_stand_in(
        &[("calc.py", calc), ("main.py", main)],
        serde_json::json!([
            {"id": "calc.py:to_int", "name": "to_int", "params": ["s"], "keyword_only": []},
            {"id": "calc.py:smallest", "name": "smallest", "params": ["xs"], "keyword_only": []},
        ]),
        "def to_int(s):\n    return (0, int(s)) if s.isdigit() else (1, (\"ValueError\", \"not a number: \" + s))\n\n\ndef smallest(xs):\n    return (2, \"int-range\") if max(xs) > 2 ** 63 - 1 else (0, min(xs))\n",
    );
    assert_eq!(
        original,
        "exit Some(0)\nbad: not a number: x1\n12 5 num\n{'k': 1}\n"
    );
    assert_eq!(linked, original);
    let (record, printed) = run_linked(dir.path());
    assert_eq!(format!("exit Some(0)\n{printed}"), original);
    assert_eq!(
        record["fallbacks"],
        serde_json::json!({
            "calc.py:to_int": {"exception": 1},
            "calc.py:smallest": {"int-range": 1},
        })
    );
    assert_eq!(record["core_failed"], serde_json::json!({}));
}

/// The new judgments of review round 3 in time, on worst shapes of 2000:
/// the linking code judging 2000 calls that go back for `int-range`, each
/// given a list of 2000 ints inside i64 (a walk per call, bounded at
/// 100000 items), and `partial_facts.py` reading a script of 2000
/// top-level assignments of calls (2000 harmless, then one into the
/// project).
#[test]
fn the_judgments_of_review_round_3_run_in_time() {
    let n = 2000;
    let calc = "def total(xs: list[int]) -> int:\n    return sum(xs)\n";
    let main = format!(
        "import calc\n\nXS = list(range({n}))\nt = 0\nfor _ in range({n}):\n    t += calc.total(XS)\nprint(t)\n"
    );
    let (dir, original, linked) = link_with_stand_in(
        &[("calc.py", calc), ("main.py", &main)],
        serde_json::json!([{"id": "calc.py:total", "name": "total", "params": ["xs"], "keyword_only": []}]),
        "def total(xs):\n    return (2, \"int-range\")\n",
    );
    assert_eq!(linked, original);
    let started = Instant::now();
    let (record, _) = run_linked(dir.path());
    let took = started.elapsed();
    assert!(took.as_secs() < 60, "{took:?}");
    assert_eq!(
        record["core_failed"],
        serde_json::json!({"calc.py:total": {"int-range": n}})
    );

    let mut script = String::from("import logging\n\n\ndef load() -> int:\n    return 1\n\n\n");
    for i in 0..n {
        script.push_str(&format!(
            "V{i} = logging.getLogger(\"a.b.c.{i}\").getChild(\"x\")\n"
        ));
    }
    script.push_str("LAST = load()\n");
    write(&dir.path().join("facts/main.py"), &script);
    let started = Instant::now();
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_facts.py"))
        .arg(dir.path().join("facts"))
        .output()
        .unwrap();
    let took = started.elapsed();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert!(took.as_secs() < 60, "{took:?}");
    let facts: Value = serde_json::from_str(&stdout_text(&out)).unwrap();
    assert_eq!(
        facts["runs_at_import"],
        serde_json::json!({"main.py": 8 + n})
    );
}

/// A core that keeps a state (Argus's third review of PR #84): it panics
/// on a first call, which goes back to the original, and answers a wrong
/// value on the next. A case calls it once, so its output is the
/// original's; the linking code judges that call a core failure. The
/// function comparison catches both: the linked call's panic where the
/// original returned, and the core's own wrong value. A core the other
/// way round (`count`: right on a first call, a panic on the next) gives
/// the case and the linked call its right value; the core's own call
/// panics. So does `size`, whose own call answers `record` (a record the
/// bind crate could not make: rustport's failure, stage 5A-py2).
#[test]
fn a_core_with_a_state_is_judged_on_each_call() {
    let calc = "def total(xs: list[int]) -> int:\n    return sum(xs)\n\n\ndef count(xs: list[int]) -> int:\n    return len(xs)\n\n\ndef size(xs: list[int]) -> int:\n    return len(xs)\n";
    let main = "import calc\n\nprint(calc.total([1, 2]), calc.count([1, 2]), calc.size([1, 2]))\n";
    let (dir, original, linked) = link_with_stand_in(
        &[("calc.py", calc), ("main.py", main)],
        serde_json::json!([
            {"id": "calc.py:total", "name": "total", "params": ["xs"], "keyword_only": []},
            {"id": "calc.py:count", "name": "count", "params": ["xs"], "keyword_only": []},
            {"id": "calc.py:size", "name": "size", "params": ["xs"], "keyword_only": []},
        ]),
        "_SEEN = [False]\n_FLIP = [False]\n_TURN = [False]\n\n\ndef total(xs):\n    if not xs:\n        return (0, 0)\n    if not _SEEN[0]:\n        _SEEN[0] = True\n        return (3, \"a first call\")\n    _SEEN[0] = False\n    return (0, 0)\n\n\ndef count(xs):\n    _FLIP[0] = not _FLIP[0]\n    if _FLIP[0]:\n        return (0, len(xs))\n    return (3, \"a second call\")\n\n\ndef size(xs):\n    _TURN[0] = not _TURN[0]\n    if _TURN[0]:\n        return (0, len(xs))\n    return (2, \"record\")\n",
    );
    assert_eq!(original, "exit Some(0)\n3 2 2\n");
    assert_eq!(linked, original);
    let (record, _) = run_linked(dir.path());
    assert_eq!(
        record["core_failed"],
        serde_json::json!({"calc.py:total": {"panic": 1}})
    );
    let int = |n: u64| serde_json::json!(["int", n.to_string()]);
    let list = |items: &[u64]| {
        serde_json::json!(["list", items.iter().map(|&n| int(n)).collect::<Vec<_>>()])
    };
    let given = serde_json::json!({
        "calls": {
            "calc.py:total": [
                {"args": [list(&[1, 2])], "result": int(3)},
                {"args": [list(&[5])], "result": int(5)},
                {"args": [list(&[])], "result": int(0)},
            ],
            "calc.py:count": [
                {"args": [list(&[1, 2])], "result": int(2)},
                {"args": [list(&[7])], "result": int(1)},
            ],
            "calc.py:size": [
                {"args": [list(&[1, 2])], "result": int(2)},
                {"args": [list(&[7])], "result": int(1)},
            ],
        },
        "keyword_only": {},
    });
    let total = function_report(dir.path(), given.clone(), "calc.py:total");
    assert_eq!(total["same"], 3, "{total}");
    assert_eq!(total["core_failed"], 2, "{total}");
    assert_eq!(
        total["core_failed_kinds"],
        serde_json::json!({"panic": 2, "value": 2})
    );
    let count = function_report(dir.path(), given.clone(), "calc.py:count");
    assert_eq!(count["same"], 2, "{count}");
    assert_eq!(count["fallbacks"], serde_json::json!({}), "{count}");
    assert_eq!(count["core_failed"], 2, "{count}");
    assert_eq!(count["core_failed_kinds"], serde_json::json!({"panic": 2}));
    let size = function_report(dir.path(), given, "calc.py:size");
    assert_eq!(size["same"], 2, "{size}");
    assert_eq!(size["fallbacks"], serde_json::json!({}), "{size}");
    assert_eq!(size["core_failed"], 2, "{size}");
    assert_eq!(size["core_failed_kinds"], serde_json::json!({"record": 2}));
}

/// A recursion that goes back to the original at every level costs two
/// frames per level (the stub and the original), not three (Momus's
/// second review of PR #84): at depth 420 the linked copy answers as the
/// original does, where three frames per level passed Python's limit of
/// 1000. The limit at about half the original's depth is documented.
#[test]
fn a_recursion_going_back_at_every_level_keeps_its_depth() {
    let calc = "def depth(n: float) -> float:\n    \"\"\"Counts down.\"\"\"\n    return 0.0 if n <= 0 else 1.0 + depth(n - 1)\n";
    let main = "import calc\n\nprint(calc.depth(420))\n";
    let (dir, original, linked) = link_with_stand_in(
        &[("calc.py", calc), ("main.py", main)],
        serde_json::json!([{
            "id": "calc.py:depth",
            "name": "depth",
            "params": ["n"],
            "keyword_only": [],
        }]),
        // An int where a float goes: every level goes back (`type`).
        "def depth(n):\n    return (2, \"type\")\n",
    );
    assert_eq!(original, "exit Some(0)\n420.0\n");
    assert_eq!(linked, original);
    let text = fs::read_to_string(dir.path().join("linked/calc.py")).unwrap();
    assert!(
        text.contains("        _rustport_result = _rustport_orig_depth(n)\n"),
        "{text}"
    );
    // Judged on every level as a case (review round 3): the judgment runs
    // after the original returns, at its depth, so the depth holds.
    let (record, printed) = run_linked(dir.path());
    assert_eq!(printed, "420.0\n");
    assert_eq!(
        record["fallbacks"],
        serde_json::json!({"calc.py:depth": {"type": 421}})
    );
    assert_eq!(record["core_failed"], serde_json::json!({}));
}

/// The default expressions of a linked function run once, as in the
/// original (Momus's review of PR #84: the copy kept for going back ran
/// them again at import), and the copy has the same defaults.
#[test]
fn default_expressions_run_once() {
    let calc = r#"COUNT = [0]


def _tick() -> int:
    COUNT[0] += 1
    return COUNT[0]


def tag(x: str, label: int = _tick(), *, sep: str = "-" + "-") -> str:
    """Tags."""
    return f"{x}{sep}{label}"
"#;
    let main = r#"import calc

print(calc.tag("a"), calc.tag("b", sep="+"), calc.COUNT[0])
copy = getattr(calc, "_rustport_orig_tag", calc.tag)
print(copy.__defaults__, copy.__kwdefaults__)
"#;
    let (_dir, original, linked) = link_with_stand_in(
        &[("calc.py", calc), ("main.py", main)],
        serde_json::json!([{
            "id": "calc.py:tag",
            "name": "tag",
            "params": ["x", "label", "sep"],
            "keyword_only": ["sep"],
        }]),
        "def tag(x, label, sep):\n    return (2, \"type\")\n",
    );
    assert_eq!(original, "exit Some(0)\na--1 b+1 1\n(1,) {'sep': '--'}\n");
    assert_eq!(linked, original);
}

/// `partial_link.py` rewrites 2000 chosen functions of one module in
/// time (one pass over the lines), each with a default and a keyword-only
/// parameter, plus one function of 2000 defaults (each written as `None`
/// in the original's copy), and the result still compiles.
#[test]
fn linking_2000_functions_reads_in_time() {
    let n = 2000;
    let dir = tempfile::tempdir().unwrap();
    let mut text = String::new();
    let mut functions = Vec::new();
    for i in 0..n {
        text.push_str(&format!(
            "def k{i}(a: int, b: int = {i}, *, c: int = {i} + 1) -> int:\n    \"\"\"Doc {i}.\"\"\"\n    return a * {i} + b + c\n\n\n"
        ));
        functions.push(serde_json::json!({
            "id": format!("core.py:k{i}"),
            "name": format!("k{i}"),
            "params": ["a", "b", "c"],
            "keyword_only": ["c"],
        }));
    }
    let wide: Vec<String> = (0..n).map(|i| format!("p{i}: int = {i}")).collect();
    text.push_str(&format!(
        "def wide({}) -> int:\n    return p0\n",
        wide.join(", ")
    ));
    functions.push(serde_json::json!({
        "id": "core.py:wide",
        "name": "wide",
        "params": (0..n).map(|i| format!("p{i}")).collect::<Vec<_>>(),
        "keyword_only": [],
    }));
    let copy = dir.path().join("copy");
    write(&copy.join("core.py"), &text);
    let plan = dir.path().join("plan.json");
    fs::write(
        &plan,
        serde_json::json!({"modules": [{
            "file": "core.py",
            "extension": "_rustport_core",
            "functions": functions,
        }]})
        .to_string(),
    )
    .unwrap();
    let started = Instant::now();
    let out = Run::new("python3")
        .args(["-I", "-B"])
        .arg(repo().join("frontends/python/partial_link.py"))
        .arg(&copy)
        .arg(&plan)
        .output()
        .unwrap();
    let took = started.elapsed();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert!(took.as_secs() < 60, "{took:?}");
    let linked = fs::read_to_string(copy.join("core.py")).unwrap();
    assert_eq!(linked.matches("def _rustport_orig_k").count(), n);
    assert_eq!(linked.matches("\n    _rustport_back(").count(), n + 1);
    assert!(linked.contains("    _rustport_result = _rustport_orig_k7(a, b, c=c)\n"));
    assert_eq!(linked.matches("\n_rustport_same_defaults(").count(), n + 1);
    assert!(
        linked.contains("def _rustport_orig_k7(a: int, b: int = None, *, c: int = None) -> int:")
    );
    assert!(linked.contains(&format!("p{}: int = None) -> int:", n - 1)));
    // The linked function keeps the signature as written.
    let last = format!("p{}: int = {}) -> int:", n - 1, n - 1);
    assert_eq!(linked.matches(&last).count(), 1);
    assert_eq!(
        linked
            .matches("# ---- rustport partial conversion: linking code")
            .count(),
        1
    );
    let out = Run::new("python3")
        .args(["-I", "-B", "-m", "py_compile"])
        .arg(copy.join("core.py"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
}

/// Review of PR #370: a file with two functions of one name, or a value
/// with the name of a class in it, is read since the last one stays. The
/// facts have both functions as `main.py:size`, so `suggest` judged the
/// first by the signature of the last. Both commands end with the place.
#[test]
fn a_name_defined_twice_ends_suggest_and_convert_partial() {
    let size = "def size(x: int) -> int:\n    return x\n\n\ndef size(x: int, y: int = 1) -> int:\n    return x + y\n\n\nprint(size(1))\n";
    let alias = "from dataclasses import dataclass\nfrom typing import Optional\n\n\n@dataclass\nclass A:\n    n: int\n\n\nA = Optional[A]\n\n\ndef size(x: int) -> int:\n    return x\n\n\nprint(size(1))\n";
    for (source, place) in [
        (
            size,
            "main.py:5: module name defined twice (size): def size(x: int, y: int = 1) -> int:",
        ),
        (
            alias,
            "main.py:10: module name defined twice (A): A = Optional[A]",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("twice");
        write(&project.join("src/main.py"), source);
        let (report, out_dir) = (dir.path().join("suggest.json"), dir.path().join("out"));
        let suggest = rustport()
            .arg("suggest")
            .arg(&project)
            .arg("--out")
            .arg(&report)
            .output()
            .unwrap();
        let convert = rustport()
            .arg("convert")
            .arg(&project)
            .args(["--partial", "main.py:size", "--skeleton-only", "--out"])
            .arg(&out_dir)
            .output()
            .unwrap();
        for out in [&suggest, &convert] {
            let text = stderr_text(out);
            assert_eq!(out.status.code(), Some(1), "{text}");
            assert!(
                text.contains("같은 이름의 함수, 클래스, 값을 두 번 정해 멈췄습니다")
                    && text.contains(&format!("  | {place}\n")),
                "{text}"
            );
        }
        assert!(!report.exists() && !out_dir.exists());
    }
}

/// Review of PR #370: `util.heapq.heappush(h, x)` changes `h` for
/// `suggest` and `convert --partial` too. The function passed as one that
/// changes nothing, and the caller would have kept its own list.
#[test]
fn a_change_by_a_standard_function_through_a_module_stays_in_python() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("heap");
    write(
        &project.join("src/util.py"),
        "import heapq\nfrom bisect import insort as put\n",
    );
    let main = "import util\nfrom util import heapq as hq\n\nQUEUE: list[int] = []\n\n\ndef push(h: list[int], x: int) -> int:\n    util.heapq.heappush(h, x)\n    return len(h)\n\n\ndef put_in(xs: list[int], x: int) -> int:\n    util.put(xs, x)\n    return len(xs)\n\n\ndef pop(h: list[int]) -> int:\n    return hq.heappop(h)\n\n\ndef keep(x: int) -> int:\n    util.heapq.heappush(QUEUE, x)\n    return x\n\n\ndef top(h: list[int]) -> int:\n    return util.heapq.nlargest(1, h)[0]\n\n\nprint(push([], 1), put_in([], 1), pop([1]), keep(1), top([1]))\n";
    write(&project.join("src/main.py"), main);
    let report = suggest(&project, true, dir.path());
    for (name, code) in [
        ("push", "mutates_args"),
        ("put_in", "mutates_args"),
        ("pop", "mutates_args"),
        ("keep", "state"),
    ] {
        let found = entry(&report, &format!("main.py:{name}"));
        assert!(codes(found).contains(&code.to_string()), "{name}: {found}");
    }
    let top = entry(&report, "main.py:top");
    assert!(!codes(top).contains(&"mutates_args".to_string()), "{top}");

    let out_dir = dir.path().join("out");
    let out = rustport()
        .arg("convert")
        .arg(&project)
        .args(["--partial", "main.py:push", "--skeleton-only", "--out"])
        .arg(&out_dir)
        .output()
        .unwrap();
    let text = stderr_text(&out);
    assert_eq!(out.status.code(), Some(2), "{text}");
    assert!(
        text.contains("옮길 수 없는 함수입니다: main.py:push: ")
            && text.contains("인자를 제자리에서 바꿉니다(경계를 넘으면 사본이 바뀝니다): h"),
        "{text}"
    );
    assert!(!out_dir.exists());
}
