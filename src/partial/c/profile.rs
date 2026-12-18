//! The profile copy of `rustport suggest` for C (docs/partial.md "C"):
//! each unit of a copy of the sources gets a constructor that registers
//! its function definitions' addresses by id, and the copy is built with
//! `-finstrument-functions` and the profiler `prof.c`, which counts each
//! function's calls and times it from its outermost entry.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::partial::c::PREFIX;
use crate::partial::c::facts::CFacts;

/// The profiler (`prof.c`).
pub const PROF_C: &str = include_str!("rt/prof.c");
/// Its name in the copy.
pub const PROF_FILE: &str = "__rustport_prof.c";

/// Whether text may go into a C string literal and a JSON string as it is.
pub(crate) fn plain_text(s: &str) -> bool {
    !s.is_empty() && s.len() <= 300 && !s.chars().any(|c| c.is_control() || c == '"' || c == '\\')
}

/// Whether a record name may go into a runtime as it is.
pub(crate) fn record_ok(record: &str) -> bool {
    !record.is_empty()
        && record.len() <= 200
        && record
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// `prof.c` writing `record`.
pub fn prof_runtime(record: &str) -> Result<String, String> {
    if !record_ok(record) {
        return Err(format!("기록 파일 이름이 이상합니다: {record}"));
    }
    Ok(PROF_C.replace("@RECORD@", record))
}

/// The profile copy's units: each with a constructor registering its
/// function definitions (not `main`), by id. Functions with an id that
/// cannot be written as it is are left out (unprofiled).
pub fn profile_sources(
    facts: &CFacts,
    sources: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for unit in &facts.units {
        let Some(text) = sources.get(&unit.file) else {
            continue;
        };
        let mut lines = String::new();
        for (id, name) in &unit.defined {
            if name == "main"
                || !plain_text(id)
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                continue;
            }
            let _ = writeln!(
                lines,
                "    {PREFIX}prof_add((void (*)(void)){name}, \"{id}\");"
            );
        }
        if lines.is_empty() {
            continue;
        }
        let mut new = text.clone();
        if !new.ends_with('\n') {
            new.push('\n');
        }
        let _ = write!(
            new,
            "\n/* rustport: the profile's registration (docs/partial.md \"C\"). */\nvoid {PREFIX}prof_add(void (*fn)(void), const char *id);\n__attribute__((constructor, no_instrument_function)) static void {PREFIX}prof_unit(void)\n{{\n{lines}}}\n"
        );
        out.insert(unit.file.clone(), new);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_ids_are_plain() {
        assert!(record_ok(".rustport-run-12-34.json"));
        assert!(!record_ok("a\"b"));
        assert!(!record_ok("a/b"));
        assert!(plain_text("pack.c:rle_encode"));
        assert!(!plain_text("a\"b.c:f"));
        assert!(prof_runtime("x\ny").is_err());
    }
}
