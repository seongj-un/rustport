# C 변환

C 프로젝트의 `src/`를 Rust 크레이트로 옮기는 경로입니다. 전체 흐름, 옵션, 보고서, 격리는 TypeScript와 같으니 [convert.md](convert.md)를 먼저 보세요. 이 문서는 C에서 다른 점과 v1이 지원하는 범위를 적습니다. 결정의 근거는 3단계 명세(Hermes 결정 1~7)입니다.

지금(PR 3A)은 뼈대까지입니다. `--skeleton-only`만 받고, 함수 본문을 모델이 채우는 단계는 PR 3B에서 들어옵니다. `--skeleton-only` 없이 C 프로젝트를 주면 사용법 오류(종료 코드 2)로 멈춥니다.

```sh
target/debug/rustport convert samples/c/wordstat --out /tmp/wordstat-skel --skeleton-only --target-dir target/convert
```

## 단계

1. **프런트엔드** `src/frontend_c/`
   - clang(`clang-18`, 없으면 `clang`, `RUSTPORT_CLANG`로 절대 경로 지정)으로 `.c` 파일마다 구문 트리를 읽습니다. 명령은 `-Xclang -ast-dump=json -fsyntax-only`입니다.
   - 플래그는 `sample.toml`의 `[original] build`에서 가져옵니다. 구문 트리를 바꾸는 것만 남깁니다.
     - 남기는 것: `-std=`, `-D`, `-U`, `{src}` 안의 `-I`
     - 버리는 것: 경고, 최적화, `-o`, 링크 플래그
     - 사용법 오류로 멈추는 것: `{src}` 밖의 `-I`, `{src}/` 밖의 `.c` 파일, `-include` 같은 v1 밖 플래그
   - build 명령이 없으면 `src`의 `.c` 파일을 모두 `-std=c11`로 읽습니다.
   - 파일은 `./main.c`처럼 `./`를 붙여 넘깁니다. `@args.c`나 `-x.c` 같은 이름이 응답 파일이나 옵션으로 읽히지 않게 하려는 것입니다(issue #28).
   - 구문 트리는 최상위 선언을 하나씩 읽고, 프로젝트 파일(`src`의 `.c`와 `.h`)의 선언만 남깁니다. 시스템 헤더의 선언(트리의 대부분)은 읽는 즉시 버리므로 트리 전체를 메모리에 두지 않습니다.
   - 구문 트리 상한은 파일당 48 MB, 프로젝트 합계 192 MB입니다. wordstat의 가장 큰 트리는 4 MB가 안 됩니다. 매크로가 겹겹이 펼쳐지는 코드는 몇 줄로도 수백 MB를 만들므로, 상한을 넘으면 사용법 오류(종료 코드 2)로 멈춥니다.
   - c2rust(`c2rust-transpile`)를 같은 파일과 플래그로 돌립니다. 입력은 `compile_commands.json`입니다. 출력은 함수마다 잘라 `machine_translation`에 붙입니다.
     - 이 출력은 unsafe Rust입니다. 모델에게 보여 주는 참고일 뿐 크레이트에 넣지 않습니다(결정 2).
     - 찾는 순서는 `RUSTPORT_C2RUST`, `PATH`, `$CARGO_HOME/bin`(`~/.cargo/bin`)입니다.
     - 없거나 실패하면 참고 없이 진행하고 `frontend_notes`에 남깁니다. 보고서의 `frontend`에 `c2rust 없음` 또는 `(실패)`가 적힙니다.
   - 두 도구 모두 다른 프런트엔드처럼 `exec::run`으로 돌립니다. 빌드 자원 상한과 깨끗한 환경 변수를 쓰고, Landlock이 있으면 격리합니다.
     - 읽기: `src`, 시스템 폴더, 도구 파일 자체(`~/.cargo/bin`의 c2rust는 그 파일만)
     - 쓰기: 빈 임시 폴더 하나
2. **중간 표현** `src/frontend_c/build.rs`(`docs/ir.md`, `schema_version` 2 그대로)
   - `.c` 파일마다 모듈 하나를 만듭니다. 헤더의 선언은 이름이 같은 `.c` 파일의 모듈로 갑니다(`table.h`는 `table.c`). 같은 이름의 `.c`가 없는 헤더는 헤더 자체가 모듈이 됩니다. 여러 파일이 읽는 헤더도 한 번만 넣습니다.
   - 항목은 이렇게 옮깁니다.
     - 구조체는 `interface`
     - enum은 값이 정해진 `enum`
     - typedef는 `type_alias`
     - 파일 범위 변수는 `const`(`const`가 아니면 `mutated`)
     - 함수 정의는 `function`
   - 프로토타입과 시스템 헤더의 선언은 넣지 않습니다.
   - C 타입은 `c_int`(폭, 부호, 쓴 이름), `c_float`, `c_pointer`(가리키는 쪽이 `const`인지), `c_array`(크기, `[]`는 `null`)입니다. `FILE`은 `runtime`입니다.
   - `typedef struct { ... } point;`는 구조체 `point` 하나가 됩니다. `typedef struct rect rect;`도 마찬가지입니다.
   - `main`이 있는 파일이 `entry`입니다. 파일별 `#define`(include guard 빼고)은 `macros`에, 프로젝트 헤더 `#include "..."`는 `imports`에 남습니다.
   - clang은 위치의 파일 이름을 바뀔 때만 출력합니다. 그래서 `clang::Walker`가 트리를 글자 순서대로 따라가며 파일을 기억합니다.
3. **뼈대(규칙)** `src/skeleton/c_rules.rs`: 아래 "뼈대 규칙"
4. **런타임** `src/skeleton/runtime_c/mod.rs`: 생성 크레이트에 `src/c.rs`로 그대로 복사합니다. 아래 "런타임"

입력 규칙은 다른 언어와 같습니다. 변환은 `sample.toml`과 `<프로젝트>/src`만 읽고, `reference-rust/`는 읽지 않습니다. `src`나 그 안의 링크는 따라가지 않습니다.

## v1 C 범위

**범위 안**
- C11과, 표준 라이브러리 중 런타임 `src/c.rs`에 있는 것(아래 "런타임")과 모델이 Rust 타입으로 옮기는 문자열·메모리 함수(`strlen`, `memcpy`, `malloc` 등). 런타임에 없는 표준 함수는 범위 밖입니다(issue #28).
- 구조체, enum, typedef, 직접 만든 자료 구조(연결 리스트, 해시 테이블)
- 문자열과 바이트 처리, `printf` 형식 지정
- 파일 읽기(`fopen`의 `r`/`rb`)와 쓰기(`w`/`wb`/`a`/`ab`)
- `qsort`, 단순 콜백(함수 포인터 인자)
- `goto`, `static` 지역 변수

**범위 밖**: 프런트엔드가 `unsupported`에 위치와 함께 남깁니다. 결정 5와 6, 그리고 명세에 없어 정한 것입니다.
- 정의되지 않은 동작에 기대는 출력: 넘침, 범위 밖 접근, 해제 뒤 사용. 프런트엔드가 찾지 못하므로 문서로만 적습니다.
- 스레드(`<threads.h>`, `<stdatomic.h>`), 시그널(`<signal.h>`), `setjmp`(`<setjmp.h>`)
- 가변 인자 함수 정의(`variadic function definition`). 호출(`printf`)은 범위 안입니다.
- 함수 포인터 표를 쓰는 동적 디스패치(`function pointer table`: 함수 포인터의 배열)
- 인라인 어셈블리, 비트필드, 공용체(`union`), 이름 없는 구조체 멤버
- 표준 C 밖의 헤더(`header outside the C standard library (<unistd.h>)`)
- 로케일(`<locale.h>`): 런타임은 C 로케일만 지원합니다.
- 런타임에 없는 파일 작업. 표시는 `file operation outside the v1 range (...)`이고, issue #19와 같은 문구입니다. Python·TypeScript처럼 `convert`가 모델 호출 전에 멈춥니다(3B부터 해당).
  - `remove`, `rename`, `tmpfile`, `tmpnam`, `freopen`
  - `fopen`의 다른 모드(`r+`, `w+`, `x` 등)와 리터럴이 아닌 모드
- 런타임에 없는 표준 함수(issue #28). 표시는 `standard library function outside the v1 runtime (rand)`입니다. 모델이 흉내 내면 원본과 다른 값을 만들 수 있는 것들입니다.
  - 난수와 시각: `rand`, `srand`, `random`, `drand48`, `time`, `clock`, `localtime`, `strftime` 등
  - 입력 해석: `scanf` 계열, `strtoul`/`strtoll`/`strtof`, `atof`/`atol`
  - 위치 이동과 버퍼 설정: `fseek`, `ftell`, `rewind`, `ungetc`, `getline`, `setvbuf`, `vprintf` 계열
  - 다른 프로그램 실행: `system`, `popen`
  - 같은 이름의 함수를 프로젝트가 직접 선언했으면 표시하지 않습니다. 문자열과 메모리 함수(`strlen`, `memcpy`, `malloc`)는 모델이 Rust 타입으로 옮기므로 범위 안입니다.
- `qsort`의 같은 값 순서: glibc 2.37부터 `qsort`는 안정 정렬이 아닙니다. 같은 값끼리의 순서에 출력이 기대는 코드는 v1 밖입니다. `qsort`를 쓰면 `frontend_notes`에 이 내용을 남깁니다. wordstat의 `by_count`는 같은 개수를 단어 순서로 가르므로 해당하지 않습니다.

## 뼈대 규칙

결정 3, x86_64 Linux 기준입니다.

- **모듈**: `table.c`는 `src/table.rs`가 됩니다. 뼈대가 쓰는 이름(`main`, `c` 등)은 `_c`를 붙입니다(`main.c`는 `main_c`). 함수는 snake_case이고 Rust 키워드는 `r#move`처럼 씁니다. 타입은 PascalCase, 상수는 SCREAMING_CASE입니다.
- **`char`의 부호**: x86_64의 C `char`는 부호가 있지만 뼈대 타입은 `u8`(바이트)입니다. C가 `char`를 `int`로 넓히는 곳(`int c = s[i]`, `c < 0`)은 `b as i8 as i32`로 옮겨야 합니다. 이 안내는 런타임 머리 주석에 있어 3B 프롬프트에 들어갑니다. `char` 상수 `'\xe9'`(clang 값 -23)는 같은 바이트 `233`의 `u8` 상수가 됩니다(issue #28).
- **정수**: `char`, `unsigned char`는 `u8`(바이트), `signed char`는 `i8`, `short`는 `i16`, `int`는 `i32`, `unsigned`는 `u32`, `long`과 `long long`은 `i64`, `unsigned long`은 `u64`입니다. `size_t`와 `uintptr_t`는 `usize`, `ssize_t`, `ptrdiff_t`, `intptr_t`는 `isize`이고, `<stdint.h>`의 타입은 폭 그대로입니다. 실수는 `float`가 `f32`, `double`이 `f64`이고, `_Bool`은 `bool`입니다.
- **구조체**: 필드가 모두 값(숫자, `bool`, 크기 있는 배열, 규칙이 선언한 구조체와 enum)이면 규칙이 선언합니다. 이때 `#[derive(Debug, Clone, Copy, PartialEq)]`를 붙이고, 0 값이 있으면 `Default`도 붙입니다. 포인터 필드나 크기 없는 배열(`char word[]`)이 있으면 누가 무엇을 가지는지 타입에 없으므로 모델이 정합니다. 뼈대에는 그 이유를 주석으로 남기고, 보고서 `notes`에도 적습니다.
- **enum**: C 값을 그대로 가진 `#[repr(i32)]` enum입니다. 값이 겹치면 모델이 정합니다.
- **상수**: 바뀌지 않는 문자열, 정수, 실수 리터럴만 규칙이 씁니다. 문자열은 `&[u8]` 바이트 문자열이고 NUL이 없습니다. 그 밖의 초기값과 바뀌는 전역 변수는 모델의 자리입니다(`SharedConstant`).
- **매개변수**
  - 값은 값으로 받습니다.
  - `const char *`는 `&[u8]`(NUL 없음), `FILE *`는 `&c::File`입니다.
  - `const T *`는 `&T`이고, 뒤에 길이 매개변수(`n`, `len`, `count`, `size`, `nfiles` 같은 이름의 정수)가 오면 `&[T]`입니다. 길이 매개변수는 그대로 둡니다.
  - 규칙 타입 `T`의 `T *`는 `&mut T`이고, 뒤에 길이 매개변수가 오면 `&mut [T]`입니다(`int *a, int n`, issue #28).
  - 본문이 배열처럼 쓰는 포인터(`p[i]`, `p + 1`, `*(p - 1)`, `p++`, `p += n`)인데 길이 매개변수가 뒤따르지 않으면, 길이를 알 수 없으므로 시그니처를 모델이 정합니다.
  - 이 밖의 포인터는 시그니처를 모델이 정하고, 보고서에 이유를 남깁니다. 포인터의 포인터, `void *`, 모델이 정하는 구조체를 가리키는 포인터, `char *`(쓰는 버퍼인지 가진 문자열인지 타입에 없음), 함수 포인터가 해당합니다. 1B의 제네릭 함수와 같은 경로입니다.
  - 매개변수는 `mut`입니다. C 매개변수는 본문이 바꿀 수 있는 지역 변수이기 때문입니다.
- **반환**: 값은 그대로 돌려줍니다. 포인터를 돌려주는 함수는 소유권을 모델이 정합니다.
- **`malloc`/`free`**: 뼈대는 다루지 않습니다. 소유권(`Vec`, `Box`, `Option<Box<_>>`)으로 옮기는 것은 모델의 몫입니다(결정 3, 3B).
- **`static` 함수**는 `pub` 없이, 나머지는 `pub`으로 씁니다. 다른 모듈의 함수와 규칙 타입은 `#include "..."`를 따라 `use crate::<모듈>::{...}`로 가져옵니다.
  - 헤더에 정의한 `static`(`static inline` 포함) 함수는 그 헤더를 읽는 파일마다 복사본이 생깁니다. 뼈대는 헤더의 모듈에 하나만 두고 `pub(crate)`로 써서, 헤더를 읽는 모듈이 가져오게 합니다. 중간 표현에서는 `decorators: ["static"]`입니다(issue #28).
- **이름**: 모든 모듈이 `crate::c::Arg`를 가져오므로, C 타입 `arg`는 `Arg2`처럼 다른 이름이 됩니다.
- **`main`**: `int main(int argc, char **argv)`는 `pub fn main(mut argc: i32, mut argv: &[Vec<u8>]) -> i32`가 됩니다. `src/main.rs`가 `c::args()`(프로그램 이름부터, 인자는 바이트)로 부르고, 돌려받은 값으로 `c::exit`합니다. `main(void)`는 `pub fn main() -> i32`입니다.
- **크레이트**: `#![forbid(unsafe_code)]`이고 의존성은 다른 언어와 같습니다. C에는 예외가 없으므로 `src/thrown.rs`는 만들지 않습니다.

### 알려진 한계

- NULL이 될 수 있는 `const char *` 매개변수(`if (s == NULL)`)는 `Option<&[u8]>`이어야 합니다. 그런데 규칙은 타입만 보므로 `&[u8]`로 씁니다. 3B에서 이런 함수가 나오면 규칙을 고치거나 모델에게 넘깁니다.
- `const T *` 뒤의 길이를 이름으로 알아봅니다. 길이가 다른 이름이면 `&T`가 됩니다.

## 런타임 `src/c.rs`

결정 4입니다. 고정 파일이고, 생성 크레이트에 그대로 복사합니다. 기대값은 서버 gcc 13.3.0과 glibc 2.39로 C 프로그램 `src/skeleton/runtime_c/c_expected.c`를 컴파일해 뽑았습니다. 결과는 `expected.rs`에 고정되어 있습니다. 입력을 바꾸면 그 파일 첫 주석의 명령으로 다시 만듭니다.

- **출력**
  - `printf`/`fprintf`/`snprintf`/`format`은 `%d %i %u %ld %lu %zu %x %X %o %c %s %f %e %g %%`를 받습니다. 폭, 정밀도, `*`, `-` `0` `+` 공백 `#` 플래그, `h`/`l`/`ll`/`z` 길이도 받습니다. glibc와 비교한 경우는 87개입니다(반올림, `-0`, `inf`/`nan`, 넘치는 수 포함).
  - 값은 `Arg::Int`(모든 정수와 `char`), `Arg::Double`, `Arg::Str`(바이트)로 넘깁니다. 형식의 길이 지정이 값을 어떤 C 타입으로 읽을지 정하는 것은 C와 같습니다(`%u`에 -1은 `4294967295`).
  - `puts`/`putchar`/`fputs`/`fputc`/`fwrite`도 있습니다. `puts`는 glibc 2.39처럼 쓴 바이트 수(줄바꿈 포함)를 돌려줍니다.
  - `%s`, `puts`, `fputs`는 첫 NUL에서 멈춥니다(`c_str`). `snprintf`로 채운 버퍼 전체를 넘겨도 C처럼 NUL 앞까지만 나갑니다.
  - `#` 플래그는 `%g`에서도 소수점과 뒤의 0을 남깁니다(`%#g` of 1은 `1.00000`).
  - 버퍼링도 glibc와 같습니다. 케이스는 stdout이 터미널이 아닌 상태로 돌기 때문에, stdout은 완전 버퍼링됩니다. 버퍼가 차면 4096바이트 단위로만 쓰고 나머지는 남기며, `fflush`와 `exit`에서 모두 써집니다. stderr는 버퍼 없이 바로 써집니다. 그래서 둘이 섞이는 순서가 원본과 같습니다.
- **파일**
  - `fopen(path, mode)`는 읽기(`r`, `rb`)만 합니다. 쓰기는 `rt_fopen_write(path, mode)`로만 합니다(`w`, `wb`, `a`, `ab`).
  - `fgets`/`fread`/`getc`/`getchar`/`feof`/`ferror`/`fclose`/`fflush`, `stdin()`/`stdout()`/`stderr()`
  - 폴더도 glibc처럼 열리고, 읽을 때 `EISDIR`로 실패합니다.
  - `fgets`의 크기가 0이면 `NULL`, 1이면 빈 줄입니다(glibc).
  - 열린 채로 남은 쓰기 파일은 `exit`가 써 줍니다(`fflush_all`, C의 `fflush(NULL)`). 런타임이 `fclose`까지 파일을 쥐고 있으므로, 프로그램이 `File`을 버려도 내용이 사라지지 않습니다(issue #28).
- **오류**: `errno`/`set_errno`, `strerror`(glibc 영어 문구, `Unknown error 1000`), `perror`
- **숫자**: `strtol`/`strtod`/`atoi`는 읽은 바이트 수를 함께 돌려줍니다(`end - s`). 잘린 입력, 진법 접두사, 넘침(`ERANGE`와 `LONG_MAX`), `inf`/`nan`, 16진 실수를 다룹니다.
  - 16진 실수는 자릿수를 정확히 모은 뒤 한 번만 반올림합니다(가까운 짝수). 그래서 비정규수와 동률이 glibc와 같고, `ERANGE`는 결과가 비정규수나 0이면서 정확하지 않을 때만 납니다(`0x1p-1074`는 정확하므로 나지 않음).
  - `nan(123)`처럼 괄호 안의 글자, 숫자, `_`도 읽습니다.
- **ctype**: C 로케일입니다. 128~255와 `EOF`는 어느 분류에도 들지 않습니다.
- **`args`, `exit`**
- **`rt_` 규칙**(issue #19와 #21의 4번)
  - 파일을 바꾸는 함수는 `rt_` 이름을 갖습니다. 목록은 `RUNTIME_C_WRITES`입니다.
  - 시험 `runtime_functions_that_change_files_are_the_listed_rt_names`가 JS·Python 런타임과 함께 확인합니다. 확인하는 것은 세 가지입니다.
    - 파일을 바꾸는 토큰(`OpenOptions`, `File::options`, `DirBuilder`, `hard_link`, `symlink` 등)이 `rt_` 함수에만 있는지
    - `rt_` 함수가 모두 공개이고 목록에 있는지
    - `rt_`가 아닌 함수(공개든 아니든)가 `rt_` 함수를 부르지 않는지
  - 응답 검사의 C 규칙(원본이 파일을 쓰지 않는 함수에서 `rt_` 이름 거절)은 3B에서 들어옵니다.

## 시험

- `tests/frontend_c.rs`: clang이 있어야 합니다.
  - wordstat의 모듈, 구조체, 함수 타입, 상수, 매크로, import를 확인합니다. c2rust가 있으면 함수별 기계 번역과 `main_0`도 확인합니다.
  - `tests/fixtures/c/outside`: 범위 밖 구문을 하나씩 넣은 픽스처입니다. 모두 `unsupported`에 위치와 함께 나와야 합니다.
  - `tests/fixtures/c/shapes`: typedef 구조체, enum 값, 상수, 바뀌는 전역, `&[T]`/`&mut T`/`r#move`, `main(void)`의 뼈대를 확인합니다. issue #28로 `reverse(int *a, int n)`(`&mut [i32]`), 길이 없이 첨자를 쓰는 `peek(const int *p)`(모델), `'\xe9'` 상수(`233`)를 더했습니다.
  - `tests/fixtures/c/review28`(issue #28): 배열 매개변수(`&mut [T]`, 길이 없는 첨자는 모델), 헤더의 `static inline` 함수, C 타입 `arg`, 런타임에 없는 표준 함수, `@`와 `-`로 시작하는 파일 이름(`@main.c`, `-flags.c`)을 확인합니다.
  - 매크로로 구문 트리가 상한을 넘으면 사용법 오류인지 확인합니다.
- `src/skeleton/runtime_c/tests.rs`: 런타임을 glibc 표와 비교합니다.
- CI는 wordstat 뼈대를 `--skeleton-only`로 만들어 `cargo check`합니다. CI에는 c2rust가 없으므로 그 경로는 서버에서 확인합니다.
