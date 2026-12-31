# 변환(`rustport convert`)

`rustport convert <프로젝트> --out <폴더>`는 TypeScript 프로젝트의 `src/`를 Rust 크레이트로 옮깁니다(Python에서 다른 점과 지원 범위는 [convert-python.md](convert-python.md)). 규칙이 뼈대(타입, 구조체, 함수 시그니처)를 만들고, 함수 본문은 LLM이 채웁니다. 프로젝트가 샘플(`sample.toml`이 있는 폴더)이면 케이스를 모두 통과할 때까지 빌드 오류와 케이스 차이를 모델에 돌려줍니다.

```sh
target/debug/rustport convert samples/ts/ledger --out /tmp/ledger-rs --target-dir target/convert
target/debug/rustport compare samples/ts/ledger --rust /tmp/ledger-rs --target-dir target/samples
```

- 종료 코드: 0 변환 완료(빌드 성공, 실패한 함수 0개, 샘플이면 케이스 전부 통과), 1 미완료(보고서에 이유), 2 사용법 오류(Landlock을 쓸 수 없는 경우 포함)
- 출력: `--out` 폴더의 크레이트(`Cargo.toml`, `src/`)와 보고서 `rustport-report.json`, stdout의 요약
- 참고: 규칙이 옮기지 못했거나 원본과 다를 수 있다고 적은 것(보고서의 `notes`)은 모델을 부르기 전에 화면에 `참고` 줄로 100개까지 나옵니다. `--skeleton-only`와 같은 형식입니다. 마지막 줄에는 보고서의 `notes`가 모두 몇 개인지 적습니다(`변환 완료: <보고서> (참고 3개는 이 보고서의 notes에 있습니다)`). 케이스를 모두 통과해도 적습니다. 케이스가 지나지 않는 코드에 대한 참고일 수 있기 때문입니다(issue #271). 이 수에는 채우는 동안 더해진 참고도 들어가므로 앞에 나온 줄보다 많을 수 있습니다.
- `--out`은 새 폴더, 빈 폴더, 또는 이전 변환 결과(`rustport-report.json`이 있는 폴더)만 받습니다. 이전 결과면 `Cargo.toml`, `src/`, 보고서만 지우고 다시 씁니다.

## 옵션

- `--lang ts`: 생략하면 `sample.toml`의 `lang`, 그다음 파일 확장자로 정합니다. TypeScript와 Python(`python`)을 변환합니다. Python에서 다른 점은 [convert-python.md](convert-python.md)에 있습니다. C(`c`)와 Go(`go`)도 변환하며, 다른 점은 [convert-c.md](convert-c.md)와 [convert-go.md](convert-go.md)에 있습니다. Java(`java`)도 변환하지만 실제 모델로는 아직 확인하지 않았습니다([convert-java.md](convert-java.md), issue #344). Kotlin(`kotlin`)은 아직 변환하지 않습니다. 프로젝트를 주면 사용법 오류(종료 코드 2)로 멈추고, 샘플의 `record`와 `compare`만 됩니다(issue #345). `.java`와 `.kt`가 함께 있으면 언어를 정하지 않고 `--lang`을 묻습니다. Kotlin 스크립트(`.kts`)는 소스로 세지 않습니다.
- `--model <이름>`: 함수를 채울 모델. 기본 `sonnet`.
- `--record-llm <폴더>`: 모델에 보낸 요청과 응답을 요청마다 파일 하나로 남깁니다(`src/llm.rs`의 `ReplayBackend` 형식). 새 폴더나 빈 폴더만 받습니다. 한 실행에서 같은 요청이 다시 나오면(검사가 거절한 수정은 크레이트를 그대로 두므로 다음 프롬프트도 같습니다) 두 번째부터는 `<키>-2.json`, `<키>-3.json`으로 남기고, 재생은 같은 순서로 답합니다. 첫 번째는 번호 없는 `<키>.json`이라 이전 녹화도 그대로 맞습니다. 파일마다 몇 번째 응답인지 `"seq": n`으로 적습니다. 재생에서 녹화된 횟수보다 더 물으면 재생이 녹화 때와 다른 길로 간 것이므로, 대신 답하지 않고 "녹화된 응답이 없습니다"(몇 번 녹화됐고 몇 번째로 물었는지)로 멈춥니다. `seq`가 없는 파일은 순번 녹화 이전 형식이라(그때는 같은 요청을 한 번만 남겼습니다) 몇 번을 물어도 마지막 파일로 답합니다. 파일의 `seq`와 파일 이름의 순번이 다르면 쓸 수 없는 녹화로 봅니다.
- `--replay <폴더>`: 모델 대신 녹화로 답합니다. 녹화에 없는 요청이 나오면 거기서 멈춥니다. 시험과 CI는 이 방식만 씁니다. 멈출 때 그 요청을 폴더에 `<키>.missed.json`으로 남깁니다(아래 "다시 녹화하기"). 이 파일은 폴더 안에 새 파일로 만든 뒤 그 이름으로 바꿔 넣습니다. 그래서 같은 이름의 링크가 폴더에 있어도 링크가 가리키는 파일에는 쓰지 않고, 링크를 이 파일로 바꿉니다(issue #191).
- `--target-dir <폴더>`: 생성 크레이트의 cargo 빌드 폴더. 주지 않으면 변환 한 번 동안 쓰는 임시 폴더를 만듭니다. 규칙은 `compare --target-dir`과 같습니다(`docs/samples.md`).
- `--skeleton-only`: 모델을 부르지 않고 `todo!()` 본문의 뼈대만 쓴 뒤 격리 안에서 `cargo check`로 확인합니다. 뼈대가 컴파일되지 않으면 규칙의 버그입니다. 시그니처를 모델이 정하는 함수나 상수(제네릭 함수 등)는 뼈대에 없으므로, 이 모드에서는 자리 표시 함수 `pub fn name() { todo!() }`를 둡니다. 그래야 다른 모듈의 `use crate::a::{name}`이 풀립니다. 자리 표시 함수는 프롬프트에 보이지 않고, 검증 루프의 "뼈대만" 확인(아래)도 같은 렌더링을 씁니다.
- `--no-sandbox`는 없습니다. 변환 결과는 LLM이 쓴 코드라 항상 격리 안에서 빌드하고 실행합니다(`docs/sandbox.md`). Landlock을 쓸 수 없으면 변환하지 않습니다.

## 입력

변환이 읽는 것은 `sample.toml`의 언어와 `<프로젝트>/src`뿐입니다. `src` 폴더 자체가 링크이면 사용법 오류(종료 코드 2)로 멈춥니다. 링크를 따라가면 프런트엔드가 링크가 가리키는 폴더를 읽고(격리도 그 폴더 읽기를 허용), 그 파일이 프롬프트와 녹화로 가기 때문입니다. `src` 안의 링크도 프런트엔드가 멈춥니다(TypeScript와 Python 모두). 읽을 권한이 없는 폴더가 `src`나 그 아래에 있으면 그 모듈만 빼고 옮기지 않고, 폴더 이름을 적고 종료 코드 1로 멈춥니다. 읽지 않기로 한 폴더(Python은 [docs/convert-python.md](convert-python.md)의 "단계")와, `[original] build`가 있는 C 프로젝트에서 빌드가 쓰지 않는 폴더는 권한이 없어도 멈추지 않습니다(issue #187). C는 그때 읽을 파일을 빌드 명령에서 얻기 때문입니다. 읽은 소스 파일이 0개이면 네 언어 모두 사용법 오류(종료 코드 2)이고 아무것도 쓰지 않습니다. `suggest`와 `convert --partial`도 같습니다(issue #145). 샘플의 `reference-rust/`는 읽지 않고, 프로젝트 폴더의 다른 파일도 훑지 않습니다. 검증 단계는 `cases/`의 케이스 정의와 기대 결과를 `compare`와 같은 엔진으로만 씁니다. 그래서 모델이 보는 정답 정보는 실패한 케이스의 차이뿐입니다.

## 단계

1. **프런트엔드**: `frontends/ts/extract.mjs`가 TypeScript 컴파일러 API(6.0.3 고정, 타입 검사기 포함)로 `src/`를 읽어 중간 표현을 냅니다(`docs/ir.md`). 실행하려면 먼저 `npm ci --prefix frontends/ts`가 필요합니다.
2. **뼈대(규칙)** `src/skeleton/`: TypeScript 파일마다 Rust 모듈 하나, 타입 선언, 함수 시그니처, 런타임 `src/js.rs`, 예외 `src/thrown.rs`, `src/main.rs`.
3. **채우기(LLM)** `src/fill/`: 모듈마다 요청 하나로 그 모듈의 함수를 받고, 함수 하나씩 검사합니다.
4. **검증 루프** `src/verify/`: 격리 안 빌드, 컴파일 오류를 함수별로 돌려주기, 케이스 실행과 차이 돌려주기.
5. **보고서**: `rustport-report.json`과 stdout 요약.

## 뼈대 규칙

### 모듈과 이름

- `a/b.ts`는 `src/a_b.rs`가 됩니다. rustc는 ASCII가 아닌 이름의 모듈 파일을 읽지 않으므로(E0754, issue #213), 네 언어 모두 파일과 폴더 이름에서 ASCII가 아닌 글자는 `_`로 바꾸고, 이어진 `_`는 하나로 줄이며 맨 앞과 맨 뒤의 `_`는 뺍니다(`naïve.ts`는 `na_ve`, `2024년/결산_v2.ts`는 `n2024_v2`). 남는 글자가 없으면 `module`이고, 이름이 겹치면 번호를 붙입니다(`도구/계산.ts`는 `module`, `도구/출력.ts`는 `module2`). 원래 이름은 모듈의 첫 줄(`Converted from ...`)에 그대로 있습니다. Rust나 뼈대가 쓰는 이름(`main`, `js`, `thrown`, `lib`, `std` 등)과 `process`는 `_ts`를 붙입니다(`main.ts`는 `main_ts`, `process.ts`는 `process_ts`). `process`는 검사가 `process::` 경로를 어디서나 `std::process`로 읽어, 규칙이 쓴 `use crate::process::{...}`가 변환 전체를 멈추게 하기 때문입니다. Python도 같습니다(`process.py`는 `process_py`).
- 함수, 메서드, 변수 이름은 snake_case, 타입은 PascalCase, 리터럴 상수는 SCREAMING_SNAKE_CASE입니다. Rust 예약어와 겹치면 `_`를 붙입니다. 자유 함수, 상수, import, 매개변수, 필드 이름 `process`도 `process_`가 됩니다. 필드는 `#[serde(rename = "process")]`로 JSON 이름을 지킵니다. 검사는 매크로 호출 안의 `process`(`println!("{}", process(x))`)를 `std::process` 모듈로 보고 거절하기 때문입니다(`r#process`도 `process`로 읽습니다).
  - `include`, `include_str`, `include_bytes`, `macro_rules`, `unsafe`, `extern`, `macro`도 같은 자리에서 `_`가 붙습니다(`include_`, issue #169). 응답 검사와 크레이트 검사는 이 낱말을 매크로나 예약어로 보고 어디에 있든 거절하며, `r#unsafe`도 같게 읽습니다. 검사는 그대로 두고 규칙이 이름을 바꿉니다. 이런 이름의 모듈은 `include_ts`, `include_py`처럼 언어가 붙습니다. 네 언어에 모두 적용됩니다.
  - 지역 변수의 이름은 모델이 정합니다. 함수의 원문에 이런 이름이 있으면 그 함수의 요청에 `include_`로 쓰라는 문장이 하나 붙고, 없으면 요청은 전과 같습니다(C의 `#include`와 `extern`은 세지 않습니다).
  - 한 struct의 필드끼리, 한 함수의 매개변수끼리 이름이 겹치면 숫자를 붙입니다. `type`, `Type`, `type2`는 `r#type`, `type2`, `type22`입니다(숫자가 붙은 이름은 예약어가 아니므로 `r#`를 쓰지 않습니다). C는 원문이 이미 Rust 이름과 같은 것부터 이름을 정하므로 `r#type`, `type3`, `type2`입니다([convert-c.md](convert-c.md)의 "이름", issue #242).
- import는 `use crate::<모듈>::{...}`가 됩니다. 별칭 import는 `as`로 옮깁니다. 한 이름이 값과 타입 둘 다이면(`const Color`와 `type Color`) 둘을 함께 가져오고(`{Color, color}`), `import type`이면 타입만 가져옵니다(issue #144). TypeScript의 `Color`와 `color`는 Rust에서 한 이름이라, 그 모듈에 이미 있는 이름의 값은 `color as color2`로 가져오고 `notes`에 적습니다. `node:fs` 같은 런타임 모듈은 `src/js.rs`가 대신합니다.
- 규칙이 쓰는 주석과 알림(보고서의 `notes`와 `frontend_notes`, 화면의 `참고`, `프런트엔드`, `범위 밖` 줄)에 나오는 원문의 이름, 파일 경로, 타입은 줄을 끊거나 글의 방향을 바꾸는 문자(줄바꿈과 ESC 같은 제어 문자, U+2028, U+2029, U+202A~U+202E, U+2066~U+2069)와 보이지 않으면서 옆 문장 부호의 자리를 바꾸는 방향 표시(U+061C, U+200E, U+200F, issue #206)를 `\n`, `\u{1b}` 같은 표기로 바꿔 적습니다. 그런 이름이 주석을 끊고 크레이트의 코드가 되거나 알림을 여러 줄로 나누지 않게 하기 위해서이고(issue #136), 그런 문자가 없는 이름은 그대로 나옵니다.
  - 다음 자리도 같은 표기로 적습니다(issue #146): 모델에 보내는 요청의 함수 목록과 소스 제목에 나오는 이름과 파일 경로, 타입을 관찰하지 못한 케이스의 이유(`기록 없음`, 원본의 stderr 끝부분), `suggest`의 `프로파일 없음` 줄, `compare`가 보여 주는 다른 줄의 발췌, `record --check`가 원본이 요청한 권한을 견줄 때 보여 주는 경로, 실패한 케이스를 고쳐 달라는 요청의 파일 경로, C 부분 변환의 바인더 주석. 요청의 개요에서 `/* */` 안에 적는 이름은 `*/`와 `/*`도 띄어 적어서 주석이 이름에서 끝나지 않습니다.
  - rustport가 멈추면서 보여 주는 오류 문장 전체와 `requested_modes.json`이 틀린 이유, 녹화에 없는 요청에서 달라진 줄, 보고서의 함수 이름과 파일(`ts_name`, `ts_file`), 케이스를 돌린 Python의 버전도 같습니다(issue #206).
  - `\`는 `compare`가 보여 주는 다른 줄의 발췌에서만 `\\`로 적습니다. 그래서 탭이 든 줄과 `\t` 두 글자가 든 줄이 다르게 보입니다. 다른 자리의 `\`는 그대로여서, 이미 바꿔 적은 글을 다시 지나도 달라지지 않습니다.
  - Rust 이름이 될 수 없는 타입 매개변수(Python의 `Generic["a"]`와 `*Ts`, TypeScript의 `interface A<_>`)가 있으면 그 타입은 "Rust 이름으로 쓸 수 없는 타입 매개변수가 있습니다"라는 이유로 모델에 맡깁니다. 전에는 매개변수의 원문이 크레이트의 코드에 그대로 들어갔습니다. `type`이나 `union` 같은 예약어는 이름이므로 거절하지 않고 `Type`, `Union`으로 바꿉니다. 문자열 리터럴의 유니언인 별칭(`type Kind<_> = "x" | "y"`)은 매개변수가 없는 enum이 되므로 매개변수의 이름을 보지 않고, 쓰는 곳의 타입 인자는 뺍니다.

### 타입

| TypeScript | Rust |
|---|---|
| `number` | `f64` (정수로만 쓰여도 v1은 `f64`) |
| `string`, 문자열 리터럴 | `String` |
| `boolean` | `bool` |
| `void`, `never` | `()` |
| `T[]`, `readonly T[]` | `Vec<T>` |
| `[A, B]` | `(A, B)` |
| `Map<K, V>`, `Record<K, V>`, `{ [key: string]: V }` | `IndexMap<K, V>` (넣은 순서 유지. `Record<number, V>`와 `{ [id: number]: V }`의 키는 속성 이름이라 `String`) |
| `Set<T>` | `IndexSet<T>` |
| `T \| null`, `T \| undefined`, 선택 필드 `x?: T` | `Option<T>` |
| 문자열 리터럴 유니언 `"a" \| "b"` | `enum` (`as_str`, `parse`, `ALL`, `Display`, 문자열 순서 비교). 변형 이름이 같아지는 값은 선언 순서로 번호를 붙입니다(`"+" \| "-"`는 `V`, `V2`) |
| 숫자 리터럴 유니언, 불리언 리터럴 유니언 | `f64`, `bool` |
| 문자열 판별 필드를 가진 객체 유니언 | `#[serde(tag = "...")]` `enum` (판별 필드와 공통 필드 접근 메서드). 판별 값들이 이름 붙은 문자열 리터럴 유니언의 값들과 같으면(순서는 달라도 됩니다) 판별 필드 메서드는 그 `enum`의 값을 돌려줍니다. 공통 필드는 원본 이름, Rust 이름, 타입이 모든 변형에서 같은 필드입니다 |
| 불리언이나 숫자 판별 필드를 가진 객체 유니언 | `enum` (같은 접근 메서드, JSON은 규칙이 쓴 `Serialize`). [아래](#불리언과-숫자-판별-필드) |
| interface, 객체 type alias, 익명 객체 타입, `Pick`, 교차 타입 | `struct` (익명이면 쓰이는 자리 이름으로 짓습니다: `Summary.period`는 `SummaryPeriod`) |
| 클래스의 객체를 담는, 메서드가 있는 interface `interface Sink { write(line: string): void }` | `trait`과 클래스마다 `impl`. 값은 `Rc<dyn Sink>`, 쓰면서 객체가 바뀌면 `Rc<RefCell<dyn Sink>>` |
| class | `struct` + `impl` (`#name` 필드만 JSON에서 빠짐. TypeScript의 `private`는 컴파일 때만 있는 표시라 `JSON.stringify`가 출력하므로 그대로 둠) |
| `Error`를 상속한 class | `name`, `message` 필드와 위 오류 클래스의 필드를 가진 `struct`, `Exception`의 변형 하나 (아래 "오류 클래스의 상속") |
| 함수 타입 `(a: A) => R` | `Rc<dyn Fn(&A) -> R>`. 부르기만 하는 매개변수는 `&dyn Fn(&A) -> R`(아래 "함수를 값으로 쓰는 곳") |
| 자기 자신을 값으로 담는 타입 `interface Tree { left: Tree \| null }` | 순환을 닫는 필드에 `Box`: `left: Option<Box<Tree>>` |
| 자기 자신을 가리키는 별칭 `type Nest = Nest[]` | 그 타입을 감싼 `struct Nest(pub Vec<Nest>)` (`#[serde(transparent)]`, `Deref`) |
| 필드가 쓰지 않는 타입 매개변수 `interface Event<T> { name: string }` | `unused_params: std::marker::PhantomData<T>` 필드 (JSON에서 빠짐) |
| `RegExp` | `regex::Regex` |
| `unknown`, `any` | 매개변수에서는 `&impl serde::Serialize`, 다른 자리에서는 옮기지 못함 |

- `process`와 `node:fs`가 주는 값에는 타입이 있습니다(issue #159). 런타임에 있는 API만 `frontends/ts/node.d.ts`에 선언해 두었고, 프로젝트에 `@types/node`가 없어도 됩니다.
  - `process.argv`와 `process.argv.slice(..)`는 문자열 배열, `readFileSync(path, "utf8")`(`"utf-8"`, `{ encoding: "utf8" }`도 같음)은 문자열, `existsSync(..)`는 불리언, `process.stdout.write(..)`는 불리언, `writeFileSync`·`appendFileSync`는 값이 없습니다. `const lines = readFileSync(0, "utf8").split("\n")`은 `Vec<String>`입니다.
  - 인자 하나(`process.argv[2]`, `const args = process.argv.slice(2)`의 `args[0]`)는 없을 수 있으므로 `Option<String>`입니다. `process.argv[2]!`와 `process.argv[2] ?? "x"`는 `String`입니다. 소스가 타입을 적었으면(`const out: string = process.argv[3]`) 적은 타입을 따릅니다.
  - 그 밖의 Node API(`process.env`, `statSync`, `readdirSync`, 인코딩 없는 `readFileSync`, 인코딩이 변수인 것)가 주는 값은 `any`이고, `process`나 `fs` 자체를 담은 이름도 `any`입니다.
  - 프로젝트가 `process`를 직접 선언했으면(`declare const process`, `.d.ts` 파일) 그 선언을 따릅니다. 소스 폴더의 `@types/node`는 `/// <reference types="node" />`로 불러올 때만 읽습니다. `.ts` 파일 안의 `declare global { var process: .. }`보다는 `node.d.ts`가 앞섭니다.
- 속성 없이 인덱스 시그니처 하나만 있는 타입은 `Record`와 같이 옮깁니다(`interface Lines { [word: string]: number[] }`는 `pub type Lines = IndexMap<String, Vec<f64>>;`). 호출 시그니처만 있는 interface는 함수 타입입니다. 자기 자신을 담는 사전(`interface Tree { [name: string]: Tree }`)과 함수 타입은 아래의 자기 자신을 가리키는 별칭처럼 그 타입을 감싼 struct가 됩니다(`pub struct Tree(pub IndexMap<String, Tree>);`). 속성과 함께 있는 인덱스 시그니처(`type Stats = { total: number; [key: string]: number }`)와 두 개인 인덱스 시그니처는 담을 Rust 타입이 없어, 그 타입을 이유와 함께 거절하고 쓰는 함수의 시그니처는 모델이 정합니다. 모듈 최상위의 interface에 적은 것은 속성만 옮기고 "지원하지 않는 구문"으로 알립니다(issue #149). 자기 타입 매개변수가 있는 호출 시그니처(`interface Mapper { <T>(x: T): T }`)도 이유와 함께 거절합니다. 별칭으로 적은 것(`type Fmt = <D extends Date>(date: D) => string`)과 필드, 매개변수, 반환 타입에 바로 적은 것(`fmt: <T>(x: T) => T`)도 같습니다(issue #226).
  - `Record`의 키가 숫자면(`Record<number, V>`, `Record<1 | 2, V>`) 속성 이름이므로 `String`입니다.
  - 한계: JavaScript 객체는 `10`처럼 정수로 읽히는 키를 작은 수부터 앞에 두는데, `IndexMap`은 넣은 순서입니다. 그런 키를 담은 객체를 도는 순서나 `JSON.stringify`의 순서가 원본과 다를 수 있습니다.
- 함수, 블록, `namespace` 안에 선언한 타입은 모듈의 항목이 아니라서, 그 타입이 시그니처나 상수에 나오면 쓰이는 자리에 내용을 풀어 씁니다(`function longest() { interface Row { .. } .. }`의 반환 타입은 `LongestRow`를 담은 struct). 안쪽 class의 값을 돌려주는 함수는 시그니처를 모델이 정합니다(issue #148).
- 필드 이름이 바뀌면 `#[serde(rename = "...")]`로 JSON 이름을 지킵니다. `undefined`가 될 수 있는 선택 필드는 `skip_serializing_if`로 JSON에서 빠지고, `null`이 될 수 있는 필드는 `null`로 나옵니다.
- 모든 타입은 `Debug`, `Clone`을 받고, 가능한 경우 `PartialEq`, `serde::Serialize`, `Copy`, `Eq`, `Hash`를 받습니다.
- 타입은 프로그램에 나온 순서로 선언하되, 필드가 아직 선언하지 않은 타입을 가리키면 그 타입을 먼저 선언합니다. 그래서 타입마다 뒤에 나오는 타입을 가리키는 사슬은 끝에서부터 출력됩니다. 이 순서는 호출 스택이 아니라 작업 목록으로 따라갑니다(issue #91, `src/skeleton/types.rs`의 `Pass::run`). 선언만이 아니라 타입 안에 든 타입도 목록의 한 칸입니다. 교차 타입이나 유니언에 든 interface는 따로 선언하지 않고 그 필드를 이름 없는 `struct`나 `enum`으로 풀어 쓰는데, 그 필드가 다음 interface를 같은 식으로 담으면 풀어 쓰는 깊이가 interface 수만큼 되기 때문입니다. 전에는 타입마다 규칙이 자기를 다시 불러서, 뒤의 클래스를 차례로 가리키는 클래스 1000개에서 `suggest`와 `convert --skeleton-only`가 스택 넘침으로 abort했습니다(Python과 TypeScript 모두). 시간이 타입 수에 비례하는지는 같은 수의 타입을 한 프로그램으로 줄 때와 작은 프로그램 여럿으로 나눠 줄 때를 견주어 고정했습니다(`chains_cycles_and_fans_of_thousands_of_types_are_declared_in_time`). 서로 가리키지 않는 타입, 타입마다 그것을 교차 타입으로 풀어 쓰는 별칭이 붙은 모양(`type M<i> = E<i> & { x: number }`), 사슬, 순환은 32000개 한 프로그램이 1000개짜리 32개의 4.5배보다 오래 걸리면 실패합니다. 잰 값은 지금 규칙이 1~1.5배이고, issue 전의 규칙이 서로 가리키지 않는 타입과 교차 타입 모양에서 18~24배입니다(이름으로 항목을 찾을 때마다 모듈을 처음부터 읽었습니다. 사슬과 순환은 그 규칙으로는 스택이 넘칩니다). 한 타입이 n개를 가리키는 모양은 필드 이름을 앞의 이름들과 견주는 일이 issue 전부터 있어서, 8000개 하나가 1000개짜리 8개의 2~4.4배 걸리고 16배를 넘으면 실패하게만 두었습니다(크기의 세제곱이면 64배). 이 시험은 시험 스레드의 2 MiB 스택에서 돌고, 실행 파일로는 `chains_and_cycles_of_thousands_of_types_do_not_run_out_of_stack`가 1000개 순환과 2000개 사슬을 돌립니다. 풀어 쓰는 사슬과 깊은 타입은 512 KiB 스택에서 돌립니다(`types_written_out_inside_each_other_stay_off_the_stack`).
  - 타입을 값으로 담는 순환(`A`의 필드가 `B`, `B`의 필드가 `A`)은 크기가 없어 Rust 타입이 아닙니다(E0072). 그래서 모든 타입을 선언한 뒤, 값으로 담은 것을 따라가 같은 순환의 타입에 닿는 필드에 `Box`를 넣습니다(issue #154, `src/skeleton/types/circles.rs`). `interface Tree { left: Tree | null }`는 `pub left: Option<Box<Tree>>`이고, 전에는 이런 타입이 하나라도 있으면 변환 전체가 종료 코드 1로 끝났습니다.
    - `null`, 선택 필드, 튜플, 이름 없는 타입, 유니언, 별칭, 다른 struct, 값으로 담기는 타입 인자(`One<T> { it: T }`의 `One<Node>`), 오류 클래스를 담는 `Exception`을 거친 순환도 봅니다. 배열, 맵, 집합, 함수는 담은 것을 힙에 두므로 그것을 거친 순환은 그대로 둡니다. `Box`는 `Option` 안에 넣어서 JSON 모양과 기본값이 달라지지 않습니다.
    - 순환에 든 필드에는 모두 넣습니다. `Step { body: Block | null }`과 `Block { first: Step }`이면 하나로도 크기는 정해지지만 둘 다 `Box`입니다. 하나만 고르면 어느 것인지가 선언 순서에 달려서, 상관없는 타입을 하나 더하면 `Box`가 다른 필드로 옮겨 갈 수 있기 때문입니다. 순환 밖에서 그 타입을 담는 필드(`LinkedList`의 `head: ListNode | null`)는 `Option<ListNode>` 그대로입니다.
    - 순환에 든 타입의 `derive`는 순환 전체를 보고 정합니다. `Job`이 함수 필드를 가지면 `Job`을 담는 `Queue`도 `Clone`만 받습니다.
    - `Box`는 담은 값을 소유합니다. 원본에서는 두 곳이 한 노드를 함께 담을 수 있지만 Rust에서는 저마다의 사본이 되고, 한쪽을 바꿔도 다른 쪽에는 보이지 않습니다. 이중 연결 리스트(`prev`와 `next`)와 부모를 가리키는 필드가 있는 트리는 이 모양 그대로 옮길 수 없습니다. 뼈대는 `Box`를 넣은 필드를 보고서의 `notes`와 화면의 `참고`에 순환마다 한 줄씩 알리고, 이 차이를 한 줄로 덧붙입니다. 필드는 원본의 이름으로 적습니다(`interface Path`의 struct가 `Path2`여도 `Path.rest`). 이름 없는 타입만 뼈대가 지은 struct 이름으로 적습니다.
    - 노드를 바꾸고 돌려주는 함수(`function insert(tree: Tree | null, value: number): Tree`)의 시그니처는 전과 같이 `fn insert(tree: Option<&mut Tree>, value: f64) -> Tree`입니다. 빌린 노드를 돌려주려면 본문이 사본을 만들어야 해서, 큰 트리에서는 원본보다 느립니다.
    - `Box`로 이은 긴 리스트를 버리거나 복사하는 일은 노드마다 스택을 한 단씩 씁니다. 스택이 모자라면 프로그램이 abort하고, 이 종료는 잡을 수 없습니다. 아래는 스택 8 MiB에서 끝난 가장 긴 리스트의 노드 수입니다. `clone`은 노드의 필드가 많을수록 더 짧은 리스트에서 멈추고, 같은 노드라도 프로그램에 따라 다릅니다(리뷰에서 다른 프로그램으로 잰 `String` 1개는 디버그 26,000개, 릴리스 87,000개). `{:?}`로 출력하거나 JSON으로 쓰는 일도 노드마다 스택을 씁니다. 규칙은 이것을 다루지 않고, 순환의 타입마다 이어지는 필드가 하나뿐이면(리스트처럼 이어지면) 그 순환의 `참고`에 "1만 개 넘게 이으면 버리거나 복사할 때 스택이 모자라 프로그램이 멈출 수 있습니다"를 덧붙입니다.

      | 하는 일 | 디버그, `String` 1개 | 디버그, `String` 9개 | 릴리스, `String` 1개 | 릴리스, `String` 9개 |
      |---|---|---|---|---|
      | 버리기 | 65,000 | 65,000 | 261,000 | 261,000 |
      | `clone` | 37,000 | 12,000 | 74,000 | 15,000 |

    - rustc는 서로 담는 타입을 128단까지만 따라갑니다. struct와 enum이 한 단이고 `Option`도 한 단이라, 필드가 `Next | null`인 타입이 65개 이상 돌면 크레이트가 E0320으로 거절됩니다(rustc 1.100.0에서 64개까지 통과). 값으로 이어진 사슬도 같은 한계에 걸립니다. 릴리스 빌드는 표준 라이브러리와 `IndexMap`의 타입까지 따라가므로 더 일찍 멈춥니다. 필드가 `Map<string, Next>`인 타입이 18개(센 단수로 36단) 돌면 `cargo check`는 통과하고 `cargo build --release`가 E0275로 거절됩니다(issue #200, 17개까지 통과). 그래서 규칙이 가장 깊은 곳의 단수를 세고, 16단을 넘는 프로그램에서만 크레이트의 `src/main.rs`(부분 변환은 core의 `src/lib.rs`)에 `#![recursion_limit = "..."]`을 넣습니다. 값은 128에 센 단수의 네 배를 더한 것입니다. 샘플과 작은 프로그램은 깊어도 8단이라 이 속성이 없습니다. 순환은 든 타입을 모두 더해 세므로 실제보다 깊게 셀 수 있습니다. 이 속성을 넣으면 rustc가 `| null` 순환 1000개도 빌드합니다. 필드가 다음 타입을 받는 함수(`Rc<dyn Fn(&B) -> R>`)인 순환과 사슬은 이 깊이에 들지 않고 8000개에서도 통과합니다.
  - 자기 자신을 가리키는 별칭은 Rust 별칭이 될 수 없습니다(E0391). 별칭의 타입이 struct나 enum을 거치지 않고 그 별칭을 다시 가리키면(`type Nest = Nest[]`, `type Folder = Map<string, Entries>`와 `type Entries = Folder[]`) 그 타입을 감싼 struct로 선언합니다. 값은 `Nest(vec![])`로 만들고, `Deref`와 `DerefMut`가 있어 감싼 타입의 메서드를 그대로 부르며(`nest.len()`, `folder.get("a")`), `.0`이 감싼 값입니다. JSON은 감싼 값의 것과 같습니다. 이 struct는 같은 이름의 함수이기도 해서, 옆에 있는 상수가 그 이름이 되면(`type N = N[]`와 `const n = 5`) 상수가 `N2`를 받습니다. 순환에 들지 않은 별칭과, 순환에 든 타입의 다른 이름일 뿐인 별칭(`type Again = Nest`)은 `pub type`입니다. 감싼 타입을 규칙이 옮기지 못하면(`type Json = string | number | Json[]`) 전과 같이 그 이유로 거절합니다.
  - 지금도 스택을 단마다 쓰는 것은 읽은 타입 하나를 따라 내려가는 일뿐입니다(이름 없는 타입을 구성으로 가려내려고 출력하는 것이 그 하나입니다). 그 깊이는 중간 표현을 읽는 serde_json이 JSON 128단에서 멈추므로 정해져 있습니다. Python의 `list[list[...]]`는 118단까지 읽고, 119단부터는 "중간 표현 JSON을 읽지 못했습니다"와 종료 코드 1로 끝납니다. TypeScript 프런트엔드는 checker가 준 타입을 24단에서 자릅니다(`MAX_TYPE_DEPTH`). 읽히는 가장 깊은 타입(배열, 맵 값, 함수 반환 119단, 튜플 59단, 이름 없는 객체 39단, 판별 유니언 23단)은 규칙에서 192 KiB 스택이면 끝납니다. issue 전에는 1 MiB, 이 issue의 첫 수정(05212af)에서는 2 MiB가 있어야 했습니다. 단계가 기다리는 타입은 복사하지 않고 빌려 읽습니다. 작업 목록으로 옮긴 수정(a0b9c47)은 단마다 그 아래 타입을 통째로 복사해 쥐고 있어서, `int` 120000개짜리 튜플을 `list` 100겹에 넣은 dataclass 필드 하나에 `suggest`가 987 MiB를 썼습니다(issue 전 214 MiB, 지금 212 MiB). 규칙이 쥐는 바이트를 100겹과 1겹에서 세어 견주는 시험이 있습니다(`tests/skeleton_memory.rs`의 `a_type_inside_a_type_is_read_where_it_is`: `int` 4000개에서 지금 1.02배, 복사하던 때 28.6배이고 2배부터 실패).
  - 풀어 쓰는 양에는 프로그램마다 상한이 있습니다(issue #137, #170). 이름 없는 타입 하나를 헤더에 쓰는 코드의 바이트로 세어 합이 768 KiB(`UNNAMED_BYTES`)를 넘게 되면, 그 타입과 뒤에 나오는 이름 없는 타입은 선언하지 않고 "이름 없는 타입이 너무 많습니다"라고 알립니다. 타입에 이름을 지으면 한 번만 쓰므로 세지 않습니다. 상한에 닿은 뒤의 객체 타입은 필드를 펼치기 전에 거절합니다(`a_place_past_the_limit_is_refused_before_its_fields_are_read`).
    - 768 KiB는 `cargo check`가 감당하는 양입니다. rustc 1.100.0은 필드 이름이 짧은 struct의 코드 1 KB에 2 MiB 가까이 쓰고, 빌드는 2 GiB까지만 쓸 수 있습니다(`docs/sandbox.md`). 전에는 8 MiB라서, 상한 안에 드는 뼈대가 메모리 오류로 멈출 수 있었습니다. rustc의 메모리는 바이트보다 타입과 필드의 수를 따르므로 멈추는 자리는 모양마다 다릅니다. 필드 이름이 한 글자이면 헤더 1 MB쯤부터이고, 이름이 보통 길이인 필드 8개짜리 객체는 1.68 MB도 통과했습니다. 그래서 그런 프로그램은 전에 통과하던 것도 이제 768 KiB를 넘는 타입이 거절됩니다.
    - 상한 안이어도 `cargo check`를 통과하지 못하는 모양이 남아 있습니다. `JSON.parse(..) as T`가 있으면 struct가 `serde::Deserialize`도 받아 메모리를 훨씬 더 씁니다. 한 글자 필드 26개짜리 객체는 헤더 213 KB까지 통과하고 249 KB에서 멈췄고, 보통 이름의 필드 8개짜리는 297 KB가 통과하고 572 KB에서 멈췄습니다. JSON이 없어도 제네릭 interface 안의 `a: T` 필드로 상한을 채우면 멈춥니다. `f64`인 필드로 채운 것은 통과합니다(1,879 MiB). 이름 있는 타입은 세지 않으므로, 소스에 직접 적은 타입이 그만큼 많은 프로그램은 지금도 거기서 멈춥니다(필드 10개인 interface 4,000개).
    - 부분 변환의 `suggest`는 8 MiB(`SURVEY_UNNAMED_BYTES`)까지 씁니다. 프로젝트 전체의 타입을 읽기만 하고 빌드하지 않기 때문입니다. 고른 함수로 만드는 core는 768 KiB입니다.
    - 규칙이 이름 없는 타입을 구별하려고 드는 글, 곧 구성과 자리 이름에도 상한이 있습니다. 메모리로 64 MiB(`UNNAMED_TEXT`)이고 `suggest`도 같습니다. 문자열 리터럴 2,000개의 유니언은 코드로는 `String` 한 줄이지만 구성은 80 KB라, 코드만 세면 그것을 사슬 240단에 섞은 27 KB 소스가 2 GB를 썼습니다. 필드를 읽기 전에 세므로 자리 이름이 길어지는 사슬도 도중에 멈춥니다. 아는 공개 프로그램의 구성 가운데 가장 큰 것은 13 MB쯤입니다(`what_unnamed_types_are_told_apart_by_has_a_limit`, `what_unnamed_types_are_made_of_is_held_up_to_a_limit`).
    - 오류 클래스가 물려받은 필드의 이름 없는 타입은 클래스마다 다시 쓰므로 768 KiB에 듭니다. 넘으면 클래스는 남고 그 필드만 빠집니다. 물려받은 필드의 4 MiB와는 세는 글이 다릅니다. 4 MiB는 struct와 생성자에 적는 그 필드의 줄이고, 768 KiB는 그 타입의 코드입니다. 선언을 처음부터 다시 하면 둘 다 0부터 다시 셉니다(`the_limits_start_again_with_the_declarations`).
    - 전에는 쓰는 코드가 아니라 타입의 구성을 세었습니다. 객체는 안에 든 것을 모두 적은 구성이라 겹칠수록 부풀었고(코드로 상한의 26%인 공개 프로그램이 154%), interface의 유니언은 이름만 적은 구성이라 필드를 값마다 쓰면서도 거의 세지 않았습니다(1,917바이트 소스가 메모리를 다 씀).
    - 사슬: `interface E<i> { f: E<i+1> & { x: number } }` n개는 이름 없는 struct n(n-1)/2개가 되고 이름이 단마다 한 글자씩 길어집니다. 95개까지 다 쓰고, `suggest`는 248개까지 다 씁니다. 전에는 규칙만으로 n=800이 23~27초와 0.9 GB였고 n=1000은 힙 1.5 GB로도 끝나지 않았습니다.
    - 두 갈래: 다음 interface를 두 필드에 풀어 쓰면 단마다 두 배입니다. 전에는 interface 18개가 메모리 2 GB를 넘겼습니다. 지금은 10단까지 다 쓰고(518,697바이트), `suggest`는 13단까지 다 씁니다(4,356,306바이트).
    - 고리: `interface E<i> { a: { y: number }; f: E<i+1> & { x: number } }`에서 마지막 타입이 첫 타입을 담으면, 선언마다 고리를 한 바퀴 풀어 쓴 끝에서 자기를 다시 만나 아래 항목의 이유로 거절됩니다. 고리가 길어 그 전에 상한에 닿으면 상한의 이유로 거절됩니다.
    - 디버그 빌드의 `suggest`로 사슬(100~1000), 고리(100~400), 두 갈래(10~24단)가 모두 6.0초와 511 MiB 안에서 끝났습니다. 이 셋의 뼈대는 상한에 닿은 것(사슬 100~250, 두 갈래 11~14단)도 `cargo check`를 통과합니다.
    - 교차 타입 하나의 필드를 모으면서 읽는 타입은 4,096개(`INTERSECTION_PARTS`)까지입니다. 넘으면 "교차 타입 하나가 읽는 타입이 너무 많습니다"라고 알립니다. 같은 이름의 타입은 마지막에 나온 자리에서 한 번만 읽습니다. 필드의 타입과 순서는 마지막 것이 정하기 때문입니다(`a_part_of_an_intersection_is_read_once`). 그래서 `type A = B & C`의 `B`와 `C`가 같은 다음 별칭을 담아도 단마다 두 배가 되지 않고, 필드가 많은 interface를 여러 번 적어도 한 번 적은 것과 같습니다.
    - 상한은 프로그램에 나온 순서로 채웁니다. 양쪽 끝을 시험이 고정합니다(`the_unnamed_types_of_a_program_have_a_limit`, `a_union_counts_as_the_code_it_writes`, `an_intersection_reads_a_limited_number_of_parts`, `unnamed_types_that_double_stop_at_the_limit`).
  - 자기 자신을 담는 이름 없는 타입은 풀어 쓰기가 끝나지 않습니다. `children: (TreeNode & { index: number })[]`의 원소는 `TreeNode`의 필드와 `index`를 가진 이름 없는 struct인데, 그 필드 `children`의 원소가 다시 같은 struct입니다. `next: { kind: "end" } | Step`도 같습니다. 지금은 그 타입을 선언하지 않고 "자기 자신을 담는 이름 없는 객체 타입 TreeNodeChildrenItem"(유니언이면 "이름 없는 유니언 StepNext")이라고 알립니다(`an_unnamed_type_that_holds_itself_stops_with_the_reason`. 실행 파일로는 `types_that_hold_themselves_end_with_the_reason_not_a_signal`). 거절은 규칙이 못 옮기는 타입의 필드를 만났을 때와 같습니다: 이름도 struct도 남지 않습니다(아래 "거절된 선언"). 기준은 같은 구성의 이름 없는 타입을, 그것을 풀어 쓰는 도중에, 사이에 다른 선언을 시작하지 않고 다시 만나는 것입니다. 사이에 선언이 있으면 그 선언의 이름으로 닫혀서 끝나므로 전과 똑같이 씁니다(`interface X { f: { a: X } }`를 다른 `{ a: X }` 안에서 만나는 경우. `unnamed_types_that_come_back_to_a_declared_type_are_written_once`). 타입에 이름을 지으면 선언됩니다: `type Child = TreeNode & { index: number }`와 `children: Child[]`는 `struct Child { name, children: Vec<Child>, index }`입니다.
    - 되돌아가는 길을 끊은 프로그램과 결과가 같습니다. 교차 타입이나 유니언에 든 자기 interface를 그 필드들로 풀어 적고, 그 필드에서 자기를 다시 만나는 자리의 타입을 규칙이 못 옮기는 `bigint`로 바꾸면, 그 선언의 이유 문구만 다릅니다(`the_way_back_is_cut_where_a_type_meets_itself_again`). 뒤에 오는 다른 선언의 결과는 그 선언이 프로그램에 있든 없든 같습니다(`a_type_that_holds_itself_changes_no_other_declaration`).
  - 제네릭 선언 안의 이름 없는 타입은 자기 필드가 쓰는 타입 매개변수만 받습니다(issue #220). `interface Trio<K, V, W> { v: V; pair: { w: W; k: K } }`의 `pair`는 `struct TrioPair<W, K>`이고, 순서는 필드에 나온 순서입니다. 그 타입을 쓰는 자리는 모두 같은 인자를 적습니다: 필드, 유니언의 변형, 함수 타입의 매개변수와 반환 타입, 사전의 값, 다른 이름 없는 타입 안, 별칭(`type ParseResult<T> = { value: T; rest: string } | null`은 `Option<ParseResult2<T>>`). 매개변수를 쓰지 않으면 전과 같이 `struct PlainAt`이고, `this` 타입과 문자열 리터럴 유니언의 enum에 넘긴 인자(`type Mode<T> = "on" | "off"`의 `Mode<T>`는 `Mode`)는 매개변수를 쓴 것으로 세지 않습니다(`an_unnamed_type_declares_the_type_parameters_it_uses`).
    - 공통 판별 필드를 가진 유니언에서 모든 변형에 있는 필드의 접근 메서드는, 그 필드의 타입이 매개변수를 쓰면 `where T: Clone`을 받습니다. 값을 복제해 돌려주기 때문입니다.
  - 필드가 쓰지 않는 타입 매개변수가 있으면 Rust는 그 struct와 enum(E0392), 별칭(E0091)을 거절합니다. 메서드에서만 쓰는 매개변수(`class Parser<T> { source: string; parse(): T }`)와 Python의 `class Event(Generic[T])`가 흔한 경우입니다.
    - struct에는 그 매개변수들을 담은 `unused_params: std::marker::PhantomData<T>`를 마지막 필드로 둡니다(둘 이상이면 `PhantomData<(K, T)>`, 같은 이름의 필드가 있으면 `unused_params2`). 크기가 없고 `#[serde(skip)]`이라 JSON에 나오지 않으며, 규칙이 쓰는 생성자가 함께 채웁니다. 매개변수를 지우지 않는 이유는 메서드의 `impl<T>`가 E0207로 막히기 때문입니다.
    - enum(공통 판별 필드를 가진 유니언)과 별칭에는 필드를 둘 자리가 없어서 "쓰지 않는 타입 매개변수 E"라는 이유로 거절하고, 그 이름을 담은 선언도 함께 거절합니다. 매개변수가 넷 이상이면 이유에는 앞의 셋과 남은 수만 적습니다(`P0, P1, P2 외 3997개`). struct에 넘긴 매개변수는 쓴 것으로 봅니다. struct는 위의 필드로 자기 매개변수를 모두 쓰기 때문입니다(`type Again<T> = Event<T>`는 그대로 별칭).
    - 쓰는지는 rustc처럼 봅니다. 다른 타입의 인자로 넘긴 매개변수는 그 타입이 자기 매개변수를 쓸 때만 쓴 것이라, `interface Chain<T> { next: Chain<T> | null }`의 `T`는 쓰지 않은 것입니다(`a_type_parameter_no_field_uses_gets_a_field_or_the_reason`).
  - 거절된 선언은 아무것도 남기지 않습니다(issue #150). 필드를 앞에서부터 읽다가 못 옮기는 필드를 만나면 선언을 거절하는데, 그때까지 쓴 것이 둘 있습니다. 하나는 앞 필드의 이름 없는 타입이 쓴 struct와 그 이름이고(`interface Bad { q: { k: number }; b: bigint }`의 `BadQ`), 다른 하나는 읽는 도중에 그 선언의 이름을 필드로 받은 다른 선언입니다(`interface Team { players: Player[]; budget: bigint }`를 읽다가 쓴 `struct Player { team: Option<Team> }`). 전에는 둘 다 헤더에 남아서, 쓰는 곳 없는 struct가 생기고, 뒤에 오는 선언의 판정이 이름에 따라 갈리고, 없는 `Team`을 가리키는 `Player` 때문에 `cargo check`가 E0425로 멈췄습니다.
    - 지금은 남은 것이 있으면 선언을 처음부터 다시 합니다. 거절된 선언과, Rust 코드가 그 이름을 직접 또는 다른 타입을 거쳐 담는 선언은 이번에는 처음부터 거절된 것으로 두므로 아무것도 쓰지 않습니다. 담는 쪽의 이유는 원인까지 가는 길입니다: "main.ts: Player: 필드 team: 필드 budget: bigint". 함수 타입의 매개변수와 반환 타입에 나온 이름도 담은 것으로 봅니다. 물려받은 필드의 타입이 거절된 오류 클래스는 거절하지 않고 그 필드만 뺍니다(`a_refused_declaration_takes_back_what_it_wrote`, `what_names_a_refused_declaration_is_refused_with_the_way_to_it`).
    - 거절된 선언이 남긴 것이 없으면 다시 하지 않으므로 헤더의 순서까지 전과 같습니다.
    - 다시 하는 것은 프로그램마다 8번(`ROUNDS`)까지입니다(issue #227). 거절된 것을 이름으로 가리키는 선언은 한 번에 모두 찾습니다. 객체가 interface로 쓰이는 class도 여기에 듭니다. class가 거절되면 그 interface가, 그 interface를 담는 다른 class와 메서드나 속성에서 그 interface를 주고받는 다른 interface가 같은 번에 거절됩니다(`classes_behind_a_refused_one_are_refused_in_one_round`, `interfaces_behind_a_refused_one_in_a_method_leave_the_rest`). 전에는 이런 사슬이 한 번에 하나씩만 거절되어 시간이 크기의 제곱이었습니다. class, interface, 제네릭, 별칭을 무작위로 섞은 프로그램 6,000개와 거기에 오류 클래스의 상속을 넣은 6,000개가 모두 한 번에 끝났고, 두 번이 필요한 모양은 찾지 못했습니다. 없다고 증명한 것은 아니어서 상한을 둡니다. 8번을 넘으면 남은 선언을 모두 "거절한 타입을 빼고 다시 선언한 횟수가 너무 많습니다"라는 이유로 거절합니다(`declarations_are_made_again_a_limited_number_of_times`).
    - 함수 시그니처는 선언이 아니라서 이 규칙에 들지 않습니다. 매개변수나 반환 타입 가운데 하나를 못 옮겨서 시그니처를 모델에 맡길 때, 앞의 이름 없는 타입이 쓴 struct는 헤더에 남고 모델이 쓸 수 있습니다.
  - 가리키는 타입이 끝내 없는 별칭(Python의 `A: TypeAlias = "A"`, `A = "B"`와 `B = "A"`)은 선언하지 않고 "자기 자신을 가리키는 별칭 A"라고 알립니다(`an_alias_that_names_itself_stops_with_the_reason`). 전에는 스택이 넘칠 때까지 따라갔습니다. 별칭의 사슬(`A0 = "A1"`, `A1 = "A2"`, ...)은 끝까지 한 번만 따라갑니다(`a_long_chain_of_aliases_is_followed_once`: 2000개 사슬이 125개 사슬 16개의 5배보다 오래 걸리면 실패하고, 32000개를 시험 스레드의 2 MiB 스택에서 따라갑니다. 잰 값은 1.3배이고 첫 수정의 규칙은 17~20배입니다). 첫 수정에서는 별칭마다 남은 사슬을 다시 따라가서 `suggest`가 2000, 4000, 8000개에 1.1초, 4.1초, 17초가 걸리고 16000개에서 스택이 넘쳤습니다(issue 전에는 1000개에서 넘쳤습니다). 지금은 8000, 16000, 32000개가 0.9초, 2.2~2.5초, 6.7~7.6초입니다. 개수보다 빨리 느는 나머지는 규칙이 아니라 중간 표현을 읽은 뒤의 확인에서 옵니다: 이름으로 가리킨 타입마다 그 선언이 있는지 모듈의 항목을 처음부터 찾습니다(`src/ir.rs`의 `Program::validate`). 단위 시험 빌드로 따로 재면 32000개에서 그 확인이 4.3초, 규칙이 0.7초입니다.
  - 선언하지 못한 타입의 이유는 거쳐 온 단계를 앞에 붙여 적습니다: "필드 f: 필드 v: bigint", 별칭을 거치면 "타입 A0: 타입 A1: bigint". 단계 이름과 그 뒤의 이유가 합쳐 2,000바이트를 넘으면 가운데를 빼고 단계 이름(100자까지), `...`, 이유의 마지막 500바이트만 적어서, 못 옮긴 타입이 끝에 남습니다(`the_reason_of_a_short_way_names_every_step`, `the_reason_of_a_long_way_leaves_out_its_middle`). 남긴 500바이트는 단계의 가운데에서 시작할 수 있습니다("필드 f: ...  f: 필드 f: 필드 v: bigint"). 이유의 끝이 되는 원인은 500바이트 안에 들어가게 씁니다: 못 옮긴 유니언의 멤버는 300바이트까지 앞에서부터 적고 나머지는 "외 226개"처럼 개수로 적으며, 모르는 타입의 원문도 300바이트까지만 적습니다(issue #151, `a_long_reason_keeps_its_cause`. 전에는 멤버가 많은 유니언의 이유에서 "유니언 타입"이 잘려 나갔습니다). 전에는 이유가 사슬 길이만큼 길어지고 선언마다 자기 이유를 가져서 합이 길이의 제곱이었습니다: 끝이 `bigint`인 `interface E<i> { f: E<i+1>[] }` 8000개에 `suggest`가 637 MiB를 썼고(지금 217 MiB, 16000개는 252 MiB), `convert --skeleton-only`는 2000개에서 알림을 20 MB 출력했습니다(지금 2.5 MB, 4000개는 5.0 MB).
- 매개변수는 `Copy`가 아닌 값을 빌립니다(`&str`, `&[T]`, `&T`). 함수 안에서 바꾸는 매개변수는 `&mut`입니다. 선택 매개변수와 기본값이 있는 매개변수는 `Option`입니다.
- 던질 수 있는 함수(본문에 `throw`가 있거나, 던질 수 있는 함수를 부르는 함수)는 `Result<T, Exception>`을 돌려줍니다.
- 함수를 값으로 쓰는 곳(issue #158). TypeScript와 Python이 같습니다.
  - 함수 타입의 매개변수는 부르기만 하면 `&dyn Fn(..)`이고, 호출이 끝난 뒤에도 남을 수 있으면 `Rc<dyn Fn(..)>`입니다. 필드, 모듈 상태, 배열이나 맵에 넣거나, 돌려주거나, 남는 다른 함수 안에서 쓰거나, 남기는 매개변수에 넘기는 것이 그런 경우입니다(중간 표현의 `kept`). 지역 변수와 안쪽 함수는 따라갑니다. 받은 함수를 부르기만 한다고 아는 표준 함수(`map`, `filter`, `sort`, `sorted`의 `key`, `itertools.groupby`, `heapq.nlargest`, 컴파일한 정규식의 `sub` 등. TypeScript에서 받는 값이 `any`이면 메서드 이름으로 봅니다)에 넘기는 것과 있는지 확인하는 것은 남기는 것이 아니고, 그 밖의 표준 함수에 넘기면 남기는 것으로 봅니다. 전에는 모두 `&dyn Fn(..)`이어서 콜백을 필드에 담는 생성자나 등록 함수를 채울 수 없었습니다. 함수 타입의 별칭(`run: Command`)으로 적은 매개변수는 `&Rc<dyn Fn(..)>`이라 그대로 복제해 담습니다. trait이 된 interface(아래, issue #157)의 메서드와 그 클래스들의 메서드는 함수를 같은 형태로 받습니다. 한 클래스라도 남기면 모두 `Rc`입니다.
  - 함수 타입은 그 타입의 함수들이 하는 일을 적습니다. 하나라도 매개변수를 바꾸면 그 자리가 `&mut`이고, 하나라도 던지면 `Result<R, Exception>`을 돌려줍니다. 그 타입의 값을 부르는 함수는 바꾸고 던지는 함수를 부른 것과 같습니다(`COMMANDS[name].run(store, args)`를 부르는 `dispatch`의 `store`는 `&mut Store`). 어떤 함수가 그 타입인지는 매개변수와 반환의 타입으로 정합니다. TypeScript는 checker가 그 자리에 기대하는 타입을 쓰고, Python은 힌트의 개수와 타입이 맞는 함수를 모두 그 타입의 값으로 봅니다. 그래서 타입이 같은 함수끼리는 한 함수가 던지면 모두 `Result`입니다.
  - 남는 함수는 그 안에서 쓰는 매개변수와 `this`의 사본을 담습니다. 사본이 원본과 달라지는 경우에는 모델을 부르지 않고 멈춥니다(아래 "규칙이 옮기지 못하는 것"). trait이 된 interface의 객체(`sink`, `this.sink`)는 사본이 아니라 같은 객체라서, 그 객체가 바뀌어도 멈추지 않습니다.
- 메서드는 `this`를 바꾸면 `&mut self`, 아니면 `&self`, `static`이면 받는 값이 없습니다. `this`를 바꾸는 메서드가 클래스 인스턴스를 돌려주면 `&mut T`를 돌려줍니다(JavaScript에서는 저장된 객체 자체가 나가므로). TypeScript에서 `this`를 돌려주는 메서드는 이어 부를 수 있도록 언제나 `&mut self`를 받고 `&mut T`를 돌려줍니다(`add(n: number): this`는 `pub fn add(&mut self, n: f64) -> &mut Acc`, 던질 수 있으면 `Result<&mut Acc, Exception>`). `return` 문을 보고 정하므로, 반환 타입이 `this`여도 새 객체를 돌려주면(`return new Money(..) as this`) 값을 돌려줍니다. `return this.add(x)`처럼 `this`를 돌려주는 메서드에 넘기는 것은 `this`와 같습니다. 반환 타입이 다른 이름이거나(`move(n): Point { ..; return this; }`), `this`가 아닌 객체도 돌려줄 수 있거나(`return ok ? this : other`), 이름에 담아 돌려주면(`const self = this; return self`) 값을 돌려줍니다.
- Rust에서 함수, 메서드, getter가 돌려준 값은 사본입니다. 원본에서 그 값이 최상위 값이나 정적 필드, 자기 객체의 일부이고 받은 쪽이 바꾸면(`Config.getInstance().set(..)`, `getStore().open = true`, `box.items.push(1)`, `const r = find(id); r.booked = true`) 바꾼 것이 사라집니다. 이런 함수는 옮기되 "지원하지 않는 구문"에 `returned top-level value or field that the caller changes`로 알립니다(issue #156). 읽기만 하면 알리지 않습니다. `&mut T`를 돌려주는 메서드(위의 두 경우)와, 새로 만든 값이나 꺼낸 값(`rooms.map((r) => ({ .. }))`, `queue.shift()`)을 돌려주는 함수도 알리지 않습니다. 원소를 나눠 갖는 새 배열(`rooms.filter(..)`)은 원소를 바꿀 때만 알립니다.
  - 바꾸는 코드가 있는 함수(또는 상수, 최상위 문장)의 프롬프트에는 "돌려받은 값은 사본이니 원래 자리에서 바꾸라"는 문장을 덧붙입니다. 최상위 값과 정적 필드는 그 값을 담은 `crate::<모듈>::<이름>_STATE`를, 객체의 일부는 그 객체의 필드를 가리킵니다. 이런 코드가 없는 프로그램의 프롬프트는 그대로입니다.
  - trait이 된 interface의 객체(아래, issue #157)는 사본이 아니라 같은 객체라서, 돌려받은 쪽이 바꿔도 알리지 않습니다(`getSink().write(..)`, `getSink().lines.push(1)`). 그 객체의 메서드가 돌려준 객체의 일부(`getSink().rows().push(1)`)와, 그런 객체를 담은 배열 자체(`hub.all().push(..)`)는 사본이라 알립니다. 다른 타입과의 union(`Sink | Row`)을 돌려주는 함수도 알립니다. trait에는 필드가 보이지 않으므로, interface로 부른 메서드가 준 값이면 프롬프트에 바뀐 값을 받는 trait 메서드로 바꾸라고 적습니다. 클래스 가운데 일부만 자기 객체의 일부를 돌려주면 목록에만 적고 프롬프트에는 적지 않습니다.
  - 돌려받은 값이 원본에서 정말 같은 객체인지 프런트엔드가 알 때만 덧붙입니다. 타입만 있는 메서드(`this.driver.open()`)가 준 값과, 새 배열을 통째로 받아 바꾸는 함수(`drain(open())`)는 알리기만 합니다.
  - 매개변수의 일부를 돌려주는 함수(`function byId(rows, id) { return rows.find(..); }`)가 준 값을 바꾸면 그 함수에 넘긴 인자를 바꾼 것입니다(issue #278). `const t = byId(todos, 1); t.done = true`가 있는 함수의 매개변수 `todos`는 `&mut`가 되고, 인자가 자기 객체의 필드면 메서드가 `&mut self`를 받고, 상수면 바뀌는 상수가 됩니다. 프롬프트에는 "`rows`로 넘긴 인자에서 바꾸라"는 문장을 덧붙입니다. "지원하지 않는 구문"에는 적지 않습니다. 그 자리에서 만든 인자(`first([a, b])`, `sortRows(rows.slice())`)와, 돌려받은 값이 인자의 자리를 대신하는 것(`tree = insert(tree, 1)`)에는 문장을 덧붙이지 않습니다. 새 배열이나 새 객체를 주는 함수(`return [...rows].sort(..)`, `o = { ...DEFAULTS, ...o }; return o`)가 준 값 자체를 바꾸는 것은 인자를 바꾼 것이 아니고, 그 안의 원소나 필드에 담긴 값을 바꾸는 것만 인자를 바꾼 것으로 봅니다. 함수가 준 배열에서 `map`, `flatMap`, `Array.from`이 만든 새 객체(`open(rows).map((r) => ({ ...r }))`)도 같습니다. 콜백이 원소나 그 일부를 그대로 주면(`(r) => r.tags`) 원소로 봅니다. 메서드가 인자의 일부를 주고 그 값을 바꾸면(`bump(this.rel.get(day))`) 인자와 함께 메서드를 부른 객체도 바꾼 것으로 봅니다. 인자의 일부만 주는 메서드인지는 가리지 않습니다. 메서드가 자기 것을 줄 수도 있고, 넘긴 인자에 그 객체의 일부가 담겨 있을 수도 있기 때문입니다(`e.at = this.rows[0]!; bump(this.next(e))`). 그래서 실제로는 바뀌지 않는 객체에도 `&mut`, 문장, "지원하지 않는 구문"이 붙을 수 있습니다. 인자가 지역 변수의 일부면(`const state = load(); byId(state.todos, 1).done = true`) `&mut`가 될 매개변수가 없으므로 문장만 덧붙입니다.
  - 보지 못하는 것: 나머지 매개변수(`...rows`)나 펼친 인자(`pick(...lists)`)의 일부를 바꾸는 것. 객체에 담아 돌려준 값(`return { rooms }`)을 바꾸는 것은 바로 아래의 규칙이 멈춥니다.
- 한 객체를 두 곳에 담고 한쪽에서 바꾸는 것(issue #272). Rust의 필드는 자기 값을 가지므로 두 곳이 저마다 사본을 갖습니다. 한쪽을 바꾼 뒤에 다른 쪽을 쓰면 원본과 달라지므로, TypeScript 프런트엔드가 `shared object outside the v1 range (repo is also Service.repo)`로 표시하고 `convert`는 모델을 부르지 않고 멈춥니다(보고서 `shared_outside_v1`). 진입점에서 닿지 않는 코드에만 있으면 알리기만 합니다.
  - 담는 것으로 보는 것: 최상위 값을 필드의 처음 값이나 생성자에서 담는 것(`private logger = Logger.getInstance()`, `this.store = store`), 인자로 넘긴 객체를 받은 쪽이 필드에 담는 것(`new Service(repo)`, `make(repo)`, `new Service({ repo })`), 함수가 객체나 배열에 담아 돌려주는 것(`return { store }`, `return [store]`), 필드에 담은 함수가 주는 것(`api.get()`의 `get: () => store`), 돌려주는 객체를 필드나 최상위 변수에도 남기는 것(`this.kept = lines; return { lines };`), 최상위 값을 받은 함수가 돌려준 그 값이나 일부를 담는 것(`new View(pick(rows))`, issue #278). 지역 이름, `for .. of`의 변수, 배열 메서드의 콜백이 받은 원소, 새로 만든 배열(`rows.filter(..)`, `rows.map((r) => r)`, `[...rows, ...more]`)에서 꺼낸 원소를 거친 것도 따라갑니다.
  - 멈추지 않는 것: 아무도 바꾸지 않는 객체, 바꾼 뒤에 한쪽만 쓰는 객체(`const store = new Store(); store.load(); new App(store).run();`), 담기 전에만 바꾸는 객체, 바꾸는 필드와 쓰는 필드가 다른 객체, trait이 된 interface의 객체(아래, issue #157. 사본이 아니라 같은 객체입니다), 펼침이 이미 옮긴 필드를 다시 적은 것(`const kills = game.kills` 다음의 `{ ...game, kills }`), 부를 때마다 함수가 새로 만들어 주는 객체(`const lines = []; return { lines, n: lines.length };`), 새로 만든 배열을 정렬하거나 늘리는 것(`rows.filter(..).sort(..)`), `map`이 새로 만든 객체의 필드를 바꾸는 것(`rows.map((r) => ({ ...r }))`), 문자열과 수처럼 바뀔 수 없는 값(`undefined`, `NaN`, 타입이 `any`인 식을 거친 문자열도 마찬가지입니다). 한 함수 안에서 필드끼리 옮기는 것(`at.next = prev`)은 그 함수를 옮기는 모델이 보므로 세지 않습니다.
  - 뒤인지는 적힌 자리가 아니라 실행 순서로 봅니다. `return`, `throw`, `break`, `process.exit()` 다음에 적힌 코드와 `if`의 다른 갈래, 다른 `case`는 뒤에 돌지 않습니다(반복문 안의 `if (bad) return { flags, error };` 다음에 적은 `flags[key] = value`). `finally`, `break` 없이 이어지는 `case`, 반복문의 다음 회차와 `forEach` 같은 배열 메서드의 다음 원소는 뒤에 돕니다. 파일의 최상위 코드는 한 번 돌고, 객체를 만든 파일의 것이 그 객체를 가져다 쓰는 파일의 것보다 먼저 돕니다. 그 밖의 두 파일은 앞뒤를 모르는 것으로 보고 멈춥니다.
  - 객체는 이름과 필드로 구분합니다. 같은 클래스의 객체 둘에 서로 다른 `repo`를 담아도 `Service.repo` 하나로 보고, 이름이 같은 변수에 담긴 것만 견줍니다. interface나 부모 클래스의 타입으로 부른 메서드(`command.run()`)는 그 타입일 수 있는 클래스마다 그 자리에서 부른 것으로 봅니다. 변수로 고른 메서드(`plugin[name]`)는 그 타입의 메서드 어느 것이든 될 수 있습니다. 부르는 곳을 모두 알 수 없는 함수 안의 코드는 언제든 실행될 수 있는 것으로 봅니다: 값으로 넘긴 함수, 변수로 고르거나 구조 분해로 꺼낸 메서드(`const { run } = step`), 언어가 부르는 메서드(`toString`, `toJSON`, `valueOf`, `[Symbol.iterator]`, 반복자의 `next`), 라이브러리의 타입을 구현한 메서드, 프로그램이 직접 만든 `forEach`나 `map`에 넘긴 콜백.
  - 배열의 원소에서 꺼낸 서로 다른 필드는 가리지 못합니다. `rows.map((row) => new Cell(row))`에서 `Cell`이 `row.tags`와 `row.names`를 저마다 담으면, `tags`를 바꾼 뒤에 `names`를 읽기만 해도 멈춥니다. 함수가 준 일부도 어느 부분인지 가리지 못하므로, `new View(rowsOf(store))` 다음에 `store.cols`를 바꿔도 멈춥니다. 받은 것을 그대로 돌려주는 함수(`same(row)`)는 받은 값으로 봅니다.
  - 한 객체를 가리키는 이름은 가까운 것부터 32개까지 구별하고, 그보다 먼 것은 처음 객체만 기억합니다. 변경 하나를 그 객체의 이름마다 적어 두므로, `const b = a.next; const c = b.next; ..`가 끝없이 이어지면 이름 수의 제곱으로 늘어 추출기의 메모리가 모자라기 때문입니다. 처음 객체의 어느 부분인지는 32칸까지, 가는 길이 갈라지면(`c ? a.next : a.prev`) 갈라지기 전까지만 압니다. 그 뒤는 어느 부분이든 될 수 있는 것으로 보고, 놓치는 대신 멈춥니다.
  - 변수 하나가 가질 수 있는 객체도 끝까지 따라가지 않습니다. 가까운 이름 32개에 더해 처음 객체 32개까지 보므로, 한 식에서 고르는 객체는 64개까지 읽고 65개부터 멈춥니다. 함수가 준 것을 다른 함수가 다시 주는 것은 200겹까지 따라갑니다. 넘은 변수를 거쳐 객체를 바꾸거나 필드에 담으면 무엇을 함께 갖는지 알 수 없으므로 `shared object outside the v1 range (one is one of too many objects)`로 표시하고 같은 방법으로 멈춥니다. 읽기만 하면 멈추지 않습니다. 앞뒤를 묻는 횟수도 객체 하나에 200,000번, 모두 합쳐 2,000,000번까지이고, 넘으면 뒤에 쓰는 것으로 보고 멈춥니다.
  - 멈추지 않게 고치는 방법: 객체를 필드에 담지 않고 메서드의 매개변수로 넘기거나(`service.add(repo, 1)`), 담은 쪽의 메서드로만 읽고 바꿉니다(`service.size()`).
  - 보지 못하는 것(원본과 달라져도 표시하지 않습니다):
    - 배열이나 펼침을 거치는 것: 배열이나 맵의 원소로 넣은 객체를 옛 이름으로 바꾸는 것(`this.tasks.push(task); task.done = true`), 펼쳐서 만든 객체가 원래 객체와 함께 갖는 필드(`const next = { ...state, n: 1 }` 다음의 `state.rows.push("a")`), 새로 만든 배열을 통째로 필드에 담은 뒤에 원래 배열의 원소를 바꾸는 것(`new Page(rows.slice())` 다음의 `rows[0].n = 1`).
    - 필드에 들어가는 길: 지역 변수나 `this`의 필드를 받은 함수가 돌려준 일부(`new View(pick(this.rows))`), 매개변수의 기본값(`constructor(private logger: Logger = shared)`), `Object.assign(this, { store })`, 나중에 값을 받는 지역 이름(`let s: Store; s = top; this.store = s;`, `let row = first; row = rows[1]; row.n = 1`), setter(`service.repo = repo`가 `set repo(repo)`에서 담는 것), 구조 분해 대입(`({ repo: this.repo } = deps)`), `this`를 다른 객체가 담는 것(`this.child = new Child(this)`), `process.env`, 함수 안에 적은 함수가 담아 주는 바깥 함수의 변수(`const pair = () => [lines, 1]; const [a] = pair();` 다음에 `a`를 필드에 담고 `lines`를 바꾸는 것).
    - 읽거나 부르는 길: 담은 쪽을 통째로 읽는 것(`JSON.stringify(service)`), 객체에 담아 내보낸 것(`yield { rows }`), 문자열 키나 `?.()`로 부른 메서드(`repo["add"](1)`, `repo.add?.(1)`).
- TypeScript의 접근자와 정적 필드(issue #156):
  - `get size()`는 `pub fn size(&self) -> f64`, `set size(v)`는 `pub fn set_size(&mut self, v: f64)`처럼 메서드입니다. 접근자가 `this`를 바꾸지 않으면 `&self`입니다. 읽기만 해도 값을 바꾸는 getter는 `&mut self`이고, 그 속성을 읽는 함수의 매개변수도 `&mut`가 됩니다. `setSize` 메서드가 이미 있으면 setter가 `set_size2`가 되고 `notes`에 적습니다.
  - 접근자는 struct의 필드가 아니라서 `JSON.stringify`에 나오지 않습니다(JavaScript와 같음).
  - 정적 필드는 모듈의 상수나 상태입니다: `Id.PREFIX`는 `pub const ID_PREFIX`, `Id.next`는 함수 `id_next()`와 스레드 로컬 `ID_NEXT_STATE`. 나머지는 아래의 모듈 상수와 같습니다(프로그램이 바꾸면 상태, 그 자리에서 계산할 값이면 셀). 함수를 담은 정적 필드는 함수 `id_label(..)`입니다. 클래스를 가져오는 모듈은 `private`이 아닌 정적 필드도 함께 가져옵니다.
  - 정적 필드를 바꾸는 코드는 이름으로 대입하는 것만이 아닙니다(issue #252). `Object.assign(Shop, { count: 5 })`, `Object.defineProperty(Shop, "count", ..)`, `Reflect.set(Shop, "count", 5)`, `(Shop as any).count = 5`도 `Shop.count`를 상태로 만듭니다. `Object`와 `Reflect`의 함수는 다른 이름으로 불러도(`const { assign } = Object`, `globalThis.Object.assign(..)`, `Object.assign.call(null, ..)`) 압니다. 어느 필드인지 모르면(`(Shop as any)[key] = 5`, `(Shop as any)[this.key] = 5`, `Object.assign(Shop, more)`) 키의 타입이 가리킬 수 있는 필드를 모두 상태로 둡니다. `const { items } = Shop`의 `items`는 `Shop.items`의 둘째 이름이라, 아래의 "최상위 이름 둘이 한 객체를 가리키면"의 규칙을 따릅니다. 클래스를 다른 이름으로 바꾸는 것은 찾지 못합니다: 매개변수로 받은 클래스(`function add({ items }: typeof Shop)`, 제네릭 함수 안의 `Object.assign(t, p)`), `any`인 변수에 담은 클래스(`const K: any = Shop; K.count = 5`), `(this.constructor as any).count++`. 이런 코드의 `Shop.count`는 상수로 남습니다.
  - 정적 필드를 상속한 클래스의 이름으로 대입하면(`NotFound.count = 5`, 필드는 `AppError.count`) JavaScript는 `NotFound`에 새 필드를 만들고 `AppError.count`는 그대로 둡니다. 상태는 하나뿐이므로 `class use outside the v1 range (a static field assigned through a subclass)`로 표시하고 `convert`가 모델을 부르지 않고 멈춥니다(보고서 `class_uses_outside_v1`). `this.count += 1`로 대입하는 정적 메서드와 정적 setter는 상속한 클래스로 부를 때(`NotFound.bump()`, `NotFound.total = 5`, `NotFound`의 정적 메서드 안의 `this.bump()`) 멈춥니다. 클래스를 변수나 매개변수에 담아 부르는 것(`const K = NotFound; K.bump()`)은 찾지 못합니다. `AppError.count += 1`은 표시하지 않습니다.
  - 오류 클래스의 `get name()`과 `get message()`는 메서드로 옮기지만, 잡은 오류의 `name()`과 `message()`는 필드를 읽으므로 `class use outside the v1 range (a getter for the name or message of an error)`로 표시하고 멈춥니다. 그 클래스나 상속한 클래스의 이름이 진입점에서 닿는 코드에 나올 때입니다.
  - 타입 매개변수가 있는 오류 클래스(`class Failure<T> extends Error`)는 옮기지 않습니다(issue #226). 함수가 던지는 값은 프로그램 전체에 하나인 `Exception` enum이고 오류 클래스마다 변형이 하나라, 타입 인자를 적을 자리가 없습니다. 그 클래스나 상속한 클래스의 이름이 진입점에서 닿는 코드에 나오면 `class use outside the v1 range (an error class with type parameters)`로 표시하고 멈춥니다. 뼈대의 규칙도 그 클래스와 그것을 상속한 클래스를 "타입 매개변수가 있는 오류 클래스는 지원하지 않습니다"라는 이유로 거절하므로 `--skeleton-only`의 크레이트는 컴파일됩니다. 전에는 `src/thrown.rs`가 그 클래스를 타입 인자 없이 적어 크레이트 전체가 E0107로 실패했습니다.
  - 위의 세 경우를 진입점에서 닿는 코드에서 찾지 못하면 노트만 남기고 멈추지 않습니다.
  - 클래스의 멤버가 아닌 함수가 `this`를 쓰면 `class use outside the v1 range (this in a function that is no class member)`로 표시하고 같은 방법으로 멈춥니다(issue #297). 객체 리터럴의 메서드와 접근자(`const own = { n: 0, inc() { return ++this.n; } }`), `function` 식(`own.inc = function () { .. }`), `function` 선언(`function inc(this: Counter) { .. }`)입니다. Rust에서 그 함수는 struct의 필드에 담긴 클로저라 같은 객체의 다른 필드에 닿을 수 없습니다. 클래스로 바꿔 쓰거나 화살표 함수가 바깥 변수를 쓰게 하면 옮길 수 있습니다. 화살표 함수의 `this`는 바깥의 것이고, `this`를 쓰지 않는 메서드는 전과 같습니다. 그런 함수가 진입점에서 닿지 않거나 닿지 않는 함수 안에만 있으면 노트만 남깁니다. 클래스의 메서드 안에 있으면 그 클래스의 이름이 닿는 코드에 나올 때 닿는 것으로 봅니다.
  - 정적 블록(`static { .. }`)은 옮기지 않고 "지원하지 않는 구문"으로 알립니다.
- TypeScript의 생성자 매개변수 속성(`constructor(public readonly id: number)`)은 필드입니다(issue #157). Node가 `JSON.stringify`와 `Object.keys`에서 먼저 보여 주므로 선언한 필드보다 앞에 둡니다. `private`과 `protected`도 필드이고, `note?: string`은 다른 선택 필드처럼 `Option`입니다. 필드에 넣는 코드는 생성자를 쓰는 모델이 씁니다.
- TypeScript의 interface에 클래스의 객체를 넣으면 trait입니다(issue #157). 모듈 최상위에 선언하고 메서드(`write(line: string): void`나 `flush: () => number`)가 있는 interface만 봅니다. 클래스에 `implements`가 없어도, interface를 기대하는 자리에 그 클래스의 객체를 주면 됩니다.
  - 값은 `Rc<dyn Sink>`이고, interface로 부른 메서드나 속성으로 객체가 바뀔 수 있으면 `Rc<std::cell::RefCell<dyn Sink>>`입니다. `Box`가 아니라 `Rc`인 이유는, JavaScript에서는 객체 하나를 여러 이름이 가리키고 `Rc`는 복사해도 같은 객체이기 때문입니다.
  - 클래스의 메서드는 그대로이고, `impl Sink for Memory`는 규칙이 써서 그 메서드를 부릅니다. 클래스가 덜 받는 매개변수는 버리고, 클래스에서만 생략할 수 있는 매개변수에는 `Some(..)`이나 `None`을 주고, 다른 클래스의 메서드만 던지면 `Ok(..)`로 감쌉니다. 속성 `lines`는 메서드 `lines()`이고, interface로 바꿀 수 있으면 `lines_mut()`도 있습니다.
  - 매개변수는 `&dyn Sink`나 `&mut dyn Sink`로 빌립니다. 객체를 간직하는 함수(필드에 넣기, 돌려주기, 나중에 돌 수 있는 콜백에서 쓰기 등)는 `Rc`를 받습니다. `rows.forEach((r) => sink.write(r))`처럼 배열, `Map`, `Set`의 메서드가 그 자리에서 부르는 콜백에서만 쓰면 빌립니다. 객체의 메서드 말고 프로그램의 다른 코드도 돌리는 함수도 `Rc`를 받습니다. 빌린 동안 그 코드가 같은 객체를 다른 이름으로 바꾸면 `RefCell`이 프로그램을 멈추기 때문입니다.
  - 이런 객체를 담은 상수는 최상위 문장 사이의 그 자리에서 한 번만 계산합니다. 다시 계산하면 다른 객체입니다. 배열이나 `Map`뿐 아니라 `Record<string, Sink>`나 `Readonly<..>`처럼 라이브러리가 정의한 타입에 담아도 같습니다. 한 제네릭 타입을 여러 번 겹치거나 늘어놓아 타입을 끝까지 따라가지 못하면 담은 것으로 봅니다.
  - 다음은 이유와 자리를 남기고 거절합니다. 그 interface를 쓰는 시그니처는 모델이 정합니다.
    - 넘겨준 뒤에도 클래스의 이름으로 쓰는 객체, 다른 것이 이미 담고 있는 객체(`this`, 필드, 배열의 원소). 복사하면 다른 객체가 되기 때문입니다. 빌리기만 하는 함수에는 몇 번이든 줄 수 있습니다.
    - 같은 interface를 객체 리터럴로도 만듦, `Circle[]`을 `Shape[]`로 쓰거나 다른 interface의 값으로 쓰는 것처럼 타입이 바뀌는 자리. `[...circles]`로 펼치거나 `circles.map(describe)`처럼 콜백에 주는 자리도 같습니다.
    - 속성과 메서드 호출, 대입, 비교, 전달이 아닌 쓰임: `console.log(sink)`, `sink instanceof Memory`, `{ ...sink }`, `const f = sink.write`. 객체를 담은 값을 통째로 `any`를 받는 곳에 주는 것도 같습니다(`JSON.stringify(sinks)`, `console.log({ sinks })`). JavaScript는 클래스의 `private` 필드까지 보여 주는데 trait으로는 볼 수 없기 때문입니다. `toJSON`이 있는 클래스를 `JSON.stringify`에 주거나 `Array.isArray(sinks)`로 묻는 것은 괜찮습니다.
    - 타입 매개변수가 있는 interface나 클래스, 생략할 수 있거나 제네릭이거나 시그니처가 여러 개인 메서드, 인덱스 시그니처나 호출 시그니처.
    - 클래스의 메서드가 아니라 필드에 담은 함수, 매개변수나 반환 타입이 interface와 다른 메서드, 객체 자신이나 그 일부를 돌려주는 메서드(`move(): this`), 다른 클래스를 상속한 클래스.
    - 여러 이름이 가리킬 수 있는 객체를, 다른 코드도 돌리는 함수에 빌려줄 수밖에 없는 자리(같은 함수에 다른 곳에서는 계속 쓸 클래스의 객체를 줌).
  - 남은 한계: 두 객체가 서로를 담고 메서드 안에서 상대를 거쳐 자신을 다시 부르면, 변환한 프로그램이 `RefCell`의 오류(`already borrowed`)로 멈출 수 있습니다. interface로 받은 객체에 담아 둔 콜백이 그 객체를 다시 쓸 때도 같습니다(`bus.on(() => { if (bus.count() < 3) bus.fire(); })`에서 `fire`가 자신을 바꾸면서 콜백을 부름). 규칙이 미리 찾지 못합니다. 객체를 넣는 type alias, 메서드가 없는 interface, `extends`와 `abstract`는 trait으로 옮기지 않습니다.
- 생성자가 없는 오류 클래스의 `name`은 필드로 적은 값입니다(`name = "NotFound"`). 상속한 프로젝트 클래스가 필드로 적거나 생성자에서 정했으면(`this.name = "AppError"`, `Object.defineProperty(this, "name", { value: "AppError" })`) 그 값이고, 생성자가 `this.constructor.name`이나 `new.target.name`으로 정했으면 만들어지는 클래스의 이름입니다. 생성자가 다른 값으로 정하면(매개변수, 조건) 위 클래스의 `new`가 정한 값입니다. 아무도 정하지 않았으면 `"Error"`입니다.
- **오류 클래스의 상속**(issue #388): 프로젝트의 오류 클래스를 상속한 클래스의 `struct`에는 위 클래스들의 필드가 먼저 오고 자기 필드가 뒤에 옵니다. 자식이 다시 적은 필드는 하나이며, 위의 자리에 자식의 값입니다. 전에는 위의 필드가 알림 없이 빠졌습니다.
  - 생성자가 없으면 가장 가까운 위 클래스의 생성자가 `new`의 시그니처입니다(`class NotFound extends HttpError {}`는 `new(message, status)`, 던지는 생성자면 `Result<Self, Exception>`). 규칙이 본문을 쓸 때는 바로 위 클래스의 `new`를 부르고 필드를 옮긴 뒤 자기 초기값을 씁니다.
  - 규칙이 본문을 쓰는 것은 매개변수와 물려받은 필드가 모두 숫자, 문자열, 불리언, 그 배열, 그것과 `null`이고, 위 생성자가 `this`를 필드에 대입할 때만 쓰는 경우입니다(`this.name = this.constructor.name`은 됨). `this.kind = this.constructor.name`이나 `this.describe()`는 만들어지는 클래스에 따라 값이 다르므로, 규칙은 필드와 시그니처만 주고 본문은 모델이 씁니다. 자식이 값 없이 다시 적은 필드(`declare code: number`, `code: number`, 생성자를 물려받을 때의 `declare message: string`)도 같습니다. 이때와 자식이 자기 생성자를 가졌을 때, 요청에는 위 클래스들의 원본이 함께 들어갑니다. 메서드만 다시 적은 중간 클래스도 들어가고, 한 요청에서 한 클래스는 한 번만 보입니다(이미 통째로 보이는 파일의 클래스는 빼고, 합쳐서 256KiB까지).
  - 물려받은 필드를 `struct`에 넣을 수 없으면 그 필드만 빼고 클래스는 그대로 둡니다. 참고에 `a.ts: NotFound: 상위 클래스의 필드를 struct에 넣지 못했습니다: cache(이유)`가 남고, 모델이 생성자를 쓰는 요청에도 뺀 필드의 이름이 들어갑니다. 타입을 모르는 필드, 위와 아래에 이름이 같고 한쪽이 `#`인 필드(위의 것을 뺌), 프로그램 전체에서 물려받은 필드가 Rust로 4MiB를 넘은 뒤의 필드가 그렇습니다. 위 클래스가 프로그램에 없으면(부분 변환이 그 파일을 뺀 경우) 그렇게 알리고 생성자는 모델이 시그니처까지 씁니다.

### 불리언과 숫자 판별 필드

`type Result = { ok: true; value: number } | { ok: false; reason: string }`처럼 판별 필드가 불리언이나 숫자 리터럴인 유니언도 `enum`이 됩니다(issue #162).

- 변형의 이름은 값에서 짓습니다: `true`는 `True`, `404`는 `V404`, `-1`은 `Minus1`, `1.5`는 `V1Point5`. 접근 메서드(`result.ok()`, `reply.status()`)는 `bool`과 `f64`를 돌려줍니다.
- serde의 `tag`는 문자열만 쓸 수 있어서 `impl serde::Serialize`를 규칙이 직접 씁니다. JSON의 판별 필드는 `true`나 `404`이고, 필드 순서는 타입에 적힌 순서이며, 값이 없는 선택 필드는 빠집니다.
- 이 유니언과 이것을 담은 타입에는 `serde::Deserialize`가 붙지 않아 `js::json_as`로 읽을 수 없습니다. `JSON.parse` 결과를 그런 타입으로 읽는 자리마다 참고에 `main.ts:5: JSON에서 읽는 타입 Reply: 판별 필드 ok의 값이 문자열이 아닌 유니언이 있어 js::json_as로 만들 수 없음`이 남고, 그 변환은 모델이 씁니다.
- 문자열로 구분되면 그 필드를 먼저 고릅니다(`ok`와 `kind`가 다 있으면 `kind`). 그다음이 불리언, 숫자입니다.
- 한 값이 두 멤버에 있거나, 판별 필드가 선택 필드이거나, `boolean`처럼 값이 정해지지 않았거나, 값의 종류가 섞인(`1`과 `true`) 유니언은 전과 같이 거절합니다.

### 키로 쓰는 타입 매개변수

`class Registry<K>`의 `K`를 `Map`과 `Record`의 키나 `Set`의 원소로 쓰면 `struct`와 `impl`의 `K`에 `Eq + std::hash::Hash`가 붙습니다(issue #162). interface와 별칭도 같고, `Registry<A>`를 담은 타입의 `A`도 같습니다. 선언 안의 이름 없는 타입(`class Index<K> { data: { m: Map<K, number> } }`의 `IndexData<K>`)도 그 안에서 키로 쓰는 매개변수에 같은 제약을 받습니다. 키로 쓰지 않는 매개변수의 제약은 그대로입니다.

- 그 자리에 해시할 수 없는 타입을 준 시그니처는 이유와 함께 거절합니다: `Registry<number>`는 "Registry의 키 K 자리에 온 f64". `Map`은 `NaN`을 한 키로 보지만 Rust의 `f64`는 키가 될 수 없습니다.
- 객체와 튜플을 준 것(`Registry<Point>`, `Set<[string, string]>`)도 거절합니다. `Map`은 이것들을 같은 객체일 때만 같은 키로 보는데, Rust의 키는 값이 같으면 같습니다.

### 규칙이 옮기지 못하는 것

다음은 시그니처를 규칙으로 정하지 못합니다. 그 함수는 모델이 시그니처까지 통째로 쓰고, 이유는 보고서의 `notes`와 함수별 `unmapped`에 남습니다.

- 제네릭 함수(타입 매개변수의 제약이 중간 표현에 없음)
- `bigint`, `null`/`undefined`만인 타입, 서로 다른 타입의 유니언(판별 필드 없는 객체 유니언, `string | number` 등)
- 키가 해시할 수 없는 타입인 `Map`/`Set`. 키로 쓰는 타입 매개변수 자리에 그런 타입을 준 것(`Registry<number>`)도 같습니다. [아래](#키로-쓰는-타입-매개변수)
- 반환 타입이 `unknown`/`any`인 함수
- `object` 타입과, 런타임에 대응 타입이 없는 라이브러리 클래스·인터페이스(`Promise`, `Uint8Array` 등). 이유는 "알 수 없는 타입 `object`"처럼 남습니다.

라이브러리의 `Date`는 런타임의 `js::Date`(UTC, `Copy`)로 옮깁니다. 매개변수는 값으로 받고 반환과 필드도 `js::Date`입니다. `js::Date`에는 `Serialize`가 없으므로 `Date` 필드가 있는 타입은 `Clone`만 붙고, 그 값을 `JSON.stringify`로 쓰는 코드는 모델이 씁니다.

중간 표현의 `unsupported` 목록(프런트엔드가 표현하지 못한 구문)도 보고서 `notes`와 화면의 `참고`에 남습니다.

담아 두는 콜백(issue #158)은 Rust에서 자기가 쓰는 객체의 사본을 담습니다. 그 객체가 바뀌면 원본에서는 서로 보이고 Rust에서는 보이지 않으므로, TypeScript와 Python 프런트엔드가 `stored callback outside the v1 range (<이유>)`로 표시하고 `convert`는 모델을 부르지 않고 멈춥니다(보고서 `callbacks_outside_v1`). 콜백이 남는 것과 콜백이 쓰는 것이 바뀌는 것이 둘 다 보일 때만 멈춥니다.

남는 것으로 보는 것은 필드, 모듈 변수, 매개변수로 받은 객체에 넣거나(`self.handlers += [f]`와 `Object.assign(this, ..)` 포함), 돌려주거나 `yield`하거나, 이렇게 남기는 매개변수에 넘기는 것입니다. 부모 생성자(`super().__init__(f)`)와, 인터페이스나 `Protocol`의 메서드를 거쳐 넘기는 것도 그 이름의 메서드를 찾아 봅니다. 프로그램에 없는 부모 클래스의 메서드에 `super()`로 넘긴 콜백은 남는 것으로 봅니다. 지역 변수, 객체와 배열 리터럴, `Map`, Python의 `partial`과 컴프리헨션, 함수 안의 함수가 돌려준 것은 따라갑니다. 그래서 함수 안에서 만들어 이름으로 찾아 부르기만 하는 명령 표(`const commands = { add: () => .. }; commands[cmd]?.()`)와, 콜백을 부르기만 하는 함수에 넘기는 것은 타입에 별칭이 있어도 멈추지 않습니다. TypeScript에서 `process.on("exit", f)`와 `process.once("SIGINT", f)`처럼 `process`가 나중에 부를 콜백도 남는 것으로 봅니다(issue #275). 그 밖의 프로젝트 밖의 함수(`setTimeout`, `any`인 값의 메서드)에 넘긴 콜백은 남는지 알 수 없으므로 멈추지 않고 알리지도 않습니다.

돌려준 콜백은 받은 쪽이 어떻게 쓰는지 보지 않고 남는 것으로 봅니다. 그래서 `names.sort(this.byPrice())`나 `sorted(names, key=self.by_price())`처럼 바로 쓰고 버려도, 콜백이 쓰는 필드가 바뀌는 곳이 있으면 멈춥니다. 콜백을 그 자리에 적으면(`names.sort((a, b) => this.prices.get(a)! - this.prices.get(b)!)`, `key=lambda name: self.prices[name]`) 옮길 수 있습니다.

멈추는 경우는 셋입니다.

- 콜백이 `this`(Python은 `self`)를 쓰고 그것이 바뀝니다. 필드를 읽는 콜백은 그 필드를 생성자 밖에서 대입하거나 그 안에서 콜백이 쓰는 부분을 바꾸는 곳이 있을 때(`() => this.store.path`는 `this.store.items.push(..)`가 있어도 멈추지 않습니다), 메서드를 부르거나 `this`를 넘기는 콜백은 클래스의 메서드가 객체를 바꿀 때입니다. `this.commands.set("up", () => this.up())`이나 Python의 `{"up": self.up}`, 필드에 담은 화살표 함수(`up = () => { this.n += 1; }`)가 그렇습니다. 콜백을 필드에 담는 대신 이름을 `switch`나 `if`로 나눠 메서드를 부르면 옮길 수 있습니다.
- 콜백이 함수의 매개변수를 쓰고 그 함수가 콜백을 만든 뒤에, 또는 콜백 안에서 매개변수를 바꿉니다. `function build(store) { return { add: (x) => { store.items.push(x); } }; }`가 그렇습니다. 그 객체를 누가 만들었는지, 다른 곳에서도 쓰는지는 보지 않습니다. 기본값(`store = shared`)이나 생성자의 매개변수, Python의 `**options`도 같습니다. `store`를 콜백의 매개변수로 넘기면(`add: (store, x) => ..`) 옮길 수 있습니다. TypeScript에서는 다른 함수에 넘기거나 표에 담은 화살표 함수의 매개변수도 같습니다(`use((row) => { jobs.push(() => row.n); }, row)`, issue #275). 함수 안에서 이름으로 부르기만 하는 함수의 매개변수는 아래의 지역 변수와 같이 봅니다.
- 콜백이 쓰는 매개변수에 넘긴 객체를 부른 쪽이 나중에 바꿉니다. `const list = lister(store); store.items.push("a");`가 그렇습니다. 부르기 전에만 바꾸면 됩니다. 다른 함수 안에서 바꾸면 그 함수를 언제 부르는지 보지 않고 나중으로 봅니다. TypeScript에서는 `forEach`처럼 콜백을 바로 부르고 끝나는 배열 메서드 안의 변경을 그 호출이 있는 자리의 변경으로 보고, 나중인지를 실행 순서로 봅니다(위의 issue #272와 같습니다). 객체 리터럴의 메서드처럼 클래스가 없는 `this`를 넘기면 그 타입의 객체를 바꾸는 곳이 있을 때 멈춥니다. 부른 쪽이 자기 매개변수나 그 일부를 넘기면 그 함수를 부르는 곳도 같은 방법으로 봅니다. Python에서 `partial(show, store)`에 넘긴 값과 콜백의 기본값(`lambda s=store: ..`)도 콜백이 쓰는 객체로 봅니다. `partial(show, *names, **options)`는 넘길 때 새 튜플과 dict를 만들므로, 그 안의 값이 바뀌는 객체일 때만 그렇게 봅니다. 값의 타입을 모르면 아래의 알림에 자리를 적습니다.

매개변수와 넘긴 값은 콜백이 쓰는 필드와 바뀌는 필드를 이름으로 견줍니다. 콜백이 `() => shop.name`이면 뒤에 `shop.n += 1`이 있어도 멈추지 않고, `shop.name = ..`이면 멈춥니다. `flags(process.argv)` 뒤의 `process.exitCode = 1`도 다른 필드입니다. 바꾸는 쪽이 호출이면(`store.add("milk")`, `add(store, "milk")`) 부른 메서드나 함수가 받은 객체의 어느 필드를 바꾸는지 따라가 견줍니다. `add`가 `items`만 바꾸면 `() => store.path`는 멈추지 않고 `() => store.items.length`는 멈춥니다. 하위 클래스가 다시 정의한 메서드가 바꾸는 필드도 셉니다. 원소나 필드의 필드에서 부른 메서드(`self.rows[0].mark()`)는 타입으로 클래스를 찾고, 유니언 타입이면 갈래마다 봅니다. Python에서 힌트로도 클래스를 모르면(`min(self.rows, key=age).mark()`) 프로그램에 자기 객체를 바꾸는 `mark`가 있을 때 그 값의 어느 필드든 바뀔 수 있다고 봅니다. 한 함수가 바꾸는 자리가 여덟 곳보다 많으면 맨 바깥 필드까지만 나누고, 그 필드도 여덟 개보다 많거나 어느 필드인지 보이지 않으면 객체 전체가 바뀌는 것으로 봅니다. 필드의 필드는 여덟 단계까지 견주고, 그보다 안쪽은 여덟 번째 필드 전체로 봅니다. 넘긴 것이 리스트이면(`keep(cfg.rows)`) 그 안을 바꿀 때만 멈추고, `cfg.rows = []`처럼 필드에 새 값을 대입하는 것은 넘긴 리스트를 바꾸지 않으므로 멈추지 않습니다. 배열의 원소는 서로 나누지 않습니다. 콜백이 객체를 통째로 쓰거나, 메서드를 부르거나, 접근자(`get total()`, `@property`)나 함수를 담은 필드를 읽으면 모든 필드를 쓰는 것으로 봅니다. 매개변수나 `this`(Python은 `self`)의 필드에 든 원소를 다른 이름으로 바꾸는 것(`for (const row of cfg.rows) row.n = 5`, `let row; row = this.rows[0]; row.n = 5`)은 그 필드의 변경으로 봅니다.

Python에서 콜백이 쓰는 지역 변수가 `self`나 매개변수에서 꺼낸 것이면, 바뀌는 것을 아직 함께 가질 때만 멈춥니다. `rows = self.rows`는 같은 리스트이므로 그 안을 바꾸는 곳이 있으면 멈춥니다. 문자열이나 숫자(`name = self.name`), 새로 만든 리스트나 dict(`list(self.rows)`, `self.rows[1:]`, `dict(self.table)`), 꺼내서 없앤 값(`words.pop(0)`)은 그 객체가 아닙니다. 다만 새 리스트의 원소나 꺼낸 값이 프로젝트 클래스의 객체이고 그 클래스의 객체가 바뀌면 멈춥니다. 프로젝트의 함수가 새로 만들어 돌려준 것(`names = index(self.rows)`)도 같습니다. 담긴 것이 문자열이나 숫자뿐이면 멈추지 않고, 안에 든 객체나 리스트가 바뀌면 멈춥니다. 콜백으로 담는 `def`가 스스로 정한 이름은 밖에 있는 같은 이름의 변수로 보지 않습니다. 호출로 얻은 값의 타입을 모르면(`self.table.get("k")`의 값이 `Any`일 때) 멈추지 않고 아래의 알림에 자리를 적습니다.

객체가 다른 이름으로 남아 바뀌는 것도 TypeScript에서는 따라갑니다(issue #232). `const self = this`와 `const rows = this.rows`를 쓰는 콜백, `this.add.bind(this)`는 `this`를 쓰는 콜백과 같이 봅니다. 콜백이 쓰는 매개변수에 넘긴 것이 `for .. of`의 변수나 `find`, `next()`로 꺼낸 원소이면 그 배열의 원소를 바꾸는 곳을, 객체 리터럴에 넣은 것(`make({ store })`)이면 `store`를 바꾸는 곳을, 필드에도 담은 객체이면 그 필드로 바꾸는 곳을 봅니다. 이름이 스스로에게 다시 묶이는 것(`this.up = this.up.bind(this)`)은 콜백으로 보지 않습니다.

새로 만든 배열, 객체, `Map`에서 자기 원소를 넣고 빼거나 순서를 바꾸는 것은 원래 필드를 바꾼 것으로 보지 않습니다(issue #275). `{ ...this.table }`, `new Map(this.counts)`, `this.names.filter(..)`, `[...this.names].sort()`, `const [first, ...rest] = this.names`가 그렇습니다. 안에 든 객체를 바꾸거나(`[...this.rows][0].n = 5`), 새 배열을 다른 곳에 담거나 프로젝트의 함수에 넘긴 뒤 바꾸면 전처럼 원래 필드를 바꾼 것으로 봅니다. 배열에서 꺼낸 원소를 쓰는 콜백은 배열에 원소를 더하는 것만으로는 멈추지 않습니다.

콜백이 쓰는 지역 변수가 `this`, 매개변수, 모듈 변수에 든 배열이나 맵의 원소이면 그 원소를 바꾸는 곳을 봅니다. `for (const row of this.rows)`의 변수, `find`, `at`, `get`이 준 값, `this.rows.forEach((row) => ..)`의 매개변수, `[row] = this.rows`가 그렇습니다. 모듈의 최상위에 있는 반복문과 블록의 변수도 같습니다. 같은 반복 안에서 콜백을 만들기 전에 바꾼 것은 멈추지 않습니다. 원소의 다른 필드를 바꾸는 것(`this.rows[0].done = true`)은 어느 원소인지와 필드를 가리지 않고 바뀐 것으로 봅니다. 꺼내서 없앤 값(`pop`, `shift`)은 보지 않습니다. 배열이나 표의 자리에 다른 값을 넣는 것(`this.rows[0] = row`)은 꺼내 둔 원소를 바꾸지 않으므로 멈추지 않습니다. 매개변수로 받은 객체를 모듈 변수나 다른 이름에 옮긴 뒤 그 이름으로 바꾸는 것(`current = store`, `[rows] = [store.rows]`)도 봅니다. `Store.prototype.add.call(store)`, `apply`, `store["add"]()`, `Reflect.set(store, "rows", ..)`, `Object.defineProperty`로 바꾸는 것도 같습니다. `store.add.bind(store)`를 담아 두면 만든 곳이 아니라 언제든 바뀔 수 있는 것으로 봅니다.

보지 못하는 것은 배열이나 맵에 넣은 객체를 그쪽에서 바꾸는 것, 매개변수의 한 필드를 다른 필드에도 담아 그쪽에서 바꾸는 것(`cfg.page = { rows: cfg.rows }` 다음의 `cfg.page.rows.push(..)`)과, Python에서 `next(..)`로 꺼낸 원소와 다른 객체의 필드에서 옮겨 온 값(`s.items = t.items` 다음의 `keep(s)`)입니다. 부른 함수가 그 안에서 이렇게 바꾸는 것도 같습니다. 콜백이 쓰는 매개변수의 타입을 프로그램의 다른 곳이 바꾸면 "담아 두는 콜백은 함수가 받은 객체의 사본을 담습니다"라는 알림에 자리를 적습니다. Python에서 타입을 모르는 값의 속성에 대입하는 것(`other.text = ..`)은 `text`가 있는 클래스가 바뀐다는 증거로 보지 않습니다. 멈추지 않고 콜백의 자리를 같은 알림에 적습니다. 지역 변수를 쓰는 콜백은 모델이 본문에서 `Rc<RefCell<..>>`나 `Cell`로 나눠 갖게 쓸 수 있으므로 멈추지 않습니다.

### 함수 자리

- 함수, 메서드, 생성자, 리터럴이 아닌 상수, 모듈의 최상위 문장이 각각 자리 하나입니다.
- 문자열, 숫자, 불리언 리터럴 상수는 `pub const`입니다. 그 밖의 상수는 값을 돌려주는 함수(`COMMANDS`는 `commands()`)이고, 읽힐 때마다 다시 계산됩니다. 함수를 담은 상수(`const isCommand = oneOf(...)`)는 그 함수 자체입니다. 한 번만 만들어야 하는 함수는 아래에서 설명하는 셀에 둡니다.
- 모듈 최상위의 `let`·`var`와 구조 분해도 상수와 같은 길로 옮깁니다(issue #155).
  - `let`과 `var`: 파일 안 어디서도 다시 대입하지 않으면 `const`와 같습니다(`let indent = "  "`은 `pub const INDENT`). 다시 대입하면(`=`, `+=`, `++`, `[a, b] = ..`, `for (x of ..)`) 아래의 바뀌는 상수와 같은 스레드 로컬 상태입니다. 처음 값이 리터럴이고 Rust 타입이 `String`, `f64`, `bool`이면 그 함수의 본문은 규칙이 씁니다. 처음 값이 없으면(`let path: string;`) 대입하기 전의 `undefined`를 담도록 `Option<String>`입니다.
  - 구조 분해(`const [first = "x", second] = process.argv.slice(2)`, `const { dist, prev } = dijkstra(..)`): 묶은 이름마다 함수가 하나씩 있습니다. 기본값, 나머지(`...rest`), 중첩한 패턴, 이름 바꾸기도 같습니다. 초기값은 한 번만 계산해야 하므로, 모델은 이름 전부를 튜플로 돌려주는 함수 `init_values_of_first_second()` 하나를 쓰고, 규칙이 그 튜플을 셀에 두고 이름별 함수(`first()`, `second()`)를 씁니다.
    - 배열 끝을 넘을 수 있는 자리(튜플이 아닌 배열)와 사전에 없을 수 있는 키는 타입 검사기가 `string`이라고 해도 `Option<String>`입니다. 기본값이 있으면 `String`입니다.
    - `const { floor } = Math`, `const { readFileSync } = fs`처럼 런타임 함수를 꺼낸 이름은 import와 같으므로 자리를 두지 않고 `frontend_notes`에 적습니다.
    - 이름 하나라도 Rust 타입을 정하지 못하면 튜플을 둘 수 없으므로 그 구조 분해의 이름을 모두 옮기지 않고 `notes`에 이유를 적습니다.
  - 옮기지 않고 이유를 `notes`에 적는 것: 두 번 이상 선언한 `var`(`top-level var declared more than once`. `var [a, b] = ..; var [a, c] = ..;`처럼 패턴이 묶은 이름도 셉니다), 이름을 묶지 않는 패턴(`const {} = f()`, `top-level destructuring that binds no name`), 이름을 100개 넘게 묶는 패턴(`top-level destructuring that binds more than 100 names`), `using`, 아래의 한 객체를 가리키는 둘째 이름.
  - 최상위 이름 둘이 한 객체를 가리키면(`let tail = head`, `const { todos } = store`, `const best = rooms[0]`) Rust에서는 값이 둘이라, 한쪽을 바꿔도 다른 쪽에 보이지 않습니다. 둘째 이름이 생긴 뒤에 그 객체(둘째 이름이 꺼낸 부분)를 바꾸는 코드가 있고 이름을 둘 다 쓰면 둘째 이름(구조 분해면 그 이름 전부)을 옮기지 않고 `second top-level name for an object that changes`라고 적습니다. 첫 이름은 상태가 됩니다. `const a = b`도 같습니다.
    - 꺼낸 부분은 그대로이고 담은 쪽만 바뀌면 거절하지 않습니다: `const best = rows[0]`과 `rows.push(..)`·`rows.length = 1`·`rows[0] = other`, `const tags = person.tags`와 `person.age += 1`. `rows[0].done = true`, `for (const r of rows) r.done = true`, `rows.forEach((r) => ..)`처럼 원소를 바꾸면 거절합니다. `rows`를 바꾸는 함수에 넘기거나 `this`를 바꾸는 메서드를 부르면(`add(rows, x)`, `bank.open(..)`) 얼마나 깊이 바꾸는지 보지 않으므로 원소를 바꾸는 것으로 봅니다.
    - 둘째 이름보다 위에 있는 최상위 문장이 직접 바꾼 것은 세지 않습니다(`for (..) nodes.get(k)!.to.push(x)` 다음의 `const start = nodes.get("AA")!`). 그 문장에 나중에 부를 수 있는 함수가 있거나(`hooks.push(() => ..)`, `commands.set(k, () => ..)`, `async` 콜백) 함수를 불러 바꾸면 셉니다. `forEach`, `map`, `filter`, `reduce`, `sort`처럼 콜백을 그 자리에서 부르는 배열·`Map`·`Set` 메서드의 콜백은 나중에 부르는 함수가 아닙니다.
    - 최상위 이름의 값을 만드는 코드가 그 객체를 바꾸는 것은 그보다 먼저 있던 이름이 있을 때만 셉니다(함수를 불러 바꾸는 것은 다음 줄도 봅니다). `const best = rooms[0]` 다음의 `const all = touch(rooms)`는 옮기지 않고, `const sorted = rooms.sort(..)`는 원소를 바꾸지 않으므로 `best`와 함께 옮깁니다. 뒤에서 먼저 있던 이름만 쓰고 새 이름은 쓰지 않거나(`const one = rooms; const all = grow(rooms); console.log(one.length);`), 먼저 있던 이름에서 나중에 꺼낸 이름만 써도(`const first = one[0]`) 같습니다. 새 이름만 쓰면 옮깁니다. `store.todos`처럼 객체 안에 든 배열은 순서만 바꿔도(`store.todos.sort(..)`) 원소를 바꾼 것으로 봅니다.
    - 받은 것의 일부를 주는 함수도 다른 함수처럼 받은 것을 읽고 바꾸는 것으로 셉니다. 그 안에서 출력할 수도 있고, 받은 콜백으로 나중에 바꿀 수도 있기 때문입니다. 그래서 `const all = markAll(store.todos)`가 있으면 그 앞이나 뒤에 적은 `const { todos } = store`와 `const { cols } = store`는, 그 이름을 쓰는 곳이 있을 때 옮기지 않습니다.
    - 메서드가 준 값도 원소로 봅니다: `find`, `at`, `get`, `shift`, `pop`, `splice(..)[0]`, `values().next().value`, 원소를 돌려주는 `reduce`. `shift`·`pop`·`splice`로 꺼낸 값은 담은 쪽에서 없어지므로, 같은 원소를 가리킬 수 있는 다른 이름(`const first = queue[0]`)이 있을 때만 거절합니다.
    - 그대로 옮기는 다른 경우: 객체를 바꾸는 코드가 없을 때, 이름을 하나만 쓸 때, `data`를 따로 쓰지 않으면서 서로 다른 속성을 꺼낼 때(`data.rows`와 `data.cols`), 처음 값을 만들면서 바꿀 때(`const sorted = names.sort()`).
    - `this`를 돌려주는 메서드가 준 값(`const same = table.addRow(1)`)은 그 메서드를 부른 객체(`table`)입니다.
    - 프로젝트 함수, 메서드, getter가 돌려준 최상위 값과 그 일부(`const c = Config.getInstance()`, `const acc = bank.open("k")`, 넘긴 인자나 그 일부인 `const r = pick(rooms)`)도 그 값의 둘째 이름으로 봅니다.
    - 따라가지 않는 것: 원소를 나눠 갖는 새 배열(`const open = rooms.filter(..)`), 객체에 담은 이름(`const api = { cache }`), 나중에 대입한 값(함수 안의 `current = rooms[1]`, 최상위의 `tail = head`), 배열의 반복자(`const it = rows.entries()`)도 거절하지 않습니다. 이런 이름으로 객체를 바꾸면 결과가 원본과 다를 수 있습니다.
- 언제 계산하느냐에 따라 달라지는 처음 값은 원본과 같은 자리에서 한 번만 계산합니다(issue #155, 중간 표현의 `in_order`).
  - 대상: 처음 값(부르는 프로젝트 함수까지 따라감)이 프로그램이 바꾸는 변수를 읽거나, 던질 수 있거나, 언어 자체의 함수가 아닌 것(`console.log`, `readFileSync`, `process.cwd()`)이나 `Math.random`을 부를 때입니다. 다른 이름으로 꺼낸 함수(`const { random } = Math`, `const { now } = Date`, `const { parse } = JSON`)도 원래 함수로 봅니다. 예: `const lines = readFileSync(0, "utf8").split("\n")`, `const start = counter`. `const`, `let`, 구조 분해가 모두 같습니다. 코드에 이름이 없는 함수(매개변수나 지역 이름이 담은 것 `const h = table[name]; h()`, 값으로 넘긴 것 `xs.map(printer.print)`)를 부르면서 제자리에서 계산하는 상수를 읽는 처음 값도 같습니다. 그 함수는 상수가 담고 있고, 출력하는 함수를 담은 상수는 제자리에서 계산하기 때문입니다. 그 밖의 처음 값은 언제 계산해도 같으므로 앞에서처럼 읽을 때 계산합니다.
  - 값은 셀(`LINES_CELL`)에 두고 규칙이 쓴 `lines()`가 돌려줍니다. 모델은 값을 만드는 `init_value_of_lines()`를 씁니다. 바뀌는 상수는 `LINES_STATE`에 둡니다.
  - 호출이 만든 함수가 부를 때마다 이어지는 것을 담고 있어도 같은 자리에서 한 번만 만듭니다(issue #239). 캐시를 담은 `const fib = memoize(..)`, 변수를 담은 `const next = counter()`, 그런 함수를 필드나 배열, 맵에 담은 `const ticks = clock()`이 그렇습니다. 타입을 `Record<string, F>`나 `Readonly<Api>`로 적은 상수와 `Object.freeze(..)`가 준 값도 같습니다. 전에는 읽거나 부를 때마다 새로 만들어서 캐시가 비고 숫자가 처음부터 시작했습니다.
    - 대상: 만드는 코드(부르는 프로젝트 함수까지 따라감) 안의 나중에 불릴 함수가 바깥 지역 변수에 대입하거나, 거기서 만든 객체를 쓰거나, 매개변수로 받은 객체를 바꿀 때입니다. 만든 객체를 읽기만 해도 대상이 되지만, 한 번 만든 것을 계속 쓰므로 결과는 같습니다. `const addTwo = twice((n) => n + 1)`처럼 담은 것이 없는 함수는 전과 같습니다.
    - 함수 타입인 상수는 규칙이 `fib(n)`을 쓰고 그 안에서 `FIB_CELL`의 함수를 부릅니다. 모델은 함수를 만드는 `init_value_of_fib()`를 씁니다. 타입에 별칭이 있으면(`const next: Step`) 다른 값처럼 `next()`가 함수를 돌려줍니다.
  - `src/main.rs`가 소스 순서대로 부릅니다. 그런 상수가 최상위 문장 사이에 있으면 문장을 그 앞뒤로 나눠 `module_init()`, `module_init_2()`처럼 자리를 여러 개 둡니다. 각 자리의 요청에는 그 문장들의 원문이 들어갑니다.
  - 실제로는 부르지 않는 함수 안의 호출(`const steps = [() => console.log("a")]`)도 셉니다. 자리가 늘 뿐 값은 같습니다.
- 어떤 코드가 상수를 그 자리에서 바꾸면(`seen.add(x)`, `push`, `set`, `delete`, `sort` 같은 메서드 호출, `totals[k] = v`, `stats.n += 1`) 읽을 때마다 새로 계산해서는 안 됩니다. 이런 상수는 스레드 로컬 `thread_local! { pub static SEEN_STATE: RefCell<T> = RefCell::new(seen()); }`에 두고, 함수 `seen()`은 처음 값만 만듭니다. 모델은 이 상수를 `SEEN_STATE.with_borrow(..)`와 `with_borrow_mut(..)`로만 읽고 바꿉니다. 이 상수를 가져오는 다른 모듈도 `SEEN_STATE`를 함께 가져옵니다. 바꾸는지는 프런트엔드가 TypeScript 심볼로 판단해 중간 표현의 상수에 `mutated`로 적습니다(`frontends/ts/extract.mjs`의 `scanUnit`). 함수, 메서드, 생성자 본문과 모듈 최상위 코드(문장, 상수 초기값)를 모두 봅니다.
  - 바꾸는 메서드 호출: 컬렉션 메서드(`add`, `push`, `set`, `delete`, `sort` 등)와, 프런트엔드가 `mutates_this`로 표시한 프로젝트 메서드(`registry.track(x)`)입니다.
  - 멤버 연쇄는 끝까지 따라갑니다. `state.items.push(x)`, `rooms[i].booked = true`, `totals.get(k)!.push(x)`, `++stats.n`, `delete cache[k]`가 모두 바꾸는 것입니다. 구조 분해로 대입하는 것(`[xs[i], xs[j]] = [xs[j], xs[i]]`, `({ a: to.a } = from)`)과 `for (box.x of xs)`도 같습니다.
  - 매개변수를 바꾸는(`mutated`) 함수, 메서드, 생성자에 상수나 그 안의 값을 넘기면(`addTo(seen, x)`) 바꾸는 것으로 봅니다. `Object.assign(target, ...)`은 첫 인자를 바꿉니다. 매개변수의 `mutated`도 같은 방식으로 퍼집니다. 받은 매개변수를 그것을 바꾸는 다른 함수에 넘기면(`function tagAll(s, xs) { for (const x of xs) tagOne(s, x) }`) 그 매개변수도 바뀌는 것입니다. `this`를 그렇게 넘기는 메서드는 `mutates_this`입니다.
  - 다른 이름을 거쳐 바꾸는 것도 봅니다. 그 이름은 `for (const r of rooms)`의 변수, `rooms`에서 시작하는 식으로 정한 지역 변수(`const r = rooms.find(...)`, `rooms[0]`, `Object.values(rooms)`, `a ?? rooms[0]`, 다시 대입한 `let`), 배열 메서드에 넘긴 콜백의 매개변수(`rooms.forEach((r) => ...)`, `rooms.filter(...).forEach(...)`, `reduce`는 둘째 매개변수부터)입니다. 콜백을 이름으로 넘긴 경우(`rooms.forEach(markBooked)`)도 같습니다. 그 함수가 매개변수를 바꾸면 `rooms`를 바꾸는 것입니다(함수 선언이나 화살표 함수를 담은 `const`, import한 것 포함. 메서드 참조 `this.mark`는 따라가지 않습니다). 구조 분해한 매개변수에서 꺼낸 이름(`function mark({ todos }: Store)`의 `todos`)을 바꾸는 것은 그 매개변수를 바꾸는 것입니다. 문자열, 숫자, 불리언 값은 바뀌지 않으므로, 거기서 만든 새 배열을 바꾸는 것(`const parts = line.split(" "); parts.shift()`, `this.text.split(" ").sort()`)은 `line`이나 `this`를 바꾸는 것이 아닙니다. import 별칭(`import { rooms as all }`)과 네임스페이스 import(`data.rooms`)도 심볼로 풀립니다. 같은 이름의 지역 변수는 다른 심볼이라 상수로 보지 않습니다. `this`나 매개변수를 거쳐 바꾸는 것에도 같은 규칙을 씁니다.
  - 보지 못하는 것: 객체나 배열에 담았다가 꺼내 바꾸는 것. 그런 상수는 읽을 때마다 새로 만들어져 케이스에서 틀린 결과로 드러납니다. 복사본(`rooms.slice()`, `rooms.filter(...)`, `[...rooms]`) 자체를 바꾸는 것(`rooms.slice().sort()`)은 원래 상수를 바꾸지 않고, 복사본의 원소를 바꾸는 것(`rooms.filter(...)[0].booked = true`)만 바꾸는 것으로 봅니다.
  - 타입을 정하지 못한 상수(모델이 함수 전체를 쓰는 상수)도 바뀌면 공유 상태입니다. 규칙이 모델이 쓴 함수 바로 뒤에 그 반환 타입으로 `thread_local!`을 둡니다. 이 선언은 그 함수와 같은 자리로 보므로, 여기서 난 오류는 그 함수를 고치는 요청이 됩니다. 함수를 아직 받지 못했으면 개요에 "함수를 쓰면 선언됩니다"라고만 보입니다. 규칙이 이 함수를 인자 없이 불러 선언하므로, 매개변수나 제네릭이 있는 응답은 그 함수만 거절하고 다시 묻습니다.
- 런타임 `js`의 `to_fixed`는 0으로 반올림되는 음수의 부호를 남깁니다(`(-0.0001).toFixed(2)`는 `"-0.00"`, `-0`만 `"0.00"`). `json_parse`는 V8과 같은 순서로 읽는 파서라서, 구문 오류의 문구와 위치(UTF-16 단위, 줄과 열)가 V8과 같습니다(`Unexpected end of JSON input`, `Unexpected token ']', "[1,]" is not valid JSON`, `Expected ',' or ']' after array element in JSON at position 3 (line 1 column 4)`, `Expected ':' after property name`, `Expected double-quoted property name`, `Expected ',' or '}' after property value`, `Bad escaped character` 등; Node 26.12.1의 출력 표 `src/skeleton/runtime_js_node/expected.rs`와 대조, issue #25). 숫자는 JavaScript 수입니다. double로 정확히 담기는 정수 리터럴은 정수로(`as_i64`가 됨), 나머지는 double로 읽습니다. 객체 키는 JavaScript 순서(정수 키 먼저, 오름차순)를 따릅니다. 또 `read_file_utf8`과 `write_file` 오류는 Node 문구(`ENOENT: no such file or directory, open 'x'`, `EACCES: permission denied, open 'x'`, 폴더를 읽으면 `EISDIR: illegal operation on a directory, read`, 폴더에 쓰면 `EISDIR: illegal operation on a directory, open 'x'`)로 맞춥니다.
- 확장자 없는 상대 import(`'./lib/math'`)는 Vite나 tsc(`moduleResolution: bundler`)처럼 찾습니다. 순서는 쓴 경로, `.ts`를 붙인 경로, 그 폴더의 `index.ts`, `.js` 자리의 `.ts`(`'./lib/math.js'`)입니다. 어느 소스 파일도 아니면 `convert`가 아무것도 쓰기 전에 사용법 오류(종료 코드 2)로 멈추고 그 import를 알려 줍니다(issue #24). `src` 밖의 파일을 가리키는 상대 import(`'../lib/math.ts'`)도 같습니다(issue #271). 다만 원본을 Node로 실행하는 `record`와 `compare`는 Node의 규칙을 따르므로, 확장자 없는 import가 있는 원본은 Node에서 돌지 않습니다.
- 짝 없는 서러게이트가 든 멤버 이름(`{ "\uD800": 1 }`)이 있으면 `convert`가 모델을 부르지 않고 멈춥니다(보고서 `half_a_character_names`, issue #271). 뼈대는 다른 이름을 쓰게 되고, 그 크레이트는 오류 없이 빌드되기 때문입니다.
- 다른 파일에 선언한 `enum`을 쓰는 코드의 프롬프트에는 그 코드가 쓰는 멤버의 값을 한 문장으로 적습니다(``Of the enum `MatchResult` of `result.ts`, `MatchResult.HomeWin` is "H".``, issue #271). 프롬프트의 원문은 그 모듈의 것뿐이라 값이 보이지 않기 때문입니다.
- 시각: 런타임의 `Date`는 UTC만 다룹니다. 지역 시각과 현재 시각은 v1 범위 밖입니다(issue #27).
  - 지역 시각: `getFullYear`/`getMonth`/`getDate`/`getDay`/`getHours` 등 지역 getter와 setter, `getTimezoneOffset`, `toString`/`toDateString`/`toLocale*String`, `new Date(year, month, ...)`
    - 받는 값의 타입이 `Date | undefined`, `Date | null`이어도 `Date`로 봅니다(`d?.getHours()`, issue #31).
  - 시각 글자: `new Date(text)`와 `Date.parse(text)`는 오프셋 없는 날짜·시각(`"2024-01-31T09:00"`)을 지역 시각으로 읽습니다(issue #31).
    - 데이터에서 온 글자(`Date.parse(timing.start_local)`)는 멈추지 않습니다(issue #183). 런타임 `js::date_parse`가 Node처럼 읽고, 지역 시각이 필요한 글자를 만나면 실행 중에 "outside rustport v1" 문구로 멈춥니다(아래 런타임).
    - 코드에 쓴 글자(리터럴, 리터럴 타입 상수)는 변환할 때 판정합니다. 날짜만(`"2024-01-31"`, `"2024-01"`)이거나 `Z`·오프셋이 붙은 ISO 날짜·시각(`"2024-01-31T09:00Z"`, `"...+09:00"`)이거나 날짜가 아닌 글자(`"none"`)면 지나가고, 나머지는 표시합니다. 시간대 없는 시각으로 끝나는 템플릿과 `+`(`` `${day}T00:00:00` ``, `day + " 09:30"`)도 표시합니다.
    - 숫자(`new Date(ms)`)와 `Date` 객체 복사는 UTC라 표시하지 않습니다.
  - 현재 시각: `new Date()`, `Date()`, `Date.now()`. 다른 이름으로 부르는 것(`const { now } = Date`)과 값으로 넘기는 것(`function stamp(clock = Date.now)`)도 같습니다(issue #240).
  - 진입점에서 닿는 코드에 있으면 프런트엔드가 `local time outside the v1 range (<이름>)`로 표시하고, `convert`가 파일 작업처럼 모델을 부르지 않고 멈춥니다(보고서 `local_time_outside_v1`).
    - 닿는 코드는 모듈 최상위 코드에서 시작해, 부르거나 값으로 넘기는(`items.map(format)`) 함수를 따라갑니다.
    - 호출이 이름으로 가리키지 않는 함수도 닿는 것으로 봅니다(issue #263, `frontends/ts/reach.mjs`). 전에는 인터페이스나 부모 클래스를 거쳐 불리는 메서드 안의 `Date.now()`를 "닿지 않는 함수"라고 안내하고 지나갔습니다.
      - 닿는 코드가 `x.now`, `x["now"]`, `const { now } = x`로 꺼내는 이름과 같은 이름의 클래스 메서드는 모두 닿습니다. 정적 필드에 담은 함수(`static now = () => ..`)도 메서드로 봅니다. `x`의 타입이 프로젝트 클래스나 라이브러리 타입이면, 그 타입의 필수 멤버 이름을 모두 가진 클래스의 메서드만 닿습니다. `x[key]`처럼 키를 모르면 그 타입의 모든 이름을 꺼낸 것으로 보고, 그 타입의 이름도 다 알 수 없으면(`any`, `object`, 타입 매개변수, `Record<string, ..>`) 모든 클래스의 모든 메서드가 닿습니다. 숫자 키(`args[0]`, `rows[i]`)는 메서드를 꺼내지 않습니다.
      - 클래스를 값으로 쓰면(`{ job: Job }`, `make(Job)`) 그 생성자와 필드 초기값이 닿고, `import * as commands`를 값으로 쓰거나 `commands[name]`으로 읽으면 내보낸 함수와 클래스가 모두 닿습니다.
      - 언어가 스스로 부르는 `toString`, `toLocaleString`, `valueOf`, `toJSON`, `then`, `next`, `return`, `throw`와 이름을 계산하는 메서드(`[Symbol.iterator]`)는 늘 닿는 것으로 봅니다. 라이브러리 클래스의 메서드를 다시 정의한 것(`Map`의 자식 클래스의 `set`)과, 타입 검사기가 모르는 클래스(`Writable`) 아래 클래스의 메서드도 그렇습니다.
      - 라이브러리 함수에 객체를 넘기면 그 매개변수의 타입에 있는 이름을 꺼낸 것으로 봅니다(`new Proxy(x, handler)`의 `get`).
      - 이름으로 판단하므로, 실제로는 불리지 않는데 이름이 같아 멈추는 메서드가 있을 수 있습니다.
    - 최상위 `const`, `let`, `var`, 구조 분해의 초기값과 패턴의 기본값도 최상위 코드입니다(issue #155). 전에는 `let got = stamp()`나 `const { at } = stamp()`만 부르는 `stamp`를 닿지 않는 함수로 봐서, 그 안의 `Date.now()`에서 멈추지 않았습니다.
    - 클래스 필드의 초기값도 봅니다(issue #31). 인스턴스 필드는 생성자와 함께 `new`가 돌리므로 생성자(없으면 필드 초기값만의 단위)에 넣고, `static` 필드는 모듈이 읽힐 때 돌므로 최상위 코드로 봅니다.
    - 부모 클래스의 필드 초기값도 `new`가 돌립니다(issue #35). 생성자 없는 자식 클래스의 암묵적 `super()`, 부모에 생성자가 없을 때의 명시적 `super()`, 자기 필드도 생성자도 없는 클래스(`class Task extends Base {}`)를 모두 부모로 따라갑니다. 프로젝트 클래스의 `new`와 `super()`는 타입 검사기가 고른 생성자보다 그 클래스가 실제로 먼저 돌리는 단위를 앞세웁니다. 생성자 없는 클래스의 시그니처는 가장 가까운 조상의 생성자라, 그 사이 클래스의 필드 초기값(`Later extends Dated extends Root`에서 `Dated`의 `on = new Date()`)을 건너뛰기 때문입니다(issue #37).
    - 매개변수 기본값(`function stamp(now = new Date())`)은 본문과 함께 돕니다. 타입 자리에만 나오는 클래스 이름(`e: Event`)은 도달로 세지 않습니다(issue #35).
    - 시각 글자 판정은 타입 매개변수(`T extends "2024-01-01T09:00"`)도 제약을 풀어 봅니다(issue #35).
    - 필드 초기값만 있는 클래스를 값으로 넘겨도(`KINDS.push(Circle)`) 콜백으로 보지 않습니다. 전에는 함수로 여겨 프런트엔드가 `TypeError`로 멈췄습니다(issue #35).
    - 아무도 부르지 않는 함수에만 있으면 멈추지 않고 `notes`에 남깁니다.
    - `new Date(year, month, ...)`만은 프로그램이 `Date` 값을 한 번도 읽지 않으면 멈추지 않고 `notes`에 남깁니다(issue #236, `frontends/ts/date_reads.mjs`). CSV 행을 튜플로 바꾸며 날짜를 첫 칸에 넣고 다시 쓰지 않는 프로그램이 그렇습니다. 크레이트에서 이 값의 타입은 `js::Date`입니다. UTC로만 계산하므로 담긴 시각은 원본과 시간대만큼 다를 수 있습니다.
      - 프로젝트의 모든 코드를 봅니다. 닿지 않는 함수에서 읽어도 읽는 것이고, 한 곳에서라도 읽으면 전과 같이 멈춥니다.
      - 타입에 `Date`가 들어 있는 값(튜플, 배열, 객체, 클래스, 함수, 타입 매개변수 포함)마다 놓인 자리를 봅니다. 읽지 않는 자리는 정해 둔 것뿐입니다. 변수·필드·매개변수·반환값에 넣기, 배열·객체 리터럴에 담기, 프로젝트 함수에 넘기기, 다른 칸이나 필드 꺼내기(`row[1]`, `const { name } = entry`), 배열의 `for...of`와 `length`, `map`, `forEach`, `filter`, `find`, `some`, `every`, `push`입니다.
      - 나머지는 모두 읽는 것으로 봅니다. `Date`의 메서드, 비교와 `undefined` 검사, 계산, 문자열에 넣기, `console.log`·`JSON.stringify`·`sort` 같은 라이브러리 함수에 넘기기, `Map`과 `Set`에 넣기, 펼치기(`...`), `await`, `throw`가 그렇습니다.
      - 값은 같은 타입의 자리나, 멤버마다 타입이 같은 자리로만 갈 수 있습니다. 자리의 타입에 그 `Date`가 보이지 않으면(`any`, `unknown`, `object`, `{ name: string }`) 읽는 것으로 봅니다. 배열과 객체 리터럴은 담는 값마다 비교합니다. 비교는 한 단계만 하고, 그 안의 타입이 다르면 읽는 것으로 봅니다. `map`은 콜백의 결과를 결과 배열의 원소 타입과 비교합니다(`rows.map<Named>((r) => r)`는 읽는 것).
      - `this`는 클래스의 정적이 아닌 멤버 안에서 `this.x`로 쓸 때만 허용합니다. 그 밖의 `this`(값으로 넘기기, 돌려주기, 객체 리터럴의 메서드 안)와 부르지 않고 값으로 꺼낸 메서드(`show: plain.show`, `hooks.show`가 `(() => void) | undefined`여도)는 읽는 것으로 봅니다. 다른 객체의 메서드가 되면 그 객체의 날짜가 `this`에 들어가기 때문입니다. 있는지만 묻는 자리(`if (o.log)`, `!o.log`, `o.log && ..`)는 꺼낸 것이 아닙니다. 배열 메서드에 콜백 하나로 넘기는 것(`rows.map(this.toRow)`)은 괜찮습니다.
      - 타입으로 알 수 없는 것도 읽는 것으로 봅니다. 유니언이나 타입 매개변수를 거친 호출, 오버로드, 타입 술어(`x is Row`), `this` 매개변수, 타입 매개변수의 멤버로 만든 타입(`Readonly<T>`, `{ [K in keyof T]: T[K] }`), 인덱스 시그니처가 있는 부모 클래스, 클래스 선언의 이름이 아닌 부모(`const Parent: typeof Base`, `extends pick()`), 날짜를 담은 정적 필드, `f(..)<string>`, `import(..)`와 `require`, `eval`, `Reflect`, `Proxy`, `prototype`, 프로그램이 필드를 더한 라이브러리 타입(`interface Error { at?: Date }`), 타입 말고 다른 선언이 든 `.d.ts`가 그렇습니다.
      - 판정에 드는 일에는 프로그램마다 상한이 있고(공개 프로그램 가운데 가장 큰 것의 약 3배), 넘으면 읽는 것으로 봅니다. 배열과 객체 리터럴이 20겹을 넘어도 그렇습니다.
      - 그래서 읽지 않는데도 멈추는 모양이 있습니다. `{ start?: Date }` 타입의 변수에 `start`가 타입에 없는 다른 변수를 담는 코드, `return this`로 이어 부르는 클래스, 아주 긴 프로그램이 그렇습니다.
  - 케이스는 `TZ=UTC`로 돌아서(`exec::case_env`) 지역 시각을 쓰는 원본도 compare에서 같아 보일 수 있습니다. 이 판정이 그 빈틈을 막습니다. 케이스 하나를 다른 시간대로 돌리려면 `case.toml`의 `env = { TZ = "Asia/Seoul" }`을 씁니다(케이스의 `env`가 기본값을 덮습니다).
- 비동기 코드(issue #269): 변환한 프로그램은 적힌 순서대로만 실행합니다. 약속을 만든 자리에서 기다리는 코드는 원본도 적힌 순서대로 실행하므로 그대로 옮깁니다.
  - `async` 함수는 보통 함수입니다. `Promise<T>`를 돌려주는 함수의 시그니처는 `T`(던질 수 있으면 `Result<T, Exception>`)를 돌려주고, `await f()`는 그 함수를 부르는 것입니다. 이런 자리가 있는 함수와 최상위 문장의 프롬프트에 그렇게 적습니다(중간 표현의 `waits`).
  - `node:fs/promises`(`fs/promises`, `fs`의 `promises`)의 `readFile`, `writeFile`, `appendFile`, `mkdir`은 `Sync`가 붙은 함수와 같은 규칙을 따릅니다. 나머지 파일 변경 함수(`rm` 등)도 `rmSync` 등과 같게 멈춥니다.
    - 모듈은 네 가지 모양에서 알아봅니다: import(`import fsp from "fs/promises"`), 이름을 바꾼 import(`import { promises as fsp } from "fs"`), `fs.promises.readFile(..)`, `const fsp = require("fs/promises")`. 다른 자리에 쓰면 부르는 곳을 따라갈 수 없으므로 그 자리에서 `file operation outside the v1 range (fs.promises as a value)`로 멈춥니다. `const later = fs.promises`, `const { promises } = fs`, `fs["promises"]`, `let fsp = require("fs/promises")`, `{ fsp }`, 다른 파일로 내보내는 `export { promises } from "fs"`와 `export * from "fs"`가 그렇습니다.
    - 모듈에서 함수를 꺼내는 것(`const { readFile } = fs.promises`)은 프런트엔드가 타입을 아는 위의 네 함수만 옮깁니다. `stat`처럼 타입을 모르는 함수나 `require`로 받은 모듈의 함수를 꺼내면 같은 이유로 멈춥니다. 따라갈 수 없는 이름(다른 파일의 `export const { writeFile: save } = fs.promises`)으로 부르면서 권한을 주면 `file mode source unknown (writeFileSync)`으로 멈춥니다.
  - 진입 파일이 마지막으로 하는 `main()`, `main().catch(..)`, `(async () => { .. })()`와 진입 파일의 최상위 `await`는 뒤에 이어지는 코드가 없거나 기다리므로 옮깁니다. 아무도 잡지 않은 오류로 끝나면 종료 코드는 1입니다.
  - 원본이 다른 순서로 실행할 수 있는 코드가 진입점에서 닿는 곳에 있으면 `asynchronous code outside the v1 range (<형태>)`로 표시하고 `convert`가 모델을 부르지 않고 멈춥니다(보고서 `async_outside_v1`). 닿지 않는 함수에만 있으면 노트만 남깁니다. 클래스의 메서드는 이름을 적지 않고도 부를 수 있으므로(인터페이스, 부모 클래스, `any`) 그 메서드가 부르는 함수까지 언제나 닿는 것으로 봅니다.
    - 형태: async 제너레이터, `for await`(`node:readline`의 줄을 읽는 것은 따로 적습니다), `new Promise`, `Promise.all` 같은 `Promise`의 함수, `then`과 `finally`, 뒤에 다른 코드가 이어지는 `catch`, `await using`, `import(..)`, `node:timers/promises`처럼 `fs/promises`가 아닌 `promises` 모듈의 import, `then` 메서드가 있는 객체의 `await`, 약속을 준 태그 템플릿.
    - 만든 자리에서 기다리지 않는 약속: 뒤에 다른 코드가 이어지는 호출(`save();`)과 게터(`store.rows;`), 변수나 배열에 담아 둔 약속, 배열 메서드에 넘긴 콜백(`rows.forEach(async (r) => ..)`), `f() || g()`의 왼쪽(약속은 언제나 참이므로 `g`를 부르지 않습니다).
    - 약속을 모르는 자리에 넣은 약속이나 `async` 함수: 약속, 또는 약속을 돌려주는 함수나 메서드가 있는 값은 그 자리의 타입도 약속이라고 적은 곳에만 넣을 수 있습니다. 변수, 매개변수, 필드, 반환값, `as`, 배열과 객체의 자리를 모두 보고, 제네릭은 채운 타입과 선언한 타입을 모두 봅니다. `work: () => Promise<T>`에 넘긴 콜백은 옮기고, `const run: () => void = f`, `Record<string, () => void>`에 담은 `async` 함수, `work: () => T`에 넘긴 `f`, `any`나 `unknown`에 넣은 `f`, `draw(): void`를 `async draw()`로 구현한 메서드는 멈춥니다. 타입이 너무 크거나 끝없이 커져서 끝까지 볼 수 없으면 약속이 있는 것으로 봅니다.
    - `try { return f(); }`와 `finally`가 있는 `catch { return f(); }`: `f`가 거부한 오류를 그 `try`가 잡지 못하고, `finally`가 `f`보다 먼저 끝납니다. `async`가 아닌 함수에 붙인 `.catch(..)`: 그 함수가 약속을 돌려주기 전에 던진 오류를 잡지 못합니다.
    - 타입을 알 수 없는 값을 기다리는 `await`(패키지가 준 값)와, 다른 파일이 가져오는 파일의 최상위 `await`.
    - 마지막 `main()`의 오류를 아무도 잡지 않는 프로그램에서 `Error`가 아닌 값을 던지는 `throw "text"`: Node가 stderr에 쓰는 글이 `throw`와 다릅니다.
    - `process.on("unhandledRejection", ..)`과 `"uncaughtException"`: 프로그램이 끝나는 방식을 바꿉니다.
  - 남는 한계: 프로그램 밖에서 온, 타입이 `any`인 값(패키지가 준 값)이 준 약속을 기다리지 않는 것은 찾지 못합니다.
- 로캘·유니코드 데이터 함수(issue #51): `String`의 `localeCompare`, `normalize`, `toLocaleUpperCase`/`toLocaleLowerCase`, 라이브러리 타입의 `toLocaleString`/`toLocaleDateString`/`toLocaleTimeString`(`Date`의 것은 위 지역 시각), 전역 `Intl`의 모든 사용(`new Intl.Collator(..)`, `Intl.DateTimeFormat(..).format(d)`)은 결과가 ICU의 로캘과 유니코드 데이터에 따라 달라집니다. 아래 "런타임이 계산하는 호출" 말고는 런타임에 대응 함수가 없고 모델이 쓰는 근사는 Node와 다르므로(악센트·호환 자모·전각 문자의 정렬, `NFKC`의 원문자 숫자·합자·조합형 자모), 지역 시각과 같게 다룹니다.
  - 런타임이 계산하는 호출(issue #183)은 표시하지 않습니다. 로캘은 없거나 `undefined`, `"en"`, `"en-US"`여야 하고, 옵션은 그 자리에 쓴 객체여야 합니다(변수에 담은 옵션과 전개는 멈춤).
    - `a.localeCompare(b)`: 옵션은 `numeric`(`true`/`false`)과 `sensitivity`(`"base"`, `"accent"`, `"variant"`)만 됩니다.
    - 숫자의 `n.toLocaleString()`과 `new Intl.NumberFormat("en-US", ..).format(n)`: 옵션은 `minimumFractionDigits`와 `maximumFractionDigits`만 됩니다. `NumberFormat`은 만든 자리에서 바로 `format`을 부르는 형태만 됩니다(변수에 담으면 멈춤).
    - 로캘을 적지 않으면 Node는 실행하는 컴퓨터의 로캘을 씁니다. 케이스는 `LC_ALL=C.UTF-8`로 돌고(`exec::case_env`) 이때 Node의 로캘은 `en-US`이므로, 변환한 프로그램은 어디서 돌든 `en-US`로 계산합니다. 진입점에서 닿는 이런 호출마다 화면과 보고서(`frontend_notes`)에 한 줄을 남기고(`main.ts:2: localeCompare: 로캘을 적지 않아 en-US로 계산합니다. ...`), 프롬프트에는 넣지 않습니다. 원본을 다른 로캘에서 직접 돌리면 다를 수 있습니다. 예를 들어 `LANG=ko_KR.UTF-8`에서는 한글이 라틴 문자보다 앞에 옵니다.
  - 타입 검사기로 라이브러리 함수인지 확인합니다. 같은 이름의 프로젝트 메서드는 해당하지 않습니다. 받는 값이 `any`/`unknown`이라 선언을 알 수 없으면(`JSON.parse`로 읽은 값) 라이브러리 함수로 봅니다.
  - 진입점에서 닿는 코드에 있으면 `locale or Unicode data function outside the v1 range (<이름>)`로 표시하고 `convert`가 모델을 부르지 않고 멈춥니다(보고서 `locale_outside_v1`). 닿지 않는 함수에만 있으면 노트만 남깁니다.
  - 남는 한계: 메서드를 값으로 꺼내 부르는 형태(`const f = s.localeCompare; f.call(..)`, `s["normalize"]()`)는 찾지 못합니다.
- Node에서만 되는 것(issue #267): 변환한 프로그램이 Node와 똑같이 할 수 없는 것은 진입점에서 닿는 코드에 있으면 `Node feature outside the v1 range (<이름>)`로 표시하고 `convert`가 모델을 부르지 않고 멈춥니다(보고서 `node_outside_v1`). 닿지 않는 함수나 프로그램이 불러오지 않는 시험 파일에만 있으면 노트만 남깁니다.
  - 멈추는 것
    - 실행할 때마다 달라지는 값: `Math.random`, `crypto`의 `randomUUID`·`randomBytes`·`randomInt`·키 만들기, `performance`, `process`의 `hrtime`·`uptime`·`memoryUsage`·`pid`, `os`의 `hostname`·`cpus`·`freemem`·`userInfo` 등
    - 타이머와 `console.time`, 나중에 부르는 함수(`process.nextTick`, `queueMicrotask`), 다른 프로세스와 스레드(`child_process`, `worker_threads`, `process.kill`), 네트워크(`fetch`, `http`, `net`), `vm`, `sqlite` 등
    - 실행 중에 만든 코드: `eval`, `new Function(..)`, `new globalThis.Function(..)`. `x instanceof Function`은 해당하지 않습니다.
    - 읽은 것을 콜백으로 주는 `fs` 함수: `readFile`, `readdir`, `stat`, `watch`, `createReadStream` 등. 파일을 바꾸는 `writeFile` 등은 위의 파일 작업 규칙으로 멈춥니다. `readline.createInterface({ input: fs.createReadStream(p) })`에만 쓰는 스트림은 변수에 담았어도 해당하지 않습니다.
    - `process.stdin.on(..)`처럼 조각으로 오는 표준 입력. `readFileSync(process.stdin.fd)`와 `readline.createInterface({ input: process.stdin })`은 해당하지 않습니다.
    - npm 패키지. 파일마다 이름 하나에 한 번만 적습니다. `import type`은 해당하지 않습니다. `node:`를 붙이지 않은 Node 모듈(`import fs from "fs"`)은 패키지가 아니라 붙인 것과 같게 봅니다.
    - 원본 파일의 위치: `__dirname`, `__filename`, `import.meta`
    - `path.win32`, `path.matchesGlob`, 작업 폴더를 바꾸는 `process.chdir`
    - 오류를 통째로 찍는 출력: `console.error(err)`, `console.error(err.cause)`, `err.stack`. 스택에 원본의 파일과 줄 번호가 들어갑니다. `err.message`와 `String(err)`는 해당하지 않습니다. `err.message ?? err`도 해당하지 않습니다. `err.message || err`는 메시지가 빈 오류에서만 오류를 찍으므로 멈추지 않고 노트를 남깁니다.
    - 프로그램이 덮어쓰거나 더한 내장 함수(issue #229): `String.prototype.trim = ..`, `Date.parse = ..`, `console.log = ..`, `process.stdout.write = ..`, `delete Array.prototype.at`, `Object.defineProperty(Array.prototype, "last", ..)`, `Object.assign(String.prototype, ..)`, `Reflect.set(Math, ..)`, `globalThis.total = 1`. 다른 규칙과 변환한 프로그램은 `x.trim()`을 언어의 함수로 보므로, 덮어쓰는 자리에서 `String.prototype.trim set by the program`처럼 이유를 적고 멈춥니다. 프로젝트 클래스의 `prototype`에 넣는 것(`NotFound.prototype.name = "NotFound"`)도 같습니다. 함수가 아닌 설정(`process.exitCode`, `process.env.X`, `process.title`, `Error.stackTraceLimit`, `xs.length`, `re.lastIndex`, `err.name`)과 프로그램이 만든 객체의 필드, 객체 하나의 프로토타입(`Object.setPrototypeOf(this, ..)`, `(this as any).__proto__ = ..`)은 해당하지 않습니다. 있던 함수를 그대로 두는 대입도 해당하지 않습니다: 없을 때만 넣는 것(`Array.prototype.at ??= ..`, `if (!Array.prototype.at) { Array.prototype.at = .. }`)과 자기 자신을 묶어 다시 넣는 것(`this.get = this.get.bind(this)`). 언어에 없는 이름을 이렇게 넣으면(`(Array.prototype as any).last ??= ..`) 멈춥니다. 내장 객체를 매개변수로 받아 바꾸는 함수(`patch(String.prototype)`, 제네릭 함수 안의 `Object.assign(t, p)`)는 찾지 못하고, 표시 없이 옮깁니다.
  - 이름은 부르는 자리만이 아니라 나오는 자리에서 봅니다. import(별칭, `import x = require(..)`, 다른 파일을 거친 것), `require`, `globalThis`, 별칭(`const m = Math`), 구조 분해(`const { random } = Math`)를 따라갑니다. `Math`나 `process.stdin`을 함수에 넘기거나 필드에 담으면 따라갈 수 없어서 그 자리에서 멈춥니다.
  - 오류인지는 타입으로 봅니다. `Error`가 든 객체와 배열도 오류로 봅니다. 잡은 오류는 타입이 `unknown`이나 `any`이므로, 그 값을 받은 매개변수(인터페이스와 콜백을 거친 것 포함), 변수, 필드를 따라갑니다. `if (e instanceof Error)`의 `else`, `if (!(e instanceof Error))`의 안, `if (e instanceof Error) { ..; process.exit(1); }`처럼 끝에서 나가는 블록의 뒤에서는 오류로 보지 않습니다.
  - "이 파일을 직접 실행했는가"를 묻는 식은 답이 정해져 있으면 옮깁니다. `require.main === module`, `import.meta.main`, `import.meta.url === pathToFileURL(process.argv[1]).href`, `fileURLToPath(import.meta.url) === process.argv[1]`, `__filename === process.argv[1]` 같은 식이고, 다른 파일이 불러오지 않는 파일이 하나뿐이면 프로그램은 그 파일에서 시작하므로 모델이 보는 소스에 식 대신 `true`(`!==`이면 `false`)를 씁니다. 노트를 남깁니다. 시작하는 파일이 확실하지 않으면 `import.meta`, `__filename`, `require.main`으로 멈춥니다.
  - 파일을 바꾸는 함수는 `import fs = require("fs")`와 `require("fs")`를 거쳐도 위의 파일 작업 규칙으로 봅니다.
  - `for await (.. of process.stdin)`은 여기가 아니라 위의 비동기 코드로 표시합니다.
  - 남는 한계: `process.on("SIGINT", ..)`은 표시하지 않습니다. 이름으로 넘긴 함수(`run({ onError: report })`)가 받은 오류를 찍는 것은 찾지 못합니다. `.catch(report)`, `.then(.., report)`, `.on("error", report)`는 찾습니다.
- `console.log`가 문자열 하나가 아닌 것을 찍는 자리(issue #268): `console.log(a, b)`, 객체, 배열, 숫자, `undefined`를 Node의 `util.inspect`와 같은 모양으로 찍습니다. `info`, `debug`, `error`, `warn`도 같습니다.
  - Rust 구조체에는 키를 만든 순서, 클래스 이름, 없는 키와 `undefined`인 키의 차이가 없습니다. 그래서 프런트엔드(`print_values.mjs`)가 찍는 값마다 모양을 정해 IR `prints`에 적고, 프롬프트는 그 줄이 있는 함수에만 모양을 알려 줍니다. 예: `` `task` as `Task { id: number, note?: string }` ``
    - 키 순서는 프로그램의 객체 리터럴에서 읽습니다. 클래스는 부모의 필드, 생성자 매개변수로 만든 필드, 선언한 필드 순서입니다. `?`는 값이 없으면 키도 찍지 않는다는 뜻입니다.
    - `JSON.parse`로 읽은 값은 `any`로 적고, 크레이트가 담은 `serde_json::Value`를 그대로 찍습니다.
    - 모양이 같은 값은 묶어서 한 번만 적습니다(`` `other`, `todo` as `Todo { .. }` ``). 함수 하나가 찍는 값과 모양의 글이 모두 2만 자를 넘으면 멈춥니다.
    - 이런 출력이 없는 프로그램의 프롬프트에는 `js::Shown`과 `js::format_log`도 나오지 않습니다.
  - 모양은 확실할 때만 알려 줍니다. 확실한 것은 다음뿐입니다.
    - 문자열, 숫자, 불리언, `null`, `undefined`, 프로그램이 만든 `Date`와 이들의 배열
    - 객체와 그 배열: 그 타입으로 들어오는 값이 모두 프로그램 안의 객체 리터럴이고, 리터럴들의 키 순서가 같고, `...x`는 모든 필드가 필수인 타입만 펼친 것. 선택 키가 있으면 어디서도 그 키에 `undefined`일 수 있는 값을 넣지 않고, 나중에 대입하지도 않을 때만입니다.
    - 클래스: 모두 `new C()`로 만들고 하위 클래스가 없는 것. `Record<string, T>`는 `T`가 확실할 때
    - `JSON.parse(text)`가 준 `any`나 그 일부: 프로그램이 `any`인 값에 아무것도 넣지 않을 때
    - 경로, 파일 내용, `process.argv`, 오류의 `message`처럼 Node가 글이나 숫자로 주는 값. `fs.constants`는 `constants.F_OK`처럼 하나씩 찍을 때만 됩니다. 인코딩 없이 읽은 파일은 `readFileSync(path).toString()`처럼 글로 바꾼 것만 됩니다.
  - 나머지는 위의 `node_outside_v1`로 멈추고 이유를 이름에 적습니다. 예: `console.log of an object whose keys main.ts:7 writes in another order`
    - 출력에 `Map`이나 `Set`이 들어가면 멈춥니다. 그 밖의 라이브러리 객체, 함수, getter나 setter가 있는 객체 리터럴, `bigint`, 심볼, 정규식 결과, `import * as x`의 `x`, 자기와 같은 것을 담을 수 있는 객체, 객체 타입 둘 이상의 유니언도 같습니다.
    - 만든 곳을 다 볼 수 없는 타입: 어떤 값이 어느 타입으로 들어가는지는 `made_objects.mjs`가 대입, 인자, 반환, 배열과 `Map`에 넣기, 하위 클래스가 다시 쓴 메서드와 필드를 따라가며 봅니다. `any`, 타입 단언(`JSON.parse(text) as Task`), 부르는 쪽이 정하는 타입(`load<Task>(path)`), 타입 검사 함수(`x is Task`), 키가 더 많은 객체에서 온 값이 들어가면 멈춥니다.
    - 키: 리터럴마다 순서가 다르거나, 나중에 새 키를 넣거나(`t.note = note`), 지우거나(`delete t.note`), `Record`나 선택 키가 있는 타입을 펼친 것(`{ a: 1, ...r }`, `{ ...(due && { due }) }`)
    - `JSON.parse`의 결과: 프로그램이 `any`인 값에 키나 항목을 넣거나, `JSON.parse(text, reviver)`로 읽은 것. JSON에서 읽은 타입의 `Date`
    - 빈자리가 있을 수 있는 배열: `new Array(3)`, `delete xs[0]`, `xs.length = n`, 끝을 넘겨 쓸 수 있는 `xs[3] = 1`. `xs[xs.length] = v`, `i < xs.length`까지 도는 반복문의 `xs[i] = v`, `fill`로 만든 배열에 쓰는 것은 됩니다.
    - 어디서 왔는지 모르는 `any`, `unknown`과 타입 매개변수. `function log(x: unknown) { console.log(x); }`도 멈춥니다. `catch (e)`의 `e`와 오류만 받는 매개변수는 오류로 보지만, 다른 객체를 던지거나 넘기는 곳이 있으면 멈춥니다.
    - `Object.create`, `Object.defineProperty`, `Object.groupBy`, `Reflect`, `Proxy`가 있는 프로그램의 객체
  - 다른 출력 방법도 멈춥니다. `console.table`, `dir`, `group`, `count`, `assert`와 `util.inspect`, `util.format`, 첫 문자열의 `%s`·`%d` 같은 지시자, 함수로 넘긴 `console.log`(`xs.forEach(console.log)`. 문자열 하나만 받는 자리는 됩니다)
  - 남는 한계: TypeScript의 타입이 실제 값과 다른 것은 찾지 못합니다. 없는 자리를 읽은 `xs[9]`를 `string` 매개변수로 넘기면 실제로는 `undefined`인데 `string`으로 봅니다.
- 값 없이 선언만 한 이름(issue #265): `declare const`, `declare let`, `declare var`, `declare function`, `declare class`와 `declare global`, `.d.ts` 파일의 전역은 실행 환경이 값을 주는 이름이라 뼈대에 자리를 두지 않습니다.
  - 진입점에서 닿는 코드가 그 이름을 읽으면 `name declared without a value (<이름>)`로 표시하고 `convert`가 모델을 부르지 않고 멈춥니다(보고서 `declared_without_value`). 닿지 않는 함수에만 있으면 노트만 남깁니다. 선언만 하고 읽지 않으면 아무것도 적지 않습니다.
  - `process`와 `console`은 런타임에 있으므로 직접 선언했어도 멈추지 않고 Node의 것으로 봅니다. 타입은 적은 선언을 따릅니다(`declare const process: any`면 `process.argv`도 `any`).
  - `declare enum`과 `declare namespace`는 전처럼 `enum`, `namespace`로도 표시합니다. `declare type`과 `declare interface`는 다른 타입과 같습니다.
  - 남는 한계: 선언하지 않은 이름(`setTimeout`, `require`)은 여기서 멈추지 않습니다.
- 생성자가 없는 클래스의 `new()`는 필드 초기값이 모두 단순한 리터럴(`[]`, `new Map()`, 숫자, 문자열, `null`)이면 규칙이 씁니다.
- 모듈의 최상위 문장은 `pub fn module_init()`(사이에 그 자리에서 계산할 상수가 있으면 `module_init_2()`부터 이어짐)이고, `main`이 import 순서대로 부른 뒤 `process.exitCode`로 끝냅니다.
- 생성 크레이트 루트에는 `#![forbid(unsafe_code)]`가 있습니다.

### 런타임 `src/js.rs`

JavaScript와 같은 결과를 내야 하는 동작을 모은 고정 모듈입니다. 모든 생성 크레이트에 그대로 들어가고, rustport의 시험이 같은 파일을 검사합니다.

- 숫자: `number_to_string`(`String(n)`. 가장 짧은 표기 둘이 똑같이 가까우면 끝자리가 짝수인 쪽: `992800745259014.25` → `992800745259014.2`, issue #196), `to_fixed`, `parse_number`(`Number(s)`), `parse_int`, `parse_float`, `math_round`, `ordering`(비교 함수 결과를 `Ordering`으로), `to_int32`
- 서로게이트 쌍(issue #52): `slice`, `pad_start`/`pad_end`의 채움 글자, `json_parse`의 `\u` 이스케이프(`"\ud83d"`), `JSON.parse` 오류 문구의 앞뒤 10자가 서로게이트 쌍을 가르면 JavaScript는 짝 없는 서로게이트를 그대로 둡니다. Rust 문자열은 이것을 담을 수 없어 런타임은 그 자리를 U+FFFD로 바꿉니다.
  - 출력과 파일 쓰기는 Node와 같습니다. Node도 짝 없는 서로게이트를 stdout이나 파일에 쓸 때 U+FFFD(`ef bf bd`)로 씁니다. `JSON.parse` 오류도 잡을 수 있는 `SyntaxError` 그대로입니다. `runtime_js_node` 시험이 Node 26.12.1이 쓴 바이트와 대조합니다.
  - 한계(v1 범위 밖, 조용히 다를 수 있음): 잘린 값을 `JSON.stringify`로 쓰기(Node는 `"\ud83d"`), 잘린 값의 `charCodeAt`(Node는 `0xd83d`, 런타임은 `0xfffd`), 잘린 두 조각을 다시 붙인 값의 내용(Node는 원래 글자로 돌아오고, 런타임은 U+FFFD 두 개), 그 값끼리의 비교. `length`는 같습니다(U+FFFD도 UTF-16 한 단위). 이런 코드가 이모지를 가를 수 있는 입력을 받으면 결과가 다를 수 있습니다.
- 문자열: UTF-16 길이 `len`, `slice`, `pad_start`, `pad_end`, `trim` 계열, 문자열 비교 `compare_strings`
- `en-US` 로캘(issue #183): 답을 아는 것만 계산하고, 모르는 것은 "outside rustport v1" 문구를 stderr에 남기고 종료 코드 101로 멈춥니다. 프로그램의 `catch`로는 잡히지 않습니다.
  - `locale_compare(a, b)`, `locale_compare_with(a, b, numeric, sensitivity)`: ASCII, Latin-1, 한글 음절(`가`~`힣`)로 된 문자열을 비교합니다. 문자열 전체에서 글자를 먼저, 그다음 악센트를, 그다음 대소문자를 봅니다. 제어 문자는 없는 것으로 치고(탭과 줄바꿈은 공백), `æ`는 `ae`, `ß`는 `ss`, `½`은 `1⁄2`로 봅니다.
    - 다른 글자(`ā`, 결합 문자, 호환 자모 `ㄱ`, 한자, 이모지, `—`)가 있으면 멈춥니다. 두 문자열이 같으면 어떤 글자든 0입니다.
    - `numeric`에서는 254자리를 넘는 수와 `¹²³¼½¾`도 멈춥니다.
  - `to_locale_string(n)`, `to_locale_string_with(n, min, max)`: 세 자리마다 쉼표를 찍고, 출력되는 가장 짧은 십진수를 기준으로 반을 0에서 먼 쪽으로 올립니다. 그래서 `1.005`를 두 자리로 쓰면 `1.01`이고, `toFixed(2)`는 `1.00`입니다. 자릿수가 0~100 밖이거나 최소가 최대보다 크면 Node와 같은 `RangeError`입니다.
  - Node 24.24.0(ICU 78.3)의 출력 표 `src/skeleton/runtime_js_node/expected_locale.rs`와 대조합니다. 표는 `node_locale.mjs`가 만듭니다. 같은 스크립트로 만든 무작위 입력도 종류마다 300,000개씩 한 번 대조했습니다.
- JSON: `json_stringify`(들여쓰기, 필드 순서, `undefined` 생략, 숫자 표기, 정수 키 먼저), `json_quote`, `json_parse`(V8과 같은 오류 문구와 위치), `json_as`와 `json_as_declared`(읽은 값을 프로그램의 타입으로)
  - 타입이 붙은 읽기(issue #189): `JSON.parse(text) as Todo[]`에서 JavaScript는 선언에 없는 키도 그대로 들고 있다가 `JSON.stringify`로 다시 씁니다. 구조체는 선언한 필드만 담으므로, 그대로 옮기면 파일을 읽고 다시 쓸 때 그 키가 알림 없이 사라졌습니다. `js::json_as::<T>(value)`는 `T`를 만든 뒤 다시 JSON으로 바꿔 읽은 값과 비교하고, 다르면 프로그램을 끝냅니다. 비교하는 것은 키, 키 순서, 값입니다.
    - 문구는 `a JSON value does not fit its declared type (outside rustport v1): $[0].note would not be written back as it was read`처럼 처음 다른 자리를 알려 줍니다. 필드가 없거나 다른 타입의 값이 있으면 그 이유가 나옵니다(`missing field ...`). 잡을 수 있는 예외가 아니라 `panic`입니다(종료 코드 101).
    - 선언에 없는 키가 결과에 드러날 자리가 없는 타입은 `js::json_as_declared::<T>(value)`로 읽습니다. 선언에 없는 키와 키 순서를 따지지 않으므로, `package.json`에서 이름과 주소만 출력하는 프로그램은 다른 키가 있어도 멈추지 않습니다. 필드가 없거나 다른 타입의 값이면 똑같이 멈춥니다. 두 함수 모두 선택 필드(`note?: string`)의 `null`을 없는 값으로 읽지 않고 멈춥니다(타입에 `null`이 있으면 `None`으로 읽습니다).
    - 어느 쪽인지는 프런트엔드(`json_shapes.mjs`)가 TypeScript 타입으로 정합니다. 그 타입이나 그 안의 객체 타입의 값이 다음 자리에 닿을 수 있으면 `js::json_as`입니다: `JSON.stringify`와 `console.log`처럼 `any`나 `unknown`을 받는 자리, `Object.keys`, `Object.entries`, `Object.values`, `for..in`, `in`, `hasOwnProperty`(`Object.prototype.hasOwnProperty.call(..)` 포함), 타입에 없는 키로 꺼내기(`Record<string, string>`으로 바꾼 값의 `r.extra`, `const { [key]: v } = config` 포함), `throw`. 스프레드, 대입, 인자, 반환으로 다른 타입이 되는 것도 따라갑니다. 옮겨 간 타입에 필드가 더 있으면(`nick?: string`) 파일에 있던 그 이름의 키가 드러나므로 역시 `js::json_as`입니다. `{ ...item, total: 1 }`처럼 스프레드 뒤에 적어 덮어쓰는 필드는 드러나지 않는 것으로 봅니다.
    - 어떻게 쓰는지 타입으로 알 수 없으면 드러나는 것으로 봅니다(issue #222). 놓치면 키가 알림 없이 사라지고, 잘못 드러난다고 보면 문구를 남기고 멈추기 때문입니다. 라이브러리 함수를 거쳐 부르기(`Object.keys.call(null, cfg)`, `.apply`, `.bind`), 위에 적지 않은 `Object`의 함수(`Object.getOwnPropertyDescriptors`)와 `Reflect`, `Proxy`, `arguments[0]`, 선언하지 않은 `this`로 받기, 라이브러리의 선언에 없는 메서드가 해당합니다. 프로젝트 함수를 `f.call(..)`로 부르면 그 함수의 매개변수 타입으로 봅니다. 선언이 여러 개인 함수는 본문이 있는 선언의 타입으로도, 부모보다 넓은 타입을 받는 메서드(`put(x: unknown)`)는 그 타입으로도, 기본값이 있는 패턴(`const { server = {} } = cfg`)은 묶인 이름의 타입으로도 봅니다. `toJSON()`이 돌려주는 값은 그 객체를 `JSON.stringify`로 쓰는 자리에서 드러납니다.
    - 판정 단위는 값이 아니라 타입입니다. 같은 타입의 값이 한 곳에서라도 그런 자리에 닿으면 그 타입의 읽기는 모두 `js::json_as`입니다. 그런 자리에 타입 매개변수가 있거나 검사가 상한(단계 50만, 값 하나에 든 객체 타입 2,000개, 다른 타입과 견주는 깊이 100)을 넘으면 프로그램의 모든 타입이 `js::json_as`입니다. 타입 검사기가 말하는 타입만 보므로, `@ts-ignore`로 타입을 어긴 코드는 놓칠 수 있습니다.
    - 프런트엔드는 `JSON.parse`가 있는 프로그램에서 `any`나 `unknown` 값에 선언한 타입이 붙는 자리(`as T`, 타입을 적은 변수와 반환과 인자, `x is T`, 콜백 매개변수)를 IR `json_reads`에 적습니다. `Array.isArray`나 `typeof`로 검사해 `any[]`나 `object`가 된 값도 변수, 필드, 매개변수, 반환을 거슬러 올라가 `JSON.parse`에 닿으면 적습니다. 객체에 넣었다가 다시 꺼낸 값, 매개변수와 패턴의 기본값, 반환한 함수를 부른 결과, `Map`의 `set`과 `get`, `Object.assign(config, JSON.parse(..))`, 자기 자신을 담는 `Json` 타입, `new Map<string, Todo>(JSON.parse(..))`도 따라갑니다(issue #222). `JSON.parse`는 다른 이름으로 불러도(`const { parse } = JSON`, `JSON["parse"]`, `globalThis.JSON.parse`) 압니다. 값의 타입을 `unknown[]`처럼 배열로 적었고 그 값이 타입으로만 이어지면 따라가지 못합니다: 함수 타입이나 interface가 적은 반환(`const load: () => unknown[] = () => JSON.parse(text)`, `interface Source { read(): unknown[] }`), 콜백 매개변수(`(rows: unknown[]) => void`), `let rows: unknown[]`에 하는 `({ rows } = JSON.parse(text))`. 같은 자리를 `unknown`이나 `any`로 적은 것과 `unknown[]`를 돌려주는 보통 함수는 따라갑니다. 그 타입에 필드가 있는 객체나 타입 매개변수가 있으면 프로그램의 구조체, 판별 유니언, 문자열 유니언에 `serde::Deserialize`가 붙고, 프롬프트에 어느 함수를 쓰라는 한 줄이 들어갑니다. 두 가지가 다 있는 프로그램이면 그 줄이 `js::json_as_declared`로 읽을 타입의 이름을 적고, 나머지는 `js::json_as`입니다. 다른 프로그램의 뼈대와 프롬프트는 그대로입니다.
    - class, `Map`, `Set`, `Date`, 함수, [불리언이나 숫자로 구분하는 유니언](#불리언과-숫자-판별-필드)이 든 타입은 JSON에서 만들 수 없어 `Deserialize`가 붙지 않습니다. 그런 타입으로의 변환과, 필드를 하나씩 꺼내 객체를 만드는 코드는 모델이 씁니다. 응답이 두 함수 가운데 맞는 것을 실제로 불렀는지는 검사하지 않습니다.
  - 깊이 상한(issue #31): 배열과 객체는 `JSON_MAX_DEPTH`(5000)단까지 읽고, 더 깊으면 `RangeError: Maximum call stack size exceeded`를 돌려줍니다. 프로그램이 `catch`로 잡을 수 있는 오류입니다. 전에는 5만 단쯤에서 스택이 넘쳐 프로세스가 abort로 끝났습니다. Node 26.12.1은 100만 단도 읽으므로 이것은 알려진 차이입니다. 읽기, 출력(`json_stringify`, 들여쓰기 포함), 해제는 재귀입니다. 5000단에서 이 셋을 합쳐 release 빌드 스택 2~4 MiB를 써서, 생성 프로그램의 주 스레드(8 MiB)에 들어갑니다(서버에서 잰 값).
  - V8은 위치 10부터 문맥 앞에 `...`를 붙입니다. 위치 10은 앞이 잘리지 않는데도 붙습니다(issue #31, 위치 9·10·11을 Node 표와 대조).
- 객체: `Object`는 모양이 정해지지 않은 객체입니다. 전개 `{ ...p, start, end }`, 나중에 키를 더하거나 지우는 객체, 데이터에서 온 키가 해당합니다(issue #27).
  - 만들기: `from_value(&p)`(구조체는 필드 선언 순서, 건너뛴 `None` 필드는 뺌)
  - 바꾸기: `set`, `spread`, `delete`
  - 읽기: `get`, `has`, `keys`, `entries`
  - 순서는 JavaScript와 같습니다. 다시 넣은 키는 자리를 지키고, 새 키는 뒤에 붙고, 지웠다가 다시 넣은 키도 뒤에 붙고, 정수 키는 앞에 오름차순으로 옵니다.
  - interface와 객체 타입의 구조체는 필드를 적힌 순서로 출력합니다. JavaScript 객체는 키를 넣은 순서로 보여 주므로, 프런트엔드(`key_order.mjs`)가 필드를 프로그램이 객체를 만드는 순서로 놓습니다(issue #224). `interface Todo { id; title }`을 늘 `{ title, id }`로 만들면 구조체도 `title`, `id` 순서입니다.
    - 그 타입으로 쓰이는 객체 리터럴을 모두 봅니다. 타입 이름 없이 만들어 나중에 넣은 것(`const t = { title, id }; todos.push(t)`)과 함수의 결과도 들어갑니다. 타입을 적지 않은 함수, 배열, `let`, `const rows = []`가 리터럴을 둘 이상 담으면 하나하나 모두 봅니다. TypeScript는 키가 같은 리터럴들의 타입을 첫 리터럴의 것 하나로 합치므로, 타입만 보면 나머지의 순서를 놓칩니다. 스프레드는 펼친 객체가 만들어진 순서로 읽습니다. 자기 타입의 값을 펼친 리터럴(`{ ...todo, due }`)에서는 앞에 쓴 키가 맨 앞, 처음 넣는 키가 맨 뒤입니다. 어느 리터럴에도 없는 선택 필드는 순서를 정하지 않고 선언 순서를 따릅니다.
    - 선언 순서를 바꾸는 것은 늘 있는 키의 자리를 리터럴이 모두 보여 주고 리터럴끼리 어긋나지 않을 때뿐입니다. 하나라도 모르면 선언 순서로 둡니다: 만드는 리터럴을 찾지 못한 값의 스프레드(`Omit`, `Pick`, `Record`, 교차 타입, `const { id, ...rest }`의 `rest`, class)에서 자리를 모르는 키가 둘 이상 오는 것, 어떤 키가 들었는지 모르는 값(`object`, `Record<string, T>`, 타입 매개변수)의 스프레드 뒤에 쓴 키, 이름을 계산하는 키(`{ [name]: value }`), 조건마다 순서가 다른 스프레드, 서로 다른 리터럴이 맨 뒤에 붙이는 키(`{ ...todo, due }`와 `{ ...todo, tags }`), 만드는 리터럴을 찾지 못한 값(`any`, class, `rest`)이 그 타입으로 들어오는 것, `Object.assign`과 `delete`의 대상. `JSON.parse`로 읽은 값은 `js::json_as`가 키 순서를 검사하므로 예외입니다.
    - 함수의 인자와 결과, class의 메서드와 필드, `Set`이나 `Map`처럼 다른 이름의 제네릭 타입이 담은 값도 따라갑니다. 다른 이름의 타입(`Readonly<T>`, `Pick<T, K>` 포함)에서 온 값은 그 타입을 만드는 리터럴까지 따라갑니다. `any`나 class에서 온 값처럼 만드는 리터럴을 찾지 못하면 선언 순서로 두고 알립니다. 그 값이 `Record<string, Todo>`에 들어가면 안에 담긴 `Todo`도 같습니다. 값의 타입에 없는 키를 가진 타입으로 바꿔 쓰면(`base as Derived`) 그 키 아래의 값도 만드는 리터럴을 모르는 것으로 봅니다. 인덱스 시그니처가 있는 타입의 값을 `{ first: Todo }`로 쓰는 것, 직접 만든 `[Symbol.iterator]`, 이미 있는 변수로 도는 `for (todo of todos)`는 따라갑니다. 그래도 놓치는 길이 있습니다(`yield*`, 펼쳐서 이어 붙인 배열, 결과 타입을 부르는 쪽이 정하는 `load<Todo>(path)` 등). 그래서 타입 이름 없이 쓴 리터럴 가운데 그 타입에 들어맞고 순서가 다른 것이 있는지도 봅니다. 있으면 그 값이 실제로 그 타입으로 쓰이는지 모르므로 옮기지 않고 알립니다. `JSON.stringify({ id, title })`나 `console.log({ id, title })`에 바로 넘긴 리터럴, 다른 이름의 타입으로 쓴 리터럴, import로 이어지지 않은 파일의 리터럴은 세지 않습니다.
    - 스프레드는 리터럴 100개까지 따라갑니다. 견주는 일이 한 프로그램에서 100만 번(제네릭 타입 하나의 인스턴스끼리는 5,000번)을 넘으면, 그 뒤에 보는 타입은 선언 순서로 둡니다. 이때는 알림이 빠질 수 있습니다.
    - 키가 드러날 자리(위 `js::json_as`의 기준)를 찾지 못한 타입은 선언 순서 그대로입니다. 결과에 차이가 보이지 않는 타입의 뼈대를 바꾸지 않기 위해서입니다.
    - 리터럴마다 순서가 다르거나, 리터럴에 없는 키를 나중에 대입해(`t.due = day`, `t["due"] ??= day`, 구조 분해 대입) 맨 뒤에 붙거나, 자리를 모르는 키나 값이 있으면 순서를 짐작하지 않습니다. 선언 순서로 두고 보고서의 `frontend_notes`에 타입 이름과 그렇게 본 자리를 하나나 둘 적습니다. 함수가 아닌 필드가 둘보다 적은 타입은 JSON에 순서 차이가 없으므로, 순서가 다른 리터럴이 있을 때만 알립니다. 이런 프로그램은 JSON과 `console.log`의 키 순서가 원본과 다를 수 있습니다. 나중에 대입하는 키가 하나이고 선언에서도 리터럴의 키들보다 뒤에 있으면 선언 순서가 맞으므로 알리지 않습니다.
    - 한계: 판별 유니언은 Rust의 enum이 구분 필드(`kind`)를 언제나 맨 앞에 씁니다. 원본이 다른 자리에 넣으면(`{ id, kind: "a" }`) 순서가 달라지고, 역시 `frontend_notes`에 적습니다.
    - 순서는 타입마다 하나입니다. `js::json_as`는 이 순서와 다른 파일에서 멈추므로, 사람이 선언 순서로 쓴 입력 파일을 프로그램이 만드는 순서와 섞어 읽는 프로그램은 멈출 수 있습니다. 예를 들어 `interface Config { host; port; debug }`의 기본값을 `{ debug, host, port }`로 만들고 설정 파일도 `JSON.parse(text) as Config`로 읽으면, `host`부터 쓴 파일에서 종료 코드 101로 끝납니다. 필드 순서 하나로 둘 다 맞출 수는 없어서, 틀린 순서를 조용히 쓰는 대신 멈춥니다.
    - 알림 없이 선언 순서로 남아 원본과 다를 수 있는 것: 순서를 보여 주는 리터럴이 없는 타입(class나 `rest`에서만 만든 값), `Object.assign`과 `delete` 뒤에 넣은 키, 선언이 프로그램에 없는 타입(`type Short = Pick<Task, "title" | "priority">`)의 구조체.
  - 프롬프트는 모양이 정해지지 않은 객체를 구조체로 두지 말고 `Object`를 쓰라고 안내합니다.
  - 담지 못하는 것(issue #31, 문서와 프롬프트에 적음): `undefined` 값과 배열·문자열 전개입니다.
    - `undefined` 값: `set(k, &None)`은 `null`이 되어 출력에 나옵니다. JavaScript는 `undefined` 키를 `JSON.stringify`에서 뺍니다. 그래서 키를 넣지 않아야 하는데, 그러면 `keys`에도 없습니다.
    - 배열·문자열 전개: JavaScript는 `{ ..."ab" }`를 `{"0":"a","1":"b"}`로 만들지만 `spread`는 객체만 받습니다. 그런 곳은 인덱스마다 `set`합니다.
- 날짜(UTC): `Date::from_ms`(`new Date(ms)`, TimeClip), `get_time`, `get_utc_full_year`/`month`/`date`/`day`/`hours`/`minutes`/`seconds`/`milliseconds`, `to_iso_string`(`+010000`, `-000001` 형식, 잘못된 날짜는 `RangeError: Invalid time value`), `date_utc`(`Date.UTC`, 인자 7개, 0~99년은 1900년대, ±8.64e15 ms 밖이면 `NaN`). Node 26.12.1의 출력 표와 대조합니다.
  - `date_parse`(`Date.parse(text)`, `new Date(text)`, issue #183): V8의 날짜 읽기를 그대로 옮긴 것이라, ISO 형식과 옛 형식(`Fri, 05 Jan 2024 10:00:00 GMT`)에서 날짜로 읽는 글자와 읽지 않는 글자가 같습니다. 읽지 못하는 글자는 `NaN`입니다. 시간대가 없는 글자(`2024-01-05T10:00`, `Jan 5 2024`, `2024/01/05`)는 지역 시각이 필요하므로 "outside rustport v1" 문구로 멈춥니다. 날짜만 있는 ISO 글자(`2024-01-05`)는 UTC입니다. 위의 Node 24.24.0 표와 대조합니다.
  - `date_parse`와 위 `en-US` 함수 넷은 프롬프트에 보이는 TypeScript가 그 호출을 쓸 때만 런타임 개요에 나옵니다. 다른 프로그램의 프롬프트는 바뀌지 않습니다.
- 경로(issue #266): `path_join`, `path_resolve`, `path_relative`, `path_normalize`, `path_dirname`, `path_basename`, `path_basename_without`(확장자 인자), `path_extname`, `path_is_absolute`, `path_parse`, `path_format`은 `node:path`와 같은 결과를 냅니다. `std::path::Path::join`은 `..`을 정리하지 않고, 둘째 인자가 `/`로 시작하면 앞을 버려서 결과가 다릅니다.
  - `cwd`는 `process.cwd()`, `homedir`은 `os.homedir()`입니다. 케이스는 원본과 변환한 프로그램을 서로 다른 임시 폴더에서 돌리므로, 작업 폴더의 절대 경로를 찍는 케이스는 비교에서 늘 다르다고 나옵니다.
  - 이 함수들의 설명은 쓰는 프로그램의 프롬프트에만 들어갑니다. `path`를 불러오는 파일이 하나라도 있거나 소스에 `cwd`, `homedir`이라는 글자가 있으면 넣습니다.
  - Node 24.14.0의 출력 표 `src/skeleton/runtime_js_node/expected_path.rs`와 대조합니다. 표는 `node_path.mjs`가 만듭니다.
- 출력하는 값(issue #268): `format_log(&[Shown])`은 `console.log(a, b, ..)`가 찍는 글을 줄바꿈 없이 줍니다. 값은 `Shown::from(x)`, `Shown::array(..)`, `Shown::object(..)`, `Shown::class("Task", ..)`, `Shown::undefined()`, `Shown::null()`로 만듭니다.
  - Node와 같게 하는 것: 안에 든 문자열의 따옴표와 이스케이프, `-0`, 72자에서 줄바꿈, 7개부터의 배열 열 맞춤, 100개까지만 찍는 배열, 세 단계보다 깊은 `[Object]`와 `[Array]`
  - 첫 문자열에 `%s` 같은 지시자가 있거나, 안에 든 문자열이 10,000자를 넘거나, 열을 맞출 배열에 너비를 모르는 글자(타이 문자, 아랍 문자 등)가 있으면 위의 로캘 함수처럼 종료 코드 101로 멈춥니다.
  - Node 24.14.0의 출력 표 `src/skeleton/runtime_js_node/expected_log.rs`와 대조합니다. 표는 `node_log.mjs`가 만듭니다.
- 프로세스: `argv`, `stdout_write`, `stderr_write`, `console_log`, `console_error`, `set_exit_code`, `exit_code`, `exit`
- 파일: 읽기는 `read_file_utf8`, `read_stdin_utf8`, `exists`입니다. 파일을 바꾸는 함수는 이름이 `rt_`로 시작합니다: `rt_write_file(path, data, mode)`(`writeFileSync`), `rt_append_file(path, data, mode)`(`appendFileSync`), `rt_mkdir(path, recursive, mode)`(`mkdirSync`, `{ recursive: true }`). `mode`는 원본의 `{ mode: 0o600 }`(또는 `mkdirSync(p, 0o700)`의 숫자)를 `Some(0o600)`으로 옮긴 것이고, 원본에 없으면 `None`(Node 기본값 0o666, 0o777)입니다. Node처럼 umask가 적용되고, 이미 있는 파일은 권한을 그대로 두며, `recursive`면 새로 만든 폴더 모두가 그 권한을 받습니다(Node 26.12.1에서 확인, issue #21). 오류 문구는 Node 26의 실제 출력과 같습니다(`EEXIST: file already exists, mkdir 'd'`, `ENOTDIR: not a directory, open 'f/a.txt'`). `recursive`일 때 Node가 돌려주는 값(처음 만든 폴더)은 v1 범위 밖입니다.

## 채우기와 응답 검사

- 요청은 모듈마다 하나입니다. 프롬프트에는 뼈대 전체(타입과 시그니처, 본문 생략), 런타임 개요, 그 모듈의 원문(TypeScript나 Python), 채울 함수 목록이 들어갑니다. 시스템 프롬프트와 런타임은 언어마다 다릅니다(Python은 [convert-python.md](convert-python.md)의 "채우기"). 원문과 프롬프트는 `claude`의 stdin으로 가고, 시스템 프롬프트에는 고정 규칙만 들어갑니다(인자는 같은 계정의 다른 프로세스가 볼 수 있음).
- 프롬프트에는 환경 변수, 홈 경로, 자격 정보를 넣지 않습니다. 컴파일 오류는 `src/` 안 위치만 남기고 표준 라이브러리 경로는 뺍니다. 케이스 차이에서는 홈 폴더 경로를 `~`로 바꿉니다.
- 응답의 Rust 코드 블록을 `syn`으로 읽고, 함수마다 다음을 검사합니다. 걸리면 그 함수만 받지 않고 이유와 함께 다시 묻습니다.
  - 규칙이 정한 시그니처와 토큰 단위로 같아야 합니다(받는 값, 매개변수 이름과 타입, 반환 타입). 경로는 마지막 이름만 비교합니다(`crate::cli::SortKey`와 들여온 `SortKey`, `regex::Regex`와 `Regex`는 같은 타입). 비교 전에 매개변수 바인딩과 값으로 받는 `self`의 `mut`, 마지막 매개변수 뒤 쉼표를 지우고, `impl` 안에서는 `Self`를 그 타입 이름으로 바꿉니다. 거절할 때는 뼈대의 시그니처와 응답의 시그니처를 함께 보여 줍니다. `pub`이 빠졌으면 붙입니다.
  - `use` 줄은 이름 하나씩으로 나누고, 모듈에 이미 있는 이름(뼈대의 import, 모듈의 타입과 함수)을 들여오는 줄은 뺍니다.
  - `unsafe`, `extern`을 쓰지 않습니다.
  - 경로의 첫 이름이 `std`, `core`, `alloc`, 허용 크레이트(`indexmap`, `regex`, `serde`, `serde_json`, `clap`), 이 크레이트의 모듈, `use`로 들여온 이름, 기본 타입이 아니면 거절합니다.
  - `std::process`는 종료(`exit`, `abort`, `ExitCode`)만 됩니다(Python은 종료도 런타임으로만 하므로 `std::process`를 쓸 수 없습니다). `process` 뒤의 경로 이름으로 판단하므로, 모듈을 다른 이름으로 들여오는 것(`use std::process as p;`, `use std::process::{self as P};`)도 거절합니다. `use` 규칙은 파일 맨 위의 `use` 줄뿐 아니라 함수 본문과 `impl` 안의 `use`에도 똑같이 적용합니다(대문자 별칭은 모르는 모듈 검사에 걸리지 않기 때문입니다). `r#process`도 `process`로 읽습니다. `std::net`과 소켓 타입은 안 됩니다.
  - 매크로 정의(`macro_rules!`, `macro`)는 어디에 있든 거절합니다. 매크로는 인자로 경로를 조립할 수 있어서(`std::$m::$c`와 `start!(process, Command)`) 위 경로 검사를 피할 수 있기 때문입니다. 빌드 전 크레이트 검사도 `std::`, `core::`, `alloc::` 뒤에 매크로 변수가 오는 경로와, 매크로 인자로 넘긴 `process`를 거절합니다.
  - 매크로 호출 인자에 `::`나 `as` 없이 쓴 `process`(`println!("{}", process(x))` 포함)는 응답 검사가 그 함수만 거절하고 다시 묻습니다. 크레이트 검사도 같은 규칙(`crate_check::opens_macro`, `bare_process`를 함께 씀)으로 거절하는데, 거기서 걸리면 변환 전체가 멈추기 때문입니다. 모델에는 값을 먼저 변수에 담거나 이름을 바꾸라고 알립니다.
  - 본문에 `todo!`나 `unimplemented!`가 있으면 받지 않습니다. 옮기지 않은 함수가 LLM이 쓴 함수로 세어지지 않게 하기 위해서입니다.
  - 파일 시스템: 모델이 쓴 코드(함수 본문과 도우미 항목)는 원본이 파일을 바꾸든 안 바꾸든 `fs` 모듈을 어떤 형태로도 쓸 수 없습니다. 경로나 `use`에 `fs`라는 모듈 이름이 나오면 그 함수를 거절합니다. `fs`를 거치는 읽기도 포함합니다. `std::fs::write`, `use std::fs::File`, `use std::fs::{write as w}`, `use std::fs as F`, `use std::fs::*`, `type F = std::fs::File`, `<std::fs::File>::create`, `std::fs::DirBuilder`, `impl Tr for std::fs::File`, `use std::{fs}`, `use std::{self as s}` 뒤의 `s::fs`, `::std::fs`, `std::r#fs`, `std::os::unix::fs`, 매크로 인자 안의 `std::fs::read`가 모두 여기에 걸립니다. 파일을 바꾸는 일은 런타임으로만 합니다(TypeScript는 위 "런타임"의 파일 함수이고 Python은 [convert-python.md](convert-python.md)에 있습니다). 거절 문구가 이 런타임 함수들을 알려 줍니다. `fs`라는 이름 없이 읽는 길(`std::path::Path::new(p).metadata()`, `.read_dir()`)은 파일을 바꾸지 않으므로 막지 않습니다.
    - 이전에는 원본이 파일을 쓰지 않는 함수에서 쓰기 항목의 이름(`fs::write`, `File::create`, `OpenOptions`, `remove_file` 등)과 그 이름을 바꾸는 형태를 막았습니다. 그런데 리뷰마다 목록에 없는 우회(`use` 별칭, `type` 별칭, `DirBuilder`, `File`에 구현한 트레이트 안의 `Self::create`)가 나왔습니다(issue #17). 이제 쓰기 검사는 런타임의 쓰기 API만 보면 됩니다.
    - 프로젝트의 모듈, 함수, 메서드(TypeScript 메서드 포함), 상수, import, 필드, 매개변수 이름 `fs`는 `fs_`가 됩니다(`process`와 같은 이유입니다). 모듈 이름 `fs`는 쓰지 않습니다. 경로에 나오지 않는 변수 이름 `fs`(`let fs`)는 해당하지 않습니다.
  - 원본 함수가 파일을 바꾸지 않으면 그 언어 런타임의 파일을 바꾸는 함수 이름을 어디에 나오든 거절합니다. TypeScript는 프런트엔드가 구문 트리에서 기록한 `writeFileSync`/`appendFileSync`/`mkdirSync` 호출(`file_modes`)이 하나라도 있으면 파일을 바꾸는 함수입니다(issue #47). 같은 이름의 프로젝트 메서드(`disk.writeFileSync(..)`), 주석, 문자열은 소스에 글자가 있어도 쓰기를 허용하지 않습니다. 다른 파일 변경은 모두 v1 밖이라 모델을 부르기 전에 멈추므로 이 기록이 전부입니다. Python은 소스의 쓰기 호출 글자로 정합니다(`docs/convert-python.md`). 목록은 언어별입니다(`RUNTIME_JS_WRITES`: `rt_write_file`, `rt_append_file`, `rt_mkdir`, `RUNTIME_PY_WRITES`: `rt_open_write`, `rt_write_text`, `rt_mkdir`). 경로, 이름을 바꾼 `use`(`use crate::js::rt_write_file as w`), `use crate::js::*` 뒤의 호출, 값으로 쓴 함수(`let f = js::rt_append_file;`), 메서드 호출, 다른 이름이나 연관 타입을 거친 호출이 모두 이 이름을 지나므로 걸립니다.
    - 이 이름들은 읽기 API와 다르고, 프로젝트 이름과 겹치지 않습니다. `names::value`가 `rt_`로 시작하는 프로젝트 이름에 `_`를 붙입니다(`rt_mkdir`는 `rt_mkdir_`). TypeScript와 Python의 모듈에 있는 함수와 상수는 앞에 `n_`을 붙입니다(`rtMkdir`는 `n_rt_mkdir`). 부분 변환의 core 검사가 `rt_`로 시작하는 이름을 모두 거절하기 때문입니다. 런타임에서 파일을 열어 쓰거나, 만들거나, 지우거나, 옮기는 함수는 모두 `rt_` 이름이고 목록에 있다는 것을 시험(`runtime_functions_that_change_files_are_the_listed_rt_names`)이 런타임 소스를 읽어 확인합니다.
    - 이전에는 Python `open`의 모드 인자로 쓰기인지를 가렸고, 그래서 타입에 다른 이름을 붙이는 길(연관 타입 `<() as H>::T::open`, PR #18 리뷰)이 남았습니다. 또 쓰기 이름 목록을 두 언어가 함께 써서 Python 도우미 `write_file`과 TypeScript 메서드 `writeText`가 거짓으로 거절됐습니다(issue #19).
  - v1에서 옮기지 못하는 파일 작업: 런타임에 없는 파일 변경(지우기, 이름 바꾸기, 복사 등)은 프런트엔드가 `unsupported`에 `file operation outside the v1 range (<이름>)`으로 남기고, `convert`는 모델을 부르지 않고 멈춥니다(보고서 `stopped`, `file_operations_outside_v1`, 종료 코드 1). 모델은 `std::fs`를 쓸 수 없으니 이런 함수는 어차피 채워지지 않고 호출만 쓰기 때문입니다. `--skeleton-only`는 그대로 뼈대를 씁니다. TypeScript에서는 `node:fs`(또는 `fs`)에서 가져온 `unlinkSync`/`unlink`, `rmSync`/`rm`, `rmdirSync`/`rmdir`, `renameSync`/`rename`, `copyFileSync`/`copyFile`, `cpSync`/`cp`, `truncateSync`/`truncate`, `symlinkSync`/`symlink`, `linkSync`/`link`, `chmodSync`/`chmod`, `utimesSync`/`utimes`, `mkdtempSync`/`mkdtemp`, `createWriteStream`, `writeSync`, 콜백형 `writeFile`, `appendFile`, `mkdir`, 그리고 `openSync`/`open`(열린 파일 번호), 마스크를 바꾸는 `umask(mask)`(뒤에 만드는 모든 파일의 권한을 바꾸는 프로세스 상태; 런타임은 호출마다 `mode`를 받습니다)입니다. `umask`는 전역 `process.umask`, `node:process`의 기본·네임스페이스 import(`proc.umask`), 이름 import(`import { umask } from "node:process"`), 구조 분해(`const { umask } = process`)를 모두 봅니다. `process`를 담은 지역 이름(`const p = process; p.umask(..)`), 요소 접근(`process["umask"](..)`), `globalThis.process`도 봅니다(issue #31). 인자 없는 `umask()`는 읽기만 하므로 멈추지 않습니다(issue #29). 부르지 않고 값으로 꺼낸 `umask`(`const u = process.umask`, `[umask, process["umask"]]`)는 나중에 무엇으로 불릴지 알 수 없어 v1 밖으로 표시합니다(issue #35). `writeSync(1, s)`, `writeSync(2, s)`, `writeSync(process.stdout.fd, s)`, `writeSync(process.stderr.fd, s)`는 표준 출력과 오류에 쓰는 것이라 파일 작업으로 세지 않고, 모델이 `js::stdout_write`/`js::stderr_write`로 옮깁니다(issue #21). 그래서 `writeSync`만 쓰는 함수는 파일을 바꾸는 함수가 아니고, 그 자리의 응답은 `rt_` 함수를 쓸 수 없습니다(issue #29).
  - 권한 비트(issue #71). 응답 검사는 권한 인자를 어떻게 썼는지 읽지 않습니다. issue #29부터 PR #70까지 인자의 모양(이름, 리터럴, 연산자, 다시 묶기, 사슬)을 검사했지만, 리뷰마다 같은 종류의 빈틈(별칭, 연관 상수, `&mut`로 바꾸기, 호출하는 쪽의 값)과 맞는 답의 거짓 거절(TypeScript `Option<f64>`, Python 기본값)이 나와서 구조를 바꿨습니다. 대신 두 가지가 값을 봅니다.
    - 런타임 상한: 프런트엔드가 기록마다 그 호출이 줄 수 있는 비트의 최대(`bound`)를 적습니다(아래). 규칙이 파일과 폴더로 나눠 기록의 상한을 합치고(`skeleton::mode_caps`), `src/main.rs`가 다른 코드보다 먼저 런타임에 넣고 봉인합니다(`js::seal_mode_caps(Some(0o644), Some(0o755));`, Python은 폴더만, Go는 `go::os::seal_mode_caps`). 런타임의 `rt_` 쓰기 함수는 시스템 호출 직전에 `mode & !상한 != 0`이면 오류를 돌려줍니다(`EACCES: permission bits 0777 are more than the original program gives (0644), open 'out.txt'`, Go는 `*PathError`, Python은 `PermissionError`). 그래서 응답이 어떤 식으로 값을 만들든 원본의 호출이 줄 수 없는 비트는 시스템에 가지 않습니다. 상한을 계산하지 못한 기록(아래의 "상한 없음")이 하나라도 있으면 그 종류에는 상한을 두지 않습니다. 원본이 만들지 않는 종류는 비트 0이 상한입니다. 봉인 함수는 `pub(crate)`라 프롬프트의 런타임 개요에 나오지 않습니다.
    - compare: 케이스마다 만든·바꾼 파일과 만든 폴더의 권한 비트를 원본과 비교합니다(`docs/samples.md`). 기본 권한으로 만든 파일도 여기서 드러나므로, 권한을 빠뜨린 응답은 케이스 수정에서 고칩니다.
    - 그래서 응답은 Rust 타입에 맞게 권한을 바꿔 써도 됩니다(`o.mode.map(|m| m as u32)`, `mode.unwrap_or(0o750) as u32`, `match`, `if let`).
    - 상한(`bound`): 기록의 값이 가질 수 있는 비트를 모두 더한 것입니다. 상한은 원본이 실제로 주는 비트보다 크거나 같아야 합니다. 작으면 맞게 옮긴 프로그램이 그 쓰기에서 실패하고, 모델은 그것을 고칠 수 없습니다. 그래서 일부만 아는 값은 더 작은 값이 아니라 "상한 없음"으로 넓힙니다.
      - TypeScript: 리터럴, 상수식, `| ^ & ?? ||`, 조건식(권한 없는 가지는 기본값), `mode`가 있는 객체 리터럴(펼침 포함), 모듈의 `const`·`let`(그 파일의 모든 대입 포함)을 따라갑니다. 매개변수, 멤버, 호출, 이름으로 넘긴 옵션 객체, `++`로 바꾸는 변수는 상한 없음입니다. 반복문의 변수(`for (const m of [0o755, 0o644])`, `for .. in`), `catch`의 변수, 선언이 둘 이상인 이름(`var m`을 다시 선언)도 상한 없음입니다(issue #72). 값 없는 선언으로 읽어 기본값 0o666을 주면 0755 파일보다 작기 때문입니다. 구조 분해 대입의 단축 속성(`({ mode } = o)`, `({ mode = 0o777 } = o)`, 중첩한 것)도 그 변수의 대입으로 셉니다(PR #74 리뷰). 권한을 주지 않으면 기본값(파일 0o666, 폴더 0o777)입니다.
      - Go: 상수와 변환, 지역 변수의 모든 대입(`&m`, `m++`, `range`가 있으면 상한 없음), 매개변수는 그 함수를 부르는 모든 호출의 인자(함수 값으로 쓰인 함수와 메서드는 상한 없음), `os.Create`는 0o666입니다. 패키지 변수는 어떤 코드도 바꾸지 않으면 초기값의 상한(초기값이 없으면 0)이고, 대입, `++`, `|=`, 주소 취하기, 포인터 메서드가 있거나 한 식으로 여러 변수를 정하면 상한 없음입니다(issue #72, PR #66의 쓰기 분류). 이름과 호출을 32단계까지 따라가고, 순환은 상한 없음입니다.
      - Python: 파일은 런타임이 늘 0o666으로 만들어 폴더(`x.mkdir(..)`)만 봅니다. 기본값 0o777, 리터럴, 한 번만 묶은 모듈 상수와 그 산술, `parents`가 참일 수 있으면 0o777을 더합니다. 모듈 상수는 그 이름을 다른 곳에서 묶지 않을 때만 씁니다. 대입, `global`, `del`, 매개변수, `except .. as`, `import .. as`, match 캡처, `def`·`class`가 묶기에 들어가고, `from m import *`가 있으면 모듈 상수가 없습니다(issue #72). 매개변수, 함수가 다시 묶는 상수, `**kwargs`는 상한 없음입니다.
      - 안전망(issue #72): `convert`는 봉인 전에 각 케이스에서 원본이 요청한 권한 비트(`expected/requested_modes.json`, umask 0으로 한 번 더 실행해 기록한 값)를 상한과 비교합니다. 원본이 만든 것(케이스 입력 파일은 뺌)에 상한 밖 비트가 있으면 그 종류의 상한을 없애고 계속합니다. 이때 화면의 `권한 상한` 줄과 보고서의 `mode_caps_widened`에 그 사실을 적습니다. 넓히기만 하므로 상한을 좁히지는 않습니다. Python은 폴더만, C는 상한이 없어 보지 않습니다.
        - 요청한 비트를 쓰는 이유(PR #74 리뷰): `modes.json`은 케이스 umask 0o022를 거친 값이라, 원본이 0o664나 0o775처럼 그룹·기타 쓰기 비트를 요청해도 기록에 남지 않습니다. 계산한 상한이 바로 그 비트만 모자라면 안전망이 넓히지 못하고, 맞는 답이 실행 중에 막힙니다.
        - 비교하는 비트는 `& 0o1777`(권한 비트와 sticky)입니다. umask 0에서는 이 비트가 원본의 요청만으로 정해집니다. setuid와 setgid는 뺍니다. 리눅스는 setgid 폴더 안에 만든 폴더에 요청과 상관없이 setgid를 붙이므로, 캐시 폴더가 setgid인 환경에서 그 비트를 세면 모든 폴더 상한이 풀립니다(지금은 케이스 폴더가 setgid를 지워 기록에 남지 않지만, 이전 기록을 위한 이중 장치로 둡니다, issue #79). 파일의 setgid는 커널이 지울 수도 있습니다. sticky는 커널이 붙이지 않고 런타임 상한 검사도 보는 비트라 넣었습니다.
        - 상한은 모든 언어에서 시스템에 가는 유닉스 비트입니다(sticky는 0o1000, issue #79). Go 프런트엔드의 `bound`는 Go의 `FileMode`(sticky는 `os.ModeSticky`, 1<<20)라, 규칙이 상한을 만들 때 Go의 `syscallMode`처럼 바꿉니다. 아래 9비트와 `os.ModeSetuid`·`os.ModeSetgid`·`os.ModeSticky`만 0o4000·0o2000·0o1000이 되고, 숫자로 쓴 0o1000은 Go처럼 아무 비트도 되지 않습니다. 그래서 `os.Mkdir(d, os.ModeSticky|0o755)`의 폴더 상한은 0o1755이고, 기록된 1755와 비교해도 풀리지 않습니다. 전에는 상한이 1<<20|0o755여서 기록의 0o1000이 상한 밖으로 보여 폴더 상한이 풀렸습니다(넓어지는 쪽이라 안전에는 문제가 없었습니다).
        - `requested_modes.json`이 없는 이전 기록은 `modes.json`으로 비교합니다(그룹·기타 쓰기 비트는 보지 못합니다). `record`로 다시 기록하면 생깁니다.
      - 세 프런트엔드 모두 같은 이름의 긴 사슬과 2000번 반복한 모양을 시간 시험으로 고정했습니다(`mode_bounds_read_in_seconds`, `folder_modes_record_the_most_bits_each_mkdir_can_give`).
    - 프런트엔드의 출처 기록(`mode`: `names`, `literals`, `parts`)은 아래처럼 그대로 적고, 지금은 "알 수 없음"을 멈추는 데와 호출 수를 세는 데만 씁니다.
    - TypeScript는 글자를 읽지 않습니다(issue #41). 프런트엔드가 타입 검사기로 `writeFileSync`/`appendFileSync`(세 번째 인자)와 `mkdirSync`(두 번째 인자) 호출마다 권한이 어디서 오는지 IR의 `file_modes`(호출, 줄, 옵션 인자 글자, `mode`)에 적습니다. 함수, 메서드, 생성자, 최상위 문장, 함수를 담은 모듈 상수(`export const saveKey = withLock((p, key) => writeFileSync(..))`, issue #43) 모두 적습니다. 구조 분해나 `const`로 꺼낸 fs 함수(`const { mkdirSync: mk } = fs; mk(..)`, `const w = fs.writeFileSync`)도 같은 호출로 봅니다(issue #43). 응답 검사는 이 기록과 비교합니다. 글자 규칙(issue #35, #37, #39)은 고칠 때마다 리뷰에서 빈틈이나 거짓 거절이 나와서 바꿨습니다.
      - 권한 없음(`mode: null`, 응답은 `None`이면 됨)은 권한이 없다는 것이 증명된 경우에만 적습니다(issue #43).
        - 옵션 인자가 없을 때, `undefined`/`null`일 때
        - 옵션 인자의 타입이 문자열일 때(인코딩). 조건으로 고른 `latin ? "latin1" : "utf8"`, `o.encoding ?? "utf8"`, 별칭 `enc: Encoding`, `BufferEncoding`과 그 별칭, 구조 분해로 받은 인코딩, `BufferEncoding`으로 캐스트한 값(`x as BufferEncoding`, 지역 변수의 초기값 캐스트 포함)이 여기 들어갑니다. `mkdirSync`는 문자열도 권한으로 읽습니다(`"700"`).
        - 옵션 인자가 선언한 속성에 `mode`가 없는 객체 타입일 때. `append ? { flag: "a" } : { flag: "w" }`, `deep ? { recursive: true } : undefined`, `{ flag: mode }`, 매개변수 `opts: { flag: string }`이 여기 들어갑니다. 아무 키나 받는 타입(`Record<string, number>`, `{ [k: string]: unknown }`)과 속성이 없는 `{}`는 `mode`를 담을 수 있어서 여기 들지 않고 값을 따라갑니다.
        - `mode` 없는 객체 리터럴, 그리고 그런 값에만 묶인 변수
        - 데이터 인자 안의 `JSON.stringify({ mode })`, 상태 변수 `let mode = 0`, `log({ mode })`는 옵션 인자가 아니어서 보지 않습니다.
      - 출처를 따라가지 못하면 권한 없음이 아니라 이름이나 "알 수 없음"으로 적습니다(issue #43).
        - 프로젝트 이름이 없는 식에 묶은 지역 변수(`const dirMode = +process.env.DIR_MODE!`)는 그 변수 이름을 요구합니다.
        - 환경 변수(`process.env.DIR_MODE`, `process.env["DIR_MODE"]`)는 그 이름을 요구합니다. 옵션 자리에 바로 쓴 `+process.env.DIR_MODE!`와 프로젝트 밖 호출 안의 `parseInt(process.env.DIR_MODE ?? "700", 8)`이 같게 `parts: ["DIR_MODE"]`입니다(issue #47). 응답은 그 값을 `dir_mode` 같은 이름으로 넘기면 됩니다.
        - 이름이 없는 식(`mkdirSync(dir, process.argv[3]!)`)과 따라갈 수 있는 깊이(16단계)를 넘은 식은 `from: ["unknown"]`에 `names`, `literals`, `parts`가 모두 비어 있습니다.
        - 옵션 객체 리터럴의 계산된 키(`{ [key]: 0o700 }`)와 `mode` 접근자(`get mode() { .. }`)도 "알 수 없음"입니다(issue #45).
        - 프로젝트 밖 함수의 호출(`parseInt(text, 8)`, `Number(text)`)은 그 함수 이름이 응답에 나올 수 없어서, 인자 안의 프로젝트 이름(`text`)을 `parts`로 적습니다. 그런 이름이 없으면 "알 수 없음"입니다. 프로젝트 함수의 호출(`makeOptions()`)은 지금처럼 그 이름을 받습니다(issue #45).
        - 복합 대입(`mode &= ~0o077`, `opts.mode ??= 0o700`)이 있는 변수는 `literals`와 `parts`를 비우고 이름만 받습니다.
      - 기록이 "알 수 없음"인 호출이 있으면 어떤 응답도 검사를 통과할 수 없으므로, 프런트엔드가 `unsupported`에 `file mode source unknown (<호출>)`을 남기고 `convert`는 모델을 부르지 않고 멈춥니다(보고서 `stopped`, `file_modes_unknown`, 종료 코드 1, issue #45). 응답 검사도 그런 기록은 계속 거절합니다(issue #43).
      - 호출은 프런트엔드가 구문 트리의 호출식으로 셉니다(issue #45). 주석, 문자열, 타입 주석은 호출이 아니어서 세지 않습니다. 이름이 `writeFileSync`/`appendFileSync`/`mkdirSync`이지만 `node:fs`의 것이 아닌 호출은 이렇게 나눕니다.
        - 프로젝트 함수의 호출은 fs가 아니어서 기록하지 않습니다. 프로젝트 함수는 호출 이름이 프로젝트 파일의 함수·메서드 선언으로 풀리는 경우(프로젝트 클래스의 메서드 `disk.writeFileSync(..)`, `this.store.mkdirSync(..)`, 매개변수 타입의 메서드 `deps: { writeFileSync(..): void }`)와, 그 밖의 이름(지역 변수, 구조 분해, 속성)이면 그 타입의 호출 시그니처가 모두 프로젝트 파일에 선언된 경우(지역 화살표 함수, `deps: { mkdirSync: (p: string) => void }`)입니다(issue #47).
        - 그 밖의 호출은 fs일 수 있습니다(`deps: any`의 `deps.writeFileSync(..)`, `const { writeFileSync } = deps`, `const writeFileSync = deps.writeFileSync`, `deps: { writeFileSync: any }`). 옵션을 먼저 따져, 권한 없음이 증명되면(옵션 없음, 인코딩, `mode` 없는 객체) `mode: null`로, 그렇지 않으면 "알 수 없음"으로 기록합니다(issue #47).
        - PR #44의 글자 세기 안전장치는 이 둘을 구분하지 못해 응답과 상관없이 함수를 거절했기 때문에 지웠습니다.
      - 프런트엔드가 따라가는 이름으로 부르지 않은 fs 쓰기 함수는 v1 밖(`file operation outside the v1 range`)으로 표시하고 멈춥니다(issue #45). 요소 접근(`fs["mkdirSync"](..)`), 쉼표 식(`(0, fs.mkdirSync)(..)`), 값으로 넘기거나 담기(`[writeFileSync]`, `{ mkdirSync }`, `let w = fs.writeFileSync`), 값의 선언 타입(`mk: typeof fs.mkdirSync`, 변수·속성도 같음)이 여기 들어갑니다. fs 모듈 자체를 값으로 쓰는 경우(`const f = fs`, 기본값 `io = fs`, `use(fs)`, `{ fs }`)와 프런트엔드가 따라가는 8단계보다 긴 `const` 별칭 사슬도 그 뒤의 호출을 따라갈 수 없어 v1 밖입니다(issue #47). 이름 import, 네임스페이스 멤버, `const` 별칭과 구조 분해(`const w = fs.writeFileSync`, `const { mkdirSync: mk } = fs`)는 그대로 호출로 기록합니다. 타입 계산(`type A = Parameters<typeof writeFileSync>[2]`)은 값을 만들지 않으므로 멈추지 않습니다(issue #47).
      - 같은 선언은 선언과 따라가는 방식마다 한 번만 따라가고 결과를 다시 씁니다. 이름마다 대입이 여러 번 있는 별칭 사슬에서 따라가는 횟수가 지수적으로 늘지 않게 하기 위해서입니다(issue #43). 멤버 식(`p.a`)이 가리키는 속성의 초기값도 같은 방식으로 한 번만 따라갑니다(issue #45). 단계마다 펼침(`...p.a`)이 여러 번 이어져도 지수적으로 늘지 않습니다.
      - 권한이 있으면 `names`, `literals`, `parts`를 적습니다. `names`는 하나만 넘기면 되는 이름이고, `literals`와 `parts`는 모두 넘겨야 하는 정수 리터럴과 이름입니다. 응답은 이름 하나를 넘기거나, 리터럴과 이름을 모두 넘기면 됩니다. 진법은 상관없고, `rt_` 호출 인자 안에 있어야 셉니다.
        - 리터럴 `{ mode: 0o600 }`, `mkdirSync(dir, 0o700)`: 그 값(`Some(0o600)`, `Some(384)`)을 넘기면 됩니다.
        - 지역 변수 `const dirMode = 0o700; mkdirSync(dir, dirMode)`: `Some(dir_mode)`나 `Some(0o700)`을 받습니다. `None`, `Some(0o755)`, `let dir_mode = 0o755`는 거절합니다.
        - 조건식 `secret ? { mode: 0o700 } : {}`, `const mode = secret ? 0o600 : 0o644`: 변수 이름(`opts`, `mode`)을 받습니다. 또는 각 분기의 리터럴과 조건의 이름을 모두 넘기면 됩니다(`if secret { Some(0o700) } else { None }`). 조건 없이 `Some(0o700)`만 넘기면 거절합니다.
        - 매개변수 `perm`, 멤버 `cfg.dirMode`(마지막 이름), 구조 분해 이름, 모듈 상수 `FILE_MODE`, 프런트엔드가 안을 볼 수 없는 호출 `makeOptions()`(호출 이름): 그 이름만 받습니다.
        - 나중 대입 `opts.mode = 0o700`: 옵션 변수 이름이나 그 값을 받습니다.
        - 다시 대입한 지역 변수 `let m = 0o600; if (secret) m = 0o400;`: 이름 `m`이나 두 값을 모두 받습니다.
        - 분기 안의 이름 `secret ? { mode: perm } : {}`: 그 이름과 조건의 이름을 함께 넘겨야 합니다(`if secret { Some(perm as u32) } else { None }`).
        - 지역 옵션 객체 `const opts = { mode }`, `{ encoding: "utf8", mode }`, `{ mode: fileMode }`: 옵션 변수 이름이나 안쪽 이름을 받습니다.
        - 옵션 상수를 통째로 넘기면(`const OPTS = { mode: 0o640 }`) 그 이름이나 값을 받습니다(issue #35).
      - 펼친 인자(`writeFileSync(...args)`, `writeFileSync(p, ...rest)`)는 옵션이 그 안에 있을 수 있어 "알 수 없음"입니다. 프로젝트 모듈이 넘겨주는 fs 함수(`export { writeFileSync as save } from "node:fs"`, 가져온 이름의 `export { appendFileSync as add }`, `export const makeDir = fs.mkdirSync`)는 가져와 부른 자리에서 기록합니다(issue #47).
      - 이 설계의 한계는 다음과 같습니다. TypeScript 권한 검사는 issue #47로 마무리했고, 아래는 남겨 둔 드문 형태입니다.
        - 응답이 리터럴과 이름을 넘기는지만 보고, 어느 분기에 넘기는지는 보지 않습니다. 그래서 조건 분기를 뒤바꾼 응답(`if secret { None } else { Some(0o700) }`)도 통과합니다.
        - 나중 대입과 다시 대입의 조건(`if (secret) opts.mode = 0o700`의 `secret`)은 보지 않습니다.
        - 분기나 식 안의 이름은 그 값으로 대신할 수 없습니다(`secret ? { mode: dirMode } : {}`는 `dir_mode`와 `secret`).
        - 응답이 원본과 다른 이름의 변수에 식을 담아 넘기면(`let m = if secret { Some(0o700) } else { None }; rt_mkdir(d, m)`) 거절합니다. 이름을 `Some(..)` 같은 식에 묶으면 그 값은 읽지 않습니다.
        - `Object.assign(opts, { mode })`로 넣은 권한은 보지 못합니다. `opts`가 `mode` 없는 객체 리터럴에만 묶여 있으면 권한 없음으로 적힙니다.
        - 선언한 속성에 `mode`가 없는 타입의 매개변수는 그 타입을 믿습니다. 호출하는 쪽이 더 넓은 객체를 변수로 넘기면 TypeScript는 막지 않지만, Rust 뼈대의 타입에도 `mode`가 없어 응답이 넘길 수 없기 때문입니다.
        - 구조적 타입으로 `mode`가 섞여 들어오는 경우(`const base = { recursive: true, mode: 0o700 }; const opts: { recursive: boolean } = base; mkdirSync(d, opts)`)도 선언한 타입을 믿어 권한 없음으로 적습니다(issue #45).
        - 프로젝트 함수로 판정한 호출(함수·메서드 선언, 또는 호출 시그니처가 모두 프로젝트에 있는 타입)은 그 안에서 fs를 부르는지 보지 않습니다. 그 함수 자신의 slot에서 따로 기록되기 때문입니다. 다만 프로젝트 타입으로 선언한 값에 런타임에 fs 함수를 넣어 부르는 경우(`deps: { writeFileSync(p: string, d: string): void }`에 `fs`를 넘김)는 호출하는 쪽에서 권한을 요구하지 않습니다. 넘기는 자리의 `fs` 값 사용은 v1 밖으로 멈춥니다.
        - 권한을 실제로 쓰는지는 보지 않습니다. 기록은 원본이 권한을 어디서 받는지이고, 응답이 그 이름이나 값을 `rt_` 호출 인자에 넣는지만 확인합니다. 이름을 넣고 다른 값을 묶는 응답(`let dir_mode = other(); Some(dir_mode)`)은 원본이 그 이름을 리터럴에 묶지 않은 한 통과합니다.
        - fs 쓰기 호출이 아닌 프로젝트 메서드만 있는 함수는 런타임의 쓰기 함수를 쓸 수 없습니다(issue #47). 원본이 주입받은 객체로만 파일을 쓰는 함수는 응답도 그 객체를 거쳐야 합니다.
  - Python에서 이 검사는 함수와 메서드뿐 아니라 모듈의 자기 코드 전체(상수의 값, 최상위 문장 `module_init`, `if __name__ == "__main__":`)를 거칩니다. 최상위는 문장 순서대로 읽어, `Path`로 대입한 이름을 경로로 알고 다른 값으로 다시 묶으면(대입, `for`/`with`/튜플 대상, `except` 이름, `import`, `def`) 잊습니다. 모듈이 `Path`로만 묶는 이름(`STALE = Path("ledger.lock")`)은 그 모듈의 함수에서도 경로로 봅니다(함수가 같은 이름을 지역으로 쓰지 않을 때). 함수 안에서도 `for`, `with`, 튜플 대상으로 다시 묶은 이름은 잊고, `p.iterdir()`/`glob()`/`rglob()`의 항목은 경로로 봅니다. `os.umask`, `os.open`, `open(.., opener=f)`(`opener=None`은 제외, 8번째 위치 인자도 같음)도 v1 밖입니다(issue #21). `os.mkdir`/`os.makedirs`는 런타임의 함수로 옮기고(issue #182), 런타임이 받지 않는 인자(`dir_fd`, `*`, `**`)가 있을 때만 v1 밖입니다. lambda의 매개변수, 컴프리헨션의 대상, 안쪽 함수의 매개변수는 그 안에서만 쓰는 이름이라, 바깥의 같은 이름이 경로여도 경로로 보지 않습니다. 그 범위를 나오면 바깥 이름은 다시 경로입니다(issue #29). 이 판단은 타입 표시보다 먼저 합니다. 그래서 `out: Path`로 표시한 매개변수, 지역, 모듈 상수도 컴프리헨션, lambda, `for`/`with` 대상으로 다시 묶이면 그 자리에서는 경로가 아닙니다(issue #31). 다만 대상 자체가 경로인 경우는 경로입니다(issue #35): `Path` 원소의 목록이나 집합을 도는 대상(`for log in olds`, `olds: list[Path]`), 자기를 도는 대상(`for root in root.iterdir()`, 잊기 전에 물음), 그리고 `p: Path = ...`로 표시한 지역(앞에서 다른 값으로 묶였어도)입니다. `sorted(...)`, `list(...)`, `reversed(...)`, `tuple(...)`로 감싸 돌아도(`for q in sorted(out.iterdir())`) 같고, `for i, p in enumerate(paths)`의 `p`도 경로입니다(issue #37). 아직 경로로 보지 못하는 것: `zip`, `map`, `filter`로 돌기, 경로 목록을 담은 타입 표시 없는 변수(`files = sorted(d.iterdir())` 뒤 `for f in files`), 같은 이름의 프로젝트 함수(`sorted`를 직접 정의한 경우에도 내장 함수로 봄).
  - Unix 소켓 타입(`UnixStream`, `UnixListener`, `UnixDatagram`)도 네트워크처럼 거절합니다. 바인드하면 파일을 만들기 때문입니다.
  - 파일을 바꾸는 `rt_` 함수의 쓰임(issue #69). 권한 값은 런타임 상한과 compare가 보고(위의 issue #71), 여기서는 호출의 자리와 횟수를 봅니다.
    - `rt_` 쓰기 이름은 원본이 파일을 바꾸는 자리 함수 안에서만 씁니다. 보조 함수, 보조 타입, 보조 메서드는 쓸 수 없습니다(언어 공통).
    - 그 자리에서도 이름을 쓴 곳에서 바로 불러야 합니다. 함수 값으로 담거나(`let w = go::os::rt_write_file;`) 다른 이름으로 가져오면(`use go::os::rt_write_file as w;`) 호출이 안 보이므로 받지 않습니다.
    - 식으로 읽히지 않는 매크로 인자(`vec![x; n]` 같은 문법) 안에서는 `rt_` 쓰기를 부를 수 없고(`vec![rt_..(..); 3]`은 세 번 씁니다), 파일을 바꾸는 자리에서는 그 안에 `let`도 둘 수 없습니다(issue #71).
    - TypeScript, Go, Java는 한 실행 경로에서 부르는 횟수가 원본 호출의 기록 수 이하여야 합니다. `if`의 가지와 `match`의 팔은 큰 쪽만 세고, 반복문 안의 호출은 한 번으로 셉니다(기록도 한 번). TypeScript의 `writeFileSync`와 `appendFileSync`는 한 묶음입니다(`flag: "a"`인 `writeFileSync`는 `rt_append_file`). Java의 묶음은 [convert-java.md](convert-java.md)의 "응답 검사"에 있습니다.
    - 클로저, 중첩 함수, 본문 안 `impl`의 함수, 본문 안 트레이트의 기본 메서드(issue #71)에서 `rt_` 쓰기를 부르는 것은 원본의 그 함수가 쓰기를 함수 리터럴 안에서 할 때만 받습니다(PR #70 리뷰). 클로저는 몇 번이든 다시 부를 수 있어 위 횟수 규칙을 넘기 때문입니다. 프런트엔드가 기록마다 `in_function_literal`(Go `func(..) {..}`, TypeScript 화살표·함수 식, Java 람다·메서드 참조)을 적고, Python은 소스의 `lambda`나 안쪽 `def`로 판단합니다. C는 함수 리터럴이 없어 받지 않습니다. 매크로 인자도 식으로 읽어 그 안의 클로저를 봅니다.
  - 응답이 더하는 `impl` 블록(issue #69). 타입(참조와 괄호를 벗긴 것)은 경로 없는 이름 하나여야 합니다(`impl Drop for crate::report::Text` 거절). 트레이트 구현은 이 모듈의 뼈대 타입뿐 아니라 다른 모듈의 뼈대 타입(`use crate::report::Text;` 뒤의 `impl Drop for Text`)에도 받지 않습니다. 함수 본문, 클로저, 상수 블록, 매크로 인자 안의 `impl` 블록도 같은 이유로 경로 타입이나 뼈대 타입이면 받지 않습니다. 본문 안에서 선언한 지역 타입의 블록은 받습니다. 뼈대 타입을 다른 이름으로 부르는 `type` 별칭(`type Tx = crate::report::Text;`)과 `use .. as`(`use crate::report::Text as Tx;`)도 받지 않습니다. 그 이름의 `impl` 블록이 뼈대 타입의 것으로 보이지 않기 때문입니다(PR #70 리뷰).
  - C, Go, Java의 표준 출력 검사는 `use`로 출력 매크로 이름을 가져오는 것(`use std::println as say;`)과 `std`, `core`, `alloc`을 다른 이름으로 가져오는 것(`use std as s;`)도 받지 않습니다. Go 런타임 매크로로 보는 것은 `go::println!`처럼 경로가 `go`에서 끝나는 것뿐입니다(issue #69).
  - 응답 읽기는 모듈마다 자리 표를 한 번 만들어 항목을 찾고, 줄 시작 위치 표로 원문을 자릅니다. 항목 수에 선형입니다(issue #69, `an_answer_reads_in_time_linear_in_its_items`).
  - 규칙이 쓴 함수, 이번에 묻지 않은 함수, `mod`, `extern crate`, `static mut`, 뼈대 타입의 트레이트 구현은 받지 않습니다. 보조 함수, 보조 타입, 상수, 뼈대 타입에 더하는 메서드, `use`는 같은 검사를 거쳐 받습니다. 다만 모듈에 이미 있는 이름(뼈대의 리터럴 상수 `pub const LIMIT: f64`, 타입 별칭 `pub type Pair = (...)`, 타입, 함수, import)으로 쓴 보조 항목은 다시 묻지 않고 빼고 `notes`에 남깁니다. 두 번째 정의는 이름 충돌(E0428)이 되는데, 모델은 뼈대를 고칠 수 없어서 같은 컴파일 수정 요청만 되풀이되기 때문입니다.
- 빌드 전에는 크레이트 전체를 `docs/sandbox.md`의 신뢰하지 않는 크레이트 검사(허용 목록 밖 의존성, `build.rs`, `std::process` 등)로 한 번 더 검사합니다. 변환된 크레이트는 여기서도 런타임 파일 밖의 `fs` 모듈을 거절하고, 런타임 파일은 그 크레이트 언어의 것만 rustport가 쓴 그대로 둘 수 있습니다(issue #101, `docs/sandbox.md`). 변환의 모든 빌드(뼈대 확인, 검증 루프의 빌드, 뼈대만 빌드)는 `commands::prepare_converted_build` 하나를 거쳐 이 규칙으로 검사합니다.

## 검증 루프

1. 모듈마다 함수를 받습니다. 받지 못한 함수는 모듈 단위로 다시 묻습니다(최대 3번).
2. 격리 안에서 `cargo build --release`를 JSON 메시지로 돌립니다. 모델이 더한 `use` 줄에서 난 오류(이미 있는 이름을 다시 들여옴, 없는 경로)는 그 줄을 빼고 모델에 묻지 않고 다시 빌드합니다. 다른 오류는 기본 위치가 든 함수(또는 보조 코드)를 찾아, 모듈마다 요청 하나로 그 함수들을 고치게 합니다. 함수 하나는 컴파일 오류로 최대 3번 다시 묻고, 그래도 안 되면 `todo!()`로 돌리고 실패로 셉니다. 케이스 수정(3단계)에서 다시 쓴 함수는 새 코드이므로 이 횟수를 0부터 다시 셉니다(케이스 수정이 3라운드라서 함수 하나가 받는 컴파일 수정은 최대 12번). 모델이 쓰지 않은 코드에서 오류가 나면 바로 멈추고 그 오류를 보고서 `notes`에 남깁니다. 뼈대가 만든 코드(함수 밖), 규칙이 쓴 본문, 모델이 채우지 않은(`todo!()`) 함수의 시그니처가 여기에 해당합니다. 모델에 물어도 고칠 수 없고 같은 빌드만 되풀이되기 때문입니다. 멈추기 전에 뼈대만(모든 자리 `todo!()`, 모델 코드 없음) 같은 격리에서 `cargo check`합니다. 뼈대만으로도 컴파일 오류가 나면 규칙의 버그이고, 통과하면 모델이 더한 보조 코드(`type String = u8;`처럼 규칙이 쓰는 이름을 가리는 것)가 원인이라 `stopped`에 "모델이 더한 코드 때문에"라고 적습니다. 이 확인이 시간 초과나 준비 실패로 끝나거나 cargo가 컴파일 오류 없이 실패하면 어느 쪽인지 모르므로 "원인을 확인하지 못했습니다"와 그 이유를 적습니다.
   - 받지 않은 부분(issue #82): 컴파일 수정 응답의 일부를 응답 검사가 받지 않으면(보조 함수에서 파일을 바꾸는 런타임 함수를 부름 등) 그 부분은 빠지고 코드와 오류는 그대로입니다. 그래서 다음 빌드 회차에서 그 모듈을 다시 물을 때 "Your previous answer was not accepted for these reasons:" 단락에 함수 이름과 이유를 넣습니다(채우기 재요청과 같은 문구). 받지 않은 부분이 없으면 이 단락이 없고 프롬프트는 전과 바이트까지 같습니다(녹화 4개가 다시 녹화하지 않고 재생됩니다). 이유를 넣은 프롬프트가 그 모듈의 바로 앞 요청과 같으면(같은 코드, 같은 오류에서 같은 이유로 다시 거절됨) 다시 묻지 않고 그 함수들을 재시도를 다 쓴 것처럼 `todo!()`로 돌립니다. `notes`에 "컴파일 수정 요청(모듈)이 바로 앞 요청과 같아 다시 묻지 않았습니다"가 남습니다. 케이스 수정도 앞 회차 응답에서 받지 않은 부분을 다음 케이스 수정에 같은 단락으로 넣습니다. 받지 않은 부분을 뺀 뒤 빌드가 되면 그 이유는 버립니다(issue #86). 그 뒤 케이스 수정이 다시 컴파일 오류를 내도, 그 컴파일 수정 요청은 앞의 거절과 관계가 없기 때문입니다.
3. 빌드가 되면 샘플의 케이스를 `compare`와 같은 방식으로 실행합니다. 실패한 케이스(최대 6개)의 인자, stdin, 작업 폴더 파일 이름, stdout/stderr/종료 코드/파일 차이를 Rust 코드 전체, TypeScript 원문 전체와 함께 보내고, 고친 함수만 받습니다. 이 수정은 최대 3라운드이고, 매번 2단계부터 다시 합니다.
4. 케이스를 가장 많이 통과한 상태(같으면 나중 것)를 보관합니다. 마지막 수정 뒤 빌드가 되지 않거나 통과한 케이스가 줄면 그 상태로 되돌려 크레이트를 쓰고, 보고서의 `compare`와 `build_ok`도 그 상태를 적습니다. 되돌렸다는 것은 `notes`에 남습니다. 그래서 디스크의 크레이트와 보고서는 늘 같은 코드를 설명합니다.

## 상한

- 변환 한 번의 LLM 호출: 40회. 닿으면 멈추고 보고서에 남깁니다.
  - 채울 것이 있는 모듈마다 요청이 하나 이상이므로, 그런 모듈이 상한보다 많으면 첫 호출 전에 그 수와 상한을 적고 멈춥니다(issue #416, 모든 언어). 종료 코드는 1이고, 폴더에는 뼈대와 보고서가 남습니다. 규칙이 모두 쓴 모듈은 묻지 않으므로 세지 않고, 함수가 없어도 모델이 정할 타입이 있는 C 헤더는 셉니다. 모듈 수가 상한과 같거나 적으면 진행하고, 다시 묻다가 상한에 닿으면 위처럼 멈춥니다. `--skeleton-only`는 묻지 않으므로 멈추지 않습니다.
- 함수 하나의 컴파일 오류 재시도: 3회. 케이스 수정이 그 함수를 다시 쓰면 라운드마다 다시 3회입니다(함수 하나에 최대 12회). 비교 실패 수정 라운드: 3회.
- 사용 한도 오류(429)나 다른 모델 호출 실패가 나면 다시 시도하지 않고 바로 멈춥니다. 봇들이 같은 구독 한도를 쓰기 때문입니다.
  - 사용 한도 오류인지는 `claude`가 한 말에서만 읽습니다(issue #185). `claude`가 낸 오류 결과와, 결과 없이 오류로 끝났을 때의 표준 오류가 그것입니다. 거기에 `rate limit`, `rate_limit`, `usage limit`, `too many requests`가 있거나(대소문자 무시), `429`가 영문자나 숫자에 붙지 않고 따로 있으면 사용 한도 오류로 적습니다. `1,429`나 `0.429`처럼 `.`이나 `,`로 다른 숫자에 이어진 것은 따로 있는 것이 아닙니다.
  - 그 밖의 실패는 모델 호출 실패로 적습니다. 재생에서 녹화가 없는 경우, 시간 초과, `claude`를 실행하지 못한 경우, `claude`가 오류 없이 끝났는데 출력을 읽지 못한 경우(JSON이 아니거나 `result`가 없음)가 여기에 듭니다. 이 문장들은 rustport가 만든 것이라, 요청의 해시나 경로에 `429`가 들어 있어도 사용 한도 오류가 아닙니다. 전에는 문장 전체에서 `429`를 찾아서, 해시에 그 숫자가 든 요청의 녹화가 없으면 사용 한도 오류로 적었습니다. 멈추는 것은 두 경우가 같습니다.

## 보고서 `rustport-report.json`

ledger 실제 변환(녹화한 회차)의 보고서에서 목록 일부를 줄인 것입니다.

```json
{
  "schema_version": 1,
  "package": "ledger",
  "frontend": "typescript 6.0.3",
  "complete": true,
  "limits": {"max_calls": 40, "compile_retries": 3, "fix_rounds": 3},
  "counts": {"functions": 42, "rules": 1, "llm": 41, "failed": 0},
  "build_ok": true,
  "builds": 2,
  "compare": {"passed": 19, "total": 19, "failing": []},
  "unsafe_count": 0,
  "original_ms": 3230.2,
  "rust_ms": 73.9,
  "llm": {
    "model": "sonnet", "replay": false, "calls": 4, "limit": 40,
    "usage": {"input_tokens": 10, "output_tokens": 13422, "cache_creation_input_tokens": 45396, "cache_read_input_tokens": 15204},
    "requests": [{"purpose": "fill", "module": "cli", "ok": true, "seconds": 14.3, "prompt_chars": 22037, "answer_chars": 4444, "usage": {"input_tokens": 2, "output_tokens": 2130, "cache_creation_input_tokens": 11645, "cache_read_input_tokens": 0}, "error": null}]
  },
  "functions": [
    {"id": "cli::parse_args", "ts_name": "parseArgs", "ts_file": "cli.ts", "kind": "function", "origin": "llm", "signature_by": "rules", "asked": 1, "compile_fixes": 0, "case_fixes": 0},
    {"id": "report::by", "ts_name": "by", "ts_file": "report.ts", "kind": "function", "origin": "llm", "signature_by": "model", "asked": 1, "compile_fixes": 0, "case_fixes": 0, "unmapped": "제네릭 함수(타입 매개변수 T의 제약은 중간 표현에 없음)"}
  ],
  "notes": ["report.ts: by의 시그니처를 규칙으로 정하지 못해 모델이 함수 전체를 씁니다: 제네릭 함수(타입 매개변수 T의 제약은 중간 표현에 없음)"]
}
```

- `complete`: 빌드 성공이고, 실패한 함수(`counts.failed`)가 0개이고, 샘플이면 남긴 크레이트의 케이스 실행이 전부 통과했는지. 어떤 케이스도 부르지 않는 함수가 `todo!()`로 남아도, 샘플이 아닌 프로젝트여도 완료가 아닙니다. 종료 코드 0과 같습니다.
- `stopped`: 멈춘 이유(상한, 429, 모델 호출 실패, 빌드 전 검사 거절, 규칙의 버그). 없으면 빠집니다.
- `frontend`, `frontend_notes`: 원문을 읽은 프런트엔드와 도구 버전(C는 `clang 18.1.3, c2rust 0.22.1` 또는 `c2rust 없음`), 그리고 프런트엔드의 안내(C의 `qsort` 안정성, c2rust를 찾지 못함 등, 없으면 빠짐). 뼈대만 만들 때, 모델 전에 멈출 때, 실제 변환 모두 같은 칸이고, 안내는 stdout에도 `프런트엔드` 줄로 나옵니다(issue #35). Python은 `python`(원본 인터프리터)과 관찰한 케이스 수(`observed_cases`, `observed_missing`)도 있습니다. C는 `c2rust_references`(프롬프트에 c2rust 번역이 들어간 함수 수)도 있습니다.
- `functions[].origin`: `rules`(규칙이 씀), `llm`(모델이 씀), `failed`(받지 못했거나 컴파일 오류로 `todo!()`로 돌림). `failed`면 `failure`에 이유가 있습니다.
- `functions[].signature_by`: 시그니처를 정한 쪽. `model`이면 `unmapped`에 규칙이 옮기지 못한 이유가 있습니다.
- `functions[].kind`: `function`, `method`, `constructor`, `constant`, `module_init`.
- `compare`: 샘플일 때만 있습니다. 마지막 케이스 실행 결과입니다.
- `original_ms`, `rust_ms`: 마지막 케이스 실행에서 원본과 Rust의 실행 시간 합계(밀리초).
- `llm.requests`: 요청마다 목적(`fill`, `retry`, `compile_fix`, `case_fix`), 모듈, 걸린 시간, 프롬프트와 응답 글자 수, 토큰 수.

## 시험

- 뼈대: 타입 매핑 단위 시험(`src/skeleton/tests.rs`, 그 픽스처도 `cargo check`), ledger 뼈대가 `todo!()` 상태로 `cargo check` 통과, `tests/fixtures/ts/*`와 `tests/fixtures/skeleton/*`의 모든 픽스처가 `--skeleton-only`로 `cargo check` 통과(`tests/convert.rs`). `tests/fixtures/skeleton/`에는 뼈대를 깨던 구문이 하나씩 있습니다.
  - `prelude-names`: `Result`, `Option`, `Rc`, `IndexMap` 같은 이름의 TS 타입. Rust의 prelude와 모듈 머리의 import를 가리지 않게 `Result2`처럼 번호를 붙입니다. `lines.ts`의 함수 `process`는 `process_`이고, 별칭 import(`process as tidy`)도 그 이름을 가져옵니다. `prelude-names-go`는 `Result`, `Vec`, `HashMap`, `option`, `box`라는 타입을 가진 Go 프로그램입니다(issue #326).
  - `number-keys`: `Set<number>`, `Map<number, …>` 필드를 가진 클래스(`f64`는 해시할 수 없어 옮기지 못함)와 그것을 쓰는 타입. 옮기지 못한 타입은 다른 모듈이 가져오지 않습니다(이유는 `notes`).
  - `number-fields`: `Infinity`, `-Infinity`, `NaN` 초기값. `f64::INFINITY`, `f64::NEG_INFINITY`, `f64::NAN`으로 씁니다.
  - `top-level-names`: 최상위 `let`과 구조 분해, 문장 사이에서 한 번 계산해야 하는 상수(issue #155).
  - `made-functions`: 호출이 만든 함수를 담은 최상위 상수. 만들 때 출력하는 것, 캐시와 숫자를 담은 것, 아무것도 담지 않은 것(issue #239).
  - `class-interfaces`: 클래스의 객체를 담는 interface(바뀌는 것과 안 바뀌는 것, 메서드가 함수를 받는 것), 생성자 매개변수 속성(issue #157).
  - `generic-class`: 제네릭 클래스의 메서드는 `impl<T: Clone + PartialEq + std::fmt::Debug> Stack<T>` 블록에 둡니다.
  - `refused-names`, `refused-names-py`, `refused-names-c`, `refused-names-go`: 모듈, 필드, 함수, 메서드, 매개변수의 이름이 `include`, `unsafe`, `extern`, `macro`인 프로그램. `_`가 붙은 이름으로 크레이트 검사를 통과합니다.
  - `refused-holder`, `refused-holder-py`: 거절된 `Team`을 필드로 담은 `Player`. 함께 거절되고, 거절된 `Bad`가 쓰던 이름 없는 struct는 남지 않습니다.
  - `unused-params`, `unused-params-py`: 필드가 쓰지 않는 타입 매개변수를 가진 클래스, interface, 유니언, 별칭.
  - `generic-errors`: 타입 매개변수가 있는 오류 클래스와 그것을 상속한 클래스, 자기 타입 매개변수를 가진 함수 타입(issue #226). 셋 다 이유와 함께 거절되고 나머지는 그대로입니다.
  - `error-subclasses`, `error-subclasses-py`: 프로젝트의 오류 클래스를 상속한 클래스. 물려받은 필드와 생성자, 다시 적은 필드, 규칙이 본문을 쓰지 않는 것(issue #388).
  - `literal-tags`: 불리언과 숫자 판별 필드를 가진 유니언, `Map`의 키와 `Set`의 원소로 쓰는 타입 매개변수(issue #162).
  - `generic-unnamed`: 제네릭 선언의 매개변수를 쓰는 이름 없는 타입(필드, 유니언, 사전의 값, 함수 타입, 메서드의 매개변수, 자기 자신을 담는 타입).
  - `generic-tuples-py`: 제네릭 `NamedTuple`. `json.dumps`는 매개변수가 없을 때와 같이 목록을 씁니다.
  - `tuple-bases`: Python의 `namedtuple(..)`과 `NamedTuple(..)` 호출을 상속한 클래스, 규칙이 알 수 없는 상위 클래스.
  - `python-generics`: Python의 `TypeVar`와 `Generic`, `OrderedDict`, `float("-inf")`. 키로 쓰는 타입 매개변수는 `Eq + std::hash::Hash`를 받습니다([convert-python.md](convert-python.md)).
- 채우기: 시그니처가 바뀐 응답, `unsafe`가 든 응답, 허용 목록 밖 크레이트, 프로세스 실행, 네트워크, 원본에 없는 파일 쓰기를 거절하는 시험(`src/fill/accept/tests.rs`), 호출 상한과 429 정지(`src/fill/tests.rs`). 채울 모듈 40개는 진행하고 41개는 호출 0회로 멈추는 것(`tests/convert.rs`).
- 유니언의 판별 값: `tests/fixtures/convert/tags`를 가짜 백엔드로 변환해, 변형 이름이 겹치는 값(`+`, `-`, `*`와 `a`, `A`)을 원본과 똑같이 출력하는지 케이스로 확인합니다(`tests/convert.rs`).
- 비동기 코드: `tests/fixtures/convert/async-tasks`(파일을 읽고 고쳐 쓰며 마지막 `main()`의 오류를 잡음)와 `async-fails`(잡지 않은 오류로 종료 코드 1)를 손으로 채운 답과 가짜 백엔드로 변환해, Node로 기록한 케이스와 비교합니다(`tests/convert.rs`).
- 검증 루프: 작은 TS 샘플(`tests/fixtures/convert/shout`)과 가짜 백엔드로 다음을 확인합니다(`tests/convert.rs`).
  - 잘못된 `use` 줄 자동 제거, 컴파일 수정 요청, 케이스 수정 요청
  - 받지 않은 컴파일 수정·케이스 수정 응답의 이유가 다음 요청에 들어가고, 그 단락 말고는 앞 프롬프트와 바이트까지 같은 것. 같은 이유로 다시 거절되면 같은 프롬프트를 다시 묻지 않는 것(issue #82)
  - 재시도를 넘긴 함수의 `todo!()` 복귀와, 그때 `complete`가 거짓인 것(샘플이 아닌 프로젝트 포함)
  - 규칙이 쓴 본문의 오류에서 빌드 한 번 만에 멈추는 것
  - 마지막 수정이 빌드를 깨면 가장 나았던 크레이트가 남는 것
  - 케이스 수정 라운드 상한(호출 상한보다 먼저 닿게)과 호출 상한 정지
  - 이 시험들의 모든 프롬프트(채우기, 컴파일 수정, 케이스 수정)에 `reference-rust` 표식이 없는 것
- 정답 유출: `reference-rust`에 표식 문자열을 넣은 사본으로 변환 입력(`src/`의 파일 4개뿐)과 프롬프트 어디에도 표식이 없는지 확인합니다. 녹화 파일에도 표식, `reference-rust`, 홈 경로가 없어야 합니다. 끝에서 끝 시험도 이 사본으로 돌려서, 표식이 프롬프트에 들어갔다면 녹화 키가 달라져 실패합니다(`tests/convert.rs`).
- 끝에서 끝: `tests/replay/ts-ledger/`의 녹화로 `convert --replay`를 돌린 뒤 `compare`가 19/19인지 확인합니다. Python은 `tests/replay/py-csvsum/`으로 csvsum 17/17을 같은 방식(표식 사본 포함)으로 확인합니다. 녹화는 실제 변환 한 번을 `--record-llm`으로 남긴 것이고, CI도 이 녹화로 같은 변환을 재현합니다.
- CI의 rustc는 녹화를 만든 버전(1.100.0)에 고정합니다. 녹화된 코드는 그 컴파일러에서 빌드되고 케이스를 통과한 것이라, 다른 rustc가 그 코드를 거절하면 녹화에 없는 컴파일 수정 요청이 생겨 재생이 멈춥니다. 녹화에 컴파일 수정 요청이 들어 있으면 그 프롬프트(곧 키)에 rustc 오류 문구가 들어가므로 고정이 더 필요합니다. 생성 크레이트의 의존성(`indexmap = "2"` 등)은 빌드할 때 `Cargo.lock`을 새로 만들어 버전을 고정하지 않습니다. 그래서 의존성의 새 버전이 진단을 바꾸면 녹화가 맞지 않을 수 있고, 그때는 다시 녹화합니다.

### 다시 녹화하기

- 언제: 녹화 키는 모델, 시스템 프롬프트, 프롬프트 전체입니다. 그래서 프롬프트 문구, 런타임 `js.rs`의 주석(개요가 프롬프트에 들어감), 뼈대 규칙, 중간 표현 중 하나만 바뀌어도 녹화가 모두 맞지 않습니다. 재생에서 녹화가 없으면 요청을 녹화 폴더에 `<키>.missed.json`으로 남기고, 가장 비슷한 녹화(보통 같은 목적과 모듈)와 처음 달라지는 줄을 보여 줍니다. 그 줄이 의도한 변경인지 먼저 확인합니다(`*.missed.json`은 git이 무시합니다).
- 누가: 변환기를 바꾼 작성자가 같은 PR에서 다시 녹화합니다. 실제 모델 호출은 그 라운드 지시서의 상한(전체 변환 횟수, 회당 40회)을 지키고, 429가 나면 다시 시도하지 않고 멈춥니다.
- 어떻게: `rustport convert samples/ts/ledger --out <새 폴더> --record-llm <빈 폴더> --target-dir <폴더>`로 19/19를 확인합니다. 녹화에 홈 경로, 임시 경로, `reference-rust`와 `reference-partial`, 이름과 메일, 자격 정보 문자열이 없는지 grep하고, 수정 요청(되먹임)이 있으면 거기에 실린 케이스의 인자와 입력도 공개해도 되는 것인지 읽어 본 뒤 `tests/replay/ts-ledger/`를 통째로 바꾸고, `cargo test --test convert`로 재생을 확인합니다. `committed_recordings_hold_no_reference_path_or_login`이 `tests/replay/`의 모든 폴더에서 경로와 자격 정보의 흔한 모양을 찾지만, 이름과 메일, 케이스의 내용은 찾지 못합니다. 부분 변환의 녹화(`tests/replay/partial-*`)는 그 폴더의 `rustport-recording.json`에 적힌 `selected`를 그 순서대로 `--partial`에 주어 같은 방법으로 다시 만들고, `cargo test --test partial_fill`로 재생을 확인합니다.
