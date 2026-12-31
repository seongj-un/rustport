# Go 변환

Go 프로젝트(모듈 하나, 표준 라이브러리만)를 Rust로 옮깁니다. 규칙이 뼈대(타입, 시그니처, 패키지 변수, 초기화 순서)를 쓰고(4단계 A), 모델이 함수 본문을 채운 뒤 샘플이면 케이스를 모두 통과할 때까지 고칩니다(4단계 B). 고치는 흐름과 상한, 녹화와 재현은 다른 언어와 같습니다(`docs/convert.md`).

```
target/debug/rustport convert samples/go/invstock --out /tmp/invstock-rs --target-dir target/convert
target/debug/rustport convert samples/go/invstock --out /tmp/invstock-skel --skeleton-only --target-dir target/convert
```

`--skeleton-only` 출력 예: `뼈대: 모듈 3개, 함수 자리 24개(규칙이 쓴 것 2개, 시그니처를 모델이 정할 것 0개)`, `cargo check 통과: ...`

## 단계

1. Go 프런트엔드(`frontends/go`)가 소스를 읽어 IR(JSON)을 만듭니다.
2. 프런트엔드가 범위 밖으로 적은 것(`unsupported`)이 하나라도 있으면 모델을 부르지 않고 멈춥니다(종료 코드 1). 보고서 `stopped`에 이유를, 파일 작업은 `file_operations_outside_v1`, 권한 출처를 모르는 호출은 `file_modes_unknown`, 그 밖(고루틴, 런타임에 없는 패키지와 함수, 뼈대가 둘 수 없는 패키지 변수 등)은 `go_outside_range`에 `파일:줄: 구문: 발췌`로 적습니다. `--skeleton-only`는 멈추지 않고 뼈대의 참고로 적습니다.
3. 뼈대 규칙(`src/skeleton/go_rules.rs`)이 패키지마다 Rust 모듈을 쓰고, 타입과 시그니처를 정합니다. 본문은 모두 `todo!()`입니다.
4. 런타임(`src/go.rs`, `src/go/*.rs`)을 함께 넣고 격리 안에서 `cargo check`합니다(`--skeleton-only`는 여기서 끝).
5. 모델이 모듈(패키지)마다 함수를 채우고, 응답 검사(아래 "모델 채우기")를 통과한 것만 넣습니다. 빌드 오류와 다른 케이스는 다른 언어처럼 모델에게 다시 묻습니다.

## 모델 채우기(4단계 B)

- 시스템 프롬프트(`SYSTEM_GO`, `src/fill/prompt.rs`)는 고정 규칙만 담습니다. 환경 값, 경로, 소스는 없습니다.
  - 규칙이 쓴 시그니처는 그대로 씁니다. `(T, error)`는 `Result<T, go::Error>`, `error` 하나는 `Result<(), go::Error>`입니다.
  - 표준 라이브러리는 런타임 `crate::go`의 같은 이름(snake_case)입니다. `fmt`는 `go::printf!`, `go::println!`, `go::fprintln!`, `go::errorf!` 등 매크로입니다.
  - 정수 산술은 Go처럼 감쌉니다(`wrapping_add` 등). 부호 있는 `/`와 `%`는 `wrapping_div`, `wrapping_rem`입니다(Go의 `math.MinInt64 / -1`은 `math.MinInt64`, `%`는 0인데 Rust의 `/`는 패닉). 시프트 횟수가 폭 이상이면 Go는 0(오른쪽 시프트의 음수는 -1)을 내는데 `wrapping_shl`과 `wrapping_shr`는 횟수를 폭으로 나눈 나머지로 시프트하므로, `x << n`은 `u32::try_from(n).ok().and_then(|n| x.checked_shl(n)).unwrap_or(0)`, `x >> n`은 `checked_shr`에 부호 없는 값은 `unwrap_or(0)`, 부호 있는 값은 `unwrap_or(if x < 0 { -1 } else { 0 })`입니다(issue #69, Momus가 Go 1.27.5와 rustc로 `1<<64`, `-8>>64`, `MinInt64 / -1`을 확인).
    - 처음 규칙의 `n as u32`는 u32보다 넓은 횟수를 잘라 `1<<(1<<32)`를 0이 아니라 1로 만들었습니다. 그래서 `u32::try_from`으로 바꿨습니다(issue #78, #73의 Go 몫). 부호 있는 횟수가 음수이면 Go는 `panic: runtime error: negative shift amount`로 끝나므로(종료 코드 2), 규칙은 먼저 `if n < 0 { panic!(..) }`를 두라고 합니다. `tests/fill_go.rs`가 규칙의 식을 Go 1.27.5 값(횟수 0, 3, 31, 32, 63, 64, 65, 2^32, 2^32+1, 2^63+2)과 비교합니다.
  - 정수 타입 사이 변환은 `as`입니다. 실수를 정수로 바꿀 때는 `as`가 아니라 런타임의 `go::float_to_i64`, `float_to_i32`, `float_to_i16`, `float_to_i8`, `float_to_u64`, `float_to_u32`, `float_to_u16`, `float_to_u8`입니다(issue #77, `int`는 `float_to_i64`, `uint`는 `float_to_u64`).
    - Rust의 `as`는 포화하고 NaN을 0으로 만듭니다. amd64 Go는 NaN, ±Inf, 범위 밖 값에서 CPU 변환의 결과를 냅니다.
      - int64와 int32는 가장 작은 값입니다.
      - int16, int8, uint16, uint8은 int32 결과를 그 폭으로 자른 값입니다.
      - uint32는 int64 결과를 자른 값입니다.
      - uint64는 2^63 미만이면 int64 결과의 비트, 그 이상이면 `x - 2^63`의 int64 결과에 맨 위 비트를 켠 값입니다.
    - 범위 안의 값은 `as`처럼 0 쪽으로 자릅니다. f32 인자는 f64로 정확히 넓혀 같은 규칙을 씁니다.
    - 대조표 `FLOAT_TO_INT`(값 45개를 f64와 f32로)는 `go_expected.go`가 Go 1.27.5 linux/amd64로 만듭니다.
  - 출력과 종료는 런타임으로만 합니다. `os.Exit`는 `go::os::exit`이고 Go처럼 defer와 `bufio.Writer`를 비우지 않습니다.
  - 파일 쓰기는 원본이 쓰는 함수에서만 `rt_` 함수로 하고, 권한 인자는 원본 그대로(리터럴 `0644`는 `0o644`, 상수는 그 Rust 이름) 넘깁니다.
  - `defer`는 런타임 도우미 없이 모델이 함수의 모든 출구에서 나중 것부터 부르게 옮깁니다(작은 Drop 가드도 됩니다).
  - map 순회 순서와 `sort.Slice`가 같은 값을 두는 순서는 정해져 있지 않으므로, 원본의 정렬을 그대로 옮기고 HashMap 순서에 기대지 않게 합니다. 이런 순서에 출력이 기대는 원본은 범위 밖입니다(아래 "알려진 한계").
- 사용자 프롬프트는 런타임의 공개 항목(모듈별 시그니처와 문서, Unicode 표 `go::tables`는 뺌), 크레이트 개요, 그 패키지의 Go 소스 순서입니다. Rust 모듈 하나가 Go 패키지 하나이므로 패키지의 파일을 모두 보여 줍니다(`Skeleton::includes`). 패키지 변수 자리는 Go 변수로 설명합니다(`init_value_of_x`는 `main` 전에 한 번 계산하는 셀의 처음 값).
- 응답 검사(`src/fill/accept.rs`)의 Go 규칙. 1~3단계 공통 규칙(`unsafe`, `extern`, 매크로 정의, 허용 밖 크레이트, 네트워크, `std::fs`, `include!`)에 더해:
  - `std::process`는 모두 거절합니다(`go::os::exit`를 씁니다).
  - `std`의 출력 매크로(`println!`, `print!`, `eprintln!`, `eprint!`, `dbg!`, `std::println!`)와 `std::io`의 `stdout`·`stderr`·`stdin`을 거절합니다. 런타임은 Go처럼 버퍼 없이 쓰는데, `std`의 stdout은 줄바꿈까지 담아 두므로 `go::os::exit`에서 잃을 수 있습니다. 런타임 매크로(`go::println!`)는 받습니다.
  - `rt_` 쓰기 함수(`rt_write_file`, `rt_create`, `rt_open_file`, `rt_mkdir`, `rt_mkdir_all`)는 원본 Go 함수가 파일을 쓸 때만 받습니다.
  - 권한 인자의 모양은 보지 않습니다(issue #71). 런타임이 원본 호출의 상한으로 막고 compare가 권한 비트를 비교합니다(아래 "파일 권한"). 호출 수와 클로저 규칙은 그대로입니다.

## 필요한 것

- Go 1.27(시험과 CI는 1.27.5). `PATH`의 `go`를 씁니다. `go env GOROOT`의 표준 라이브러리 소스로 타입을 검사하므로, 다른 버전이면 IR이 달라질 수 있습니다.
- 내려받기는 하지 않습니다. 프런트엔드 빌드와 샘플 빌드 모두 `GOTOOLCHAIN=local`, `GOPROXY=off`, `GOFLAGS=-mod=mod -buildvcs=false`, `CGO_ENABLED=0`, `GOWORK=off`로 돕니다.
- `-buildvcs=false`: 빌드가 버전 관리 정보를 찍으려고 git을 부르지 않습니다. `.git` 폴더가 있는 체크아웃(CI)에서는 Go가 격리 안에서 `git status`를 부르고, git이 저장소를 읽지 못해 128로 끝나 빌드가 실패했습니다. `.git`이 파일인 git worktree에서는 격리된 Go가 그 파일을 읽지 못해 저장소로 보지 않았기 때문에 서버에서는 드러나지 않았습니다.

## 프런트엔드

- `frontends/go`는 `go/parser`, `go/types`만 쓰는 Go 프로그램입니다. 처음 쓸 때 빌드해 rustport 캐시(`<임시 폴더의 상위>/go-frontend/<키>/extract`, 권한 0700)에 둡니다. 키는 프런트엔드 소스와 Go 버전으로 만들므로 둘 중 하나가 바뀌면 새로 빌드합니다.
- 프런트엔드 실행은 빌드보다 작은 메모리 한도로 돕니다(`Limits::FRONTEND`: 데이터 1 GiB, `GOMEMLIMIT`은 그 3/4). 범위 밖 항목의 발췌는 파일마다 한 번 나눈 줄에서 복사해 떼어 내고, 같은 파일·같은 구문의 항목은 앞의 5개만 적고 나머지는 노트에 개수로 적습니다(`main.go: 15995 more of "goroutine (go statement)" (the first 5 are listed)`). `go f()` 16000줄 파일을 256 MiB 한도에서 읽는 시험이 있습니다(issue #55).
- 빌드와 실행은 다른 언어와 같은 격리(`exec::run`, 깨끗한 환경 변수, 빌드 한도, Landlock) 안에서 합니다. 프런트엔드는 `go` 명령을 실행하지 않습니다. 표준 라이브러리는 GOROOT 소스를 직접 읽어 타입 검사합니다.
- 소스 폴더나 그 안의 파일이 심볼릭 링크면 거절합니다. `go.mod`가 없거나 타입 오류가 있으면 멈춥니다(범위 밖 구문이 함께 있으면 그 목록을 먼저 보여 줍니다).

## v1 Go 범위

범위 안:
- 패키지 여러 개(`internal/...`), 구조체, 메서드(값과 포인터 리시버), 인터페이스, 정의 타입(`type Op int`), 타입 별칭, 상수와 `iota`, 클로저, `defer`, `panic`, 제네릭(시그니처는 모델이 정함)
- 표준 라이브러리 중 런타임에 있는 것: `fmt`, `strconv`, `strings`, `unicode`, `unicode/utf8`, `bufio`, `io`, `os`, `errors`, `flag`, `sort`, `slices`, `maps`, `cmp`, `math`

범위 밖(IR의 `unsupported`에 파일과 줄을 적고, 변환은 모델 호출 전에 멈춥니다):
- 고루틴(`go`), 채널, `select`, `recover`, `goto`
- 구조체 임베딩, cgo, `unsafe`, `//go:embed`, 빌드 제약이 있는 파일, `go.mod`의 `require`
  - cgo(`import "C"`)는 파일을 읽을 때 목록에 넣습니다. 그래서 `"C"`를 가져올 수 없는 타입 검사의 오류보다 먼저 범위 밖으로 멈춥니다.
  - 제약이 정확히 `//go:build ignore` 하나인 파일은 `go build`가 절대 넣지 않으므로 읽지 않고 노트만 남깁니다. 다른 빌드 제약은 범위 밖입니다.
- 본문 없는 함수(어셈블리나 `go:linkname`)와 소스 폴더 안의 `.s`, `.S`, `.syso` 파일
- 런타임에 없는 패키지(`encoding/json`, `time` 등)와 런타임에 없는 함수
- `fmt.Scan`, `Scanln`, `Scanf`와 `Fscan`, `Sscan` 계열(issue #312) 중 다음 호출. 무엇 때문인지 괄호에 적습니다(`fmt.Fscan from io.Reader`, `fmt.Scan into *[]string`).
  - `Fscan` 계열이 `os.Stdin`도 `*bufio.Reader`도 아닌 것에서 읽는 호출(`io.Reader`, `*strings.Reader`, `os.Stdin`을 담은 `*os.File` 변수). `*bufio.Reader`는 타입만 보고 받습니다. 읽다 만 글자를 그 리더가 돌려받는 방식이 무엇을 감쌌는지와 상관없이 같기 때문입니다.
  - 읽어 넣을 곳이 bool, 정수, 실수, 문자열, `[]byte`나 그것을 바탕으로 한 정의 타입의 주소가 아닌 호출, 대상을 슬라이스로 펼친 호출(`fmt.Scan(args...)`), 함수를 값으로 쓰는 것
  - 실수를 바탕으로 한 정의 타입(`type temp float64`)에 `Scanf` 계열의 `%d`처럼 실수가 아닌 동사로 읽는 호출(issue #326). Go는 값을 읽고 런타임은 `bad verb`를 돌려주기 때문입니다. `float64` 자체에는 Go도 같은 오류를 돌려주므로 멈추지 않습니다.
  - 이유에 적는 타입이 길면 바깥쪽만 적습니다(`fmt.Scan into *struct{...}`).
- UTF-8이 아닌 문자열 상수(`string constant that is not UTF-8`, issue #166): `const magic = "\x89PNG"`, `fmt.Print("\xff")`. Rust의 `String`과 `&str`이 담지 못해 다른 글자(U+FFFD)와 다른 길이가 되기 때문입니다. 바이트로만 쓰는 것(`[]byte("\x89PNG")`, `append(b, "\xff"...)`, `copy(b, "\xff")`, `len("\xff")`)과 이어 붙이면 UTF-8이 되는 것은 그대로 옮깁니다. 이름 붙인 상수는 `[]byte(magic)`으로만 쓰여도 선언에서 멈춥니다. `var magic = []byte("\x89PNG")`로 고치면 옮깁니다.
- `uintptr`, `complex64`, `complex128`
- os 파일 함수를 값으로 쓰는 것(`write := os.WriteFile`), 내장 `print`/`println`
- 패키지 변수 중 뼈대가 따로 둘 수 없거나 `main` 전에 계산할 수 없는 것(아래 "패키지 변수 초기화"): 호출 동안 빌려주는 것 말고 다른 곳에 남는 패키지 변수의 주소, 코드가 바꾸는 슬라이스·map을 나눠 갖는 초기값, 한 식으로 여러 변수를 정하는 것(`var a, b = f()`, `var v, ok = m["k"]`), `var _ = f()`, 규칙이 타입을 정하지 못하는 변수(함수 값, `any`, 표준 라이브러리의 인터페이스 등. 프로젝트 인터페이스는 아래 "패키지 변수가 담는 인터페이스"대로 옮깁니다)

범위 밖이지만 아직 멈추지 않는 것(알려진 빈틈, PR #54부터, PR #66 리뷰 Argus 참고 2):
- 함수가 돌려주거나 구조체·다른 변수에 담은 패키지 슬라이스·map으로 쓰는 것. 예: `var data = []int{1}`을 `h := Holder{S: data}`로 담아 `h.S[0] = 9`로 쓰면 Go는 `data[0]`이 9인데, 뼈대에서는 `data()`가 셀의 값을 복사해 돌려주므로 쓰기가 `data`에 닿지 않습니다. `func getModes() []os.FileMode { return modes }`처럼 돌려준 슬라이스도 같습니다. 그 원소를 파일 권한으로 쓰면 `file mode source unknown`으로 멈추므로 권한이 Go보다 넓어지지는 않습니다. 패키지 변수 대신 본문 안의 슬라이스 별칭을 옮기는 일과 함께 4단계 B 뒤에 다룹니다.

읽는 패키지: 루트 패키지에서 import로 닿는 패키지만 읽습니다. 루트의 빌드에 들어가지 않는 다른 `package main`(`cmd/tool/main.go`)이나 아무도 가져오지 않는 패키지는 읽지 않고 노트를 남깁니다. 루트 패키지가 없는 모듈은 모든 패키지를 읽습니다.

## 파일 권한

TypeScript와 같은 원칙입니다(`docs/convert.md`의 파일 권한).
- `go/types`로 풀린 `os.WriteFile`, `os.OpenFile`, `os.MkdirAll`, `os.Mkdir`, `os.Create` 호출만 기록합니다.
- 권한 인자가 리터럴이면 값을, 상수나 변수면 이름을, 그 밖이면 unknown을 기록합니다. unknown이 있으면 모델 호출 전에 멈춥니다.
- 기록마다 그 호출이 줄 수 있는 비트의 최대 `bound`를 적습니다(issue #71, `frontends/go/modebound.go`). 상수와 변환은 값으로, 지역 변수는 함수 안의 모든 대입(`&m`, `m++`, `range` 대상이면 상한 없음)으로, 매개변수는 그 함수를 부르는 모든 호출의 인자로 따라갑니다. 함수나 메서드를 값으로 쓰면 부르는 쪽을 다 알 수 없어 상한 없음입니다. 멤버와 호출 결과도 상한 없음입니다. 패키지 변수는 어떤 코드도 바꾸지 않으면 초기값의 상한(초기값이 없으면 0)입니다. 바꾸는지는 PR #66의 쓰기 분류(`varWritten`: 대입, `++`, `|=`, 주소 취하기, 포인터 메서드 등)로 봅니다. 바꾸거나 한 식으로 여러 변수를 정하면(`var a, b = f()`) 상한 없음입니다(issue #72). 32단계까지 따라가고 순환은 상한 없음입니다. 지역 변수의 출처는 함수마다 한 번만 걷고 깊이별로 기억합니다(같은 이름 2000번 대입, 사슬 2000단계가 몇 초 안, `mode_bounds_read_in_seconds`).
- 규칙이 파일(`WriteFile`, `OpenFile`, `Create`)과 폴더(`Mkdir`, `MkdirAll`) 상한을 합쳐 `main`의 첫 줄에서 `go::os::seal_mode_caps(..)`로 봉인합니다. `rt_open_file`(`O_CREATE`일 때, `rt_write_file`과 `rt_create`도 이것을 거침), `rt_mkdir`, `rt_mkdir_all`은 시스템 호출 전에 상한을 넘는 비트를 `*PathError`(`open out.txt: permission bits 0777 are more than the original program gives (0644)`)로 거절합니다. 비교는 시스템에 가는 비트(`syscall_mode`)로 합니다. 봉인하는 상한도 유닉스 비트입니다(issue #79). 규칙이 `bound`를 Go의 `syscallMode`처럼 바꾸므로 `os.ModeSticky|0o755`는 `Some(0o1755)`가 됩니다. 그래서 안전망이 읽는 기록(sticky 0o1000)과 같은 표기입니다.
- 호출이 함수 리터럴(`func(..) {..}`) 안에 있으면 `in_function_literal`을 적습니다. 응답은 그런 함수에서만 클로저 안에서 `rt_` 쓰기를 부를 수 있습니다(PR #70 리뷰, `docs/convert.md`).
- "권한 없음"은 권한이 0666으로 고정된 `os.Create`에만 씁니다(상한 0o666).
- 패키지 변수의 초기값이 파일을 쓰면(`var save = func(..) error { return os.WriteFile(..) }`) 그 기록이 그 변수의 자리에 붙습니다. 함수 자리와 같게 응답 검사가 `rt_write_file`을 허용하고 호출 수를 셉니다(issue #55).
- 런타임은 권한 인자를 Go의 `syscallMode`와 같게 시스템에 넘깁니다. 아래 9비트(0o777)와, Go의 `os.ModeSetuid`, `os.ModeSetgid`, `os.ModeSticky`(런타임의 `MODE_SETUID` 등)만 setuid·setgid·sticky 비트가 됩니다. 그래서 `os.WriteFile(p, d, 0o4755)`는 Go처럼 0755 파일을 만듭니다. 대조 표 `go_expected.go`의 `mode.*` 항목이 이것을 Go 1.27.5 결과와 맞춥니다.
- 변환된 코드의 쓰기는 런타임의 `rt_write_file`, `rt_create`, `rt_open_file`, `rt_mkdir`, `rt_mkdir_all`로만 합니다. 원본에서 파일을 쓰지 않는 함수가 이것을 부르면 거절합니다.

## 뼈대 규칙

- 패키지마다 Rust 모듈 하나입니다. 이름은 패키지 폴더의 마지막 부분이고(`internal/stock`은 `stock`), 루트의 `package main`은 `main_go`입니다. 예약된 이름(`go`, `main` 등)과 겹치면 `_go`를 붙입니다.
- 타입: `int`는 `i64`, `byte`는 `u8`, `rune`은 `i32`, `float64`는 `f64`, `string`은 `String`, `[]T`는 `Vec<T>`, `[N]T`는 `[T; N]`, `map[K]V`는 `HashMap<K, V>`, `error`는 `go::Error`입니다.
  - 프로그램의 타입 이름이 Rust의 것과 같으면(`type Result struct`, `type Vec struct`, `type HashMap struct`, `type option int`) `Result2`처럼 숫자를 붙입니다(issue #326). 그대로 두면 뼈대가 쓰는 `Result<T, go::Error>`나 `Vec<T>`를 가립니다. Go의 이름은 선언의 주석에 남고, `%T`와 `%v`의 출력은 Go와 같습니다.
  - 다른 타입을 바탕으로 한 타입(`type N int`)이나 모델이 쓰는 타입과 이름이 같아지는 상수(`const n`)는 `N2`가 됩니다(issue #326). `pub struct N(pub i64)`는 Rust에서 함수 이름이기도 해서 `pub const N`과 함께 둘 수 없습니다.
- 규칙이 옮기지 못해 모델이 쓰는 타입(함수 필드가 있는 구조체, 제네릭 타입 등)의 메서드는 `<타입>_<메서드>`라는 자유 함수입니다. `store.Open`은 `store_open`, `store.Type`은 `store_type`입니다. 이름을 이은 뒤에 예약어와 검사가 거절하는 이름을 피하고(`rt.Open`은 `rt_open_`), 패키지에 같은 이름의 함수나 변수가 있으면 메서드 쪽에 숫자를 붙입니다(`store_type2`, issue #241).
- 매개변수
  - 함수가 보관하지 않는 문자열은 `&str`입니다.
  - 슬라이스와 map은 읽기만 하면 `&[T]`/`&HashMap`, 원소를 바꾸면 `&mut`, append·반환·저장·재바인딩하면 값으로 받습니다(프런트엔드의 `owned`, `p = p[1:]`는 제외).
  - 구조체는 바꾸거나 보관하지 않으면 `&T`입니다.
  - 포인터 `*T`는 값을 바꾸면 `&mut T`, 아니면 `&T`입니다. 본문이 nil과 비교하면 시그니처를 모델이 정합니다.
  - 인터페이스 메서드의 슬라이스·map·포인터 매개변수는 그 메서드를 구현하는 타입 중 하나라도 바꾸면 `&mut`입니다. 트레이트, 모든 구현, 그것을 부르는 함수의 매개변수가 같이 `&mut`가 됩니다.
  - Go처럼 매개변수는 모두 `mut`입니다.
- 반환: `(T, error)`는 `Result<T, go::Error>`, `error` 하나는 `Result<(), go::Error>`입니다. `Unwrap() error`는 `Option<go::Error>`입니다. 포인터 반환은 그 자리에서 만든 값(`return &T{...}`)이면 값으로, 아니면 모델이 정합니다.
  - 만든 값의 포인터를 다른 곳에도 담은 뒤 돌려주면(`a.Add("help", &help{app: a}); return a`, IR `returns_kept`, issue #245) `go::Ptr<T>`로 돌려줍니다. 담은 쪽과 돌려받은 쪽이 같은 값이어야 하기 때문입니다. 담는 자리는 필드, 복합 리터럴, map과 슬라이스의 원소, 함수 밖에 남는 클로저, 그리고 이런 곳에 담는 함수나 인터페이스 메서드의 인자와 리시버(`a.registerDefaults()`)입니다. 함수 안의 별칭, 지역 클로저, 지역 `bufio.Writer`, 결과를 채우는 지역 구조체(`p := &parser{doc: d}; p.run(); return d`)처럼 함수가 끝나면 없어지는 것과 받은 포인터를 돌려주거나 그 필드만 바꾸는 메서드와 함수(`a.With(3)`)는 담는 것으로 보지 않습니다. 지역 구조체를 밖에 담거나 거기서 포인터를 꺼내 담으면(`d.app = r.app`, `r.save(d)`) 담는 것이고, 다른 곳도 가지고 있을 수 있는 구조체나 map에 넣거나(`r := d.reader; r.app = a`, 만든 값을 다른 곳에도 담는 함수의 결과면 `x := s.open(); x.user = u`, 어디서 온 것인지 모르는 함수의 결과면 `h := current(); h.err = a`) 다른 곳도 가진 슬라이스에 덮어쓰거나(`append(xs[:0], a)`) 같은 타입의 다른 값에 넣어도(`&node{up: root}`) 담는 것으로 봅니다. 함수 값(`option(a)`)은 그 타입의 클로저와 값으로 쓰인 함수를, 인터페이스 메서드는 그것을 구현하는 메서드를 모두 봅니다. 제네릭 타입에 같은 이름의 메서드가 있거나 메서드 식(`T.Method`)이 값으로 쓰여 다 볼 수 없으면 담는 것으로 봅니다.
  - 그런 `T`와 그 안의 인터페이스, `T`가 구현하는 인터페이스에는 아래 "패키지 변수가 담는 인터페이스"의 규칙이 그대로 적용됩니다(`Rc<dyn Command>`, `this: &go::Ptr<App>`). 그 포인터를 보관하는 함수의 매개변수도 `&go::Ptr<T>`이고, 자기 리시버를 보관하는 메서드(`func (a *App) registerDefaults() { a.Add("help", &help{app: a}) }`, IR `keeps_receiver`)는 `this: &go::Ptr<T>`를 받습니다. `&mut self`로는 같은 값을 넘길 방법이 없어 `self.clone()`이라는 복사본이 들어가기 때문입니다.
  - 포인터를 `error`나 표준 라이브러리 값(`bufio.NewWriter(a)`)에 담은 뒤 돌려주면 Rust에서는 복사본이 되므로 멈춥니다(`pointer that a function returns after giving it to an error or a standard library value`). `fmt.Errorf`는 `%w`로 감싼 것만 담고 나머지는 그 자리에서 글자로 바꿉니다. 실패할 때의 `return nil, err`는 포인터를 돌려주지 않으므로 그 `err`에 담은 것은 세지 않습니다.
  - 그 값의 필드나 원소의 주소를 다른 곳에 남겨도(`v.p = &a.n`, `v.p = a.num()`) `go::Ptr`이 다른 값의 일부를 가리킬 수 없으므로 멈춥니다(`address of a field or an element kept elsewhere by a function that returns a pointer to the whole value`). 주소를 바로 쓰고 버리는 것(`g.cell(x, y).alive = true`)과 자기 자신의 필드에 두는 것(`p.cur = &p.tokens[p.pos]`)은 멈추지 않습니다. 어디로 가는지 알 수 없는 주소(본문을 모르는 함수에 넘김)도 멈추지 않고 모델에 맡깁니다.
  - 그런 포인터나 주소를 넣은 지역 구조체는 일부를 꺼내는 것까지 따라갑니다(`h.own.err = a; list[0] = h.own`, `errs = append(errs, h.own.err)`). 구조체를 값으로 받은 함수나 메서드가 자기 복사본에 넣는 것은 세지 않고, 그 복사본의 포인터 너머에 넣는 것(`func (h holder) set(a *app) { h.last.err = a }`)은 셉니다. 구조체의 포인터를 받은 함수가 그 안의 것을 꺼내 두는 것(`note(&h.own)`)은 보지 못합니다.
  - `flag.StringVar(&o.name, ..)`도 주소를 남기는데, 등록한 함수나 그 함수를 부른 함수가 돌려주기 전에 `flag.Parse()`나 그것을 언제나 부르는 함수까지 부르면 값이 다 정해진 뒤라 `T`를 돌려줍니다.
  - 돌려주지 않고 `main` 같은 함수 안에서만 담고 쓰는 값(`a := &App{..}; a.Add("help", &help{app: a}); a.Run(..)`)과, 매개변수로 받은 포인터를 담는 함수(`func setup(a *App)`)는 이 규칙이 보지 않습니다. 앞의 것은 모델이 정하고, 뒤의 것은 그 타입을 위와 같이 돌려주는 함수가 있거나 그 값이 아래처럼 패키지 변수에 담길 때만 `&go::Ptr<T>`를 받습니다. 자기 리시버를 담는 메서드도 같습니다.
- 구조체: 필드 타입을 모두 규칙으로 옮길 수 있으면 선언합니다. 값 리시버는 `&self`, 포인터 리시버는 `&mut self`입니다(패키지 변수가 담는 인터페이스를 구현하는 타입은 아래에서 따로 정함). 다만 `Error`, `String`, `Unwrap`, `Is`는 런타임 트레이트를 구현하므로 `&self`입니다.
- 정의 타입(`type Op int`)은 `pub struct Op(pub i64)`입니다. 정수, 실수, bool 위의 정의 타입은 `Copy`입니다.
- `fmt`: 규칙이 `go::Value`를 구현합니다. 값 리시버의 `String()`이나 `Error()`가 있으면 그것으로 찍고, 없으면 필드를 찍습니다. 소문자 필드는 Go처럼 메서드를 부르지 않고 바탕 값을 찍습니다(`go::Value::plain`). `Error() string`이 있는 타입은 `go::errors::ErrorValue`도 구현합니다(포인터 리시버면 `%T`는 `*stock.LineError`).
- 인터페이스는 트레이트입니다. 메서드 이름과 타입이 모두 맞는 타입이 `impl Trait for T` 블록으로 구현합니다. 구현하는 타입 중 하나라도 그 메서드를 포인터 리시버로 가지면 트레이트 메서드는 `&mut self`입니다. 값은 `Box<dyn Trait>`, 매개변수는 `&dyn Trait`(`&mut self` 메서드가 있으면 `&mut dyn`)이고, 함수가 보관하거나 돌려주는 매개변수는 값 그대로 받습니다.
- 패키지 변수가 담는 인터페이스(issue #104): `var registry = map[string]Handler{"a": aHandler{}, "b": &bHandler{n: 1}}`처럼 프로젝트 인터페이스의 값이 패키지 변수에(map, 슬라이스, 배열, 구조체 필드, 정의 타입 안까지) 들어 있을 수 있으면 규칙이 달라집니다. Go에서 인터페이스 값을 복사하면 같은 값을 가리키므로, map에서 꺼낸 값의 상태를 바꾸면 map으로 다시 읽어도 바뀌어 있어야 하기 때문입니다.
  - 값은 `Rc<dyn Trait>`이고 트레이트의 메서드는 모두 `&self`입니다. 모델은 메서드를 `impl T`에 쓰고, `impl Trait for ..` 블록은 규칙이 써서 그 메서드를 부릅니다. Go의 `&T{..}`는 `go::Ptr<T>`로 넣고, 부르는 동안만 빌립니다. 값 `T{..}`는 모든 메서드가 값 리시버이고 복사본이 나눠 갖는 것(map, 슬라이스, 포인터가 가리키는 것)을 바꾸지 않을 때만 `T` 그대로 넣고, 아니면 `go::Ptr<T>`로 넣습니다. 타입 하나가 이런 인터페이스를 32개 넘게 구현하면 이유를 남기고 멈춥니다(`type that implements more than 32 interfaces whose values package variables hold`).
  - 이런 인터페이스를 구현하는 타입과, 그 값을 담으면서 스스로 패키지 변수이거나(`var commands = &Registry{..}`) 패키지 변수의 필드와 원소 안에 든 구조체(`app.commands`, issue #231), 이런 것이 포인터로 가리키는 구조체(`type help struct{ reg *Registry }`)에서는 리시버의 종류가 아니라 메서드가 하는 일이 `&self`와 `&mut self`를 정합니다(어느 타입인지는 IR `by_effect`, 하는 일은 `writes_receiver`). 그 밖의 타입은 위 규칙대로 리시버의 종류를 따릅니다. 포인터 리시버라도 읽기만 하면 `&self`이고, 그래서 자기가 든 registry를 훑는 `help` 명령이 자기 자신을 다시 빌려도 됩니다. 값 리시버라도 복사본이 나눠 갖는 map이나 슬라이스를 바꾸면 `&mut self`입니다(그 메서드가 값 자체에 대입하는 것은 Go에서 복사본만 바꾸므로 지역 변수에 두라고 뼈대에 적음). 지역 변수에 담은 부분(`words := l.words`, `for _, row := range b.cells`)은 그 변수로 무엇을 하는지까지 봅니다. 모르는 쓰임은 바꾸는 것으로 봅니다.
  - 도는 동안 같은 값의 메서드가 다시 불릴 수 있고(IR `reentrant`. 패키지 변수에 둔 함수 리터럴 `var dispatch = func(name string) { commands[name].Run() }`이나 메서드 값 `run := commands[name].Run`을 거치는 것도 셉니다), 그 타입에 자기 값을 바꾸는 메서드가 있으면 포인터 리시버 메서드는 포인터를 그대로 받습니다: `pub fn run(this: &go::Ptr<Help>, ..)`. 자기 필드를 바꾼 뒤 registry를 훑어 자기 `Help()`까지 부르는 명령(`help -l`), 읽기만 하면서 모든 명령의 `Reset()`을 부르는 명령, `r.calls++`를 하고 명령을 부르는 `Registry.Dispatch`(그 명령이 `commands.Names()`를 읽음)가 그렇습니다. 모델은 필드를 읽고 쓸 때만 짧게 빌립니다(`this.borrow_mut().long = true`). 그 포인터를 받는 함수의 매개변수도 `&go::Ptr<Help>`입니다. 자기 리시버를 보관하는 메서드(`func (c *count) Register(name string) { commands[name] = c }`, IR `keeps_receiver`)도 포인터를 그대로 받고, 그 메서드를 부르는 데 쓰이는 인터페이스는 패키지 변수가 담지 않아도 `Rc<dyn Trait>`로 둡니다.
  - 그래도 남는 다시 부르기는 `RefCell already borrowed` 패닉으로 멈춥니다. 출력이 조용히 달라지지는 않습니다. 값 리시버 메서드가 도는 동안 같은 값을 바꾸는 메서드가 불리는 경우, 공유하지 않는 인터페이스의 메서드나 `String()`처럼 런타임이 부르는 메서드가 registry를 훑는 경우입니다.
  - registry가 다른 구조체의 필드에 들어 있거나(`var app = &App{commands: Registry{..}}`) 값인 패키지 변수면(`var reg Registry`) 그것만 가리키는 포인터가 없어 `this: &go::Ptr<Registry>`를 받지 못합니다. 포인터 필드(`reg *Registry`)도 그 타입을 모델이 정하므로 같습니다. 같은 타입을 가리키는 포인터 변수가 따로 있어도 같습니다. 읽기만 하는 메서드는 `&self`라서 `app.commands.Names()`를 부르는 `help`는 그대로 돕니다. 메서드가 도는 동안 그 값을 다시 쓸 수 있고 둘 중 하나가 값을 바꾸면(`r.calls++`를 하고 부른 명령이 `app.commands.Names()`나 `app.title`을 읽음, 명령이 `app.commands.Add(..)`를 부름) 패닉으로 끝날 프로그램이므로 이유를 남기고 멈춥니다(`registry that is not behind a pointer, used again while one of its methods runs, which one of them changes`, `frontends/go/inplace.go`). 다시 쓰는지는 그 메서드에서 닿는 함수가 그 값을 가진 패키지 변수를 읽는지, 그 타입을 가리키는 포인터를 필드나 패키지 변수에서 꺼내 넘어가는지로 봅니다. 어느 갈래가 도는지는 가리지 않습니다. `var commands = &Registry{..}`처럼 포인터 변수로 두면 옮깁니다.
    - 포인터를 넘어가는 것은 그 너머의 필드를 읽거나 쓰는 것, 메서드를 부르는 것, 함수에 넘기는 것입니다(`c.parent.runs++`, `for _, s := range c.subs { s.Run() }`, `show(g.r)`. 지역 변수에 먼저 담아도 같음). 다른 자리에 옮기기만 하는 것은 아닙니다: 대입, `append`, `len`, `nil`과 비교, 다른 값에 넣기(`c.subs = append(c.subs, s)`, `Group{r: g.r}`), 그 메서드가 꺼내서 바로 돌려주는 것. 아무 함수도 부르지 않는 메서드는 자기 타입의 포인터를 넘어가도 멈추지 않습니다(`last := c.subs[0]; last.parent = nil`. 자기 자신을 가리키는 포인터일 때만 겹치고, 그때는 위의 패닉으로 끝남). 자기를 담은 값의 포인터(`r.app.title = ..`)를 넘어가면 멈춥니다. 그래서 하위 명령의 나무(`subs []*Command`)에 더하는 `Add`는 멈추지 않습니다. 넘어간 포인터가 자기 자신인지는 가리지 않으므로, 자기를 바꾸고 다른 함수도 부르는 메서드가 하위 명령에 닿으면(`c.runs++; c.subs[0].Run()`) 겹치지 않아도 멈춥니다(알려진 한계).
    - 같은 타입의 registry가 둘이면(`var root, remote Group`. `root`의 명령이 `remote.Dispatch(..)`를 부름) 명령의 타입마다 어느 변수에 담기는지를 봅니다(`frontends/go/apart.go`). 명령을 만드는 리터럴이 모두 한 변수에 바로 담기고(`root.Add("remote", remoteCmd{})`, `root.cmds["remote"] = &remoteCmd{}`, 그 변수의 초기값), 프로그램 어디서도 담긴 명령이나 그것이 든 값을 꺼내 다른 자리에 옮기지 않을 때만 그 명령이 다른 변수에는 없는 것으로 봅니다. 그 밖에는 두 변수가 서로의 명령을 가진 것으로 보고 멈춥니다: 명령을 지역 변수에 먼저 담거나(`c := remoteCmd{}; root.Add("remote", c)`) 만드는 함수가 돌려주는 것(`newRemote()`), 명령을 꺼내 돌려주는 메서드(`func (g *Group) Get(name string) Command`), 여러 명령을 받는 `Add(cs ...Command)`, 같은 타입의 변수가 16개를 넘는 것(알려진 한계).
  - `Rc<dyn Trait>`로 둔 값에는 타입 스위치나 타입 단언(`c.(*help)`)을 쓸 수 없습니다. 멈추는 검사가 없으므로 모델이 옮기지 못하면 컴파일이나 검증에서 실패합니다(알려진 한계).
  - registry에 넣는 값의 필드에 담은 슬라이스나 map을 다른 곳에서도 쓰고, 둘 중 하나가 그것을 바꾸면 멈춥니다(`slice or map shared with a value that package variables hold, which one of them changes`, 다른 곳에도 담은 포인터를 돌려주는 함수가 있으면 `package variables or a returned pointer hold`). Go에서는 `addCmd{items}`와 `countCmd{items}`가 같은 map을 보지만 뼈대에서는 각자 복사본을 가지기 때문입니다. 패키지 변수나 메서드의 리시버가 가진 것은 담기만 해도 멈춥니다. 다만 한 번만 도는 자리에서 원소를 꺼내 담는 것 말고는 프로그램 어디서도 쓰지 않는 패키지 변수는 뺍니다(`for _, d := range table { register(&say{d.words}) }`). 한 번만 도는 자리는 `main`이나 `init`의 반복 밖이거나, 그런 자리에서 한 번 부르고 다른 데서는 이름이 나오지 않는 함수입니다(`setup()`). 그 변수의 초기값이 슬라이스나 map이 든 다른 변수나 그런 것을 돌려주는 프로젝트 함수를 쓰면(`var table = []map[string]int{items}`) 빼지 않습니다. 지역 변수와 매개변수는 담은 뒤에 다시 쓸 때 멈춥니다(담은 `if`의 `else`나 `switch`의 다른 `case`에서 쓰는 것은 함께 돌지 않으므로 빼고). 만들어서 넘기기만 하는 map(`m := map[string]int{}; register(&add{m})`)은 멈추지 않습니다. 함수가 돌려준 슬라이스나 map을 다른 곳도 가진 경우는 보지 못합니다(위 "알려진 빈틈").
  - 같은 map을 가진 지역 변수들은 하나로 봅니다(issue #231). `range`로 얻은 것(`for name, m := range groups { commands[name] = &addCmd{m} }`), 원소나 필드에서 꺼낸 것(`m := groups["x"]`), 담기 전에 다른 변수에도 둔 것(`seen := m`), 담은 것이 든 구조체나 배열을 복사한 것(`h := g`. map이 필드의 포인터 너머에 있어도 같음), 다른 값의 필드나 원소에 넣은 것(`cfg.items = m`, `groups["x"] = m`, `config{items: m}`), `any`에 넣었다가 꺼낸 것(`n := i.(map[string]int)`, 타입 스위치), `append(ms, m)`이나 `copy(ms, groups)`로 원소를 옮긴 슬라이스가 그렇고, 담은 뒤에 그중 하나로 담은 것에 닿으면 멈춥니다. 패키지 변수에도 둔 것(`last = m`)은 언제든 닿는 것으로 봅니다. 매개변수가 가리키는 값에도 넣은 것(`func setup(c *config) { .. c.items = m .. }`)은 부른 쪽이 읽는 것으로 보고, 부른 쪽이 바꾸는지는 보지 않습니다. `defer show(m)`의 인자는 함수가 끝날 때 닿는 것이고(`defer fmt.Println(len(m))`은 미리 계산하므로 아닙니다), `defer f.close()`는 그 메서드가 `f`에서 쓰는 부분에만 닿습니다. 이름 있는 결과를 주는 빈 `return`은 `return m`과 같습니다(한 함수에서 결과의 수와 빈 `return`의 수를 곱해 16,384를 넘으면 나머지는 세지 않고, 그런 결과에서 담은 것은 멈춤). 함수 값에 인자로 넘긴 것(`makers[name](items)`)은 그 타입의 함수 리터럴과 값으로 쓰인 함수가 담는지 봅니다.
  - 담은 것에 닿는지는 쓰는 부분의 타입으로 정합니다. 글자나 숫자인 필드(`cfg.title`), 타입이 다른 필드(`cfg.seen["q"] = true`), 같은 자리에 다른 map을 넣는 것(`groups["x"] = other`), 원소를 담은 뒤의 `len(groups)`, 이름만 읽는 `for _, g := range groups { fmt.Println(g.name) }`은 닿지 않습니다. 배열 변수에 새로 대입하는 것(`sizes = [3]int{7}`)은 제자리에 쓰므로 `sizes[:]`를 담은 뒤면 닿습니다. 타입이 같으면 어느 필드나 원소인지는 가리지 않아서 `groups["y"]`도 닿는 것으로 봅니다. 바퀴마다 다른 원소를 담는 반복은 뺍니다: `for k := range words { ws := words[k]; sort.Strings(ws); register(k, &say{ws}) }`. 키를 한 번씩만 모아 정렬한 슬라이스나 `slices.Sorted(maps.Keys(words))`를 도는 것도 같습니다. `words`가 그 함수의 지역 변수이고, 원소가 안에 슬라이스나 map을 더 담지 않은 슬라이스나 map이며(`map[string][]string`, `map[string]map[string]int`), 원소를 모두 넣는 자리에서 새로 만들어(`words[k] = append(words[k], w)`) 두 키가 같은 것을 가질 수 없을 때만 그렇게 봅니다. 원소가 구조체이거나 안에 map이 더 있으면 만든 뒤에 두 원소에 같은 map을 넣을 수 있으므로(`groups["a"].items = one; groups["b"].items = one`) 바퀴마다 다른 원소로 보지 않습니다.
  - 다음은 보지 못합니다. 이때는 멈추지 않고 복사하므로 출력이 조용히 달라질 수 있습니다.
    - 원소의 주소를 돌려주는 함수로 바꾸는 것(`r := find(all); r.n = 7`. `p := &all[0]; r := p`는 봅니다)과, 원소가 포인터인 슬라이스나 map(`[]*item`)에서 꺼낸 포인터로 바꾸는 것(`p := all[0]; p.n = 7`. 이런 필드의 타입은 모델이 정합니다).
    - `append`의 결과가 같은 배열을 쓰는 것(`ys := append(xs, 1)`), `slices.Collect(maps.Values(groups))`나 `for m := range maps.Values(groups)`로 얻은 원소.
    - 주소로 넘겨 그 안에서 담는 것(`setup(&cfg)`, `setup(&m)`), 한 호출의 두 인자에 같은 map이 든 것(`both(group{items: m}, add{m})`. `setup(m, m)`은 그 함수가 담은 뒤에 다른 매개변수를 쓸 때만 멈춤), 값으로 쓴 제네릭 함수와 메서드 식(`T.Method`)에 넘긴 것.
    - 패키지 변수에 둔 함수 리터럴(`var setup = func(m map[string]int) { .. }`)의 본문에서 담는 것, 가지고 있던 map을 돌려주는 클로저(`get := func() map[string]int { return m }`).
    - map이 든 값을 인터페이스에 담거나(`var h holder = cfg; h.fill()`) 메서드 값으로 둔 것(`f := cfg.fill`), 메서드가 리시버의 map을 읽기만 하는 명령에 담고 난 뒤 부른 쪽이 바꾸는 것(`cfg.setup(); cfg.items["q"] = 1`).
    - 별칭의 별칭이 네 번 넘게 이어진 매개변수나 패키지 변수.
    - `return n` 뒤에 `defer`가 이름 있는 결과를 바꾸는 것(`func build() (m map[string]int) { defer func() { m["q"] = 1 }(); n := map[string]int{}; register("s", &show{n}); return n }`).
    - 함수에 바로 넘긴 리터럴에 넣은 것(`setup(conf{items: m})`, `all([]map[string]int{m})`. 그 함수가 담은 뒤에 `m`을 씀).
    - 넘겨받은 map을 패키지 변수에 두는 함수(`func remember(m map[string]int) { last = m }`)에 넘긴 뒤 담은 것. `last`로 닿는 것을 보지 못합니다.
  - 바뀌지 않는 변수의 셀은 값 전체를 `Rc` 하나로 둡니다(`pub fn registry() -> Rc<HashMap<String, Rc<dyn Handler>>>`). 읽을 때마다 map을 복사하지 않습니다. 바뀌는 변수는 다른 변수처럼 상태(`REGISTRY_STATE`)입니다.
  - 이런 인터페이스를 오류 없이 돌려주는 함수가 nil을 줄 수 있으면(`h, ok := registry[name]; return h, ok`, IR `may_be_nil`) 시그니처는 모델이 정합니다(`Option`).
  - 메서드의 타입을 규칙이 옮기지 못하는 인터페이스는 모델이 `Clone`인 열거형으로 씁니다. 셀과 상태는 그 이름을 씁니다(`HashMap<String, Formatter>`). 뼈대만 볼 때(`--skeleton-only`)는 빈 타입을 대신 둡니다.
- 상수: 리터럴 값의 상수와 코드가 바꾸지 않는 리터럴 패키지 변수는 규칙이 `pub const`로 씁니다. `var ErrX = errors.New("...")`는 런타임의 sentinel을 돌려주는 함수로 규칙이 씁니다(매번 같은 값이라 `errors.Is`가 찾습니다). 그 밖의 패키지 변수는 아래 "패키지 변수 초기화"를 따릅니다.
- `src/main.rs`는 각 패키지의 `init`을(한 파일에 여러 개면 적힌 순서대로 모두) Go의 패키지 초기화 순서로 부른 뒤 `main`을 부르고 종료 코드 0으로 끝납니다. Go 프로그램이 `main`에서 돌아온 것과 같습니다.
  - 패키지 초기화 순서(issue #60): Go 1.21 이후 스펙은 모든 패키지를 import path로 정렬한 목록에서, 아직 초기화하지 않았고 import가 모두 초기화된 첫 패키지를 반복해서 고릅니다. Go 1.27.5는 이것을 "초기화할 것이 있는 패키지"에만 적용합니다. 컴파일러는 본문이 있는 `init`, 정적 데이터로 쓰지 못하는 패키지 변수, 또는 그런 패키지의 import가 있는 패키지에만 init task를 만들고(`cmd/compile/internal/pkginit`), 링커는 task만 위 규칙으로 정렬합니다(`cmd/link/internal/ld/inittask.go`, 이름은 `objabi.PathToPrefix(path)`, main은 `main`). 그래서 초기화할 것이 없는 패키지(`unicode/utf8`, 상수와 리터럴만 있는 프로젝트 패키지)는 그것을 가져오는 패키지를 붙잡지 않습니다.
  - 프런트엔드가 표준 패키지까지 import를 따라가 이 순서를 계산해 프로젝트 패키지의 순위(`init_rank`)를 매기고, 뼈대는 그 순서를 씁니다. 표준 패키지의 task 여부는 GOROOT 소스에서 판정합니다(runtime을 가져오면 항상 task가 있습니다).
  - 변수를 정적 데이터로 쓸지는 컴파일러가 정합니다(`var n = calc()`도 인라인되면 정적입니다). 여기서는 상수, nil, 그것들로 된 배열·슬라이스·구조체 리터럴만 확실히 정적으로 보고 map 리터럴만 확실히 코드로 봅니다. 나머지가 있는 패키지는 두 경우를 모두 계산하고, init이나 그런 변수가 있는 프로젝트 패키지들의 상대 순서가 달라지면 범위 밖으로 멈춥니다(`package initialization order that depends on which variables the Go compiler initializes without code`). 이렇게 판단할 수 없는 패키지(표준 패키지 포함)가 8개를 넘으면 경우가 256가지를 넘으므로 비교하지 않고, 초기화할 것이 있는 프로젝트 패키지가 모두 같은 이유로 멈춥니다.
  - Go 1.27.5로 확인한 예(16가지 구성에서 같음): main이 `x`, `y`를 가져오고 `x`가 `z`와 `os`를 가져오면 `y z x main`입니다. `x`가 `unicode/utf8`만 가져오면 스펙 문구로는 `y x`지만 Go는 `x y`입니다. `x`가 `map` 변수가 있는 `z`를 가져오면 `y x`입니다.
- 패키지 변수 초기화(issue #64, #55·#60을 대신함): Go는 초기값이 있는 패키지 변수를 모두 `main` 전에 `go/types`의 `Info.InitOrder` 순서로 한 번 계산합니다. 뼈대도 이것이 기본입니다.
  - 기본: 규칙이 값을 thread_local `OnceCell`에 두는 `pub fn verbose()`를 쓰고, 모델은 값만 `init_value_of_verbose`에 씁니다. 코드가 바꾸는 변수는 규칙이 상태(`VERBOSE_STATE: RefCell<T>`)를 선언하고, 모델은 처음 값을 `pub fn verbose() -> T`에 씁니다.
  - `src/main.rs`는 패키지마다(위 패키지 초기화 순서로) 그 패키지의 변수를 InitOrder 순서로 계산한 뒤(셀은 `pkg::verbose()`, 상태는 `pkg::VERBOSE_STATE.with(|_| ())`) `init`을 부릅니다.
  - 예외(`plain`): 초기값이 언제 계산해도 같은 변수만 나중에 계산합니다. 초기값이 없거나 상수 식이거나, 타입이 공유하는 것을 담지 않고(기본 타입, 함수, 그것들로 된 배열·구조체) 다음 조각으로만 된 경우입니다: 상수, 리터럴, 함수와 함수 리터럴(본문은 그때 돌지 않습니다), 복합 리터럴, 포인터를 거치지 않는 필드 선택, 패닉하지 않는 연산자와 변환, `len`·`cap`·`min`·`max`·`real`·`imag`·`complex`. 패키지 변수, 호출, 인덱스, 자르기, 역참조, 타입 단언, 상수가 아닌 값으로 나누기·시프트, 인터페이스 비교, 슬라이스를 배열로 바꾸는 변환은 넣지 않습니다. Go에서는 `main` 전에 패닉해 아무것도 찍지 않는데, 나중에 계산하면 그 전에 찍은 출력이 남기 때문입니다. 코드가 바꾸지 않으면 읽을 때마다 계산하고(리터럴이면 `pub const`), 바꾸면 처음 쓸 때 상태로 한 번 계산합니다. 슬라이스·map·포인터·인터페이스 값은 표준 함수가 받아 가리키는 것을 바꿀 수 있고 분석이 그것을 보지 못하므로, 코드가 바꾸지 않아도 `main` 전에 계산하는 셀입니다.
  - 그래서 표준 코드가 포인터 너머로 바꾸는 값도 Go와 같습니다: `var maxItems = flag.Int("n", 100, ..)`, `var warnAt = *maxItems * 8 / 10`이면 `-n 50`에서도 Go처럼 `warnAt`은 80입니다(쓸 때 계산하면 40). 코드가 바꾸는 변수를 읽는 초기값(`var limit = base * 2`, issue #60)도 같은 이유로 `main` 전에 계산합니다.
  - "바꾼다"는 다른 패키지의 쓰기도 셉니다: `conf.Base = 1`, `conf.Count++`, `conf.Items[0] = 9`, `conf.Table["k"] = 1`, `&conf.Ptr`(issue #64, PR #54부터 있던 빈틈). 다음도 바꾸는 것으로 셉니다(PR #66 리뷰).
    - 배열 자르기(`arr[:]`): 주소를 가져가는 것과 같아서, 그 슬라이스로 쓰면(`utf8.EncodeRune(buf[:], r)`) 배열이 바뀝니다.
    - range 절 대입(`for idx, last = range items`)
    - 슬라이스나 map을 런타임이 `&mut`로 받는 표준 함수(정렬과 `slices.Reverse`, `utf8.EncodeRune`, 파일의 `Read`, `fmt.Scan` 계열이 읽어 넣는 인자)에 넘긴 것, 보관하는 표준 함수(아래 목록)·함수 값·인터페이스 메서드·다른 슬라이스나 map 타입으로의 변환에 넘긴 것. `strings.Join`, `fmt.Println`처럼 읽기만 하는 표준 함수는 바꾸는 것으로 세지 않습니다(PR #66 2차 리뷰). 패키지 변수에만 적용하므로 매개변수 타입은 그대로입니다.
  - 패키지 변수의 주소는 호출 동안 빌려줄 때만 변환합니다(PR #66 리뷰 1·2차, `checkAddresses`). 뼈대는 패키지 변수마다 셀이나 상태를 따로 두고 `go::Ptr`은 자기 값을 가지므로, 주소가 호출 밖에 남으면 별칭이 깨지기 때문입니다. 예: `var x = start(); var p = &x`나 `var p = addr()`(`addr`가 `&x`를 돌려줌)에서 `*p = 5`면 Go는 `5 5`인데 변환하면 `10 5`가 됩니다.
    - 대상: 패키지 변수나 그 일부(필드, 원소, 포인터 너머)의 `&`, 배열 자르기(`arr[:]`, 배열 포인터 `ptr[:]`), 포인터 리시버 메서드를 변수에 묶은 것(`ctr.Inc`는 `&ctr`). `&T{..}`는 새 값이라 대상이 아닙니다.
    - 허용(빌려주기): 메서드 호출의 리시버(`ctr.Inc()`), 인자를 보관하지 않는 표준 함수에 바로 넘긴 인자(`utf8.EncodeRune(buf[:], r)`, `fmt.Println(&cfg)`, 내장 `copy`·`len`·`cap`·`clear`, `append(dst, arr[:]...)`, 문자열로의 변환), 그 매개변수를 보관하지 않는 프로젝트 함수에 바로 넘긴 인자(`sum(&items)`). 이런 주소는 호출 동안 상태를 빌려주는 Rust 참조(`&mut T`, `&mut [T]` 등)로 옮길 수 있습니다.
    - 프로젝트 함수의 매개변수(메서드의 리시버도 같습니다)는 본문에서 역참조, 필드 접근, 인덱스, `range`, 비교, 함수 값 호출, 위 허용 자리로만 쓰이면 보관하지 않는 것입니다. 다른 프로젝트 함수로 넘기면 그 함수를 같은 방법으로 봅니다. 자기 자신을 다시 자르는 것(`s = s[1:]`)은 됩니다. 매개변수를 읽는 함수 리터럴은 그 리터럴도 허용 자리에 있어야 합니다(`sort.Slice(s, func(i, j int) bool { return s[i] > s[j] })`). 모든 매개변수를 한 번에 고정점으로 판정합니다(issue #67): 각 본문이 스스로 보관하는지와 어느 매개변수로 빌려주는지를 먼저 보고, 보관하는 매개변수나 본문을 찾지 못한 함수로 (사슬이나 순환을 거쳐) 빌려주면 보관하는 것으로 봅니다. 그래서 자기 자신에게만 다시 넘기는 재귀(`fill(c, n-1)`)는 변환되고, 순환 안에 보관하는 함수가 있으면 멈춥니다.
    - 그 밖(반환, 대입의 오른쪽, 복합 리터럴, 지역 변수에 묶기, 함수 값·인터페이스 메서드·메서드 표현식·가변 인자에 넘기기, 보관하는 표준 함수와 프로젝트 함수에 넘기기)은 `address of a package variable kept beyond the call that borrows it`로 멈춥니다. 함수 본문 안이든 초기값 안이든 같습니다.
    - 보관하는 표준 함수: `flag.StringVar`·`IntVar`·`Int64Var`·`BoolVar`·`Float64Var`, `bufio.NewReader`·`NewScanner`·`NewWriter`, `bufio.Scanner`의 `Buffer`·`Split`, `errors.Join`, `fmt.Errorf`. 런타임에 새 표준 함수를 넣을 때는 인자를 보관하는지 보고 이 목록(`keepsArgs`)에 넣어야 합니다.
    - 예외(issue #67): 패키지 변수 자체의 주소(`&name`, 필드나 원소가 아님)가 `flag.StringVar`·`IntVar`·`Int64Var`·`BoolVar`·`Float64Var`의 첫 인자로만 쓰이면(`var name string`, `flag.StringVar(&name, "name", ..)`) 그 변수를 런타임의 공유 포인터 `go::Ptr<T>` 하나로 둡니다(IR `flag_target`). 셀(`pub fn name() -> go::Ptr<String>`)이 한 번 만든 포인터를 돌려주고, flag 등록은 `go::flag::string_var(&name(), ..)`, 읽기는 `name().get()`, 대입은 `name().set(v)`입니다. 그래서 `flag.Parse`가 쓴 값을 모든 읽기가 봅니다(`-name=y`면 Go처럼 `y`). 초기값이 없으면(Go의 0값) 또는 리터럴이면 규칙이 쓰고, 그 밖은 모델이 씁니다. 초기값은 다른 변수처럼 `main` 전에 Go 순서로 계산합니다. 같은 변수의 주소를 다른 곳에도 쓰면(`bump(&level)`) 상태와 공유 포인터를 함께 둘 수 없으므로 flag 호출에서 멈춥니다. 필드(`flag.IntVar(&opts.Count, ..)`)는 구조체 안에 공유 포인터를 둘 수 없으므로 멈춥니다. `Int64Var`는 런타임의 `int_var`로 옮깁니다.
    - 지역 변수의 주소는 이 규칙의 대상이 아닙니다. 본문 번역(4단계 B)이 다룹니다.
  - 슬라이스·map을 담는 초기값이 그런 값을 담는 패키지 변수를 읽고(`var b = a`, `items[1:]`, `Config{Paths: paths}`, `f(a)`), 둘 중 하나를 코드가 바꾸는 경우도 별칭이 깨지므로 멈춥니다: `package variable whose initial value shares a slice or map with a package variable the code changes`. 둘 다 바뀌지 않으면 어느 쪽으로 읽어도 같으므로 멈추지 않습니다.
  - `error` 변수는 초기값 전체가 `errors.New(상수 문자열)` 하나일 때만 규칙이 sentinel로 씁니다. 감싼 호출(`logged(errors.New(..))`), `fmt.Errorf`의 인자, 주석 속 `errors.New`는 다른 변수처럼 `main` 전에 계산합니다(PR #66 리뷰, PR #54부터 원본 텍스트에서 찾던 것을 프런트엔드가 AST로 판정).
  - 포인터 타입은 런타임의 공유 포인터 `go::Ptr<T>`입니다(`flag` 함수가 돌려주는 것). 코드가 가리키는 값만 바꾸면(`*verbose = true`) 셀이 같은 공유 포인터를 돌려주므로 모든 읽기가 그 값을 봅니다(issue #60). 변수 자체에 다른 포인터를 넣으면(`verbose = new(bool)`) 상태가 됩니다.
  - 규칙이 셀이나 상태의 타입을 정하지 못하는 변수(함수 값, `any`, 이름 없는 인터페이스, 표준 라이브러리의 인터페이스 등)는 `main` 전에 계산할 수 없으므로 범위 밖으로 멈춥니다(`package variable computed before main whose type the rules cannot write`). 모르면 멈춘다는 원칙입니다. 계산되지 않으면 flag 등록 같은 부작용의 순서가 조용히 달라지기 때문입니다.
  - 한 식이 여러 변수를 정하는 선언(`var x, y = two()`, `var v, ok = m["k"]`)은 InitOrder에 변수마다의 자리가 없어 범위 밖입니다.

규칙이 옮기지 못하는 것(모델이 정하고 이유를 알림에 적음): 제네릭 타입과 함수, 함수 값, `interface{}`/`any`, 포인터 필드, 정수·문자열·bool이 아닌 map 키, 런타임에 없는 표준 타입.

## 런타임 `src/go.rs`

변환된 크레이트에 `src/go.rs`와 `src/go/*.rs`로 들어갑니다. 허용 크레이트만 쓰고 `unsafe`가 없습니다. 크레이트가 edition 2021이므로 let chain을 쓰지 않습니다.

- `fmt`: `go::printf!`, `go::sprintf!`, `go::fprintf!`, `go::println!`, `go::errorf!`. 인자는 `go::v(&x)`로 넘깁니다. 동사, 플래그, 폭, 정밀도, `%v`/`%+v`/`%#v`/`%T`/`%q`/`%x`, 잘못된 동사(`%!d(string=x)`), 인자 부족과 남음을 Go와 같게 찍습니다. map은 키 순서로 찍습니다.
  - 읽기(`scan.rs`, issue #312): `go::fmt::fscan`, `fscanln`, `fscanf`와 `sscan`, `sscanln`, `sscanf`. Go의 `fmt/scan.go`를 순서대로 옮긴 것이라 돌려주는 개수, 오류 문구, 값을 읽지 못했을 때 읽다 만 자리가 같습니다. `fmt.Scan(&n)`은 Go에서도 `fmt.Fscan(os.Stdin, &n)`이므로 `go::fmt::fscan(&mut go::os::stdin(), &mut [&mut n])`입니다.
  - `os.Stdin`에서 바로 읽으면 호출마다 한 글자를 더 읽고 버립니다(`5,6`을 `fmt.Scan` 두 번으로 읽으면 5와 6). `bufio.Reader`에서는 그 글자가 남습니다. 둘 다 Go와 같습니다.
  - 이 모듈과 쓰는 법은 `fmt.Scan` 계열을 부르는 프로그램의 프롬프트에만 넣습니다(IR의 `library_calls`, `skeleton::RUNTIME_GO_SCAN`). 다른 프로그램의 프롬프트는 그대로입니다.
  - `tests/go_scan.rs`가 Go로 기록한 원본과 런타임을 비교합니다. 고정한 씨앗으로 만든 입력 6000줄을 문자열과 `bufio.Reader`에서 읽어 개수, 오류, 값, 남은 바이트를 보고, `os.Stdin`과 `bufio.Reader`, `bufio.Scanner`를 번갈아 읽는 케이스 40개와 이름 붙인 케이스를 봅니다.
- `strconv`: `Itoa`, `Atoi`, `ParseInt`/`ParseUint`/`ParseFloat`/`ParseBool`(Go의 `NumError` 문구), `FormatInt`, `FormatFloat`(최단 표현 포함. 최단 표현 둘이 똑같이 가까우면 끝자리가 짝수인 쪽, issue #196), `Quote`, `QuoteRune`, `Unquote`, `AppendInt` 등
- `strings`, `unicode`, `unicode/utf8`: Unicode 17.0.0 표(`tables.rs`, `gen_tables.go`로 Go 1.27.5에서 생성)
- `bufio`: `Scanner`(Go의 버퍼 성장, `ErrTooLong`, 마지막 줄 처리), `Reader`, `Writer`. `Writer`는 drop하거나 exit해도 flush하지 않습니다(Go와 같습니다).
- `os`: `Args`, `Exit`, `Getenv`, `ReadFile`, `Open`, `Stdin`/`Stdout`/`Stderr`(버퍼링 없음. `Stdin`도 `std::io::stdin`의 8 KiB 버퍼를 거치지 않아, 리더나 스캐너를 새로 만들 때 이어지는 자리가 Go와 같습니다)와 `rt_` 쓰기 함수. 오류 문구는 Go의 `PathError`(`open x: no such file or directory`)와 같습니다.
- panic으로 끝나기(issue #313): Go는 미룬 호출(`defer`)을 부른 뒤 표준 오류에 `panic: <글>`을 쓰고 종료 코드 2로 끝납니다. Rust의 `panic!`은 먼저 `thread 'main' panicked at ...`을 쓰고 101로 끝납니다. `src/main.rs`가 `init`들보다 먼저 `go::end_panics()`를 불러 Go처럼 끝나게 합니다.
  - 글은 모델이 `panic!`에 쓴 것 그대로이고, 둘째 줄부터 탭을 붙입니다. Rust가 스스로 멈춘 것은 Go의 문구로 바꿉니다: 범위 밖 읽기(`runtime error: index out of range [5] with length 3`), 범위 밖 자르기, 0으로 나누기, nil 포인터(`None`의 `unwrap()`).
  - 미룬 호출이 다시 panic하면 `panic: first`와 `\tpanic: second`를 함께 씁니다.
  - 이어서 Go처럼 빈 줄과 `goroutine 1 [running]:`을 쓰고, 호출 목록 자리에는 변환된 코드의 자리(`src/main_go.rs:20:5`) 한 줄을 씁니다. 환경 변수 `GOTRACEBACK`이 `none`이나 `0`이면 Go처럼 이 부분을 뺍니다.
  - 다음은 Go가 멈추지 않거나 닿지 않는 자리라 변환의 실수입니다. Rust의 문구와 종료 코드 101로 남겨 원본의 panic과 구별합니다. 미룬 호출의 panic과 겹쳐도 101입니다.
    - 모델이 쓰지 않은 함수(`todo!()`), 닿을 수 없다고 쓴 가지(`unreachable!()`)
    - `RefCell`을 겹쳐 빌린 것, 글자 중간에서 자른 것(`&s[..n]`, `truncate`, `insert`, `drain`, `split_off`, `replace_range`)
    - 없는 키를 `m[&k]`로 읽은 것(Go는 0값), Go에서는 감기는 정수 계산의 넘침(`i64::MIN / -1`)
  - `main`이 아닌 스레드의 panic은 Rust가 하던 대로 둡니다. 고루틴은 변환 전에 멈추므로 규칙이 만드는 스레드는 없습니다.
  - `end_panics`는 `pub(crate)`이고 `Drop`이 함수 안에 있어 프롬프트의 런타임 개요에 나오지 않습니다.
- `errors`: `New`, `Is`, `As`, `Unwrap`, `Join`, `fmt.Errorf`의 `%w`. 오류 값은 `Rc<dyn ErrorValue>`이고 sentinel은 키로 같은 값을 돌려줍니다.
- `flag`: Go의 사용법 문구와 오류 문구, 오류면 종료 코드 2, `-h`는 0. 사용자 정의 `flag.Usage`를 지원합니다.
  - `flag.CommandLine`은 `go::flag::command_line()`이고, 그 `Output()`과 `SetOutput(w)`가 있습니다(issue #78). 다른 메서드(`flag.CommandLine.Parse` 등)는 런타임에 없어 멈춥니다.
  - Go 문서의 사용자 정의 사용법 모양 `fmt.Fprintf(flag.CommandLine.Output(), "Usage of %s:\n", os.Args[0])`이 이것을 씁니다.
  - 출력은 기본이 stderr이고, `SetOutput`이 있으면 그 writer입니다. 기본 사용법, `PrintDefaults`, `Parse`의 오류 문구가 모두 같은 출력으로 나갑니다. `Output()`이 돌려주는 값(`go::flag::Output`)은 `io.Writer`이고, 복제해도 같은 곳에 씁니다.
  - `SetOutput`은 writer를 가져갑니다. 프로그램이 나중에 다시 읽는 버퍼(`&b`)는 `Rc<RefCell<W>>`로 넘깁니다. 런타임의 `io::Writer`가 `Rc<RefCell<W>>`에도 구현되어 있습니다.
  - `tests/go_flag.rs`가 Go 1.27.5로 기록한 원본과 런타임 답을 케이스 15개로 비교합니다. 기본 출력과 `SetOutput(os.Stdout)` 각각에서 정상 실행, `-h`, `-help`, `--help`, 정의되지 않은 플래그, 잘못된 값, 빠진 인자를 보고, `flag.Usage`를 바꾸지 않은 기본 사용법도 하나 봅니다.
- `sort`, `slices`, `maps`, `cmp`, `math`: `math`의 `Log`, `Log10`, `Log2`, `Pow`, `Max`, `Min`은 Go의 알고리즘을 따릅니다(Go의 `Log(3)`은 1.0986122886681096으로, 시스템 `ln`과 마지막 비트가 다릅니다).

### Go 출력 대조 표

`src/skeleton/runtime_go/go_expected.go`(`//go:build ignore`)가 같은 입력을 Go 표준 라이브러리로 돌려 `expected.rs`를 씁니다. `tests.rs`가 같은 입력을 런타임으로 돌려 바이트 단위로 비교하고, 다른 것을 모두 모아 보여 줍니다. 표는 Go 1.27.5 출력 그대로 커밋합니다. 다시 만들려면:

```
cd <빈 임시 폴더>
GOTOOLCHAIN=local GOPROXY=off CGO_ENABLED=0 GOWORK=off go run <저장소>/src/skeleton/runtime_go/go_expected.go > <저장소>/src/skeleton/runtime_go/expected.rs
```

### 알려진 한계

- UTF-8이 아닌 글자(issue #103): Go의 `string`은 바이트열이라 UTF-8이 아닌 바이트(Latin-1, CP949로 저장한 파일 등)를 그대로 둡니다. 런타임은 `string`을 Rust `String`으로 옮기므로 담지 못합니다. 입력이 올바른 UTF-8이고 글자 중간에서 자르지 않으면 차이가 없습니다. 입력이 올바라도 달라지는 것은 프로그램이 UTF-8이 아닌 바이트를 스스로 만들 때입니다(issue #166). 셋이 있습니다. 소스에 쓴 상수(`"\x89PNG"`)는 이유를 남기고 멈춥니다(위 "범위 밖"). `sb.WriteByte(c ^ 0x80)`이나 `string([]byte{0xff})`로 만든 글은 그 바이트가 U+FFFD로 바뀌고, 쓴 것의 이름을 안내합니다(아래). `strconv.Unquote`에 준 `"\xff"`와 `'\xff'`는 Go가 1바이트 문자열을 주고 런타임은 `invalid syntax` 오류를 돌려줍니다(`"\xea\xb0\x80"`처럼 이어서 UTF-8이 되는 것은 Go와 같습니다). 정한 크기로 나눠 읽은 조각을 글로 바꾸면(`n, _ := r.Read(buf)` 뒤의 `string(buf[:n])`) 올바른 UTF-8도 조각 경계에 걸린 글자가 U+FFFD 여러 개가 됩니다(3바이트인 `가`가 1바이트와 2바이트로 나뉘면 셋).
  - `Scanner.Text`, `Reader.ReadString`, `os.Args`(`flag.Parse`가 읽는 인자도 같습니다), `[]byte`를 `%s`나 `%q`로 찍기: 잘못된 바이트가 U+FFFD(`ef bf bd`)로 바뀝니다(뒤가 잘린 글자는 묶어서 하나). 그래서 출력 바이트, `%q`와 `strconv` 오류의 문구, `len`이 원본과 다르고, 그렇게 읽은 글에 `utf8.ValidString`은 언제나 `true`입니다. `os.Getenv`와 `os.LookupEnv`의 값, `strings.Builder`에 `Write`나 `WriteByte`로 모은 바이트의 `String()`도 같습니다.
  - `fmt.Scan` 계열은 Go도 잘못된 바이트를 U+FFFD로 읽으므로 차이가 없습니다. `Scanf` 계열의 `%x`와 `%q`로 문자열을 읽을 때만 UTF-8이 아닌 글을 만들 수 있습니다.
  - 서로 다른 바이트가 같은 글이 됩니다. `caf\xe9`와 `caf\xe8`은 둘 다 `caf` 뒤에 U+FFFD가 붙은 글이라 `==`, map의 키, 허용 목록 비교에서 같은 값이 되고, `os.Args`로 받은 두 파일 이름은 한 파일을 가리킵니다. 비교 결과로 접근을 막거나 파일을 지우는 프로그램이면 UTF-8이 아닌 입력을 먼저 거절하도록 원본을 고친 뒤 옮깁니다. 거절은 `strings.ContainsRune(s, utf8.RuneError)`로 합니다. `utf8.ValidString(s)`은 옮긴 뒤 언제나 `true`라 막지 못합니다.
  - `string(b)`(`b`는 `[]byte`)와 글자 중간을 자르는 `s[:n]`은 모델이 옮깁니다. 어떻게 옮겨도 결과가 `String`이라 원본의 바이트를 담지 못합니다.
  - 바이트로만 다루는 것은 같습니다: `Scanner.Bytes`, `os.ReadFile`, `io.ReadAll`로 읽어 `Write`로 쓰기.
  - 케이스가 UTF-8뿐이면 `compare`로 드러나지 않습니다. 그래서 `Scanner.Text`, `Reader.ReadString`, `os.Args`, `flag.Parse`, `os.Getenv`, `os.LookupEnv`, `strings.Builder`의 `Write`와 `WriteByte`(0x80보다 작은 상수만 쓰면 제외), `[]byte`에서 문자열로의 변환, `%x`나 `%q`로 문자열이나 `[]byte`를 읽는 `Scanf` 계열(형식이 상수가 아니면 포함) 중 하나라도 쓰는 프로젝트에는 프런트엔드가 쓴 것의 이름을 `frontend_notes`와 화면에 한 줄로 알립니다. `%s`나 `%q`로 찍는 `[]byte`, `s[:n]`, 타입 매개변수를 거친 변환, 프로젝트의 인터페이스로 부른 `Text()`, `strings.Builder`를 `io.Writer`나 `bufio.Writer`로 넘겨 쓴 바이트는 알리지 않습니다. 파일과 표준 입력으로 그런 입력을 받는 프로그램이면 그 입력을 케이스로 넣어 확인합니다. 인자와 환경 변수는 `case.toml`이 UTF-8만 담아서 케이스로 확인할 수 없습니다.
- 실수를 바탕으로 한 정의 타입(`type temp float64`)을 상수가 아닌 형식의 `Scanf` 계열로 읽을 때, 그 형식에 `%d`처럼 실수가 아닌 동사가 있으면 Go는 값을 읽고, 런타임은 `float64`에 쓴 것처럼 `bad verb '%d' for float64`를 돌려줍니다. 형식이 상수면 변환 전에 멈춥니다.
- `math.Exp`는 시스템의 `exp`를 씁니다. Go의 amd64 어셈블리와 일부 입력에서 마지막 비트가 다를 수 있습니다.
- 정렬이 불안정한 `sort.Slice`에서 같은 키의 순서, map 순회 순서에 따라 출력이 달라지는 프로그램은 범위 밖입니다(Go 자체도 실행마다 다를 수 있습니다).
- 트레이트 객체의 슬라이스를 읽기만 하는 매개변수(`&[Box<dyn T>]`)에서는 `&mut self` 메서드를 부를 수 없습니다. 이런 함수는 4단계 B에서 모델 응답 검사로 드러납니다.
- panic의 표준 오류는 `panic: <글>`까지만 Go와 같습니다. 고루틴의 호출 목록은 원본의 함수, 줄, 주소라 같게 쓸 수 없습니다. panic을 지나는 케이스는 `case.toml`에 `env = { GOTRACEBACK = "none" }`을 둡니다. 원본과 변환본이 모두 `panic: <글>`만 써서 표준 오류까지 비교합니다. `stderr = "ignore"`는 글에 주소가 나오는 panic(nil 포인터, 메서드 없는 구조체)에만 씁니다. 아래는 그래도 다릅니다.
  - nil 포인터는 Go가 주소를 담은 줄(`[signal SIGSEGV: ... pc=0x...]`)을 더 씁니다. 메서드 없는 구조체로 부른 `panic`도 주소를 씁니다(`panic: (main.T) 0xb9d58`).
  - `s[a:b]`에서 둘 다 범위 밖이면 Go는 `b`를, 변환본은 `a`를 적습니다. 슬라이스의 용량이 길이보다 크면 `with capacity`의 숫자가 다릅니다.
  - 미룬 호출은 모델이 `Drop`으로 옮긴 것만 panic 때도 불립니다. 나가는 자리마다 손으로 부른 것은 불리지 않습니다. 미룬 호출이 다시 panic하면 그보다 바깥의 미룬 호출은 부르지 않고 끝납니다.
  - nil map에 쓰면 Go는 `panic: assignment to entry in nil map`으로 끝납니다. 규칙은 map을 `HashMap`으로 옮기므로 변환본은 그대로 씁니다.
  - 스택이 넘치면 Go는 종료 코드 2, 변환본은 `SIGABRT`로 끝납니다.
  - `None`의 `unwrap()`과 범위 밖 읽기는 원본의 panic인지 변환의 실수인지 구별할 수 없어 모두 종료 코드 2입니다. 기록된 종료 코드가 2이고 `stderr = "ignore"`인 케이스(panic, `flag` 오류, `os.Exit(2)`)에서는 표준 출력과 파일이 같으면 이런 실수가 드러나지 않습니다.
  - 원본이 쓴 글이 꼭 `not yet implemented`이면(`panic("not yet implemented")`) 모델이 쓰지 않은 함수와 구별할 수 없어 101로 끝납니다. 뒤에 말이 붙은 글은 Go처럼 2입니다. 원본의 `panic("unreachable")`을 모델이 `unreachable!()`로 옮긴 자리도 닿으면 101입니다.

## 시험

- `tests/frontend_go.rs`: invstock을 읽은 IR, 파일 권한 기록, 범위 밖 구문 목록, 링크·타입 오류·`go.mod` 없음, UTF-8이 아닌 입력의 안내
- `tests/skeleton_go.rs`: invstock 뼈대의 타입과 시그니처, 인터페이스·포인터·`init` 규칙, 모델이 쓰는 타입의 메서드 이름(`tests/fixtures/skeleton/keyword-names-go`, 뼈대의 `cargo check`는 `tests/convert.rs`)
- `tests/skeleton_go_shared.rs`: 패키지 변수가 담는 인터페이스의 규칙, 리시버를 바꾸는지의 판정 70가지, 도는 동안 다시 불릴 수 있는 메서드의 시그니처, map을 나눠 갖는 명령 26가지, 여전히 멈추는 모양, 다른 곳에도 담은 값을 돌려주는 함수 167가지, 담는 순서를 바꾼 것, 그런 함수의 결과에 새 값을 넣는 것, n=2000과 타입·인터페이스 400개씩의 시간 시험
- `tests/go_registry.rs`: 값과 포인터를 섞은 registry, 모델이 쓰는 인터페이스, 도는 동안 자기 자신을 다시 부르는 명령, 읽기만 하는 값 리시버(패키지 변수 없음), 자신을 명령에 넘긴 뒤 돌려주는 생성자를 Go 1.27.5로 기록하고, 뼈대에 손으로 쓴 답을 채워 케이스마다 비교합니다. 답은 모델의 답과 같은 검사로 읽습니다.
- `src/skeleton/runtime_go/tests.rs`(lib 시험 `runtime_go`): Go 1.27.5 출력 대조 표
- `tests/go_panic.rs`: panic으로 끝나는 프로그램을 Go 1.27.5로 기록하고 런타임 답을 케이스마다 비교합니다. `panic(글)`과 `error`, 범위 밖 읽기와 자르기, 0으로 나누기, nil 포인터, `defer`, 미룬 호출의 panic과 `os.Exit`, `bufio.Writer`에 남은 것, `init`의 panic, 101로 남는 변환의 실수(미룬 호출과 겹친 것 포함), 다른 스레드의 panic을 봅니다.
- `tests/samples.rs`: invstock은 손으로 쓴 `reference-rust`가 없는 유일한 샘플입니다(`WITHOUT_REFERENCE`). 대신 녹화로 재현한 변환 결과를 비교합니다(아래 `tests/convert.rs`). 다른 샘플은 reference가 없으면 실패합니다. 한글 입력 케이스는 `hangul-items`입니다. Go의 `%-*s`는 폭을 문자 수로 셉니다. 이름을 자르는 `name[:t.Width-1]`은 바이트로 자르므로, 케이스의 한글 이름은 열 폭보다 짧게 둡니다(긴 한글 이름은 글자 중간에서 잘려 출력이 UTF-8이 아니게 됩니다).
- `tests/fill_go.rs`: Go 프롬프트(시스템 규칙, 런타임 개요, 패키지의 모든 파일)와 응답 검사의 Go 규칙(표준 입출력, `std::process`, `rt_` 이름, 권한 대조, 트레이트 블록), n=2000 시간 시험
- `tests/convert.rs`: 범위 밖 구문이 모델 호출 전에 멈추는 것, 그리고 `tests/replay/go-invstock`(issue #69에서 Go 프롬프트를 고친 뒤 다시 한 실제 변환의 녹화, LLM 호출 4회)을 재현해 invstock 31케이스를 모두 통과하는 것
- CI: Go 1.27.5를 설치하고, `record --check`로 invstock 케이스를 확인하며, 녹화로 재현한 invstock 변환을 `compare`하고, `convert --skeleton-only`로 invstock 뼈대를 `cargo check`합니다.
