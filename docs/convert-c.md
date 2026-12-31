# C 변환

C 프로젝트의 `src/`를 Rust 크레이트로 옮기는 경로입니다. 전체 흐름, 옵션, 보고서, 격리는 TypeScript와 같으니 [convert.md](convert.md)를 먼저 보세요. 이 문서는 C에서 다른 점과 v1이 지원하는 범위를 적습니다. 결정의 근거는 3단계 명세(Hermes 결정 1~7)입니다.

PR 3B부터 함수 본문을 모델이 채웁니다. 흐름(채우기, 빌드 오류 고치기, 케이스 고치기, 호출 상한 40회, 429면 멈춤, 녹화와 재생)은 TypeScript와 같습니다. `--skeleton-only`는 뼈대만 만들어 `cargo check`합니다.

```sh
target/debug/rustport convert samples/c/wordstat --out /tmp/wordstat --target-dir target/convert
# 저장소의 녹화는 c2rust 없이 만들었습니다(CI와 같게). c2rust가 있는 서버에서는 끄고 재생합니다.
RUSTPORT_C2RUST=/nonexistent/c2rust-transpile target/debug/rustport convert samples/c/wordstat --out /tmp/wordstat --replay tests/replay/c-wordstat --target-dir target/convert
target/debug/rustport convert samples/c/wordstat --out /tmp/wordstat-skel --skeleton-only --target-dir target/convert
```

c2rust의 번역은 프롬프트에 들어가므로 녹화의 키가 됩니다. 그래서 c2rust를 쓰고 만든 녹화는 c2rust 없이 재생되지 않고, 반대도 같습니다. `--record-llm`은 녹화 폴더에 `rustport-recording.json`(프런트엔드와 c2rust 참고를 받은 함수 수)을 남깁니다. `--replay`는 이 파일과 지금 실행의 c2rust 사용 여부가 다르면 아무것도 쓰거나 묻지 않고 사용법 오류(종료 코드 2)로 멈추고, 맞추는 방법(`RUSTPORT_C2RUST`)을 알려 줍니다(issue #35). 이 파일이 없는 녹화(그 전에 만든 것)는 확인하지 않습니다.

## 단계

1. **프런트엔드** `src/frontend_c/`
   - clang(`clang-18`, 없으면 `clang`, `RUSTPORT_CLANG`로 절대 경로 지정)으로 `.c` 파일마다 구문 트리를 읽습니다. 명령은 `-Xclang -ast-dump=json -fsyntax-only`입니다.
   - 플래그는 `sample.toml`의 `[original] build`에서 가져옵니다. 구문 트리를 바꾸는 것만 남깁니다.
     - 남기는 것: `-std=`, `-D`, `-U`, `{src}` 안의 `-I`. 그 앞에 `-fsigned-char`를 더합니다(아래 "`char`의 부호").
     - 버리는 것: 경고, 최적화, `-o`, 링크 플래그
     - 사용법 오류로 멈추는 것: `{src}` 밖의 `-I`, `{src}/` 밖의 `.c` 파일, `-include`, `-imacros`, `-isystem`, `-iquote`, `-idirafter`(값을 붙여 쓴 `-includem.h`도 같음), `-x`, `char`의 부호를 없애는 `-funsigned-char`와 `-fno-signed-char`(`--unsigned-char`, `--no-signed-char`도 같음), 안의 플래그를 볼 수 없는 응답 파일(`@flags.txt`)과 clang의 설정 파일(`--config=flags.cfg`)(issue #192, #295)
     - 긴 이름도 같은 플래그로 봅니다(issue #295, #316, #343). `--define-macro=N=1`과 `--define-macro N=1`은 `-DN=1`이고, `--undefine-macro`, `--include-directory`, `--std`, `--include`, `--imacros`, `--include-directory-after`도 그렇습니다.
     - `-Wp,-DN=1`, `-Xpreprocessor -DN=1`, `-Xclang -DN=1`처럼 컴파일러 안쪽으로 넘기는 것도 하나씩 풀어 위의 규칙대로 남기거나 버리거나 멈춥니다. 남길 때는 넘기는 방식을 그대로 둡니다. 컴파일러가 이것을 적힌 자리와 다른 차례로 읽기 때문입니다. gcc 14와 clang 18 모두 `-Wp,-DN=2 -UN`은 `N`을 정의하고, `-std=c11 -Wp,-std=c89`는 C11로 읽습니다. `-Wp,-MD,main.d,-DN=1`은 gcc만 `N`을 정의하므로 멈춥니다. `-DN=1`을 따로 적으면 됩니다.
   - build 명령이 없으면 `src`의 `.c` 파일을 모두 `-std=c11`로 읽습니다.
   - 파일은 `./main.c`처럼 `./`를 붙여 넘깁니다. `@args.c`나 `-x.c` 같은 이름이 응답 파일이나 옵션으로 읽히지 않게 하려는 것입니다(issue #28).
   - 구문 트리는 최상위 선언을 하나씩 읽고, 프로젝트 파일(`src`의 `.c`와 `.h`)의 선언만 남깁니다. 시스템 헤더의 선언(트리의 대부분)은 읽는 즉시 버리므로 트리 전체를 메모리에 두지 않습니다.
   - `#include "edit.inc"`처럼 `.c`도 `.h`도 아닌 파일이나 링크에 함수, 변수, 타입의 정의가 있으면 사용법 오류로 멈추고 파일마다 첫 선언의 위치를 적습니다(issue #195). 매크로, 프로토타입, 표의 값만 있는 파일은 멈추지 않습니다. 단, 그 파일의 글은 프롬프트에 들어가지 않습니다. 부분 변환은 멈추지 않고 `unsupported`에 남깁니다.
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
     - 파일 범위 변수는 `const`(`const`가 아니면 `mutated`. 읽기만 하고 초기값을 계산할 수 있으면 `const`가 아니어도 `mutated`가 아닙니다, 아래 "전역 변수")
     - 함수 정의는 `function`
   - 프로토타입과 시스템 헤더의 선언은 넣지 않습니다.
   - C 타입은 `c_int`(폭, 부호, 쓴 이름), `c_float`, `c_pointer`(가리키는 쪽이 `const`인지), `c_array`(크기, `[]`는 `null`)입니다. `FILE`은 `runtime`입니다.
   - `typedef struct { ... } point;`는 구조체 `point` 하나가 됩니다. `typedef struct rect rect;`도 마찬가지입니다.
   - `typedef enum { ... } status;`도 enum `status` 하나가 됩니다(issue #160). 이름이 둘이면(`status, state;`) 앞의 것이 enum이고 뒤의 것은 그 별칭입니다. `enum { LIMIT = 3 };`처럼 typedef가 없는 이름 없는 enum은 상수마다 `const` 하나가 되고, 타입은 C가 주는 타입입니다(issue #181). 값이 모두 `int`에 들어가면 `int`이고, 하나라도 넘으면 상수 모두가 enum의 타입(`enum { ONE = 1, TOP = 0x80000000 };`은 둘 다 `unsigned int`)입니다. 이것은 C23의 규칙이고, GCC 13과 clang 20부터는 `-std`와 상관없이 같습니다. 더 옛 컴파일러는 `ONE`을 `int`로 보아 `ONE - 2 < 0` 같은 식의 결과가 다르므로, 그런 enum이 있으면 안내를 남깁니다. 같은 enum 안에서 앞 상수를 쓰는 식은 그 시점의 타입으로 계산합니다. 값을 적지 않은 상수는 앞 상수의 타입을 이어받고, 그 타입에 들어가지 않으면 부호가 같은 64비트 타입입니다(`enum { BIG = 3000000000, NEXT, TWICE = NEXT * 2 };`의 `TWICE`는 6000000002). enum으로 캐스트한 값은 그 enum의 정수 타입으로 바뀝니다(음수가 없는 enum에 -1을 넣으면 4294967295, issue #235). 여기까지는 rustport가 부르는 clang의 버전이 결과에 영향을 주지 않습니다. `sizeof`나 `? :`처럼 규칙이 계산하지 않는 식은 clang이 계산한 값을 쓰는데, 식 안의 상수를 clang이 위 규칙과 다른 타입으로 보았으면 그 값을 쓰지 않습니다. 이때와, 값을 모두 담는 64비트 정수 타입이 없을 때는(-1과 0x8000000000000000이 함께 있는 enum) 그 enum의 상수를 모두 모델이 정하고 이유를 남깁니다. 구조체 안에 적은 enum도 같고, 함수 안에 적은 것은 그 함수의 원문에만 있습니다.
   - 같은 이름의 구조체, enum, typedef가 `.c` 파일 둘에 있으면 파일마다 자기 것을 씁니다(issue #181). 자기 파일에 없으면 그 파일이 읽는 헤더의 것을 씁니다. 헤더가 이름만 알리고(`typedef struct node node;`) 정의는 `.c`에 있으면, 그 헤더를 함께 읽는 `.c`의 정의를 쓰고, 없으면 프로그램에 하나뿐인 정의를 씁니다(issue #279). 그런 정의가 두 파일에 따로 있으면 정의가 없는 파일에서는 어느 것인지 정할 수 없으므로, 그 타입을 쓰는 시그니처는 모델이 정하고 이유에 두 파일을 적습니다(issue #235). 헤더 둘이 한 이름을 다른 타입의 typedef로 쓰고 다른 헤더가 둘 다와 함께 읽힐 때도 같습니다(issue #279). 헤더에 이름이 없는 타입은 다른 모듈이 `imports`로 가져오지 않습니다. 구조체나 enum의 태그가 같은 모듈의 함수, 변수, typedef, enum 상수와 이름이 같으면 `limit_struct`, `limit_enum`처럼 끝에 이름을 붙입니다.
   - `main`이 있는 파일이 `entry`입니다. 파일별 `#define`(include guard 빼고)은 `macros`에, 프로젝트 헤더 `#include "..."`는 `imports`에 남습니다. 모듈의 파일이 직접 또는 다른 프로젝트 헤더를 거쳐 include하는 프로젝트 파일은 해석한 경로로 `includes`에 처음 만난 순서대로 남습니다(자기 파일 빼고, 모듈당 64개와 합쳐 1MiB까지, 넘으면 안내). 프롬프트가 이 목록의 파일을 보여 줍니다(issue #37).
   - clang은 위치의 파일 이름을 바뀔 때만 출력합니다. 그래서 `clang::Walker`가 트리를 글자 순서대로 따라가며 파일을 기억합니다.
3. **뼈대(규칙)** `src/skeleton/c_rules.rs`: 아래 "뼈대 규칙"
4. **런타임** `src/skeleton/runtime_c/mod.rs`: 생성 크레이트에 `src/c.rs`로 그대로 복사합니다. 아래 "런타임"
5. **채우기(모델)** `src/fill/`: 아래 "모델이 채우는 것"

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
- 인라인 어셈블리, 비트필드, 공용체(`union`), 이름 없는 구조체 멤버. 비트필드가 있는 전역 변수의 처음 값은 그 폭에 남는 비트만 씁니다(`unsigned mode : 3`에 9를 넣으면 1, issue #235)
- 표준 C 밖의 헤더(`header outside the C standard library (<unistd.h>)`)
- 로케일(`<locale.h>`): 런타임은 C 로케일만 지원합니다.
- 런타임에 없는 파일 작업. 표시는 `file operation outside the v1 range (...)`이고, issue #19와 같은 문구입니다. Python·TypeScript처럼 `convert`가 모델 호출 전에 멈춥니다(보고서 `files_outside_v1`).
  - `remove`, `rename`, `tmpfile`, `tmpnam`, `freopen`
  - `fopen`의 다른 모드(`r+`, `w+`, `x` 등)와 리터럴이 아닌 모드
- 런타임에 없는 표준 함수(issue #28). 표시는 `standard library function outside the v1 runtime (time)`이고 `ir::STD_FUNCTION_OUTSIDE_V1` 상수 하나로 씁니다. 모델이 흉내 내면 원본과 다른 값을 만들 수 있는 것들이라, 파일 작업처럼 `convert`가 모델 호출 전에 멈춥니다(보고서 `std_functions_outside_v1`, 호출 0회).
  - 난수와 시각: `random`, `rand_r`, `drand48`, `time`, `clock`, `localtime`, `strftime` 등
  - 실행마다 달라지는 씨앗(issue #184): 프로그램이 `srand`를 부르면 `getpid`, `getppid`, `gettimeofday`, `clock_gettime`, `getrandom`, `getentropy`, `arc4random`도 표시합니다. `srand(time(NULL))`은 `time` 때문에 멈춥니다.
  - `scanf`, `fscanf`, `sscanf` 중 런타임이 읽지 못하는 것(issue #184). 괄호 안에 이유를 적습니다.
    - `(sscanf with %p)`: `%p`, `%ms`, `%as`, `%Lf`, `%ls`, `%lc`, `%C`, `%S`, `%b`, `%'d`, `%1$d`, 닫는 `]`가 없는 `%[`
    - `(sscanf with a format that is not a literal)`: 형식이 문자열 리터럴이 아님
    - `(sscanf with a character outside ASCII in its format)`: glibc가 로케일에 따라 다르게 읽음
  - 위치 저장과 버퍼 설정: `fgetpos`, `fsetpos`, `getdelim`, `setvbuf`, `vprintf`와 `vscanf` 계열
  - 다른 프로그램 실행: `system`, `popen`
  - 프로세스, 스레드, 시그널, 함수 밖으로 건너뛰기(issue #317): `fork`, `vfork`, `posix_spawn`, `exec`와 `wait` 계열, `pthread_create`, `thrd_create`, `signal`, `sigaction`, `kill`, `alarm`, `pause`, `setjmp`, `longjmp`(`sigsetjmp`, `siglongjmp` 포함). `main`에서 닿는 함수가 부를 때만 표시합니다. 직접 부르는 것, 함수 이름을 넘기는 것, 전역 변수의 처음 값에 있는 것, 변수의 `cleanup` 속성이나 배열의 크기(`char row[size()]`)가 부르는 것을 모두 닿는 것으로 봅니다. `constructor`나 `destructor` 속성이 붙은 함수는 C가 저절로 부르므로 `main`과 같은 출발점입니다(issue #316). 닿지 않는 함수가 부르면 멈추지 않고 `frontend_notes`에 함수 이름과 함께 남깁니다. 스레드에서 멈추는 이유는 런타임의 출력 버퍼가 스레드마다 따로 있어서, 다른 스레드가 출력한 내용이 사라질 수 있기 때문입니다. 스레드를 만들지 않고 `pthread_mutex_lock` 같은 함수만 부르면 멈추지 않습니다.
  - 끝날 때 부를 함수를 건너뛰는 끝(issue #316): `_exit`, `_Exit`, `quick_exit`, `abort`, `raise`는 `atexit`에 넘긴 함수와 `destructor`를 부르지 않고 프로그램을 끝냅니다. 런타임의 끝은 둘을 모두 부르는 `c::exit` 하나뿐이라, `main`에서 닿는 곳이 `atexit`을 부르거나 `destructor`가 있는 프로그램에서만 표시합니다(`(abort, which skips atexit functions and destructors)`). 둘 다 없으면 표시하지 않습니다. `abort`는 공개 C 프로그램 2,613개 가운데 40개가 부르고, 그 가운데 `atexit`이 있는 1개는 `sigaction` 때문에 먼저 멈춥니다. 런타임에 없는 목록에 함수를 더하는 `on_exit`과 `at_quick_exit`은 늘 표시합니다(공개 0곳).
  - 위의 함수는 부르는 곳뿐 아니라 이름이 나오는 곳에서 모두 표시합니다(issue #316). `(*signal)(...)`, `set = signal`, 전역 변수의 처음 값(`static clock_of now = time;`), `cleanup(wait)`, `char row[wait(0) + 2]`가 그렇습니다. 파일 작업과 `scanf` 계열은 직접 부를 때만 표시합니다. 다른 이름으로 선언한 것(`int w(int *) __asm__("wait");`)은 알아보지 못합니다.
  - OpenMP(issue #316): 빌드 명령에 `-fopenmp`가 있어도 멈추지 않습니다. `#pragma omp`를 없는 것으로 보고 읽고, `_OPENMP`가 있을 때만 쓰는 코드는 빠집니다. 변환한 코드는 스레드 하나로 계산하므로, 결과가 스레드 수나 계산하는 순서에 따라 달라지면(출력하는 순서, `reduction`으로 더한 실수) 원본과 다를 수 있습니다. `frontend_notes`에 이 안내를 남깁니다. `-fno-openmp`는 앞에 있는 `-fopenmp`만, `-fno-openmp-simd`는 앞에 있는 `-fopenmp-simd`만 끕니다.
  - 같은 이름의 함수를 프로젝트가 직접 정의했으면 표시하지 않습니다. 선언만 했으면(`int fork(void);`) 라이브러리 함수로 보고 표시합니다. 문자열과 메모리 함수(`strlen`, `memcpy`, `malloc`)는 모델이 Rust 타입으로 옮기므로 범위 안입니다. `write`, `strtok`, `opendir`처럼 모델이 `std`로 옮길 수 있는 것도 표시하지 않습니다.
- `qsort`의 같은 값 순서(issue #219): glibc의 `qsort`는 병합 정렬이라 같은 값끼리 원래 순서가 남습니다. 변환한 코드가 쓰는 `sort_by`도 안정 정렬이므로 결과가 같습니다. 2.35부터 2.42까지는 소스를 읽었고, 2.39와 2.41은 실행해서 확인했습니다. 다음 네 경우는 다를 수 있습니다. `qsort`를 쓰면 앞의 두 가지를 `frontend_notes`에 남깁니다.
  - 정렬용 임시 버퍼를 얻지 못할 때: glibc가 안정 정렬이 아닌 방법으로 바꿉니다. 2.38까지는 버퍼가 실제 메모리의 4분의 1을 넘거나 `malloc`이 실패하면 퀵 정렬, 2.39부터는 `malloc`이 실패하면 힙 정렬입니다. 1024바이트보다 작은 버퍼는 스택에 두므로 해당하지 않습니다.
  - 비교 함수가 출력하거나 입력을 읽을 때: 어느 두 값을 어떤 순서로 비교하는지가 `sort_by`와 다릅니다.
  - 비교 함수의 답이 앞뒤가 맞지 않을 때: 값에 `NaN`이 섞이면 결과가 다릅니다.
  - 비교 함수가 음수, 0, 양수 가운데 하나를 돌려주지 않을 때: glibc는 앞의 값을 뒤의 값과 비교한 답이 양수일 때만 뒤의 값을 앞에 두고, Rust의 `sort_by`는 뒤의 값을 앞의 값과 비교한 답이 `Less`일 때만 그렇게 합니다. 그래서 답을 그대로 `Ordering`으로 바꾸면 결과가 다릅니다. `return`이 비교식, `!`, 정수 리터럴, `? :`로만 되어 있으면 알아보고, 함수 이름과 빠진 답을 `frontend_notes`에 적습니다(`by_key: 음수`). 프롬프트에는 넣지 않습니다. `qsort`를 부르는 공개 C 파일 133개에서 5곳입니다.
    - `return a > b;`(음수 없음): glibc에서는 바르게 정렬되고, 그대로 바꾼 `sort_by`는 순서를 바꾸지 않습니다. `a.cmp(b)`로 옮겨야 합니다.
    - `return a >= b;`(음수 없음)와 `return a < b ? -1 : 1;`(0 없음): glibc에서는 정렬되면서 같은 값끼리 순서가 뒤집힙니다. `a.cmp(b)`로 옮기면 같은 값의 순서가 다릅니다.
    - `return -(a < b);`(양수 없음): glibc는 순서를 바꾸지 않고, 그대로 바꾼 `sort_by`는 정렬합니다.
- `bsearch`가 찾는 원소(issue #219): 키와 같은 원소가 여럿이면 C 표준은 어느 것을 찾는지 정하지 않습니다. glibc는 늘 같은 순서로 가운데를 고르므로 원본의 결과는 정해져 있고, Rust의 `binary_search_by`는 다른 원소를 고릅니다. `[k, k, k]`에서 glibc는 1번, Rust 1.100은 2번입니다. 크기 64까지의 표에 같은 키가 둘 이상 이어지는 43,680가지 가운데 39,678가지가 다릅니다. 정렬되지 않은 배열을 찾을 때도 결과가 다를 수 있습니다. 그래서 `bsearch`를 부르는 프로그램에는 glibc와 같은 순서로 찾는 `c::bsearch_by`를 알리고 `binary_search_by`를 쓰지 말라고 적습니다. 모델이 그대로 따르는지는 따로 검사하지 않습니다.
- 폭이 없는 `%s`와 `%[`(issue #184): 배열보다 긴 값은 C에서 정의되지 않은 동작입니다. 변환은 하고 `frontend_notes`에 남깁니다. 변환한 프로그램은 그런 값을 만나면 `outside rustport v1`이라는 말과 함께 멈춥니다.

## 뼈대 규칙

결정 3, x86_64 Linux 기준입니다.

- **모듈**: `table.c`는 `src/table.rs`가 됩니다. ASCII가 아닌 글자는 `_`로 바꿉니다(`naïve.c`는 `na_ve`, 남는 글자가 없는 `계산.c`는 `module`. [convert.md](convert.md)의 "뼈대 규칙"). 뼈대가 쓰는 이름(`main`, `c` 등)은 `_c`를 붙입니다(`main.c`는 `main_c`). 함수는 snake_case이고 Rust 키워드는 `r#move`처럼 씁니다. 타입은 PascalCase, 상수는 SCREAMING_CASE입니다.
- **`char`의 부호**: x86_64의 C `char`는 부호가 있지만 뼈대 타입은 `u8`(바이트)입니다. C가 `char`를 `int`로 넓히는 곳(`int c = s[i]`, `c < 0`)은 `b as i8 as i32`로 옮겨야 합니다. 이 안내는 C 시스템 프롬프트(`SYSTEM_C`)에 있습니다. `char` 상수 `'\xe9'`(clang 값 -23)는 같은 바이트 `233`의 `u8` 상수가 됩니다(issue #28).
  - aarch64 Linux의 C는 `char`에 부호가 없습니다. 그대로 두면 원본만 다르게 돌아 맞게 옮긴 코드가 다르다고 나오므로, rustport는 원본을 읽고 빌드할 때 `-fsigned-char`를 줍니다(clang, c2rust, 원본 빌드, 부분 변환의 프로파일과 연결본, issue #163). x86_64에서는 기본값이라 바뀌는 것이 없습니다. aarch64에서 녹화한 `expected/`는 플래그 없이 직접 빌드한 프로그램의 출력과 다를 수 있습니다.
  - 플래그는 `[original] build`가 `cc`, `gcc`, `clang`(`gcc-13`처럼 버전이 붙은 이름 포함)을 바로 부를 때 컴파일러 이름 바로 뒤에 더합니다. `make`나 스크립트에는 더할 수 없으므로, `char`에 부호가 없는 컴퓨터에서는 경고만 하고 그대로 빌드합니다.
- **정수**: `char`, `unsigned char`는 `u8`(바이트), `signed char`는 `i8`, `short`는 `i16`, `int`는 `i32`, `unsigned`는 `u32`, `long`과 `long long`은 `i64`, `unsigned long`은 `u64`입니다. `size_t`와 `uintptr_t`는 `usize`, `ssize_t`, `ptrdiff_t`, `intptr_t`는 `isize`이고, `<stdint.h>`의 타입은 폭 그대로입니다. 실수는 `float`가 `f32`, `double`이 `f64`이고, `_Bool`은 `bool`입니다. `<stdbool.h>`나 C23의 `bool`도 같습니다. 프로그램이 `bool`이라는 이름을 직접 만들면(`typedef int bool;`) 다른 typedef와 똑같이 그 타입의 별칭(`pub type Bool = i32;`)입니다. 2를 담으면 2로 남아야 하기 때문입니다. 그 선언을 읽지 않는 파일의 `bool`은 그대로 Rust의 `bool`입니다.
- **구조체**: 필드가 모두 값(숫자, `bool`, 크기 있는 배열, 규칙이 선언한 구조체와 enum)이면 규칙이 선언합니다. 이때 `#[derive(Debug, Clone, Copy, PartialEq)]`를 붙이고, 0 값이 있으면 `Default`도 붙입니다. 포인터 필드나 크기 없는 배열(`char word[]`)이 있으면 누가 무엇을 가지는지 타입에 없으므로 모델이 정합니다. 뼈대에는 그 이유를 주석으로 남기고, 보고서 `notes`에도 적습니다.
- **enum**: C 값을 그대로 가진 `#[repr(i32)]` enum입니다. Rust enum은 자기 값 가운데 하나만 담으므로, 다음 enum은 C처럼 정수 별칭(`pub type Perm = u32;`)과 상수(`pub const READ: i32 = 1;`)가 됩니다(issue #181).
  - 프로그램이 상수나 그 타입의 값을 `|`, `&`, `^`, `~`로 합침(`READ | WRITE`, `p |= EXEC`). 괄호, 캐스트, `? :` 안쪽까지 봅니다. 이름으로 찾으므로 다른 파일에 같은 이름이 있으면 그것도 정수가 됩니다.
  - 값이 겹치거나 `i64`를 넘음
  - typedef가 `bool`이라고 부름(`typedef enum { false, true } bool;`). C에서는 비교의 결과나 다른 수(`return n;`)를 그대로 넣기 때문입니다.
- **전역 변수**(issue #181): 타입을 규칙이 옮길 수 있으면 규칙이 씁니다.

  | C | Rust |
  |---|---|
  | 바뀌지 않는 값(`static int width = 80;`) | `pub const WIDTH: i32 = 80;` |
  | 바뀌지 않는 배열(`static const int days[] = {31, 28}`, 구조체 표도 같음) | `pub const DAYS: &[i32]`, `pub const JOBS: &[Job]` |
  | 문자열(`const char *`, `char T[]`) | `&[u8]` 바이트 문자열, NUL 없음 |
  | 바뀌는 값(`static int n;`, `static Group groups[40];`) | 처음 값을 돌려주는 `pub fn N() -> i32`와 thread-local `N_STATE` |

  - 처음 값은 숫자 리터럴, enum 상수, 정수·실수 연산과 캐스트로 C와 똑같이 계산되는 것만 씁니다. 적지 않은 칸은 0입니다. 부호 있는 정수가 넘치는 식, `sizeof`, 다른 변수가 들어가면 타입만 규칙이 쓰고 값은 모델이 씁니다. 값이 1024개를 넘거나 프로그램 전체로 65536개를 넘을 때도 같습니다(전부 0인 배열은 한 개로 셉니다).
  - 바뀌는지는 프로그램 전체에서 그 이름을 쓰는 곳을 보고 정합니다(아래 "문자열 표"와 같은 규칙). `const`가 아닌 포인터로 주소를 넘기면(`int *p = &n`) 바뀌는 것으로 봅니다.
  - 모델이 타입을 정하는 것은 포인터 변수(함수 포인터 제외), 모델이 정하는 구조체, 64KiB가 넘는 바뀌는 배열입니다. 이유가 `notes`에 남습니다.
- **함수 포인터**(issue #181): 매개변수는 `fn(&Job, &Job) -> i32`, 구조체 필드와 전역 변수와 typedef는 `NULL`일 수 있으므로 `Option<fn(&Job, &Job) -> i32>`입니다. 프로그램에 있는 같은 C 타입의 함수가 모두 그 Rust 시그니처일 때만 규칙이 씁니다. 하나라도 다르면(`int sum(const int *v, int n)`은 `&[i32]`를 받음) 모델이 정하고 그 함수 이름을 이유에 적습니다. `void *`를 받는 것, 가변 인자, 매개변수를 적지 않은 `int (*)()`, 함수 포인터를 주고받는 것도 모델이 정합니다.
- **문자열 표**(issue #160): 문자열 리터럴로만 채운 파일 범위의 배열이고, 프로그램이 읽기만 하면 상수가 됩니다.

  | C | Rust |
  |---|---|
  | `const char *T[] = {"a", "b"}`, `char *T[]`, `const char *const T[]` | `pub const T: &[&[u8]]` |
  | 위와 같고 `NULL`이나 채우지 않은 칸이 있음(`{"a", "b", NULL}`, `{[2] = "c"}`) | `pub const T: &[Option<&[u8]>]`, `NULL`은 `None` |
  | `char T[][4] = {"ab", "wxyz"}` | `pub const T: &[[u8; 4]]`, 글자 뒤의 NUL까지 그대로 |

  - 배열이 `const`가 아니면 프로그램 전체에서 그 이름을 쓰는 곳을 봅니다. 값으로 읽는 `T[i]`와 `*T`, `sizeof`, 비교, `printf` 계열이 출력하는 인자, `const`를 가리키는 포인터로 넘기기(`const char *const *`, `const void *`)만 있으면 읽기만 하는 것입니다.
  - 원소에 대입하거나 `const`가 아닌 포인터로 넘기면(`const char **p = T`, `qsort(T, ...)`, `strcpy(T[0], ...)`) 바뀌는 전역 변수로 두고 이유를 적습니다. 실제로 쓰지 않고 읽기만 하는 `const char **p`도 여기에 듭니다. `const char *const *p`로 선언하면 상수가 됩니다.
  - 받은 배열 안을 가리키는 포인터를 돌려주는 표준 함수(`strchr`, `strrchr`, `strstr`, `strpbrk`, `memchr`, `bsearch`)에 넘긴 표도 바뀌는 것으로 봅니다. `strtol`, `strtod` 계열은 끝 포인터 자리가 `NULL`이 아닐 때만 그렇습니다. `const`를 가리키는 포인터로 받은 뒤 캐스트로 `const`를 떼고 바꾸는 코드는 알아보지 못합니다.
  - `static` 표의 이름이 여러 파일에서 같으면 한 파일이 바꾸는 것만으로 모두 바뀌는 것으로 봅니다.
  - 리터럴이 아닌 원소, `char *` 문자열 안의 NUL(`"a\0b"`), UTF-8이 아닌 바이트, 16384칸(`char T[n][m]`은 16384바이트)을 넘는 표는 모델이 정합니다. 프로그램에 있는 표를 모두 더해 65536칸을 넘으면 넘긴 표부터 모델이 정합니다. 헤더의 표는 한 번만 셉니다.
- **매개변수**
  - 값은 값으로 받습니다.
  - `const char *`는 `&[u8]`(NUL 없음), `FILE *`는 `&c::File`입니다.
  - `const T *`는 `&T`이고, 뒤에 길이 매개변수(`n`, `len`, `count`, `size`, `nfiles` 같은 이름의 정수, `ir::is_length_name`)가 오면 `&[T]`입니다. 길이 매개변수는 그대로 둡니다.
  - 규칙 타입 `T`의 `T *`는 `&mut T`이고, 뒤에 길이 매개변수가 오면 `&mut [T]`입니다(`int *a, int n`, issue #28).
  - 본문이 배열처럼 쓰는 포인터(`indexed`)인데 길이 매개변수가 뒤따르지 않으면, 길이를 알 수 없으므로 시그니처를 모델이 정합니다. 배열처럼 쓰는 것은 다음입니다(PR #32 리뷰).
    - `p[i]`, `p + 1`, `*(p - 1)`, `p++`, `p += n`
    - `memset`, `memcpy`, `memmove`, `memcmp`, `qsort`, `bsearch`의 배열 자리에 넘김
    - 지역 포인터에 담음(`int *q = p;`)
    - 배열을 받는 다른 프로젝트 함수에 넘김. 그 함수의 매개변수가 `indexed`이거나 길이가 뒤따르면 배열을 받는 것이고, 호출을 따라 더 바뀌지 않을 때까지 전파합니다(아래에 정의된 함수도 같음).
  - `*p`, `p->field`, 값 하나를 받는 자리에 넘기는 것으로만 쓰는 포인터(`deref_only`)는 길이 이름이 뒤따라도 `&mut T`(또는 `&T`)입니다(`int *total, int n`, `struct rect *r, int size`).
  - 이 밖의 포인터는 시그니처를 모델이 정하고, 보고서에 이유를 남깁니다. 포인터의 포인터, `void *`, 모델이 정하는 구조체를 가리키는 포인터, `char *`(쓰는 버퍼인지 가진 문자열인지 타입에 없음)가 해당합니다. 1B의 제네릭 함수와 같은 경로입니다.
  - 매개변수는 `mut`입니다. C 매개변수는 본문이 바꿀 수 있는 지역 변수이기 때문입니다.
- **반환**: 값은 그대로 돌려줍니다. 포인터를 돌려주는 함수는 소유권을 모델이 정합니다.
- **이유**: 모델이 시그니처를 정하는 함수와 모델이 정하는 전역 변수는 하나에 한 줄씩 보고서 `notes`에 이유를 남깁니다(issue #160). 화면의 `참고`에도 앞의 100개까지 나옵니다. 매개변수가 여럿이면 처음 막힌 것만 적습니다.
- **`malloc`/`free`**: 뼈대는 다루지 않습니다. 소유권(`Vec`, `Box`, `Option<Box<_>>`)으로 옮기는 것은 모델의 몫입니다(결정 3, 3B).
- **`static` 함수**는 `pub` 없이, 나머지는 `pub`으로 씁니다. 다른 모듈의 함수와 규칙 타입은 `#include "..."`를 따라 `use crate::<모듈>::{...}`로 가져옵니다.
  - 전역 변수의 처음 값에 이름이 나오는 구조체와 enum(`static point p = {1, 2};`의 `PointS`)은 `#include`를 직접 하지 않은 헤더의 것이어도 가져옵니다(issue #316).
  - 헤더에 정의한 `static`(`static inline` 포함) 함수는 그 헤더를 읽는 파일마다 복사본이 생깁니다. 뼈대는 헤더의 모듈에 하나만 두고 `pub(crate)`로 써서, 헤더를 읽는 모듈이 가져오게 합니다. 중간 표현에서는 `decorators: ["static"]`입니다(issue #28).
- **이름**: 모든 모듈이 `crate::c::Arg`를 가져오므로, C 타입 `arg`는 `Arg2`처럼 다른 이름이 됩니다. Rust가 기본으로 가져오는 이름(`Option`, `Vec`, `String`, `Result`, `Box` 등, TypeScript와 같은 목록)도 가리지 않게 `option`은 `Option2`, `vec`은 `Vec2`가 됩니다. 한 모듈이 선언하거나 가져오는 두 타입의 Rust 이름이 같아질 때도(헤더의 `typedef struct point Point;`와 다른 파일의 `struct point`) 하나에 번호를 붙입니다(`Point2`, issue #316).
  - 필드, 매개변수, 함수, 상수의 이름도 같습니다(issue #242). C는 `n`과 `N`, `isEmpty`와 `is_empty`를 구별하지만 Rust에서는 한 이름이 되기 때문입니다. 필드는 한 구조체 안에서, 매개변수는 한 함수 안에서, 함수와 상수는 한 파일이 쓸 수 있는 것끼리 겹치지 않게 합니다.
  - 다른 파일이 쓸 수 있는 이름(`static`이 아닌 함수와 변수, 헤더의 상수와 `static` 함수)은 프로그램 전체의 이름과 비교하고, `.c`의 `static`은 같은 파일의 이름과 그 이름들하고만 비교합니다(issue #316). 헤더가 다시 읽는 헤더의 `count`나 파일에 직접 적은 `extern int count;`도 파일의 `static int Count`와 나뉩니다. 서로 모르는 두 파일의 `isEmpty`와 `is_empty`에도 번호가 붙을 수 있지만, 가리키는 함수는 달라지지 않습니다. `.c`의 `static`끼리는 파일이 다르면 이름이 같아도 그대로 둡니다.
  - C에 적힌 이름이 이미 Rust 이름과 같은 쪽이 그 이름을 갖고, 다른 쪽에 번호가 붙습니다. `int W, int w`는 `w2`, `w`입니다. C 코드의 `is_empty(x)`를 모델이 그대로 옮겨도 다른 함수를 부르지 않게 하려는 것입니다.
  - 바뀌는 전역 변수는 thread-local의 이름에도 같은 번호가 붙습니다(`count`는 `COUNT_STATE`, `Count`는 `COUNT2_STATE`). 전에는 둘이 한 이름이라, 헤더의 `count`와 파일의 `static int Count`를 한 변수로 읽고 썼습니다.
  - 번호가 붙은 필드에는 C 이름을 주석으로 적고(``/// C `N`.``), 번호가 붙은 함수는 프롬프트의 크레이트 개요에 C 이름을 함께 적습니다. 겹치는 이름이 없는 프로그램의 뼈대와 프롬프트는 그대로입니다.
  - 파일의 `static` 함수와 다른 파일의 함수가 C 이름까지 같으면(`twice`와 `twice`) 번호를 붙이지 않습니다. C처럼 자기 파일의 함수가 우선이고, 다른 파일의 것은 가져오지 않습니다.
- **`main`**: `int main(int argc, char **argv)`는 `pub fn main(mut argc: i32, mut argv: &[Vec<u8>]) -> i32`가 됩니다. `src/main.rs`가 `c::args()`(프로그램 이름부터, 인자는 바이트)로 부르고, 돌려받은 값으로 `c::exit`합니다. `main(void)`는 `pub fn main() -> i32`입니다.
- **`constructor`와 `destructor`**(issue #316): C가 `main` 앞과 프로그램이 끝날 때 저절로 부르는 함수입니다. `src/main.rs`가 같은 자리에서 부릅니다. `destructor`는 `c::atexit`으로 등록하므로 프로그램이 `exit`으로 끝나도 실행됩니다.
  - 순서는 우선순위로만 정합니다. 숫자가 작은 `constructor`가 먼저이고 `destructor`는 반대입니다. 숫자가 없으면 65535입니다(gcc 문서의 "Common Attributes"). 프로그램이 `atexit`에 넘긴 함수가 모두 끝난 뒤에 `destructor`가 실행됩니다. glibc가 `main`과 `constructor`보다 먼저 등록하기 때문입니다(glibc 2.39의 `csu/libc-start.c`를 읽음).
  - 원본과 같은 순서나 인자로 부를 수 없으면 `convert`가 모델 호출 전에 멈춥니다. 표시는 `function outside the v1 range that C runs by itself (constructor init: 이유)`이고, 보고서에는 `run_by_itself_outside_v1`로 나옵니다.
    - 우선순위가 같은 함수가 둘 이상일 때. 숫자를 적지 않은 둘도 같습니다. gcc는 `-O0`에서만 파일에 적힌 순서를 지키고(`-fno-toplevel-reorder`), LLVM 문서는 순서가 정해지지 않았다고 적습니다(`llvm.global_ctors`). 파일 사이의 순서는 링커가 정합니다. 서로 다른 숫자를 적으면 변환합니다.
    - 우선순위가 숫자 하나가 아닐 때(`constructor(FIRST)`, `constructor(0101)`)
    - 인자를 받거나 숫자가 아닌 값을 돌려줄 때, 여러 파일이 읽는 헤더에 정의했을 때(읽는 파일마다 한 번씩 실행됨), `alias`나 `ifunc`으로 만든 이름일 때
  - `static`이면 `pub(crate)`로 쓰되 다른 모듈이 가져오지는 않습니다. 두 파일이 같은 이름을 쓸 수 있기 때문입니다. 중간 표현의 `decorators`에는 `constructor`, `destructor`로 적습니다. 프롬프트의 크레이트 개요에는 `src/main.rs`가 부른다는 말을 함께 적어, 모델이 `main`에 호출을 더하지 않게 합니다.
  - `main`이 없는 프로그램의 `src/main.rs`도 이 함수들은 부릅니다.
  - 정의한 뒤에 다시 선언하면서 붙인 속성은 알아보지 못합니다. clang은 이 속성을 버리고 문법 트리에도 남기지 않습니다.
- **크레이트**: `#![forbid(unsafe_code)]`이고 의존성은 다른 언어와 같습니다. C에는 예외가 없으므로 `src/thrown.rs`는 만들지 않습니다.

### 알려진 한계

- `const T *` 뒤의 길이를 이름으로 알아봅니다. 길이가 다른 이름이면 `&T`가 됩니다.
- enum에 다른 정수를 넣는 코드(`READ + WRITE`, `(level)(l + 1)`이 마지막 값을 넘음)는 알아보지 못합니다. 규칙이 만드는 Rust enum에는 그런 값이 없습니다.
- 본문이 NULL과 비교하는 포인터 매개변수(`s == NULL`, `0 != s`, `!s`, `if (s)`, `s && ...`)는 없을 수 있으므로 참조나 슬라이스로 쓸 수 없습니다. 이 함수의 시그니처는 모델이 정하고(`Option<&[u8]>` 등), 보고서에 이유를 남깁니다(issue #35, 중간 표현의 `null_checked`). 본문이 비교하지 않고 호출하는 쪽만 NULL을 넘기는 경우는 알아보지 못합니다.

## 런타임 `src/c.rs`

결정 4입니다. 고정 파일이고, 생성 크레이트에 그대로 복사합니다. 기대값은 서버 gcc 13.3.0과 glibc 2.39로 C 프로그램 `src/skeleton/runtime_c/c_expected.c`를 샘플과 같은 `-O2`로 컴파일해 뽑았습니다. 결과는 `expected.rs`에 고정되어 있습니다. 입력을 바꾸면 그 파일 첫 주석의 명령으로 다시 만듭니다.

- **출력**
  - `printf`/`fprintf`/`snprintf`/`format`은 `%d %i %u %ld %lu %zu %x %X %o %c %s %f %e %g %%`를 받습니다. 폭, 정밀도, `*`, `-` `0` `+` 공백 `#` 플래그, `h`/`l`/`ll`/`z` 길이도 받습니다. glibc와 비교한 경우는 87개입니다(반올림, `-0`, `inf`/`nan`, 넘치는 수 포함).
  - 값은 `Arg::Int`(모든 정수와 `char`), `Arg::Double`, `Arg::Str`(바이트)로 넘깁니다. 형식의 길이 지정이 값을 어떤 C 타입으로 읽을지 정하는 것은 C와 같습니다(`%u`에 -1은 `4294967295`).
  - `puts`/`putchar`/`fputs`/`fputc`/`fwrite`도 있습니다. `puts`는 glibc 2.39처럼 쓴 바이트 수(줄바꿈 포함)를 돌려줍니다.
  - `%s`, `puts`, `fputs`는 첫 NUL에서 멈춥니다(`c_str`). `snprintf`로 채운 버퍼 전체를 넘겨도 C처럼 NUL 앞까지만 나갑니다.
  - `#` 플래그는 `%g`에서도 소수점과 뒤의 0을 남깁니다(`%#g` of 1은 `1.00000`).
  - 버퍼링도 glibc 2.39와 같습니다. 케이스는 stdout이 터미널이 아닌 상태로 돌기 때문에, stdout과 쓰기 파일은 4096바이트 버퍼로 완전 버퍼링되고 `fflush`, `fclose`, `exit`에서 모두 써집니다. stderr는 버퍼 없이 바로 써집니다. 그래서 둘이 섞이는 순서가 원본과 같습니다(PR #32 리뷰로 바로잡음).
    - 바이트 단위 호출(`putc`, `fputc`, `putchar`, `vfprintf`, `puts`의 줄바꿈): 버퍼가 정확히 차도 바로 쓰지 않고, 다음 바이트가 올 때 씁니다.
    - 블록 호출(`fwrite`, `fputs`, `puts`의 본문, glibc의 `xsputn`): 들어가는 만큼 버퍼에 넣고, 남으면 버퍼를 쓴 뒤 나머지의 4096바이트 단위를 바로 씁니다. 스트림의 첫 쓰기(아직 버퍼가 없음)도 이 규칙이라 4096바이트 이상이면 바로 나갑니다.
    - `printf`와 `fprintf`는 언제나 바이트 단위(`vfprintf`)입니다. 샘플의 빌드 명령 `cc -std=c11 -O2`는 이 서버에서 gcc 13이고, Ubuntu gcc는 최적화할 때 `_FORTIFY_SOURCE=3`을 켭니다. 그러면 모든 `printf`/`fprintf`가 `__printf_chk`/`__fprintf_chk`로 남고, 컴파일러가 `puts`/`fputs`/`fwrite`로 바꾸지 않습니다(issue #35, 어셈블리로 확인).
    - `printf`는 컴파일러가 `printf("%s\n", s)`를 `puts`로 바꾸는 빌드에서도 줄바꿈이 본문 바로 뒤의 바이트라 써지는 블록이 같습니다. 시험 `printf_buffers_like_glibc`의 기대값은 gcc -O0, gcc -O2, clang-18 -O2로 만든 C 프로그램에서 잰 값입니다.
    - `c_expected.c`의 `BUFFERING` 표는 14가지 호출 순서마다 호출 뒤의 파일 크기와, 같은 파일에 버퍼 없이 쓴 바이트(`> f 2>&1`의 stderr)와의 순서를 glibc에서 뽑은 것입니다. 샘플과 같은 `cc -std=c11 -O2`로 빌드해 뽑습니다. 시험 `buffering_and_order_match_glibc`가 같은 호출을 런타임에 돌려 비교합니다.
- **파일**
  - `fopen(path, mode)`는 읽기(`r`, `rb`)만 합니다. 쓰기는 `rt_fopen_write(path, mode)`로만 합니다(`w`, `wb`, `a`, `ab`).
  - `fgets`/`fread`/`getc`/`getchar`/`feof`/`ferror`/`fclose`/`fflush`, `stdin()`/`stdout()`/`stderr()`
  - 폴더도 glibc처럼 열리고, 읽을 때 `EISDIR`로 실패합니다.
  - `fgets`의 크기가 0이면 `NULL`, 1이면 빈 줄입니다(glibc의 `fgets`, `fgets(buf, sizeof buf, f)`처럼 크기가 상수일 때).
  - 열린 채로 남은 쓰기 파일은 `exit`가 써 줍니다(`fflush_all`, C의 `fflush(NULL)`). 런타임이 `fclose`까지 파일을 쥐고 있으므로, 프로그램이 `File`을 버려도 내용이 사라지지 않습니다(issue #28).
- **빌드에 따라 다른 것**(issue #35, 알려진 차이): 런타임은 샘플의 빌드(gcc -O2, `_FORTIFY_SOURCE` 켜짐)를 따릅니다. 원본을 다르게 빌드하면 아래 두 가지가 다릅니다.
  - gcc -O0, clang, `-U_FORTIFY_SOURCE`로 빌드하면(`-fno-builtin` 없이) 컴파일러가 `fprintf(f, "%s", s)`를 `fputs`로, `fprintf(f, "글")`을 `fwrite`로 바꿉니다. 그러면 4096바이트가 찬 블록을 다음 바이트를 기다리지 않고 바로 씁니다. 출력 내용은 같고, 같은 파일에 다른 쓰기(`> f 2>&1`의 stderr)가 섞일 때 순서만 다릅니다.
  - `_FORTIFY_SOURCE`를 켜고 빌드하면, 컴파일러가 버퍼 크기와 대조할 수 없는 크기(변수)로 부른 `fgets`는 `__fgets_chk`가 됩니다. 이때 크기 1은 빈 줄이 아니라 `NULL`입니다. 런타임은 빈 줄을 돌려줍니다.
- **`scanf`, `fscanf`, `sscanf`**(issue #184)
  - `c::sscanf(s, 형식, &mut [c::In::I32(&mut n), ...])`처럼 씁니다. 형식은 C의 것을 그대로 쓰고, 값을 저장하는 변환마다 `In` 하나를 넘깁니다. `scanf`와 `fscanf`는 `c::stdin` 모듈에 있습니다.
  - 변환은 `%d %i %u %x %X %o %c %s %[...] %n %%`와 `%f %e %g %a`이고, 폭, `*`, 정수의 `hh h l ll z j t`, 실수의 `l`을 받습니다.
  - glibc와 같은 것: 공백 건너뛰기, 돌려주는 개수, `EOF`와 0의 구분, 맞지 않은 글자가 읽히지 않고 남는 것, `long`을 넘는 `%d`가 `LONG_MAX`를 `int`로 자른 값(-1)이 되고 `ERANGE`가 남는 것
  - `char` 배열은 `In::Str(&mut buf)`(NUL까지 씀)나 `In::Text(&mut vec, 배열 크기)`(NUL 없이 담음)로 받습니다.
  - 다음은 `outside rustport v1`이라는 말과 함께 프로그램을 멈춥니다: 배열보다 긴 값, 변수의 타입이 변환과 다름, 변수가 모자람, `0b`로 시작하는 `%i`(C 표준 버전에 따라 다름), `nan(...)`(glibc 버전에 따라 다름), `float`가 정확히 담지 못하는 16진 실수
- **`getline`**(issue #184): `c::stdin::getline(&mut line, &mut cap, &f)`. 줄바꿈과 NUL 바이트를 남기고, 줄바꿈 없는 마지막 줄도 줍니다. 입력이 끝나면 -1이고 `line`은 그대로입니다. `cap`은 glibc가 늘리는 크기와 같습니다. `fgets`, `getc`, `fscanf`와 같은 버퍼에서 읽으므로 섞어 불러도 이어집니다.
- **`fseek`, `ftell`, `rewind`, `ungetc`**(issue #318): `c::stdin` 모듈에 있습니다. `fseek(f, 0, SEEK_END)`는 `c::stdin::fseek(&f, 0, c::stdin::SEEK_END)`이고, `fseeko`와 `ftello`도 같은 함수로 옮깁니다.
  - `fseek`: 쓰려고 모아 둔 글자를 먼저 파일에 쓰고 옮깁니다. 성공하면 미리 읽은 글자와 `ungetc`로 되돌린 글자를 버리고 `feof`를 지웁니다. 파일의 처음보다 앞이면 `EINVAL`, 파이프면 `ESPIPE`로 -1을 돌려주고 읽던 자리는 그대로입니다. 파일의 끝을 넘는 것은 오류가 아닙니다.
  - `ftell`: 아직 읽지 않은 글자를 빼고, 아직 쓰지 않은 글자를 더한 위치입니다. `a`로 연 파일은 파일의 끝에서 시작합니다.
  - `rewind`: 옮기지 못해도(파이프) `feof`와 `ferror`를 지웁니다.
  - `ungetc`: 읽은 것과 다른 글자도, 여러 개도 되돌립니다. 파일의 내용은 바뀌지 않습니다.
  - 시험 `positions_match_the_c_library`가 `c_positions.c`를 그 자리에서 `cc`로 빌드해, 무작위로 정한 600가지 호출 순서의 결과를 런타임과 비교합니다.
  - 알려진 차이는 세 가지입니다. 읽는 중인 파일을 다른 핸들로 고친 뒤 `rewind`하면 glibc는 이미 읽어 둔 예전 내용을 주고, 런타임은 파일에서 새로 읽은 내용을 줍니다(issue #316). 옮긴 뒤에 `getline`이 늘리는 `cap`은 glibc와 다를 수 있습니다(읽는 내용과 길이는 같음). `ungetc`로 되돌린 글자는 `fseek`가 실패해도 남습니다(glibc는 이때도 버림, C 표준은 정하지 않음).
- **`rand`, `srand`**(issue #184): glibc의 가산 생성기입니다. 같은 씨앗이면 같은 수가 나오고, `srand` 없이 부르면 씨앗 1입니다.
- **한 호출의 인자를 계산하는 순서**(issue #184): C는 순서를 정하지 않습니다. x86-64의 gcc는 마지막 인자부터, AArch64의 gcc와 clang은 첫 인자부터 계산합니다. Rust는 첫 인자부터입니다. 그래서 `printf("%d %d", rand(), rand())`를 그대로 옮기면 x86-64의 gcc로 빌드한 원본과 두 수가 뒤바뀝니다. AArch64의 gcc 14.2와 clang 18은 실행해서 확인했고, x86-64의 gcc는 13과 14의 소스를 읽었습니다(`PUSH_ARGS_REVERSED`).
  - `rand`, `srand`, `scanf`, `fscanf`, `getline`의 설명이 이 순서를 알리고, 값을 먼저 지역 변수에 담게 합니다. 기준은 x86-64의 gcc이고, 케이스의 출력이 다르면 그쪽을 따릅니다.
  - `t[rand() % n] = rand();`처럼 값이 호출 하나뿐인 대입은 gcc가 첨자를 먼저, clang과 Rust가 값을 먼저 계산합니다. `rand() % m`처럼 값이 식이면 모두 값을 먼저 계산합니다(gcc 14.2와 clang 18로 실행). 이 차이는 프롬프트에 없습니다.
  - 이 함수들을 부르지 않고 `getchar()`만 한 호출에 두 번 쓰는 프로그램의 프롬프트에는 이 안내가 없습니다(녹화한 프롬프트를 바꾸지 않으려는 것입니다).
- **쓸 때만 보이는 함수**(issue #184): 위의 `scanf` 계열, `getline`, `fseek`, `ftell`, `rewind`, `ungetc`, `rand`, `srand`와 `strtoll`, `strtoul`, `strtof`, `atof`, `atol`, `bsearch`, `atexit`은 프로그램이 그 C 함수를 부를 때만 프롬프트에 나옵니다(`skeleton::RUNTIME_C_ON_USE`, IR의 `library_calls`). 다른 프로그램의 프롬프트와 녹화는 그대로입니다. `src/c.rs` 파일은 어느 크레이트에서나 같습니다.
- **`atexit`**(issue #316): `c::atexit(cleanup)`. `exit`과 `main`이 끝날 때, 나중에 넘긴 함수부터 부르고 그 뒤에 열린 파일을 씁니다. 부르는 도중에 넘긴 함수는 바로 다음에 부릅니다(glibc 2.39의 `stdlib/exit.c`를 읽음). 늘 0을 돌려줍니다.
- **`bsearch_by`**(issue #219): glibc의 `bsearch`와 같은 순서로 비교하고 같은 원소를 찾습니다. 포인터 대신 첨자를 돌려주고, `NULL`은 `None`입니다. 시험 `bsearch_by_finds_what_the_c_library_finds`가 `c_bsearch.c`를 그 자리에서 `cc`로 빌드해, 크기 64까지의 표에 같은 키가 이어지는 모든 경우, 키가 없는 경우, 정렬되지 않은 표의 비교 순서와 결과를 견줍니다.
- **오류**: `errno`/`set_errno`, `strerror`(glibc 영어 문구, `Unknown error 1000`), `perror`
- **숫자**: `strtol`/`strtoll`/`strtoul`/`strtod`/`strtof`는 읽은 바이트 수를 함께 돌려줍니다(`end - s`). 잘린 입력, 진법 접두사, 넘침(`ERANGE`와 `LONG_MAX`), `inf`/`nan`, 16진 실수를 다룹니다. `atoi`/`atol`/`atof`는 값만 돌려줍니다. `strtoull`과 `strtoumax`는 `strtoul`로, `strtoimax`는 `strtoll`로, `atoll`은 `atol`로 옮깁니다.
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
  - 응답 검사는 원본 C 함수가 쓰기 모드로 `fopen`하지 않으면 `rt_fopen_write`를 거절합니다(아래 "응답 검사").

## 모델이 채우는 것

- **시스템 프롬프트** `prompt::SYSTEM_C`: 고정 규칙만 있고 코드와 경로는 없습니다(결정 9).
  - safe Rust만 씁니다. unsafe, extern, 날 포인터, macro_rules, include 계열을 쓰지 않습니다.
  - c2rust 번역은 참고일 뿐 복사하지 않습니다(결정 2).
  - `malloc`/`realloc`/`free`는 `Vec`, `Box`, `Option<Box<T>>`로 옮깁니다(결정 3). 해시 테이블 버킷과 사슬 순서처럼 C가 만드는 순서는 그대로 둡니다.
  - 정수는 C 폭 그대로이고, 부호 없는 연산과 해시는 `wrapping_*`입니다.
  - issue #28의 결정 세 가지를 적었습니다. C가 `char`를 `int`로 넓히는 곳은 `b as i8 as i32`, `%s`·`puts`·`fputs`는 첫 NUL에서 멈춤, 닫지 않은 쓰기 `FILE`은 `exit`에서 써짐입니다.
  - 출력, 파일, `exit`, `errno`는 런타임 `c::` 함수로만 합니다. 쓰기 `fopen`은 `c::rt_fopen_write`입니다.
  - `qsort`는 `sort_by`로 옮기게 합니다. 프롬프트에는 `qsort`가 안정 정렬이 아니라고 적혀 있는데 사실과 다릅니다(위의 issue #219). 녹화한 프롬프트라 고치지 않았고, 시키는 방법은 맞습니다.
- **사용자 프롬프트**(모듈마다)
  - 런타임 `crate::c`의 공개 시그니처와 문서
  - 크레이트 개요: 모듈마다 타입, 상수, 시그니처. 모델이 앞에서 쓴 시그니처와 타입도 들어갑니다.
  - `.c` 파일과 같은 이름의 `.h` 파일, 그리고 그 모듈이 `#include "..."`하는 프로젝트 파일 전부(각각 한 번). 구조체 필드, `#define` 상수의 값, 프로토타입이 헤더에 있기 때문입니다(issue #35). 짝 `.c`가 없는 헤더의 상수(`#define LIMIT 480`)도 그 헤더를 include하는 모듈의 프롬프트에 값과 함께 나옵니다. `#define`과 프로토타입만 있어 모듈이 되지 않는 헤더(`common.h`)와 다른 헤더를 거쳐 들어오는 헤더(`main.c` -> `calc.h` -> `common.h`)도 넣습니다(issue #37). `convert`가 링크를 따라가지 않고 소스와 같은 상한으로 읽습니다.
  - c2rust를 돌렸으면 물어보는 함수의 기계 번역. "참고일 뿐 복사하지 말 것"이라는 줄 아래에 둡니다.
  - 채울 함수 목록. 규칙이 모델에게 넘긴 타입(`Strbuf` 등)도 "이 응답에서 정의할 것"으로 적고, 응답이 정의하면 다시 묻지 않습니다.
- **함수 없는 헤더의 타입**(issue #35): 짝 `.c`가 없는 헤더(`types.h`)는 그 자체가 모듈이고, 채울 함수가 없습니다. 그 헤더에 모델이 정의할 타입(포인터 필드가 있는 구조체)이 있으면 그 모듈만의 프롬프트("Write these types of src/types.rs")로 묻습니다. 헤더 모듈은 그것을 include하는 모듈보다 먼저 채우므로, 뒤 모듈의 개요에 그 타입이 나옵니다. 응답이 타입을 빠뜨리면 문제로 돌려 다시 묻고(컴파일 재시도 상한 안), 끝내 없으면 보고서 노트에 남깁니다.
- **모델이 시그니처를 정하는 함수**: 규칙이 타입을 옮기지 못한 함수(`void *`, 모델이 정하는 구조체의 포인터, 길이 없는 배열)는 시그니처 없이 묻습니다. 응답의 시그니처를 그대로 받습니다. 모듈은 import 순서(`strbuf`, `table`, `main_c`)로 채우므로, 뒤 모듈의 프롬프트 개요에 앞에서 정한 시그니처와 타입이 나옵니다. 1B의 제네릭 함수와 같은 경로입니다.

### 응답 검사

TypeScript·Python과 같은 규칙(시그니처, `todo!` 금지, unsafe·extern·매크로 정의 금지, 허용 크레이트, 네트워크, `std::fs` 금지, 다른 프로그램 실행 금지)에 C 규칙을 더했습니다.

- `std::process`는 Python처럼 아예 쓰지 않습니다. `exit(n)`은 `c::exit(n)`이고, stdout과 열린 쓰기 파일을 먼저 씁니다.
- 표준 입출력은 런타임으로만 씁니다. 다음을 거절합니다.
  - `println!`, `print!`, `eprintln!`, `eprint!`, `dbg!`
  - `io::stdout`/`stderr`/`stdin` 경로
  - `use std::io::{stdout}`, `use std::io::*`, `io`를 다른 이름으로 가져오기
  - 이유: 런타임 stdout은 glibc처럼 버퍼링되므로, 이를 거치지 않은 출력은 stderr와 섞이는 순서가 원본과 달라집니다.
- `c::rt_fopen_write`는 원본 C 함수가 쓰기 모드로 `fopen`할 때만 받습니다. `std::fs` 거절 문구에는 C 런타임의 파일 함수 목록이 나옵니다.
- C에는 TypeScript·Python의 권한(mode) 검사가 없습니다. C는 8진수를 `0644`로 쓰고, wordstat는 권한을 주지 않습니다.

## 시험

- `tests/frontend_c.rs`: clang이 있어야 합니다.
  - wordstat의 모듈, 구조체, 함수 타입, 상수, 매크로, import를 확인합니다. c2rust가 있으면 함수별 기계 번역과 `main_0`도 확인합니다.
  - `tests/fixtures/c/outside`: 범위 밖 구문을 하나씩 넣은 픽스처입니다. 모두 `unsupported`에 위치와 함께 나와야 합니다.
  - `tests/fixtures/c/shapes`: typedef 구조체, enum 값, 상수, 바뀌는 전역, `&[T]`/`&mut T`/`r#move`, `main(void)`의 뼈대를 확인합니다. issue #28로 `reverse(int *a, int n)`(`&mut [i32]`), 길이 없이 첨자를 쓰는 `peek(const int *p)`(모델), `'\xe9'` 상수(`233`)를 더했습니다.
  - `tests/fixtures/c/review28`(issue #28): 배열 매개변수(`&mut [T]`, 길이 없는 첨자는 모델), 헤더의 `static inline` 함수, C 타입 `arg`, 표준 함수와 이름이 같은 프로젝트 함수(`clock`), `@`와 `-`로 시작하는 파일 이름(`@main.c`, `-flags.c`)을 확인합니다.
  - `scanf` 형식마다 범위 안인지, 밖이면 어떤 이유로 표시되는지와, 실행마다 달라지는 씨앗의 표시를 확인합니다(issue #184).
  - `tests/fixtures/c/nullcheck`(issue #35): NULL과 비교하는 포인터 매개변수(`==`, `!=`, `!`, `if`, `while`, `&&`, `?:`)는 `null_checked`이고 시그니처를 모델이 정합니다. 비교하지 않는 `const char *`는 `&[u8]`입니다.
  - 시험 안에 적은 C 소스로 이름 없는 typedef enum의 여러 모양과, 문자열 표를 쓰는 방식마다 상수가 되는지 이유가 남는지를 확인합니다(issue #160). `shapes`의 `notes`는 전부 비교합니다. 같은 방식으로 이름 없는 enum의 상수, 두 파일의 같은 이름, 합쳐 쓰는 enum, 일부만 채운 초기값, 전역 변수의 타입과 처음 값, 함수 포인터도 확인합니다(issue #181).
  - 매크로로 구문 트리가 상한을 넘으면 사용법 오류인지 확인합니다.
- `src/skeleton/runtime_c/tests.rs`: 런타임을 glibc 표와 비교합니다(버퍼링과 stdout·stderr 순서 포함). `scanf` 계열은 돌려준 값, 변수의 바이트, 읽지 않고 남은 바이트 수, `errno`를 비교합니다(issue #184).
- `tests/fill_c.rs`: 모델 없이 wordstat의 C 프롬프트(규칙, 런타임, 헤더, 기계 번역 표시, 모델 타입 요청)와 응답 검사의 C 규칙, 모델이 정한 시그니처가 뒤 모듈 프롬프트에 나오는지를 확인합니다. `tests/fixtures/c/headers`(issue #35)로 함수 없는 헤더의 타입 프롬프트와 include한 헤더가 프롬프트에 한 번씩 나오는지도 봅니다.
- `tests/convert.rs`: 런타임 밖 표준 함수(`time`)를 쓰는 프로젝트가 모델 호출 0회로 멈추는지 확인합니다. `headers` 픽스처를 정해 둔 응답으로 끝까지 변환해, 타입 프롬프트가 먼저 나오고 빠뜨린 타입을 다시 묻고 크레이트가 빌드되는지 확인합니다(issue #35). `tests/fixtures/skeleton/c-scan`은 `scanf`, `sscanf`, `getline`, `rand`를 쓰는 프로그램입니다. 정해 둔 응답으로 변환해 새 함수가 프롬프트에 나오고 원본의 케이스 2개를 통과하는지 확인합니다(issue #184). 녹화 재생 시험은 보고서의 `frontend`(c2rust 사용 여부)도 봅니다.
  `tests/fixtures/skeleton/c-tables`(issue #160)는 이름 없는 typedef enum과 문자열 표를 두 파일에서 쓰는 프로그램입니다. 뼈대가 `cargo check`를 통과하는지와 상수의 타입, 보고서의 이유를 확인합니다. `c-globals`(issue #181)는 enum 상수, 두 파일의 같은 이름, 숫자와 구조체 표, 바뀌는 전역 변수, 함수 포인터를 쓰는 프로그램이고 같은 것을 확인합니다.
- CI는 wordstat 뼈대를 `--skeleton-only`로 만들어 `cargo check`합니다. CI에는 c2rust가 없으므로 그 경로는 서버에서 확인합니다.
