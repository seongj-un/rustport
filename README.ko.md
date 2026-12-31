# rustport

[English](README.md) | [简体中文](README.zh-CN.md) | [한국어](README.ko.md) | [日本語](README.ja.md)

[![CI](https://github.com/seongj-un/rustport/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/seongj-un/rustport/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

rustport는 Python, TypeScript, C, Go 프로그램을 Rust로 옮긴 뒤, 원본과 함께 실행해 똑같이 동작하는지 확인하는 도구입니다.

지금 버전은 0.1.0이고 Linux에서만 돕니다. 실제로 쓰기 전에 [어디까지 확인했나](#어디까지-확인했나)를 먼저 읽어 주세요.

## 동작 방식

1. **규칙이 뼈대를 만듭니다.** 언어별 프런트엔드가 소스를 읽고, 정해진 규칙이 Rust의 타입, 구조체, 함수 시그니처를 씁니다.
2. **모델이 본문을 채웁니다.** 규칙으로 쓸 수 없는 함수 본문은 `claude` CLI로 부른 Claude가 씁니다.
3. **판정은 원본이 합니다.** 크레이트를 빌드하고 원본과 같은 입력으로 실행합니다. stdout, stderr, 종료 코드, 결과 파일이 모두 같아야 합니다. 컴파일 오류와 다른 결과는 모델에 돌려주고 고치게 합니다. 모델 호출은 변환 한 번에 40회까지입니다.
4. **똑같이 만들 수 없다고 판단하면 멈춥니다.** 예를 들어 현재 시각을 읽거나 고루틴을 띄우는 프로그램이면, 모델을 부르기 전에 멈추고 이유를 알려 줍니다.

고른 함수만 옮길 수도 있습니다. 이것을 부분 변환이라고 합니다. 나머지 코드는 원래 언어로 남아 Rust 코드를 부릅니다.

## 어디까지 확인했나

아래는 이 저장소의 샘플에서 Rust 결과가 원본과 같았던 케이스 수입니다. CI가 모델을 부르지 않고 확인합니다.

| 언어 | 전체 변환 | 부분 변환 |
|---|---|---|
| TypeScript | `samples/ts/ledger` 19/19 | `samples/ts/namematch` 14/14 |
| Python | `samples/python/csvsum` 17/17 | `samples/python/dupfind` 15/15, `samples/python/depots` 12/12 |
| C | `samples/c/wordstat` 17/17 | `samples/c/blockpack` 14/14 |
| Go | `samples/go/invstock` 31/31 | 지원하지 않음 |

**이 버전에서 실제 모델로 해 본 것은 이 저장소의 샘플 세 개의 부분 변환뿐입니다.** 프로그램을 통째로 옮기는 변환은 이 버전에서 실제 모델로 해 보지 않았습니다. 숫자의 뜻은 다음과 같습니다.

- **전체 변환:** Claude가 2026년 12월에 준 답을 녹화해 두고(`tests/replay/`) CI가 재생한 결과입니다. 변환된 코드를 사람이 고치지 않았습니다. 그 뒤로 규칙과 프롬프트가 바뀌었고, 지금 버전에서 모델이 다른 프로그램을 얼마나 잘 옮기는지는 시험하지 않았습니다.
- **부분 변환:** 함수 본문은 사람이 쓴 Rust입니다(`reference-partial/`). 두 언어를 잇는 코드가 제대로 동작한다는 뜻이고, 모델이 본문을 쓸 수 있다는 뜻은 아닙니다.
- **Java:** `convert`가 Java 프로그램도 받지만 통째로만 옮깁니다. 함수 본문은 손으로 쓴 답으로만 채워 봤고(`tests/convert_java.rs`), 실제 모델로 채워 본 적은 없습니다. `samples/java/tabbook`은 정규식이 필요한 `split`에서 아직 멈춥니다.
- **모델이 채우는 부분 변환:** 2026년 12월 31일에 실제 모델(`sonnet`)이 `samples/python/dupfind`, `samples/ts/namematch`, `samples/c/blockpack`에서 `suggest`가 앞세운 함수 세 개씩을 한 번씩 채웠습니다. 셋 다 수락됐고(케이스 15/15, 14/14, 14/14, 모델 호출은 모두 4회), CI가 녹화한 답(`tests/replay/partial-*`)을 재생합니다. 다른 프로그램에서 얼마나 잘 되는지는 시험하지 않았습니다.

아직 지원하지 않는 것은 다음과 같습니다.

- Go의 `flag.NewFlagSet`, `flag.Value`, `cmp.Or`([#104](https://github.com/seongj-un/rustport/issues/104))

v1의 목표는 표준 라이브러리만 쓰는 작은 명령줄 프로그램을 통째로 옮겨 원본과 똑같이 동작하게 하는 것입니다. 언어마다 지원하는 문법과 라이브러리 함수는 [문서](#문서)에 있습니다.

## 준비물

- Linux(x86_64, aarch64). 격리에 Landlock ABI 3 이상(Linux 6.2 이상, Landlock이 켜져 있어야 함)이 필요합니다. 없으면 `convert`와 `suggest`는 실행을 거부하고, `compare`는 변환된 크레이트를 거부합니다. `record`는 경고를 내고 원본을 격리 없이 실행합니다.
- Rust와 C 링커(`cc`). CI는 답을 녹화할 때 쓴 Rust 1.100.0을 씁니다. 다른 버전에서는 새로운 컴파일 오류 때문에 재생이 멈출 수 있습니다.
- 옮길 언어의 도구. `PATH`에 있어야 합니다.

| 언어 | 도구 |
|---|---|
| TypeScript | `node` 22.18 이상, `npm` |
| Python | `python3` 3.12 이상 |
| C | `cc`, 그리고 `clang-18`이나 `clang` |
| Go | `go` 1.27 |
| Java | `java`, `javac` 17 이상 |

- 실제 모델로 변환하려면 Claude 구독으로 로그인한 `claude` CLI

## 모델 없이 해 보기

저장소 루트에서 실행합니다. Python 샘플을 쓰므로 Rust, `cc`, Python과 크레이트를 내려받을 인터넷 연결만 있으면 됩니다. `compare` 출력에서 `결과:`로 시작하는 줄에 통과한 케이스 수가 나옵니다. 모든 케이스가 통과하면 종료 코드가 0입니다.

```sh
git clone https://github.com/seongj-un/rustport.git
cd rustport
cargo build --locked

# 녹화한 답으로 샘플을 변환한 뒤 원본과 비교
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-rs \
    --replay tests/replay/py-csvsum --target-dir target/convert
target/debug/rustport compare samples/python/csvsum --rust /tmp/csvsum-rs --target-dir target/convert
```

다른 언어도 방법은 같습니다.

| 샘플 | `--replay` 폴더 | 먼저 할 일 |
|---|---|---|
| `samples/ts/ledger` | `tests/replay/ts-ledger` | `npm ci --prefix frontends/ts` |
| `samples/c/wordstat` | `tests/replay/c-wordstat` | c2rust가 설치돼 있으면 `RUSTPORT_C2RUST=/nonexistent/c2rust-transpile`을 설정합니다. c2rust 없이 녹화했기 때문입니다. |
| `samples/go/invstock` | `tests/replay/go-invstock` | |

부분 변환은 네 단계입니다. `suggest`가 옮길 만한 함수를 추천하고, `convert --partial`이 크레이트를 만들고, `cp`로 사람이 쓴 본문을 넣은 뒤, `compare --partial`로 결과를 확인합니다.

```sh
target/debug/rustport suggest samples/python/dupfind --out /tmp/dupfind-suggest.json
target/debug/rustport convert samples/python/dupfind --skeleton-only --out /tmp/dupfind-partial \
    --partial samples/python/dupfind/reference-partial/rustport-partial.toml --target-dir target/partial
cp samples/python/dupfind/reference-partial/core/src/textcore.rs /tmp/dupfind-partial/core/src/
target/debug/rustport compare samples/python/dupfind --partial /tmp/dupfind-partial --target-dir target/partial
```

## 내 프로그램 옮기기

> 실제 모델로 변환하면 소스 코드가 Claude로 전송되고 구독 한도를 씁니다. 케이스가 실패하면 그 케이스의 인자, 환경 변수, stdin, 입력 파일 이름, 기대 출력과 실제 출력도 전송됩니다. 부분 변환에서는 실패했거나 결과가 달랐던 함수 호출의 인자와 결과도 전송되므로, 입력 파일의 내용이 들어갈 수 있습니다. 케이스에 비밀 값이나 개인 정보를 넣지 마세요.

소스를 `src/` 폴더에 넣습니다. 동작까지 확인하려면 `sample.toml`과 케이스를 하나 이상 더합니다.

```
wordcount/
  sample.toml
  src/main.py
  cases/basic/case.toml
  cases/basic/input/notes.txt
```

```toml
# sample.toml
name = "wordcount"
lang = "python"
description = "파일의 단어 수를 셉니다"

[original]
run = ["python3", "-B", "{src}/main.py"]

[rust]
bin = "wordcount"
```

```toml
# cases/basic/case.toml
args = ["notes.txt"]
```

다른 언어는 `lang`을 바꾸고, `samples/`에 있는 샘플의 `[original]` 부분을 복사한 뒤 그 안의 파일 이름을 바꾸세요. TypeScript는 `npm ci --prefix frontends/ts`도 한 번 실행해야 합니다.

원본의 결과를 기록한 뒤 변환합니다.

```sh
target/debug/rustport record wordcount
target/debug/rustport convert wordcount --out wordcount-rs
```

`sample.toml`이 없으면 Rust 코드가 빌드되는지만 확인합니다. 새 크레이트에는 `rustport-report.json`이 함께 나옵니다. 함수마다 규칙과 모델 중 누가 썼는지, 어떤 케이스가 통과했는지, 원본과 다를 수 있는 점이 무엇인지 적혀 있습니다.

| 명령 | 하는 일 | 모델 호출 |
|---|---|---|
| `record <샘플>` | 원본을 실행해 결과를 저장 | 없음 |
| `compare <샘플> --rust <크레이트>` | 크레이트를 실행해 저장한 결과와 비교 | 없음 |
| `convert <프로젝트> --out <폴더>` | 프로그램 전체를 변환 | 있음 |
| `convert <프로젝트> --out <폴더> --skeleton-only` | 타입과 시그니처만 작성 | 없음 |
| `suggest <프로젝트>` | 옮길 만한 함수를 추천(Go, Java 제외) | 없음 |
| `convert <샘플> --partial <함수> --out <폴더>` | 고른 함수만 변환(Go, Java 제외) | 있음 |

종료 코드는 모두 통과하면 0, 결과가 다르거나 실행에 실패하거나 변환을 끝내지 못하면 1, 사용법이 틀리거나 격리를 쓸 수 없으면 2입니다. 모든 옵션은 `rustport --help`에 나옵니다.

## 안전

rustport는 모델이 쓴 코드를 빌드하고 실행합니다. 빌드와 실행은 Landlock(파일, TCP), seccomp(소켓), 자원 상한으로 격리하고, 빌드하기 전에 크레이트를 검사합니다. `convert`에는 격리를 끄는 옵션이 없습니다. 변환된 프로그램을 직접 실행할 때는 격리가 적용되지 않습니다.

그래도 남는 위험은 [docs/sandbox.md](docs/sandbox.md)에 적었습니다. 샘플의 `sample.toml`은 어떤 명령이든 실행할 수 있으니, 남이 준 샘플은 남이 준 프로그램처럼 다뤄 주세요. 취약점은 [SECURITY.md](SECURITY.md)에 적힌 방법으로 알려 주세요.

## 문서

- 전체 변환: [공통 흐름, 옵션, 보고서, TypeScript](docs/convert.md), [Python](docs/convert-python.md), [C](docs/convert-c.md), [Go](docs/convert-go.md), [Java](docs/convert-java.md)
- 부분 변환: [공통 흐름, Python](docs/partial.md), [TypeScript](docs/partial-ts.md), [C](docs/partial-c.md)
- [샘플 형식과 판정 규칙](docs/samples.md)
- [실행 격리](docs/sandbox.md)
- [중간 표현](docs/ir.md)

## 기여하기

버그 신고와 pull request를 환영합니다. 개발 환경, 검사 방법, pull request를 보낼 브랜치는 [CONTRIBUTING.md](CONTRIBUTING.md)(영어)에 있습니다. 이슈와 pull request는 한국어로 써도 됩니다.

## 라이선스

[MIT](LICENSE)
