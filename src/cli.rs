//! Command-line parsing and dispatch. Messages are Korean, one line each.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use crate::commands::{self, CompareOptions};
use crate::convert::{self, ConvertOptions};
use crate::error::{EXIT_FAILED, EXIT_OK, Error};
use crate::lang::Lang;
use crate::partial::compare::PartialCompareOptions;
use crate::partial::suggest::{self, SuggestOptions};
use crate::text::escape_controls;

/// `rustport --help`.
pub const HELP: &str = "\
rustport: Python, TypeScript, C, Go 프로그램을 Rust로 옮기고 원본과 똑같이 동작하는지 확인하는 도구

사용법:
  rustport record  <샘플 폴더> [--check] [--no-sandbox]
  rustport compare <샘플 폴더> --rust <크레이트 폴더> [--json] [--target-dir <폴더>] [--no-sandbox]
  rustport compare <샘플 폴더> --partial <부분 변환 폴더> [--json] [--target-dir <폴더>]
                   [--no-sandbox]
  rustport convert <프로젝트 폴더> --out <폴더> [--lang ts|python|c|go] [--model <이름>]
                   [--record-llm <폴더> | --replay <폴더>] [--target-dir <폴더>]
                   [--skeleton-only]
  rustport convert <프로젝트 폴더> --partial <함수> --out <폴더> [--skeleton-only]
                   [--lang ts|python|c] [--model <이름>]
                   [--record-llm <폴더> | --replay <폴더>] [--target-dir <폴더>]
  rustport suggest <프로젝트 폴더> [--lang ts|python|c] [--out <파일>] [--json]

명령:
  record   원본 프로그램으로 모든 케이스를 두 번씩 실행하고, 두 결과가 같은
           케이스의 expected/를 씁니다.
           --check  쓰지 않고, 저장된 expected/와 지금 원본의 결과를 비교만 합니다.
  compare  Rust 크레이트를 cargo build --release로 빌드해 모든 케이스를 실행하고
           expected/와 비교합니다.
           --partial     --rust 대신 convert --partial이 만든 폴더를 주면, 고른 함수를
                         원본에 연결해 케이스와 함수 결과를 비교합니다(docs/partial.md).
           --json        결과를 JSON 객체 하나로 stdout에 씁니다(docs/samples.md).
           --target-dir  cargo 빌드 폴더. 주지 않으면 매번 새 임시 폴더에 빌드합니다.
  convert  프로젝트의 src/를 Rust 크레이트로 변환해 --out 폴더에 씁니다
           (docs/convert.md). TypeScript, Python, C, Go를 받습니다. 프로젝트가
           샘플(sample.toml)이면 케이스를 모두 통과할 때까지 고칩니다. Java는
           --skeleton-only로 뼈대까지만 받습니다(docs/convert-java.md).
           --lang           생략하면 sample.toml이나 파일 확장자로 정합니다.
           --model          함수를 채울 모델(기본 sonnet).
           --record-llm     모델에 보낸 요청과 응답을 이 폴더에 남깁니다.
           --replay         모델 대신 이 폴더의 녹화로 답합니다.
           --skeleton-only  규칙으로 만든 뼈대만 쓰고 cargo check로 확인합니다.
           --partial        고른 함수만 옮깁니다(docs/partial.md). suggest가 준 ID를
                            쉼표로 잇거나 rustport-partial.toml을 줍니다. TypeScript,
                            Python, C를 받습니다. --skeleton-only를 주면 뼈대만 쓰고,
                            주지 않으면 모델이 고른 함수의 본문을 채운 뒤
                            compare --partial과 같은 비교로 확인합니다(케이스가 있는
                            샘플이어야 합니다).
           격리를 쓸 수 없으면 변환하지 않습니다(--no-sandbox 없음).
           Kotlin은 아직 받지 않습니다. 샘플의 record와 compare만 됩니다.
  suggest  Rust로 옮길 만한 함수를 점수 순으로 추천하고, 나머지 함수는 빼는
           이유를 붙입니다(docs/partial.md). 샘플이면 케이스를 격리 안에서
           프로파일러로 돌려 잽니다. TypeScript, Python, C를 받습니다.
           --out   JSON 결과 파일(기본 ./rustport-suggest.json).
           --json  표 대신 JSON을 stdout에 씁니다.

빌드와 실행은 Landlock 격리 안에서 합니다(docs/sandbox.md).
  --no-sandbox  격리 없이 실행합니다(자원 상한만 적용). 믿는 코드에만 쓰세요.
                record와 compare에만 있습니다.

종료 코드: 0 전부 통과, 1 불일치나 실행 실패, 2 사용법 오류(격리를 쓸 수 없어
신뢰하지 않는 크레이트를 거절한 경우 포함)";

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Record {
        sample: PathBuf,
        check: bool,
        no_sandbox: bool,
    },
    Compare(CompareOptions),
    Convert(ConvertOptions),
    /// `convert --partial <selection>` (`docs/partial.md`).
    ConvertPartial {
        options: ConvertOptions,
        partial: String,
    },
    /// `compare --partial <folder>`.
    ComparePartial(PartialCompareOptions),
    Suggest(SuggestOptions),
}

/// Options one subcommand accepts.
struct Accepts {
    switches: &'static [&'static str],
    values: &'static [&'static str],
    positional: &'static str,
}

const RECORD: Accepts = Accepts {
    switches: &["--check", "--no-sandbox"],
    values: &[],
    positional: "샘플 폴더",
};
const COMPARE: Accepts = Accepts {
    switches: &["--json", "--no-sandbox"],
    values: &["--rust", "--partial", "--target-dir"],
    positional: "샘플 폴더",
};
const CONVERT: Accepts = Accepts {
    switches: &["--skeleton-only"],
    values: &[
        "--out",
        "--lang",
        "--model",
        "--record-llm",
        "--replay",
        "--target-dir",
        "--partial",
    ],
    positional: "변환할 프로젝트 폴더",
};
const SUGGEST: Accepts = Accepts {
    switches: &["--json"],
    values: &["--lang", "--out"],
    positional: "프로젝트 폴더",
};

/// What the words after the subcommand said.
#[derive(Default)]
struct Parsed {
    positional: Vec<OsString>,
    switches: Vec<&'static str>,
    values: BTreeMap<&'static str, OsString>,
    help: bool,
}

/// Parses the arguments after the program name.
pub fn parse(args: &[OsString]) -> Result<Command, Error> {
    let Some((first, rest)) = args.split_first() else {
        return Err(Error::usage(
            "명령이 없습니다. 사용법은 rustport --help로 볼 수 있습니다",
        ));
    };
    let accepts = match first.to_str() {
        Some("-h" | "--help" | "help") => return Ok(Command::Help),
        Some("-V" | "--version") => return Ok(Command::Version),
        Some("record") => &RECORD,
        Some("compare") => &COMPARE,
        Some("convert") => &CONVERT,
        Some("suggest") => &SUGGEST,
        _ => {
            return Err(Error::usage(format!(
                "알 수 없는 명령: {} (record, compare, convert, suggest 중 하나)",
                escape_controls(&first.to_string_lossy())
            )));
        }
    };
    let parsed = parse_words(rest, accepts)?;
    if parsed.help {
        return Ok(Command::Help);
    }
    let target = match parsed.positional.as_slice() {
        [one] => PathBuf::from(one),
        [] => {
            return Err(Error::usage(format!(
                "{} 경로가 없습니다",
                accepts.positional
            )));
        }
        [_, extra, ..] => {
            return Err(Error::usage(format!(
                "인자가 너무 많습니다: {}",
                escape_controls(&extra.to_string_lossy())
            )));
        }
    };
    let mut values = parsed.values;
    let has = |name: &'static str| parsed.switches.contains(&name);
    let lang = match values.remove("--lang") {
        None => None,
        Some(name) => {
            let text = name.to_string_lossy();
            Some(Lang::parse(&text).ok_or_else(|| {
                Error::usage(format!(
                    "지원하지 않는 언어: {} (ts, python, c, go 중 하나)",
                    escape_controls(&text)
                ))
            })?)
        }
    };
    match first.to_str() {
        Some("record") => Ok(Command::Record {
            sample: target,
            check: has("--check"),
            no_sandbox: has("--no-sandbox"),
        }),
        Some("compare") => {
            if let Some(partial) = values.remove("--partial") {
                if values.contains_key("--rust") {
                    return Err(Error::usage("--rust와 --partial은 함께 쓸 수 없습니다"));
                }
                return Ok(Command::ComparePartial(PartialCompareOptions {
                    sample: target,
                    partial: PathBuf::from(partial),
                    json: has("--json"),
                    target_dir: values.remove("--target-dir").map(PathBuf::from),
                    no_sandbox: has("--no-sandbox"),
                }));
            }
            let rust = values.remove("--rust").ok_or_else(|| {
                Error::usage("compare에는 --rust 옵션이 필요합니다(비교할 Rust 크레이트 폴더)")
            })?;
            Ok(Command::Compare(CompareOptions {
                sample: target,
                rust: PathBuf::from(rust),
                json: has("--json"),
                target_dir: values.remove("--target-dir").map(PathBuf::from),
                no_sandbox: has("--no-sandbox"),
            }))
        }
        Some("suggest") => Ok(Command::Suggest(SuggestOptions {
            project: target,
            lang,
            out: values.remove("--out").map(PathBuf::from),
            json: has("--json"),
        })),
        _ => {
            let out = values.remove("--out").ok_or_else(|| {
                Error::usage("convert에는 --out 옵션이 필요합니다(결과를 쓸 폴더)")
            })?;
            let model = match values.remove("--model") {
                None => convert::DEFAULT_MODEL.to_string(),
                Some(model) => {
                    let text = model.to_string_lossy().into_owned();
                    let valid = text.len() <= 100
                        && text
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'));
                    if !valid {
                        return Err(Error::usage(format!(
                            "--model 값이 모델 이름 형식이 아닙니다(영문, 숫자, -._): {}",
                            escape_controls(&text)
                        )));
                    }
                    text
                }
            };
            let record_llm = values.remove("--record-llm").map(PathBuf::from);
            let replay = values.remove("--replay").map(PathBuf::from);
            if record_llm.is_some() && replay.is_some() {
                return Err(Error::usage(
                    "--record-llm과 --replay는 함께 쓸 수 없습니다",
                ));
            }
            let options = ConvertOptions {
                project: target,
                out: PathBuf::from(out),
                lang,
                model,
                record_llm,
                replay,
                target_dir: values.remove("--target-dir").map(PathBuf::from),
                skeleton_only: has("--skeleton-only"),
            };
            Ok(match values.remove("--partial") {
                Some(partial) => Command::ConvertPartial {
                    options,
                    partial: partial.to_string_lossy().into_owned(),
                },
                None => Command::Convert(options),
            })
        }
    }
}

fn parse_words(words: &[OsString], accepts: &Accepts) -> Result<Parsed, Error> {
    let mut parsed = Parsed::default();
    let mut iter = words.iter();
    while let Some(word) = iter.next() {
        let bytes = word.as_bytes();
        if !bytes.starts_with(b"-") || bytes == b"-" {
            parsed.positional.push(word.clone());
            continue;
        }
        let (name_bytes, inline) = match bytes.iter().position(|&b| b == b'=') {
            Some(eq) => (&bytes[..eq], Some(OsStr::from_bytes(&bytes[eq + 1..]))),
            None => (bytes, None),
        };
        let name = String::from_utf8_lossy(name_bytes);
        if name == "-h" || name == "--help" {
            parsed.help = true;
            continue;
        }
        if let Some(switch) = accepts.switches.iter().find(|s| **s == name) {
            if inline.is_some() {
                return Err(Error::usage(format!("{switch} 옵션은 값을 받지 않습니다")));
            }
            if parsed.switches.contains(switch) {
                return Err(Error::usage(format!(
                    "같은 옵션을 두 번 줬습니다: {switch}"
                )));
            }
            parsed.switches.push(switch);
        } else if let Some(option) = accepts.values.iter().find(|s| **s == name) {
            let value = match inline {
                Some(value) => value.to_os_string(),
                None => match iter.next() {
                    Some(next) if !next.as_bytes().starts_with(b"-") => next.clone(),
                    _ => OsString::new(),
                },
            };
            if value.is_empty() {
                return Err(Error::usage(format!("{option} 옵션에 값이 없습니다")));
            }
            if parsed.values.insert(option, value).is_some() {
                return Err(Error::usage(format!(
                    "같은 옵션을 두 번 줬습니다: {option}"
                )));
            }
        } else {
            let mut known: Vec<&str> = accepts.switches.to_vec();
            known.extend(accepts.values);
            let known = if known.is_empty() {
                "없음".to_string()
            } else {
                known.join(", ")
            };
            return Err(Error::usage(format!(
                "알 수 없는 옵션: {} (쓸 수 있는 옵션: {known})",
                escape_controls(&name)
            )));
        }
    }
    Ok(parsed)
}

/// Runs a command line and returns the exit code.
pub fn run(args: &[OsString]) -> Result<u8, Error> {
    let passed = match parse(args)? {
        Command::Help => {
            say!("{HELP}");
            true
        }
        Command::Version => {
            say!("rustport {}", env!("CARGO_PKG_VERSION"));
            true
        }
        Command::Record {
            sample,
            check,
            no_sandbox,
        } => commands::record(&sample, check, no_sandbox)?,
        Command::Compare(options) => commands::compare(&options)?,
        Command::Convert(options) => convert::convert(&options)?,
        Command::Suggest(options) => suggest::suggest(&options)?,
        Command::ConvertPartial { options, partial } => {
            crate::partial::convert::convert_partial(&options, &partial)?
        }
        Command::ComparePartial(options) => crate::partial::compare::compare_partial(&options)?,
    };
    Ok(if passed { EXIT_OK } else { EXIT_FAILED })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    fn parse_str(args: &[&str]) -> Result<Command, Error> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse(&args)
    }

    fn usage(args: &[&str]) -> String {
        let err = parse_str(args).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Usage, "{args:?}: {}", err.message());
        err.message().to_string()
    }

    #[test]
    fn parses_record() {
        assert_eq!(
            parse_str(&["record", "samples/py/x"]).unwrap(),
            Command::Record {
                sample: "samples/py/x".into(),
                check: false,
                no_sandbox: false
            }
        );
        assert_eq!(
            parse_str(&["record", "--check", "s", "--no-sandbox"]).unwrap(),
            Command::Record {
                sample: "s".into(),
                check: true,
                no_sandbox: true
            }
        );
    }

    #[test]
    fn parses_compare_in_both_value_forms() {
        let want = Command::Compare(CompareOptions {
            sample: "s".into(),
            rust: "r".into(),
            json: true,
            target_dir: Some("t".into()),
            no_sandbox: false,
        });
        assert_eq!(
            parse_str(&["compare", "s", "--rust", "r", "--json", "--target-dir", "t"]).unwrap(),
            want
        );
        assert_eq!(
            parse_str(&["compare", "--json", "--rust=r", "--target-dir=t", "s"]).unwrap(),
            want
        );
        assert_eq!(
            parse_str(&["compare", "s", "--rust", "r", "--no-sandbox"]).unwrap(),
            Command::Compare(CompareOptions {
                sample: "s".into(),
                rust: "r".into(),
                json: false,
                target_dir: None,
                no_sandbox: true,
            })
        );
    }

    #[test]
    fn parses_convert_and_its_options() {
        let base = ConvertOptions {
            project: "p".into(),
            out: "o".into(),
            lang: None,
            model: "sonnet".into(),
            record_llm: None,
            replay: None,
            target_dir: None,
            skeleton_only: false,
        };
        assert_eq!(
            parse_str(&["convert", "p", "--out", "o", "--lang", "ts"]).unwrap(),
            Command::Convert(ConvertOptions {
                lang: Some(Lang::Ts),
                ..base.clone()
            })
        );
        assert_eq!(
            parse_str(&["convert", "p", "--out=o"]).unwrap(),
            Command::Convert(base.clone())
        );
        assert_eq!(
            parse_str(&[
                "convert",
                "p",
                "--out=o",
                "--model",
                "claude-sonnet-4-5",
                "--replay",
                "r",
                "--target-dir",
                "t",
                "--skeleton-only"
            ])
            .unwrap(),
            Command::Convert(ConvertOptions {
                model: "claude-sonnet-4-5".into(),
                replay: Some("r".into()),
                target_dir: Some("t".into()),
                skeleton_only: true,
                ..base.clone()
            })
        );
        // Go parses here; convert stops it without --skeleton-only (4A).
        assert_eq!(
            parse_str(&["convert", "p", "--out", "o", "--lang", "go"]).unwrap(),
            Command::Convert(ConvertOptions {
                lang: Some(Lang::Go),
                ..base.clone()
            })
        );
        // So does Java; convert writes only its skeleton so far.
        assert_eq!(
            parse_str(&["convert", "p", "--out", "o", "--lang", "java"]).unwrap(),
            Command::Convert(ConvertOptions {
                lang: Some(Lang::Java),
                ..base.clone()
            })
        );
        // And Kotlin.
        assert_eq!(
            parse_str(&["convert", "p", "--out", "o", "--lang", "kotlin"]).unwrap(),
            Command::Convert(ConvertOptions {
                lang: Some(Lang::Kotlin),
                ..base.clone()
            })
        );
        assert!(
            usage(&["convert", "p", "--out", "o", "--lang", "rust"])
                .contains("지원하지 않는 언어: rust (ts, python, c, go 중 하나)")
        );
        assert!(usage(&["convert", "p"]).contains("--out 옵션이 필요합니다"));
        assert!(usage(&["convert", "p", "--out=o", "--model", "a b"]).contains("모델 이름 형식"));
        assert!(
            usage(&[
                "convert",
                "p",
                "--out=o",
                "--replay",
                "r",
                "--record-llm",
                "q"
            ])
            .contains("함께 쓸 수 없습니다")
        );
        assert!(usage(&["convert", "p", "--out=o", "--no-sandbox"]).contains("알 수 없는 옵션"));
    }

    #[test]
    fn help_and_version() {
        for args in [
            &["--help"][..],
            &["-h"],
            &["help"],
            &["compare", "--help"],
            &["record", "x", "-h"],
        ] {
            assert_eq!(parse_str(args).unwrap(), Command::Help, "{args:?}");
        }
        assert_eq!(parse_str(&["--version"]).unwrap(), Command::Version);
    }

    #[test]
    fn usage_errors_say_what_is_wrong() {
        assert!(usage(&[]).contains("명령이 없습니다"));
        assert!(usage(&["build"]).contains("알 수 없는 명령: build"));
        assert!(usage(&["record"]).contains("샘플 폴더 경로가 없습니다"));
        assert!(usage(&["record", "a", "b"]).contains("인자가 너무 많습니다: b"));
        assert!(
            usage(&["record", "a", "--json"])
                .contains("알 수 없는 옵션: --json (쓸 수 있는 옵션: --check, --no-sandbox)")
        );
        assert!(
            usage(&["record", "a", "--check", "--check"])
                .contains("같은 옵션을 두 번 줬습니다: --check")
        );
        assert!(usage(&["record", "a", "--check=yes"]).contains("값을 받지 않습니다"));
        assert!(usage(&["compare", "a"]).contains("--rust 옵션이 필요합니다"));
        assert!(usage(&["compare", "a", "--rust"]).contains("--rust 옵션에 값이 없습니다"));
        assert!(
            usage(&["compare", "a", "--rust", "--json"]).contains("--rust 옵션에 값이 없습니다")
        );
        assert!(usage(&["compare", "a", "--rust="]).contains("--rust 옵션에 값이 없습니다"));
        assert!(usage(&["compare", "a", "--rust", "r", "--rust", "q"]).contains("두 번"));
        assert!(usage(&["convert"]).contains("변환할 프로젝트 폴더 경로가 없습니다"));
    }

    #[test]
    fn non_utf8_paths_stay_positional() {
        let raw = OsString::from(OsStr::from_bytes(b"dir-\xff"));
        let args = vec![OsString::from("record"), raw.clone()];
        assert_eq!(
            parse(&args).unwrap(),
            Command::Record {
                sample: PathBuf::from(raw),
                check: false,
                no_sandbox: false
            }
        );
    }

    /// The options are the ones the parser accepts, so an option added
    /// there without a word in the help fails here.
    #[test]
    fn help_usage_names_every_option_a_command_accepts() {
        let usage = HELP.split_once("사용법:\n").unwrap().1;
        let usage = usage.split_once("\n\n").unwrap().0;
        for (command, accepts) in [
            ("record", &RECORD),
            ("compare", &COMPARE),
            ("convert", &CONVERT),
            ("suggest", &SUGGEST),
        ] {
            let words: Vec<&str> = usage
                .split("  rustport ")
                .filter(|form| form.split_whitespace().next() == Some(command))
                .flat_map(str::split_whitespace)
                .map(|word| word.trim_matches(['[', ']']))
                .collect();
            for option in accepts.switches.iter().chain(accepts.values) {
                assert!(words.contains(option), "{command} {option}: {words:?}");
            }
        }
    }
}
