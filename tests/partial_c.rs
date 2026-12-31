//! Stage 5A-c (docs/partial.md "C"): `suggest`, `convert --partial` and
//! `compare --partial` on the blockpack sample with its hand-written
//! reference core, the bind's pointer and length checks on a program of
//! edge calls, the cores the check refuses before anything is built, and
//! the worst shapes of 2000 read in time. No model call.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use common::*;
use serde_json::{Value, json};

fn blockpack() -> PathBuf {
    repo().join("samples/c/blockpack")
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
        .arg(shared_target("partial-c"))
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
        .arg(shared_target("partial-c"))
        .output()
        .unwrap()
}

/// The safety score puts pack.c's buffer functions first; the outer
/// layer says why each function stays.
#[test]
fn suggest_puts_the_c_core_in_the_top_three() {
    let dir = tempfile::tempdir().unwrap();
    let report = suggest(&blockpack(), dir.path());
    assert_eq!(report["lang"], "c");
    assert_eq!(report["profiled_cases"], 14, "{report}");
    let top: Vec<&str> = report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .take(3)
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    for id in [
        "pack.c:pack_block",
        "pack.c:rle_encode",
        "pack.c:unpack_block",
    ] {
        assert!(top.contains(&id), "{top:?}");
    }
    let pack = entry(&report, "pack.c:pack_block");
    assert!(pack["profile"]["calls"].as_u64().unwrap() >= 8192, "{pack}");
    let has = |id: &str, code: &str| {
        let e = entry(&report, id);
        assert!(codes(e).contains(&code.to_string()), "{id}: {e}");
    };
    has("main.c:main", "io");
    has("main.c:print_ratio", "io");
    has("cli.c:cli_log", "variadic");
    has("pack.c:cached_checksum", "state");
    has("main.c:read_all", "boundary");
}

/// The reference selection converted (skeleton), its core filled with
/// `reference-partial/core/src/pack.rs`, then compared: every case passes,
/// every call of the four functions is compared and the same, and nothing
/// goes back to the original. What a function writes reaches the core as
/// `MaybeUninit` over the program's `malloc`ed memory. `unsafe` in the
/// core or a plan naming another core path stops before the build.
#[test]
fn the_reference_c_partial_conversion_passes_every_case() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let before = tree(&blockpack());
    let out = convert(
        &blockpack(),
        &blockpack().join("reference-partial/rustport-partial.toml"),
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
        "core/src/pack.rs",
        "bind/Cargo.toml",
        "bind/Cargo.lock",
        "bind/src/lib.rs",
        "c/pack.c",
        "c/__rustport_link.c",
        "rustport-partial.json",
        "rustport-partial.toml",
    ] {
        assert!(out_dir.join(part).is_file(), "{part}");
    }
    let skeleton = fs::read_to_string(out_dir.join("core/src/pack.rs")).unwrap();
    assert!(
        skeleton
            .contains("mut dst: &mut [std::mem::MaybeUninit<u8>], mut dst_size: usize) -> usize"),
        "{skeleton}"
    );
    assert!(
        skeleton.contains("mut lo: &mut std::mem::MaybeUninit<i32>"),
        "{skeleton}"
    );
    let linked = fs::read_to_string(out_dir.join("c/pack.c")).unwrap();
    assert!(linked.contains("__rustport_orig_pack_block("), "{linked}");
    let plan: Value =
        serde_json::from_slice(&fs::read(out_dir.join("rustport-partial.json")).unwrap()).unwrap();
    assert_eq!(plan["lang"], "c");
    assert_eq!(plan["functions"].as_array().unwrap().len(), 4);
    fs::copy(
        blockpack().join("reference-partial/core/src/pack.rs"),
        out_dir.join("core/src/pack.rs"),
    )
    .unwrap();
    // The folder's linked copy is not what runs.
    fs::write(
        out_dir.join("c/main.c"),
        "#error the folder copy was built\n",
    )
    .unwrap();

    let out = compare(&blockpack(), &out_dir);
    let report = run_json(&out, "compare --partial");
    let cases = report["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 14);
    assert_eq!(report["passed"], 14, "{report}");
    assert_eq!(report["fallback_reasons"], json!({}), "{report}");
    assert_eq!(report["core_failed"], json!({}), "{report}");
    assert!(cases.iter().all(|c| c["judged"] == true), "{report}");
    let functions = report["functions"].as_object().unwrap();
    assert_eq!(functions.len(), 4);
    for (id, f) in functions {
        assert_eq!(f["different"], 0, "{id}: {f}");
        assert_eq!(f["core_failed"], 0, "{id}: {f}");
        assert_eq!(f["same"], f["calls"], "{id}: {f}");
        assert!(f["same"].as_u64().unwrap() > 0, "{id}: {f}");
    }
    assert!(functions["pack.c:pack_block"]["same"].as_u64().unwrap() >= 8192);
    assert_eq!(report["unrecorded_cases"], json!([]));
    assert_eq!(report["unchecked_functions"], json!([]));

    let refused = |what: &str, expect: &str| {
        let out = compare(&blockpack(), &out_dir);
        assert_eq!(out.status.code(), Some(1), "{what}: {}", stdout_text(&out));
        assert!(
            stderr_text(&out).contains(expect),
            "{what}: {}",
            stderr_text(&out)
        );
    };
    let core = out_dir.join("core/src/pack.rs");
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
        kept.replace("partial_core::pack::minmax", "partial_core::pack::adler32"),
    )
    .unwrap();
    refused("plan", "rustport-partial.json");
    fs::write(&plan_path, kept).unwrap();
    assert_eq!(tree(&blockpack()), before, "the sample changed");
}

/// A chosen `static` function (wordstat's `hash`, private to table.c, its
/// length shown by a count-down loop) is `pub` in the core the bind crate
/// calls, and runs from convert to compare on every case.
#[test]
fn a_chosen_static_c_function_is_public_in_the_core() {
    let wordstat = repo().join("samples/c/wordstat");
    let dir = tempfile::tempdir().unwrap();
    let selection = dir.path().join("rustport-partial.toml");
    write(&selection, "functions = [\"table.c:hash\"]\n");
    let out_dir = dir.path().join("out");
    let out = convert(&wordstat, &selection, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let core = out_dir.join("core/src/table.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    let head = "pub fn hash(mut s: &[u8], mut n: usize) -> u32 {\n    todo!()\n}\n";
    assert!(skeleton.contains(head), "{skeleton}");
    let linked = fs::read_to_string(out_dir.join("c/table.c")).unwrap();
    assert!(
        linked.contains("static uint32_t __rustport_orig_hash("),
        "{linked}"
    );
    let fnv = "pub fn hash(mut s: &[u8], mut n: usize) -> u32 {\n    let mut h: u32 = 2166136261;\n    while n > 0 {\n        h ^= u32::from(s[0]);\n        h = h.wrapping_mul(16777619);\n        s = &s[1..];\n        n -= 1;\n    }\n    h\n}\n";
    fs::write(&core, skeleton.replace(head, fnv)).unwrap();
    let report = run_json(&compare(&wordstat, &out_dir), "compare --partial hash");
    assert_eq!(report["passed"], 17, "{report}");
    assert_eq!(report["fallback_reasons"], json!({}), "{report}");
    let f = &report["functions"]["table.c:hash"];
    assert!(f["calls"].as_u64().unwrap() > 0, "{f}");
    assert_eq!(f["same"], f["calls"], "{f}");
    assert_eq!(f["core_failed"], 0, "{f}");
}

/// Issue #191: an earlier C output kept its `c/` when the folder was
/// written again, so the linked copy went through a link left in it and
/// the text of the project's file landed outside the folder.
#[test]
fn a_c_output_written_again_goes_through_no_link_left_in_it() {
    let wordstat = repo().join("samples/c/wordstat");
    let dir = tempfile::tempdir().unwrap();
    let selection = dir.path().join("rustport-partial.toml");
    write(&selection, "functions = [\"table.c:hash\"]\n");
    let out_dir = dir.path().join("out");
    let out = convert(&wordstat, &selection, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let linked = out_dir.join("c/table.c");
    let mark = "static uint32_t __rustport_orig_hash(";
    let first = fs::read_to_string(&linked).unwrap();
    assert!(first.contains(mark), "{first}");

    // The copy's file becomes a link out of the folder.
    let victim = dir.path().join("victim");
    write(&victim, "KEEP");
    fs::remove_file(&linked).unwrap();
    std::os::unix::fs::symlink(&victim, &linked).unwrap();
    let out = convert(&wordstat, &selection, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert_eq!(fs::read_to_string(&victim).unwrap(), "KEEP");
    // The copy has a file of its own under the name again.
    assert!(fs::symlink_metadata(&linked).unwrap().is_file());
    let again = fs::read_to_string(&linked).unwrap();
    assert!(again.contains(mark), "{again}");
}

/// A file, a function, parameters and fields named like a Rust keyword
/// (`match` is an everyday C function): the check of the plan refused the
/// `r#match` the rules write.
#[test]
fn c_names_that_are_rust_keywords_cross_the_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "match",
        &[
            (
                "match.h",
                "typedef struct { int type; int loop; } Item;\nint match(Item item, int move);\n",
            ),
            (
                "match.c",
                "#include \"match.h\"\n\nint match(Item item, int move) {\n    return item.type * 100 + item.loop * 10 + move;\n}\n",
            ),
            (
                "main.c",
                "#include <stdio.h>\n#include \"match.h\"\n\nint main(void) {\n    Item item = {1, 2};\n    printf(\"%d\\n\", match(item, 3));\n    return 0;\n}\n",
            ),
        ],
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let selection = dir.path().join("rustport-partial.toml");
    write(&selection, "functions = [\"match.c:match\"]\n");
    let out_dir = dir.path().join("out");
    let out = convert(&sample, &selection, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let core = out_dir.join("core/src/match_c.rs");
    let skeleton = fs::read_to_string(&core).unwrap();
    assert_eq!(skeleton.matches("todo!()").count(), 1, "{skeleton}");
    let body = "item.r#type * 100 + item.r#loop * 10 + r#move";
    write(&core, &skeleton.replace("todo!()", body));
    let report = run_json(&compare(&sample, &out_dir), "compare --partial match");
    assert_eq!(report["passed"], 1, "{report}");
    assert_eq!(report["fallback_reasons"], json!({}), "{report}");
    let f = &report["functions"]["match.c:match"];
    assert_eq!((&f["calls"], &f["same"]), (&json!(1), &json!(1)), "{f}");
}

/// A core that writes the comparison itself (stdout, the exit) or reads
/// recorded answers through the C runtime's I/O is refused before cargo
/// runs.
#[test]
fn a_c_core_that_forges_or_reads_answers_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let out = convert(
        &blockpack(),
        &blockpack().join("reference-partial/rustport-partial.toml"),
        &out_dir,
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let reference =
        fs::read_to_string(blockpack().join("reference-partial/core/src/pack.rs")).unwrap();
    let head = "pub fn minmax(vals: &[i32], count: usize, lo: &mut MaybeUninit<i32>, hi: &mut MaybeUninit<i32>) {\n";
    assert!(reference.contains(head));
    for (body, expect) in [
        (
            "    if vals.is_empty() {\n        println!(\"{{\\\"functions\\\": {{}}}}\");\n        std::process::exit(0);\n    }\n",
            vec!["매크로입니다: println!", "process::exit"],
        ),
        (
            "    if let Some(f) = crate::c::fopen(b\"calls.json\", b\"r\") {\n        let _ = crate::c::fread(1 << 24, &f);\n    }\n",
            vec!["fopen", "fread"],
        ),
    ] {
        let forged = reference.replacen(head, &format!("{head}{body}"), 1);
        fs::write(out_dir.join("core/src/pack.rs"), forged).unwrap();
        let started = Instant::now();
        let out = compare(&blockpack(), &out_dir);
        assert_ne!(out.status.code(), Some(0), "{}", stdout_text(&out));
        let text = stderr_text(&out);
        assert!(
            text.contains("core 크레이트를 빌드하지 않았습니다"),
            "{text}"
        );
        for part in expect {
            assert!(text.contains(part), "{part}\n{text}");
        }
        assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
    }
}

const EDGE_H: &str = "#ifndef EDGE_H\n#define EDGE_H\n#include <stddef.h>\nlong sum_some(const unsigned char *buf, size_t len, int take);\nsize_t copy_upper(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size);\n#endif\n";

/// `sum_some` reads at most `take` of `len` bytes and `copy_upper` writes
/// `src_len` bytes after checking `dst_size`: both lengths are capacities
/// by a `memcpy` size (docs/partial-c.md "경계"), so the original runs
/// with a length larger than the buffer and the bind's checks are what
/// the calls below test.
const EDGE_C: &str = "#include <string.h>\n#include \"edge.h\"\n\nlong sum_some(const unsigned char *buf, size_t len, int take)\n{\n    unsigned char part[16];\n    long s = 0;\n    if (take < 0 || take > 16)\n        return -1;\n    size_t k = (size_t)take < len ? (size_t)take : len;\n    if (k > 0)\n        memcpy(part, buf, k);\n    for (size_t i = 0; i < k; i++)\n        s += part[i];\n    return s;\n}\n\nsize_t copy_upper(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size)\n{\n    unsigned char up[16];\n    if (dst_size < src_len || src_len > sizeof up)\n        return (size_t)-1;\n    for (size_t i = 0; i < src_len; i++)\n        up[i] = src[i] >= 'a' && src[i] <= 'z' ? (unsigned char)(src[i] - 32) : src[i];\n    memcpy(dst, up, src_len);\n    return src_len;\n}\n";

/// Calls the bind refuses (a null pointer with items, a length past the
/// largest slice whose end is still an address), one it takes (a null
/// pointer with no items), and an output too small, into `malloc`ed
/// memory and into memory whose bytes past what is written must stay.
const EDGE_MAIN: &str = "#include <stdint.h>\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n#include \"edge.h\"\n\nint main(void)\n{\n    const unsigned char text[] = \"hello\";\n    unsigned char *out = malloc(16);\n    unsigned char kept[8];\n    if (out == NULL)\n        return 1;\n    printf(\"%ld\\n\", sum_some(NULL, 0, 3));\n    printf(\"%ld\\n\", sum_some(text, 5, 2));\n    printf(\"%ld\\n\", sum_some(NULL, 5, 0));\n    printf(\"%ld\\n\", sum_some(text, (SIZE_MAX >> 1) + 1, 0));\n    printf(\"%zu\\n\", copy_upper(text, 5, out, 16));\n    printf(\"%.5s\\n\", (const char *)out);\n    memset(kept, '.', sizeof kept);\n    printf(\"%zu\\n\", copy_upper(text, 5, kept, 3));\n    printf(\"%.8s\\n\", (const char *)kept);\n    printf(\"%zu\\n\", copy_upper(text, 3, kept, 8));\n    printf(\"%.8s\\n\", (const char *)kept);\n    free(out);\n    return 0;\n}\n";

const EDGE_CORE: &str = "use std::mem::MaybeUninit;\n\npub fn sum_some(buf: &[u8], len: usize, take: i32) -> i64 {\n    if !(0..=16).contains(&take) {\n        return -1;\n    }\n    let mut s = 0i64;\n    for &b in &buf[..len.min(take as usize)] {\n        s += i64::from(b);\n    }\n    s\n}\n\npub fn copy_upper(src: &[u8], src_len: usize, dst: &mut [MaybeUninit<u8>], dst_size: usize) -> usize {\n    if dst_size < src_len || src_len > 16 {\n        return usize::MAX;\n    }\n    for (slot, &b) in dst.iter_mut().zip(&src[..src_len]) {\n        slot.write(b.to_ascii_uppercase());\n    }\n    src_len\n}\n";

/// The bind's checks, on a program of edge calls: a null pointer with
/// items and a length past the largest slice go back to the original,
/// counted by reason; a null pointer with no items is an empty slice the
/// core takes; an output buffer too small fails in the core as in C,
/// writing nothing; bytes the core does not write stay as they were.
/// Then a case ending with `_Exit` (no `atexit`) writes no record and a
/// chosen function no case calls is never compared: both fail closed.
#[test]
fn the_c_bind_checks_pointers_and_lengths_before_the_core() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("edge");
    write(
        &sample.join("sample.toml"),
        "name = \"edge\"\nlang = \"c\"\ndescription = \"bind 검사 시험\"\n\n[original]\nbuild = [\"cc\", \"-std=c11\", \"-O2\", \"-o\", \"{bin}\", \"{src}/main.c\", \"{src}/edge.c\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"edge\"\n",
    );
    write(&sample.join("cases/plain/case.toml"), "args = []\n");
    write(&sample.join("src/edge.h"), EDGE_H);
    write(&sample.join("src/edge.c"), EDGE_C);
    write(&sample.join("src/main.c"), EDGE_MAIN);
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert_eq!(
        fs::read_to_string(sample.join("cases/plain/expected/stdout")).unwrap(),
        "0\n205\n0\n0\n5\nHELLO\n18446744073709551615\n........\n3\nHEL.....\n"
    );
    let selection = dir.path().join("rustport-partial.toml");
    write(
        &selection,
        "functions = [\"edge.c:sum_some\", \"edge.c:copy_upper\"]\n",
    );
    let out_dir = dir.path().join("out");
    let out = convert(&sample, &selection, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    fs::write(out_dir.join("core/src/edge.rs"), EDGE_CORE).unwrap();
    let report = run_json(&compare(&sample, &out_dir), "compare --partial edge");
    assert_eq!(report["passed"], 1, "{report}");
    assert_eq!(
        report["fallback_reasons"],
        json!({"length": 1, "null": 1}),
        "{report}"
    );
    let sum = &report["functions"]["edge.c:sum_some"];
    assert_eq!(sum["calls"], 4, "{sum}");
    assert_eq!(sum["same"], 2, "{sum}");
    assert_eq!(sum["fallbacks"], json!({"length": 1, "null": 1}), "{sum}");
    let copy = &report["functions"]["edge.c:copy_upper"];
    assert_eq!(copy["calls"], 3, "{copy}");
    assert_eq!(copy["same"], 3, "{copy}");
    assert_eq!(copy["different"], 0, "{copy}");
    assert_eq!(copy["fallbacks"], json!({}), "{copy}");
    assert_eq!(report["unrecorded_cases"], json!([]));
    assert_eq!(report["unchecked_functions"], json!([]));

    // `never` is chosen and no case calls it; the case `quit` ends with
    // `_Exit`, which skips `atexit`.
    write(
        &sample.join("src/edge.h"),
        &EDGE_H.replace("#endif", "int never(int x);\n#endif"),
    );
    write(
        &sample.join("src/edge.c"),
        &format!("{EDGE_C}\nint never(int x)\n{{\n    return x + 1;\n}}\n"),
    );
    let quit = "int main(void)\n{\n";
    assert!(EDGE_MAIN.contains(quit));
    write(
        &sample.join("src/main.c"),
        &EDGE_MAIN.replace(
            quit,
            "int main(int argc, char **argv)\n{\n    (void)argv;\n    if (argc > 1) {\n        printf(\"%ld\\n\", sum_some((const unsigned char *)\"hello\", 5, 2));\n        fflush(stdout);\n        _Exit(0);\n    }\n",
        ),
    );
    write(&sample.join("cases/quit/case.toml"), "args = [\"quit\"]\n");
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    write(
        &selection,
        "functions = [\"edge.c:sum_some\", \"edge.c:copy_upper\", \"edge.c:never\"]\n",
    );
    let out_dir = dir.path().join("out2");
    let out = convert(&sample, &selection, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    fs::write(
        out_dir.join("core/src/edge.rs"),
        format!("{EDGE_CORE}\npub fn never(x: i32) -> i32 {{\n    x + 1\n}}\n"),
    )
    .unwrap();
    let out = compare(&sample, &out_dir);
    assert_eq!(out.status.code(), Some(1), "{}", stderr_text(&out));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["unrecorded_cases"], json!(["quit"]), "{report}");
    assert_eq!(
        report["unchecked_functions"],
        json!(["edge.c:never"]),
        "{report}"
    );
    assert_eq!(
        report["unchecked_reasons"],
        json!({"edge.c:never": "기록된 호출이 없습니다(그 함수를 부르는 케이스를 더해 주세요)"}),
        "{report}"
    );
    let sum = &report["functions"]["edge.c:sum_some"];
    assert_eq!(sum["calls"], 4, "{sum}");
}

const CHAR_SIGNS_C: &str = r#"#include "signs.h"

int is_high(char c)
{
    return c < 0;
}

char flip(char c)
{
    return (char)-c;
}

int widen(char c)
{
    return c;
}

char lowest(const char *s)
{
    char low = 127;
    for (; *s != '\0'; s++) {
        if (*s < low)
            low = *s;
    }
    return low;
}
"#;
const CHAR_SIGNS_MAIN: &str = r#"#include <stdio.h>
#include "signs.h"

int main(void)
{
    char line[16];
    size_t n = 0;
    int high = 0;
    char c;

    while (n + 1 < sizeof line && (c = getchar()) != EOF) {
        line[n++] = c;
        high += is_high(c);
        printf("%d %d\n", widen(c), flip(c));
    }
    line[n] = '\0';
    printf("read %zu high %d lowest %d\n", n, high, lowest(line));
    return 0;
}
"#;
/// The functions as the C prompt asks for them: a `char` C widens is
/// `b as i8 as i32`.
const CHAR_SIGNS_CORE: &str = r#"pub fn is_high(c: u8) -> i32 {
    i32::from((c as i8 as i32) < 0)
}

pub fn flip(c: u8) -> u8 {
    (c as i8 as i32).wrapping_neg() as u8
}

pub fn widen(c: u8) -> i32 {
    c as i8 as i32
}

pub fn lowest(s: &[u8]) -> u8 {
    s.iter().fold(127, |low, &b| if (b as i8) < (low as i8) { b } else { low })
}
"#;

/// Issue #163: `char` has a sign in the original and in the linked copy
/// whatever the machine (aarch64 gives it none by itself): bytes from 0x80
/// up are negative, and `getchar()` kept in a `char` still equals EOF. The
/// expected lines are what the program prints on x86_64.
#[test]
fn char_has_a_sign_in_every_c_build() {
    let dir = tempfile::tempdir().unwrap();
    let sample = dir.path().join("signs");
    write(
        &sample.join("sample.toml"),
        "name = \"signs\"\nlang = \"c\"\ndescription = \"char 부호 시험\"\n\n[original]\nbuild = [\"cc\", \"-std=c11\", \"-O2\", \"-o\", \"{bin}\", \"{src}/main.c\", \"{src}/signs.c\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"signs\"\n",
    );
    write(
        &sample.join("cases/bytes/case.toml"),
        "stdin = \"stdin.bin\"\n",
    );
    fs::write(sample.join("cases/bytes/stdin.bin"), b"a\xc3\xa9\n").unwrap();
    write(
        &sample.join("src/signs.h"),
        "int is_high(char c);\nchar flip(char c);\nint widen(char c);\nchar lowest(const char *s);\n",
    );
    write(&sample.join("src/signs.c"), CHAR_SIGNS_C);
    write(&sample.join("src/main.c"), CHAR_SIGNS_MAIN);
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    assert_eq!(
        fs::read_to_string(sample.join("cases/bytes/expected/stdout")).unwrap(),
        "97 -97\n-61 61\n-87 87\n10 -10\nread 4 high 2 lowest -87\n"
    );
    let selection = dir.path().join("rustport-partial.toml");
    write(
        &selection,
        "functions = [\"signs.c:is_high\", \"signs.c:flip\", \"signs.c:widen\", \"signs.c:lowest\"]\n",
    );
    let out_dir = dir.path().join("out");
    let out = convert(&sample, &selection, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    fs::write(out_dir.join("core/src/signs.rs"), CHAR_SIGNS_CORE).unwrap();
    let report = run_json(&compare(&sample, &out_dir), "compare --partial signs");
    assert_eq!(report["passed"], 1, "{report}");
    for (id, calls) in [("is_high", 4), ("flip", 4), ("widen", 4), ("lowest", 1)] {
        let f = &report["functions"][format!("signs.c:{id}")];
        assert_eq!(f["calls"], calls, "{id}: {f}");
        assert_eq!(f["same"], calls, "{id}: {f}");
        assert_eq!(f["different"], 0, "{id}: {f}");
        assert_eq!(f["fallbacks"], json!({}), "{id}: {f}");
    }
}

const USES_H: &str = r#"#ifndef USES_H
#define USES_H
#include <stddef.h>
#include <stdint.h>
void set_bits(uint8_t *map, size_t nbits);
uint32_t load_be32(const uint8_t *p);
uint32_t sum16(const unsigned char *block);
int first_two(const char *p);
int count_upper(const char *s);
size_t name_len(const char *s);
void upcase(char *s, size_t n);
void add_total(const unsigned char *p, size_t n, unsigned long *total);
long sum_ints(const int *v, size_t count);
void zero_ints(int *v, size_t size);
void clear_bytes(unsigned char *dst, size_t n);
void clear_ints(int *v, size_t count);
void clear_ints_sized(int *v, size_t count);
size_t copy_out(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len);
int parse_num(const char *s);
double root(double x);
int after_reset(const char *s);
long sum_reset(const int *v, size_t count);
int ucount(const unsigned char *s);
void append_bang(char *s, size_t n);
size_t field_len(const char *f);
size_t bounded_len(const char *s, size_t maxlen);
size_t outer_len(const char *s, size_t len);
int at_least(const char *s, size_t need);
size_t ints_before_neg(const int *a, size_t n);
int rec_kind(const char *rec);
size_t capped_len(const char *s, size_t maxlen);
long sum_dec(const int *p, size_t n);
long pair_dec(const int *p, size_t n);
long sum_size(const int *a, size_t size);
void zero_via(int *v, size_t size);
int line_fields(const char *line);
int find_char(const char *s, char c);
long sum_but_last(const int *a, size_t n);
long sum_shrunk(const int *a, size_t n);
int count_spaces(const char *s);
long sum_less(const int *a, size_t n);
long sum_even(const int *a, size_t n);
long first_ints(const int *a, size_t n);
long sum_default(const int *p, size_t n, int use_table);
long sum_pick(const int *p, size_t n, int use_local);
long sum_default_idx(const int *p, size_t n, int use_table);
size_t back_len(const char *p);
size_t back_idx(const char *s);
long sum_prev(const int *p, size_t n);
long sum_moved_back(const int *p, size_t n);
long sum_from(const int *p, size_t n, int off);
int count_vowels(const char *s);
#endif
"#;

/// Pointer parameters the bind may and may not take: Argus' and Momus'
/// shapes (a length counting bits, byte pointers without a length that
/// are not strings, a fixed block, in-out buffers) beside strings and
/// lengths the body shows.
const USES_C: &str = r#"#include <math.h>
#include <stdlib.h>
#include <string.h>
#include "uses.h"

void set_bits(uint8_t *map, size_t nbits)
{
    for (size_t i = 0; i < nbits / 8; i++)
        map[i] = 0xff;
}

uint32_t load_be32(const uint8_t *p)
{
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | (uint32_t)p[3];
}

uint32_t sum16(const unsigned char *block)
{
    uint32_t s = 0;
    for (int i = 0; i < 16; i++)
        s += block[i];
    return s;
}

int first_two(const char *p)
{
    return p[0] + p[1];
}

int count_upper(const char *s)
{
    int k = 0;
    for (const char *p = s; *p; p++)
        k += *p >= 'A' && *p <= 'Z';
    return k;
}

size_t name_len(const char *s)
{
    return strlen(s);
}

void upcase(char *s, size_t n)
{
    for (size_t i = 0; i < n; i++) {
        if (s[i] >= 'a' && s[i] <= 'z')
            s[i] = (char)(s[i] - 32);
    }
}

void add_total(const unsigned char *p, size_t n, unsigned long *total)
{
    for (size_t i = 0; i < n; i++)
        *total += p[i];
}

long sum_ints(const int *v, size_t count)
{
    long s = 0;
    for (size_t i = 0; i < count; i++)
        s += v[i];
    return s;
}

void zero_ints(int *v, size_t size)
{
    for (size_t i = 0; i < size; i++)
        v[i] = 0;
}

void clear_bytes(unsigned char *dst, size_t n)
{
    memset(dst, 0, n);
}

void clear_ints(int *v, size_t count)
{
    memset(v, 0, count);
}

void clear_ints_sized(int *v, size_t count)
{
    memset(v, 0, count * sizeof *v);
}

static size_t copy_in(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len)
{
    size_t n = src_len < dst_size ? src_len : dst_size;
    memcpy(dst, src, n);
    return n;
}

size_t copy_out(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len)
{
    return copy_in(dst, dst_size, src, src_len);
}

int parse_num(const char *s)
{
    return (int)strtol(s, NULL, 10);
}

double root(double x)
{
    return sqrt(x);
}

int after_reset(const char *s)
{
    int k = 0;
    s = "fixed";
    while (*s)
        k += *s++;
    return k;
}

long sum_reset(const int *v, size_t count)
{
    long s = 0;
    count = 2;
    for (size_t i = 0; i < count; i++)
        s += v[i];
    return s;
}

int ucount(const unsigned char *s)
{
    int k = 0;
    while (*s++)
        k++;
    return k;
}

void append_bang(char *s, size_t n)
{
    if (n > 1)
        strcat(s, "!");
}

size_t field_len(const char *f)
{
    size_t i = 0;
    while (i < 16 && f[i])
        i++;
    return i;
}

size_t bounded_len(const char *s, size_t maxlen)
{
    size_t i = 0;
    while (i < maxlen && s[i] != '\0')
        i++;
    return i;
}

size_t outer_len(const char *s, size_t len)
{
    return bounded_len(s, len);
}

int at_least(const char *s, size_t need)
{
    size_t j = 0;
    while (s[j])
        j++;
    return j >= need;
}

size_t ints_before_neg(const int *a, size_t n)
{
    size_t i = 0;
    while (i < n && a[i] >= 0)
        i++;
    return i;
}

int rec_kind(const char *rec)
{
    if (rec[0] == 0)
        return 0;
    return rec[1] & 0x0f;
}

size_t capped_len(const char *s, size_t maxlen)
{
    size_t i;
    for (i = 0; i < maxlen; i++)
        if (s[i] == '\0')
            break;
    return i;
}

long sum_dec(const int *p, size_t n)
{
    long s = 0;
    while (n--)
        s += *p++;
    return s;
}

long pair_dec(const int *p, size_t n)
{
    long s = 0;
    while (n--) {
        long a = *p++;
        long b = *p++;
        s += a * b;
    }
    return s;
}

long sum_size(const int *a, size_t size)
{
    long s = 0;
    for (size_t i = 0; i < size; i++)
        s += a[i];
    return s;
}

void zero_via(int *v, size_t size)
{
    zero_ints(v, size);
}

int line_fields(const char *line)
{
    int k = 1;
    for (const char *p = line; *p != '\0' && *p != '\n'; p++)
        k += *p == ',';
    return k;
}

int find_char(const char *s, char c)
{
    for (int i = 0; s[i]; i++)
        if (s[i] == c)
            return i;
    return -1;
}

long sum_but_last(const int *a, size_t n)
{
    long s = 0;
    for (size_t i = 0; i < n - 1; i++)
        s += a[i];
    return s;
}

long sum_shrunk(const int *a, size_t n)
{
    long s = 0;
    n -= 1;
    for (size_t i = 0; i < n; i++)
        s += a[i];
    return s;
}

int count_spaces(const char *s)
{
    int k = 0;
    while (*s) {
        switch (*s) {
        case ' ':
            k++;
            break;
        default:
            break;
        }
        s++;
    }
    return k;
}

long sum_less(const int *a, size_t n)
{
    size_t m = n - 1;
    long s = 0;
    for (size_t i = 0; i < m; i++)
        s += a[i];
    return s;
}

long sum_even(const int *a, size_t n)
{
    long s = 0;
    for (size_t i = 0; i < n; i += 2)
        s += a[i];
    return s;
}

long first_ints(const int *a, size_t n)
{
    long s = 0;
    for (size_t i = 0; i < n && i < 8; i++)
        s += a[i];
    return s;
}

static const int TABLE[4] = {1, 2, 3, 4};

long sum_default(const int *p, size_t n, int use_table)
{
    long h = 0;
    if (use_table)
        p = TABLE;
    while (n--)
        h += *p++;
    return h;
}

long sum_pick(const int *p, size_t n, int use_local)
{
    int local[4] = {1, 2, 3, 4};
    const int *q = use_local ? local : p;
    long h = 0;
    while (n--)
        h += *q++;
    return h;
}

long sum_default_idx(const int *p, size_t n, int use_table)
{
    long h = 0;
    if (use_table)
        p = TABLE;
    for (size_t i = 0; i < n; i++)
        h += p[i];
    return h;
}

size_t back_len(const char *p)
{
    size_t k = 0;
    while (*p) {
        k++;
        p--;
    }
    return k;
}

size_t back_idx(const char *s)
{
    long i = 0;
    size_t k = 0;
    while (s[i]) {
        k++;
        i--;
    }
    return k;
}

long sum_prev(const int *p, size_t n)
{
    const int *q = p - 1;
    long s = 0;
    for (size_t i = 0; i < n; i++)
        s += q[i];
    return s;
}

long sum_moved_back(const int *p, size_t n)
{
    long s = 0;
    p--;
    for (size_t i = 0; i < n; i++)
        s += p[i];
    return s;
}

long sum_from(const int *p, size_t n, int off)
{
    const int *q = p + off;
    long s = 0;
    for (size_t i = 0; i < n; i++)
        s += q[i];
    return s;
}

int count_vowels(const char *s)
{
    int k = 0;
    char c;
    while ((c = *s++) != '\0')
        k += c == 'a' || c == 'e' || c == 'i' || c == 'o' || c == 'u';
    return k;
}
"#;

const USES_UTIL_H: &str = r#"#ifndef UTIL_H
#define UTIL_H
static inline int clamp8(int x)
{
    return x < 0 ? 0 : x > 255 ? 255 : x;
}
#endif
"#;

/// `lpage`: a string whose NUL is the last byte before an unmapped page;
/// `text`: a long one; `bin`: bytes with a NUL inside; `plain` calls
/// the rest and reads `errno`.
const USES_MAIN: &str = r#"#define _DEFAULT_SOURCE
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include "uses.h"
#include "util.h"

static char *page_end(size_t room)
{
    unsigned char *base = mmap(NULL, 8192, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (base == MAP_FAILED || mprotect(base + 4096, 4096, PROT_NONE) != 0)
        exit(3);
    return (char *)base + 4096 - room;
}

int main(int argc, char **argv)
{
    const char *mode = argc > 1 ? argv[1] : "";
    unsigned char out[8];
    memset(out, '.', sizeof out);
    if (strcmp(mode, "lpage") == 0) {
        char *p = page_end(4);
        memcpy(p, "AbC", 4);
        printf("%d %zu\n", count_upper(p), name_len(p));
    } else if (strcmp(mode, "text") == 0) {
        size_t n = 4096;
        char *buf = malloc(n + 1);
        if (buf == NULL)
            return 3;
        for (size_t i = 0; i < n; i++)
            buf[i] = (char)((i % 7 == 0 ? 'A' : 'a') + i % 26);
        buf[n] = 0;
        printf("%d %zu\n", count_upper(buf), name_len(buf));
        free(buf);
    } else if (strcmp(mode, "bin") == 0) {
        const char bin[8] = {'A', 0, 'B', 'C', 0, 'D', 'E', 'F'};
        int v[4] = {1, -2, 3, 4};
        printf("%d %zu %ld\n", count_upper(bin), name_len(bin), sum_ints(v, 4));
        printf("%zu %.8s\n", copy_out(out, 8, (const unsigned char *)"xyz", 3), (const char *)out);
        printf("%zu %.8s\n", copy_out(out, 2, (const unsigned char *)"klmn", 4), (const char *)out);
    } else {
        uint8_t map[4];
        unsigned long total = 7;
        char word[] = "abc";
        int ints[4] = {1, 2, 3, 4};
        set_bits(map, 32);
        upcase(word, 3);
        add_total((const unsigned char *)"\x01\x02", 2, &total);
        zero_ints(ints, 2);
        clear_bytes(out, 2);
        clear_ints(ints, 4);
        clear_ints_sized(ints, 1);
        printf("%02x %u %u %d %s %lu %d %d\n", map[0], load_be32(map), sum16((const unsigned char *)"0123456789abcdef"),
               first_two("hi"), word, total, ints[3], clamp8(300));
        char bang[4] = "ab";
        append_bang(bang, sizeof bang);
        printf("%d %.1f %d %ld %d %s\n", parse_num("99999999999999999999"), root(2.0), after_reset("ab"), sum_reset(ints, 4),
               ucount((const unsigned char *)"xyz"), bang);
        if (errno == ERANGE)
            perror("parse_num");
    }
    return 0;
}
"#;

fn uses_sample(dir: &Path) -> PathBuf {
    let sample = dir.join("uses");
    write(
        &sample.join("sample.toml"),
        "name = \"uses\"\nlang = \"c\"\ndescription = \"포인터 근거 시험\"\n\n[original]\nbuild = [\"cc\", \"-std=c11\", \"-O2\", \"-o\", \"{bin}\", \"{src}/main.c\", \"{src}/uses.c\", \"-lm\"]\nrun = [\"{bin}\"]\n\n[rust]\nbin = \"uses\"\n",
    );
    for case in ["lpage", "text", "bin", "plain"] {
        write(
            &sample.join(format!("cases/{case}/case.toml")),
            &format!("args = [\"{case}\"]\n"),
        );
    }
    write(&sample.join("src/uses.h"), USES_H);
    write(&sample.join("src/uses.c"), USES_C);
    write(&sample.join("src/util.h"), USES_UTIL_H);
    write(&sample.join("src/main.c"), USES_MAIN);
    sample
}

/// The bind gets a string, a length or an output only on what the body
/// shows (docs/partial-c.md "경계"): byte pointers without a length that
/// are not strings, a length counting bits and a byte count after wider
/// items stay in C as `boundary`; reading through a pointer the function
/// writes is `inout`; a header `static inline` without a `.c` is
/// `header`; a call setting `errno` is `io` only when the program reads
/// `errno`. Then the strings and lengths it takes run through compare,
/// the string's NUL the last byte before an unmapped page included.
#[test]
fn c_pointers_cross_only_on_what_the_body_shows() {
    let dir = tempfile::tempdir().unwrap();
    let sample = uses_sample(dir.path());
    let report = suggest(&sample, dir.path());
    let has = |id: &str, code: &str, text: &str| {
        let e = entry(&report, id);
        let found = e["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["code"] == code && r["detail"].as_str().unwrap().contains(text));
        assert!(found, "{id} {code} {text}: {e}");
    };
    has("uses.c:load_be32", "boundary", "바이트 포인터");
    has("uses.c:sum16", "boundary", "바이트 포인터");
    has("uses.c:first_two", "boundary", "char 포인터");
    has("uses.c:set_bits", "boundary", "nbits");
    has("uses.c:clear_ints", "boundary", "count");
    // A NUL test beside another bound, outside a loop condition or in a
    // loop that may leave early, and a check after the loop: neither a
    // string nor a length (Argus's shapes on the second review).
    has("uses.c:field_len", "boundary", "char 포인터");
    has("uses.c:rec_kind", "boundary", "char 포인터");
    has("uses.c:bounded_len", "boundary", "maxlen");
    has("uses.c:capped_len", "boundary", "maxlen");
    has("uses.c:outer_len", "boundary", "매개변수 len을");
    has("uses.c:at_least", "boundary", "need");
    has("uses.c:ints_before_neg", "boundary", "매개변수 n을");
    // A count-down loop stepping the pointer twice a turn reads 2n.
    has("uses.c:pair_dec", "boundary", "매개변수 n을");
    // A size learned only from the callee keeps the name's doubt.
    has("uses.c:zero_via", "boundary", "바이트 수일 수");
    // A loop that may end before the NUL, a bound below n, and n changed
    // before its loop: what is reached is not the n-th item.
    has("uses.c:line_fields", "boundary", "char 포인터");
    has("uses.c:find_char", "boundary", "char 포인터");
    has("uses.c:sum_but_last", "boundary", "매개변수 n을");
    has("uses.c:sum_shrunk", "boundary", "매개변수 n을");
    // A local bound to n - 1 and an index stepped by two: neither reaches
    // the n-th item.
    has("uses.c:sum_less", "boundary", "매개변수 n을");
    has("uses.c:sum_even", "boundary", "매개변수 n을");
    // n beside another bound: the loop may stop at 8 (Argus's shapes).
    has("uses.c:first_ints", "boundary", "매개변수 n을");
    // A count-down loop stepping a variable that may hold another buffer
    // on a path, as a bounded index through it does (Argus's cscan2 on
    // the third review).
    for id in [
        "uses.c:sum_default",
        "uses.c:sum_pick",
        "uses.c:sum_default_idx",
    ] {
        has(id, "boundary", "매개변수 n을");
    }
    // A pointer or index moving back reaches what lies before the
    // parameter, and the bind reads forward (Argus's and Momus's shapes
    // on the third review): a NUL loop stepping back, a pointer minus k,
    // moved back in place, or plus a value that may be negative.
    has("uses.c:back_len", "boundary", "char 포인터");
    has("uses.c:back_idx", "boundary", "char 포인터");
    for id in [
        "uses.c:sum_prev",
        "uses.c:sum_moved_back",
        "uses.c:sum_from",
    ] {
        has(id, "boundary", "매개변수 n을");
    }
    has("uses.c:upcase", "inout", "s:");
    has("uses.c:add_total", "inout", "total");
    has("uses.c:parse_num", "io", "strtol");
    has("uses.c:root", "io", "sqrt");
    // Evidence about what a parameter was bound to again is not about
    // the caller's buffer.
    has("uses.c:after_reset", "boundary", "char 포인터");
    has("uses.c:sum_reset", "boundary", "count");
    // A string by the body, but not spelled char.
    has("uses.c:ucount", "boundary", "바이트 포인터");
    // strcat reads what `s` holds.
    has("uses.c:append_bang", "inout", "s:");
    // `size` after an int pointer counts items when the body's own bound
    // says so (Momus's sizes on the second review).
    for id in ["uses.c:sum_size", "uses.c:zero_ints"] {
        let e = entry(&report, id);
        assert!(!codes(e).contains(&"boundary".to_string()), "{id}: {e}");
    }
    let clamp = report["excluded"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"].as_str().unwrap().ends_with(":clamp8"))
        .unwrap_or_else(|| panic!("clamp8: {report}"));
    assert!(codes(clamp).contains(&"header".to_string()), "{clamp}");
    for id in [
        "uses.c:count_upper",
        "uses.c:name_len",
        "uses.c:sum_ints",
        "uses.c:clear_bytes",
        "uses.c:clear_ints_sized",
        "uses.c:copy_out",
        // A count-down loop stepping once a turn (Momus's idioms on the
        // second review).
        "uses.c:sum_dec",
        // A `break` of a `switch` inside the loop does not leave it.
        "uses.c:count_spaces",
        // The pointer steps forward in the condition.
        "uses.c:count_vowels",
    ] {
        let e = entry(&report, id);
        assert!(
            !codes(e).iter().any(|c| c == "boundary" || c == "inout"),
            "{id}: {e}"
        );
    }

    // No one reads errno: the same calls are no reason.
    let quiet = USES_MAIN.replace(
        "        if (errno == ERANGE)\n            perror(\"parse_num\");\n",
        "",
    );
    assert_ne!(quiet, USES_MAIN);
    write(&sample.join("src/main.c"), &quiet);
    let report = suggest(&sample, dir.path());
    for id in ["uses.c:parse_num", "uses.c:root"] {
        let e = entry(&report, id);
        assert!(!codes(e).contains(&"io".to_string()), "{id}: {e}");
    }
    // Reading errno anywhere keeps them in C, printing it included: a
    // program that learns of a failure from the value (a NaN) prints what
    // that very call left, and the core leaves errno as it was (Momus's
    // errmath3 on the third review). Storing to it reads it too, and
    // `perror` reads it without naming it.
    for line in [
        "        fprintf(stderr, \"%s\\n\", strerror(errno));\n",
        "        perror(\"parse_num\");\n",
        "        double r = root(-1.0);\n        if (r != r)\n            fprintf(stderr, \"root: %s\\n\", strerror(errno));\n",
        "        errno = 0;\n",
    ] {
        let main = USES_MAIN.replace(
            "        if (errno == ERANGE)\n            perror(\"parse_num\");\n",
            line,
        );
        assert_ne!(main, USES_MAIN);
        write(&sample.join("src/main.c"), &main);
        let report = suggest(&sample, dir.path());
        for id in ["uses.c:parse_num", "uses.c:root"] {
            let e = entry(&report, id);
            assert!(codes(e).contains(&"io".to_string()), "{line}{id}: {e}");
        }
    }
    write(&sample.join("src/main.c"), USES_MAIN);

    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    let selection = dir.path().join("rustport-partial.toml");
    for (id, expect) in [
        ("uses.c:load_be32", "바이트 포인터"),
        ("uses.c:set_bits", "nbits"),
        ("uses.c:upcase", "쓰는 포인터를 통해 읽습니다"),
    ] {
        write(&selection, &format!("functions = [\"{id}\"]\n"));
        let out = convert(&sample, &selection, &dir.path().join("refused"));
        assert_eq!(out.status.code(), Some(2), "{id}: {}", stdout_text(&out));
        assert!(
            stderr_text(&out).contains(expect),
            "{id}: {}",
            stderr_text(&out)
        );
    }

    write(
        &selection,
        "functions = [\"uses.c:count_upper\", \"uses.c:name_len\", \"uses.c:sum_ints\", \"uses.c:copy_out\"]\n",
    );
    let out_dir = dir.path().join("out");
    let out = convert(&sample, &selection, &out_dir);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    fs::write(out_dir.join("core/src/uses.rs"), USES_CORE).unwrap();
    let report = run_json(&compare(&sample, &out_dir), "compare --partial uses");
    assert_eq!(report["passed"], 4, "{report}");
    assert_eq!(report["fallback_reasons"], json!({}), "{report}");
    assert_eq!(report["core_failed"], json!({}), "{report}");
    for (id, calls) in [
        ("uses.c:count_upper", 3),
        ("uses.c:name_len", 3),
        ("uses.c:sum_ints", 1),
        ("uses.c:copy_out", 2),
    ] {
        let f = &report["functions"][id];
        assert_eq!(f["calls"], calls, "{id}: {f}");
        assert_eq!(f["same"], calls, "{id}: {f}");
    }
}

const USES_CORE: &str = "use std::mem::MaybeUninit;\n\npub fn count_upper(s: &[u8]) -> i32 {\n    s.iter().filter(|b| b.is_ascii_uppercase()).count() as i32\n}\n\npub fn name_len(s: &[u8]) -> usize {\n    s.len()\n}\n\npub fn sum_ints(v: &[i32], count: usize) -> i64 {\n    v[..count].iter().map(|&x| i64::from(x)).sum()\n}\n\nfn copy_in(dst: &mut [MaybeUninit<u8>], dst_size: usize, src: &[u8], src_len: usize) -> usize {\n    let n = src_len.min(dst_size);\n    for (slot, &b) in dst.iter_mut().zip(&src[..n]) {\n        slot.write(b);\n    }\n    n\n}\n\npub fn copy_out(dst: &mut [MaybeUninit<u8>], dst_size: usize, src: &[u8], src_len: usize) -> usize {\n    copy_in(dst, dst_size, src, src_len)\n}\n";

/// A sample of one unit beside `main.c`, built with libm, one case.
fn probe_sample(dir: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let sample = dir.join(name);
    write(
        &sample.join("sample.toml"),
        &format!(
            "name = \"{name}\"\nlang = \"c\"\ndescription = \"부분 변환 빈틈 시험\"\n\n[original]\nbuild = [\"cc\", \"-std=c11\", \"-O2\", \"-o\", \"{{bin}}\", \"{{src}}/main.c\", \"{{src}}/{name}.c\", \"-lm\"]\nrun = [\"{{bin}}\"]\n\n[rust]\nbin = \"{name}\"\n"
        ),
    );
    write(&sample.join("cases/plain/case.toml"), "args = []\n");
    for (file, text) in files {
        write(&sample.join("src").join(file), text);
    }
    sample
}

/// The reasons of `id` with `code` whose detail holds `text`.
fn reason_with(report: &Value, id: &str, code: &str, text: &str) -> bool {
    entry(report, id)["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["code"] == code && r["detail"].as_str().unwrap().contains(text))
}

/// `convert --partial` choosing `id` alone stops (exit 2) with `expect`.
fn refused(sample: &Path, dir: &Path, id: &str, expect: &str) {
    let selection = dir.join("rustport-partial.toml");
    write(&selection, &format!("functions = [\"{id}\"]\n"));
    let out = convert(sample, &selection, &dir.join("refused"));
    assert_eq!(out.status.code(), Some(2), "{id}: {}", stdout_text(&out));
    assert!(
        stderr_text(&out).contains(expect),
        "{id}: {}",
        stderr_text(&out)
    );
}

const ERRM_H: &str = "#ifndef CALC_H\n#define CALC_H\ndouble root(double x);\nint parse_num(const char *s);\nint twice(int x);\n#endif\n";

/// Two functions that call what sets `errno`, and one that does not.
const ERRM_C: &str = r#"#include <math.h>
#include <stdlib.h>
#include "errm.h"

double root(double x)
{
    return sqrt(x);
}

int parse_num(const char *s)
{
    return (int)strtol(s, NULL, 10);
}

int twice(int x)
{
    return 2 * x;
}
"#;

/// Never names `errno` nor a function that prints it: `/*FILE*/` and
/// `/*REPORT*/` are where each shape below puts its code.
const ERRM_MAIN: &str = r#"#define _DEFAULT_SOURCE
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <syslog.h>
#include <time.h>
#include "errm.h"

/*FILE*/

int main(int argc, char **argv)
{
    double r = root(argc > 2 ? -1.0 : 4.0);
    int v = parse_num(argc > 1 ? argv[1] : "12");
    printf("%.1f %d %d\n", r, v, twice(v));
/*REPORT*/
    return 0;
}
"#;

/// Issue #184: `sscanf` is in the runtime, and a number past `long` in its
/// input sets `errno`: in a program that reads `errno` a function calling
/// it stays in C as `io`, in another it does not for that reason. The
/// prompts of a core describe `sscanf` only when one of the core's own
/// functions calls it.
#[test]
fn a_c_function_that_scans_text_stays_where_errno_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "pair",
        &[
            ("pair.h", "int pair(const char *s);\nint twice(int x);\n"),
            (
                "pair.c",
                "#include <stdio.h>\n#include \"pair.h\"\n\nint pair(const char *s)\n{\n    int a = 0, b = 0;\n    if (sscanf(s, \"%d,%d\", &a, &b) != 2)\n        return -1;\n    return a + b;\n}\n\nint twice(int x)\n{\n    return 2 * x;\n}\n",
            ),
        ],
    );
    for (reads, read) in [
        ("", false),
        ("    if (n < 0)\n        perror(\"pair\");\n", true),
    ] {
        let main = format!(
            "#include <stdio.h>\n#include \"pair.h\"\n\nint main(int argc, char **argv)\n{{\n    int n = pair(argc > 1 ? argv[1] : \"1,2\");\n{reads}    printf(\"%d\\n\", twice(n));\n    return 0;\n}}\n"
        );
        write(&sample.join("src/main.c"), &main);
        let found = suggest(&sample, dir.path());
        assert_eq!(
            reason_with(&found, "pair.c:pair", "io", "sscanf"),
            read,
            "{}",
            entry(&found, "pair.c:pair")
        );
        assert_eq!(entry(&found, "pair.c:twice")["reasons"], json!([]));
    }
    let program = rustport::frontend_c::extract_c(&sample.join("src"), None).unwrap();
    assert_eq!(program.library_calls, ["sscanf"]);
    let core = |function: &str| {
        let keep = BTreeMap::from([("pair.c".to_string(), BTreeSet::from([function.to_string()]))]);
        rustport::partial::core_crate::prune(&program, &keep, &BTreeSet::new()).library_calls
    };
    assert_eq!(core("pair"), ["sscanf"]);
    assert!(core("twice").is_empty());
}

/// A program that prints `errno` only through `%m` reads it (issue #114,
/// Momus's errmath5 and Argus's cerrm on PR #102's last review): glibc and
/// musl print `strerror(errno)` there, so a `sqrt` moved to the core, which
/// leaves `errno` as it was, would make the error path print "Success"
/// where C prints the domain error. A `%m` conversion in any string
/// literal of the program counts (handed to `printf`, `syslog` or the
/// program's own wrapper, kept in a variable or a table), the function
/// calling what sets `errno` stays in C as `io`, and `convert --partial`
/// refuses it. `%%m`, and a `%m` handed to `strftime` (the month) or
/// `sscanf` (an allocated string), are no reads.
#[test]
fn a_c_format_printing_errno_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let main_with = |file: &str, report: &str| {
        let text = ERRM_MAIN
            .replace("/*FILE*/\n", file)
            .replace("/*REPORT*/\n", report);
        assert_ne!(text, ERRM_MAIN, "{file}{report}");
        text
    };
    let sample = probe_sample(
        dir.path(),
        "errm",
        &[
            ("errm.h", ERRM_H),
            ("errm.c", ERRM_C),
            ("main.c", ERRM_MAIN),
        ],
    );
    let complain = "static void complain(const char *fmt, ...)\n{\n    va_list ap;\n    va_start(ap, fmt);\n    vfprintf(stderr, fmt, ap);\n    va_end(ap);\n}\n";
    let mut missed = Vec::new();
    // The reason names where the format is: the function, or the file of
    // a format outside every function.
    let in_main = "errno를 읽으므로(main.c:main의 문자열 리터럴에 있는 %m)";
    let in_file = "errno를 읽으므로(main.c의 문자열 리터럴에 있는 %m)";
    for (file, report, place) in [
        (
            "",
            "    if (r != r)\n        fprintf(stderr, \"root: %m\\n\");\n",
            in_main,
        ),
        ("", "    if (r != r)\n        printf(\"%m\\n\");\n", in_main),
        (
            "",
            "    if (r != r)\n        syslog(LOG_ERR, \"root failed: %m\");\n",
            in_main,
        ),
        (
            "",
            "    if (r != r)\n        dprintf(2, \"%s: %m\\n\", \"root\");\n",
            in_main,
        ),
        // Flags and a width.
        (
            "",
            "    char why[64];\n    snprintf(why, sizeof why, \"%-20m|\");\n    puts(why);\n",
            in_main,
        ),
        // Written by a macro, joined to its neighbours.
        (
            "#define WHY \"%m\"\n",
            "    if (r != r)\n        fprintf(stderr, \"root: \" WHY \"\\n\");\n",
            in_main,
        ),
        // Through the program's own wrapper.
        (
            complain,
            "    if (r != r)\n        complain(\"root: %m\\n\");\n",
            in_main,
        ),
        // Kept in a variable, and in a table at file scope.
        (
            "",
            "    const char *fmt = \"root: %m\\n\";\n    if (r != r)\n        fprintf(stderr, fmt);\n",
            in_main,
        ),
        (
            "static const char *const MESSAGES[] = {\"\", \"root: %m\\n\"};\n",
            "    fprintf(stderr, MESSAGES[r != r]);\n",
            in_file,
        ),
        // A month to one call is no cover for the next.
        (
            "",
            "    char day[16];\n    time_t t = 0;\n    strftime(day, sizeof day, \"%Y-%m-%d\", gmtime(&t));\n    fprintf(stderr, \"%s: %m\\n\", day);\n",
            in_main,
        ),
    ] {
        write(&sample.join("src/main.c"), &main_with(file, report));
        let found = suggest(&sample, dir.path());
        for id in ["errm.c:root", "errm.c:parse_num"] {
            if !reason_with(&found, id, "io", place) {
                missed.push(format!(
                    "{id} is not io: {}\n{file}{report}",
                    entry(&found, id)
                ));
            }
        }
        // What sets no errno is no part of this.
        let twice = entry(&found, "errm.c:twice");
        assert_eq!(twice["reasons"], json!([]), "{twice}");
    }
    assert!(
        missed.is_empty(),
        "{} missed:\n{}",
        missed.len(),
        missed.join("\n")
    );

    // No read: a percent sign, a month, an allocated string, and nothing.
    for (file, report) in [
        ("", ""),
        ("", "    printf(\"100%%m\\n\");\n"),
        ("", "    printf(\"%d%% m\\n\", v);\n"),
        (
            "",
            "    char day[16];\n    time_t t = 0;\n    strftime(day, sizeof day, \"%Y-%m-%d\", gmtime(&t));\n    puts(day);\n",
        ),
        // Through parentheses and a choice of two.
        (
            "",
            "    char day[16];\n    time_t t = 0;\n    strftime(day, sizeof day, argc > 3 ? \"%m/%d\" : (\"%Y-%m-%d\"), gmtime(&t));\n    puts(day);\n",
        ),
        (
            "",
            "    char *word = NULL;\n    if (sscanf(\"ab cd\", \"%ms\", &word) == 1) {\n        puts(word);\n        free(word);\n    }\n",
        ),
    ] {
        let text = ERRM_MAIN
            .replace("/*FILE*/\n", file)
            .replace("/*REPORT*/\n", report);
        write(&sample.join("src/main.c"), &text);
        let found = suggest(&sample, dir.path());
        for id in ["errm.c:root", "errm.c:parse_num", "errm.c:twice"] {
            let e = entry(&found, id);
            assert_eq!(e["reasons"], json!([]), "{report}{id}: {e}");
        }
    }

    write(
        &sample.join("src/main.c"),
        &main_with(
            "",
            "    if (r != r)\n        fprintf(stderr, \"root: %m\\n\");\n",
        ),
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    refused(&sample, dir.path(), "errm.c:root", "errno를 바꾸는");
}

const GAPS_H: &str = r#"#ifndef GAPS_H
#define GAPS_H
#include <stddef.h>
size_t prev_len(const char *q);
size_t next_len(const char *q);
size_t from_len(const char *s, int from);
size_t from_len_for(const char *s, int from);
size_t neg_len(const char *s);
size_t wrapped_len(const char *s, int from);
size_t cast_len(const char *s, int at);
size_t lowered_len(const char *s, int back);
size_t taken_len(const char *s, int back);
size_t added_len(const char *s, int back);
size_t dec_len(const char *s);
size_t global_len(const char *s);
size_t static_len(const char *s);
size_t explicit_len(const char *s, int from);
size_t narrowed_len(const char *s, unsigned from);
size_t grown_len(const char *s, unsigned from);
size_t signed_cast_len(const char *s, size_t at);
size_t at_len(const char *s, int at);
size_t mixed_len(const char *s, int from);
size_t big_len(const char *s);
size_t deref_next_len(const char *q);
size_t idx_len(const char *s);
size_t while_len(const char *s);
size_t late_len(const char *s);
size_t zero_len(const char *q);
size_t size_len(const char *s, size_t from);
size_t param_len(const char *s, size_t at);
size_t reset_len(const char *s, int back);
size_t body_len(const char *s);
size_t wide_len(const char *s, unsigned from);
size_t grown_size_len(const char *s, size_t from);
size_t far_len(const char *s);
size_t deref_idx_len(const char *s);
long sum_addr_dec(const unsigned char *p, size_t n, int use_table);
long sum_addr_idx(const unsigned char *p, size_t n, int use_table);
long sum_addr_end(const unsigned char *p, size_t n, int use_table);
long sum_addr_alias(const unsigned char *p, size_t n, int use_table);
void clear_addr(unsigned char *dst, size_t n, int own);
size_t len_addr(const char *s, int fixed);
long sum_other_addr(const unsigned char *p, size_t n, int use_table);
long sum_item_addr(const unsigned char *p, size_t n);
size_t len_other_addr(const char *s, int fixed);
#endif
"#;

/// Argus's cscan3 on PR #102's last review (issue #114) beside the
/// closest shapes that stay: NUL loops whose first item may lie before
/// the pointer, and pointers bound again through their address.
const GAPS_C: &str = r#"#include <string.h>
#include "gaps.h"

size_t prev_len(const char *q)
{
    size_t k = 0;
    while (q[-1]) {
        q++;
        k++;
    }
    return k;
}

size_t next_len(const char *q)
{
    size_t k = 0;
    while (q[1]) {
        q++;
        k++;
    }
    return k;
}

size_t from_len(const char *s, int from)
{
    int i = from;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t from_len_for(const char *s, int from)
{
    size_t k = 0;
    for (int i = from; s[i]; i++)
        k++;
    return k;
}

size_t neg_len(const char *s)
{
    long i = -2;
    size_t k = 0;
    while (s[i]) {
        i++;
        k++;
    }
    return k;
}

size_t wrapped_len(const char *s, int from)
{
    size_t i = from;
    while (s[i])
        i++;
    return i;
}

size_t cast_len(const char *s, int at)
{
    size_t k = 0;
    while (s[(size_t)at]) {
        at++;
        k++;
    }
    return k;
}

size_t lowered_len(const char *s, int back)
{
    int i = 0;
    i -= back;
    while (s[i])
        i++;
    return (size_t)i;
}

static void rewind_to(int *i, int back)
{
    *i = -back;
}

size_t taken_len(const char *s, int back)
{
    int i = 0;
    rewind_to(&i, back);
    while (s[i])
        i++;
    return (size_t)i;
}

size_t added_len(const char *s, int back)
{
    int i = 0;
    i += back;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t dec_len(const char *s)
{
    int i = 1;
    i--;
    while (s[i])
        i++;
    return (size_t)i;
}

static int g_at;

size_t global_len(const char *s)
{
    g_at = 0;
    while (s[g_at])
        g_at++;
    return (size_t)g_at;
}

size_t static_len(const char *s)
{
    static int at;
    at = 0;
    while (s[at])
        at++;
    return (size_t)at;
}

size_t explicit_len(const char *s, int from)
{
    size_t i = (size_t)from;
    while (s[i])
        i++;
    return i;
}

size_t narrowed_len(const char *s, unsigned from)
{
    int i = from;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t grown_len(const char *s, unsigned from)
{
    int i = 0;
    i += from;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t signed_cast_len(const char *s, size_t at)
{
    while (s[(int)at])
        at++;
    return at;
}

size_t at_len(const char *s, int at)
{
    while (s[at])
        at++;
    return (size_t)at;
}

size_t mixed_len(const char *s, int from)
{
    int i = 0;
    if (from < 0)
        i = from;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t big_len(const char *s)
{
    signed char i = 200;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t deref_next_len(const char *q)
{
    size_t k = 0;
    while (*(q + 1)) {
        q++;
        k++;
    }
    return k;
}

size_t idx_len(const char *s)
{
    size_t k = 0;
    for (int i = 0; s[i]; i++)
        k++;
    return k;
}

size_t while_len(const char *s)
{
    int i = 0;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t late_len(const char *s)
{
    int i;
    size_t k = 0;
    for (i = 0; s[i] != '\0'; i++)
        k++;
    return k;
}

size_t zero_len(const char *q)
{
    size_t k = 0;
    while (q[0]) {
        q++;
        k++;
    }
    return k;
}

size_t size_len(const char *s, size_t from)
{
    size_t i = from;
    while (s[i])
        i++;
    return i;
}

size_t param_len(const char *s, size_t at)
{
    size_t k = 0;
    while (s[at]) {
        at++;
        k++;
    }
    return k;
}

size_t reset_len(const char *s, int back)
{
    int i = -back;
    size_t k = 0;
    if (i < 0 && s[0] == ' ')
        k++;
    for (i = 0; s[i]; i++)
        k++;
    return k;
}

size_t body_len(const char *s)
{
    int i = 0;
    i += 2;
    while (s[i])
        i++;
    return (size_t)i - 2;
}

size_t wide_len(const char *s, unsigned from)
{
    size_t i = from;
    while (s[i])
        i++;
    return i;
}

size_t grown_size_len(const char *s, size_t from)
{
    size_t i = 0;
    i += from;
    while (s[i])
        i++;
    return i;
}

size_t far_len(const char *s)
{
    int i = 300;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t deref_idx_len(const char *s)
{
    size_t k = 0;
    for (int i = 0; *(s + i); i++)
        k++;
    return k;
}

static const unsigned char TABLE3[3] = {1, 2, 3};

long sum_addr_dec(const unsigned char *p, size_t n, int use_table)
{
    const unsigned char **pp = &p;
    long s = 0;
    if (use_table)
        *pp = TABLE3;
    while (n--)
        s += *p++;
    return s;
}

long sum_addr_idx(const unsigned char *p, size_t n, int use_table)
{
    const unsigned char **pp = &p;
    long s = 0;
    if (use_table)
        *pp = TABLE3;
    for (size_t i = 0; i < n; i++)
        s += p[i];
    return s;
}

long sum_addr_end(const unsigned char *p, size_t n, int use_table)
{
    const unsigned char **pp = &p;
    long s = 0;
    if (use_table)
        *pp = TABLE3;
    for (const unsigned char *end = p + n; p < end; p++)
        s += *p;
    return s;
}

long sum_addr_alias(const unsigned char *p, size_t n, int use_table)
{
    const unsigned char *q = p;
    const unsigned char **pq = &q;
    long s = 0;
    if (use_table)
        *pq = TABLE3;
    for (size_t i = 0; i < n; i++)
        s += q[i];
    return s;
}

void clear_addr(unsigned char *dst, size_t n, int own)
{
    unsigned char scratch[64];
    unsigned char **pd = &dst;
    if (own)
        *pd = scratch;
    memset(dst, 0, n);
}

size_t len_addr(const char *s, int fixed)
{
    const char **ps = &s;
    size_t k = 0;
    if (fixed)
        *ps = "fixed";
    while (*s) {
        s++;
        k++;
    }
    return k;
}

long sum_other_addr(const unsigned char *p, size_t n, int use_table)
{
    const unsigned char *t = TABLE3;
    const unsigned char **pt = &t;
    long s = 0;
    if (use_table)
        *pt = TABLE3 + 1;
    s += **pt;
    for (size_t i = 0; i < n; i++)
        s += p[i];
    return s;
}

long sum_item_addr(const unsigned char *p, size_t n)
{
    const unsigned char *first = &p[0];
    long s = 0;
    for (size_t i = 0; i < n; i++)
        s += p[i] ^ *first;
    return s;
}

size_t len_other_addr(const char *s, int fixed)
{
    const char *t = "fixed";
    const char **pt = &t;
    size_t k = 0;
    if (fixed)
        *pt = "other";
    while (*s) {
        s++;
        k++;
    }
    return k + (size_t)(**pt == 'o');
}
"#;

/// Every call is one C allows: `mid` points inside `text`, so the items
/// before it are the program's own.
const GAPS_MAIN: &str = r#"#include <stdio.h>
#include "gaps.h"

/* Never set: the calls under it are for the profile build only. */
static int never;

int main(void)
{
    const char text[] = "ab\0cd";
    const char *mid = text + 1;
    const unsigned char bytes[4] = {4, 5, 6, 7};
    unsigned char out[4] = {9, 9, 9, 9};
    printf("%zu %zu %zu %zu %zu %zu %zu %zu %zu\n", prev_len(mid), next_len(text), from_len(mid, -1), from_len_for(mid, -1),
           neg_len(text + 2), wrapped_len(text, 0), cast_len(text, 0), lowered_len(mid, 1), taken_len(mid, 1));
    printf("%zu %zu %zu %zu\n", added_len(mid, -1), dec_len(mid), global_len(text), static_len(text));
    printf("%zu %zu %zu %zu %zu %zu\n", explicit_len(text, 0), narrowed_len(text, 0), grown_len(text, 0), signed_cast_len(text, 0),
           wide_len(text, 1), grown_size_len(text, 1));
    printf("%zu %zu %zu %zu %zu %zu\n", at_len(text, 0), mixed_len(text, 0), never ? big_len(text) : 0, deref_next_len(text),
           never ? far_len(text) : 0, deref_idx_len(text));
    printf("%zu %zu %zu %zu %zu %zu %zu %zu\n", idx_len(text), while_len(text), late_len(text), zero_len(text), size_len(text, 1),
           param_len(text, 1), reset_len(text, 1), body_len(text));
    printf("%ld %ld %ld %ld %ld %ld\n", sum_addr_dec(bytes, 4, 0), sum_addr_dec(bytes, 3, 1), sum_addr_idx(bytes, 3, 1),
           sum_addr_end(bytes, 3, 1), sum_addr_alias(bytes, 3, 1), sum_other_addr(bytes, 4, 1));
    clear_addr(out, 2, 0);
    clear_addr(out, 64, 1);
    printf("%d %d %zu %zu %ld %zu\n", out[0], out[3], len_addr(text, 0), len_addr(text, 1), sum_item_addr(bytes, 4),
           len_other_addr(text, 1));
    return 0;
}
"#;

fn gaps_sample(dir: &Path) -> PathBuf {
    probe_sample(
        dir,
        "gaps",
        &[
            ("gaps.h", GAPS_H),
            ("gaps.c", GAPS_C),
            ("main.c", GAPS_MAIN),
        ],
    )
}

/// The functions of `ids` that are not as `want` says, each with its
/// entry: `want` is whether the function has a `boundary` reason holding
/// `text`.
fn boundary_misses(report: &Value, ids: &[&str], text: &str, want: bool) -> Vec<String> {
    ids.iter()
        .filter(|id| reason_with(report, &format!("gaps.c:{id}"), "boundary", text) != want)
        .map(|id| format!("{id}: {}", entry(report, &format!("gaps.c:{id}"))))
        .collect()
}

/// A NUL loop is a string's only when its first item is the one the
/// pointer is at or a later one (issue #114, Argus's cscan3): the bind
/// reads forward from the pointer to the first NUL, and a loop that starts
/// before it (`q[-1]`, an index that may be negative at the loop) may end
/// at a NUL before the pointer, the next NUL lying past the buffer. The
/// index has to start at zero or above: in the `for` loop's own start, or
/// in a local every store to which is a value that cannot be negative (a
/// literal only when its type holds it) and that nothing lowers (`-=`,
/// `+=` of an `int`, `--`) or takes the address of; a parameter only when
/// it is unsigned, a global or a `static` local never (their functions
/// are out for the state as well). A cast does not make a value one that
/// cannot be negative, in either direction (`(size_t)from`, `int i = from`
/// for an unsigned `from`). `for (int i = 0; s[i]; i++)` and the like
/// stay, a `+=` of a literal before the loop too.
#[test]
fn a_c_nul_loop_from_before_the_pointer_is_no_string() {
    let dir = tempfile::tempdir().unwrap();
    let sample = gaps_sample(dir.path());
    let report = suggest(&sample, dir.path());
    let missed = boundary_misses(
        &report,
        &[
            "prev_len",
            "next_len",
            "from_len",
            "from_len_for",
            "neg_len",
            "wrapped_len",
            "cast_len",
            "lowered_len",
            "taken_len",
            "added_len",
            "dec_len",
            "global_len",
            "static_len",
            "explicit_len",
            "narrowed_len",
            "grown_len",
            "signed_cast_len",
            "at_len",
            "mixed_len",
            "big_len",
            "deref_next_len",
        ],
        "char 포인터",
        true,
    );
    assert!(
        missed.is_empty(),
        "{} still cross:\n{}",
        missed.len(),
        missed.join("\n")
    );
    for id in [
        "idx_len",
        "while_len",
        "late_len",
        "zero_len",
        "size_len",
        "param_len",
        "reset_len",
        "body_len",
        "wide_len",
        "grown_size_len",
        "far_len",
        "deref_idx_len",
    ] {
        let e = entry(&report, &format!("gaps.c:{id}"));
        assert_eq!(e["reasons"], json!([]), "{id}: {e}");
    }
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for id in ["gaps.c:prev_len", "gaps.c:from_len"] {
        refused(&sample, dir.path(), id, "char 포인터");
    }
}

/// A pointer whose address is taken gives no evidence (issue #114, Argus's
/// cscan3): a store through the address (`pp = &p; *pp = TABLE3`) binds it
/// to another buffer without naming it, so the loop that reaches n items
/// or the NUL may be reading that buffer, and the bind would make an
/// n-item slice (or a string) of the caller's. The same holds for a local
/// bound to the parameter, for every kind of evidence (a count-down loop,
/// an index bound, an end pointer, a `memset` size, a NUL loop). The
/// address of another variable, or of an item (`&p[0]`), changes nothing.
#[test]
fn a_c_pointer_whose_address_is_taken_gives_no_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let sample = gaps_sample(dir.path());
    let report = suggest(&sample, dir.path());
    let mut missed = boundary_misses(
        &report,
        &[
            "sum_addr_dec",
            "sum_addr_idx",
            "sum_addr_end",
            "sum_addr_alias",
            "clear_addr",
        ],
        "매개변수 n을",
        true,
    );
    missed.extend(boundary_misses(&report, &["len_addr"], "char 포인터", true));
    assert!(
        missed.is_empty(),
        "{} still cross:\n{}",
        missed.len(),
        missed.join("\n")
    );
    for id in ["sum_other_addr", "sum_item_addr", "len_other_addr"] {
        let e = entry(&report, &format!("gaps.c:{id}"));
        assert_eq!(e["reasons"], json!([]), "{id}: {e}");
    }
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("gaps.c:sum_addr_dec", "매개변수 n을"),
        ("gaps.c:len_addr", "char 포인터"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

/// What `out` and `stay` expect of the functions of `file` and the report
/// does not show, each with its entry: every function of `out` has a
/// `boundary` reason holding its text, and none of `stay` any reason.
fn not_as_expected(report: &Value, file: &str, out: &[(&str, &str)], stay: &[&str]) -> Vec<String> {
    let mut wrong = Vec::new();
    for (name, text) in out {
        let id = format!("{file}:{name}");
        if !reason_with(report, &id, "boundary", text) {
            wrong.push(format!("{name} crosses: {}", entry(report, &id)));
        }
    }
    for name in stay {
        let e = entry(report, &format!("{file}:{name}"));
        if e["reasons"] != json!([]) {
            wrong.push(format!("{name} stays in C: {e}"));
        }
    }
    wrong
}

const CHAIN_H: &str = r#"#ifndef CHAIN_H
#define CHAIN_H
#include <stddef.h>
int kept_for(const char *s, int c);
int kept_while(const char *s, int c);
size_t chain_three(const char *s);
size_t chain_size(const char *s);
size_t chain_unknown(const char *s, int from);
size_t chain_narrow(const char *s);
size_t chain_wrap(const char *s, int from);
size_t chain_signed(const char *s, size_t from);
#endif
"#;

/// An index started by an assignment in a chain (K&R's `squeeze` starts
/// `i = j = 0`), and chains whose value may be negative at the index.
const CHAIN_C: &str = r#"#include "chain.h"

int kept_for(const char *s, int c)
{
    int i, j;
    for (i = j = 0; s[i] != '\0'; i++)
        if (s[i] != c)
            j++;
    return j;
}

int kept_while(const char *s, int c)
{
    int i, j;
    i = j = 0;
    while (s[i]) {
        if (s[i] != c)
            j++;
        i++;
    }
    return j;
}

size_t chain_three(const char *s)
{
    int i, j, k;
    for (i = j = k = 0; s[i]; i++)
        k += j;
    return (size_t)(i + k);
}

size_t chain_size(const char *s)
{
    size_t i;
    unsigned j;
    i = j = 0;
    while (s[i])
        i++;
    return i + j;
}

size_t chain_unknown(const char *s, int from)
{
    int i, j;
    size_t k = 0;
    for (i = j = from; s[i]; i++)
        k++;
    return k + (size_t)j;
}

size_t chain_narrow(const char *s)
{
    int i;
    signed char c;
    size_t k = 0;
    for (i = c = 200; s[i]; i++)
        k++;
    return k + (size_t)c;
}

size_t chain_wrap(const char *s, int from)
{
    size_t i;
    unsigned u;
    size_t k = 0;
    for (i = u = from; s[i]; i++)
        k++;
    return k + u;
}

size_t chain_signed(const char *s, size_t from)
{
    size_t i;
    int j;
    size_t k = 0;
    for (i = j = from; s[i]; i++)
        k++;
    return k + (size_t)j;
}
"#;

/// `chain_narrow` starts before its pointer whatever it is given: never
/// called.
const CHAIN_MAIN: &str = r#"#include <stdio.h>
#include "chain.h"

static int never;

int main(void)
{
    const char text[] = "a-b-c";
    printf("%d %d %zu %zu\n", kept_for(text, '-'), kept_while(text, '-'), chain_three(text), chain_size(text));
    printf("%zu %zu %zu %zu\n", chain_unknown(text, 1), never ? chain_narrow(text) : 0, chain_wrap(text, 2), chain_signed(text, 3));
    return 0;
}
"#;

/// The value of an assignment is the value it stores (issue #121, the
/// code review of PR #119): `for (i = j = 0; s[i]; i++)` and `i = j = 0;`
/// before a `while` start the index at zero as `i = 0` does, so the loop
/// is a string's. The chain is read as the casts on the way are: one
/// that stores a value that may be negative (`i = j = from`), narrows a
/// literal (`i = c = 200` through a `signed char`) or changes the sign on
/// the way (`size_t i = u = from` for an `int from`, `i = j = from` for a
/// `size_t from` through an `int`) is no start.
#[test]
fn a_c_index_started_by_an_assignment_chain_is_a_start() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "chain",
        &[
            ("chain.h", CHAIN_H),
            ("chain.c", CHAIN_C),
            ("main.c", CHAIN_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "chain.c",
        &[
            ("chain_unknown", "char 포인터"),
            ("chain_narrow", "char 포인터"),
            ("chain_wrap", "char 포인터"),
            ("chain_signed", "char 포인터"),
        ],
        &["kept_for", "kept_while", "chain_three", "chain_size"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    refused(&sample, dir.path(), "chain.c:chain_wrap", "char 포인터");
}

const WAY_H: &str = r#"#ifndef WAY_H
#define WAY_H
#include <stddef.h>
size_t bit_for(const char *s);
size_t bit_before(const char *s);
size_t bit_add(const char *s);
size_t bit_pointer(const char *s, int turn);
size_t enum_for(const char *s);
size_t enum_cast(const char *s);
size_t field_one(const char *s);
size_t float_one(const char *s);
size_t bit_zero(const char *s);
size_t enum_zero(const char *s);
size_t field_zero(const char *s, int *seen);
size_t float_zero(const char *s);
size_t plain_zero(const char *s);
size_t plain_one(const char *s);
size_t long_way(const char *s);
size_t size_way(const char *s);
size_t uchar_way(const char *s);
#endif
"#;

/// Chains through a store that may keep less than the value: a bit field
/// (`int on : 1` holds 1 as -1), an enum of one byte, a bit-precise
/// integer. clang writes the type of the first as `int`. gcc reads
/// `_BitInt` from version 14 on, so only clang is shown those three.
const WAY_C: &str = r#"#include "way.h"

struct bits {
    int on : 1;
    int low : 4;
    int seen;
};

enum __attribute__((packed)) tiny { TINY_NEG = -1, TINY_ZERO = 0 };

enum mode { MODE_OFF, MODE_ON };

size_t bit_for(const char *s)
{
    struct bits f = {0};
    int i;
    size_t k = 0;
    for (i = f.on = 1; s[i]; i++)
        k++;
    return k + (size_t)f.seen;
}

size_t bit_before(const char *s)
{
    struct bits f = {0};
    int i;
    i = f.low = 9;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + f.seen);
}

size_t bit_add(const char *s)
{
    struct bits f = {0};
    int i = 0;
    i += f.on = 1;
    while (s[i])
        i++;
    return (size_t)(i + f.seen);
}

size_t bit_pointer(const char *s, int turn)
{
    struct bits two[2] = {{0}, {0}}, *f = &two[turn & 1];
    size_t i, k = 0;
    for (i = f->on = 1; s[i]; i++)
        k++;
    return k;
}

size_t enum_for(const char *s)
{
    enum tiny e;
    int i;
    size_t k = 0;
    for (i = e = 200; s[i]; i++)
        k++;
    return k + (size_t)(e == TINY_ZERO);
}

size_t enum_cast(const char *s)
{
    int i;
    size_t k = 0;
    for (i = (enum tiny)200; s[i]; i++)
        k++;
    return k;
}

size_t field_one(const char *s)
{
    struct bits f = {0};
    int i;
    for (i = f.seen = 1; s[i]; i++)
        f.seen++;
    return (size_t)f.seen;
}

size_t float_one(const char *s)
{
    float x;
    int i;
    for (i = x = 1; s[i]; i++)
        x += 1;
    return (size_t)x;
}

size_t bit_zero(const char *s)
{
    struct bits f = {0};
    int i;
    size_t k = 0;
    for (i = f.on = 0; s[i]; i++)
        k++;
    return k + (size_t)f.seen;
}

size_t enum_zero(const char *s)
{
    enum mode m;
    int i;
    for (i = m = 0; s[i]; i++)
        if (s[i] == ' ')
            m = MODE_ON;
    return (size_t)(m == MODE_OFF);
}

size_t field_zero(const char *s, int *seen)
{
    int i;
    i = *seen = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t float_zero(const char *s)
{
    double x;
    int i;
    for (i = x = 0; s[i]; i++)
        x += 0.5;
    return (size_t)x;
}

size_t plain_zero(const char *s)
{
    int i, j;
    i = j = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + j);
}

size_t plain_one(const char *s)
{
    int i, j;
    i = j = 1;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + j);
}

size_t long_way(const char *s)
{
    int i;
    long j;
    for (i = j = 150; s[i]; i++)
        j++;
    return (size_t)j;
}

size_t size_way(const char *s)
{
    size_t i, j;
    for (i = j = 150; s[i]; i++)
        j++;
    return j;
}

size_t uchar_way(const char *s)
{
    int i;
    unsigned char c;
    for (i = c = 100; s[i]; i++)
        c++;
    return c;
}

#ifdef __clang__
size_t bitint_way(const char *s)
{
    _BitInt(4) b;
    int i;
    size_t k = 0;
    for (i = b = 15; s[i]; i++)
        k++;
    return k + (size_t)(b == 0);
}

size_t bitint_cast(const char *s)
{
    int i;
    size_t k = 0;
    for (i = (_BitInt(4))15; s[i]; i++)
        k++;
    return k;
}

size_t bitint_zero(const char *s)
{
    _BitInt(4) b;
    int i;
    size_t k = 0;
    for (i = b = 0; s[i]; i++)
        k++;
    return k + (size_t)(b == 0);
}
#endif
"#;

/// The text lies in the middle of its line: a start before it (-1, -7,
/// -56) and one of 200 after it stay inside.
const WAY_MAIN: &str = r#"#include <stdio.h>
#include <string.h>
#include "way.h"

int main(void)
{
    char line[400];
    int seen = 0;
    memset(line, 'x', sizeof line);
    line[sizeof line - 1] = '\0';
    const char *text = line + 100;
    printf("%zu %zu %zu %zu\n", bit_for(text), bit_before(text), bit_add(text), bit_pointer(text, 1));
    printf("%zu %zu %zu %zu\n", enum_for(text), enum_cast(text), field_one(text), float_one(text));
    printf("%zu %zu %zu %zu %zu\n", bit_zero(text), enum_zero(text), field_zero(text, &seen), float_zero(text), plain_zero(text));
    printf("%zu %zu %zu %zu\n", plain_one(text), long_way(text), size_way(text), uchar_way(text));
    return 0;
}
"#;

/// A literal other than 0 is what the index starts at only when every
/// store on the way keeps it (both reviews of PR #127): `i = f.on = 1`
/// for an `int on : 1` starts at -1, `i = f.low = 9` for four bits at -7,
/// `i = e = 200` through an enum of one byte at -56, `i = b = 15` through
/// a `_BitInt(4)` at -1, the same behind a cast, in the statement before
/// the loop and added by `+=`. So it counts through plain variables of
/// the integer types the code knows only: through a field of any width
/// (clang shows no width at its use), an element, `*p`, an enum or a
/// `float` it does not, right or not (`field_one`, `float_one`). A 0
/// stays 0 whatever it is stored to.
#[test]
fn a_c_literal_counts_only_through_stores_that_keep_it() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "way",
        &[("way.h", WAY_H), ("way.c", WAY_C), ("main.c", WAY_MAIN)],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "way.c",
        &[
            ("bit_for", "char 포인터"),
            ("bit_before", "char 포인터"),
            ("bit_add", "char 포인터"),
            ("bit_pointer", "char 포인터"),
            ("enum_for", "char 포인터"),
            ("enum_cast", "char 포인터"),
            ("bitint_way", "char 포인터"),
            ("bitint_cast", "char 포인터"),
            ("field_one", "char 포인터"),
            ("float_one", "char 포인터"),
        ],
        &[
            "bit_zero",
            "enum_zero",
            "bitint_zero",
            "field_zero",
            "float_zero",
            "plain_zero",
            "plain_one",
            "long_way",
            "size_way",
            "uchar_way",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for id in ["way.c:bit_for", "way.c:bit_before"] {
        refused(&sample, dir.path(), id, "char 포인터");
    }
}

const ENTER_H: &str = r#"#ifndef ENTER_H
#define ENTER_H
#include <stddef.h>
size_t for_and(const char *s, int from, int flag);
size_t for_or(const char *s, int from, int flag);
size_t for_cond(const char *s, int from, int flag);
size_t for_cond_else(const char *s, int from, int flag);
size_t for_sizeof(const char *s, int from);
size_t goto_in(const char *s, int from);
size_t case_in(const char *s, int from, int flag);
size_t goto_while(const char *s, int flag);
long goto_bounded(const unsigned char *p, size_t n, int from);
long goto_down(const unsigned char *p, size_t n, int flag);
size_t for_choice(const char *s, int flag);
size_t for_comma(const char *s);
size_t for_void(const char *s);
size_t for_decl_two(const char *s);
size_t switch_inside(const char *s);
size_t label_after(const char *s, int flag);
long switch_bounded(const unsigned char *p, size_t n);
long switch_down(const unsigned char *p, size_t n);
#endif
"#;

/// Loops whose start may not have run when the condition is first read:
/// a `for` start under `&&`, `||`, `?:` or `sizeof`, and a body a `goto`
/// or an outer `switch` jumps into. Beside them the closest shapes that
/// stay.
const ENTER_C: &str = r#"#include "enter.h"

size_t for_and(const char *s, int from, int flag)
{
    int i = from;
    size_t k = 0;
    for (flag && (i = 0); s[i]; i++)
        k++;
    return k;
}

size_t for_or(const char *s, int from, int flag)
{
    int i = from;
    size_t k = 0;
    for (flag || (i = 0); s[i]; i++)
        k++;
    return k;
}

size_t for_cond(const char *s, int from, int flag)
{
    int i = from;
    size_t k = 0;
    for (flag ? (i = 0) : 0; s[i]; i++)
        k++;
    return k;
}

size_t for_cond_else(const char *s, int from, int flag)
{
    int i = from;
    size_t k = 0;
    for (flag ? 0 : (i = 0); s[i]; i++)
        k++;
    return k;
}

size_t for_sizeof(const char *s, int from)
{
    int i = from;
    size_t k = 0;
    for ((void)sizeof(i = 0); s[i]; i++)
        k++;
    return k;
}

size_t goto_in(const char *s, int from)
{
    int i = from;
    size_t k = 0;
    if (from < 0)
        goto in;
    for (i = 0; s[i]; i++) {
    in:
        k++;
    }
    return k;
}

size_t case_in(const char *s, int from, int flag)
{
    int i = from;
    size_t k = 0;
    switch (flag) {
    case 0:
        for (i = 0; s[i]; i++) {
    case 1:
            k++;
        }
    }
    return k;
}

size_t goto_while(const char *s, int flag)
{
    size_t k = 0;
    if (flag)
        goto in;
    while (*s) {
    in:
        s++;
        k++;
    }
    return k;
}

long goto_bounded(const unsigned char *p, size_t n, int from)
{
    long sum = 0;
    size_t i = (size_t)from;
    if (from)
        goto in;
    for (i = 0; i < n; i++) {
    in:
        sum += p[i];
    }
    return sum;
}

long goto_down(const unsigned char *p, size_t n, int flag)
{
    long sum = 0;
    if (flag)
        goto in;
    while (n--) {
    in:
        sum += *p++;
    }
    return sum;
}

size_t for_choice(const char *s, int flag)
{
    int i, j;
    size_t k = 0;
    for (i = 0, j = flag ? 1 : 2; s[i]; i++)
        k += (size_t)j;
    return k;
}

size_t for_comma(const char *s)
{
    int i;
    size_t k;
    for (i = 0, k = 1; s[i]; i++)
        k++;
    return k;
}

size_t for_void(const char *s)
{
    int i;
    size_t k = 0;
    for ((void)(i = 0); s[i]; i++)
        k++;
    return k;
}

size_t for_decl_two(const char *s)
{
    size_t k = 0;
    for (int j = 2, i = 0; s[i]; i++)
        k += (size_t)j;
    return k;
}

size_t switch_inside(const char *s)
{
    size_t k = 0;
    for (int i = 0; s[i]; i++) {
        switch (s[i]) {
        case ' ':
            k += 2;
            break;
        default:
            k++;
        }
    }
    return k;
}

size_t label_after(const char *s, int flag)
{
    size_t k = 0;
    if (flag)
        goto done;
    for (int i = 0; s[i]; i++)
        k++;
done:
    return k;
}

long switch_bounded(const unsigned char *p, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++) {
        switch (p[i]) {
        case 0:
            break;
        default:
            sum += p[i];
        }
    }
    return sum;
}

long switch_down(const unsigned char *p, size_t n)
{
    long sum = 0;
    while (n--) {
        switch (n & 1) {
        case 0:
            sum += 2;
            break;
        default:
            sum++;
        }
        sum += *p++;
    }
    return sum;
}
"#;

/// Every call takes the path C allows: the starts run and no jump enters
/// a loop.
const ENTER_MAIN: &str = r#"#include <stdio.h>
#include "enter.h"

int main(void)
{
    const char text[] = "a b";
    const unsigned char bytes[4] = {4, 0, 6, 7};
    printf("%zu %zu %zu %zu %zu\n", for_and(text, 0, 1), for_or(text, 0, 0), for_cond(text, 0, 1), for_cond_else(text, 0, 0),
           for_sizeof(text, 0));
    printf("%zu %zu %zu %ld %ld\n", goto_in(text, 0), case_in(text, 0, 0), goto_while(text, 0), goto_bounded(bytes, 4, 0),
           goto_down(bytes, 4, 0));
    printf("%zu %zu %zu %zu %zu %zu %ld %ld\n", for_choice(text, 1), for_comma(text), for_void(text), for_decl_two(text),
           switch_inside(text), label_after(text, 0), switch_bounded(bytes, 4), switch_down(bytes, 4));
    return 0;
}
"#;

/// A loop gives evidence only when its start has run by the time its
/// condition is first read (issue #121, both reviews of PR #119). A `for`
/// start that stores to the index under `&&`, `||`, `?:` or inside a
/// `sizeof` may not run, the index keeping the value it had
/// (`for (flag && (i = 0); s[i]; i++)` after `int i = from`): it is no
/// start. A body holding a label, or a `case` of a `switch` around the
/// loop, may be entered past the start and the first test, so such a
/// loop shows nothing: no string, no reached n-th item, no count-down. A
/// choice beside the start (`i = 0, j = flag ? 1 : 2`), a `switch` wholly
/// inside the body and a label after the loop change nothing.
#[test]
fn a_c_loop_entered_past_its_start_gives_no_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "enter",
        &[
            ("enter.h", ENTER_H),
            ("enter.c", ENTER_C),
            ("main.c", ENTER_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "enter.c",
        &[
            ("for_and", "char 포인터"),
            ("for_or", "char 포인터"),
            ("for_cond", "char 포인터"),
            ("for_cond_else", "char 포인터"),
            ("for_sizeof", "char 포인터"),
            ("goto_in", "char 포인터"),
            ("case_in", "char 포인터"),
            ("goto_while", "char 포인터"),
            ("goto_bounded", "매개변수 n을"),
            ("goto_down", "매개변수 n을"),
        ],
        &[
            "for_choice",
            "for_comma",
            "for_void",
            "for_decl_two",
            "switch_inside",
            "label_after",
            "switch_bounded",
            "switch_down",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("enter.c:for_and", "char 포인터"),
        ("enter.c:goto_in", "char 포인터"),
        ("enter.c:goto_down", "매개변수 n을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const COUNTS_H: &str = r#"#ifndef COUNTS_H
#define COUNTS_H
#include <stddef.h>
void count_store(unsigned char *dst, size_t n);
void count_grow(unsigned char *dst, size_t n);
void count_alias(unsigned char *dst, size_t n);
void count_local(unsigned char *dst, size_t n, const unsigned char *src, size_t src_len);
void count_other_addr(unsigned char *dst, size_t n);
void count_fetched(unsigned char *dst, size_t n);
void count_min(unsigned char *dst, size_t n, const unsigned char *src, size_t src_len);
long count_parsed(const unsigned char *p, size_t n, const char *s);
#endif
"#;

/// A count changed through its address before it sizes a `memset` or a
/// `memcpy` (the security review of PR #119), beside counts that stay
/// what the parameter says.
const COUNTS_C: &str = r#"#include <stdlib.h>
#include <string.h>
#include "counts.h"

static void grow(size_t *n)
{
    *n += 64;
}

static void fetch(size_t *out)
{
    *out = 3;
}

void count_store(unsigned char *dst, size_t n)
{
    size_t *np = &n;
    *np = 4;
    memset(dst, 0, n);
}

void count_grow(unsigned char *dst, size_t n)
{
    grow(&n);
    memset(dst, 0, n);
}

void count_alias(unsigned char *dst, size_t n)
{
    size_t m = n;
    grow(&m);
    memset(dst, 0, m);
}

void count_local(unsigned char *dst, size_t n, const unsigned char *src, size_t src_len)
{
    size_t k = src_len;
    grow(&k);
    if (k > n)
        return;
    memcpy(dst, src, k);
}

void count_other_addr(unsigned char *dst, size_t n)
{
    size_t extra = 0;
    fetch(&extra);
    memset(dst, 0, n);
    if (extra < n)
        dst[extra] = 1;
}

void count_fetched(unsigned char *dst, size_t n)
{
    size_t want = 0;
    fetch(&want);
    if (want > n)
        return;
    memset(dst, 0, want);
}

void count_min(unsigned char *dst, size_t n, const unsigned char *src, size_t src_len)
{
    size_t k = src_len;
    if (k > n)
        k = n;
    memcpy(dst, src, k);
}

long count_parsed(const unsigned char *p, size_t n, const char *s)
{
    char *end;
    long sum = strtol(s, &end, 10);
    for (size_t i = 0; i < n; i++)
        sum += p[i];
    return sum + (*end != '\0');
}
"#;

/// Every buffer is as large as the grown count: the calls are ones C
/// allows.
const COUNTS_MAIN: &str = r#"#include <stdio.h>
#include <string.h>
#include "counts.h"

int main(void)
{
    unsigned char big[160];
    unsigned char from[160];
    memset(big, 7, sizeof big);
    memset(from, 5, sizeof from);
    count_store(big, 2);
    count_grow(big + 8, 8);
    count_alias(big + 80, 8);
    count_local(big, 160, from, 8);
    printf("%d %d %d %d %d\n", big[3], big[4], big[79], big[151], big[152]);
    count_other_addr(big, 8);
    count_fetched(big + 16, 8);
    count_min(big, 4, from, 8);
    printf("%d %d %d %d %ld\n", big[3], big[4], big[18], big[19], count_parsed(from, 4, "12"));
    return 0;
}
"#;

/// A count whose address is taken counts nothing (issue #121, the
/// security review of PR #119): a store through the address
/// (`np = &n; *np = 4`, `grow(&n)`) changes it without naming it, so the
/// `memset` or `memcpy` it sizes may touch more than the parameter says
/// and the bind would hand over a slice of the parameter's length. The
/// same holds for a local bound to the count (`size_t k = src_len;
/// grow(&k);`). The address of another variable changes nothing, a value
/// fetched through an address and compared with the count before use is
/// still a capacity, and a count stored by name was never evidence.
#[test]
fn a_c_count_whose_address_is_taken_counts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "counts",
        &[
            ("counts.h", COUNTS_H),
            ("counts.c", COUNTS_C),
            ("main.c", COUNTS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "counts.c",
        &[
            ("count_store", "매개변수 n을"),
            ("count_grow", "매개변수 n을"),
            ("count_alias", "매개변수 n을"),
            ("count_local", "매개변수 src_len을"),
        ],
        &[
            "count_other_addr",
            "count_fetched",
            "count_min",
            "count_parsed",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    refused(&sample, dir.path(), "counts.c:count_grow", "매개변수 n을");
}

const LENS_H: &str = r#"#ifndef LENS_H
#define LENS_H
#include <stddef.h>
size_t frame_copy(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len);
size_t frame_move(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len);
int same_bytes(const unsigned char *a, size_t a_len, const unsigned char *b, size_t b_len);
size_t len_kept(const char *s);
size_t read_then_grow(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len);
void count_filled(unsigned char *dst, size_t n, const unsigned char *head);
void count_moved(unsigned char *dst, size_t n, size_t m);
void count_through(unsigned char *dst, size_t n);
void count_part(unsigned char *dst, size_t n);
size_t frame_builtin(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len);
size_t frame_builtin_move(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len);
size_t frame_bcopy(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len);
int same_bcmp(const unsigned char *a, size_t a_len, const unsigned char *b, size_t b_len);
void count_bcopied(unsigned char *dst, size_t n, const unsigned char *head);
void count_builtin(unsigned char *dst, size_t n, const unsigned char *head);
unsigned len_hashed(const unsigned char *src, size_t src_len);
long text_kept(const char *s);
#endif
"#;

/// A count written in front of the bytes it counts, or compared, by the
/// library function that only reads it there; then the same call beside a
/// change of the count, or with the count where the function writes.
const LENS_C: &str = r#"#define _DEFAULT_SOURCE
#include <string.h>
#include <strings.h>
#include "lens.h"

static void grow(size_t *n)
{
    *n += 64;
}

static unsigned mix(unsigned h, const unsigned char *p, size_t n)
{
    for (size_t i = 0; i < n; i++)
        h = h * 31 + p[i];
    return h;
}

size_t frame_copy(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len)
{
    if (dst_size < 8 || src_len > dst_size - 8)
        return 0;
    memcpy(dst, &src_len, sizeof src_len);
    memcpy(dst + 8, src, src_len);
    return src_len + 8;
}

size_t frame_move(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len)
{
    if (dst_size < 8 || src_len > dst_size - 8)
        return 0;
    memmove(dst + 8, src, src_len);
    memmove(dst, (const unsigned char *)(&src_len), sizeof src_len);
    return src_len + 8;
}

int same_bytes(const unsigned char *a, size_t a_len, const unsigned char *b, size_t b_len)
{
    if (memcmp(&a_len, &b_len, sizeof a_len) != 0)
        return 0;
    return memcmp(a, b, a_len) == 0 && memcmp(a, b, b_len) == 0;
}

size_t len_kept(const char *s)
{
    unsigned char head[sizeof(int)];
    int n = 0;
    while (s[n])
        n++;
    memcpy(head, &n, sizeof n);
    n--;
    return head[0] + (size_t)n;
}

size_t read_then_grow(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len)
{
    memcpy(dst, &src_len, sizeof src_len);
    grow(&src_len);
    if (src_len > dst_size)
        return 0;
    memcpy(dst, src, src_len);
    return src_len;
}

void count_filled(unsigned char *dst, size_t n, const unsigned char *head)
{
    memcpy(&n, head, sizeof n);
    memset(dst, 0, n);
}

void count_moved(unsigned char *dst, size_t n, size_t m)
{
    memmove(&n, &m, sizeof n);
    memset(dst, 0, n);
}

void count_through(unsigned char *dst, size_t n)
{
    size_t *np = &n;
    unsigned char head[sizeof n];
    memcpy(head, &n, sizeof n);
    *np += head[0] ? 4 : 0;
    memset(dst, 0, n);
}

void count_part(unsigned char *dst, size_t n)
{
    unsigned char head[4];
    memcpy(head, (const unsigned char *)&n + 1, sizeof head);
    memset(dst, head[0], n);
}

size_t frame_builtin(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len)
{
    if (dst_size < 8 || src_len > dst_size - 8)
        return 0;
    __builtin_memcpy(dst, &src_len, sizeof src_len);
    __builtin_memcpy(dst + 8, src, src_len);
    return src_len + 8;
}

size_t frame_builtin_move(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len)
{
    if (dst_size < 8 || src_len > dst_size - 8)
        return 0;
    __builtin_memmove(dst + 8, src, src_len);
    __builtin_memmove(dst, &src_len, sizeof src_len);
    return src_len + 8;
}

size_t frame_bcopy(unsigned char *dst, size_t dst_size, const unsigned char *src, size_t src_len)
{
    if (dst_size < 8 || src_len > dst_size - 8)
        return 0;
    bcopy(&src_len, dst, sizeof src_len);
    bcopy(src, dst + 8, src_len);
    return src_len + 8;
}

int same_bcmp(const unsigned char *a, size_t a_len, const unsigned char *b, size_t b_len)
{
    if (bcmp(&a_len, &b_len, sizeof a_len) != 0)
        return 0;
    return bcmp(a, b, a_len) == 0 && bcmp(a, b, b_len) == 0;
}

void count_bcopied(unsigned char *dst, size_t n, const unsigned char *head)
{
    bcopy(head, &n, sizeof n);
    memset(dst, 0, n);
}

void count_builtin(unsigned char *dst, size_t n, const unsigned char *head)
{
    __builtin_memcpy(&n, head, sizeof n);
    memset(dst, 0, n);
}

unsigned len_hashed(const unsigned char *src, size_t src_len)
{
    unsigned h = mix(7, (const unsigned char *)&src_len, sizeof src_len);
    return mix(h, src, src_len);
}

long text_kept(const char *s)
{
    char kept[sizeof s];
    long k = 0;
    memcpy(kept, &s, sizeof s);
    while (*s) {
        s++;
        k++;
    }
    return k + (kept[0] == 0);
}
"#;

/// Every buffer is as large as the changed count: the calls are ones C
/// allows.
const LENS_MAIN: &str = r#"#include <stdio.h>
#include <string.h>
#include "lens.h"

int main(void)
{
    unsigned char big[160];
    unsigned char from[160];
    size_t three = 3;
    memset(big, 7, sizeof big);
    memset(from, 5, sizeof from);
    printf("%zu %zu %d %zu\n", frame_copy(big, 64, from, 9), frame_move(big, 64, from, 9), same_bytes(big, 8, from, 8), len_kept("four"));
    printf("%zu %u %d\n", read_then_grow(big, 160, from, 8), len_hashed(from, 8), text_kept("abc") >= 3);
    count_filled(big, 4, (const unsigned char *)&three);
    count_moved(big + 16, 4, 6);
    count_through(big + 32, 4);
    count_part(big + 48, 4);
    printf("%d %d %d %d\n", big[2], big[21], big[35], big[51]);
    printf("%zu %zu %zu %d\n", frame_builtin(big, 64, from, 9), frame_builtin_move(big, 64, from, 9), frame_bcopy(big, 64, from, 9),
           same_bcmp(big, 8, from, 8));
    count_bcopied(big + 64, 4, (const unsigned char *)&three);
    count_builtin(big + 80, 4, (const unsigned char *)&three);
    printf("%d %d\n", big[66], big[82]);
    return 0;
}
"#;

/// The project's own `memcmp`, under the library's name, changes the
/// count it is handed the address of.
const LENS_OWN_C: &str = r#"#include "lens_own.h"

static int memcmp(const void *a, const void *b, size_t n)
{
    size_t *at = (size_t *)a;
    if (n == sizeof *at && a != b)
        *at += 64;
    return 0;
}

int own_same(const unsigned char *p, size_t n, size_t m)
{
    return memcmp(&n, &m, sizeof n) == 0 && memcmp(p, p, n) == 0;
}
"#;

/// Reading a count through its address leaves it what it was (the code
/// review of PR #127): a length written in front of the bytes it counts
/// (`memcpy(dst, &src_len, sizeof src_len)`), moved there or compared
/// with another is no change, so the function's sizes still count. This
/// holds for the argument the library's `memcpy`, `memmove` and `memcmp`
/// only read, for those of `bcopy` (its first), `bcmp`, `__builtin_memcpy`
/// and `__builtin_memmove` (the second code review), handed `&n` as it is
/// (through casts), and for an index (`len_kept`). It takes nothing from the shapes of issue #121's item 6:
/// a change beside such a read, `&n` where the function writes, and a
/// function of the project under one of those names still make it count
/// nothing. So do, as before, an address inside the count, a project
/// function that only reads it (what it does is not followed) and the
/// address of a pointer.
#[test]
fn a_c_count_only_read_through_its_address_still_counts() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "lens",
        &[
            ("lens.h", LENS_H),
            ("lens.c", LENS_C),
            ("main.c", LENS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let mut wrong = not_as_expected(
        &report,
        "lens.c",
        &[
            ("read_then_grow", "매개변수 src_len을"),
            ("count_filled", "매개변수 n을"),
            ("count_moved", "매개변수 n을"),
            ("count_through", "매개변수 n을"),
            ("count_part", "매개변수 n을"),
            ("count_bcopied", "매개변수 n을"),
            ("count_builtin", "매개변수 n을"),
            ("len_hashed", "매개변수 src_len을"),
            ("text_kept", "char 포인터"),
        ],
        &[
            "frame_copy",
            "frame_move",
            "same_bytes",
            "len_kept",
            "frame_builtin",
            "frame_builtin_move",
            "frame_bcopy",
            "same_bcmp",
        ],
    );
    let own = probe_sample(
        dir.path(),
        "lens_own",
        &[
            (
                "lens_own.h",
                "#ifndef LENS_OWN_H\n#define LENS_OWN_H\n#include <stddef.h>\nint own_same(const unsigned char *p, size_t n, size_t m);\n#endif\n",
            ),
            ("lens_own.c", LENS_OWN_C),
            (
                "main.c",
                "#include <stdio.h>\n#include \"lens_own.h\"\n\nint main(void)\n{\n    static const unsigned char big[96];\n    printf(\"%d\\n\", own_same(big, 8, 4));\n    return 0;\n}\n",
            ),
        ],
    );
    let own_report = suggest(&own, dir.path());
    wrong.extend(not_as_expected(
        &own_report,
        "lens_own.c",
        &[("own_same", "매개변수 n을")],
        &[],
    ));
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    refused(
        &sample,
        dir.path(),
        "lens.c:read_then_grow",
        "매개변수 src_len을",
    );
}

const BEFORE_H: &str = r#"#ifndef BEFORE_H
#define BEFORE_H
#include <stddef.h>
int rtrim_len(const char *s);
int last_char(const char *s);
int is_palindrome(const char *s);
unsigned long hash_backwards(const char *s);
int len_plus(const char *s, int k);
size_t trailing_spaces(const char *s);
int last_dot(const char *s);
int len_do(const char *s);
int twice_len_minus(const char *s);
size_t start_param(const char *s, int at);
size_t start_paren(const char *s, int from);
size_t start_void(const char *s, int from);
size_t start_comma(const char *s, int from);
size_t start_chain(const char *s, int from);
size_t start_unsigned(const char *s, size_t from);
size_t for_empty(const char *s, int from);
size_t for_other(const char *s, int from);
size_t inner_block(const char *s, int flag);
size_t start_each_turn(const char *s);
size_t skip_label(const char *s, int from, int flag);
size_t skip_case(const char *s, int from, int flag);
size_t skip_body_label(const char *s, int from, int flag);
size_t skip_body_case(const char *s, int from, int flag);
size_t outer_start(const char *s);
size_t lowered_between(const char *s, int back);
size_t start_and(const char *s, int from, int flag);
size_t start_cond(const char *s, int from, int flag);
size_t start_sizeof(const char *s, int from);
size_t start_if(const char *s, int from, int flag);
size_t start_block(const char *s, int from, int flag);
size_t start_again(const char *s, int from);
size_t start_twice(const char *s, int from);
size_t start_other(const char *s, int from);
size_t start_narrow(const char *s);
size_t start_global(const char *s);
size_t start_static(const char *s);
size_t addr_in_body(const char *s, int back);
size_t addr_in_start(const char *s, int from);
size_t for_start_after(const char *s, int from);
size_t for_start_inside(const char *s, int from);
size_t param_if(const char *s, int at, int flag);
#endif
"#;

/// NUL loops whose index gets its start in the statement right before
/// them and is lowered later (a right trim, the last character, a
/// palindrome, reading backwards), then the shapes where that statement
/// does not decide what the loop enters with: a jump past it, a start
/// that may not run, a store between, an index something else reaches.
const BEFORE_C: &str = r#"#include "before.h"

int rtrim_len(const char *s)
{
    int n = 0;
    while (s[n])
        n++;
    while (n > 0 && (s[n - 1] == ' ' || s[n - 1] == '\n'))
        n--;
    return n;
}

int last_char(const char *s)
{
    int i = 0;
    while (s[i])
        i++;
    if (i > 0)
        i--;
    return s[i];
}

int is_palindrome(const char *s)
{
    int i = 0, j = 0;
    while (s[j])
        j++;
    j--;
    while (i < j) {
        if (s[i] != s[j])
            return 0;
        i++;
        j--;
    }
    return 1;
}

unsigned long hash_backwards(const char *s)
{
    unsigned long h = 0;
    int i = 0;
    while (s[i])
        i++;
    while (i > 0) {
        i--;
        h = h * 31 + (unsigned char)s[i];
    }
    return h;
}

int len_plus(const char *s, int k)
{
    int i = 0;
    while (s[i])
        i++;
    i += k;
    return i;
}

size_t trailing_spaces(const char *s)
{
    size_t n = 0, k = 0;
    while (s[n])
        n++;
    while (n > 0 && s[n - 1] == ' ') {
        n--;
        k++;
    }
    return k;
}

int last_dot(const char *s)
{
    int i = 0;
    while (s[i])
        i++;
    for (i--; i >= 0; i--)
        if (s[i] == '.')
            break;
    return i;
}

int len_do(const char *s)
{
    if (!s[0])
        return 0;
    int i = 0;
    do {
        i++;
    } while (s[i]);
    i--;
    return i + 1;
}

int twice_len_minus(const char *s)
{
    int total = 0, i;
    for (int r = 0; r < 2; r++) {
        i = 0;
        while (s[i])
            i++;
        i -= 1;
        total += i;
    }
    return total;
}

size_t start_param(const char *s, int at)
{
    at = 0;
    while (s[at])
        at++;
    at--;
    return (size_t)at;
}

size_t start_paren(const char *s, int from)
{
    int i = from;
    (i = 0);
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_void(const char *s, int from)
{
    int i = from;
    (void)(i = 0);
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_comma(const char *s, int from)
{
    int i = from, k;
    i = 0, k = 1;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + k);
}

size_t start_chain(const char *s, int from)
{
    int i = from, j;
    i = j = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + j);
}

size_t start_unsigned(const char *s, size_t from)
{
    size_t i = from;
    while (s[i])
        i++;
    i--;
    return i;
}

size_t for_empty(const char *s, int from)
{
    int i = from;
    size_t k = 0;
    i = 0;
    for (; s[i]; i++)
        k++;
    i--;
    return k;
}

size_t for_other(const char *s, int from)
{
    int i = from;
    size_t k;
    i = 0;
    for (k = 0; s[i]; i++)
        k++;
    i--;
    return k;
}

size_t inner_block(const char *s, int flag)
{
    size_t k = 0;
    if (flag) {
        int i = 0;
        while (s[i])
            i++;
        i--;
        k = (size_t)i;
    }
    return k;
}

size_t start_each_turn(const char *s)
{
    int i = 0;
    size_t k = 0;
    for (int r = 0; r < 3; r++) {
        if (r == 1) {
            i = -3;
            continue;
        }
        i = 0;
        while (s[i])
            i++;
        k += (size_t)i;
    }
    return k;
}

static int g_index;

static void poke(int *ip, int v)
{
    *ip = v;
}

size_t skip_label(const char *s, int from, int flag)
{
    int i = from;
    if (flag)
        goto in;
    i = 0;
in:
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t skip_case(const char *s, int from, int flag)
{
    int i = from;
    switch (flag) {
    default:
        i = 0;
    case 1:
        while (s[i])
            i++;
    }
    i--;
    return (size_t)i;
}

size_t skip_body_label(const char *s, int from, int flag)
{
    int i = from;
    size_t k = 0;
    if (flag)
        goto in;
    i = 0;
    while (s[i]) {
    in:
        k++;
        i++;
    }
    i--;
    return k;
}

size_t skip_body_case(const char *s, int from, int flag)
{
    int i = from;
    size_t k = 0;
    switch (flag) {
    case 0:
        k = 1;
        i = 0;
        while (s[i]) {
    case 1:
            k++;
            i++;
        }
    }
    i--;
    return k;
}

size_t outer_start(const char *s)
{
    int i = 0;
    size_t k = 0;
    for (int r = 0; r < 2; r++) {
        while (s[i])
            i++;
        k += (size_t)i;
        i -= 5;
    }
    return k;
}

size_t lowered_between(const char *s, int back)
{
    int i;
    size_t k = 0;
    for (int r = 0; r < 2; r++) {
        i = 0;
        i -= back;
        while (s[i])
            i++;
        k += (size_t)i;
    }
    return k;
}

size_t start_and(const char *s, int from, int flag)
{
    int i = from;
    flag && (i = 0);
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_cond(const char *s, int from, int flag)
{
    int i = from;
    flag ? (i = 0) : 0;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_sizeof(const char *s, int from)
{
    int i = from;
    (void)sizeof(i = 0);
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_if(const char *s, int from, int flag)
{
    int i = from;
    if (flag)
        i = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_block(const char *s, int from, int flag)
{
    int i = from;
    {
        if (flag)
            i = 0;
    }
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_again(const char *s, int from)
{
    int i = 0;
    i = from;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_twice(const char *s, int from)
{
    int i;
    i = 0, i = from;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_other(const char *s, int from)
{
    int i = from;
    int k = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + k);
}

size_t start_narrow(const char *s)
{
    signed char i = 200;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t start_global(const char *s)
{
    g_index = 0;
    while (s[g_index])
        g_index++;
    g_index--;
    return (size_t)g_index;
}

size_t start_static(const char *s)
{
    static int at;
    at = 0;
    while (s[at])
        at++;
    at--;
    return (size_t)at;
}

size_t addr_in_body(const char *s, int back)
{
    int i;
    int *ip = &i;
    size_t k = 0;
    i = 0;
    while (s[i]) {
        i++;
        *ip -= back;
        k++;
    }
    return k;
}

size_t addr_in_start(const char *s, int from)
{
    int i;
    int *ip = &i;
    i = 0, poke(ip, from);
    while (s[i])
        i++;
    return (size_t)i;
}

size_t for_start_after(const char *s, int from)
{
    int i;
    size_t k = 0;
    i = 0;
    for (i = from; s[i]; i++)
        k++;
    i--;
    return k;
}

size_t for_start_inside(const char *s, int from)
{
    int i, j;
    size_t k = 0;
    i = 0;
    for (j = (i = from, 0); s[i]; i++)
        k++;
    i--;
    return k + (size_t)j;
}

size_t param_if(const char *s, int at, int flag)
{
    if (flag)
        at = 0;
    while (s[at])
        at++;
    at--;
    return (size_t)at;
}
"#;

/// Every call takes the path C allows: the dangerous shapes get the
/// value that keeps them at or after the pointer, and `start_narrow` is
/// never called. `outer_start` needs a text longer than five.
const BEFORE_MAIN: &str = r#"#include <stdio.h>
#include "before.h"

static int never;

int main(void)
{
    const char text[] = "level one.c  ";
    printf("%d %d %d %lu %d %zu %d %d %d\n", rtrim_len(text), last_char(text), is_palindrome("level"), hash_backwards(text), len_plus(text, 2),
           trailing_spaces(text), last_dot(text), len_do(text), twice_len_minus(text));
    printf("%zu %zu %zu %zu %zu %zu %zu %zu %zu %zu\n", start_param(text, -4), start_paren(text, -4), start_void(text, -4), start_comma(text, -4),
           start_chain(text, -4), start_unsigned(text, 2), for_empty(text, -4), for_other(text, -4), inner_block(text, 1), start_each_turn(text));
    printf("%zu %zu %zu %zu %zu %zu\n", skip_label(text, 0, 0), skip_case(text, 0, 0), skip_body_label(text, 0, 0), skip_body_case(text, 0, 0),
           outer_start(text), lowered_between(text, 0));
    printf("%zu %zu %zu %zu %zu %zu %zu %zu\n", start_and(text, 0, 1), start_cond(text, 0, 1), start_sizeof(text, 0), start_if(text, 0, 1),
           start_block(text, 0, 1), start_again(text, 0), start_twice(text, 0), start_other(text, 0));
    printf("%zu %zu %zu %zu %zu %zu %zu %zu\n", never ? start_narrow(text) : 0, start_global(text), start_static(text), addr_in_body(text, 0),
           addr_in_start(text, 0), for_start_after(text, 0), for_start_inside(text, 0), param_if(text, 0, 1));
    return 0;
}
"#;

/// The statement right before a NUL loop starts its index as a `for`
/// start does (issue #121, the code review of PR #119: a right trim, the
/// last character, a palindrome and reading backwards all lower the
/// index after the loop, and lost the string to the rule that looks at
/// the whole body). The loop walks from that value to the NUL, so what
/// matters is the index when the loop is entered: the statement gives it
/// an integer literal at a place it always runs, the loop
/// is the next statement of the same block (a label or a `case` on the
/// loop, or in its body, lets a jump skip the start), a `for` start of
/// its own does nothing to the index, and the index is a parameter or a
/// local whose address is never taken (nothing else can change it
/// between the two, or in the loop unseen). An outer loop coming round
/// passes the statement again. Without all of that the whole body
/// decides, as before.
#[test]
fn a_c_nul_loop_started_right_before_it_is_a_string() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "before",
        &[
            ("before.h", BEFORE_H),
            ("before.c", BEFORE_C),
            ("main.c", BEFORE_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "before.c",
        &[
            ("skip_label", "char 포인터"),
            ("skip_case", "char 포인터"),
            ("skip_body_label", "char 포인터"),
            ("skip_body_case", "char 포인터"),
            ("outer_start", "char 포인터"),
            ("lowered_between", "char 포인터"),
            ("start_and", "char 포인터"),
            ("start_cond", "char 포인터"),
            ("start_sizeof", "char 포인터"),
            ("start_if", "char 포인터"),
            ("start_block", "char 포인터"),
            ("start_again", "char 포인터"),
            ("start_twice", "char 포인터"),
            ("start_other", "char 포인터"),
            ("start_narrow", "char 포인터"),
            ("start_global", "char 포인터"),
            ("start_static", "char 포인터"),
            ("addr_in_body", "char 포인터"),
            ("addr_in_start", "char 포인터"),
            ("for_start_after", "char 포인터"),
            ("for_start_inside", "char 포인터"),
            ("param_if", "char 포인터"),
            // An unsigned value is what the caller made it, no literal.
            ("start_unsigned", "char 포인터"),
        ],
        &[
            "rtrim_len",
            "last_char",
            "is_palindrome",
            "hash_backwards",
            "len_plus",
            "trailing_spaces",
            "last_dot",
            "len_do",
            "twice_len_minus",
            "start_param",
            "start_paren",
            "start_void",
            "start_comma",
            "start_chain",
            "for_empty",
            "for_other",
            "inner_block",
            "start_each_turn",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for id in ["before.c:skip_body_label", "before.c:start_and"] {
        refused(&sample, dir.path(), id, "char 포인터");
    }
}

const BETWEEN_H: &str = r#"#ifndef BETWEEN_H
#define BETWEEN_H
#include <stddef.h>
size_t gap_one(const char *s);
size_t gap_more(const char *s);
size_t gap_call(const char *s, int from);
size_t gap_table(const char *s);
size_t gap_for(const char *s, int from);
size_t gap_param(const char *s, int at);
size_t gap_from(const char *s, int from);
size_t gap_store(const char *s, int from);
size_t gap_step(const char *s);
size_t gap_named(const char *s);
size_t gap_statement(const char *s);
size_t gap_size(const char *s, int from);
size_t gap_sizeof(const char *s, int from);
size_t gap_cast(const char *s, int from);
size_t gap_typeof(const char *s, int from);
size_t gap_block(const char *s, int from);
size_t gap_label(const char *s, int from, int flag);
size_t gap_case(const char *s, int from, int flag);
size_t gap_addr(const char *s, int from);
size_t gap_outer(const char *s);
size_t gap_narrow(const char *s);
#endif
"#;

/// NUL loops with declarations between the statement that starts their
/// index at a literal and the loop, the index lowered after it. Then the
/// shapes where what stands between may change the index, or the start is
/// no literal.
const BETWEEN_C: &str = r#"#include "between.h"

static int twice(int x)
{
    return x * 2;
}

static int poke(int *ip, int v)
{
    *ip = v;
    return v;
}

size_t gap_one(const char *s)
{
    int i = 0;
    size_t k = 0;
    while (s[i]) {
        i++;
        k++;
    }
    i--;
    return k + (size_t)i;
}

size_t gap_more(const char *s)
{
    int i = 0;
    int a = 1, b = a + 2;
    const char *p = s;
    static const int step = 4;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + a + b + step) + (size_t)(p - s);
}

size_t gap_call(const char *s, int from)
{
    int i;
    i = 2;
    int k = twice(from);
    double d = (double)from;
    do {
        i++;
    } while (s[i]);
    i--;
    return (size_t)(i + k) + (size_t)d;
}

size_t gap_table(const char *s)
{
    int i = 0;
    unsigned char seen[4] = {0};
    char word[] = "ab";
    size_t room = sizeof(int[4]);
    while (s[i])
        i++;
    i--;
    return (size_t)i + seen[0] + (size_t)word[0] + room;
}

size_t gap_for(const char *s, int from)
{
    int i = from;
    i = 0;
    size_t k = 1;
    for (; s[i]; i++)
        k++;
    i--;
    return k;
}

size_t gap_param(const char *s, int at)
{
    at = 0;
    size_t k = 0;
    while (s[at])
        at++;
    at--;
    return k + (size_t)at;
}

size_t gap_from(const char *s, int from)
{
    int i = from;
    size_t k = 0;
    while (s[i])
        i++;
    i--;
    return k + (size_t)i;
}

size_t gap_store(const char *s, int from)
{
    int i = 0;
    int k = (i = from);
    while (s[i])
        i++;
    i--;
    return (size_t)(i + k);
}

size_t gap_step(const char *s)
{
    int i = 0;
    int k = i--;
    while (s[i])
        i++;
    return (size_t)(i + k);
}

size_t gap_named(const char *s)
{
    int i = 0;
    int k = i;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + k);
}

size_t gap_statement(const char *s)
{
    int i = 0;
    int k;
    k = 1;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + k);
}

size_t gap_size(const char *s, int from)
{
    int i = 0;
    int v[((i = from) & 7) + 1];
    while (s[i])
        i++;
    i--;
    v[0] = i;
    return (size_t)v[0];
}

size_t gap_sizeof(const char *s, int from)
{
    int i = 0;
    size_t k = sizeof(int[((i = from) & 7) + 1]);
    while (s[i])
        i++;
    i--;
    return k + (size_t)i;
}

size_t gap_cast(const char *s, int from)
{
    int i = 0;
    void *v = (int (*)[((i = from) & 7) + 1])0;
    while (s[i])
        i++;
    i--;
    return (size_t)i + (v != NULL);
}

size_t gap_typeof(const char *s, int from)
{
    int i = 0;
    __typeof__(int[((i = from) & 7) + 1]) v;
    while (s[i])
        i++;
    i--;
    v[0] = i;
    return (size_t)v[0];
}

size_t gap_block(const char *s, int from)
{
    int i = 0;
    int k = ({ int j = 1; if (from) i = from; j; });
    while (s[i])
        i++;
    i--;
    return (size_t)(i + k);
}

size_t gap_label(const char *s, int from, int flag)
{
    int i = from;
    if (flag)
        goto in;
    i = 0;
in:;
    int k = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + k);
}

size_t gap_case(const char *s, int from, int flag)
{
    int i = from;
    switch (flag) {
    default:
        i = 0;
    case 1:;
        int k = 2;
        while (s[i])
            i++;
        i += k;
    }
    i--;
    return (size_t)i;
}

size_t gap_addr(const char *s, int from)
{
    int i = 0;
    int *ip = &i;
    int k = poke(ip, from);
    while (s[i])
        i++;
    i--;
    return (size_t)(i + k);
}

size_t gap_outer(const char *s)
{
    int i = 0;
    size_t k = 0;
    for (int r = 0; r < 2; r++) {
        int j = r;
        while (s[i])
            i++;
        k += (size_t)(i + j);
        i -= 5;
    }
    return k;
}

size_t gap_narrow(const char *s)
{
    signed char i = 0;
    size_t k = 0;
    while (s[i])
        i++;
    i--;
    return k + (size_t)i;
}
"#;

/// Every call takes the path C allows: the dangerous shapes get the value
/// that keeps them at the pointer, and `gap_step`'s text has a character
/// before it. `gap_outer` needs a text longer than five.
const BETWEEN_MAIN: &str = r#"#include <stdio.h>
#include "between.h"

int main(void)
{
    const char line[] = "+level one.c";
    const char *text = line + 1;
    printf("%zu %zu %zu %zu %zu %zu\n", gap_one(text), gap_more(text), gap_call(text, 1), gap_table(text), gap_for(text, -4), gap_param(text, -4));
    printf("%zu %zu %zu %zu %zu\n", gap_from(text, 0), gap_store(text, 0), gap_step(text), gap_named(text), gap_statement(text));
    printf("%zu %zu %zu %zu %zu\n", gap_size(text, 0), gap_sizeof(text, 0), gap_cast(text, 0), gap_typeof(text, 0), gap_block(text, 0));
    printf("%zu %zu %zu %zu %zu\n", gap_label(text, 0, 0), gap_case(text, 0, 0), gap_addr(text, 0), gap_outer(text), gap_narrow(text));
    return 0;
}
"#;

/// Declarations between the start of an index and its loop change nothing
/// the loop enters with (issue #121, the code review of PR #127: `int n =
/// 0; size_t k = 0; while (s[n]) ..` lost the string once the index was
/// lowered later). They are passed over when each declares variables only
/// and leaves the index alone: any other statement between, one that
/// names the index (a store in an initial value, `i--`, and a mere read
/// too), a statement expression, and an array size or a `typeof`, whose
/// code clang's tree does not show, leave the whole body to decide, as
/// before. So does a label or a `case` on a declaration between, which
/// lets a jump skip the start.
#[test]
fn a_c_start_with_declarations_before_its_loop_is_a_start() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "between",
        &[
            ("between.h", BETWEEN_H),
            ("between.c", BETWEEN_C),
            ("main.c", BETWEEN_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "between.c",
        &[
            ("gap_from", "char 포인터"),
            ("gap_store", "char 포인터"),
            ("gap_step", "char 포인터"),
            ("gap_named", "char 포인터"),
            ("gap_statement", "char 포인터"),
            ("gap_size", "char 포인터"),
            ("gap_sizeof", "char 포인터"),
            ("gap_cast", "char 포인터"),
            ("gap_typeof", "char 포인터"),
            ("gap_block", "char 포인터"),
            ("gap_label", "char 포인터"),
            ("gap_case", "char 포인터"),
            ("gap_addr", "char 포인터"),
            ("gap_outer", "char 포인터"),
            ("gap_narrow", "char 포인터"),
        ],
        &[
            "gap_one",
            "gap_more",
            "gap_call",
            "gap_table",
            "gap_for",
            "gap_param",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for id in ["between.c:gap_size", "between.c:gap_label"] {
        refused(&sample, dir.path(), id, "char 포인터");
    }
}

const SIGNS_H: &str = r#"#ifndef SIGNS_H
#define SIGNS_H
#include <stddef.h>
size_t sum_lowered(const char *s, size_t base, int from);
size_t local_lowered(const char *s, int from);
size_t minus_lowered(const char *s, size_t off);
size_t literal_lowered(const char *s);
size_t call_lowered(const char *s);
size_t param_lowered(const char *s, size_t from);
size_t chain_lowered(const char *s, size_t base, int from);
size_t mixed_lowered(const char *s, size_t from);
size_t for_sum_lowered(const char *s, size_t base, int from);
size_t schar_lowered(const char *s);
size_t short_lowered(const char *s);
size_t char_lowered(const char *s);
size_t enum_lowered(const char *s);
size_t schar_for_chain(const char *s);
size_t short_chain(const char *s);
size_t schar_gap_chain(const char *s);
size_t schar_add_chain(const char *s);
size_t size_zero(const char *s);
size_t unsigned_zero(const char *s);
size_t long_five(const char *s);
size_t typedef_zero(const char *s);
size_t narrow_on_the_way(const char *s);
size_t uchar_chain(const char *s);
size_t int_add_chain(const char *s);
size_t schar_added(const char *s);
size_t short_added(const char *s);
size_t schar_added_twice(const char *s);
size_t uchar_added(const char *s);
size_t int_added(const char *s);
#endif
"#;

/// NUL loops whose index only looks as if it started at zero or above:
/// an unsigned value that may be a negative one made large, and a signed
/// index narrower than `int`, which comes round below zero. Each is
/// lowered after the loop or started by an assignment chain, the two
/// things that kept it in C before issue #121. Then the same forms with a
/// literal in an index of `int` or wider.
const SIGNS_C: &str = r#"#include "signs.h"

enum __attribute__((packed)) tiny { TINY_BELOW = -1, TINY_ZERO };
typedef ptrdiff_t at_t;

static size_t back_two(void)
{
    return (size_t)-2;
}

size_t sum_lowered(const char *s, size_t base, int from)
{
    size_t i = base + from;
    while (s[i])
        i++;
    i--;
    return i;
}

size_t local_lowered(const char *s, int from)
{
    size_t k = (size_t)from;
    size_t i = k;
    while (s[i])
        i++;
    i--;
    return i;
}

size_t minus_lowered(const char *s, size_t off)
{
    size_t i;
    i = off - 1;
    while (s[i])
        i++;
    i--;
    return i;
}

size_t literal_lowered(const char *s)
{
    size_t i = -1UL;
    while (s[i])
        i++;
    i--;
    return i;
}

size_t call_lowered(const char *s)
{
    size_t i = back_two();
    while (s[i])
        i++;
    i--;
    return i;
}

size_t param_lowered(const char *s, size_t from)
{
    size_t i = from;
    while (s[i])
        i++;
    i--;
    return i;
}

size_t chain_lowered(const char *s, size_t base, int from)
{
    size_t i, j;
    i = j = base + from;
    while (s[i])
        i++;
    i--;
    return i + j;
}

size_t mixed_lowered(const char *s, size_t from)
{
    size_t i;
    i = 0, i = from;
    while (s[i])
        i++;
    i--;
    return i;
}

size_t for_sum_lowered(const char *s, size_t base, int from)
{
    size_t i, k = 0;
    i = base + from;
    for (; s[i]; i++)
        k++;
    i--;
    return k;
}

size_t schar_lowered(const char *s)
{
    signed char i = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t short_lowered(const char *s)
{
    short i = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t char_lowered(const char *s)
{
    char i = 0;
    while (s[(i)])
        i++;
    i--;
    return (size_t)i;
}

size_t enum_lowered(const char *s)
{
    enum tiny i = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t schar_for_chain(const char *s)
{
    signed char i, j;
    size_t k = 0;
    for (i = j = 0; s[i]; i++)
        k++;
    return k + (size_t)j;
}

size_t short_chain(const char *s)
{
    short i;
    int j;
    i = j = 0;
    while (s[i])
        i++;
    return (size_t)(i + j);
}

size_t schar_gap_chain(const char *s)
{
    signed char i, j;
    size_t k;
    i = j = 0;
    k = 1;
    while (s[i])
        i++;
    return k + (size_t)(i + j);
}

size_t schar_add_chain(const char *s)
{
    signed char i = 0;
    int j;
    while (s[i])
        i++;
    i += j = 1;
    return (size_t)(i + j);
}

size_t size_zero(const char *s)
{
    size_t i = 0;
    while (s[i])
        i++;
    i--;
    return i;
}

size_t unsigned_zero(const char *s)
{
    unsigned i, k = 0;
    i = 0;
    for (; s[i]; i++)
        k++;
    i--;
    return k + i;
}

size_t long_five(const char *s)
{
    long i = 5;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t typedef_zero(const char *s)
{
    at_t i = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)i;
}

size_t narrow_on_the_way(const char *s)
{
    int i;
    signed char c;
    i = c = 0;
    while (s[i])
        i++;
    i--;
    return (size_t)(i + c);
}

size_t uchar_chain(const char *s)
{
    unsigned char i, j;
    size_t k = 0;
    for (i = j = 0; s[i]; i++)
        k++;
    return k + j;
}

size_t int_add_chain(const char *s)
{
    int i = 0, j;
    while (s[i])
        i++;
    i += j = 1;
    return (size_t)(i + j);
}

size_t schar_added(const char *s)
{
    signed char i = 0;
    i += 200;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t short_added(const char *s)
{
    short i = 0;
    i += 40000;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t schar_added_twice(const char *s)
{
    signed char i = 100;
    i += 100;
    while (s[i])
        i++;
    return (size_t)i;
}

size_t uchar_added(const char *s)
{
    unsigned char i = 0;
    i += 200;
    while (s[i])
        i++;
    return i;
}

size_t int_added(const char *s)
{
    int i = 0;
    i += 40000;
    while (s[i])
        i++;
    return (size_t)i;
}
"#;

/// `literal_lowered`, `call_lowered` and the `_added` ones start before
/// their pointer, or far behind it, whatever they are given: never called.
const SIGNS_MAIN: &str = r#"#include <stdio.h>
#include "signs.h"

static int never;

int main(void)
{
    const char text[] = "level one";
    printf("%zu %zu %zu %zu %zu\n", sum_lowered(text, 2, -1), local_lowered(text, 2), minus_lowered(text, 1), never ? literal_lowered(text) : 0,
           never ? call_lowered(text) : 0);
    printf("%zu %zu %zu %zu\n", param_lowered(text, 2), chain_lowered(text, 2, -1), mixed_lowered(text, 2), for_sum_lowered(text, 2, -1));
    printf("%zu %zu %zu %zu\n", schar_lowered(text), short_lowered(text), char_lowered(text), enum_lowered(text));
    printf("%zu %zu %zu %zu\n", schar_for_chain(text), short_chain(text), schar_gap_chain(text), schar_add_chain(text));
    printf("%zu %zu %zu %zu %zu %zu %zu\n", size_zero(text), unsigned_zero(text), long_five(text), typedef_zero(text), narrow_on_the_way(text),
           uchar_chain(text), int_add_chain(text));
    if (never)
        printf("%zu %zu %zu %zu %zu\n", schar_added(text), short_added(text), schar_added_twice(text), uchar_added(text), int_added(text));
    return 0;
}
"#;

/// What brings a function back (the statement right before the loop, the
/// value of an assignment chain: issue #121) counts no start that only
/// looks as if it could not be negative. The statement before the loop
/// must store integer literals only, to an index of `int` or wider: an
/// unsigned value may be a negative one made large (`base + from` for an
/// `int from`, an unsigned local, `off - 1`, `-1UL`, a function's
/// result, an unsigned parameter as the caller made it), and a `signed
/// char` or `short` index comes round below zero. A literal through a
/// chain counts for an unsigned index or one of `int` or wider, and so
/// does one added to the index (`signed char i = 0; i += 200;` starts at
/// -56: the second security review of PR #127).
#[test]
fn a_c_start_that_only_looks_nonnegative_brings_nothing_back() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "signs",
        &[
            ("signs.h", SIGNS_H),
            ("signs.c", SIGNS_C),
            ("main.c", SIGNS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "signs.c",
        &[
            ("sum_lowered", "char 포인터"),
            ("local_lowered", "char 포인터"),
            ("minus_lowered", "char 포인터"),
            ("literal_lowered", "char 포인터"),
            ("call_lowered", "char 포인터"),
            ("param_lowered", "char 포인터"),
            ("chain_lowered", "char 포인터"),
            ("mixed_lowered", "char 포인터"),
            ("for_sum_lowered", "char 포인터"),
            ("schar_lowered", "char 포인터"),
            ("short_lowered", "char 포인터"),
            ("char_lowered", "char 포인터"),
            ("enum_lowered", "char 포인터"),
            ("schar_for_chain", "char 포인터"),
            ("short_chain", "char 포인터"),
            ("schar_gap_chain", "char 포인터"),
            ("schar_add_chain", "char 포인터"),
            ("schar_added", "char 포인터"),
            ("short_added", "char 포인터"),
            ("schar_added_twice", "char 포인터"),
        ],
        &[
            "size_zero",
            "unsigned_zero",
            "long_five",
            "typedef_zero",
            "narrow_on_the_way",
            "uchar_chain",
            "int_add_chain",
            "uchar_added",
            "int_added",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for id in ["signs.c:sum_lowered", "signs.c:schar_for_chain"] {
        refused(&sample, dir.path(), id, "char 포인터");
    }
}

const WRAPS_H: &str = r#"#ifndef WRAPS_H
#define WRAPS_H
#include <stddef.h>
struct place {
    size_t at;
};
size_t wrap_sum(const char *s, size_t base, int from);
size_t wrap_local(const char *s, int from);
size_t wrap_zero(const char *s, int from);
size_t wrap_choice(const char *s, int from, int flag);
size_t wrap_minus(const char *s, size_t off);
size_t wrap_literal(const char *s);
size_t wrap_ones(const char *s);
size_t wrap_call(const char *s);
size_t wrap_added(const char *s, int from);
size_t wrap_param(const char *s, size_t at, int from);
size_t wrap_for_sum(const char *s, size_t base, int from);
size_t wrap_for_zero(const char *s, int from);
size_t wrap_for_local(const char *s, int from);
size_t wrap_negated(const char *s, size_t skip);
size_t wrap_flipped(const char *s, size_t skip);
size_t wrap_less(const char *s, size_t skip);
size_t wrap_back(const char *s, size_t back);
size_t wrap_overwritten(const char *s, size_t from);
size_t wrap_lowered(const char *s, size_t from);
size_t wrap_taken(const char *s, int from);
size_t wrap_twice(const char *s, size_t base, int from);
size_t wrap_added_local(const char *s, int from);
size_t wrap_added_to(const char *s, size_t base, int from);
size_t wrap_field(const char *s, const struct place *at);
size_t lost_length(const char *s, const char *prefix);
size_t lost_next(const char *s, size_t from);
size_t lost_sum(const char *s, unsigned a, unsigned b);
size_t kept_for(const char *s, size_t from);
size_t kept_for_cast(const char *s, unsigned from);
size_t kept_local(const char *s, size_t from);
size_t kept_added(const char *s, size_t from, unsigned more);
size_t kept_param(const char *s, size_t at, size_t more);
size_t kept_words(const char *s);
size_t kept_truth(const char *s, _Bool quoted);
size_t kept_truth_for(const char *s, _Bool quoted);
size_t kept_other(const char *s, size_t base, int from);
#endif
"#;

/// NUL loops whose index starts at an unsigned value a negative number may
/// have gone into (`wrap_`), at one that is right and cannot be told from
/// those (`lost_`), and at an unsigned parameter as it is, by itself or
/// through locals (`kept_`).
const WRAPS_C: &str = r#"#include <string.h>
#include "wraps.h"

static size_t last_space(const char *s)
{
    const char *at = strrchr(s, ' ');
    return at ? (size_t)(at - s) : (size_t)-1;
}

static void set_at(size_t *at, int from)
{
    *at = (size_t)from;
}

size_t wrap_sum(const char *s, size_t base, int from)
{
    size_t i = base + from;
    while (s[i])
        i++;
    return i;
}

size_t wrap_local(const char *s, int from)
{
    size_t k = (size_t)from;
    size_t i = k;
    while (s[i])
        i++;
    return i;
}

size_t wrap_zero(const char *s, int from)
{
    size_t i = (size_t)from + 0u;
    while (s[i])
        i++;
    return i;
}

size_t wrap_choice(const char *s, int from, int flag)
{
    size_t i = flag ? (size_t)from : 0;
    while (s[i])
        i++;
    return i;
}

size_t wrap_minus(const char *s, size_t off)
{
    size_t i = off - 1;
    while (s[i])
        i++;
    return i;
}

size_t wrap_literal(const char *s)
{
    size_t i = -1UL;
    while (s[i])
        i++;
    return i;
}

size_t wrap_ones(const char *s)
{
    unsigned i = ~0u;
    while (s[i])
        i++;
    return i;
}

size_t wrap_call(const char *s)
{
    size_t i = last_space(s);
    while (s[i])
        i++;
    return i;
}

size_t wrap_added(const char *s, int from)
{
    size_t i = 0;
    i += (size_t)from + 0u;
    while (s[i])
        i++;
    return i;
}

size_t wrap_param(const char *s, size_t at, int from)
{
    at += (size_t)from + 0u;
    while (s[at])
        at++;
    return at;
}

size_t wrap_for_sum(const char *s, size_t base, int from)
{
    size_t k = 0;
    for (size_t i = base + from; s[i]; i++)
        k++;
    return k;
}

size_t wrap_for_zero(const char *s, int from)
{
    size_t i, k = 0;
    for (i = (size_t)from + 0u; s[i]; i++)
        k++;
    return k;
}

size_t wrap_for_local(const char *s, int from)
{
    size_t b = (size_t)from;
    size_t k = 0;
    for (size_t i = b; s[i]; i++)
        k++;
    return k;
}

size_t wrap_negated(const char *s, size_t skip)
{
    size_t i = -skip;
    while (s[i])
        i++;
    return i;
}

size_t wrap_flipped(const char *s, size_t skip)
{
    size_t i = ~skip;
    while (s[i])
        i++;
    return i;
}

size_t wrap_less(const char *s, size_t skip)
{
    size_t i = 0;
    i += skip - 1;
    while (s[i])
        i++;
    return i;
}

size_t wrap_back(const char *s, size_t back)
{
    size_t i = 2;
    i = i - back;
    while (s[i])
        i++;
    return i;
}

size_t wrap_overwritten(const char *s, size_t from)
{
    size_t k = 0;
    from = from - 1;
    for (size_t i = from; s[i]; i++)
        k++;
    return k;
}

size_t wrap_lowered(const char *s, size_t from)
{
    size_t k = 0;
    from--;
    for (size_t i = from; s[i]; i++)
        k++;
    return k;
}

size_t wrap_taken(const char *s, int from)
{
    size_t b = 0;
    set_at(&b, from);
    size_t i = b;
    while (s[i])
        i++;
    return i;
}

size_t wrap_twice(const char *s, size_t base, int from)
{
    size_t a = base + from;
    size_t b = a;
    size_t c;
    size_t i;
    c = b;
    i = c;
    while (s[i])
        i++;
    return i;
}

size_t wrap_added_local(const char *s, int from)
{
    size_t b = (size_t)from;
    size_t i = 0;
    i += b;
    while (s[i])
        i++;
    return i;
}

size_t wrap_added_to(const char *s, size_t base, int from)
{
    size_t b = base;
    b += (size_t)from + 0u;
    size_t i = b;
    while (s[i])
        i++;
    return i;
}

size_t wrap_field(const char *s, const struct place *at)
{
    size_t i = at->at;
    while (s[i])
        i++;
    return i;
}

size_t lost_length(const char *s, const char *prefix)
{
    size_t i = strlen(prefix);
    while (s[i])
        i++;
    return i;
}

size_t lost_next(const char *s, size_t from)
{
    size_t i = from + 1;
    while (s[i])
        i++;
    return i;
}

size_t lost_sum(const char *s, unsigned a, unsigned b)
{
    unsigned i = a + b;
    while (s[i])
        i++;
    return i;
}

size_t kept_for(const char *s, size_t from)
{
    size_t k = 0;
    for (size_t i = from; s[i]; i++)
        k++;
    return k;
}

size_t kept_for_cast(const char *s, unsigned from)
{
    size_t i, k = 0;
    for (i = (size_t)from; s[i]; i++)
        k++;
    return k;
}

size_t kept_local(const char *s, size_t from)
{
    size_t b = from;
    size_t i = b;
    while (s[i])
        i++;
    return i;
}

size_t kept_added(const char *s, size_t from, unsigned more)
{
    size_t i = 1;
    i += from;
    i += more;
    while (s[i])
        i++;
    return i;
}

size_t kept_param(const char *s, size_t at, size_t more)
{
    at += more;
    while (s[at])
        at++;
    return at;
}

size_t kept_words(const char *s)
{
    size_t k = 0, from = 0, i;
    do {
        for (i = from; s[i]; i++)
            k++;
        from = i;
    } while (k == 1);
    return k;
}

size_t kept_truth(const char *s, _Bool quoted)
{
    size_t i = quoted;
    while (s[i])
        i++;
    return i;
}

size_t kept_truth_for(const char *s, _Bool quoted)
{
    size_t k = 0;
    for (size_t i = quoted; s[i]; i++)
        k++;
    return k;
}

size_t kept_other(const char *s, size_t base, int from)
{
    size_t b = base + from;
    size_t i = 0;
    while (s[i])
        i++;
    return i + b;
}
"#;

/// Every call is one C allows; the ones that start far behind the text
/// whatever they are given are never made.
const WRAPS_MAIN: &str = r#"#include <stdio.h>
#include "wraps.h"

/* Never set: the calls under it are for the profile build only. */
static int never;

int main(void)
{
    const char text[] = "level one";
    const struct place place = {2};
    printf("%zu %zu %zu %zu\n", wrap_sum(text, 2, -1), wrap_local(text, 2), wrap_zero(text, 2), wrap_choice(text, 2, 1));
    printf("%zu %zu %zu %zu\n", wrap_minus(text, 2), wrap_call(text), wrap_added(text, 2), wrap_param(text, 2, -1));
    printf("%zu %zu %zu %zu\n", wrap_for_sum(text, 2, -1), wrap_for_zero(text, 2), wrap_for_local(text, 2), wrap_negated(text, 0));
    printf("%zu %zu %zu %zu\n", wrap_flipped(text, ~(size_t)0), wrap_less(text, 2), wrap_back(text, 1), wrap_overwritten(text, 2));
    printf("%zu %zu %zu %zu\n", wrap_lowered(text, 2), wrap_taken(text, 2), wrap_twice(text, 2, -1), wrap_added_local(text, 2));
    printf("%zu %zu %zu %zu\n", wrap_added_to(text, 2, -1), wrap_field(text, &place), lost_length(text, "tw"), lost_next(text, 1));
    printf("%zu %zu %zu %zu\n", lost_sum(text, 1, 1), kept_for(text, 2), kept_for_cast(text, 2), kept_local(text, 2));
    printf("%zu %zu %zu %zu\n", kept_added(text, 1, 1), kept_param(text, 1, 1), kept_words(text), kept_truth(text, 1));
    printf("%zu %zu\n", kept_truth_for(text, 1), kept_other(text, 2, -1));
    if (never) {
        printf("%zu %zu\n", wrap_literal(text), wrap_ones(text));
    }
    return 0;
}
"#;

/// An unsigned type does not make the start of a NUL loop zero or above
/// (issue #121, both reviews of PR #119): in `size_t i = base + from` for
/// an `int from`, `(size_t)from` kept in a local, `off - 1`, `-1UL` or a
/// function's result, a negative number is a large one, `s[i]` lies before
/// the pointer, and the NUL the loop ends at may too. What starts one is a
/// literal, a truth value or an unsigned variable as it is, and the
/// variable has to hold nothing else anywhere in the body: a parameter as
/// the caller made it, or a local given such values only. Three right
/// shapes go with the wrong ones (`lost_`: a length just measured,
/// `from + 1`, the sum of two unsigned parameters), which the issue
/// measured and the docs name.
#[test]
fn a_c_unsigned_start_a_negative_went_into_is_no_start() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "wraps",
        &[
            ("wraps.h", WRAPS_H),
            ("wraps.c", WRAPS_C),
            ("main.c", WRAPS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "wraps.c",
        &[
            ("wrap_sum", "char 포인터"),
            ("wrap_local", "char 포인터"),
            ("wrap_zero", "char 포인터"),
            ("wrap_choice", "char 포인터"),
            ("wrap_minus", "char 포인터"),
            ("wrap_literal", "char 포인터"),
            ("wrap_ones", "char 포인터"),
            ("wrap_call", "char 포인터"),
            ("wrap_added", "char 포인터"),
            ("wrap_param", "char 포인터"),
            ("wrap_for_sum", "char 포인터"),
            ("wrap_for_zero", "char 포인터"),
            ("wrap_for_local", "char 포인터"),
            ("wrap_negated", "char 포인터"),
            ("wrap_flipped", "char 포인터"),
            ("wrap_less", "char 포인터"),
            ("wrap_back", "char 포인터"),
            ("wrap_overwritten", "char 포인터"),
            ("wrap_lowered", "char 포인터"),
            ("wrap_taken", "char 포인터"),
            ("wrap_twice", "char 포인터"),
            ("wrap_added_local", "char 포인터"),
            ("wrap_added_to", "char 포인터"),
            ("wrap_field", "char 포인터"),
            ("lost_length", "char 포인터"),
            ("lost_next", "char 포인터"),
            ("lost_sum", "char 포인터"),
        ],
        &[
            "kept_for",
            "kept_for_cast",
            "kept_local",
            "kept_added",
            "kept_param",
            "kept_words",
            "kept_truth",
            "kept_truth_for",
            "kept_other",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for id in ["wraps.c:wrap_sum", "wraps.c:wrap_for_local"] {
        refused(&sample, dir.path(), id, "char 포인터");
    }
}

const BOOLS_H: &str = r#"#ifndef BOOLS_H
#define BOOLS_H
#include <stdbool.h>
#include <stddef.h>
size_t quoted_step(const char *s, bool quoted);
size_t quoted_sum(const char *s, bool quoted);
size_t quoted_const(const char *s, const bool quoted);
size_t quoted_for(const char *s, bool quoted);
size_t quoted_cast(const char *s);
size_t quoted_added(const char *s, bool quoted);
size_t quoted_local(const char *s);
size_t quoted_int(const char *s, bool quoted);
size_t quoted_named(const char *s, bool quoted);
size_t quoted_back(const char *s, bool quoted);
#endif
"#;

/// Strings started one item on when a quote or a sign comes first, `bool`
/// being what `<stdbool.h>` makes it.
const BOOLS_C: &str = r#"#include "bools.h"

typedef bool flag_t;

/* clang has a (silent) remark on the empty array. */
struct tail {
    int n;
    char text[0];
};

size_t quoted_step(const char *s, bool quoted)
{
    size_t k = 0;
    s += quoted;
    while (*s) {
        s++;
        k++;
    }
    return k;
}

size_t quoted_sum(const char *s, bool quoted)
{
    const char *p = s + quoted;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t quoted_const(const char *s, const bool quoted)
{
    const char *p = s + quoted;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t quoted_for(const char *s, bool quoted)
{
    size_t i, k = 0;
    for (i = quoted; s[i]; i++)
        k++;
    return k;
}

size_t quoted_cast(const char *s)
{
    size_t i, k = 0;
    for (i = (bool)1; s[i]; i++)
        k++;
    return k;
}

size_t quoted_added(const char *s, bool quoted)
{
    size_t i = 0;
    i += quoted;
    while (s[i])
        i++;
    return i;
}

size_t quoted_local(const char *s)
{
    bool quoted = s[0] == '"';
    size_t i = quoted;
    while (s[i])
        i++;
    return i;
}

size_t quoted_int(const char *s, bool quoted)
{
    int i;
    size_t k = 0;
    for (i = quoted; s[i]; i++)
        k++;
    return k;
}

size_t quoted_named(const char *s, bool quoted)
{
    flag_t by = quoted;
    const char *p = s + by;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t quoted_back(const char *s, bool quoted)
{
    const char *p = s - quoted;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}
"#;

const OWN_H: &str = r#"#ifndef OWN_H
#define OWN_H
#include <stddef.h>
size_t own_sum(const char *s, int from);
size_t own_step(const char *s, int from);
size_t own_for(const char *s, int from);
size_t own_cast(const char *s);
#endif
"#;

/// The same where the program makes `bool` a type of its own, which holds
/// a negative number.
const OWN_C: &str = r#"#include "own.h"

typedef enum __attribute__((packed)) { below = -1, false, true } bool;

size_t own_sum(const char *s, int from)
{
    bool by = (bool)from;
    const char *p = s + by;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t own_step(const char *s, int from)
{
    bool by = (bool)from;
    const char *p = s;
    size_t k = 0;
    p += by;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t own_for(const char *s, int from)
{
    bool by = (bool)from;
    size_t k = 0;
    for (size_t i = by; s[i]; i++)
        k++;
    return k;
}

size_t own_cast(const char *s)
{
    size_t i, k = 0;
    for (i = (bool)200; s[i]; i++)
        k++;
    return k;
}
"#;

const BOOLS_MAIN: &str = r#"#include <stdio.h>
#include "bools.h"

int main(void)
{
    const char text[] = "\"quoted";
    printf("%zu %zu %zu %zu\n", quoted_step(text, true), quoted_sum(text, true), quoted_const(text, false), quoted_for(text, true));
    printf("%zu %zu %zu %zu\n", quoted_cast(text), quoted_added(text, true), quoted_local(text), quoted_int(text, true));
    printf("%zu %zu\n", quoted_named(text, true), quoted_back(text, false));
    return 0;
}
"#;

/// Every call is one C allows; `own_cast` starts far from the text
/// whatever it is given and is never called.
const OWN_MAIN: &str = r#"#include <stdio.h>
#include "own.h"

/* Never set: the call under it is for the profile build only. */
static int never;

int main(void)
{
    const char text[] = "'quoted";
    printf("%zu %zu %zu\n", own_sum(text, 1), own_step(text, 1), own_for(text, 1));
    if (never) {
        printf("%zu\n", own_cast(text));
    }
    return 0;
}
"#;

/// `bool` is `_Bool`, 0 or 1, where it is C's own (issue #121, the code
/// review of PR #127): clang writes `bool` for `_Bool` in C23, and with
/// `<stdbool.h>` once it has a remark to make on the file, so a pointer
/// moved by a `bool quoted` and an index started at one, or at a literal
/// cast to one, lost their evidence there. It is still no start for a
/// signed index, as no unsigned value is. A type the program itself names `bool` is written with the same
/// word and may hold a negative number (an enum), so it says nothing, and
/// another name for `bool` (`flag_t`), which clang shows no differently
/// from a name for that enum, is left out with it.
#[test]
fn a_c_bool_is_a_truth_value_only_when_it_is_cs_own() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("bools.h", BOOLS_H),
        ("bools.c", BOOLS_C),
        ("main.c", BOOLS_MAIN),
    ];
    let sample = probe_sample(dir.path(), "bools", &files);
    let c23 = probe_sample(&dir.path().join("c23"), "bools", &files);
    let build = std::fs::read_to_string(c23.join("sample.toml")).unwrap();
    assert!(build.contains("-std=c11"), "{build}");
    write(
        &c23.join("sample.toml"),
        &build.replace("-std=c11", "-std=c2x"),
    );
    let own = probe_sample(
        dir.path(),
        "own",
        &[("own.h", OWN_H), ("own.c", OWN_C), ("main.c", OWN_MAIN)],
    );
    let mut wrong = Vec::new();
    for sample in [&sample, &c23] {
        wrong.extend(not_as_expected(
            &suggest(sample, dir.path()),
            "bools.c",
            &[
                ("quoted_int", "char 포인터"),
                ("quoted_named", "char 포인터"),
                ("quoted_back", "char 포인터"),
            ],
            &[
                "quoted_step",
                "quoted_sum",
                "quoted_const",
                "quoted_for",
                "quoted_cast",
                "quoted_added",
                "quoted_local",
            ],
        ));
    }
    wrong.extend(not_as_expected(
        &suggest(&own, dir.path()),
        "own.c",
        &[
            ("own_sum", "char 포인터"),
            ("own_step", "char 포인터"),
            ("own_for", "char 포인터"),
            ("own_cast", "char 포인터"),
        ],
        &[],
    ));
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    for (sample, id) in [(&sample, "bools.c:quoted_back"), (&own, "own.c:own_sum")] {
        let out = rustport().arg("record").arg(sample).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
        refused(sample, dir.path(), id, "char 포인터");
    }
}

const HELD_FLAGS_H: &str = r#"#ifndef FLAGS_H
#define FLAGS_H
typedef enum __attribute__((packed)) { below = -1, no, yes } bool, *boolp, pair[2];
#endif
"#;

const HELD_H: &str = r#"#ifndef HELD_H
#define HELD_H
#include <stddef.h>
size_t held_sum(const char *s, int from);
size_t held_step(const char *s, int from);
size_t held_item(const char *s, int from);
size_t held_for(const char *s, int from);
size_t held_pair(const char *s, int from);
size_t held_typeof(const char *s, int from);
size_t held_field(const char *s, int from);
size_t held_through(const char *s, int from);
long held_cut(const int *p, int n);
size_t held_none(const char *s);
long held_all(const int *p, int n);
#endif
"#;

/// Strings started at a `bool` of the program's own that is read through a
/// pointer, an array, `typeof` and a field: clang writes its type as it
/// does C's there. `held_given` has the array type of the same declaration:
/// a parameter of a type that is a pointer (`boolp`) leaves the signature to
/// the model, and nothing is asked about `s` then.
const HELD_C: &str = r#"#include "flags.h"
#include "held.h"

struct holder {
    boolp at;
};

size_t held_sum(const char *s, int from)
{
    bool held = (bool)from;
    boolp by = &held;
    const char *p = s + *by;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t held_step(const char *s, int from)
{
    bool held = (bool)from;
    boolp by = &held;
    const char *p = s;
    size_t k = 0;
    p += *by;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t held_item(const char *s, int from)
{
    bool held = (bool)from;
    boolp by = &held;
    const char *p = s + by[0];
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t held_for(const char *s, int from)
{
    bool held = (bool)from;
    boolp by = &held;
    size_t k = 0;
    for (size_t i = *by; s[i]; i++)
        k++;
    return k;
}

size_t held_pair(const char *s, int from)
{
    pair by = {no, no};
    const char *p = s;
    size_t k = 0;
    by[1] = (bool)from;
    p += by[1];
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t held_typeof(const char *s, int from)
{
    bool held = (bool)from;
    boolp by = &held;
    __typeof__(*by) copy = *by;
    const char *p = s + copy;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t held_field(const char *s, int from)
{
    bool held = (bool)from;
    struct holder by = {&held};
    const char *p = s + *by.at;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

static size_t held_given(const char *s, pair by)
{
    const char *p = s + *by;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

size_t held_through(const char *s, int from)
{
    bool held = (bool)from;
    return held_given(s, &held);
}

long held_cut(const int *p, int n)
{
    long sum = 0;
    for (int i = 0; i < (bool)n; i++)
        sum += p[i];
    return sum;
}

size_t held_none(const char *s)
{
    size_t k = 0;
    while (*s) {
        s++;
        k++;
    }
    return k;
}

long held_all(const int *p, int n)
{
    long sum = 0;
    for (int i = 0; i < n; i++)
        sum += p[i];
    return sum;
}
"#;

/// `local_sum` names its own `bool` in its body.
const HELD_MAIN: &str = r#"#include <stdio.h>
#include "held.h"

size_t local_sum(const char *s, int from)
{
    typedef enum { below = -1, no, yes } bool, *boolp;
    bool held = (bool)from;
    boolp by = &held;
    const char *p = s + *by;
    size_t k = 0;
    while (*p) {
        p++;
        k++;
    }
    return k;
}

int main(void)
{
    const char text[] = "'quoted";
    const int numbers[3] = {1, 2, 3};
    printf("%zu %zu %zu %zu\n", held_sum(text, 1), held_step(text, 1), held_item(text, 1), held_for(text, 1));
    printf("%zu %zu %zu %zu\n", held_pair(text, 1), held_typeof(text, 1), held_field(text, 1), local_sum(text, 1));
    printf("%zu %ld %zu %ld\n", held_through(text, 1), held_cut(numbers, 3), held_none(text), held_all(numbers, 3));
    return 0;
}
"#;

/// A `bool` the program names itself is no truth value where it is read
/// through a pointer either (issue #193): clang shows the id of its
/// declaration only where the name was written, so `s + *by` for a `boolp
/// by` was taken to start at `s` or after it, and the string began one
/// before what the caller handed over when `*by` was -1. The file is asked
/// for a `typedef` of that name now, in a header it reads and in the
/// function itself too. A number cast to such a type, which may be as
/// small as a `char` (`held_cut`), is no count of the caller's. Functions
/// of the file that read no `bool` stay as they were.
#[test]
fn a_c_bool_of_the_program_read_through_a_pointer_is_no_truth_value() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "held",
        &[
            ("flags.h", HELD_FLAGS_H),
            ("held.h", HELD_H),
            ("held.c", HELD_C),
            ("main.c", HELD_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let mut wrong = not_as_expected(
        &report,
        "held.c",
        &[
            ("held_sum", "char 포인터"),
            ("held_step", "char 포인터"),
            ("held_item", "char 포인터"),
            ("held_for", "char 포인터"),
            ("held_pair", "char 포인터"),
            ("held_typeof", "char 포인터"),
            ("held_field", "char 포인터"),
            ("held_given", "char 포인터"),
            ("held_cut", "매개변수 n을"),
        ],
        &["held_none", "held_all"],
    );
    wrong.extend(not_as_expected(
        &report,
        "main.c",
        &[("local_sum", "char 포인터")],
        &[],
    ));
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    refused(&sample, dir.path(), "held.c:held_sum", "char 포인터");
}

/// A `%m` beside a year or a minute is a month (issue #121, the code
/// review of PR #119): `%Y`, `%y` and `%M` are no conversions of `printf`
/// (C23 has none, glibc prints them back as written), so a literal
/// holding one is a date format for `strftime` wherever it is kept (a
/// variable, a table at file scope, a macro in a struct, the program's
/// own wrapper), and the functions calling what sets `errno` are
/// candidates again. Text handed straight to `puts` or `fputs` is no
/// format either. What may still reach `printf` reads `errno` as before:
/// a `%m` beside `%d` or `%H` only, a date format with a `%%` in it (a
/// format of two passes: `strftime` leaves `%m` for `printf`), a `%Y`
/// that is a percent sign and a `Y` (`5%%YoY`), text kept in a variable
/// before it is printed, and a date format handed straight to what
/// prints formats (`printf`, `syslog`, a variadic function of the
/// program or a pointer to one, `vprintf`): glibc prints the `%Y` back
/// as written and `errno` at the `%m`.
#[test]
fn a_c_month_in_a_date_format_reads_no_errno() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "errm",
        &[
            ("errm.h", ERRM_H),
            ("errm.c", ERRM_C),
            ("main.c", ERRM_MAIN),
        ],
    );
    let main_with = |file: &str, report: &str| {
        let text = ERRM_MAIN
            .replace("/*FILE*/\n", file)
            .replace("/*REPORT*/\n", report);
        assert_ne!(text, ERRM_MAIN, "{file}{report}");
        text
    };
    let day = "    char day[32];\n    time_t t = 0;\n";
    let stamp = "static void stamp(char *out, size_t size, const char *fmt)\n{\n    time_t t = 0;\n    strftime(out, size, fmt, gmtime(&t));\n}\n";
    let mut wrong = Vec::new();
    for (file, report) in [
        // Kept in a variable.
        (
            "",
            format!(
                "{day}    const char *fmt = \"%Y-%m-%d\";\n    strftime(day, sizeof day, fmt, gmtime(&t));\n    puts(day);\n"
            ),
        ),
        // In a table at file scope, a two-digit year in the second.
        (
            "static const char *const DATE_FORMATS[] = {\"%Y-%m-%d\", \"%d/%m/%y\"};\n",
            format!(
                "{day}    strftime(day, sizeof day, DATE_FORMATS[argc > 3], gmtime(&t));\n    puts(day);\n"
            ),
        ),
        // Through the program's own wrapper.
        (
            stamp,
            "    char day[32];\n    stamp(day, sizeof day, \"%m/%d/%Y\");\n    puts(day);\n"
                .to_string(),
        ),
        // A macro in a struct.
        (
            "#define STAMP_FMT \"%Y%m%d-%H%M\"\nstruct style {\n    const char *fmt;\n    int utc;\n};\nstatic const struct style STYLE = {STAMP_FMT, 1};\n",
            format!("{day}    strftime(day, sizeof day, STYLE.fmt, gmtime(&t));\n    puts(day);\n"),
        ),
        // The minute is its only letter `printf` has no use for.
        (
            "",
            format!(
                "{day}    const char *fmt = \"%m-%d %H:%M\";\n    strftime(day, sizeof day, fmt, gmtime(&t));\n    puts(day);\n"
            ),
        ),
        // Text printed as it is.
        ("", "    puts(\"100%match\");\n".to_string()),
        ("", "    fputs(\"save 50% more\\n\", stdout);\n".to_string()),
        (
            "",
            "    puts(argc > 3 ? \"50% more\" : (\"100%match\"));\n".to_string(),
        ),
    ] {
        write(&sample.join("src/main.c"), &main_with(file, &report));
        let found = suggest(&sample, dir.path());
        for id in ["errm.c:root", "errm.c:parse_num", "errm.c:twice"] {
            let e = entry(&found, id);
            if e["reasons"] != json!([]) {
                wrong.push(format!("{id} stays in C: {e}\n{file}{report}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );

    // Still a read: nothing in the literal says it cannot reach `printf`.
    let in_main = "errno를 읽으므로(main.c:main의 문자열 리터럴에 있는 %m)";
    let in_file = "errno를 읽으므로(main.c의 문자열 리터럴에 있는 %m)";
    let mut missed = Vec::new();
    for (file, report, place) in [
        // A month and a day only, an hour only.
        (
            "",
            format!("{day}    const char *fmt = \"%m/%d\";\n    strftime(day, sizeof day, fmt, gmtime(&t));\n    puts(day);\n"),
            in_main,
        ),
        (
            "",
            format!("{day}    const char *fmt = \"%H: %m\";\n    strftime(day, sizeof day, fmt, gmtime(&t));\n    puts(day);\n"),
            in_main,
        ),
        // Two passes: `strftime` turns `%%m` into the `%m` `fprintf` prints.
        (
            "",
            format!("{day}    const char *two = \"%Y-%m-%d %%s: %%m\\n\";\n    strftime(day, sizeof day, two, gmtime(&t));\n    fprintf(stderr, day, \"root\");\n"),
            in_main,
        ),
        (
            "static const char *const TWO = \"%y%m%d %%m\\n\";\n",
            format!("{day}    strftime(day, sizeof day, TWO, gmtime(&t));\n    fprintf(stderr, day);\n"),
            in_file,
        ),
        // A percent sign and a `Y`: a format `printf` takes.
        (
            "",
            "    if (r != r)\n        printf(\"growth 5%%YoY: %m\\n\");\n".to_string(),
            in_main,
        ),
        // A date format handed straight to what prints formats: glibc
        // prints `%Y` back as written and `errno` at the `%m`.
        (
            "",
            "    if (r != r)\n        printf(\"%Y-%m-%d\\n\");\n".to_string(),
            in_main,
        ),
        (
            "",
            "    if (r != r)\n        fprintf(stderr, argc > 3 ? \"%d/%m/%y\\n\" : (\"%m-%d %H:%M\\n\"));\n".to_string(),
            in_main,
        ),
        (
            "",
            "    if (r != r)\n        syslog(LOG_ERR, \"%Y root: %m\");\n".to_string(),
            in_main,
        ),
        // The program's own variadic function, a pointer to one, and a
        // `va_list` printer.
        (
            "static void complain(const char *fmt, ...)\n{\n    va_list ap;\n    va_start(ap, fmt);\n    vfprintf(stderr, fmt, ap);\n    va_end(ap);\n}\n",
            "    if (r != r)\n        complain(\"%y%m%d root\\n\");\n".to_string(),
            in_main,
        ),
        (
            "",
            "    int (*out)(const char *, ...) = printf;\n    if (r != r)\n        out(\"%M: %m\\n\");\n".to_string(),
            in_main,
        ),
        (
            "static void say(int n, ...)\n{\n    va_list ap;\n    va_start(ap, n);\n    vprintf(\"%Y-%m-%d\\n\", ap);\n    va_end(ap);\n}\n",
            "    if (r != r)\n        say(1);\n".to_string(),
            "errno를 읽으므로(main.c:say의 문자열 리터럴에 있는 %m)",
        ),
        // Not `puts`: the same text as a format, and kept in a variable.
        (
            "",
            "    if (r != r)\n        printf(\"100%match\\n\");\n".to_string(),
            in_main,
        ),
        (
            "",
            "    const char *text = \"100%match\";\n    puts(text);\n".to_string(),
            in_main,
        ),
        // The stream of `fputs` is no text.
        (
            "",
            "    const char *fmt = argc > 3 ? \"%s\" : \"root: %m\\n\";\n    fputs(\"done\\n\", stdout);\n    if (r != r)\n        fprintf(stderr, fmt, \"x\");\n".to_string(),
            in_main,
        ),
    ] {
        write(&sample.join("src/main.c"), &main_with(file, &report));
        let found = suggest(&sample, dir.path());
        for id in ["errm.c:root", "errm.c:parse_num"] {
            if !reason_with(&found, id, "io", place) {
                missed.push(format!(
                    "{id} is not io: {}\n{file}{report}",
                    entry(&found, id)
                ));
            }
        }
    }
    assert!(
        missed.is_empty(),
        "{} missed:\n{}",
        missed.len(),
        missed.join("\n")
    );
}

/// A percent sign in a sentence is no date conversion (both reviews of
/// PR #127): `"100% yield: %m\n"` kept in a variable, in a table or
/// handed to the program's own wrapper reaches `printf`, which prints
/// `errno` at the `%m`. A blank, a quote, a star, a point or a length
/// between the `%` and the `Y`, `y` or `M` is nothing `strftime` reads,
/// so only its own flags and a width (`%-m`, `%04Y`) leave the literal a
/// date format. A sentence with none of them between (`"used 50%MB:
/// %m"`) still looks like one: a limit the docs name.
#[test]
fn a_c_percent_sign_in_a_sentence_is_no_date() {
    let dir = tempfile::tempdir().unwrap();
    let say = "static int say(const char *fmt)\n{\n    return printf(fmt);\n}\n";
    let day = "    char day[32];\n    time_t t = 0;\n";
    let padded = format!(
        "{day}    const char *fmt = \"%-m/%-d %04Y\";\n    strftime(day, sizeof day, fmt, gmtime(&t));\n    puts(day);\n"
    );
    let wrong = errno_reads_missed(
        dir.path(),
        &[
            (
                "",
                "    const char *fmt = \"100% yield: %m\\n\";\n    if (r != r)\n        fprintf(stderr, fmt);\n",
                "main",
            ),
            (
                say,
                "    if (r != r)\n        say(\"swap at 100% Memory: %m\\n\");\n",
                "main",
            ),
            (
                say,
                "    if (r != r)\n        say(\"grew 5%.Yet: %m\\n\");\n",
                "main",
            ),
        ],
        &[("", &padded)],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// What the program does with a literal in `main.c` of the `errm` sample
/// (`/*FILE*/` and `/*REPORT*/` of [`ERRM_MAIN`]), each shape in turn:
/// the shapes of `reads` where `root` or `parse_num` is no `io` naming
/// the place, and those of `none` where either is no candidate.
fn errno_reads_missed(
    dir: &Path,
    reads: &[(&str, &str, &str)],
    none: &[(&str, &str)],
) -> Vec<String> {
    let sample = probe_sample(
        dir,
        "errm",
        &[
            ("errm.h", ERRM_H),
            ("errm.c", ERRM_C),
            ("main.c", ERRM_MAIN),
        ],
    );
    let found = |file: &str, report: &str| {
        let text = ERRM_MAIN
            .replace("/*FILE*/\n", file)
            .replace("/*REPORT*/\n", report);
        assert_ne!(text, ERRM_MAIN, "{file}{report}");
        write(&sample.join("src/main.c"), &text);
        suggest(&sample, dir)
    };
    let mut wrong = Vec::new();
    for (file, report, place) in reads {
        let text = format!("errno를 읽으므로(main.c:{place}의 문자열 리터럴에 있는 %m)");
        let r = found(file, report);
        for id in ["errm.c:root", "errm.c:parse_num"] {
            if !reason_with(&r, id, "io", &text) {
                wrong.push(format!("{id} is not io: {}\n{file}{report}", entry(&r, id)));
            }
        }
    }
    for (file, report) in none {
        let r = found(file, report);
        for id in ["errm.c:root", "errm.c:parse_num"] {
            let e = entry(&r, id);
            if e["reasons"] != json!([]) {
                wrong.push(format!("{id} stays in C: {e}\n{file}{report}"));
            }
        }
    }
    wrong
}

/// A date format handed to what may print formats is printed, however the
/// call or the literal is written (issue #121): the date rule is for a
/// callee whose type shows a fixed list of arguments. One declared
/// without a prototype, one behind a pointer to a function `typedef`
/// (clang prints the `typedef`'s name, not its arguments) and one taking
/// a `va_list` may print it, and so may a variadic function given the
/// literal through `+ 0`, a comma, `?:` without its middle, a statement
/// expression, `_Generic`, `&..[0]` or a compound literal. A literal in
/// a call of its own inside the arguments is that call's.
#[test]
fn a_c_date_format_that_may_be_printed_reads_errno() {
    let dir = tempfile::tempdir().unwrap();
    let stamp = "static const char *stamp(char *out, size_t size, const char *fmt)\n{\n    time_t t = 0;\n    strftime(out, size, fmt, gmtime(&t));\n    return out;\n}\n";
    let wrong = errno_reads_missed(
        dir.path(),
        &[
            // The callee's type shows no argument list, or an open one.
            ("", "    ((int (*)())printf)(\"%Y-%m-%d\\n\");\n", "main"),
            (
                "static int say(fmt)\n    const char *fmt;\n{\n    return printf(fmt);\n}\n",
                "    say(\"%Y-%m-%d\\n\");\n",
                "main",
            ),
            (
                "typedef int printer(const char *, ...);\n",
                "    printer *out = printf;\n    out(\"%Y-%m-%d\\n\");\n",
                "main",
            ),
            (
                "typedef int printer(const char *, ...);\nstruct ops {\n    printer *log;\n};\n",
                "    struct ops ops = {printf};\n    ops.log(\"%Y-%m-%d\\n\");\n",
                "main",
            ),
            (
                "static void vsay(const char *fmt, va_list ap)\n{\n    vprintf(fmt, ap);\n}\nstatic void say(int n, ...)\n{\n    va_list ap;\n    va_start(ap, n);\n    vsay(\"%Y-%m-%d\\n\", ap);\n    va_end(ap);\n}\n",
                "    say(1);\n",
                "say",
            ),
            // The callee in parentheses, through `*`, chosen, cast.
            ("", "    (printf)(\"%Y-%m-%d\\n\");\n", "main"),
            ("", "    (*printf)(\"%Y-%m-%d\\n\");\n", "main"),
            (
                "static int quiet(const char *fmt, ...)\n{\n    return fmt == NULL;\n}\n",
                "    (argc > 3 ? quiet : printf)(\"%Y-%m-%d\\n\");\n",
                "main",
            ),
            (
                "",
                "    void *any = (void *)printf;\n    ((int (*)(const char *, ...))any)(\"%Y-%m-%d\\n\");\n",
                "main",
            ),
            // The literal inside an expression.
            ("", "    printf(\"%Y-%m-%d\\n\" + 0);\n", "main"),
            ("", "    printf((v++, \"%Y-%m-%d\\n\"));\n", "main"),
            (
                "",
                "    const char *fmt = argc > 3 ? \"x\" : NULL;\n    printf(fmt ?: \"%Y-%m-%d\\n\");\n",
                "main",
            ),
            ("", "    printf(({ v++; \"%Y-%m-%d\\n\"; }));\n", "main"),
            (
                "",
                "    printf(_Generic(v, int: \"%Y-%m-%d\\n\", default: \"x\"));\n",
                "main",
            ),
            ("", "    printf(&\"%Y-%m-%d\\n\"[0]);\n", "main"),
            ("", "    printf((const char[]){\"%Y-%m-%d\\n\"});\n", "main"),
        ],
        &[
            // A fixed list of arguments, by name and through a pointer.
            (
                stamp,
                "    char day[32];\n    const char *(*fill)(char *, size_t, const char *) = stamp;\n    puts(fill(day, sizeof day, \"%Y-%m-%d\"));\n",
            ),
            // Inside the arguments of `printf`, but another call's.
            (
                stamp,
                "    char day[32];\n    printf(\"%s\\n\", stamp(day, sizeof day, \"%Y-%m-%d\"));\n",
            ),
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// A callee whose type clang writes as `typeof (printf) *` shows no list
/// of arguments (the security review of PR #127): the parentheses are
/// `typeof`'s own. A local, a file-scope one and a field may all print
/// the date format they are handed. One with a list, through `typeof` of
/// a pointer (clang resolves it) or written out, is read by its list. A
/// cast in the `typeof`'s own expression shows a list that is not the
/// callee's (the second security review of PR #127), and a function that
/// takes a `typeof (printf) *` may print through it.
#[test]
fn a_c_callee_behind_a_typeof_may_print_a_date_format() {
    let dir = tempfile::tempdir().unwrap();
    let stamp = "static const char *stamp(char *out, size_t size, const char *fmt)\n{\n    time_t t = 0;\n    strftime(out, size, fmt, gmtime(&t));\n    return out;\n}\n";
    let wrong = errno_reads_missed(
        dir.path(),
        &[
            (
                "",
                "    __typeof__(printf) *say = printf;\n    say(\"%Y-%m-%d\\n\");\n",
                "main",
            ),
            (
                "static __typeof__(printf) *real_printf = printf;\n",
                "    real_printf(\"%Y-%m-%d\\n\");\n",
                "main",
            ),
            (
                "struct ops {\n    __typeof__(printf) *log;\n};\n",
                "    struct ops ops = {printf};\n    ops.log(\"%Y-%m-%d\\n\");\n",
                "main",
            ),
            // The `(*)(` of a cast inside the `typeof`.
            (
                "struct ops {\n    int (*log)(const char *, ...);\n};\nstatic struct ops OPS = {printf};\nstatic struct ops *pick(int n)\n{\n    return n ? &OPS : NULL;\n}\n",
                "    __typeof__(*((struct ops *(*)(int))pick)(1)->log) *say = printf;\n    say(\"%Y-%m-%d\\n\");\n",
                "main",
            ),
            (
                "static void apply(__typeof__(printf) *say, const char *fmt)\n{\n    say(fmt);\n}\n",
                "    apply(printf, \"%Y-%m-%d\\n\");\n",
                "main",
            ),
        ],
        &[(
            stamp,
            "    char day[32];\n    __typeof__(&stamp) fill = stamp;\n    puts(fill(day, sizeof day, \"%Y-%m-%d\"));\n",
        )],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The functions known by name to read `%m` another way or to print text
/// as it is are the library's (the security review of PR #127): under
/// such a name the program's own function may print the literal as a
/// format. And the text of an `assert` is no format (the code review of
/// PR #127): glibc hands `"v % m == 0"` to `__assert_fail`, which prints
/// it as it is.
#[test]
fn a_c_text_function_of_the_program_may_print_a_format() {
    let dir = tempfile::tempdir().unwrap();
    let mut wrong = errno_reads_missed(
        dir.path(),
        &[(
            "static int strptime(const char *fmt)\n{\n    return printf(fmt);\n}\n",
            "    if (r != r)\n        strptime(\"root: %m\\n\");\n",
            "main",
        )],
        &[
            (
                "#include <assert.h>\n",
                "    int m = 4;\n    assert(v % m == 0);\n",
            ),
            ("", "    puts(\"root: %m\");\n"),
        ],
    );
    // `puts` and `fputs` of its own: `<stdio.h>` declares others.
    for (name, more) in [("puts", ""), ("fputs", ", int level")] {
        let sample = probe_sample(
            dir.path(),
            "errm",
            &[(
                "main.c",
                &format!(
                    "#include \"errm.h\"\n\nint printf(const char *, ...);\n\nstatic int {name}(const char *fmt{more})\n{{\n    return printf(fmt);\n}}\n\nint main(void)\n{{\n    double r = root(4.0);\n    if (r != r)\n        {name}(\"root: %m\\n\"{});\n    return parse_num(\"12\") != 12;\n}}\n",
                    if more.is_empty() { "" } else { ", 1" }
                ),
            )],
        );
        let report = suggest(&sample, dir.path());
        for id in ["errm.c:root", "errm.c:parse_num"] {
            if !reason_with(&report, id, "io", "main.c:main의 문자열 리터럴에 있는 %m") {
                wrong.push(format!("{id} is not io ({name}): {}", entry(&report, id)));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// glibc prints `errno` at a `%m` behind the length modifiers `Z` (its
/// old name of `z`) and `wN`, `wfN` (C23) too (issue #121; glibc 2.41,
/// run). Those of another conversion are none, `%w` alone is a weekday,
/// and a `%m` that comes after a `%Z` is a `%m` of its own, as before.
#[test]
fn a_c_errno_behind_a_z_or_a_bit_width_is_a_read() {
    let dir = tempfile::tempdir().unwrap();
    let wrong = errno_reads_missed(
        dir.path(),
        &[
            (
                "",
                "    if (r != r)\n        fprintf(stderr, \"root: %Zm\\n\");\n",
                "main",
            ),
            (
                "",
                "    const char *fmt = \"root: %w8m\\n\";\n    if (r != r)\n        fprintf(stderr, fmt);\n",
                "main",
            ),
            (
                "",
                "    if (r != r)\n        syslog(LOG_ERR, \"root: %-20wf64m\");\n",
                "main",
            ),
            (
                "",
                "    char day[32];\n    time_t t = 0;\n    const char *fmt = \"%Z%m\";\n    strftime(day, sizeof day, fmt, gmtime(&t));\n    puts(day);\n",
                "main",
            ),
        ],
        &[
            ("", "    printf(\"%Zu m\\n\", sizeof v);\n"),
            ("", "    printf(\"%w8d m\\n\", v);\n"),
            (
                "",
                "    char day[32];\n    time_t t = 0;\n    const char *fmt = \"%wm\";\n    strftime(day, sizeof day, fmt, gmtime(&t));\n    puts(day);\n",
            ),
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Functions per file in the shapes below. clang's tree is about 50 KB a
/// function here, and a file of 2000 is past the C frontend's 48 MB cap
/// on it (refused, as it should be): the n functions are spread over
/// files of 250, and what grows with n is the project-wide part (calls
/// resolved across files, structs merged, every boundary read).
const PER_FILE: usize = 250;

const FLAGS_H: &str = r#"#ifndef FLAGS_H
#define FLAGS_H
#include <stddef.h>
size_t flag_len(const char *s, size_t maxlen);
size_t flag_and(const char *s, size_t maxlen);
size_t flag_choice(const char *s, size_t maxlen);
size_t flag_field(const char *s, size_t maxlen);
size_t flag_pointer(const char *s, size_t maxlen);
size_t flag_part(const char *s, size_t maxlen);
size_t flag_call(const char *s, size_t maxlen);
size_t flag_array(const char *s, size_t maxlen);
size_t flag_local(const char *s, size_t maxlen);
size_t flag_for(const char *s, size_t maxlen);
size_t flag_while(const char *s, size_t maxlen);
size_t flag_break(const char *s, size_t maxlen);
size_t flag_inner_continue(const char *s, size_t maxlen);
size_t flag_switch(const char *s, size_t maxlen);
size_t flag_switch_break(const char *s, size_t maxlen, int mode);
size_t flag_count(const char *s, size_t maxlen);
size_t flag_room(const char *s, size_t n);
void min_max(const int *v, size_t n, int *lo, int *hi);
long sum_from_skip(const int *v, size_t n, size_t skip);
long sum_mode(const int *v, size_t n, int mode);
long sum_masked(const int *v, size_t n);
int count_bits(const unsigned char *p, size_t n);
int count_bits_old(const unsigned char *p, size_t n);
int count_words(const char *s, size_t n);
long sum_switch(const int *v, size_t n, int mode);
long sum_local(const int *v, size_t n, size_t skip);
long sum_after(const int *v, size_t n, int mode);
long sum_part(const int *v, size_t n, int mode);
#endif
"#;

/// `strnlen` without its `break`, the flag that ends the reading kept in
/// every place C keeps one: these stop at a NUL before `maxlen`, so a
/// caller may give a `maxlen` larger than the buffer. Then loops whose
/// items lie under conditions that no turn changes for the next, or that
/// reach each item before any such condition.
const FLAGS_C: &str = r#"#include "flags.h"

struct state {
    int done;
    int turns;
};

static const int MASK[4] = {1, 0, 1, 1};

static void mark(int *flag)
{
    *flag = 1;
}

size_t flag_len(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    return len;
}

size_t flag_and(const char *s, size_t maxlen)
{
    size_t len = 0;
    int more = 1;
    for (size_t i = 0; i < maxlen; i++) {
        if (more && s[i] != 0)
            len++;
        else
            more = 0;
    }
    return len;
}

size_t flag_choice(const char *s, size_t maxlen)
{
    size_t len = 0;
    int more = 1;
    for (size_t i = 0; i < maxlen; i++) {
        more = more ? s[i] != 0 : 0;
        len += (size_t)more;
    }
    return len;
}

size_t flag_field(const char *s, size_t maxlen)
{
    struct state st = {0, 0};
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!st.done) {
            if (s[i] == 0)
                st.done = 1;
            else
                len++;
        }
    return len;
}

size_t flag_pointer(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    int *flag = &done;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    return len;
}

size_t flag_part(const char *s, size_t maxlen)
{
    struct state st = {0, 0};
    int *flag = &st.done;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!st.done) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    return len;
}

size_t flag_call(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    int *flag = &done;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                mark(flag);
            else
                len++;
        }
    return len;
}

size_t flag_array(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done[1] = {0};
    for (size_t i = 0; i < maxlen; i++)
        if (!done[0]) {
            if (s[i] == 0)
                mark(done);
            else
                len++;
        }
    return len;
}

size_t flag_local(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++) {
        int more = !done;
        const int go = more;
        if (go) {
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    }
    return len;
}

size_t flag_for(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++)
        for (int j = done; j < 1; j++) {
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    return len;
}

size_t flag_while(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++) {
        size_t before = len;
        while (!done && len == before) {
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    }
    return len;
}

size_t flag_break(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++)
        for (int j = 0; j < 1; j++) {
            if (done)
                break;
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    return len;
}

size_t flag_inner_continue(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++) {
        int j = 0;
        do {
            if (done)
                continue;
            if (s[i] == 0)
                done = 1;
            else
                len++;
        } while (j++ < 0);
    }
    return len;
}

size_t flag_switch(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++) {
        switch (done) {
        case 0:
            if (s[i] == 0)
                done = 1;
            else
                len++;
            break;
        default:
            break;
        }
    }
    return len;
}

size_t flag_switch_break(const char *s, size_t maxlen, int mode)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++) {
        switch (mode) {
        default:
            if (done)
                break;
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    }
    return len;
}

size_t flag_count(const char *s, size_t maxlen)
{
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (len == i && s[i] != 0)
            len++;
    return len;
}

size_t flag_room(const char *s, size_t n)
{
    char head[4] = {0};
    size_t used = 0;
    for (size_t i = 0; i < n; i++)
        if (used < sizeof head)
            head[used++] = s[i];
    return used + (head[0] == ' ');
}

void min_max(const int *v, size_t n, int *lo, int *hi)
{
    int a = 0, b = 0;
    for (size_t i = 0; i < n; i++) {
        if (i == 0 || v[i] < a)
            a = v[i];
        if (i == 0 || v[i] > b)
            b = v[i];
    }
    *lo = a;
    *hi = b;
}

long sum_from_skip(const int *v, size_t n, size_t skip)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        if (i >= skip)
            sum += v[i];
    return sum;
}

long sum_mode(const int *v, size_t n, int mode)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++) {
        if (mode)
            sum += v[i];
        else
            sum -= v[i];
    }
    return sum;
}

long sum_masked(const int *v, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        sum += MASK[i & 3] ? v[i] : 0;
    return sum;
}

int count_bits(const unsigned char *p, size_t n)
{
    int k = 0;
    for (size_t i = 0; i < n; i++)
        for (int b = 0; b < 8; b++)
            k += (p[i] >> b) & 1;
    return k;
}

int count_bits_old(const unsigned char *p, size_t n)
{
    size_t i;
    int b, k = 0;
    for (i = 0; i < n; i++)
        for (b = 0; b < 8; b++)
            k += (p[i] >> b) & 1;
    return k;
}

int count_words(const char *s, size_t n)
{
    int in_word = 0, k = 0;
    for (size_t i = 0; i < n; i++) {
        char c = s[i];
        if (c == ' ')
            in_word = 0;
        else if (!in_word) {
            in_word = 1;
            k++;
        }
    }
    return k;
}

long sum_switch(const int *v, size_t n, int mode)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++) {
        switch (mode) {
        case 0:
            sum++;
            break;
        case 1:
            sum += v[i];
            break;
        default:
            sum -= v[i];
        }
    }
    return sum;
}

long sum_local(const int *v, size_t n, size_t skip)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++) {
        int past = i >= skip;
        if (past)
            sum += v[i];
    }
    return sum;
}

long sum_after(const int *v, size_t n, int mode)
{
    long sum = 0;
    int left = 3;
    for (size_t i = 0; i < n; i++) {
        for (int j = 0; j < 2; j++) {
            if (left == 0)
                break;
            left--;
        }
        if (mode)
            sum += v[i];
    }
    return sum + left;
}

long sum_part(const int *v, size_t n, int mode)
{
    struct state st = {0, 0};
    int *turns = &st.turns;
    long sum = 0;
    for (size_t i = 0; i < n; i++) {
        if (mode)
            sum += v[i];
        (*turns)++;
    }
    return sum + st.turns;
}
"#;

/// Every call is one C allows: the flags end the reading at the NUL, long
/// before `maxlen`.
const FLAGS_MAIN: &str = r#"#include <stdio.h>
#include "flags.h"

int main(void)
{
    const char text[] = "two words";
    const int v[4] = {3, -1, 4, 1};
    int lo, hi;
    printf("%zu %zu %zu %zu %zu %zu\n", flag_len(text, 99), flag_and(text, 99), flag_choice(text, 99), flag_field(text, 99),
           flag_pointer(text, 99), flag_part(text, 99));
    printf("%zu %zu %zu %zu %zu %zu\n", flag_call(text, 99), flag_array(text, 99), flag_local(text, 99), flag_for(text, 99),
           flag_while(text, 99), flag_break(text, 99));
    printf("%zu %zu %zu %zu %zu\n", flag_inner_continue(text, 99), flag_switch(text, 99), flag_switch_break(text, 99, 1), flag_count(text, 99),
           flag_room(text, 99));
    min_max(v, 4, &lo, &hi);
    printf("%d %d %ld %ld %ld %d %d %d\n", lo, hi, sum_from_skip(v, 4, 1), sum_mode(v, 4, 1), sum_masked(v, 4),
           count_bits((const unsigned char *)text, 9), count_bits_old((const unsigned char *)text, 9), count_words(text, 9));
    printf("%ld %ld %ld %ld\n", sum_switch(v, 4, 1), sum_local(v, 4, 2), sum_after(v, 4, 1), sum_part(v, 4, 1));
    return 0;
}
"#;

/// An item a bounded loop reaches under a condition shows the n-th one
/// only when no turn decides it for the next (issue #113, Argus's
/// `flag_len` on PR #102's third review): with a flag set at the NUL the
/// loop runs to `maxlen` and stops reading long before, as the `break` it
/// stands for does, and the bind would make a slice of `maxlen` items.
/// The flag may be a variable, a field, an array, a store through its
/// address or by a function handed it, a count, a local or a start taken
/// from it, and it may stand in a condition around the item or in one
/// around a `break` or a `continue` before it. A condition on the index,
/// on what the function came with or on a table (blockpack's `minmax`:
/// `i == 0 || v[i] < a`), an inner loop started anew every turn and a flag
/// read after the item take nothing away.
#[test]
fn a_c_item_under_a_flag_the_loop_sets_is_no_length() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "flags",
        &[
            ("flags.h", FLAGS_H),
            ("flags.c", FLAGS_C),
            ("main.c", FLAGS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "flags.c",
        &[
            ("flag_len", "매개변수 maxlen을"),
            ("flag_and", "매개변수 maxlen을"),
            ("flag_choice", "매개변수 maxlen을"),
            ("flag_field", "매개변수 maxlen을"),
            ("flag_pointer", "매개변수 maxlen을"),
            ("flag_part", "매개변수 maxlen을"),
            ("flag_call", "매개변수 maxlen을"),
            ("flag_array", "매개변수 maxlen을"),
            ("flag_local", "매개변수 maxlen을"),
            ("flag_for", "매개변수 maxlen을"),
            ("flag_while", "매개변수 maxlen을"),
            ("flag_break", "매개변수 maxlen을"),
            ("flag_inner_continue", "매개변수 maxlen을"),
            ("flag_switch", "매개변수 maxlen을"),
            ("flag_switch_break", "매개변수 maxlen을"),
            ("flag_count", "매개변수 maxlen을"),
            ("flag_room", "매개변수 n을"),
        ],
        &[
            "min_max",
            "sum_from_skip",
            "sum_mode",
            "sum_masked",
            "count_bits",
            "count_bits_old",
            "count_words",
            "sum_switch",
            "sum_local",
            "sum_after",
            "sum_part",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("flags.c:flag_len", "매개변수 maxlen을"),
        ("flags.c:flag_room", "매개변수 n을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const TURNS_H: &str = r#"#ifndef TURNS_H
#define TURNS_H
#include <stddef.h>
long sum_pos(const int *p, size_t n);
long sum_past(const int *p, size_t n, size_t skip);
int count_kept(const char *s);
int count_kept_walk(const char *s);
int count_kept_read(const char *s);
int count_kept_do(const char *s);
size_t len_with_rests(const char *s, int rests);
long sum_while_skip(const int *p, size_t n, int rests);
long sum_body_step(const int *p, size_t n, int rests);
long sum_down_skip(const int *p, size_t n);
long sum_down_for(const int *p, size_t n);
size_t flag_skip(const char *s, size_t maxlen);
size_t flag_skip_later(const char *s, size_t maxlen, int mode);
int count_words(const char *s);
int find_kept(const char *s, char c);
#endif
"#;

/// Loops a `continue` takes the rest of a turn from: those it cannot make
/// reach less (a step in the `for`, a walk to a NUL), then those it can.
const TURNS_C: &str = r#"#include "turns.h"

long sum_pos(const int *p, size_t n)
{
    long s = 0;
    for (size_t i = 0; i < n; i++) {
        if (p[i] < 0)
            continue;
        s += p[i];
    }
    return s;
}

long sum_past(const int *p, size_t n, size_t skip)
{
    long s = 0;
    for (size_t i = 0; i < n; i++) {
        if (i < skip)
            continue;
        s += p[i];
    }
    return s;
}

int count_kept(const char *s)
{
    int k = 0;
    for (int i = 0; s[i]; i++) {
        if (s[i] == ' ')
            continue;
        k++;
    }
    return k;
}

int count_kept_walk(const char *s)
{
    int k = 0;
    while (*s) {
        char c = *s;
        s++;
        if (c == ' ')
            continue;
        k++;
    }
    return k;
}

int count_kept_read(const char *s)
{
    int k = 0;
    char c;
    while ((c = *s++) != '\0') {
        if (c == ' ')
            continue;
        k++;
    }
    return k;
}

int count_kept_do(const char *s)
{
    int k = 0;
    int i = 0;
    if (!s[0])
        return 0;
    do {
        i++;
        if (s[i] == ' ')
            continue;
        k++;
    } while (s[i]);
    return k;
}

size_t len_with_rests(const char *s, int rests)
{
    size_t i = 0;
    while (s[i]) {
        if (rests > 0) {
            rests--;
            continue;
        }
        i++;
    }
    return i;
}

long sum_while_skip(const int *p, size_t n, int rests)
{
    long s = 0;
    size_t i = 0;
    while (i < n) {
        if (rests > 0) {
            rests--;
            continue;
        }
        s += p[i];
        i++;
    }
    return s;
}

long sum_body_step(const int *p, size_t n, int rests)
{
    long s = 0;
    for (size_t i = 0; i < n;) {
        s += p[i];
        if (rests > 0) {
            rests--;
            continue;
        }
        i++;
    }
    return s;
}

long sum_down_skip(const int *p, size_t n)
{
    long s = 0;
    while (n--) {
        if (n & 1)
            continue;
        s += *p++;
    }
    return s;
}

long sum_down_for(const int *p, size_t n)
{
    long s = 0;
    for (; n--; p++) {
        if (*p < 0)
            continue;
        s += *p;
    }
    return s;
}

size_t flag_skip(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done)
            continue;
        if (s[i] == 0)
            done = 1;
        else
            len++;
    }
    return len;
}

size_t flag_skip_later(const char *s, size_t maxlen, int mode)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++) {
        for (int j = 0; j < 2; j++) {
            if (done)
                break;
            if (mode)
                continue;
            len += 2;
        }
        if (done)
            continue;
        if (mode)
            continue;
        if (s[i] == 0)
            done = 1;
    }
    return len;
}

int count_words(const char *s)
{
    int k = 0;
    while (*s) {
        if (*s == ' ') {
            s++;
            continue;
        }
        k += s[1] == ' ' || s[1] == 0;
        s++;
    }
    return k;
}

int find_kept(const char *s, char c)
{
    for (int i = 0; s[i]; i++) {
        if (s[i] == ' ')
            continue;
        if (s[i] == c)
            return i;
    }
    return -1;
}
"#;

/// Every call is one C allows: `flag_skip` stops at the NUL, long before
/// its `maxlen`.
const TURNS_MAIN: &str = r#"#include <stdio.h>
#include "turns.h"

int main(void)
{
    const char text[] = "two  words";
    const int v[4] = {3, -1, 4, 1};
    printf("%ld %ld %d %d %d %d %zu\n", sum_pos(v, 4), sum_past(v, 4, 1), count_kept(text), count_kept_walk(text), count_kept_read(text),
           count_kept_do(text), len_with_rests(text, 2));
    printf("%ld %ld %ld %ld\n", sum_while_skip(v, 4, 1), sum_body_step(v, 4, 1), sum_down_skip(v, 4), sum_down_for(v, 4));
    printf("%zu %zu %d %d\n", flag_skip(text, 99), flag_skip_later(text, 9, 0), count_words(text), find_kept(text, 'w'));
    return 0;
}
"#;

/// A `continue` ends no loop (issue #113, Momus on PR #102's third
/// review: `sum_pos` skips the negative items and lost its length). The
/// evidence stays where the `continue` cannot make C reach less: a loop to
/// a NUL, whose item moves by one or stays, and a bound whose index the
/// `for` loop's step moves. It goes where the `continue` skips the step
/// itself (an index stepped in the body, a pointer stepped beside a count
/// going down) and, in a bounded loop, for the items after a `continue`
/// under a flag the loop sets. `count_words` steps its pointer in two
/// places, once on each way through a turn, and the pointer of
/// `sum_down_for` is stepped where no `continue` skips it. A `return` still
/// ends a loop early.
#[test]
fn a_c_continue_takes_no_evidence_it_cannot_shorten() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "turns",
        &[
            ("turns.h", TURNS_H),
            ("turns.c", TURNS_C),
            ("main.c", TURNS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "turns.c",
        &[
            ("sum_while_skip", "매개변수 n을"),
            ("sum_body_step", "매개변수 n을"),
            ("sum_down_skip", "매개변수 n을"),
            ("flag_skip", "매개변수 maxlen을"),
            ("flag_skip_later", "매개변수 maxlen을"),
            ("find_kept", "char 포인터"),
        ],
        &[
            "sum_pos",
            "sum_past",
            "count_kept",
            "count_kept_walk",
            "count_kept_read",
            "count_kept_do",
            "len_with_rests",
            "sum_down_for",
            "count_words",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("turns.c:flag_skip", "매개변수 maxlen을"),
        ("turns.c:sum_down_skip", "매개변수 n을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const MARKS_H: &str = r#"#ifndef MARKS_H
#define MARKS_H
#include <stddef.h>
size_t arrow_skip(const char *s, size_t maxlen);
size_t arrow_if(const char *s, size_t maxlen);
size_t star_skip(const char *s, size_t maxlen);
size_t star_if(const char *s, size_t maxlen);
size_t item_skip(const char *s, size_t maxlen);
size_t item_if(const char *s, size_t maxlen);
size_t seen_skip(const char *s, size_t maxlen);
size_t other_skip(const char *s, size_t maxlen);
size_t array_skip(const char *s, size_t maxlen);
size_t field_skip(const char *s, size_t maxlen);
int last_of(const int *v, size_t n, int mode);
long sum_beside(const int *v, size_t n, int mode);
long sum_through(const int *v, size_t n, int mode);
#endif
"#;

/// `strnlen` without its `break` again, the flag set or read where a
/// pointer leads: in a field of what it points to however the C writes it,
/// or under another name. Then conditions a store through a pointer does
/// not change.
const MARKS_C: &str = r#"#include "marks.h"

struct part {
    int done;
};

struct state {
    struct part part;
    int turns;
};

struct ref {
    int *flag;
};

size_t arrow_skip(const char *s, size_t maxlen)
{
    struct state st = {{0}, 0};
    struct state *at = &st;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (st.part.done)
            continue;
        if (s[i] == 0)
            at->part.done = 1;
        else
            len++;
    }
    return len;
}

size_t arrow_if(const char *s, size_t maxlen)
{
    struct state st = {{0}, 0};
    struct state *at = &st;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (!st.part.done) {
            if (s[i] == 0)
                at->part.done = 1;
            else
                len++;
        }
    }
    return len;
}

size_t star_skip(const char *s, size_t maxlen)
{
    struct state st = {{0}, 0};
    struct part *q = &st.part;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (st.part.done)
            continue;
        if (s[i] == 0)
            (*q).done = 1;
        else
            len++;
    }
    return len;
}

size_t star_if(const char *s, size_t maxlen)
{
    struct state st = {{0}, 0};
    struct part *q = &st.part;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (!st.part.done) {
            if (s[i] == 0)
                (*q).done = 1;
            else
                len++;
        }
    }
    return len;
}

size_t item_skip(const char *s, size_t maxlen)
{
    struct state st = {{0}, 0};
    struct part *q = &st.part;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (st.part.done)
            continue;
        if (s[i] == 0)
            q[0].done = 1;
        else
            len++;
    }
    return len;
}

size_t item_if(const char *s, size_t maxlen)
{
    struct state st = {{0}, 0};
    struct part *q = &st.part;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (!st.part.done) {
            if (s[i] == 0)
                q[0].done = 1;
            else
                len++;
        }
    }
    return len;
}

size_t seen_skip(const char *s, size_t maxlen)
{
    struct state st = {{0}, 0};
    const struct state *at = &st;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (at->part.done)
            continue;
        if (s[i] == 0)
            st.part.done = 1;
        else
            len++;
    }
    return len;
}

size_t other_skip(const char *s, size_t maxlen)
{
    int done = 0;
    int *flag = &done;
    int *other = flag;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (*flag)
            continue;
        if (s[i] == 0)
            *other = 1;
        else
            len++;
    }
    return len;
}

size_t array_skip(const char *s, size_t maxlen)
{
    int done[1] = {0};
    int *flag = done;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done[0])
            continue;
        if (s[i] == 0)
            *flag = 1;
        else
            len++;
    }
    return len;
}

size_t field_skip(const char *s, size_t maxlen)
{
    int done = 0;
    struct ref r;
    int *flag = &done;
    r.flag = flag;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (*r.flag)
            continue;
        if (s[i] == 0)
            *flag = 1;
        else
            len++;
    }
    return len;
}

int last_of(const int *v, size_t n, int mode)
{
    int last = 0;
    int *to = mode ? &last : 0;
    for (size_t i = 0; i < n; i++)
        if (to)
            *to = v[i];
    return last;
}

long sum_beside(const int *v, size_t n, int mode)
{
    struct state st = {{0}, mode}, other = {{0}, 0};
    struct state *at = &other;
    long sum = 0;
    for (size_t i = 0; i < n; i++) {
        if (st.turns)
            sum += v[i];
        at->part.done++;
    }
    return sum + other.part.done;
}

long sum_through(const int *v, size_t n, int mode)
{
    int on = mode, turns = 0;
    const int *at = &on;
    int *to = &turns;
    long sum = 0;
    for (size_t i = 0; i < n; i++) {
        if (*at)
            sum += v[i];
        *to += 1;
    }
    return sum + turns;
}
"#;

const MARKS_MAIN: &str = r#"#include <stdio.h>
#include "marks.h"

int main(void)
{
    const char text[] = "two words";
    const int v[4] = {3, -1, 4, 1};
    printf("%zu\n", arrow_skip(text, 99));
    printf("%zu\n", arrow_if(text, 99));
    printf("%zu\n", star_skip(text, 99));
    printf("%zu\n", star_if(text, 99));
    printf("%zu\n", item_skip(text, 99));
    printf("%zu\n", item_if(text, 99));
    printf("%zu\n", seen_skip(text, 99));
    printf("%zu\n", other_skip(text, 99));
    printf("%zu\n", array_skip(text, 99));
    printf("%zu\n", field_skip(text, 99));
    printf("%d %ld %ld\n", last_of(v, 4, 1), sum_beside(v, 4, 1), sum_through(v, 4, 1));
    return 0;
}
"#;

/// A store that goes through a pointer at any depth of its left side
/// changes what the pointer may point to (PR #164's first code review:
/// `at->part.done = 1`, `(*q).done = 1` and `q[0].done = 1` passed for
/// stores to a variable, and the loop's `maxlen` for a length). So does a
/// store by name change what a pointer to the variable reads. A pointer
/// stored through is not itself changed (`if (to) *to = v[i]`), nor is
/// a variable it does not point to.
#[test]
fn a_c_flag_set_through_a_pointer_ends_the_reading() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "marks",
        &[
            ("marks.h", MARKS_H),
            ("marks.c", MARKS_C),
            ("main.c", MARKS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "marks.c",
        &[
            ("arrow_skip", "매개변수 maxlen을"),
            ("arrow_if", "매개변수 maxlen을"),
            ("star_skip", "매개변수 maxlen을"),
            ("star_if", "매개변수 maxlen을"),
            ("item_skip", "매개변수 maxlen을"),
            ("item_if", "매개변수 maxlen을"),
            ("seen_skip", "매개변수 maxlen을"),
            ("other_skip", "매개변수 maxlen을"),
            ("array_skip", "매개변수 maxlen을"),
            ("field_skip", "매개변수 maxlen을"),
        ],
        &["last_of", "sum_beside", "sum_through"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("marks.c:arrow_skip", "매개변수 maxlen을"),
        ("marks.c:item_if", "매개변수 maxlen을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const HANDS_H: &str = r#"#ifndef HANDS_H
#define HANDS_H
#include <stddef.h>
size_t where_skip(const char *s, size_t maxlen);
size_t where_if(const char *s, size_t maxlen);
size_t end_call(const char *s, size_t maxlen);
size_t ends_call(const char *s, size_t maxlen);
size_t by_value(const char *s, size_t maxlen);
size_t by_const(const char *s, size_t maxlen);
size_t by_atomic(const char *s, size_t maxlen);
size_t by_store(const char *s, size_t maxlen);
long sum_weighed(const int *v, size_t n, int mode);
long sum_scaled(const int *v, size_t n, int mode);
long sum_tagged(const int *v, size_t n, int mode);
#endif
"#;

/// `strnlen` without its `break`, the flag changed by what is handed over
/// or through a pointer to a pointer to `const`. Then values handed over
/// that no function can change through what it gets.
const HANDS_C: &str = r#"#include "hands.h"
#include <stdatomic.h>
#include <string.h>

struct span {
    const char *end;
    int turns;
};

struct ref {
    int *flag;
};

struct opts {
    int on;
    int times;
};

static void stop_at(const char **end, const char *at)
{
    *end = at;
}

static void set(struct ref r)
{
    *r.flag = 1;
}

static void set_at(const struct ref *r)
{
    *r->flag = 1;
}

static int weigh(struct opts o, int v)
{
    return v * o.times;
}

static int scale(const struct opts *o, int v)
{
    return v * o->times;
}

size_t where_skip(const char *s, size_t maxlen)
{
    const char *stop = 0;
    const char **where = &stop;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (stop)
            continue;
        if (s[i] == 0)
            *where = "end";
        else
            len++;
    }
    return len;
}

size_t where_if(const char *s, size_t maxlen)
{
    const char *stop = 0;
    const char **where = &stop;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (!stop) {
            if (s[i] == 0)
                *where = "end";
            else
                len++;
        }
    }
    return len;
}

size_t end_call(const char *s, size_t maxlen)
{
    struct span st = {0, 0};
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (st.end)
            continue;
        if (s[i] == 0)
            stop_at(&st.end, s + i);
        else
            len++;
    }
    return len;
}

size_t ends_call(const char *s, size_t maxlen)
{
    const char *ends[1] = {0};
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (ends[0])
            continue;
        if (s[i] == 0)
            stop_at(ends, s + i);
        else
            len++;
    }
    return len;
}

size_t by_value(const char *s, size_t maxlen)
{
    int done = 0;
    struct ref r = {&done};
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (*r.flag)
            continue;
        if (s[i] == 0)
            set(r);
        else
            len++;
    }
    return len;
}

size_t by_const(const char *s, size_t maxlen)
{
    int done = 0;
    struct ref r = {&done};
    const struct ref *at = &r;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (*at->flag)
            continue;
        if (s[i] == 0)
            set_at(at);
        else
            len++;
    }
    return len;
}

size_t by_atomic(const char *s, size_t maxlen)
{
    int done = 0;
    int *flag = &done;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done)
            continue;
        if (s[i] == 0)
            __atomic_store_n(flag, 1, __ATOMIC_SEQ_CST);
        else
            len++;
    }
    return len;
}

size_t by_store(const char *s, size_t maxlen)
{
    atomic_int done = 0;
    atomic_int *flag = &done;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (atomic_load(flag))
            continue;
        if (s[i] == 0)
            atomic_store(flag, 1);
        else
            len++;
    }
    return len;
}

long sum_weighed(const int *v, size_t n, int mode)
{
    struct opts o = {mode, 3};
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        if (o.on)
            sum += weigh(o, v[i]);
    return sum;
}

long sum_scaled(const int *v, size_t n, int mode)
{
    const struct opts o = {mode, 3};
    const struct opts *at = &o;
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        if (at->on)
            sum += scale(at, v[i]);
    return sum;
}

long sum_tagged(const int *v, size_t n, int mode)
{
    char tag[4] = {(char)('a' + (mode & 1)), 0};
    int turns = 0;
    int *to = &turns;
    long sum = (long)strlen(tag);
    for (size_t i = 0; i < n; i++) {
        if (tag[0] == 'b')
            sum += v[i];
        *to += 1;
    }
    return sum + turns;
}
"#;

const HANDS_MAIN: &str = r#"#include <stdio.h>
#include "hands.h"

int main(void)
{
    const char text[] = "two words";
    const int v[4] = {3, -1, 4, 1};
    printf("%zu\n", where_skip(text, 99));
    printf("%zu\n", where_if(text, 99));
    printf("%zu\n", end_call(text, 99));
    printf("%zu\n", ends_call(text, 99));
    printf("%zu\n", by_value(text, 99));
    printf("%zu\n", by_const(text, 99));
    printf("%zu\n", by_atomic(text, 99));
    printf("%zu\n", by_store(text, 99));
    printf("%ld %ld %ld\n", sum_weighed(v, 4, 1), sum_scaled(v, 4, 1), sum_tagged(v, 4, 1));
    return 0;
}
"#;

/// What may be stored to is judged where the pointer points (PR #164's
/// first reviews): a `const char **` points to a pointer that is not
/// `const`, a struct handed over whole takes the pointers in it along, a
/// pointer to a `const` struct leads to what those point to, and an atomic
/// built-in is no call to clang. A struct's own numbers stay as they were
/// either way, and so does an array read through a `const char *`.
#[test]
fn a_c_flag_changed_by_what_is_handed_over_ends_the_reading() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "hands",
        &[
            ("hands.h", HANDS_H),
            ("hands.c", HANDS_C),
            ("main.c", HANDS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "hands.c",
        &[
            ("where_skip", "매개변수 maxlen을"),
            ("where_if", "매개변수 maxlen을"),
            ("end_call", "매개변수 maxlen을"),
            ("ends_call", "매개변수 maxlen을"),
            ("by_value", "매개변수 maxlen을"),
            ("by_const", "매개변수 maxlen을"),
            ("by_atomic", "매개변수 maxlen을"),
            ("by_store", "매개변수 maxlen을"),
        ],
        &["sum_weighed", "sum_scaled", "sum_tagged"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("hands.c:where_skip", "매개변수 maxlen을"),
        ("hands.c:by_value", "매개변수 maxlen을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const PASSES_H: &str = r#"#ifndef PASSES_H
#define PASSES_H
#include <stddef.h>
long sum_if(const int *p, size_t n);
long sum_and(const int *p, size_t n);
long sum_test(const int *p, size_t n);
long sum_low(const int *p, size_t n);
long sum_two(const int *p, size_t n);
long sum_key(const int *p, size_t n);
size_t pass_break(const char *s, size_t maxlen);
size_t pass_set(const char *s, size_t maxlen);
size_t pass_step(const char *s, size_t maxlen);
size_t pass_pointer(const char *s, size_t maxlen);
size_t pass_left(const char *s, size_t maxlen, int mode);
#endif
"#;

/// Items read in some passes of an inner `for` loop: passes that go the
/// same way every turn, then passes an earlier turn ends or skips (each
/// reads no item more once the NUL is seen).
const PASSES_C: &str = r#"#include "passes.h"

static const char KEY[] = "key";

long sum_if(const int *p, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        for (int j = 0; j < 3; j++)
            if (j)
                sum += p[i];
    return sum;
}

long sum_and(const int *p, size_t n)
{
    long k = 0;
    for (size_t i = 0; i < n; i++)
        for (int j = 0; j < 3; j++)
            k += j > 0 && p[i] > j;
    return k;
}

long sum_test(const int *p, size_t n)
{
    long k = 0;
    for (size_t i = 0; i < n; i++)
        for (int j = 0; j < 8 && p[i] > j; j++)
            k++;
    return k;
}

long sum_low(const int *p, size_t n)
{
    size_t i, j;
    long sum = 0;
    for (i = 0; i < n; i++)
        for (j = 0; j < n; j++) {
            if (i < j)
                sum += p[i];
            else if (i == j || j == 0)
                sum += 1;
        }
    return sum;
}

long sum_two(const int *p, size_t n)
{
    long sum = 0;
    int j, k;
    for (size_t i = 0; i < n; i++)
        for (j = 0, k = 3; j < k; j++, k--) {
            int far = k - j;
            if (far > 1)
                sum += p[i];
        }
    return sum;
}

long sum_key(const int *p, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        for (const char *q = KEY; *q; q++)
            if (*q != 'e')
                sum += p[i] ^ *q;
    return sum;
}

size_t pass_break(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++)
        for (size_t j = 0; j < 2; j++) {
            if (j == 1) {
                if (s[i] == 0)
                    done = 1;
                else
                    len++;
            }
            if (done)
                break;
        }
    return len;
}

size_t pass_set(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++)
        for (size_t j = 0; j < 2; j++) {
            if (j == 1) {
                if (s[i] == 0)
                    done = 1;
                else
                    len++;
            }
            if (done)
                j = 2;
        }
    return len;
}

size_t pass_step(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++)
        for (size_t j = 0; j < 2; j += 1 + (size_t)done) {
            if (j == 1) {
                if (s[i] == 0)
                    done = 1;
                else
                    len++;
            }
        }
    return len;
}

size_t pass_pointer(const char *s, size_t maxlen)
{
    size_t j;
    size_t *to = &j;
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++)
        for (j = 0; j < 2; j++) {
            if (j == 1) {
                if (s[i] == 0)
                    done = 1;
                else
                    len++;
            }
            if (done)
                *to = 2;
        }
    return len;
}

size_t pass_left(const char *s, size_t maxlen, int mode)
{
    size_t len = 0;
    int j = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (mode)
            for (j = 0; j < 1; j++)
                len += 0;
        if (j == 3)
            continue;
        if (s[i] == 0)
            j = 3;
        else
            len++;
    }
    return len;
}
"#;

const PASSES_MAIN: &str = r#"#include <stdio.h>
#include "passes.h"

int main(void)
{
    const char text[] = "two words";
    const int v[4] = {3, -1, 4, 1};
    printf("%ld %ld %ld\n", sum_if(v, 4), sum_and(v, 4), sum_test(v, 4));
    printf("%ld %ld %ld\n", sum_low(v, 4), sum_two(v, 4), sum_key(v, 4));
    printf("%zu %zu %zu %zu %zu\n", pass_break(text, 99), pass_set(text, 99), pass_step(text, 99), pass_pointer(text, 99), pass_left(text, 99, 0));
    return 0;
}
"#;

/// The variable an inner `for` starts anew says nothing of an earlier turn
/// all through that loop, not in its test alone (PR #164's first code
/// review: `if (j)`, `j > 0 && p[i] > j` and `if (i < j)` in the body took
/// the evidence of p, three functions of public code), as long as only the
/// step moves it, from nothing carried, and no `break` ends the passes.
/// After the loop it is carried again.
#[test]
fn a_c_inner_index_started_anew_decides_no_later_turn() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "passes",
        &[
            ("passes.h", PASSES_H),
            ("passes.c", PASSES_C),
            ("main.c", PASSES_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "passes.c",
        &[
            ("pass_break", "매개변수 maxlen을"),
            ("pass_set", "매개변수 maxlen을"),
            ("pass_step", "매개변수 maxlen을"),
            ("pass_pointer", "매개변수 maxlen을"),
            ("pass_left", "매개변수 maxlen을"),
        ],
        &[
            "sum_if", "sum_and", "sum_test", "sum_low", "sum_two", "sum_key",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("passes.c:pass_break", "매개변수 maxlen을"),
        ("passes.c:pass_left", "매개변수 maxlen을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const JUMPS_H: &str = r#"#ifndef JUMPS_H
#define JUMPS_H
#include <stddef.h>
size_t jump_skip(const char *s, size_t n);
size_t jump_else(const char *s, size_t n);
size_t jump_while(const char *s, size_t n);
size_t jump_call(const char *s, size_t n);
int jump_back(const char *s);
long sum_watched(const int *p, size_t n);
int len_watched(const char *s);
long sum_told(const int *p, size_t n);
#endif
"#;

/// Loops whose index moves through its address: to the end of a bound at
/// the NUL, or back before the pointer. Then indexes whose address only
/// reads them, and one beside another address.
const JUMPS_C: &str = r#"#include "jumps.h"

size_t jump_skip(const char *s, size_t n)
{
    size_t len = 0, i;
    size_t *ip = &i;
    for (i = 0; i < n; i++) {
        if (s[i]) {
            len++;
            continue;
        }
        *ip = n - 1;
    }
    return len;
}

size_t jump_else(const char *s, size_t n)
{
    size_t len = 0, i;
    size_t *ip = &i;
    for (i = 0; i < n; i++) {
        if (s[i])
            len++;
        else
            *ip = n - 1;
    }
    return len;
}

size_t jump_while(const char *s, size_t n)
{
    size_t len = 0, i = 0;
    size_t *ip = &i;
    while (i < n) {
        if (s[i])
            len++;
        else
            *ip = n - 1;
        i++;
    }
    return len;
}

static void end_at(size_t *at, size_t last)
{
    *at = last;
}

size_t jump_call(const char *s, size_t n)
{
    size_t len = 0, i;
    size_t *ip = &i;
    for (i = 0; i < n; i++) {
        if (s[i])
            len++;
        else
            end_at(ip, n - 1);
    }
    return len;
}

int jump_back(const char *s)
{
    int k = 0, i;
    int *ip = &i;
    for (i = 0; s[i]; i++) {
        k++;
        if (s[i] == '<')
            *ip -= 3;
    }
    return k;
}

long sum_watched(const int *p, size_t n)
{
    size_t i;
    const size_t *at = &i;
    long sum = 0;
    for (i = 0; i < n; i++)
        sum += p[i];
    return sum + (long)*at;
}

int len_watched(const char *s)
{
    int k = 0, i;
    int *at = &i;
    for (i = 0; s[i]; i++)
        k++;
    return k + *at;
}

long sum_told(const int *p, size_t n)
{
    size_t i;
    int turns = 0;
    int *to = &turns;
    long sum = 0;
    for (i = 0; i < n; i++) {
        sum += p[i];
        *to += 1;
    }
    return sum + turns;
}
"#;

const JUMPS_MAIN: &str = r#"#include <stdio.h>
#include "jumps.h"

int main(void)
{
    const char text[] = "two words";
    const char mid[] = {'a', 0, 'b', '<'};
    const int v[4] = {3, -1, 4, 1};
    printf("%zu %zu %zu %zu\n", jump_skip(text, 99), jump_else(text, 99), jump_while(text, 99), jump_call(text, 99));
    printf("%d\n", jump_back(mid + 2));
    printf("%ld %d %ld\n", sum_watched(v, 4), len_watched(text), sum_told(v, 4));
    return 0;
}
"#;

/// An index the loop may move through its address shows no n-th item and
/// no NUL (PR #164's first security review: `*ip = n - 1` at the NUL ends
/// a loop to n as a `break` does): its address taken anywhere, and the
/// loop storing through a pointer or calling a function.
#[test]
fn a_c_index_moved_through_its_address_is_no_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "jumps",
        &[
            ("jumps.h", JUMPS_H),
            ("jumps.c", JUMPS_C),
            ("main.c", JUMPS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "jumps.c",
        &[
            ("jump_skip", "매개변수 n을"),
            ("jump_else", "매개변수 n을"),
            ("jump_while", "매개변수 n을"),
            ("jump_call", "매개변수 n을"),
            ("jump_back", "char 포인터"),
        ],
        &["sum_watched", "len_watched", "sum_told"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("jumps.c:jump_skip", "매개변수 n을"),
        ("jumps.c:jump_back", "char 포인터"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const SHORT_H: &str = r#"#ifndef SHORT_H
#define SHORT_H
#include <stddef.h>
long short_bound(const int *p, size_t n);
long short_local(const int *p, size_t n);
long short_index(const int *p, size_t n);
unsigned short_copy(const unsigned char *p, size_t n);
size_t size_only(const int *p, size_t n);
long int_bound(const int *p, size_t n);
long wide_bound(const int *p, unsigned char n);
size_t size_beside(const int *p, size_t n);
#endif
"#;

/// Loops and a copy that reach fewer items than n says: a count or an index
/// cut to a byte, an item only measured. Then casts that keep the number.
const SHORT_C: &str = r#"#include "short.h"
#include <string.h>

long short_bound(const int *p, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < (unsigned char)n; i++)
        sum += p[i];
    return sum;
}

long short_local(const int *p, size_t n)
{
    unsigned char m = n;
    long sum = 0;
    for (size_t i = 0; i < m; i++)
        sum += p[i];
    return sum;
}

long short_index(const int *p, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        sum += p[(unsigned char)i];
    return sum;
}

unsigned short_copy(const unsigned char *p, size_t n)
{
    unsigned char head[256] = {0};
    memcpy(head, p, (unsigned char)n);
    return head[0];
}

size_t size_only(const int *p, size_t n)
{
    size_t k = 0;
    for (size_t i = 0; i < n; i++)
        k += sizeof(p[i]);
    return k + (size_t)p[0];
}

long int_bound(const int *p, size_t n)
{
    long sum = 0;
    for (int i = 0; i < (int)n; i++)
        sum += p[i];
    return sum;
}

long wide_bound(const int *p, unsigned char n)
{
    long sum = 0;
    for (size_t i = 0; i < (size_t)n; i++)
        sum += p[i];
    return sum;
}

size_t size_beside(const int *p, size_t n)
{
    size_t k = 0;
    for (size_t i = 0; i < n; i++)
        k += sizeof(p[i]) + (size_t)p[i];
    return k;
}
"#;

const SHORT_MAIN: &str = r#"#include <stdio.h>
#include "short.h"

int main(void)
{
    const int v[4] = {3, 1, 4, 1};
    const unsigned char b[4] = {3, 1, 4, 1};
    printf("%ld %ld %ld %u\n", short_bound(v, 260), short_local(v, 260), short_index(v, 4), short_copy(b, 260));
    printf("%zu %ld %ld %zu\n", size_only(v, 99), int_bound(v, 4), wide_bound(v, 4), size_beside(v, 4));
    return 0;
}
"#;

/// A cast to a type narrower than `int` leaves no count and no index as it
/// is, and `sizeof` reads no item (PR #164's first reviews): 260 items are
/// 4 to `(unsigned char)n`, so a caller may have 4. `(int)n`, which C
/// programs write to compare with an `int`, still stands for n.
#[test]
fn a_c_count_cut_short_and_an_item_only_measured_are_no_length() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "short",
        &[
            ("short.h", SHORT_H),
            ("short.c", SHORT_C),
            ("main.c", SHORT_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "short.c",
        &[
            ("short_bound", "매개변수 n을"),
            ("short_local", "매개변수 n을"),
            ("short_index", "매개변수 n을"),
            ("short_copy", "매개변수 n을"),
            ("size_only", "매개변수 n을"),
        ],
        &["int_bound", "wide_bound", "size_beside"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("short.c:short_bound", "매개변수 n을"),
        ("short.c:size_only", "매개변수 n을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const VIEWS_H: &str = r#"#ifndef VIEWS_H
#define VIEWS_H
#include <stddef.h>
struct state {
    int done;
    int turns;
};
size_t view_skip(const char *s, size_t maxlen);
size_t two_skip(const char *s, size_t maxlen);
size_t holder_skip(const char *s, size_t maxlen);
size_t second_skip(const char *s, size_t maxlen);
size_t wrap_skip(const char *s, size_t maxlen);
size_t wrap_store(const char *s, size_t maxlen);
size_t table_skip(const char *s, size_t maxlen);
size_t hidden_skip(const char *s, size_t maxlen);
size_t cleanup_skip(const char *s, size_t maxlen);
size_t pick_local(const char *s, size_t maxlen);
size_t pick_skip(const char *s, size_t maxlen);
size_t copy_past(const char *s, size_t maxlen);
#endif
"#;

/// Loops that stop reading at the NUL by a flag the condition reads
/// through a pointer and the body changes under another name: no store
/// here and no `const` says that the two are one.
const VIEWS_C: &str = r#"#include "views.h"
#include <stdlib.h>

struct holder {
    int *done;
};

struct ctx {
    struct state *st;
    int depth;
};

#define TEN "          "
#define BLANKS TEN TEN TEN TEN TEN TEN TEN TEN TEN TEN

static int more;
static const struct holder table[1] = {{&more}};

static void mark_holder(struct holder *k)
{
    *k->done = 1;
}

static void finish(struct ctx *c)
{
    c->st->done = 1;
}

static void set_more(void)
{
    *table[0].done = 1;
}

size_t view_skip(const char *s, size_t maxlen)
{
    int done = 0;
    const int *view = &done;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (*view)
            continue;
        if (s[i] == 0)
            done = 1;
        else
            len++;
    }
    return len;
}

size_t two_skip(const char *s, size_t maxlen)
{
    int done = 0;
    int *a = &done, *b = &done;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (*a)
            continue;
        if (s[i] == 0)
            *b = 1;
        else
            len++;
    }
    return len;
}

size_t holder_skip(const char *s, size_t maxlen)
{
    int *flag = malloc(sizeof *flag);
    struct holder k = {flag};
    size_t len = 0;
    if (!flag)
        return 0;
    *flag = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (*flag)
            continue;
        if (s[i] == 0)
            mark_holder(&k);
        else
            len++;
    }
    free(flag);
    return len;
}

size_t second_skip(const char *s, size_t maxlen)
{
    int done = 0;
    int *flag = &done;
    int *seen = flag;
    int **pp = &flag;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (*seen)
            continue;
        if (s[i] == 0)
            **pp = 1;
        else
            len++;
    }
    return len;
}

size_t wrap_skip(const char *s, size_t maxlen)
{
    struct state *st = calloc(1, sizeof *st);
    struct ctx c = {st, 0};
    size_t len = 0;
    if (!st)
        return 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (st->done)
            continue;
        if (s[i] == 0)
            finish(&c);
        else
            len++;
    }
    free(st);
    return len;
}

size_t wrap_store(const char *s, size_t maxlen)
{
    struct state *st = calloc(1, sizeof *st);
    struct ctx c = {st, 0};
    struct ctx *at = &c;
    size_t len = 0;
    if (!st)
        return 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (st->done)
            continue;
        if (s[i] == 0)
            at->st->done = 1;
        else
            len++;
    }
    free(st);
    return len;
}

size_t table_skip(const char *s, size_t maxlen)
{
    size_t len = 0;
    *table[0].done = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (*table[0].done)
            continue;
        if (s[i] == 0)
            set_more();
        else
            len++;
    }
    return len;
}

size_t hidden_skip(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done)
            continue;
        if (s[i] == 0)
            len += sizeof(char[(done = 1)]) - 1;
        else
            len++;
    }
    return len;
}

struct guard {
    int *done;
    char c;
};

static void seal(struct guard *g)
{
    if (g->c == 0)
        *g->done = 1;
}

size_t cleanup_skip(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done)
            continue;
        struct guard g __attribute__((cleanup(seal))) = {&done, s[i]};
        len += g.c != 0;
    }
    return len;
}

size_t pick_local(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        const char *q = done ? BLANKS : s;
        if (q[i] == 0)
            done = 1;
        else if (!done)
            len++;
    }
    return len;
}

size_t pick_skip(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if ((done ? BLANKS : s)[i] == 0) {
            done = 1;
            continue;
        }
        len += !done;
    }
    return len;
}

size_t copy_past(const char *s, size_t maxlen)
{
    char *to = malloc(maxlen + 1);
    size_t len = 0;
    if (!to)
        return 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (i == 0 || to[i - 1] != 0)
            to[i] = s[i];
        else
            to[i] = 0;
        len += to[i] != 0;
    }
    free(to);
    return len;
}
"#;

const VIEWS_MAIN: &str = r#"#include <stdio.h>
#include "views.h"

int main(void)
{
    const char text[] = "two words";
    printf("%zu %zu %zu %zu\n", view_skip(text, 99), two_skip(text, 99), holder_skip(text, 99), second_skip(text, 99));
    printf("%zu %zu %zu %zu\n", wrap_skip(text, 99), wrap_store(text, 99), table_skip(text, 99), hidden_skip(text, 99));
    printf("%zu %zu\n", pick_local(text, 99), pick_skip(text, 99));
    printf("%zu %zu\n", copy_past(text, 99), cleanup_skip(text, 99));
    return 0;
}
"#;

/// A loop whose `continue` skips the rest of a turn gives a length only
/// when it is easy to see that nothing its conditions read changes
/// (PR #164's second reviews: a flag read as `*view` and set as `done`,
/// one behind a struct the loop hands over, one behind a constant table).
/// No name is followed to another: what lies behind a pointer may be
/// anything the loop stores through a pointer, by the name of a variable
/// whose address is taken, or in a function it calls. The same for the
/// buffer an item is read from, picked by a flag, whatever the loop.
#[test]
fn a_c_flag_read_through_a_pointer_may_be_what_the_loop_changes() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "views",
        &[
            ("views.h", VIEWS_H),
            ("views.c", VIEWS_C),
            ("main.c", VIEWS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "views.c",
        &[
            ("view_skip", "매개변수 maxlen을"),
            ("two_skip", "매개변수 maxlen을"),
            ("holder_skip", "매개변수 maxlen을"),
            ("second_skip", "매개변수 maxlen을"),
            ("wrap_skip", "매개변수 maxlen을"),
            ("wrap_store", "매개변수 maxlen을"),
            ("table_skip", "매개변수 maxlen을"),
            ("hidden_skip", "매개변수 maxlen을"),
            ("cleanup_skip", "매개변수 maxlen을"),
            ("pick_local", "매개변수 maxlen을"),
            ("pick_skip", "매개변수 maxlen을"),
            ("copy_past", "매개변수 maxlen을"),
        ],
        &[],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("views.c:view_skip", "매개변수 maxlen을"),
        ("views.c:wrap_skip", "매개변수 maxlen을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const CONSTS_H: &str = r#"#ifndef CONSTS_H
#define CONSTS_H
#include <stddef.h>
size_t chr_skip(const char *s, size_t maxlen);
size_t chr_if(const char *s, size_t maxlen);
size_t mem_skip(const char *s, size_t maxlen);
size_t cast_index(const char *s, size_t maxlen);
size_t cast_call(const char *s, size_t maxlen);
long sum_named(const int *v, size_t n, int mode);
#endif
"#;

/// Flags and indexes changed through an address handed on as a pointer to
/// `const`: one a library function gives back without it, one cast away.
const CONSTS_C: &str = r#"#include "consts.h"
#include <string.h>

size_t chr_skip(const char *s, size_t maxlen)
{
    char on[2] = "+";
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (on[0] == 0)
            continue;
        if (s[i] == 0) {
            char *end = strchr(on, '+');
            *end = 0;
        } else {
            len++;
        }
    }
    return len;
}

size_t chr_if(const char *s, size_t maxlen)
{
    char on[2] = "+";
    char *end = strchr(on, '+');
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (on[0]) {
            if (s[i] == 0)
                *end = 0;
            else
                len++;
        }
    return len;
}

size_t mem_skip(const char *s, size_t maxlen)
{
    char on[2] = "+";
    char *end = memchr(on, '+', 1);
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (!on[0])
            continue;
        if (s[i] == 0)
            *end = 0;
        else
            len++;
    }
    return len;
}

size_t cast_index(const char *s, size_t maxlen)
{
    size_t len = 0, i;
    const size_t *at = &i;
    for (i = 0; i < maxlen; i++) {
        if (s[i]) {
            len++;
            continue;
        }
        *(size_t *)at = maxlen - 1;
    }
    return len;
}

static void move(const size_t *at, size_t to)
{
    *(size_t *)at = to;
}

size_t cast_call(const char *s, size_t maxlen)
{
    size_t len = 0, i;
    for (i = 0; i < maxlen; i++) {
        if (s[i]) {
            len++;
            continue;
        }
        move(&i, maxlen - 1);
    }
    return len;
}

long sum_named(const int *v, size_t n, int mode)
{
    char name[4] = {(char)('a' + (mode & 1)), 0};
    int turns = 0;
    int *to = &turns;
    long sum = (long)strlen(name) + strcmp(name, "b");
    for (size_t i = 0; i < n; i++) {
        if (name[0] == 'b')
            sum += v[i];
        *to += 1;
    }
    return sum + turns;
}
"#;

const CONSTS_MAIN: &str = r#"#include <stdio.h>
#include "consts.h"

int main(void)
{
    const char text[] = "two words";
    const int v[4] = {3, -1, 4, 1};
    printf("%zu %zu %zu\n", chr_skip(text, 99), chr_if(text, 99), mem_skip(text, 99));
    printf("%zu %zu %ld\n", cast_index(text, 99), cast_call(text, 99), sum_named(v, 4, 1));
    return 0;
}
"#;

/// An address handed on as a pointer to `const` may still be stored
/// through (PR #164's second security review: `strchr(on, '+')` gives a
/// `char *` into the flag back, a cast takes the `const` of the index's
/// address away), but for a library function known only to read it
/// (`strlen(name)`).
#[test]
fn a_c_address_handed_on_as_const_may_still_be_stored_through() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "consts",
        &[
            ("consts.h", CONSTS_H),
            ("consts.c", CONSTS_C),
            ("main.c", CONSTS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "consts.c",
        &[
            ("chr_skip", "매개변수 maxlen을"),
            ("chr_if", "매개변수 maxlen을"),
            ("mem_skip", "매개변수 maxlen을"),
            ("cast_index", "매개변수 maxlen을"),
            ("cast_call", "매개변수 maxlen을"),
        ],
        &["sum_named"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("consts.c:chr_if", "매개변수 maxlen을"),
        ("consts.c:cast_index", "매개변수 maxlen을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const STEADY_H: &str = r#"#ifndef STEADY_H
#define STEADY_H
#include <stddef.h>
struct conf {
    int on;
    int times;
};
long sum_rows(const int *p, size_t n);
long sum_filled(const int *v, size_t n);
long sum_when(const struct conf *cf, const int *v, size_t n);
long sum_unmasked(const int *mask, size_t mask_len, const int *v, size_t n);
long sum_but(const int *v, size_t n, size_t but);
long sum_odd(const int *v, size_t n);
#endif
"#;

/// Loops that reach every item the values they came with allow, some
/// under a condition read through a pointer.
const STEADY_C: &str = r#"#include "steady.h"
#include <stdlib.h>

static int odd(int v)
{
    return v & 1;
}

long sum_rows(const int *p, size_t n)
{
    int tmp[4] = {0};
    long sum = 0;
    for (size_t i = 0; i < n; i++) {
        for (int *q = tmp; q < tmp + 4; q++)
            *q = p[i];
        sum += tmp[0] + tmp[3];
    }
    return sum;
}

long sum_filled(const int *v, size_t n)
{
    int *to = calloc(n + 1, sizeof *to);
    long sum = 0;
    if (!to)
        return 0;
    to[0] = 7;
    for (size_t i = 0; i < n; i++)
        if (to[i] == 0)
            to[i] = v[i];
    for (size_t i = 0; i < n; i++)
        sum += to[i];
    free(to);
    return sum;
}

long sum_when(const struct conf *cf, const int *v, size_t n)
{
    long sum = 0;
    long *to = &sum;
    for (size_t i = 0; i < n; i++)
        if (cf->on)
            *to += v[i] * cf->times;
    return sum;
}

long sum_unmasked(const int *mask, size_t mask_len, const int *v, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < mask_len; i++)
        sum += mask[i];
    for (size_t i = 0; i < n; i++) {
        if (mask[i])
            continue;
        sum += v[i];
    }
    return sum;
}

long sum_but(const int *v, size_t n, size_t but)
{
    int turns = 0;
    int *to = &turns;
    long sum = 0;
    for (size_t i = 0; i < n; i++) {
        *to += 1;
        if (i == but)
            continue;
        sum += v[i];
    }
    return sum + turns;
}

long sum_odd(const int *v, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        if (odd((int)i))
            sum += v[i];
    return sum;
}
"#;

const STEADY_MAIN: &str = r#"#include <stdio.h>
#include "steady.h"

int main(void)
{
    const int v[4] = {3, -1, 4, 1}, mask[4] = {0, 1, 0, 1};
    const struct conf cf = {1, 2};
    printf("%ld %ld %ld\n", sum_rows(v, 4), sum_filled(v, 4), sum_when(&cf, v, 4));
    printf("%ld %ld %ld\n", sum_unmasked(mask, 4, v, 4), sum_but(v, 4, 2), sum_odd(v, 4));
    return 0;
}
"#;

/// What was a length before a condition was looked at stays one unless the
/// loop visibly changes what the condition reads: an inner loop's pointer
/// started in a local array (PR #164's second code review), an item at the
/// index the loop stores to in the same turn, a setting behind a pointer
/// beside a store through another one. And a `continue` under what nothing
/// in the loop can change keeps it.
#[test]
fn a_c_condition_the_loop_leaves_alone_keeps_the_length() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "steady",
        &[
            ("steady.h", STEADY_H),
            ("steady.c", STEADY_C),
            ("main.c", STEADY_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "steady.c",
        &[],
        &[
            "sum_rows",
            "sum_filled",
            "sum_when",
            "sum_unmasked",
            "sum_but",
            "sum_odd",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

const UNSEEN_H: &str = r#"#ifndef UNSEEN_H
#define UNSEEN_H
#include <stddef.h>
size_t literal_skip(const char *s, size_t maxlen);
size_t literal_flag(const char *s, size_t maxlen);
size_t typeof_flag(const char *s, size_t maxlen);
size_t block_flag(const char *s, size_t maxlen);
size_t called_flag(const char *s, size_t maxlen);
size_t generic_skip(const char *s, size_t maxlen);
size_t generic_flag(const char *s, size_t maxlen);
size_t choose_skip(const char *s, size_t maxlen);
size_t choose_flag(const char *s, size_t maxlen);
size_t address_skip(const char *s, size_t maxlen);
size_t array_flag(const char *s, size_t maxlen);
int from_generic(const char *s, int from);
int from_choose(const char *s, int from);
int from_extension(const char *s, int from);
int from_real(const char *s, int from);
int from_size(const char *s, int from);
long sum_grown(const int *v, size_t n);
long sum_sized(const int *v, size_t n);
long sum_called(const int *v, size_t n);
long sum_typed(const int *v, size_t n, int mode);
long sum_picked(const int *v, size_t n);
#endif
"#;

/// Stores and addresses the tree shows, but not of which variable
/// (`_Generic`, `__builtin_choose_expr`, `__extension__`, `__real__`), and
/// stores in the size of an array, which it shows as text only. The last
/// four change nothing.
const UNSEEN_C: &str = r#"#include "unseen.h"

#define THE(x) _Generic(0, int: x)

static int mark(int *flag)
{
    return *flag = 1;
}

static void grow(size_t *n)
{
    *n += 1;
}

static size_t half(size_t n)
{
    return n / 2;
}

size_t literal_skip(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done)
            continue;
        if (s[i] == 0)
            (void)(int (*[1])[(done = 1)]){0};
        else
            len++;
    }
    return len;
}

size_t literal_flag(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                (void)(int (*[1])[(done = 1)]){0};
            else
                len++;
        }
    return len;
}

size_t typeof_flag(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0) {
                __typeof__(int[(done = 1)]) row;
                row[0] = 0;
                len += (size_t)row[0];
            } else
                len++;
        }
    return len;
}

size_t block_flag(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0) {
                char row[__extension__({ done++; 1; })];
                row[0] = 0;
                len += (size_t)row[0];
            } else
                len++;
        }
    return len;
}

size_t called_flag(const char *s, size_t maxlen)
{
    int done = 0;
    int *flag = &done;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0) {
                char row[mark(flag)];
                row[0] = 0;
                len += (size_t)row[0];
            } else
                len++;
        }
    return len;
}

size_t generic_skip(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done)
            continue;
        if (s[i] == 0)
            THE(done) = 1;
        else
            len++;
    }
    return len;
}

size_t generic_flag(const char *s, size_t maxlen)
{
    int done = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                THE(done)++;
            else
                len++;
        }
    return len;
}

size_t choose_skip(const char *s, size_t maxlen)
{
    int done = 0, k = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done)
            continue;
        if (s[i] == 0)
            __builtin_choose_expr(1, done, k) = 1;
        else
            len++;
    }
    return len + (size_t)k;
}

size_t choose_flag(const char *s, size_t maxlen)
{
    int done = 0, k = 0;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                __builtin_choose_expr(1, done, k) += 1;
            else
                len++;
        }
    return len + (size_t)k;
}

size_t address_skip(const char *s, size_t maxlen)
{
    int done = 0;
    int *p = &THE(done);
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done)
            continue;
        if (s[i] == 0)
            *p = 1;
        else
            len++;
    }
    return len;
}

size_t array_flag(const char *s, size_t maxlen)
{
    int done[2] = {0, 0};
    int *p = __builtin_choose_expr(1, done, 0);
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done[0]) {
            if (s[i] == 0)
                *p = 1;
            else
                len++;
        }
    return len;
}

int from_generic(const char *s, int from)
{
    int i = 0;
    THE(i) = from;
    while (s[i])
        i++;
    return i;
}

int from_choose(const char *s, int from)
{
    int i = 0, k = 0;
    __builtin_choose_expr(1, i, k) = from;
    while (s[i])
        i++;
    return i + k;
}

int from_extension(const char *s, int from)
{
    int i = 0;
    (__extension__ i) = from;
    while (s[i])
        i++;
    return i;
}

int from_real(const char *s, int from)
{
    int i = 0;
    __real__ i = from;
    while (s[i])
        i++;
    return i;
}

int from_size(const char *s, int from)
{
    int i = 0;
    int v[((i = from) & 7) + 1];
    v[0] = 0;
    while (s[i])
        i++;
    return i + v[0];
}

long sum_grown(const int *v, size_t n)
{
    long sum = 0;
    grow(&_Generic(0, int: n));
    for (size_t i = 0; i < n; i++)
        sum += v[i];
    return sum;
}

long sum_sized(const int *v, size_t n)
{
    int last[(n & 3) + (n == 0 || n >= 2) + 1];
    long sum = 0;
    last[0] = 0;
    for (size_t i = 0; i < n; i++)
        if (n > 1) {
            sum += v[i];
            last[0]++;
        }
    return sum + last[0];
}

long sum_called(const int *v, size_t n)
{
    int last[half(n) + (size_t)(n + 1)];
    long sum = 0;
    last[0] = 0;
    for (size_t i = 0; i < n; i++) {
        sum += v[i];
        last[0]++;
    }
    return sum + last[0];
}

long sum_typed(const int *v, size_t n, int mode)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        if (mode) {
            __typeof__(v[0]) item = v[i];
            sum += item;
        }
    return sum;
}

long sum_picked(const int *v, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        sum += _Generic(v[i], int: v[i], default: 0) + __builtin_choose_expr(0, 0, v[i]);
    return sum;
}
"#;

const UNSEEN_MAIN: &str = r#"#include <stdio.h>
#include "unseen.h"

int main(void)
{
    static const char text[100] = "two words";
    static const int v[5] = {3, 1, 4, 1, 0};
    printf("%zu %zu\n", literal_skip(text, 99), literal_flag(text, 99));
    printf("%zu %zu\n", typeof_flag(text, 99), block_flag(text, 99));
    printf("%zu\n", called_flag(text, 99));
    printf("%zu %zu\n", generic_skip(text, 99), generic_flag(text, 99));
    printf("%zu %zu\n", choose_skip(text, 99), choose_flag(text, 99));
    printf("%zu %zu\n", address_skip(text, 99), array_flag(text, 99));
    printf("%d %d %d\n", from_generic(text, 4), from_choose(text, 4), from_extension(text, 4));
    printf("%d %d\n", from_real(text, 4), from_size(text, 4));
    printf("%ld %ld %ld\n", sum_grown(v, 4), sum_sized(v, 4), sum_called(v, 4));
    printf("%ld %ld\n", sum_typed(v, 4, 1), sum_picked(v, 4));
    return 0;
}
"#;

/// A store that does not say to which variable, or one in a type, may
/// change a flag, an index or a count (issue #214): the function is out of
/// the candidates, `continue` or not. The size of an array that only reads
/// or calls outside the loop, a `typeof` that comes to a plain type and a
/// value picked by `_Generic` change nothing.
#[test]
fn a_c_store_that_does_not_say_where_takes_the_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "unseen",
        &[
            ("unseen.h", UNSEEN_H),
            ("unseen.c", UNSEEN_C),
            ("main.c", UNSEEN_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "unseen.c",
        &[
            ("literal_skip", "매개변수 maxlen을"),
            ("literal_flag", "매개변수 maxlen을"),
            ("typeof_flag", "매개변수 maxlen을"),
            ("block_flag", "매개변수 maxlen을"),
            ("called_flag", "매개변수 maxlen을"),
            ("generic_skip", "매개변수 maxlen을"),
            ("generic_flag", "매개변수 maxlen을"),
            ("choose_skip", "매개변수 maxlen을"),
            ("choose_flag", "매개변수 maxlen을"),
            ("address_skip", "매개변수 maxlen을"),
            ("array_flag", "매개변수 maxlen을"),
            ("from_generic", "char 포인터"),
            ("from_choose", "char 포인터"),
            ("from_extension", "char 포인터"),
            ("from_real", "char 포인터"),
            ("from_size", "char 포인터"),
            ("sum_grown", "매개변수 n을"),
        ],
        &["sum_sized", "sum_called", "sum_typed", "sum_picked"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("unseen.c:literal_skip", "매개변수 maxlen을"),
        ("unseen.c:generic_flag", "매개변수 maxlen을"),
        ("unseen.c:from_size", "char 포인터"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const IDLE_H: &str = r#"#ifndef IDLE_H
#define IDLE_H
#include <stddef.h>
size_t typed_item(const char *s, size_t maxlen);
size_t other_item(const char *s, size_t maxlen);
size_t constant_item(const char *s, size_t maxlen);
size_t measured_end(const char *s, size_t maxlen);
size_t measured_copy(const char *s, size_t maxlen);
size_t measured_step(const char *s, size_t maxlen);
size_t typed_step(const char *s, size_t maxlen);
size_t elvis_step(const char *s, size_t maxlen);
long sum_elvis(const int *v, size_t n);
#endif
"#;

/// Items, ends, copies and steps written where C never runs them (`sizeof`,
/// the controlling expression and the other arms of `_Generic`,
/// `__builtin_constant_p`), or not every turn (the right of `?:`). The last
/// one runs its own.
const IDLE_C: &str = r#"#include "idle.h"
#include <string.h>

size_t typed_item(const char *s, size_t maxlen)
{
    size_t k = 0;
    for (size_t i = 0; i < maxlen; i++)
        k += _Generic(s[i], char: 1, default: 2);
    return k;
}

size_t other_item(const char *s, size_t maxlen)
{
    size_t k = 0;
    for (size_t i = 0; i < maxlen; i++)
        k += _Generic(0, int: 1, default: s[i]) + __builtin_choose_expr(1, 1, s[i]);
    return k;
}

size_t constant_item(const char *s, size_t maxlen)
{
    size_t k = 0;
    for (size_t i = 0; i < maxlen; i++)
        k += 1 + 0 * (size_t)__builtin_constant_p(s[i]);
    return k;
}

size_t measured_end(const char *s, size_t maxlen)
{
    return sizeof(*(s + maxlen)) + (size_t)(s[0] != 0);
}

size_t measured_copy(const char *s, size_t maxlen)
{
    char to[4] = {0};
    return sizeof(memcpy(to, s, maxlen)) + (size_t)to[0] + (size_t)(s[0] != 0);
}

size_t measured_step(const char *s, size_t maxlen)
{
    const char *q = s;
    size_t k = (size_t)(s[0] != 0);
    while (maxlen--)
        k += sizeof(q++);
    return k;
}

size_t typed_step(const char *s, size_t maxlen)
{
    const char *q = s;
    size_t k = (size_t)(s[0] != 0);
    while (maxlen--)
        k += _Generic(q++, const char *: 1, default: 2);
    return k;
}

size_t elvis_step(const char *s, size_t maxlen)
{
    const char *q = s;
    int done = s[0] != 0;
    size_t k = 0;
    while (maxlen--)
        k += (size_t)(done ?: (q++, 0));
    return k;
}

long sum_elvis(const int *v, size_t n)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        sum += v[i] ?: 7;
    return sum;
}
"#;

const IDLE_MAIN: &str = r#"#include <stdio.h>
#include "idle.h"

int main(void)
{
    static const char text[100] = "two words";
    static const int v[4] = {3, 0, 4, 1};
    printf("%zu %zu %zu\n", typed_item(text, 99), other_item(text, 99), constant_item(text, 99));
    printf("%zu %zu\n", measured_end(text, 99), measured_copy(text, 99));
    printf("%zu %zu %zu\n", measured_step(text, 99), typed_step(text, 99), elvis_step(text, 99));
    printf("%ld\n", sum_elvis(v, 4));
    return 0;
}
"#;

/// What C never runs reads nothing, so it shows no length, and a pointer
/// stepped there does not move (issue #214's comment).
#[test]
fn a_c_expression_that_never_runs_is_no_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "idle",
        &[
            ("idle.h", IDLE_H),
            ("idle.c", IDLE_C),
            ("main.c", IDLE_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "idle.c",
        &[
            ("typed_item", "매개변수 maxlen을"),
            ("other_item", "매개변수 maxlen을"),
            ("constant_item", "매개변수 maxlen을"),
            ("measured_end", "매개변수 maxlen을"),
            ("measured_copy", "매개변수 maxlen을"),
            ("measured_step", "매개변수 maxlen을"),
            ("typed_step", "매개변수 maxlen을"),
            ("elvis_step", "매개변수 maxlen을"),
        ],
        &["sum_elvis"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    refused(
        &sample,
        dir.path(),
        "idle.c:measured_step",
        "매개변수 maxlen을",
    );
}

const TWINS_H: &str = r#"#ifndef TWINS_H
#define TWINS_H
#include <stddef.h>
struct state {
    int done;
    int turns;
};
size_t field_item(const char *s, size_t maxlen);
size_t shift_item(const char *s, size_t maxlen);
size_t cast_item(const char *s, size_t maxlen);
size_t twin_item(const char *s, size_t maxlen);
size_t deep_sibling(const char *s, size_t maxlen);
size_t copied_flag(const char *s, size_t maxlen);
size_t picked_flag(const char *s, size_t maxlen);
size_t returned_flag(const char *s, size_t maxlen);
size_t number_flag(const char *s, size_t maxlen);
size_t field_flag(const char *s, size_t maxlen);
size_t item_flag(const char *s, size_t maxlen);
size_t handed_flag(const char *s, size_t maxlen);
size_t const_flag(const char *s, size_t maxlen);
size_t stored_flag(const char *s, size_t maxlen);
size_t ring_flag(const char *s, size_t maxlen);
size_t table_flag(const char *s, size_t maxlen);
size_t given_flag(const char *s, size_t maxlen, int *flag);
size_t picked_given(const char *s, size_t maxlen, int *flag);
long sum_marked(const int *mask, size_t mask_len, const int *v, size_t n, int *turns);
long sum_made(const int *v, size_t n, int mode, int *turns);
long sum_copied(const int *v, size_t n, int mode);
long sum_filed(const int *v, size_t n, const struct state *st, int *turns);
long sum_found(const int *v, size_t n, int sep, int *turns);
long sum_lettered(const int *v, size_t n, int c, int *turns);
long sum_scored(const int *v, size_t n, int mode);
long sum_twice(const int *v, size_t n, int *out, size_t out_len);
#endif
"#;

/// Loops without a `continue` whose condition reads a flag, or an item of
/// a buffer, by one pointer, and whose body stores to it by another name.
/// The last eight store through one pointer and read through another that
/// leads somewhere else. `given_flag` takes `&*flag`: a parameter put in a
/// pointer as it is counts as an array without a length, whose signature is
/// the model's, and no length is asked for then.
const TWINS_C: &str = r#"#include "twins.h"
#include <ctype.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

struct buf {
    char *to;
};

struct ctx {
    struct state *st;
    int depth;
};

struct ring {
    struct ring *next;
    int done;
};

struct slot {
    int *done;
};

static int more;
static const struct slot table[1] = {{&more}};

static void set_more(void)
{
    *table[0].done = 1;
}

static void finish(struct ctx *c)
{
    c->st->done = 1;
}

static void finish_const(const struct ctx *c)
{
    c->st->done = 1;
}

static void close_ring(struct ring *r)
{
    r->next = r;
}

static int *same(int *p)
{
    return p;
}

static long scale(const struct state *st, int x)
{
    return (long)st->turns * x;
}

size_t field_item(const char *s, size_t maxlen)
{
    struct buf c = {malloc(maxlen + 1)};
    size_t len = 0;
    if (!c.to)
        return 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (i == 0 || c.to[i - 1] != 0)
            c.to[i] = s[i];
        else
            c.to[i] = 0;
        len += c.to[i] != 0;
    }
    free(c.to);
    return len;
}

size_t shift_item(const char *s, size_t maxlen)
{
    char *to = calloc(maxlen + 2, 1);
    size_t len = 0;
    if (!to)
        return 0;
    to[0] = 1;
    for (size_t i = 0; i < maxlen; i++)
        if (to[i] != 0) {
            (to + 1)[i] = s[i];
            len += s[i] != 0;
        }
    free(to);
    return len;
}

size_t cast_item(const char *s, size_t maxlen)
{
    char *to = malloc(maxlen + 1);
    size_t len = 0;
    if (!to)
        return 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (i == 0 || to[i - 1] != 0)
            ((unsigned char *)to)[i] = (unsigned char)s[i];
        else
            to[i] = 0;
        len += to[i] != 0;
    }
    free(to);
    return len;
}

size_t twin_item(const char *s, size_t maxlen)
{
    char *to = calloc(maxlen + 2, 1);
    char *next = to + 1;
    size_t len = 0;
    if (!to)
        return 0;
    to[0] = 1;
    for (size_t i = 0; i < maxlen; i++)
        if (to[i] != 0) {
            next[i] = s[i];
            len += s[i] != 0;
        }
    free(to);
    return len;
}

size_t deep_sibling(const char *s, size_t maxlen)
{
    int *flag = &(int){0};
    int *seen = flag;
    int **pp = &flag;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*seen) {
            if (s[i] == 0)
                **pp = 1;
            else
                len++;
        }
    return len;
}

size_t copied_flag(const char *s, size_t maxlen)
{
    int *flag = calloc(1, sizeof *flag);
    int *seen = flag;
    size_t len = 0;
    if (!flag)
        return 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*seen) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    free(flag);
    return len;
}

size_t picked_flag(const char *s, size_t maxlen)
{
    int on = 0, off = 0;
    int *seen = &on;
    int *flag = maxlen > 3 ? seen : &off;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*seen) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    return len;
}

size_t returned_flag(const char *s, size_t maxlen)
{
    int *flag = calloc(1, sizeof *flag);
    int *seen = same(flag);
    size_t len = 0;
    if (!flag)
        return 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*seen) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    free(flag);
    return len;
}

size_t number_flag(const char *s, size_t maxlen)
{
    int *flag = calloc(1, sizeof *flag);
    int *seen = (int *)(uintptr_t)flag;
    size_t len = 0;
    if (!flag)
        return 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*seen) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    free(flag);
    return len;
}

size_t field_flag(const char *s, size_t maxlen)
{
    struct state *st = calloc(1, sizeof *st);
    struct ctx c;
    size_t len = 0;
    if (!st)
        return 0;
    c.st = st;
    for (size_t i = 0; i < maxlen; i++)
        if (!st->done) {
            if (s[i] == 0)
                c.st->done = 1;
            else
                len++;
        }
    free(st);
    return len;
}

size_t item_flag(const char *s, size_t maxlen)
{
    int done = 0;
    int *all[2] = {&done, &done};
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*all[0]) {
            if (s[i] == 0)
                *all[1] = 1;
            else
                len++;
        }
    return len;
}

size_t handed_flag(const char *s, size_t maxlen)
{
    struct state *st = calloc(1, sizeof *st);
    struct ctx c = {st, 0};
    size_t len = 0;
    if (!st)
        return 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!st->done) {
            if (s[i] == 0)
                finish(&c);
            else
                len++;
        }
    free(st);
    return len;
}

size_t const_flag(const char *s, size_t maxlen)
{
    struct state *st = calloc(1, sizeof *st);
    const struct ctx c = {st, 0};
    size_t len = 0;
    if (!st)
        return 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!st->done) {
            if (s[i] == 0)
                finish_const(&c);
            else
                len++;
        }
    free(st);
    return len;
}

size_t stored_flag(const char *s, size_t maxlen)
{
    struct state *st = calloc(1, sizeof *st);
    struct ctx c = {st, 0};
    struct ctx *at = &c;
    size_t len = 0;
    if (!st)
        return 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!st->done) {
            if (s[i] == 0)
                at->st->done = 1;
            else
                len++;
        }
    free(st);
    return len;
}

size_t ring_flag(const char *s, size_t maxlen)
{
    struct ring *r = calloc(1, sizeof *r);
    size_t len = 0;
    if (!r)
        return 0;
    close_ring(r);
    for (size_t i = 0; i < maxlen; i++)
        if (!r->done) {
            if (s[i] == 0)
                r->next->done = 1;
            else
                len++;
        }
    free(r);
    return len;
}

size_t table_flag(const char *s, size_t maxlen)
{
    size_t len = 0;
    *table[0].done = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*table[0].done) {
            if (s[i] == 0)
                set_more();
            else
                len++;
        }
    return len;
}

size_t given_flag(const char *s, size_t maxlen, int *flag)
{
    int *seen = &*flag;
    size_t len = 0;
    *flag = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*seen) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    return len;
}

size_t picked_given(const char *s, size_t maxlen, int *flag)
{
    int *all[2] = {flag, flag};
    size_t len = 0;
    *flag = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*all[i & 1]) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    return len;
}

long sum_marked(const int *mask, size_t mask_len, const int *v, size_t n, int *turns)
{
    long sum = 0;
    for (size_t i = 0; i < mask_len; i++)
        sum += mask[i];
    for (size_t i = 0; i < n; i++)
        if (mask[0]) {
            sum += v[i];
            *turns = (int)i;
        }
    return sum;
}

long sum_made(const int *v, size_t n, int mode, int *turns)
{
    int *on = malloc(sizeof *on);
    int *seen = on;
    long sum = 0;
    if (!on)
        return 0;
    *on = mode;
    for (size_t i = 0; i < n; i++)
        if (*seen) {
            sum += v[i];
            *turns = (int)i;
        }
    free(on);
    return sum;
}

long sum_copied(const int *v, size_t n, int mode)
{
    int on = mode, turns = 0;
    int *at = &on, *seen = at;
    int *to = &turns, *also = to;
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        if (*seen) {
            sum += v[i];
            *also += 1;
        }
    return sum + *to + *at;
}

long sum_filed(const int *v, size_t n, const struct state *st, int *turns)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        if (!st->done) {
            sum += scale(st, v[i]);
            *turns = (int)i;
        }
    return sum;
}

long sum_found(const int *v, size_t n, int sep, int *turns)
{
    char seps[4] = ",;";
    const char *at = strchr(seps, sep);
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        if (at && *at) {
            sum += v[i];
            *turns = (int)i;
        }
    return sum;
}

long sum_lettered(const int *v, size_t n, int c, int *turns)
{
    long sum = 0;
    for (size_t i = 0; i < n; i++)
        if (isalpha((unsigned char)c)) {
            sum += v[i];
            *turns = (int)i;
        }
    return sum;
}

long sum_scored(const int *v, size_t n, int mode)
{
    const struct state st = {0, mode};
    const struct state *at = &st;
    int *turns = calloc(1, sizeof *turns);
    long sum = 0;
    if (!turns)
        return 0;
    for (size_t i = 0; i < n; i++)
        if (at->turns) {
            sum += scale(at, v[i]);
            *turns += 1;
        }
    sum += *turns;
    free(turns);
    return sum;
}

long sum_twice(const int *v, size_t n, int *out, size_t out_len)
{
    int *seen = calloc(4, sizeof *seen);
    long sum = 0;
    if (!seen)
        return 0;
    for (size_t i = 0; i < out_len; i++)
        out[i] = 0;
    for (size_t i = 0; i < n; i++)
        if (seen[i & 3] == 0) {
            sum += v[i];
            if (out_len)
                out[0] = (int)i;
        }
    free(seen);
    return sum;
}
"#;

const TWINS_MAIN: &str = r#"#include <stdio.h>
#include "twins.h"

int main(void)
{
    static const char text[100] = "two words";
    static const int v[4] = {3, 1, 4, 1};
    const struct state st = {0, 2};
    int flag = 0, turns = 0, out[2];
    printf("%zu %zu %zu %zu\n", field_item(text, 99), shift_item(text, 99), cast_item(text, 99), twin_item(text, 99));
    printf("%zu %zu %zu\n", deep_sibling(text, 99), copied_flag(text, 99), picked_flag(text, 99));
    printf("%zu %zu %zu\n", returned_flag(text, 99), number_flag(text, 99), field_flag(text, 99));
    printf("%zu %zu %zu\n", item_flag(text, 99), handed_flag(text, 99), const_flag(text, 99));
    printf("%zu %zu %zu\n", stored_flag(text, 99), ring_flag(text, 99), table_flag(text, 99));
    printf("%zu %zu\n", given_flag(text, 99, &flag), picked_given(text, 99, &flag));
    printf("%ld %ld\n", sum_marked(v, 4, v, 4, &turns), sum_made(v, 4, 1, &turns));
    printf("%ld %ld\n", sum_copied(v, 4, 1), sum_filed(v, 4, &st, &turns));
    printf("%ld %ld\n", sum_found(v, 4, ';', &turns), sum_lettered(v, 4, 'a', &turns));
    printf("%ld %ld\n", sum_scored(v, 4, 1), sum_twice(v, 4, out, 2));
    return 0;
}
"#;

/// A flag the condition reads through one pointer and the loop changes
/// through another that may lead to the same place ends the reading before
/// maxlen, with no `continue` in the loop (issue #214 and its comment): the
/// other name comes from a copy, a choice, a call, an integer, a struct or
/// an array it was put in. Two pointers that lead to two variables, to what
/// two parameters came with, or to memory made here and handed to nothing,
/// leave the length alone.
#[test]
fn a_c_flag_changed_by_another_pointer_ends_the_reading() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "twins",
        &[
            ("twins.h", TWINS_H),
            ("twins.c", TWINS_C),
            ("main.c", TWINS_MAIN),
        ],
    );
    let report = suggest(&sample, dir.path());
    let wrong = not_as_expected(
        &report,
        "twins.c",
        &[
            ("field_item", "매개변수 maxlen을"),
            ("shift_item", "매개변수 maxlen을"),
            ("cast_item", "매개변수 maxlen을"),
            ("twin_item", "매개변수 maxlen을"),
            ("deep_sibling", "매개변수 maxlen을"),
            ("copied_flag", "매개변수 maxlen을"),
            ("picked_flag", "매개변수 maxlen을"),
            ("returned_flag", "매개변수 maxlen을"),
            ("number_flag", "매개변수 maxlen을"),
            ("field_flag", "매개변수 maxlen을"),
            ("item_flag", "매개변수 maxlen을"),
            ("handed_flag", "매개변수 maxlen을"),
            ("const_flag", "매개변수 maxlen을"),
            ("stored_flag", "매개변수 maxlen을"),
            ("ring_flag", "매개변수 maxlen을"),
            ("table_flag", "매개변수 maxlen을"),
            ("given_flag", "매개변수 maxlen을"),
            ("picked_given", "매개변수 maxlen을"),
        ],
        &[
            "sum_marked",
            "sum_made",
            "sum_copied",
            "sum_filed",
            "sum_found",
            "sum_lettered",
            "sum_scored",
            "sum_twice",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("twins.c:field_item", "매개변수 maxlen을"),
        ("twins.c:deep_sibling", "매개변수 maxlen을"),
        ("twins.c:handed_flag", "매개변수 maxlen을"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const MIXED_H: &str = r#"#ifndef MIXED_H
#define MIXED_H
#include <stddef.h>
size_t mixed_flag(const char *s, size_t maxlen);
size_t mixed_skip(const char *s, size_t maxlen);
size_t mixed_behind(const char *s, size_t maxlen);
size_t mixed_start(const char *s, int from);
long mixed_sized(const int *v, size_t n);
#endif
"#;

/// Flags of the program's own `bool` that the size of an array sets, which
/// clang shows as text only. The last changes nothing.
const MIXED_C: &str = r#"#include "mixed.h"

typedef enum { no, yes, maybe } bool, *boolp;

size_t mixed_flag(const char *s, size_t maxlen)
{
    bool done = no;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                (void)(int (*[1])[(done = yes)]){0};
            else
                len++;
        }
    return len;
}

size_t mixed_skip(const char *s, size_t maxlen)
{
    bool done = no;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        if (done)
            continue;
        if (s[i] == 0)
            (void)(int (*[1])[(done = yes)]){0};
        else
            len++;
    }
    return len;
}

size_t mixed_behind(const char *s, size_t maxlen)
{
    bool done = no;
    boolp stop = &done;
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*stop) {
            if (s[i] == 0) {
                int row[(*stop = yes)];
                row[0] = 0;
                len += (size_t)row[0];
            } else
                len++;
        }
    return len;
}

size_t mixed_start(const char *s, int from)
{
    bool held = (bool)from;
    boolp by = &held;
    size_t k = 0;
    for (size_t i = *by; s[i]; i++) {
        int row[(held = yes)];
        row[0] = 1;
        k += (size_t)row[0];
    }
    return k;
}

long mixed_sized(const int *v, size_t n)
{
    bool some = (bool)(n > 1);
    int last[(bool)(n > 1) + 1];
    long sum = 0;
    last[0] = 0;
    for (size_t i = 0; i < n; i++)
        if (some) {
            sum += v[i];
            last[0]++;
        }
    return sum + last[0];
}
"#;

const MIXED_MAIN: &str = r#"#include <stdio.h>
#include "mixed.h"

int main(void)
{
    const char text[] = "'quoted";
    const int numbers[3] = {1, 2, 3};
    printf("%zu %zu %zu\n", mixed_flag(text, sizeof text), mixed_skip(text, sizeof text), mixed_behind(text, sizeof text));
    printf("%zu %ld\n", mixed_start(text, 1), mixed_sized(numbers, 3));
    return 0;
}
"#;

/// The rules of issues #193 and #214 in one loop: a flag of the program's
/// own `bool`, by its name and behind a pointer, set in the size of an
/// array. The store takes the evidence of the function whatever the type
/// of the flag; a size that only casts to that `bool` (`(bool)(n > 1) +
/// 1`) neither stores nor calls, and the loop keeps its length.
#[test]
fn a_c_flag_of_the_programs_own_bool_set_in_a_type_ends_the_reading() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "mixed",
        &[
            ("mixed.h", MIXED_H),
            ("mixed.c", MIXED_C),
            ("main.c", MIXED_MAIN),
        ],
    );
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "mixed.c",
        &[
            ("mixed_flag", "매개변수 maxlen을"),
            ("mixed_skip", "매개변수 maxlen을"),
            ("mixed_behind", "매개변수 maxlen을"),
            ("mixed_start", "char 포인터"),
        ],
        &["mixed_sized"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

const HIDDEN_H: &str = r#"#ifndef HIDDEN_H
#define HIDDEN_H
#include <stddef.h>
size_t kept_number(const char *s, size_t maxlen);
size_t handed_number(const char *s, size_t maxlen);
size_t returned_number(const char *s, size_t maxlen);
size_t given_number(const char *s, size_t maxlen);
size_t set_by_number(const char *s, size_t maxlen);
size_t kept_bytes(const char *s, size_t maxlen);
size_t kept_size(const char *s, size_t maxlen);
size_t cast_const(const char *s, size_t maxlen);
size_t cast_const_deep(const char *s, size_t maxlen);
size_t found_const(const char *s, size_t maxlen);
size_t cast_const_picked(const char *s, size_t maxlen, int pick);
size_t read_const(const char *s, size_t maxlen);
size_t counted_size(const char *s, size_t maxlen);
size_t set_before(const char *s, size_t maxlen);
#endif
"#;

/// A flag the loop sets at a zero byte, read or set by a way that its name
/// and the types on the way do not show: its address kept as a number, in
/// bytes, or handed as a pointer to `const` to what takes that off. The
/// last three read the flag the same ways, but no turn changes it.
const HIDDEN_C: &str = r#"#include "hidden.h"
#include <stdint.h>
#include <string.h>

static int set_there(uintptr_t at)
{
    return *(const int *)at;
}

static void set_at(uintptr_t at)
{
    *(int *)at = 1;
}

static uintptr_t address_of(const int *p)
{
    return (uintptr_t)p;
}

static void address_to(const int *p, uintptr_t *to)
{
    *to = (uintptr_t)p;
}

size_t kept_number(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    uintptr_t at = (uintptr_t)&done;
    for (size_t i = 0; i < maxlen; i++)
        if (!*(int *)at) {
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    return len;
}

size_t handed_number(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    uintptr_t at = (uintptr_t)&done;
    for (size_t i = 0; i < maxlen; i++)
        if (!set_there(at)) {
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    return len;
}

size_t returned_number(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    uintptr_t at = address_of(&done);
    for (size_t i = 0; i < maxlen; i++)
        if (!*(int *)at) {
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    return len;
}

size_t given_number(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    uintptr_t at;
    address_to(&done, &at);
    for (size_t i = 0; i < maxlen; i++)
        if (!*(int *)at) {
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    return len;
}

size_t set_by_number(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    uintptr_t at = (uintptr_t)&done;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                set_at(at);
            else
                len++;
        }
    return len;
}

struct view {
    const int *flag;
};

static int view_set(const char *raw)
{
    return *((const struct view *)raw)->flag;
}

size_t kept_bytes(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    int *flag = &done;
    struct view view = {&done};
    const char *raw = (const char *)&view;
    for (size_t i = 0; i < maxlen; i++)
        if (!view_set(raw)) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    return len;
}

size_t kept_size(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++) {
        char room[done + 1];
        if (sizeof room == 1) {
            if (s[i] == 0)
                done = 1;
            else
                len++;
        }
    }
    return len;
}

static void mark(const int *flag)
{
    *(int *)flag = 1;
}

static void mark_deep(const int *flag)
{
    mark(flag);
}

static void end_at(const char *text, char c)
{
    char *at = strchr(text, c);
    if (at)
        *at = 0;
}

size_t cast_const(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                mark(&done);
            else
                len++;
        }
    return len;
}

size_t cast_const_deep(const char *s, size_t maxlen)
{
    size_t len = 0;
    int done = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                mark_deep(&done);
            else
                len++;
        }
    return len;
}

size_t found_const(const char *s, size_t maxlen)
{
    size_t len = 0;
    char more[2] = "y";
    for (size_t i = 0; i < maxlen; i++)
        if (more[0]) {
            if (s[i] == 0)
                end_at(more, 'y');
            else
                len++;
        }
    return len;
}

size_t cast_const_picked(const char *s, size_t maxlen, int pick)
{
    size_t len = 0;
    int done = 0;
    void (*to_mark)(const int *) = pick ? mark : mark_deep;
    for (size_t i = 0; i < maxlen; i++)
        if (!done) {
            if (s[i] == 0)
                to_mark(&done);
            else
                len++;
        }
    return len;
}

static int twice(const int *flag)
{
    return 2 * *flag;
}

size_t read_const(const char *s, size_t maxlen)
{
    size_t len = 0;
    int more = 1;
    for (size_t i = 0; i < maxlen; i++)
        if (more) {
            if (s[i] == 0)
                len += (size_t)twice(&more);
            else
                len++;
        }
    return len;
}

size_t counted_size(const char *s, size_t maxlen)
{
    size_t len = 0;
    char room[4];
    for (size_t i = 0; i < maxlen; i++)
        if (sizeof room == 4) {
            if (s[i] == 0)
                len += 2;
            else
                len++;
        }
    return len;
}

size_t set_before(const char *s, size_t maxlen)
{
    size_t len = 0;
    int more = 0;
    mark(&more);
    for (size_t i = 0; i < maxlen; i++)
        if (more) {
            if (s[i] == 0)
                len += 2;
            else
                len++;
        }
    return len;
}
"#;

const HIDDEN_MAIN: &str = r#"#include <stdio.h>
#include "hidden.h"

int main(void)
{
    const char text[] = "ab\0cd";
    printf("%zu %zu %zu\n", kept_number(text, 5), handed_number(text, 5), returned_number(text, 5));
    printf("%zu %zu %zu %zu\n", given_number(text, 5), set_by_number(text, 5), kept_bytes(text, 5), kept_size(text, 5));
    printf("%zu %zu %zu %zu\n", cast_const(text, 5), cast_const_deep(text, 5), found_const(text, 5), cast_const_picked(text, 5, 1));
    printf("%zu %zu %zu\n", read_const(text, 5), counted_size(text, 5), set_before(text, 5));
    return 0;
}
"#;

/// Issue #121 (the reviews of PR #354 and PR #357): a loop that stops
/// reading at a zero byte by a flag shows no length, by whatever way it
/// reads or sets the flag. C calls each with a `maxlen` past the buffer,
/// which the bind would hand to the core as the buffer's length. Before the
/// fix every one of the first eleven was a candidate: an address was
/// followed only while it was a pointer, and a callee's `const` was taken
/// at its word.
#[test]
fn a_c_flag_behind_a_number_or_a_cast_const_ends_the_reading() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "hidden",
        &[
            ("hidden.h", HIDDEN_H),
            ("hidden.c", HIDDEN_C),
            ("main.c", HIDDEN_MAIN),
        ],
    );
    let out: Vec<(&str, &str)> = [
        "kept_number",
        "handed_number",
        "returned_number",
        "given_number",
        "set_by_number",
        "kept_bytes",
        "kept_size",
        "cast_const",
        "cast_const_deep",
        "found_const",
        "cast_const_picked",
    ]
    .map(|name| (name, "매개변수 maxlen을"))
    .to_vec();
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "hidden.c",
        &out,
        &["read_const", "counted_size", "set_before"],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for id in ["hidden.c:kept_number", "hidden.c:cast_const"] {
        refused(&sample, dir.path(), id, "매개변수 maxlen을");
    }
}

const SHARED_H: &str = r#"#ifndef SHARED_H
#define SHARED_H
#include <stddef.h>
size_t one_flag(const char *s, size_t maxlen);
size_t one_flag_named(const char *s, size_t maxlen);
size_t one_flag_deep(const char *s, size_t maxlen);
size_t one_flag_later(const char *s, size_t maxlen);
size_t one_flag_filed(const char *s, size_t maxlen);
size_t two_flags(const char *s, size_t maxlen);
size_t one_sum(const char *s, size_t maxlen);
size_t one_read(const char *s, size_t maxlen);
size_t item_after(const char *s, size_t maxlen);
size_t item_after_if(const char *s, size_t maxlen);
size_t item_after_step(const char *s, size_t maxlen);
size_t item_before(const char *s, size_t maxlen);
size_t item_in_for(const char *s, size_t maxlen);
#endif
"#;

/// A function of the project handed one address twice, and items stored
/// after the index went on: both are what a later turn reads.
const SHARED_C: &str = r#"#include "shared.h"
#include <stdlib.h>

static size_t count_two(const char *s, size_t maxlen, const int *seen, int *flag)
{
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (!*seen) {
            if (s[i] == 0)
                *flag = 1;
            else
                len++;
        }
    return len;
}

static size_t count_through(const char *s, size_t maxlen, const int *seen, int *flag)
{
    return count_two(s, maxlen, seen, flag);
}

static size_t sum_two(const char *s, size_t maxlen, const int *from, int *to)
{
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++) {
        len += s[i] != 0;
        *to = *from + 1;
    }
    return len;
}

static size_t sum_read(const char *s, size_t maxlen, const int *a, const int *b)
{
    size_t len = 0;
    for (size_t i = 0; i < maxlen; i++)
        if (*a == *b)
            len += s[i] != 0;
    return len;
}

size_t one_flag(const char *s, size_t maxlen)
{
    int done = 0;
    return count_two(s, maxlen, &done, &done);
}

size_t one_flag_named(const char *s, size_t maxlen)
{
    int done = 0;
    const int *seen = &done;
    return count_two(s, maxlen, seen, &done);
}

size_t one_flag_deep(const char *s, size_t maxlen)
{
    int done = 0;
    return count_through(s, maxlen, &done, &done);
}

size_t one_flag_later(const char *s, size_t maxlen)
{
    return one_flag(s, maxlen);
}

struct flags {
    int *seen;
    int *flag;
};

size_t one_flag_filed(const char *s, size_t maxlen)
{
    int done = 0;
    struct flags at = {&done, &done};
    return count_two(s, maxlen, at.seen, at.flag);
}

size_t two_flags(const char *s, size_t maxlen)
{
    int seen = 0, done = 0;
    return count_through(s, maxlen, &seen, &done) + (size_t)done;
}

size_t one_sum(const char *s, size_t maxlen)
{
    int sum = 0;
    return sum_two(s, maxlen, &sum, &sum) + (size_t)sum;
}

size_t one_read(const char *s, size_t maxlen)
{
    int k = 1;
    return sum_read(s, maxlen, &k, &k);
}

size_t item_after(const char *s, size_t maxlen)
{
    char *seen = calloc(maxlen + 1, 1);
    size_t len = 0, i = 0;
    if (!seen)
        return 0;
    while (i < maxlen) {
        char stop = 1;
        if (!seen[i]) {
            stop = s[i] == 0;
            len++;
        }
        i++;
        seen[i] = stop;
    }
    free(seen);
    return len;
}

size_t item_after_if(const char *s, size_t maxlen)
{
    char *seen = calloc(maxlen + 1, 1);
    size_t len = 0, i = 0;
    if (!seen)
        return 0;
    while (i < maxlen) {
        char stop = 1;
        if (!seen[i]) {
            stop = s[i] == 0;
            len++;
        }
        if (i++ < maxlen)
            seen[i] = stop;
    }
    free(seen);
    return len;
}

size_t item_after_step(const char *s, size_t maxlen)
{
    char *seen = calloc(maxlen + 1, 1);
    size_t len = 0;
    char stop = 0;
    if (!seen)
        return 0;
    for (size_t i = 0; i < maxlen; i++, seen[i] = stop) {
        stop = 1;
        if (!seen[i]) {
            stop = s[i] == 0;
            len++;
        }
    }
    free(seen);
    return len;
}

size_t item_before(const char *s, size_t maxlen)
{
    char *seen = calloc(maxlen + 1, 1);
    size_t len = 0, i = 0;
    if (!seen)
        return 0;
    while (i < maxlen) {
        if (!seen[i])
            len += s[i] != 0;
        seen[i] = 1;
        i++;
    }
    free(seen);
    return len;
}

size_t item_in_for(const char *s, size_t maxlen)
{
    char *seen = calloc(maxlen + 1, 1);
    size_t len = 0;
    if (!seen)
        return 0;
    for (size_t i = 0, j = 1; i < maxlen; i++, j++) {
        if (!seen[i])
            len += s[i] != 0;
        seen[i] = (char)j;
    }
    free(seen);
    return len;
}
"#;

const SHARED_MAIN: &str = r#"#include <stdio.h>
#include "shared.h"

int main(void)
{
    const char text[] = "ab\0cd";
    printf("%zu %zu %zu %zu %zu\n", one_flag(text, 5), one_flag_named(text, 5), one_flag_deep(text, 5), one_flag_later(text, 5), one_flag_filed(text, 5));
    printf("%zu %zu %zu\n", two_flags(text, 5), one_sum(text, 5), one_read(text, 5));
    printf("%zu %zu %zu %zu %zu\n", item_after(text, 5), item_after_if(text, 5), item_after_step(text, 5), item_before(text, 5), item_in_for(text, 5));
    return 0;
}
"#;

/// Issue #121: the bind refuses overlapping buffers, a call inside the
/// project does not, so a function handed one address twice shows a length
/// only when it does with any two of its pointers leading to one place
/// (`one_sum` and `one_read` do: no condition on the way to `s[i]` reads
/// what the loop stores). And `seen[i] = ..` after `i++` is the item the
/// next turn reads. Before the fix every function here was a candidate.
#[test]
fn a_c_place_reached_twice_ends_the_reading() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "shared",
        &[
            ("shared.h", SHARED_H),
            ("shared.c", SHARED_C),
            ("main.c", SHARED_MAIN),
        ],
    );
    let out: Vec<(&str, &str)> = [
        "one_flag",
        "one_flag_named",
        "one_flag_deep",
        "one_flag_later",
        "one_flag_filed",
        "item_after",
        "item_after_if",
        "item_after_step",
    ]
    .map(|name| (name, "매개변수 maxlen을"))
    .to_vec();
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "shared.c",
        &out,
        &[
            "two_flags",
            "one_sum",
            "one_read",
            "item_before",
            "item_in_for",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for id in ["shared.c:one_flag_deep", "shared.c:item_after"] {
        refused(&sample, dir.path(), id, "매개변수 maxlen을");
    }
}

const CUT_H: &str = r#"#ifndef CUT_H
#define CUT_H
#include <stddef.h>
long cut_packed(const int *p, int n);
long cut_packed_held(const int *p, int n);
long cut_bits(const int *p, int n);
long kept_long(const int *p, int n);
long kept_enum_index(const int *p, int n);
size_t from_signed(const char *s, int from);
size_t from_less(const char *s, size_t off);
size_t from_sum(const char *s, size_t base, int from);
size_t from_minus(const char *s, unsigned off);
size_t from_step(const char *s, int from);
size_t from_handed(const char *s, int from);
size_t past_unsigned(const char *s, unsigned skip, size_t more);
size_t past_masked(const char *s, int from);
size_t past_measured(const char *s);
size_t past_distance(const char *s);
size_t past_prefix(const char *s);
#endif
"#;

/// Lengths cut short by a type narrower than `int`, and pointers moved by a
/// negative number made large.
const CUT_C: &str = r#"#include "cut.h"
#include <string.h>

typedef enum __attribute__((packed)) { off, on } tiny;
enum plain { first, second };

long cut_packed(const int *p, int n)
{
    long s = 0;
    for (int i = 0; i < (tiny)n; i++)
        s += p[i];
    return s;
}

long cut_packed_held(const int *p, int n)
{
    long s = 0;
    tiny m = (tiny)n;
    for (int i = 0; i < m; i++)
        s += p[i];
    return s;
}

long cut_bits(const int *p, int n)
{
    long s = 0;
    for (int i = 0; i < (unsigned _BitInt(4))n; i++)
        s += p[i];
    return s;
}

long kept_long(const int *p, int n)
{
    long s = 0;
    for (long i = 0; i < (long)n; i++)
        s += p[i];
    return s;
}

long kept_enum_index(const int *p, int n)
{
    long s = 0;
    for (enum plain i = first; (int)i < n; i++)
        s += p[i];
    return s;
}

static size_t to_end(const char *q)
{
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k;
}

size_t from_signed(const char *s, int from)
{
    const char *q = s + (size_t)from;
    while (*q)
        q++;
    return (size_t)(q - s);
}

size_t from_less(const char *s, size_t off)
{
    const char *q = s + (off - 1);
    while (*q)
        q++;
    return (size_t)(q - s);
}

size_t from_sum(const char *s, size_t base, int from)
{
    const char *q = s + (base + from);
    while (*q)
        q++;
    return (size_t)(q - s);
}

size_t from_minus(const char *s, unsigned off)
{
    const char *q = s + -off;
    while (*q)
        q++;
    return (size_t)(q - s);
}

size_t from_step(const char *s, int from)
{
    size_t k = 0;
    s += (size_t)from;
    while (*s++)
        k++;
    return k;
}

size_t from_handed(const char *s, int from)
{
    return strlen(s + (size_t)from);
}

size_t past_unsigned(const char *s, unsigned skip, size_t more)
{
    const char *q = s + (skip + 2 * more);
    while (*q)
        q++;
    return (size_t)(q - s) + to_end("ab");
}

size_t past_masked(const char *s, int from)
{
    return strlen(s + (size_t)(from & 3));
}

size_t past_measured(const char *s)
{
    const char *q = s + strlen(s) / 2;
    while (*q)
        q++;
    return (size_t)(q - s);
}

size_t past_distance(const char *s)
{
    const char *at = strchr(s, ',');
    const char *q = s + (size_t)((at ? at : s) - s);
    while (*q)
        q++;
    return (size_t)(q - s);
}

size_t past_prefix(const char *s)
{
    const char *q = s + (sizeof("ab") - 1);
    while (*q)
        q++;
    return (size_t)(q - s);
}
"#;

const CUT_MAIN: &str = r#"#include <stdio.h>
#include "cut.h"

int main(void)
{
    const int v[3] = {1, 2, 3};
    const char text[] = "ab,cd";
    printf("%ld %ld %ld %ld %ld\n", cut_packed(v, 3), cut_packed_held(v, 3), cut_bits(v, 3), kept_long(v, 3), kept_enum_index(v, 3));
    printf("%zu %zu %zu %zu %zu %zu\n", from_signed(text + 1, -1), from_less(text + 1, 0), from_sum(text + 1, 0, -1), from_minus(text, 0), from_step(text + 1, -1), from_handed(text + 1, -1));
    printf("%zu %zu %zu %zu %zu\n", past_unsigned(text, 1, 0), past_masked(text, 5), past_measured(text), past_distance(text), past_prefix(text));
    return 0;
}
"#;

/// Issue #121: `(tiny)n` for an enum of one byte counts to 255 at most, and
/// `s + (size_t)from` for a negative `from` starts before the string, where
/// the bind hands the core nothing. Before the fix the first nine were
/// candidates: an unknown type was taken for one as wide as an `int`, and
/// an offset for what its type says. What stays: an offset made of unsigned
/// values, of a masked one, of the distance between two pointers, and of a
/// size less one.
#[test]
fn a_c_number_cut_short_or_made_large_is_no_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "cut",
        &[("cut.h", CUT_H), ("cut.c", CUT_C), ("main.c", CUT_MAIN)],
    );
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "cut.c",
        &[
            ("cut_packed", "매개변수 n을"),
            ("cut_packed_held", "매개변수 n을"),
            ("cut_bits", "매개변수 n을"),
            ("from_signed", "char 포인터"),
            ("from_less", "char 포인터"),
            ("from_sum", "char 포인터"),
            ("from_minus", "char 포인터"),
            ("from_step", "char 포인터"),
            ("from_handed", "char 포인터"),
        ],
        &[
            "kept_long",
            "kept_enum_index",
            "past_unsigned",
            "past_masked",
            "past_measured",
            "past_distance",
            "past_prefix",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

const DOWNS_H: &str = r#"#ifndef DOWNS_H
#define DOWNS_H
#include <stddef.h>
long down_tested(const int *p, int n);
long down_while(const int *p, size_t n);
long down_self(const int *p, int n);
long down_from_last(const int *p, int n);
long down_below(const int *p, int n);
long down_below_self(const int *p, int n);
long down_twice(const int *p, int n);
long down_both(const int *p, int n);
long down_both_skip(const int *p, int n);
long down_beside(const int *p, int n);
long down_written(const int *p, int n);
long down_do(const int *p, int n);
long up_plus(const int *p, int n);
long up_written(const int *p, int n);
size_t walk_plus(const char *s);
size_t walk_else(const char *s);
size_t walk_index(const char *s);
long down_half(const int *p, int n);
long down_short(const int *p, int n);
long down_past(const int *p, int n);
long down_two(const int *p, int n);
long down_grown(const int *p, int n);
long down_again(const int *p, int n);
long down_flag(const int *p, int n);
long down_left(const int *p, int n);
long down_skipped(const int *p, int n);
long down_maybe(const int *p, int n, int more);
long down_early(const int *p, int n);
long down_small(const int *p, unsigned char n);
long down_cut_last(const int *p, int n);
long down_cut_index(const int *p, int n);
long down_never(const int *p, int n);
size_t walk_escape(const char *s);
size_t walk_inner(const char *s);
size_t walk_back(const char *s);
size_t walk_two(const char *s);
#endif
"#;

/// Loops that go through all the n items another way than `for (i = 0; i <
/// n; i++)`, and loops to a NUL that go one on by more than one way. Then
/// the same with fewer items, or with a step past the NUL.
const DOWNS_C: &str = r#"#include "downs.h"

long down_tested(const int *p, int n)
{
    long s = 0;
    for (int i = n; i-- > 0;)
        s = s * 3 + p[i];
    return s;
}

long down_while(const int *p, size_t n)
{
    long s = 0;
    size_t i = n;
    while (i-- > 0)
        s = s * 3 + p[i];
    return s;
}

long down_self(const int *p, int n)
{
    long s = 0;
    while (n-- > 0)
        s = s * 3 + p[n];
    return s;
}

long down_from_last(const int *p, int n)
{
    long s = 0;
    for (int i = n - 1; i >= 0; i--)
        s = s * 3 + p[i];
    return s;
}

long down_below(const int *p, int n)
{
    long s = 0;
    for (int i = n; i > 0; --i)
        s = s * 3 + p[i - 1];
    return s;
}

long down_below_self(const int *p, int n)
{
    long s = 0;
    while (n > 0) {
        s = s * 3 + p[n - 1];
        n--;
    }
    return s;
}

long down_twice(const int *p, int n)
{
    long s = 0;
    int i;
    for (i = n; i-- > 0;)
        s += p[i];
    for (i = n - 1; 0 <= i; i--)
        s = s * 3 + p[i];
    return s;
}

long down_both(const int *p, int n)
{
    long s = 0;
    for (; n > 0; n--, p++)
        s += *p;
    return s;
}

long down_both_skip(const int *p, int n)
{
    long s = 0;
    for (; n > 0; n--, p++) {
        if (*p < 0)
            continue;
        s += *p;
    }
    return s;
}

long down_beside(const int *p, int n)
{
    long s = 0;
    while (n > 0) {
        s += *p++;
        n--;
    }
    return s;
}

long down_written(const int *p, int n)
{
    long s = 0;
    while (n != 0) {
        s += *p;
        p = p + 1;
        n = n - 1;
    }
    return s;
}

long down_do(const int *p, int n)
{
    long s = 0;
    if (n <= 0)
        return 0;
    do {
        s += *p++;
        n -= 1;
    } while (n > 0);
    return s;
}

long up_plus(const int *p, int n)
{
    long s = 0;
    for (int i = 0; i < n; i += 1)
        s += p[i];
    return s;
}

long up_written(const int *p, int n)
{
    long s = 0;
    for (int i = 0; i < n; i = i + 1)
        s += p[i];
    return s;
}

size_t walk_plus(const char *s)
{
    size_t k = 0;
    while (*s) {
        k++;
        s += 1;
    }
    return k;
}

size_t walk_else(const char *s)
{
    size_t k = 0;
    while (*s != '\0') {
        if (*s == ' ')
            s++;
        else {
            k++;
            s++;
        }
    }
    return k;
}

size_t walk_index(const char *s)
{
    size_t k = 0;
    int i = 0;
    while (s[i]) {
        if (s[i] == ' ') {
            i++;
            continue;
        }
        k++;
        i = i + 1;
    }
    return k;
}

long down_half(const int *p, int n)
{
    long s = 0;
    for (int i = n / 2; i-- > 0;)
        s += p[i];
    return s;
}

long down_short(const int *p, int n)
{
    long s = 0;
    for (int i = n - 1; i-- > 0;)
        s += p[i];
    return s;
}

long down_past(const int *p, int n)
{
    long s = 0;
    for (int i = n; i >= 0; i--)
        if (i)
            s += p[i - 1];
    return s;
}

long down_two(const int *p, int n)
{
    long s = 0;
    while (n > 0) {
        s += *p++;
        n -= 2;
    }
    return s;
}

long down_grown(const int *p, int n)
{
    long s = 0;
    int m = n;
    m -= 2;
    for (int i = m; i-- > 0;)
        s += p[i];
    return s;
}

long down_again(const int *p, int n)
{
    long s = 0;
    int i = n;
    if (n > 3)
        i = 3;
    while (i-- > 0)
        s += p[i];
    return s;
}

long down_flag(const int *p, int n)
{
    long s = 0;
    int done = 0;
    for (int i = n; i-- > 0;)
        if (!done) {
            s += p[i];
            done = s > 9;
        }
    return s;
}

long down_left(const int *p, int n)
{
    long s = 0;
    for (int i = n - 1; i >= 0; i--) {
        if (p[i] == 0)
            break;
        s += p[i];
    }
    return s;
}

long down_skipped(const int *p, int n)
{
    long s = 0;
    while (n > 0) {
        n--;
        if (n & 1)
            continue;
        s += *p++;
    }
    return s;
}

long down_maybe(const int *p, int n, int more)
{
    long s = 0;
    int i = 0;
    for (more && (i = n); i-- > 0;)
        s += p[i];
    return s;
}

long down_early(const int *p, int n)
{
    long s = 0;
    while (n > 0) {
        n--;
        if (n)
            s += p[n - 1];
    }
    return s;
}

long down_small(const int *p, unsigned char n)
{
    long s = 0;
    for (unsigned char i = n - 1; i >= 1; i--)
        s = s * 3 + p[i];
    return s;
}

long down_cut_last(const int *p, int n)
{
    long s = 0;
    for (unsigned char i = (unsigned char)(n - 1); i > 0; i--)
        s = s * 3 + p[i];
    return s;
}

long down_cut_index(const int *p, int n)
{
    long s = 0;
    for (int i = n; i > 0; i--)
        s = s * 3 + p[(unsigned char)(i - 1)];
    return s;
}

long down_never(const int *p, int n)
{
    long s = 0;
    for (unsigned i = (unsigned)n - 1; i > -1; i--)
        s = s * 3 + p[i];
    return s;
}

size_t walk_escape(const char *s)
{
    size_t k = 0;
    while (*s) {
        if (*s == '\\' && s[1])
            s++;
        s++;
        k++;
    }
    return k;
}

size_t walk_inner(const char *s)
{
    size_t k = 0;
    while (*s) {
        while (*s == ' ' && s[1])
            s++;
        s++;
        k++;
    }
    return k;
}

size_t walk_back(const char *s)
{
    size_t k = 0;
    while (*s) {
        if (k == 2)
            s--;
        else
            s++;
        k++;
    }
    return k;
}

size_t walk_two(const char *s)
{
    size_t k = 0;
    while (*s) {
        if (*s == 'a') {
            s++;
            if (*s == 'b') {
                s++;
                continue;
            }
        } else
            s++;
        k++;
    }
    return k;
}
"#;

const DOWNS_MAIN: &str = r#"#include <stdio.h>
#include "downs.h"

int main(void)
{
    const int v[4] = {4, -1, 7, 2};
    const char text[] = "ab c";
    printf("%ld %ld %ld %ld %ld %ld\n", down_tested(v, 4), down_while(v, 4), down_self(v, 4), down_from_last(v, 4), down_below(v, 4), down_below_self(v, 4));
    printf("%ld %ld %ld %ld %ld %ld\n", down_twice(v, 4), down_both(v, 4), down_both_skip(v, 4), down_beside(v, 4), down_written(v, 4), down_do(v, 4));
    printf("%ld %ld %zu %zu %zu\n", up_plus(v, 4), up_written(v, 4), walk_plus(text), walk_else(text), walk_index(text));
    printf("%ld %ld %ld %ld %ld %ld\n", down_half(v, 4), down_short(v, 4), down_past(v, 4), down_two(v, 4), down_grown(v, 4), down_again(v, 4));
    printf("%ld %ld %ld %ld %ld\n", down_flag(v, 4), down_left(v, 4), down_skipped(v, 4), down_maybe(v, 4, 1), down_early(v, 4));
    printf("%ld %ld %ld %ld\n", down_small(v, 4), down_cut_last(v, 4), down_cut_index(v, 4), down_never(v, 4));
    printf("%zu %zu %zu\n", walk_escape(text), walk_inner(text), walk_two(text));
    return walk_back("") != 0;
}
"#;

/// Issue #113: a loop that goes down to zero reaches the n-th item as one
/// that goes up to n does, `i += 1` and `i = i + 1` are `i++`, and a loop to
/// a NUL may go one on in two branches. Before the fix the eighteen of the
/// second list were left out (`boundary`). What reaches fewer items, or may
/// step past the NUL, still is: a start that is not n or n - 1, a count
/// changed elsewhere or by two, a flag the loop sets, a way out of the loop,
/// a `continue` before the pointer's step, a start that may not run, `p[n -
/// 1]` after `n--`, an n - 1 cut to a byte, an unsigned number tested
/// against -1, and two steps on one way through a turn.
#[test]
fn a_c_loop_down_from_n_and_a_walk_by_two_ways_are_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "downs",
        &[
            ("downs.h", DOWNS_H),
            ("downs.c", DOWNS_C),
            ("main.c", DOWNS_MAIN),
        ],
    );
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "downs.c",
        &[
            ("down_half", "매개변수 n을"),
            ("down_short", "매개변수 n을"),
            ("down_past", "매개변수 n을"),
            ("down_two", "매개변수 n을"),
            ("down_grown", "매개변수 n을"),
            ("down_again", "매개변수 n을"),
            ("down_flag", "매개변수 n을"),
            ("down_left", "매개변수 n을"),
            ("down_skipped", "매개변수 n을"),
            ("down_maybe", "매개변수 n을"),
            ("down_early", "매개변수 n을"),
            ("down_cut_last", "매개변수 n을"),
            ("down_cut_index", "매개변수 n을"),
            ("down_never", "매개변수 n을"),
            ("walk_escape", "char 포인터"),
            ("walk_inner", "char 포인터"),
            ("walk_back", "char 포인터"),
            ("walk_two", "char 포인터"),
        ],
        &[
            "down_tested",
            "down_while",
            "down_self",
            "down_from_last",
            "down_below",
            "down_below_self",
            "down_twice",
            "down_both",
            "down_both_skip",
            "down_beside",
            "down_written",
            "down_do",
            "down_small",
            "up_plus",
            "up_written",
            "walk_plus",
            "walk_else",
            "walk_index",
        ],
    );
    assert!(
        wrong.is_empty(),
        "{} not as expected:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let out = rustport().arg("record").arg(&sample).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_text(&out));
    for (id, expect) in [
        ("downs.c:down_early", "매개변수 n을"),
        ("downs.c:walk_two", "char 포인터"),
    ] {
        refused(&sample, dir.path(), id, expect);
    }
}

const HEADED_H: &str = r#"#ifndef SUMS_H
#define SUMS_H
static inline long sum_from(const int *p, int n, bool more)
{
    long s = 0;
    p += more;
    for (int i = 0; i < n; i++)
        s += p[i];
    return s;
}
static inline long sum_all(const int *p, int n)
{
    long s = 0;
    for (int i = 0; i < n; i++)
        s += p[i];
    return s;
}
#endif
"#;

/// Its `bool` may be negative; the one of [`HEADED_MAIN`], read first, is
/// C's.
const HEADED_C: &str = r#"typedef enum { back = -1, here, on } bool;
#include "sums.h"

long through_from(const int *p, int n)
{
    return sum_from(p, n, back);
}

long through_all(const int *p, int n)
{
    return sum_all(p, n);
}
"#;

const HEADED_MAIN: &str = r#"#include <stdbool.h>
#include <stdio.h>
#include "sums.h"

long through_from(const int *p, int n);
long through_all(const int *p, int n);

int main(void)
{
    const int v[4] = {1, 2, 3, 4};
    printf("%ld %ld %ld\n", through_from(v + 1, 3), through_all(v, 4), sum_from(v, 3, true));
    return 0;
}
"#;

/// Issue #121: a function in a header is read in every file that includes it,
/// also in one whose `bool` is the program's own. `p += more`
/// moves back where `bool` is an enum with a -1, so the length goes for
/// both. Before the fix the first file (`main.c`, with C's `bool`) alone
/// said what it is, and `through_from` was a candidate. clang writes the
/// `bool` of `main.c` as `_Bool`, or as `bool` when it has a remark to make
/// on the file: here on a function with no declaration before it, which is
/// turned off.
#[test]
fn a_c_header_function_is_read_for_every_file_that_has_it() {
    let remarked = format!("{HEADED_MAIN}\nint undeclared(void)\n{{\n    return 0;\n}}\n");
    for main in [HEADED_MAIN, remarked.as_str()] {
        let dir = tempfile::tempdir().unwrap();
        let sample = probe_sample(
            dir.path(),
            "headed",
            &[
                ("sums.h", HEADED_H),
                ("headed.c", HEADED_C),
                ("main.c", main),
            ],
        );
        let wrong = not_as_expected(
            &suggest(&sample, dir.path()),
            "headed.c",
            &[("through_from", "매개변수 n을")],
            &["through_all"],
        );
        assert!(wrong.is_empty(), "{main}\n{}", wrong.join("\n"));
    }
}

const SHORTS_H: &str = r#"#ifndef SHORTS_H
#define SHORTS_H
long down_first(const int *p, int n);
long down_in_step(const int *p, int n);
long down_then(const int *p, int n);
long down_beside_count(const int *p, int n);
long down_from_n(const int *p, int n);
#endif
"#;

/// Loops that start at `p[n - 1]`. The first two take the index down before
/// they read, so they never read `p[n - 1]`.
const SHORTS_C: &str = r#"#include "shorts.h"

long down_first(const int *p, int n)
{
    long s = 0;
    for (int i = n - 1; i > 0;) {
        i--;
        s += p[i];
    }
    return s;
}

long down_in_step(const int *p, int n)
{
    long s = 0;
    for (int i = n - 1; i > 0; --i, s += p[i])
        ;
    return s;
}

long down_then(const int *p, int n)
{
    long s = 0;
    for (int i = n - 1; i >= 0;) {
        s += p[i];
        i--;
    }
    return s;
}

long down_beside_count(const int *p, int n)
{
    long s = 0, turns = 0;
    for (int i = n - 1; i >= 0;) {
        s += p[i];
        i--;
        turns++;
    }
    return s * turns;
}

long down_from_n(const int *p, int n)
{
    long s = 0;
    for (int i = n; i > 0;) {
        i--;
        s += p[i];
    }
    return s;
}
"#;

const SHORTS_MAIN: &str = r#"#include <stdio.h>
#include "shorts.h"

int main(void)
{
    const int v[3] = {4, -1, 7};
    printf("%ld %ld\n", down_first(v, 4), down_in_step(v, 4));
    printf("%ld %ld %ld\n", down_then(v, 3), down_beside_count(v, 3), down_from_n(v, 3));
    return 0;
}
"#;

/// Issue #316: a loop down from n - 1 that takes one off before it reads
/// reaches n - 1 items only (`main` hands three and says four), so n is no
/// length. Before the fix the first two were candidates. One that reads
/// first, whatever it counts after that, reaches the n-th item.
#[test]
fn a_c_loop_from_the_last_item_that_steps_first_is_no_length() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "shorts",
        &[
            ("shorts.h", SHORTS_H),
            ("shorts.c", SHORTS_C),
            ("main.c", SHORTS_MAIN),
        ],
    );
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "shorts.c",
        &[
            ("down_first", "매개변수 n을"),
            ("down_in_step", "매개변수 n을"),
        ],
        &["down_then", "down_beside_count", "down_from_n"],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const AGAINS_H: &str = r#"#ifndef AGAINS_H
#define AGAINS_H
long again_while(const int *p, int n);
long again_for(const int *p, int n);
long again_test(const int *p, int n);
long once_outside(const int *p, int n);
long once_copied(const int *p, int n);
long once_nested(const int *p, int n, int rows);
#endif
"#;

/// Loops that count n down beside a pointer stepped by one. In the first
/// three the pointer is the turn's own and starts at `p` again.
const AGAINS_C: &str = r#"#include "agains.h"

long again_while(const int *p, int n)
{
    long s = 0;
    while (n > 0) {
        const int *q = p;
        s += *q++;
        n--;
    }
    return s;
}

long again_for(const int *p, int n)
{
    long s = 0;
    for (; n > 0; n--) {
        const int *q = p;
        s += *q;
        q += 1;
    }
    return s;
}

long again_test(const int *p, int n)
{
    long s = 0;
    while (n-- > 0) {
        const int *q = p, *r = q;
        s += *r++;
    }
    return s;
}

long once_outside(const int *p, int n)
{
    long s = 0;
    const int *q = p;
    while (n > 0) {
        s += *q++;
        n--;
    }
    return s;
}

long once_copied(const int *p, int n)
{
    long s = 0;
    while (n > 0) {
        const int *at = p;
        s += *at;
        p++;
        n--;
    }
    return s;
}

long once_nested(const int *p, int n, int rows)
{
    long s = 0;
    for (int row = 0; row < rows; row++) {
        const int *q = p;
        int left = n;
        while (left > 0) {
            s += *q++;
            left--;
        }
    }
    return s;
}
"#;

const AGAINS_MAIN: &str = r#"#include <stdio.h>
#include "agains.h"

int main(void)
{
    const int one[1] = {5}, v[3] = {4, -1, 7};
    printf("%ld %ld %ld\n", again_while(one, 4), again_for(one, 4), again_test(one, 4));
    printf("%ld %ld %ld\n", once_outside(v, 3), once_copied(v, 3), once_nested(v, 3, 2));
    return 0;
}
"#;

/// Issue #316: a pointer declared in the loop that counts n down is at `p`
/// again every turn, so its `++` reaches `p[0]` only (`main` hands one item
/// and says four). Before the fix the first three were candidates. One
/// declared before the loop, also in a loop around it, walks on.
#[test]
fn a_c_pointer_made_anew_every_turn_is_no_walk_to_n() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "agains",
        &[
            ("agains.h", AGAINS_H),
            ("agains.c", AGAINS_C),
            ("main.c", AGAINS_MAIN),
        ],
    );
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "agains.c",
        &[
            ("again_while", "매개변수 n을"),
            ("again_for", "매개변수 n을"),
            ("again_test", "매개변수 n을"),
        ],
        &["once_outside", "once_copied", "once_nested"],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const TWOSTEP_H: &str = r#"#ifndef TWOSTEP_H
#define TWOSTEP_H
long until_mark(const char *s, int n);
long until_far_mark(const char *s, int n);
long while_named(const char *s, int n);
#endif
"#;

/// A flag set through a pointer to `const`: one function takes the `const`
/// off and another stores. `skip` takes it off too, and nothing stores by
/// what it returns.
const TWOSTEP_C: &str = r#"#include "twostep.h"

static int *unlocked(const int *p)
{
    return (int *)p;
}

static void mark(const int *flag)
{
    *unlocked(flag) = 1;
}

static int *again(const int *p)
{
    return unlocked(p);
}

static void put(int *to)
{
    *to = 1;
}

static void far_mark(const int *flag)
{
    put(again(flag));
}

static char *skip(const char *s)
{
    while (*s == ' ')
        s++;
    return (char *)s;
}

static int initial(const char *s)
{
    return skip(s)[0];
}

long until_mark(const char *s, int n)
{
    int done = 0;
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                mark(&done);
            else
                k++;
        }
    return k;
}

long until_far_mark(const char *s, int n)
{
    int done = 0;
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                far_mark(&done);
            else
                k++;
        }
    return k;
}

long while_named(const char *s, int n)
{
    char name[4] = " b";
    long k = 0;
    for (int i = 0; i < n; i++)
        if (name[0] == ' ')
            k += s[i] == initial(name);
    return k;
}
"#;

const TWOSTEP_MAIN: &str = r#"#include <stdio.h>
#include "twostep.h"

int main(void)
{
    printf("%ld %ld %ld\n", until_mark("ab", 9), until_far_mark("ab", 9), while_named("abb", 3));
    return 0;
}
"#;

/// Issue #316: a function that stores by what another one took the `const`
/// off changes what it is handed (`main` hands three bytes and says nine: C
/// stops at the NUL). Before the fix the first two were candidates. Taking a
/// `const` off alone changes nothing.
#[test]
fn a_c_const_taken_off_by_another_function_is_still_off() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "twostep",
        &[
            ("twostep.h", TWOSTEP_H),
            ("twostep.c", TWOSTEP_C),
            ("main.c", TWOSTEP_MAIN),
        ],
    );
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "twostep.c",
        &[
            ("until_mark", "매개변수 n을"),
            ("until_far_mark", "매개변수 n을"),
        ],
        &["while_named"],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const RECASTS_H: &str = r#"#ifndef RECASTS_H
#define RECASTS_H
long by_member(const char *s, int n);
long by_first_member(const char *s, int n);
long by_part(const char *s, int n);
long by_struct(const char *s, int n);
long by_copy(const char *s, int n);
long by_number(const char *s, int n);
long by_copied_number(const char *s, int n);
long by_nothing(const char *s, int n);
#endif
"#;

/// A flag set through a pointer that lost its `const`, or became a number,
/// without a cast. `by_nothing` hands its name to a function that puts it in
/// a union with no such member and copies the text.
const RECASTS_C: &str = r#"#include "recasts.h"
#include <string.h>

typedef union {
    const int *in;
    int *out;
} both;

union address {
    int *at;
    unsigned long n;
};

struct view {
    int *to;
};

static void set_member(const int *flag)
{
    both b;
    b.in = flag;
    *b.out = 1;
}

static void set_first(const int *flag)
{
    both b = {flag};
    *b.out = 1;
}

static void set_part(const int *flag)
{
    union {
        struct {
            const int *p;
        } in;
        struct {
            int *p;
        } out;
    } b;
    b.in.p = flag;
    *b.out.p = 1;
}

static void set_view(struct view v)
{
    *v.to = 1;
}

static void set_struct(const int *flag)
{
    struct view v = {(int *)flag};
    set_view(v);
}

static void set_copy(const int *flag)
{
    int *to;
    memcpy(&to, &flag, sizeof to);
    *to = 1;
}

static unsigned long number_of(int *flag)
{
    union address a;
    a.at = flag;
    return a.n;
}

static unsigned long copied_number(int *flag)
{
    unsigned long n;
    memcpy(&n, &flag, sizeof n);
    return n;
}

static void set_at(unsigned long at)
{
    *(int *)at = 1;
}

static int letters(const char *text)
{
    union {
        const char *s;
        int n;
    } held;
    char copy[4];
    held.s = text;
    memcpy(copy, held.s, 3);
    return copy[0] + copy[1];
}

long by_member(const char *s, int n)
{
    int done = 0;
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                set_member(&done);
            else
                k++;
        }
    return k;
}

long by_first_member(const char *s, int n)
{
    int done = 0;
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                set_first(&done);
            else
                k++;
        }
    return k;
}

long by_part(const char *s, int n)
{
    int done = 0;
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                set_part(&done);
            else
                k++;
        }
    return k;
}

long by_struct(const char *s, int n)
{
    int done = 0;
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                set_struct(&done);
            else
                k++;
        }
    return k;
}

long by_copy(const char *s, int n)
{
    int done = 0;
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                set_copy(&done);
            else
                k++;
        }
    return k;
}

long by_number(const char *s, int n)
{
    int done = 0;
    unsigned long at = number_of(&done);
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                set_at(at);
            else
                k++;
        }
    return k;
}

long by_copied_number(const char *s, int n)
{
    int done = 0;
    unsigned long at = copied_number(&done);
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                set_at(at);
            else
                k++;
        }
    return k;
}

long by_nothing(const char *s, int n)
{
    const char name[4] = "ab";
    long k = 0;
    for (int i = 0; i < n; i++)
        if (name[0] == 'a')
            k += s[i] + letters(name);
    return k;
}
"#;

const RECASTS_MAIN: &str = r#"#include <stdio.h>
#include "recasts.h"

int main(void)
{
    printf("%ld %ld %ld %ld\n", by_member("ab", 9), by_first_member("ab", 9), by_part("ab", 9), by_struct("ab", 9));
    printf("%ld %ld %ld %ld\n", by_copy("ab", 9), by_number("ab", 9), by_copied_number("ab", 9), by_nothing("ab", 2));
    return 0;
}
"#;

/// Issue #316: a `const` comes off, and an address becomes a number, also by
/// a union, by a copy of the pointer's bytes and by a struct handed on
/// whole (`main` hands three bytes and says nine: C stops at the NUL).
/// Before the fix all seven were candidates.
#[test]
fn a_c_const_lost_without_a_cast_ends_the_reading() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "recasts",
        &[
            ("recasts.h", RECASTS_H),
            ("recasts.c", RECASTS_C),
            ("main.c", RECASTS_MAIN),
        ],
    );
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "recasts.c",
        &[
            ("by_member", "매개변수 n을"),
            ("by_first_member", "매개변수 n을"),
            ("by_part", "매개변수 n을"),
            ("by_struct", "매개변수 n을"),
            ("by_copy", "매개변수 n을"),
            ("by_number", "매개변수 n을"),
            ("by_copied_number", "매개변수 n을"),
        ],
        &["by_nothing"],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A header whose functions are not the same in each file that includes it:
/// `idx` and `bool` are the file's own, and `HALF` chooses a body.
const VARIED_H: &str = r#"#ifndef VARIED_H
#define VARIED_H
#include <stddef.h>
static inline long sum_from(const int *p, int n, idx more)
{
    long s = 0;
    p += more;
    for (int i = 0; i < n; i++)
        s += p[i];
    return s;
}
static inline long sum_when(const int *p, int n, bool more)
{
    long s = 0;
    p += more;
    for (int i = 0; i < n; i++)
        s += p[i];
    return s;
}
static inline long sum_some(const int *p, int n)
{
    long s = 0;
#ifdef HALF
    for (int i = 0; i < n / 2; i++)
        s += p[i];
#else
    for (int i = 0; i < n; i++)
        s += p[i];
#endif
    return s;
}
static inline void saw(const int *flag)
{
#ifdef HALF
    *(int *)flag = 1;
#else
    (void)flag;
#endif
}
static inline long sum_all(const int *p, int n)
{
    long s = 0;
#ifdef HALF
    for (int i = n; i-- > 0;)
        s += p[i];
#else
    for (int i = 0; i < n; i++)
        s += p[i];
#endif
    return s;
}
static inline long sum_either(const int *p, int n)
{
#ifdef HALF
    return sum_all(p, n);
#else
    long s = 0;
    for (int i = 0; i < n; i++)
        s += p[i];
    return s;
#endif
}
#endif
"#;

const VARIED_C: &str = r#"typedef int idx;
#define bool int
#define HALF 1
#include "parts.h"

long through_from(const int *p, int n)
{
    return sum_from(p, n, -1);
}

long through_when(const int *p, int n)
{
    return sum_when(p, n, -1);
}

long through_some(const int *p, int n)
{
    return sum_some(p, n);
}

long until_seen(const char *s, int n)
{
    int done = 0;
    long k = 0;
    for (int i = 0; i < n; i++)
        if (!done) {
            if (s[i] == 0)
                saw(&done);
            else
                k++;
        }
    return k;
}

long through_all(const int *p, int n)
{
    return sum_all(p, n);
}

long through_either(const int *p, int n)
{
    return sum_either(p, n);
}
"#;

const VARIED_MAIN: &str = r#"typedef unsigned idx;
#include <stdbool.h>
#include <stdio.h>
#include "parts.h"

long through_from(const int *p, int n);
long through_when(const int *p, int n);
long through_some(const int *p, int n);
long until_seen(const char *s, int n);
long through_all(const int *p, int n);
long through_either(const int *p, int n);

int main(void)
{
    const int v[4] = {1, 2, 3, 4};
    int seen = 0;
    saw(&seen);
    printf("%ld %ld %ld %ld\n", through_from(v + 1, 3), through_when(v + 1, 3), through_some(v, 8), until_seen("ab", 9));
    printf("%ld %ld\n", through_all(v, 4), through_either(v, 4));
    printf("%ld %ld %ld %d\n", sum_from(v, 3, 1), sum_when(v, 3, true), sum_some(v, 4) + sum_either(v, 4), seen);
    return 0;
}
"#;

/// Issue #316: a header's function is judged in every file that includes it.
/// `main.c` comes first: with its `idx`, its `bool` and without `HALF` all six
/// were candidates before the fix. In `varied.c` the first two start one item
/// before what they are handed, the third reads half of n, and `saw` sets the
/// flag. The last two reach n in each file in its own way.
#[test]
fn a_c_header_function_is_what_every_file_makes_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "varied",
        &[
            ("parts.h", VARIED_H),
            ("varied.c", VARIED_C),
            ("main.c", VARIED_MAIN),
        ],
    );
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "varied.c",
        &[
            ("through_from", "매개변수 n을"),
            ("through_when", "매개변수 n을"),
            ("through_some", "매개변수 n을"),
            ("until_seen", "매개변수 n을"),
        ],
        &["through_all", "through_either"],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const LARGES_H: &str = r#"#ifndef LARGES_H
#define LARGES_H
#include <stddef.h>
size_t len_masked(const char *s, int from);
size_t len_added(const char *s, size_t at, int from);
size_t len_taken(const char *s, size_t at);
size_t len_literal(const char *s);
size_t len_literal_added(const char *s, size_t at);
size_t len_moved(const char *s);
long sum_float(const int *p, int n);
size_t len_low_bits(const char *s, size_t at);
size_t len_aligned(const char *s, size_t at);
size_t len_unsigned_added(const char *s, size_t at, size_t by);
size_t len_three_on(const char *s);
long sum_double(const int *p, int n);
#endif
"#;

/// A negative made large in what is added to a pointer, and a bound cut to
/// what a `float` holds.
const LARGES_C: &str = r#"#include "larges.h"

size_t len_masked(const char *s, int from)
{
    const char *q = s + ((size_t)from & 0xfffffffffffffff0ul);
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k;
}

size_t len_added(const char *s, size_t at, int from)
{
    const char *q = s + (at += from);
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k + at;
}

size_t len_taken(const char *s, size_t at)
{
    const char *q = s + (at -= 1);
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k + at;
}

size_t len_literal(const char *s)
{
    const char *q = s + 0xfffffffffffffffful;
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k;
}

size_t len_literal_added(const char *s, size_t at)
{
    const char *q = s + (at + 0xfffffffffffffffful);
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k;
}

size_t len_moved(const char *s)
{
    size_t k = 0;
    s += 0xfffffffffffffffful;
    while (*s) {
        s++;
        k++;
    }
    return k;
}

long sum_float(const int *p, int n)
{
    long s = 0;
    for (int i = 0; i < (float)n; i++)
        s += p[i];
    return s;
}

size_t len_low_bits(const char *s, size_t at)
{
    const char *q = s + (at & 0x7ffffffffffffff0ul);
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k;
}

size_t len_aligned(const char *s, size_t at)
{
    const char *q = s + (at & 0xfffffffffffffff0ul);
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k;
}

size_t len_unsigned_added(const char *s, size_t at, size_t by)
{
    const char *q = s + (at += by);
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k + at;
}

size_t len_three_on(const char *s)
{
    const char *q = s + 3;
    size_t k = 0;
    while (*q) {
        q++;
        k++;
    }
    return k;
}

long sum_double(const int *p, int n)
{
    long s = 0;
    for (int i = 0; i < (double)n; i++)
        s += p[i];
    return s;
}

"#;

const LARGES_MAIN: &str = r#"#include <stdio.h>
#include "larges.h"

int main(void)
{
    const char text[] = "a text of more than sixteen";
    const int v[3] = {4, -1, 7};
    const char *mid = text + 20;
    printf("%zu %zu %zu\n", len_masked(mid, -16), len_added(mid, 2, -4), len_taken(mid, 0));
    printf("%zu %zu %zu\n", len_literal(mid), len_literal_added(mid, 0), len_moved(mid));
    printf("%zu %zu %zu\n", len_low_bits(text, 17), len_unsigned_added(text, 2, 3), len_three_on(text));
    printf("%zu\n", len_aligned(text, 17));
    printf("%ld %ld\n", sum_float(v, 3), sum_double(v, 3));
    return 0;
}
"#;

/// Issue #316: what is added to a pointer goes back when a negative is made
/// large in it by a mask, by an assignment on the way or by a literal past
/// `LONG_MAX` (`main` counts from before the pointer it hands), and a `float`
/// does not hold every `int`. Before the fix the first seven were candidates.
#[test]
fn a_c_large_number_added_to_a_pointer_goes_back() {
    let dir = tempfile::tempdir().unwrap();
    let sample = probe_sample(
        dir.path(),
        "larges",
        &[
            ("larges.h", LARGES_H),
            ("larges.c", LARGES_C),
            ("main.c", LARGES_MAIN),
        ],
    );
    let wrong = not_as_expected(
        &suggest(&sample, dir.path()),
        "larges.c",
        &[
            ("len_masked", "char 포인터"),
            ("len_added", "char 포인터"),
            ("len_taken", "char 포인터"),
            ("len_literal", "char 포인터"),
            ("len_literal_added", "char 포인터"),
            ("len_moved", "char 포인터"),
            ("sum_float", "매개변수 n을"),
        ],
        &[
            "len_low_bits",
            "len_aligned",
            "len_unsigned_added",
            "len_three_on",
            "sum_double",
        ],
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Times `read` on the shapes made by `make` for n = 1000 and 2000 (the
/// fastest of two): each within a minute, 2000 within three times 1000
/// plus a second. Not 4000 as the TS tests: the frontend holds every
/// file's tree (about 100 MB of JSON at 2000), and twice that is past
/// what this server's tests may take.
fn in_linear_time(what: &str, make: impl Fn(&Path, usize), read: impl Fn(&Path, usize)) {
    let mut took = Vec::new();
    for n in [1000usize, 2000] {
        let dir = tempfile::tempdir().unwrap();
        make(dir.path(), n);
        let mut fastest = f64::MAX;
        for _ in 0..2 {
            let started = Instant::now();
            read(dir.path(), n);
            let elapsed = started.elapsed().as_secs_f64();
            assert!(elapsed < 60.0, "{what} n={n}: {elapsed:.2}s");
            fastest = fastest.min(elapsed);
        }
        took.push(fastest);
    }
    assert!(
        took[1] < 3.0 * took[0] + 1.0,
        "{what}: n=1000 {:.2}s, n=2000 {:.2}s",
        took[0],
        took[1]
    );
}

/// A chain of n functions over files of [`PER_FILE`], each copying with
/// `memcpy`, stepping a pointer, writing a global and calling the next
/// (in the next file at each file's end).
fn chain_shapes(dir: &Path, n: usize) {
    let files = n.div_ceil(PER_FILE);
    for k in 0..files {
        let (from, to) = (k * PER_FILE, ((k + 1) * PER_FILE).min(n));
        let mut text = String::from("#include <stddef.h>\n#include <string.h>\n\n");
        text.push_str(if k == 0 {
            "int g_total;\n"
        } else {
            "extern int g_total;\n"
        });
        for i in from..=to {
            text.push_str(&format!("int f{i}(const unsigned char *p, size_t n);\n"));
        }
        for i in from..to {
            text.push_str(&format!(
                "int f{i}(const unsigned char *p, size_t n)\n{{\n    unsigned char b[4];\n    if (n < 4)\n        return 0;\n    memcpy(b, p, 4);\n    g_total += b[0];\n    return f{}(p + 1, n - 1) + b[1];\n}}\n",
                i + 1
            ));
        }
        // The only body that shows `n` is the length of `p`: every caller
        // up the chain learns it from the next.
        if k + 1 == files {
            text.push_str(&format!(
                "int f{n}(const unsigned char *p, size_t n)\n{{\n    int s = 0;\n    for (size_t i = 0; i < n; i++)\n        s += p[i];\n    return s;\n}}\n"
            ));
        }
        if k == 0 {
            text.push_str(
                "int entry(const unsigned char *p, size_t n)\n{\n    return f0(p, n);\n}\n",
            );
        }
        write(&dir.join(format!("src/chain{k}.c")), &text);
    }
}

/// The facts of a chain of 2000 functions in linear time, with what each
/// must find, a call into the next file included.
#[test]
fn c_facts_of_a_chain_of_2000_read_in_time() {
    in_linear_time("facts", chain_shapes, |dir, n| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let f = |name: &str| {
            facts
                .functions
                .iter()
                .find(|f| f.name == name)
                .unwrap_or_else(|| panic!("{name}"))
        };
        assert_eq!(facts.functions.len(), n + 2);
        let edge = f(&format!("f{}", PER_FILE - 1));
        assert_eq!(edge.calls, [format!("chain1.c:f{PER_FILE}")]);
        let one = f(&format!("f{}", n - 1));
        assert_eq!(
            one.calls,
            [format!("chain{}.c:f{n}", n.div_ceil(PER_FILE) - 1)]
        );
        assert_eq!(one.safety.buffer_copies, 1);
        assert!(one.safety.pointer_arith >= 1);
        assert!(!one.globals.is_empty());
        // Lengths followed from the last body to the first caller.
        for name in ["entry", "f0", &format!("f{}", PER_FILE), &format!("f{n}")] {
            let p = &f(name).params[0];
            assert!(p.length && !p.string && !p.writable, "{name}: {p:?}");
        }
    });
}

/// One function of n locals, each bound to the one before: the first
/// stands for a string parameter, the second for a pointer with a length.
fn alias_shapes(dir: &Path, n: usize) {
    let mut text = String::from(
        "#include <stddef.h>\n\nint walk(const char *s, const unsigned char *p, size_t len)\n{\n    const char *a0 = s;\n    const unsigned char *b0 = p;\n    int k = 0;\n",
    );
    for i in 1..n {
        text.push_str(&format!(
            "    const char *a{i} = a{};\n    const unsigned char *b{i} = b{};\n",
            i - 1,
            i - 1
        ));
    }
    text.push_str(&format!(
        "    while (*a{last})\n        k += *a{last}++;\n    for (size_t i = 0; i < len; i++)\n        k += b{last}[i];\n    return k;\n}}\n",
        last = n - 1
    ));
    write(&dir.join("src/alias.c"), &text);
}

/// What a chain of n locals stands for, read in linear time.
#[test]
fn c_uses_through_2000_locals_read_in_time() {
    in_linear_time("uses", alias_shapes, |dir, _| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = &facts.functions[0];
        assert_eq!(walk.name, "walk");
        assert!(walk.params[0].string, "{:?}", walk.params);
        assert!(walk.params[1].length, "{:?}", walk.params);
        assert!(!walk.params[1].string, "{:?}", walk.params);
    });
}

/// n functions over files of [`PER_FILE`], each with the loops that give
/// evidence (a NUL test, an index bound with a `switch` that breaks, a
/// count-down) nested in an outer loop that reads them all again.
fn loop_shapes(dir: &Path, n: usize) {
    for k in 0..n.div_ceil(PER_FILE) {
        let mut text = String::from("#include <stddef.h>\n\n");
        for i in k * PER_FILE..((k + 1) * PER_FILE).min(n) {
            text.push_str(&format!(
                "size_t g{i}(const char *s, const int *p, size_t n, const unsigned char *q, size_t m)\n{{\n    size_t k = 0;\n    for (size_t r = 0; r < 2; r++) {{\n        const char *t = s;\n        while (*t)\n            k += (size_t)*t++;\n        for (size_t j = 0; j < n; j++) {{\n            switch (p[j]) {{\n            case 0:\n                break;\n            default:\n                k++;\n            }}\n        }}\n        size_t left = m;\n        const unsigned char *u = q;\n        while (left--)\n            k += *u++;\n    }}\n    return k;\n}}\n\n"
            ));
        }
        write(&dir.join(format!("src/loops{k}.c")), &text);
    }
}

/// The loops of 2000 functions read in linear time, each giving its
/// evidence.
#[test]
fn c_loops_of_2000_functions_read_in_time() {
    in_linear_time("loops", loop_shapes, |dir, n| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(facts.functions.len(), n);
        for f in &facts.functions {
            let p = &f.params;
            assert!(
                p[0].string && p[1].length && p[3].length,
                "{}: {p:?}",
                f.name
            );
        }
    });
}

/// n structs over files of [`PER_FILE`], each crossing by value into its
/// own function with a slice and a value written through a pointer.
fn boundary_shapes(dir: &Path, n: usize) {
    for k in 0..n.div_ceil(PER_FILE) {
        let mut text = String::from("#include <stddef.h>\n\n");
        for i in k * PER_FILE..((k + 1) * PER_FILE).min(n) {
            text.push_str(&format!(
                "struct s{i} {{\n    int a;\n    unsigned char b;\n}};\n\nint h{i}(struct s{i} v, const unsigned char *p, size_t len, int *out)\n{{\n    int s = v.b;\n    for (size_t j = 0; j < len; j++)\n        s += p[j];\n    *out = v.a + (int)len;\n    return s;\n}}\n\n"
            ));
        }
        write(&dir.join(format!("src/shapes{k}.c")), &text);
    }
}

/// Every boundary of 2000 functions read in linear time, each one
/// crossing.
#[test]
fn c_boundaries_of_2000_functions_read_in_time() {
    in_linear_time("boundaries", boundary_shapes, |dir, n| {
        let (input, facts, skeleton) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let analysis =
            rustport::partial::c::suggest::analyze(&input.program, &facts, &skeleton, None);
        let last = analysis
            .get(&format!("shapes{}.c:h{}", (n - 1) / PER_FILE, n - 1))
            .expect("the last function");
        assert!(
            last.reasons.iter().all(|r| r.code != "boundary"),
            "{:?}",
            last.reasons
        );
    });
}

/// One function of n NUL loops, each walking its own index from zero, and
/// n locals bound to the second pointer with their address taken; at the
/// end a loop over the fourth parameter walks an index lowered before it,
/// and one reads the fifth through a local whose address is taken. About
/// 16 KB of clang's tree a turn: 2000 stay under the frontend's cap on one
/// file's tree.
fn start_shapes(dir: &Path, n: usize) {
    let mut text = String::from(
        "#include <stddef.h>\n\nsize_t walk(const char *s, const unsigned char *p, size_t len, const char *t, const unsigned char *u, size_t ulen)\n{\n    size_t k = 0;\n",
    );
    for i in 0..n {
        text.push_str(&format!(
            "    int i{i} = 0;\n    const unsigned char *b{i} = p;\n    (void)&b{i};\n    while (s[i{i}])\n        i{i}++;\n"
        ));
    }
    text.push_str(
        "    int back = 0;\n    back--;\n    while (t[back])\n        back++;\n    for (size_t j = 0; j < len; j++)\n        k += p[j];\n    const unsigned char *last = u;\n    (void)&last;\n    for (size_t j = 0; j < ulen; j++)\n        k += last[j];\n    return k;\n}\n",
    );
    write(&dir.join("src/starts.c"), &text);
}

/// Where n indexes start and which of n pointers had their address taken,
/// read in linear time: the string and the length the body shows stay, the
/// loop over a lowered index gives no string, and the reads through the
/// local whose address is taken no length.
#[test]
fn c_index_starts_and_addresses_of_2000_read_in_time() {
    in_linear_time("starts", start_shapes, |dir, _| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = &facts.functions[0];
        assert_eq!(walk.name, "walk");
        assert!(walk.params[0].string, "{:?}", walk.params);
        assert!(walk.params[1].length, "{:?}", walk.params);
        assert!(!walk.params[3].string, "{:?}", walk.params);
        assert!(!walk.params[4].length, "{:?}", walk.params);
    });
}

/// One function that writes each of its two counts out n times through
/// their addresses (`memcpy(out, &n, sizeof n)`) and then copies that
/// much, the second count also handed to a function that may change it.
fn lens_shapes(dir: &Path, n: usize) {
    let mut text = String::from(
        "#include <string.h>\n\nvoid grow(size_t *n);\n\nvoid pack(unsigned char *out, const unsigned char *a, size_t n, const unsigned char *b, size_t m)\n{\n",
    );
    for _ in 0..n {
        text.push_str("    memcpy(out, &n, sizeof n);\n    memcpy(out, &m, sizeof m);\n");
    }
    text.push_str("    grow(&m);\n    memcpy(out, a, n);\n    memcpy(out, b, m);\n}\n");
    write(&dir.join("src/lens.c"), &text);
}

/// The addresses of two counts taken 2000 times each, read in linear
/// time: the one only read keeps its evidence, the other has none.
#[test]
fn c_counts_read_through_2000_addresses_read_in_time() {
    in_linear_time("lens", lens_shapes, |dir, _| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let pack = facts.functions.iter().find(|f| f.name == "pack").unwrap();
        assert!(pack.params[1].length, "{:?}", pack.params);
        assert!(!pack.params[3].length, "{:?}", pack.params);
    });
}

/// n functions over files of [`PER_FILE`], each printing through a format
/// of several conversions, beside a table of two formats at file scope.
/// Nothing reads `errno` but the `%m` in the last table of the last file.
fn format_shapes(dir: &Path, n: usize) {
    for k in 0..n.div_ceil(PER_FILE) {
        let mut text = String::from("#include <math.h>\n#include <stdio.h>\n\n");
        if k == 0 {
            text.push_str("double root(double x)\n{\n    return sqrt(x);\n}\n\n");
        }
        for i in k * PER_FILE..((k + 1) * PER_FILE).min(n) {
            let second = if i + 1 == n {
                "why: %m\\n"
            } else {
                "%s: %zu items\\n"
            };
            text.push_str(&format!(
                "static const char *const T{i}[] = {{\"t{i}: %d of %5.2f%%\\n\", \"{second}\"}};\n\nvoid r{i}(int v, double x)\n{{\n    fprintf(stderr, \"r{i}: %-8s %ld%% done, %5.1f left (%d)\\n\", T{i}[0], (long)v, x, v);\n}}\n\n"
            ));
        }
        write(&dir.join(format!("src/formats{k}.c")), &text);
    }
}

/// The formats of 2000 functions and 2000 tables read in linear time, the
/// one `%m` among them found: the function calling `sqrt` stays in C.
#[test]
fn c_formats_of_2000_functions_read_in_time() {
    in_linear_time("formats", format_shapes, |dir, n| {
        let (input, facts, skeleton) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(facts.functions.len(), n + 1);
        let analysis =
            rustport::partial::c::suggest::analyze(&input.program, &facts, &skeleton, None);
        let root = analysis.get("formats0.c:root").expect("root");
        assert!(
            root.reasons
                .iter()
                .any(|r| r.code == "io" && r.detail.contains("errno")),
            "{:?}",
            root.reasons
        );
    });
}

/// Times `read` on two programs of the same size, made with `true` for the
/// shape a lookup does its most work on and with `false` for a control
/// that needs little of it, in turn, the fastest of three each: the shape
/// takes at most twice the control's time plus a second. clang and the
/// rest of the reading cost both the same, so what is left is the
/// lookup's own work, which one that looks through everything for each
/// place would show.
fn in_time_of_control(what: &str, make: impl Fn(&Path, bool), read: impl Fn(&Path, bool)) {
    let dirs = [true, false].map(|worst| {
        let dir = tempfile::tempdir().unwrap();
        make(dir.path(), worst);
        (worst, dir)
    });
    let mut fastest = [f64::MAX; 2];
    for _ in 0..3 {
        for (at, (worst, dir)) in dirs.iter().enumerate() {
            let started = Instant::now();
            read(dir.path(), *worst);
            let elapsed = started.elapsed().as_secs_f64();
            assert!(elapsed < 60.0, "{what} worst={worst}: {elapsed:.2}s");
            fastest[at] = fastest[at].min(elapsed);
        }
    }
    println!(
        "{what}: worst {:.2}s, control {:.2}s",
        fastest[0], fastest[1]
    );
    assert!(
        fastest[0] < 2.0 * fastest[1] + 1.0,
        "{what}: worst {:.2}s, control {:.2}s",
        fastest[0],
        fastest[1]
    );
}

/// One function of 2000 NUL loops over the first parameter, each index
/// started at a literal and lowered after the loop, and at the end a run
/// of 2000 declarations before a loop over the second. In the worst shape
/// the declarations stand between start and loop, in the control before
/// the start.
fn between_shapes(dir: &Path, worst: bool) {
    let mut text = String::from(
        "#include <stddef.h>\n\nsize_t walk(const char *s, const char *t)\n{\n    size_t k = 0;\n    int i;\n",
    );
    let around = |text: &mut String, declarations: &str| {
        let start = "    i = 0;\n";
        let (first, second) = if worst {
            (start, declarations)
        } else {
            (declarations, start)
        };
        text.push_str(first);
        text.push_str(second);
    };
    for n in 0..2000 {
        around(
            &mut text,
            &format!("    int a{n} = {n};\n    size_t b{n} = k;\n"),
        );
        text.push_str("    while (s[i])\n        i++;\n    i--;\n");
    }
    let run: String = (0..2000)
        .map(|n| format!("    int c{n} = {n};\n"))
        .collect();
    around(&mut text, &run);
    text.push_str("    while (t[i])\n        i++;\n    i--;\n    return k + (size_t)i;\n}\n");
    write(&dir.join("src/between.c"), &text);
}

/// The declarations between 2000 starts and their loops, and 2000 between
/// one start and its loop, cost little beside reading them: both
/// parameters are strings in either shape.
#[test]
fn c_declarations_before_2000_loops_read_in_time() {
    in_time_of_control("between", between_shapes, |dir, _| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = &facts.functions[0];
        assert_eq!(walk.name, "walk");
        assert!(walk.params[0].string, "{:?}", walk.params);
        assert!(walk.params[1].string, "{:?}", walk.params);
    });
}

/// One function of 2000 NUL loops over the first parameter, each index
/// started at a local of its own, and one over the second, started at the
/// last of 2000 other locals. In the worst shape each local is given the
/// one before it, the first of each row an unsigned parameter, and the
/// second row's parameter is lowered in the end; in the control each is
/// given a literal.
fn wrap_shapes(dir: &Path, worst: bool) {
    let mut text = String::from(
        "#include <stddef.h>\n\nsize_t walk(const char *s, const char *t, size_t from, size_t at)\n{\n    size_t k = 0;\n    size_t a0 = from;\n    size_t b0 = at;\n",
    );
    for n in 1..=2000 {
        let given = |name: &str| {
            if worst {
                format!("{name}{}", n - 1)
            } else {
                "1".to_string()
            }
        };
        text.push_str(&format!(
            "    size_t a{n} = {};\n    size_t b{n} = {};\n    for (size_t i = a{n}; s[i]; i++)\n        k++;\n",
            given("a"),
            given("b")
        ));
    }
    text.push_str(
        "    for (size_t i = b2000; t[i]; i++)\n        k++;\n    at--;\n    return k;\n}\n",
    );
    write(&dir.join("src/wraps.c"), &text);
}

/// Following 2000 variables from one to the next costs little beside
/// reading them: the first parameter is a string in either shape, and the
/// second only where its index comes from no lowered parameter.
#[test]
fn c_starts_through_2000_variables_read_in_time() {
    in_time_of_control("wraps", wrap_shapes, |dir, worst| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = &facts.functions[0];
        assert_eq!(walk.name, "walk");
        assert!(walk.params[0].string, "{:?}", walk.params);
        assert_eq!(walk.params[1].string, !worst, "{:?}", walk.params);
    });
}

/// One function of 2000 loops bounded by the second parameter over the
/// first and one more by the fourth over the third, 2000 locals with
/// their address taken, and a store through a pointer in every loop. In
/// the worst shape each item is under a condition, whose variable is
/// looked up among what the loop and the stores through an address may
/// change; in the control the item is in the condition, with nothing over
/// it. The last loop's item is under a flag in both. The loops are as
/// short as they get, to keep the tree of the file under 48 MB.
fn guard_shapes(dir: &Path, worst: bool) {
    let locals = |of: &str| {
        (0..2000)
            .map(|v| format!("{of}v{v}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut text = format!(
        "void walk(const int *p, int n, const int *q, int m, int mode)\n{{\n    int i = 0, last = 0;\n    int {};\n    int *all[] = {{{}}};\n    int *a = all[0];\n",
        locals(""),
        locals("&")
    );
    let turn = if worst {
        "    for (; i < n; i++)\n        if (mode)\n            *a = p[i];\n"
    } else {
        "    for (; i < n; i++)\n        if (p[i])\n            *a = mode;\n"
    };
    text.push_str(&turn.repeat(2000));
    text.push_str("    for (i = 0; i < m; i++)\n        if (!last)\n            last = q[i];\n}\n");
    write(&dir.join("src/guards.c"), &text);
}

/// The conditions over the items of 2000 loops cost little beside reading
/// them, with 2000 variables something may change unnamed: the first
/// pointer has its length in either shape, the one under a flag none.
#[test]
fn c_conditions_over_items_of_2000_loops_read_in_time() {
    in_time_of_control("guards", guard_shapes, |dir, _| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = &facts.functions[0];
        assert_eq!(walk.name, "walk");
        assert!(walk.params[0].length, "{:?}", walk.params);
        assert!(!walk.params[2].length, "{:?}", walk.params);
    });
}

/// One function of 60 nests of 25 `for` loops, 2000 pointers before them
/// and three loops after. In the worst shape every loop starts its index
/// anew, which its step alone changes, with an item read under a condition
/// on the innermost, and every pointer is bound to one variable; in the
/// other no inner loop starts its index, and the pointers are bound to
/// nothing.
fn inner_shapes(dir: &Path, worst: bool) {
    let mut text = String::from(
        "void walk(const int *p, int n, const int *q, int m, const int *r, int k)\n{\n    int first = 0, last = 0;\n",
    );
    for v in 0..2000 {
        let bound = if worst { "&first" } else { "0" };
        text.push_str(&format!("    int *a{v} = {bound};\n"));
    }
    let indexes: Vec<String> = (0..25).map(|j| format!("j{j} = 0")).collect();
    text.push_str(&format!("    int {};\n", indexes.join(", ")));
    let mut nest = String::from("    for (j0 = 0; j0 < n; j0++)\n");
    for j in 1..25 {
        nest.push_str(&if worst {
            format!("    for (j{j} = 0; j{j} < n; j{j}++)\n")
        } else {
            format!("    for (; j{j} < n; j{j}++)\n")
        });
    }
    nest.push_str("        if (j24)\n            *a1 = p[j0];\n");
    text.push_str(&nest.repeat(60));
    for (count, turn) in [
        ("m", "if (!last)\n            last = q[j0]"),
        ("k", "if (!first)\n            *a1999 = r[j0]"),
        ("n", "last += p[j0]"),
    ] {
        text.push_str(&format!(
            "    for (j0 = 0; j0 < {count}; j0++)\n        {turn};\n"
        ));
    }
    text.push_str("}\n");
    write(&dir.join("src/inner.c"), &text);
}

/// The variables that inner loops start anew and the addresses taken all
/// over the function cost little beside reading them: the first pointer has
/// its length in either shape, the one under a flag none, and the one under
/// a variable 2000 pointers may lead to only where they do not.
#[test]
fn c_inner_loops_and_2000_addresses_read_in_time() {
    in_time_of_control("inner", inner_shapes, |dir, worst| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = &facts.functions[0];
        assert_eq!(walk.name, "walk");
        assert!(walk.params[0].length, "{:?}", walk.params);
        assert!(!walk.params[2].length, "{:?}", walk.params);
        assert_eq!(walk.params[4].length, !worst, "{:?}", walk.params);
    });
}

/// One function of n NUL loops over the first parameter, each started by
/// the statement right before it and its index lowered after it; at the
/// end a loop over the second parameter with another statement between
/// its start and the loop.
fn before_shapes(dir: &Path, n: usize) {
    let mut text = String::from(
        "#include <stddef.h>\n\nsize_t walk(const char *s, const char *t)\n{\n    size_t k = 0;\n    int i;\n",
    );
    for _ in 0..n {
        text.push_str(
            "    i = 0;\n    while (s[i])\n        i++;\n    i--;\n    k += (size_t)i;\n",
        );
    }
    text.push_str("    i = 0;\n    k++;\n    while (t[i])\n        i++;\n    return k;\n}\n");
    write(&dir.join("src/before.c"), &text);
}

/// The statement before each of n loops read in linear time: the loops
/// started right before them give the string, the one with a statement
/// between none (its index is lowered elsewhere).
#[test]
fn c_starts_before_2000_loops_read_in_time() {
    in_linear_time("before", before_shapes, |dir, _| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = &facts.functions[0];
        assert_eq!(walk.name, "walk");
        assert!(walk.params[0].string, "{:?}", walk.params);
        assert!(!walk.params[1].string, "{:?}", walk.params);
    });
}

/// One function of a chain of n pointers to a flag, and for every second
/// one a loop whose condition reads through it and whose body stores to a
/// variable through another pointer (a loop for each is past the 48 MB of
/// one file's tree); at the end a loop that stores to the flag by the
/// first name of the chain.
fn place_shapes(dir: &Path, n: usize) {
    let mut text = String::from(
        "void walk(const int *p, int n, const int *q, int m, int mode)\n{\n    int on = mode, last = 0, i = 0;\n    int *a0 = &on, *to = &last;\n",
    );
    for k in 1..=n {
        text.push_str(&format!("    int *a{k} = a{};\n", k - 1));
        if k % 2 == 0 {
            text.push_str(&format!(
                "    for (; i < n; i++)\n        if (*a{k})\n            *to = p[i];\n"
            ));
        }
    }
    text.push_str(&format!(
        "    for (i = 0; i < m; i++)\n        if (*a{n})\n            *a0 = q[i];\n}}\n"
    ));
    write(&dir.join("src/places.c"), &text);
}

/// Where n pointers lead, each bound to the one before it, is followed in
/// linear time: the loops that store to another variable keep the length,
/// the one that stores to the flag has none.
#[test]
fn c_places_of_2000_pointers_read_in_time() {
    in_linear_time("places", place_shapes, |dir, _| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = &facts.functions[0];
        assert_eq!(walk.name, "walk");
        assert!(walk.params[0].length, "{:?}", walk.params);
        assert!(!walk.params[2].length, "{:?}", walk.params);
    });
}

/// A chain of n functions that hand a pointer to `const` on to the next,
/// the last taking the `const` off, a call that hands n addresses to one of
/// the project's functions beside a buffer and its count, and a loop that
/// hands its flag to the first of the chain.
fn hand_shapes(dir: &Path, n: usize) {
    let mut text = String::from(
        "static void m0(const int *f)\n{\n    *(int *)f = 1;\n}\n\nlong take(const int *p, int n",
    );
    for k in 0..n {
        text.push_str(&format!(", int *a{k}"));
    }
    text.push_str(
        ")\n{\n    long s = 0;\n    for (int i = 0; i < n; i++)\n        s += p[i];\n    return s + *a0;\n}\n\n",
    );
    for k in 1..=n {
        text.push_str(&format!(
            "static void m{k}(const int *f)\n{{\n    m{}(f);\n}}\n",
            k - 1
        ));
    }
    text.push_str(&format!(
        "\nlong walk(const int *p, int n, const int *q, int m)\n{{\n    long s = 0;\n    int more = 1, v[{n}];\n    for (int i = 0; i < n; i++)\n        s += p[i];\n    for (int i = 0; i < m; i++)\n        if (more) {{\n            s += q[i];\n            m{n}(&more);\n        }}\n    return s + take(q, m"
    ));
    for k in 0..n {
        text.push_str(&format!(", &v[{k}]"));
    }
    text.push_str(");\n}\n");
    write(&dir.join("src/hands.c"), &text);
}

/// What 2000 functions do with a `const` they are handed is followed from
/// callee to caller in linear time, and so are 2000 addresses in one call:
/// the loop whose flag the last function of the chain sets shows no
/// length, the one beside it does.
#[test]
fn c_hands_of_2000_functions_read_in_time() {
    in_linear_time("hands", hand_shapes, |dir, _| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = facts.functions.iter().find(|f| f.name == "walk").unwrap();
        assert!(walk.params[0].length, "{:?}", walk.params);
        assert!(!walk.params[2].length, "{:?}", walk.params);
    });
}

/// One function of n loops, by turns one down from the count and one to a
/// NUL, whose pointer goes one on by either way. The syntax tree of 2000 is
/// about 37 MB, which one file may have.
fn down_shapes(dir: &Path, n: usize) {
    let mut text =
        String::from("long walk(const int *p, int n, const char *s)\n{\n    long k = 0;\n");
    for i in 0..n {
        text.push_str(if i % 2 == 0 {
            "    for (int i = n; i-- > 0;)\n        k += p[i];\n"
        } else {
            "    while (*s) {\n        if (*s == 'a') {\n            s++;\n            continue;\n        }\n        s++;\n    }\n"
        });
    }
    text.push_str("    return k;\n}\n");
    write(&dir.join("src/downs.c"), &text);
}

/// 2000 loops down from one count and to the NUL of one string are read in
/// linear time, with the evidence of both.
#[test]
fn c_loops_down_of_2000_read_in_time() {
    in_linear_time("downs", down_shapes, |dir, _| {
        let (_, facts, _) =
            rustport::partial::c::suggest::read_c(dir, Some(rustport::lang::Lang::C), false)
                .unwrap_or_else(|e| panic!("{e:?}"));
        let walk = &facts.functions[0];
        assert!(walk.params[0].length, "{:?}", walk.params);
        assert!(walk.params[2].string, "{:?}", walk.params);
    });
}
