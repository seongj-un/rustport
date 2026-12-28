//! Source languages and guessing a project's language.

use std::fmt;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::error::Error;
use crate::sample::{parse_toml, read_toml_below};
use crate::text::show_path;

/// A language rustport converts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Python,
    Ts,
    C,
    Go,
    Java,
    Kotlin,
}

/// Folders a language guess never looks into (dependencies, build output,
/// caches; Go's `vendor/` is outside stage 4 too).
const SKIPPED_DIRS: &[&str] = &["node_modules", "target", "__pycache__", "venv", "vendor"];
/// Most files and folders a language guess looks at.
const MAX_GUESS_ENTRIES: usize = 10_000;

/// The names `sample.toml` and `--lang` accept, for messages.
pub const LANG_NAMES: &str = "python, ts, c, go, java, kotlin";

impl Lang {
    pub const ALL: [Lang; 6] = [
        Lang::Python,
        Lang::Ts,
        Lang::C,
        Lang::Go,
        Lang::Java,
        Lang::Kotlin,
    ];

    /// The name used in `sample.toml` and `--lang`: `python`, `ts`, `c`,
    /// `go`, `java`, `kotlin`.
    pub fn parse(name: &str) -> Option<Lang> {
        match name {
            "python" => Some(Lang::Python),
            "ts" => Some(Lang::Ts),
            "c" => Some(Lang::C),
            "go" => Some(Lang::Go),
            "java" => Some(Lang::Java),
            "kotlin" => Some(Lang::Kotlin),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Lang::Python => "python",
            Lang::Ts => "ts",
            Lang::C => "c",
            Lang::Go => "go",
            Lang::Java => "java",
            Lang::Kotlin => "kotlin",
        }
    }

    fn index(self) -> usize {
        match self {
            Lang::Python => 0,
            Lang::Ts => 1,
            Lang::C => 2,
            Lang::Go => 3,
            Lang::Java => 4,
            Lang::Kotlin => 5,
        }
    }

    /// The language a source file name belongs to. Declaration files
    /// (`.d.ts`) hold no code to convert and count for nothing; neither do
    /// Kotlin scripts (`.kts`), which are mostly another project's Gradle build.
    fn of_file(name: &str) -> Option<Lang> {
        if name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts") {
            return None;
        }
        match name.rsplit_once('.')?.1 {
            "py" => Some(Lang::Python),
            "ts" | "mts" | "cts" => Some(Lang::Ts),
            "c" | "h" => Some(Lang::C),
            "go" => Some(Lang::Go),
            "java" => Some(Lang::Java),
            "kt" => Some(Lang::Kotlin),
            _ => None,
        }
    }
}

impl fmt::Display for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Guesses the language of the project in `dir`: the `lang` of its
/// `sample.toml` when there is one, otherwise the only language whose source
/// files (`.py`; `.ts`/`.mts`/`.cts`; `.c`/`.h`; `.go`; `.java`; `.kt`)
/// appear under it.
/// Hidden folders and dependency or build folders are not searched.
pub fn detect(dir: &Path) -> Result<Lang, Error> {
    let manifest = dir.join("sample.toml");
    if manifest.is_file() {
        #[derive(Deserialize)]
        struct LangOnly {
            lang: String,
        }
        let text = read_toml_below(dir, "sample.toml")?;
        let parsed: LangOnly = parse_toml(&manifest, &text, "sample.toml")?;
        return Lang::parse(&parsed.lang).ok_or_else(|| {
            Error::usage(format!(
                "sample.toml 값이 잘못됐습니다: {}: lang 값은 {LANG_NAMES} 중 하나여야 합니다: {:?}",
                show_path(&manifest),
                parsed.lang
            ))
        });
    }

    let mut counts = [0usize; Lang::ALL.len()];
    let mut seen = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let entries = fs::read_dir(&folder).map_err(|e| {
            Error::failed(format!(
                "폴더를 읽지 못했습니다: {}: {e}",
                show_path(&folder)
            ))
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                Error::failed(format!(
                    "폴더를 읽지 못했습니다: {}: {e}",
                    show_path(&folder)
                ))
            })?;
            seen += 1;
            if seen > MAX_GUESS_ENTRIES {
                return Err(Error::usage(format!(
                    "파일이 너무 많아 언어를 추정하지 않았습니다(최대 {MAX_GUESS_ENTRIES}개). --lang으로 언어를 지정하세요: {}",
                    show_path(dir)
                )));
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if !name.starts_with('.') && !SKIPPED_DIRS.contains(&name) {
                    stack.push(entry.path());
                }
            } else if file_type.is_file()
                && let Some(lang) = Lang::of_file(name)
            {
                counts[lang.index()] += 1;
            }
        }
    }

    let found: Vec<(Lang, usize)> = Lang::ALL
        .into_iter()
        .map(|lang| (lang, counts[lang.index()]))
        .filter(|(_, count)| *count > 0)
        .collect();
    match found.as_slice() {
        [(lang, _)] => Ok(*lang),
        [] => Err(Error::usage(format!(
            "언어를 추정할 .py, .ts, .c, .go, .java, .kt 파일이 없습니다. --lang으로 언어를 지정하세요: {}",
            show_path(dir)
        ))),
        several => {
            let list: Vec<String> = several
                .iter()
                .map(|(lang, count)| format!("{lang} {count}개"))
                .collect();
            Err(Error::usage(format!(
                "여러 언어의 파일이 섞여 있습니다({}). --lang으로 언어를 지정하세요: {}",
                list.join(", "),
                show_path(dir)
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    fn touch(dir: &Path, rel: &str) {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    #[test]
    fn parse_accepts_only_the_six_names() {
        assert_eq!(Lang::parse("python"), Some(Lang::Python));
        assert_eq!(Lang::parse("ts"), Some(Lang::Ts));
        assert_eq!(Lang::parse("c"), Some(Lang::C));
        assert_eq!(Lang::parse("go"), Some(Lang::Go));
        assert_eq!(Lang::parse("java"), Some(Lang::Java));
        assert_eq!(Lang::parse("kotlin"), Some(Lang::Kotlin));
        assert_eq!(Lang::parse("typescript"), None);
        assert_eq!(Lang::parse("C"), None);
        assert_eq!(Lang::parse("golang"), None);
        assert_eq!(Lang::parse("Java"), None);
        assert_eq!(Lang::parse("javascript"), None);
        assert_eq!(Lang::parse("jav"), None);
        assert_eq!(Lang::parse("Kotlin"), None);
        assert_eq!(Lang::parse("kt"), None);
        for lang in Lang::ALL {
            assert_eq!(Lang::parse(lang.as_str()), Some(lang));
            assert!(LANG_NAMES.contains(lang.as_str()), "{lang}");
        }
    }

    #[test]
    fn detect_finds_go_and_skips_vendor() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "go.mod");
        touch(dir.path(), "main.go");
        touch(dir.path(), "internal/stock/stock.go");
        touch(dir.path(), "vendor/example.com/x/x.c");
        assert_eq!(detect(dir.path()).unwrap(), Lang::Go);
    }

    #[test]
    fn detect_finds_java_by_its_sources_only() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "src/main/java/app/Main.java");
        touch(dir.path(), "src/main/java/app/Tab.java");
        // Build output (Maven's `target/`), class files and Gradle's Kotlin
        // scripts are no sources.
        touch(dir.path(), "target/generated-sources/x.c");
        touch(dir.path(), "out/app/Main.class");
        touch(dir.path(), "build.gradle.kts");
        assert_eq!(detect(dir.path()).unwrap(), Lang::Java);

        touch(dir.path(), "tools/gen.py");
        let err = detect(dir.path()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage);
        assert!(
            err.message().contains("python 1개, java 2개"),
            "{}",
            err.message()
        );

        let classes = tempfile::tempdir().unwrap();
        touch(classes.path(), "app/Main.class");
        let err = detect(classes.path()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage);
        assert!(err.message().contains(".java"), "{}", err.message());
    }

    #[test]
    fn detect_finds_kotlin_and_asks_when_java_is_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "src/main/kotlin/app/Main.kt");
        touch(dir.path(), "src/main/kotlin/app/Text.kt");
        touch(dir.path(), "build.gradle.kts");
        touch(dir.path(), "settings.gradle.kts");
        assert_eq!(detect(dir.path()).unwrap(), Lang::Kotlin);

        touch(dir.path(), "src/main/java/app/Old.java");
        let err = detect(dir.path()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage);
        assert!(
            err.message().contains("java 1개, kotlin 2개") && err.message().contains("--lang"),
            "{}",
            err.message()
        );

        let scripts = tempfile::tempdir().unwrap();
        touch(scripts.path(), "build.gradle.kts");
        let err = detect(scripts.path()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage);
        assert!(err.message().contains(".kt "), "{}", err.message());
    }

    #[test]
    fn detect_prefers_sample_toml() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("sample.toml"),
            "lang = \"c\"\nname = \"x\"\n",
        )
        .unwrap();
        touch(dir.path(), "src/main.py");
        assert_eq!(detect(dir.path()).unwrap(), Lang::C);
    }

    /// A `sample.toml` that is a link is not read for its `lang`: what it
    /// points to is outside what the sample's author gave.
    #[test]
    fn detect_reads_no_linked_sample_toml() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        fs::write(elsewhere.path().join("real.toml"), "lang = \"c\"\n").unwrap();
        std::os::unix::fs::symlink(
            elsewhere.path().join("real.toml"),
            dir.path().join("sample.toml"),
        )
        .unwrap();
        touch(dir.path(), "src/main.py");
        let err = detect(dir.path()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage, "{}", err.message());
        assert!(err.message().contains("링크가 아닌"), "{}", err.message());
    }

    #[test]
    fn detect_counts_extensions_and_ignores_declarations_and_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        touch(dir.path(), "src/main.ts");
        touch(dir.path(), "src/util.mts");
        touch(dir.path(), "types/global.d.ts");
        touch(dir.path(), "node_modules/pkg/index.py");
        touch(dir.path(), ".venv/lib/x.py");
        touch(dir.path(), "README.md");
        assert_eq!(detect(dir.path()).unwrap(), Lang::Ts);
    }

    #[test]
    fn detect_finds_c_from_headers_and_python() {
        let c = tempfile::tempdir().unwrap();
        touch(c.path(), "include/table.h");
        assert_eq!(detect(c.path()).unwrap(), Lang::C);
        let py = tempfile::tempdir().unwrap();
        touch(py.path(), "pkg/__init__.py");
        assert_eq!(detect(py.path()).unwrap(), Lang::Python);
    }

    #[test]
    fn detect_refuses_mixed_or_empty_projects() {
        let mixed = tempfile::tempdir().unwrap();
        touch(mixed.path(), "a.py");
        touch(mixed.path(), "b.c");
        let err = detect(mixed.path()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage);
        assert!(
            err.message().contains("python 1개, c 1개"),
            "{}",
            err.message()
        );

        let empty = tempfile::tempdir().unwrap();
        touch(empty.path(), "notes.txt");
        let err = detect(empty.path()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage);
        assert!(err.message().contains("--lang"), "{}", err.message());
    }

    #[test]
    fn detect_rejects_an_unknown_lang_in_sample_toml() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("sample.toml"), "lang = \"rust\"\n").unwrap();
        let err = detect(dir.path()).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage);
        assert!(err.message().contains("\"rust\""), "{}", err.message());
    }
}
