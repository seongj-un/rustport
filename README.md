# rustport

이미 있는 Python, TypeScript, C 코드를 Rust로 자동 변환하는 도구입니다.

규칙으로 뼈대(타입, 구조체, 함수 시그니처)를 만들고, 규칙으로 처리하지 못하는 함수 본문만 LLM이 채웁니다. 변환 결과는 원본과 같은 입력으로 실행해서 출력, 종료 코드, 결과 파일이 같은지 확인합니다.

## 상태

2단계(Python)를 진행 중입니다. TypeScript 변환은 1단계에서 끝났고, 샘플 `samples/ts/ledger`는 사람 손 없이 변환한 결과가 19개 케이스를 모두 통과합니다. Python은 프런트엔드, 케이스 실행 중 타입 수집, 뼈대 규칙, 런타임 위에 모델이 함수 본문을 채웁니다. `samples/python/csvsum`을 사람 손 없이 변환한 결과가 17개 케이스를 모두 통과합니다([docs/convert-python.md](docs/convert-python.md)). 보지 않은 Python 샘플로 일반성을 확인하는 것은 다음 차례입니다. C 변환은 3단계입니다.

- `rustport convert`([docs/convert.md](docs/convert.md)): TypeScript 프로젝트의 `src/`를 Rust 크레이트로 옮깁니다. TypeScript 컴파일러 API로 읽은 중간 표현([docs/ir.md](docs/ir.md))에서 규칙이 타입과 함수 시그니처를 만들고, 함수 본문은 이 서버의 Claude 구독으로 `claude` CLI가 채웁니다. 샘플이면 격리 안에서 빌드하고 케이스를 돌려, 컴파일 오류와 케이스 차이를 모델에 돌려줍니다. 결과 크레이트에는 `rustport-report.json`(함수별 규칙/LLM/실패, 케이스 결과, `unsafe` 개수, 실행 시간, LLM 호출 수와 사용량)이 함께 남습니다.

- `rustport record`, `rustport compare`: 원본 프로그램과 Rust 크레이트를 같은 입력으로 실행해 stdout, stderr, 종료 코드, 결과 파일을 비교합니다.
- 부분 변환(5단계, [docs/partial.md](docs/partial.md)): `rustport suggest`가 Python 프로젝트에서 Rust로 옮길 만한 함수를 이유와 함께 추천하고, `convert --partial`이 고른 함수만 core 크레이트와 PyO3 경계 크레이트로 만들며, `compare --partial`이 원본이 그 함수를 부르는 형태로 케이스, 함수 대조, 시간을 봅니다. `convert --partial`에서 `--skeleton-only`를 빼면 모델이 core 본문을 채우고, `compare --partial`의 결과가 조건을 모두 채워야 수락합니다(5B. Python, TypeScript, C 프로젝트).
- 실행 격리([docs/sandbox.md](docs/sandbox.md)): 빌드와 실행은 모두 Landlock(파일, TCP), seccomp(소켓 차단), 자원 상한 안에서 돕니다. cargo는 깨끗한 환경으로 돌고, 빌드 전에 크레이트를 검사합니다(빌드 스크립트, cargo 설정, 허용 목록 밖 의존성, `src/` 밖 소스 거절).
- 언어별 샘플 CLI 3개(`samples/`)와 케이스, 사람이 손으로 옮긴 Rust 정답 크레이트(`reference-rust/`)
  - `samples/python/csvsum`: 판매 CSV를 열로 묶어 건수, 합계, 평균을 표나 JSON으로 냅니다.
  - `samples/ts/ledger`: 거래 내역을 읽어 계좌별 잔액과 원장 보고서, JSON 요약을 만듭니다.
  - `samples/c/wordstat`: 직접 만든 해시 테이블로 단어 빈도를 세는 텍스트 통계 도구입니다.
  - `samples/python/dupfind`(부분 변환용): 웹 프레임워크를 흉내 낸 바깥층과 편집 거리 계산 핵심으로 중복 상품 이름을 찾습니다. 정답은 `reference-rust/` 대신 `reference-partial/`(고른 함수와 손으로 쓴 core)입니다.
- LLM 백엔드 인터페이스(`src/llm.rs`): 녹화된 응답을 돌려주는 `ReplayBackend`, 이 서버의 Claude 구독으로 `claude` CLI를 실행하는 `ClaudeCliBackend`

## 사용법

```sh
cargo build
target/debug/rustport record  samples/python/csvsum            # 원본 결과를 expected/에 기록
target/debug/rustport record  samples/python/csvsum --check    # 기록과 지금 원본이 같은지 확인
target/debug/rustport compare samples/python/csvsum \
    --rust samples/python/csvsum/reference-rust --target-dir target/samples
target/debug/rustport compare samples/python/csvsum \
    --rust samples/python/csvsum/reference-rust --json           # JSON 보고서 하나

npm ci --prefix frontends/ts                                     # TypeScript 프런트엔드(처음 한 번)
target/debug/rustport convert samples/ts/ledger --out /tmp/ledger-rs \
    --target-dir target/convert                                  # 실제 모델 호출(구독 한도 사용)
target/debug/rustport convert samples/ts/ledger --out /tmp/ledger-rs \
    --replay tests/replay/ts-ledger --target-dir target/convert   # 녹화로 재현(모델 호출 없음)
target/debug/rustport compare samples/ts/ledger --rust /tmp/ledger-rs --target-dir target/convert
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-rs \
    --replay tests/replay/py-csvsum --target-dir target/convert  # Python, 녹화로 재현
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-skel \
    --skeleton-only --target-dir target/convert                  # Python 뼈대만(모델 호출 없음)

target/debug/rustport suggest samples/python/dupfind             # 부분 변환 후보(모델 호출 없음)
target/debug/rustport convert samples/python/dupfind --skeleton-only --out /tmp/dupfind-partial \
    --partial samples/python/dupfind/reference-partial/rustport-partial.toml --target-dir target/partial
cp samples/python/dupfind/reference-partial/core/src/textcore.rs /tmp/dupfind-partial/core/src/
target/debug/rustport compare samples/python/dupfind --partial /tmp/dupfind-partial --target-dir target/partial
target/debug/rustport convert samples/python/dupfind --out /tmp/dupfind-filled \
    --partial textcore.py:near_pairs,textcore.py:edit_distance,textcore.py:group_pairs \
    --record-llm /tmp/dupfind-rec --target-dir target/partial    # 모델이 core 본문을 채움(실제 모델 호출)
```

- 종료 코드: 0 전부 통과, 1 불일치나 실행 실패(빌드 전 검사 거절, 빌드 실패, 시간 초과 포함), 2 사용법 오류(잘못된 인자, 없는 폴더, 잘못된 `sample.toml`/`case.toml`, Landlock이 없어 신뢰하지 않는 크레이트를 거절한 경우)
- Linux(x86_64, aarch64)에서만 돕니다. 격리에는 Landlock ABI 3 이상(Linux 6.2 이상)이 필요합니다. Landlock이 없으면 샘플과 그 `reference-rust`만 격리 없이 실행하고, 다른 크레이트는 `--no-sandbox`를 줘야 실행합니다.
- 원본을 실행하려면 `python3`, `node`(22.18 이상, 타입 제거로 `.ts`를 바로 실행), `cc`가 `PATH`에 있어야 합니다.
- `convert`는 `--no-sandbox`가 없습니다. LLM이 쓴 코드는 항상 격리 안에서 빌드하고 실행하며, Landlock을 쓸 수 없으면 변환하지 않습니다. 실제 모델 호출은 `claude` CLI가 구독으로 로그인돼 있어야 하고, 사용 한도 오류(429)가 나면 다시 시도하지 않고 멈춥니다.
- 샘플 형식, 케이스 실행 규칙, JSON 보고서 형식은 [docs/samples.md](docs/samples.md), 격리는 [docs/sandbox.md](docs/sandbox.md), 변환은 [docs/convert.md](docs/convert.md)와 [docs/convert-python.md](docs/convert-python.md)(Python 지원 범위 포함), 부분 변환은 [docs/partial.md](docs/partial.md), 중간 표현은 [docs/ir.md](docs/ir.md)에 있습니다.

## 개발

- 검사: `npm ci --prefix frontends/ts` 뒤 `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. 시험은 실제 `rustport` 바이너리로 세 샘플과 일부러 틀린 크레이트를 실행하고, 녹화한 ledger 변환을 재현해 19/19를 확인합니다. `tests/sandbox.rs`는 Landlock이 없으면 실패합니다(건너뛰지 않음).
- CI(`.github/workflows/ci.yml`)는 위 검사에 더해 세 샘플의 `record --check`(Python 샘플은 3.12로 한 번 더), `compare --rust reference-rust`, 녹화로 재현한 ledger와 csvsum 변환과 그 `compare`, csvsum의 Python 뼈대 `cargo check`(`--skeleton-only`)를 실행합니다. LLM은 호출하지 않습니다. CI의 Rust 버전은 녹화를 만든 버전(1.100.0)에 고정합니다(이유와 다시 녹화하는 절차는 [docs/convert.md](docs/convert.md)).
- 실제 Claude 호출 확인: `cargo run --example claude_smoke -- haiku`. 봇들이 같은 구독 한도를 쓰므로 백엔드를 바꿨을 때만 손으로 한 번 실행합니다.

## v1 목표

- 지원 언어: Python, TypeScript, C
- 완성 기준: 표준 라이브러리만 쓰는 작은 CLI 프로젝트를 통째로 변환해 원본과 똑같이 실행되는 것
- 단계: 0단계(골격, 샘플, 비교 실행기) → 1단계 TypeScript → 2단계 Python → 3단계 C

## 라이선스

MIT
