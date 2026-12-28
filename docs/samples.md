# 샘플 형식과 판정 규칙

rustport의 모든 단계는 이 문서의 규칙으로 "변환한 Rust 프로그램이 원본과 똑같이 동작하는가"를 판정합니다. 구현은 `src/sample.rs`(형식), `src/exec.rs`(실행), `src/outcome.rs`(비교와 `expected/`), `src/commands.rs`(명령)에 있습니다. 실행 격리는 [docs/sandbox.md](sandbox.md)에 따로 적었습니다.

## 폴더 구조

```
samples/<lang>/<name>/
  sample.toml
  src/                   원본 코드
  cases/<case-name>/
    case.toml
    input/               실행 전에 작업 폴더로 복사할 파일(선택)
    <stdin 파일>         case.toml의 stdin이 가리키는 파일(선택)
    expected/            rustport record가 씁니다. 손으로 고치지 않습니다.
  reference-rust/        사람이 손으로 옮긴 Rust 정답 크레이트
```

- `<lang>`은 `python`, `ts`, `c`, `go`, `java`, `kotlin` 중 하나입니다.
- 케이스 폴더 이름에는 영문, 숫자, `-`, `_`, `.`만 쓸 수 있고 `.`으로 시작할 수 없습니다. 케이스는 폴더 이름순으로 실행합니다. `.`으로 시작하는 폴더와 일반 파일은 케이스로 보지 않습니다.
- `cases/` 아래에 링크가 있으면 사용법 오류(종료 코드 2)입니다. 링크를 말없이 건너뛰면 케이스 하나가 빠진 채로 전부 통과로 판정될 수 있기 때문입니다. `cases` 폴더 자체가 링크여도 사용법 오류입니다.
- `sample.toml`과 `case.toml`은 링크가 아닌 일반 파일이어야 합니다. 링크면 따라가지 않고 사용법 오류(종료 코드 2)로 끝냅니다.
- `src` 폴더 자체가 링크여도 사용법 오류(종료 코드 2)입니다. 원본 격리는 `{src}`를 읽기 허용으로 열고 링크를 따라가므로, 링크 하나로 샘플이 격리의 읽기 경계를 넓힐 수 있기 때문입니다. `record`, `compare`, `convert`가 샘플을 읽을 때(`sample::load`) 모두 이 확인을 거칩니다.

## sample.toml

```toml
name = "csvsum"                 # 영문, 숫자, -, _
lang = "python"                 # python | ts | c | go | java | kotlin
description = "판매 CSV를 지정한 열로 묶어 집계하는 CLI"

[original]
build = ["cc", "-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-o", "{bin}", "{src}/main.c"]   # 선택
run = ["python3", "-B", "{src}/main.py"]

[rust]
bin = "csvsum"                  # cargo build --release가 만드는 실행 파일 이름
```

- 모든 키가 필수이고(`build`만 선택), 모르는 키는 오류입니다.
- 명령 배열의 각 문자열에서 `{src}`는 샘플 `src/`의 절대 경로로, `{bin}`은 빌드 결과 경로로 바뀝니다. 다른 중괄호는 그대로 둡니다. `build` 없이 `run`에 `{bin}`을 쓰면 오류입니다.
- `run` 뒤에 케이스의 `args`가 붙습니다. 셸을 거치지 않습니다.
- `run`의 첫 낱말이 `{bin}`이면 원본은 `argv[0]`으로 `sample.toml`의 `name`을 받고, 변환한 프로그램도 같은 이름을 받습니다(issue #190). 원본의 실행 파일은 명령마다 새 임시 폴더에 있고 변환한 것은 다른 폴더에 있어서, 전에는 `usage: %s <file>`에 `argv[0]`을 찍는 케이스가 기록한 뒤에도 `record --check`와 `compare`에서 항상 다르다고 나왔습니다. 그래서 C의 `argv[0]`, Go의 `os.Args[0]`과 `flag`의 기본 사용법(`Usage of invstock:`)을 케이스로 쓸 수 있습니다.
  - `run`이 다른 프로그램으로 시작하면(`python3`, `node`, `sh`) 그 프로그램의 `argv[0]`은 그대로입니다. `["sh", "-c", "exec {bin}"]`처럼 안에서 부른 빌드 결과도 경로를 받습니다.
  - 이름에는 `/`가 없습니다. `argv[0]`을 경로로 써서 자기 자신을 다시 실행하거나(`execvp`도 마찬가지입니다) 옆의 파일을 찾는 프로그램은 찾지 못합니다.
  - `argv[0]`에 `/`가 있을 때만 도는 분기(`strrchr(argv[0], '/')`로 폴더를 떼는 코드)는 케이스로 확인되지 않습니다.
- `run`이 인터프리터에 스크립트를 주면(`python3 {src}/main.py`, `node {src}/main.ts`) 원본은 `sys.argv[0]`이나 `process.argv[1]`로 그 절대 경로를 받습니다. 경로는 컴퓨터마다 다르므로, 케이스의 stdout, stderr, 만든 파일의 내용에 이 경로가 나오면 파일 이름(`main.py`, `main.ts`)으로 바꿔 기록하고 비교합니다(issue #190). 변환한 프로그램의 `sys.argv[0]`과 `process.argv[1]`도 이 파일 이름입니다. 그래서 `usage: %s <file>`에 스크립트 이름을 찍는 케이스를 쓸 수 있습니다.
  - 원본이 실행 중에 보는 값은 절대 경로 그대로여서, 스크립트 옆의 파일을 찾는 코드는 전과 같이 돕니다. 변환한 프로그램에는 폴더가 없으므로 그런 코드의 결과는 다를 수 있습니다.
  - 스크립트는 `run`에서 `{src}/`로 시작하는 첫 낱말입니다. `node`가 먼저 불러들이는 파일(`--import`, `-r`, `--require`, `--loader`, `--experimental-loader`, `--env-file`, `--env-file-if-exists` 바로 다음 낱말)은 세지 않습니다. `node --import {src}/hook.mjs {src}/main.ts`의 스크립트는 `main.ts`입니다(issue #225).
  - 같은 경로를 다르게 적은 것도 바꿉니다(issue #225). `json.dumps`가 ASCII로 적은 것(`/home/\ub098/main.py`), 파일 URL로 적은 것(`import.meta.url`의 `%EB%82%98`), 작업 폴더에서 거슬러 올라가는 상대 경로(`os.path.relpath`의 `../../home/me/src/main.py`)입니다. 상대 경로는 앞의 `../`까지 함께 지웁니다. 작업 폴더와 샘플이 앞부분을 같이 쓰면(둘 다 `/tmp` 아래) 상대 경로에 스크립트의 전체 경로가 없으므로 바꾸지 못합니다.
  - 바꾸는 것은 이 경로뿐입니다. 스크립트의 폴더만 따로 찍거나 경로의 길이로 줄을 맞추는 출력, Node의 `process.argv[0]`(원본은 `node`의 절대 경로, 변환 결과는 `node`)은 여전히 다르다고 나옵니다.
  - 바꾼 뒤에도 기록할 stdout, stderr, 만든 파일의 내용에 샘플 `src/`의 절대 경로가 남아 있으면 `record`가 케이스 이름과 함께 경고합니다(issue #225). 그 기대 결과는 다른 컴퓨터에서 맞지 않습니다.
  - 이 규칙이 생기기 전에 절대 경로가 기록된 케이스는 다시 기록해야 합니다.
- 권장: `run`은 셸 스크립트나 `npx`, `npm run` 같은 래퍼 없이 인터프리터(`python3`, `node`)나 빌드 결과(`{bin}`)를 바로 부릅니다. Landlock ABI 5 이하의 커널(이 서버는 ABI 4)에서는 rustport가 띄운 프로세스만 자기 자신에게 신호를 보낼 수 있고, 그 자손은 `raise`, `abort`, 자기 스레드로 보내는 신호가 거절됩니다([docs/sandbox.md](sandbox.md)의 seccomp 신호 규칙). 래퍼를 거치면 실제 프로그램이 자손이 되어 원본만 다르게 동작할 수 있습니다. 래퍼가 하는 일(작업 폴더, 환경 변수)은 `case.toml`과 `args`로 옮깁니다.
- `build`와 `run`은 임의 명령입니다. 샘플 폴더를 받아 `record`나 `compare`를 실행하는 것은 그 코드를 실행하는 것과 같습니다. 격리 안에서 돌지만([docs/sandbox.md](sandbox.md)), 남이 준 샘플 폴더는 남이 준 프로그램처럼 다뤄야 합니다.
- `build`는 명령 한 번(`record`, `compare` 한 번)에 한 번만 임시 폴더에서 실행하고 결과를 재사용합니다. 환경은 케이스와 같은 깨끗한 환경이고 시간 제한은 300초입니다. 격리 안에서 샘플 `src/`를 읽고 그 임시 폴더에만 쓸 수 있으며, 빌드용 자원 상한이 걸립니다. C 샘플의 `cc`, `gcc`, `clang`에는 `-fsigned-char`를 더합니다([docs/convert-c.md](convert-c.md)의 "`char`의 부호").
- Python 샘플은 `python3 -B`로 실행합니다. `-B`가 없으면 Python이 `src/__pycache__`를 써서 샘플 폴더가 바뀝니다.
- TypeScript 샘플은 Node의 타입 제거로 `.ts`를 바로 실행합니다(`node --disable-warning=ExperimentalWarning {src}/main.ts`, Node 22.18 이상). 경고를 끄는 옵션은 Node 버전에 따라 stderr가 달라지지 않게 합니다.
- Go 샘플은 `src/`가 모듈 하나입니다(`go.mod`, 표준 라이브러리만). 빌드는 `["go", "-C", "{src}", "build", "-trimpath", "-o", "{bin}", "."]`, 실행은 `["{bin}"]`입니다. 빌드는 임시 폴더에서 돌기 때문에 `-C {src}`로 모듈 폴더에서 빌드합니다. Go 빌드에는 Go 설정이 더해집니다(`GOTOOLCHAIN=local`, `GOPROXY=off`, `GOFLAGS=-mod=mod -buildvcs=false`(빌드가 git을 부르지 않음), `CGO_ENABLED=0`, `GOWORK=off`, `GOENV=off`, `GOTELEMETRY=off`, 빌드 임시 폴더 안의 `GOCACHE`·`GOPATH`·`GOMODCACHE`). 그래서 내려받기 없이 설치된 Go만 쓰고, 캐시는 빌드가 끝나면 함께 지워집니다. 케이스는 빌드된 실행 파일을 다른 언어와 같은 환경으로 실행합니다.
- Java 샘플은 `src/`가 패키지의 뿌리입니다(`src/tabbook/Main.java`는 `tabbook.Main`). 표준 라이브러리만 쓰고 Maven이나 Gradle은 부르지 않습니다. 빌드는 `["javac", <JVM 옵션>, "--release", "25", "-d", "{bin}", "-sourcepath", "{src}", "{src}/tabbook/Main.java"]`, 실행은 `["java", <JVM 옵션>, "-cp", "{bin}", "tabbook.Main"]`입니다.
  - `{bin}`은 실행 파일이 아니라 `javac -d`가 만드는 클래스 폴더입니다.
  - 소스는 진입 클래스 하나만 적습니다. 나머지는 `-sourcepath {src}`로 찾으므로, 진입 클래스에서 쓰지 않는 파일은 컴파일하지 않습니다.
  - 기대 출력은 JDK 25의 것입니다. `Double.toString`의 결과가 JDK 19에서 바뀌었기 때문입니다. `--release 25`는 더 낮은 JDK에서 빌드를 멈추게 합니다(`error: release version 25 not supported`).
  - JVM 옵션은 `-Xmx256m`(빌드는 `-J-Xmx512m`), `-XX:+UseSerialGC`, `-XX:ActiveProcessorCount=2`, `-XX:-UsePerfData`입니다. 이유는 [docs/sandbox.md](sandbox.md#5-jvm)에 있습니다. `JAVA_TOOL_OPTIONS`나 `JDK_JAVA_OPTIONS`로 주지 않습니다. JVM이 그 값을 stderr에 한 줄로 알려서 케이스의 stderr가 바뀌기 때문입니다.
  - 케이스의 `env`로 `LC_ALL`을 바꾸지 않습니다. JDK 25는 표준 입력을 로캘과 관계없이 UTF-8로 읽지만, `System.out`과 `System.err`의 문자 집합은 로캘에서 정합니다(`stdout.encoding`, `stderr.encoding`). 기본값인 `LC_ALL=C.UTF-8`에서는 UTF-8이고, `LC_ALL=C`면 원본만 한글을 `?`로 씁니다. 변환한 프로그램은 언제나 UTF-8로 씁니다.
- Kotlin 샘플은 `src/`가 패키지의 뿌리입니다(`src/stride/Main.kt`의 `main`은 `stride.MainKt`). 표준 라이브러리만 쓰고 Gradle이나 Maven은 부르지 않습니다. 빌드는 `["kotlinc", <JVM 옵션>, "-Dkotlin.colors.enabled=false", "-Xjdk-release=25", "-include-runtime", "-d", "{bin}.jar", "{src}"]`, 실행은 `["java", <JVM 옵션>, "-cp", "{bin}.jar", "stride.MainKt"]`입니다.
  - 빌드 결과는 `{bin}.jar` 하나입니다. `-include-runtime`이 Kotlin 표준 라이브러리를 함께 넣으므로 실행에는 `java`만 필요합니다. `-include-runtime`은 `-d`가 `.jar`일 때만 됩니다.
  - `{src}`를 폴더로 주므로 그 아래의 `.kt` 파일을 모두 컴파일합니다.
  - 실행에 `kotlin` 명령을 쓰지 않습니다. 셸 스크립트이고, 2.5.0에서는 실행할 때마다 stderr에 폐기 예정 경고를 냅니다.
  - 기대 출력은 JDK 25와 Kotlin 2.5.0의 것입니다. `-Xjdk-release=25`는 더 낮은 JDK에서 빌드를 멈추게 합니다(`option is not supported by used JDK`). 다른 판의 `kotlinc`는 멈추지 않습니다.
  - JVM 옵션은 Java 샘플과 같고, 컴파일러의 힙만 `-J-Xmx1g`입니다. `-Dkotlin.colors.enabled=false`의 이유는 [docs/sandbox.md](sandbox.md#5-jvm)에 있습니다.

## case.toml

```toml
args = ["sales.csv", "--by", "region"]   # 기본값 []
stdin = "stdin.csv"                       # 케이스 폴더 안의 파일. 없으면 stdin은 비어 있습니다.
env = { MODE = "fast" }                   # 기본 환경 위에 더할 변수
stderr = "exact"                          # exact(기본) | ignore
timeout_secs = 10                         # 1~600, 기본 10
```

- 모든 키가 선택이고, 모르는 키는 오류입니다.
- `stdin`은 케이스 폴더 안의 상대 경로여야 합니다(절대 경로, `..` 불가). 링크가 아닌 일반 파일이어야 하고, 경로 중간의 폴더도 링크면 안 됩니다. 이 검사는 케이스를 읽을 때 한 번, 파일을 복사하거나 읽을 때마다 다시 합니다(링크를 따라가지 않고 엽니다).
- `input`이 있으면 링크가 아닌 폴더여야 합니다. 케이스를 읽을 때 한 번 보고, 실행 전에 복사할 때마다 다시 봅니다. 읽은 뒤에 링크로 바뀌어 있으면 그 케이스는 `error`입니다.

## 케이스 실행 규칙

원본과 Rust 모두 같은 규칙으로 실행합니다.

- 실행마다 새 임시 폴더를 만들고 `input/`의 파일을 복사한 뒤 그 폴더를 작업 폴더(cwd)로 씁니다. 원본과 Rust는 서로 다른 임시 폴더에서 실행합니다. 실행이 끝나면 임시 폴더를 지웁니다. 임시 폴더는 `~/.cache/rustport/tmp` 아래에 생깁니다([docs/sandbox.md](sandbox.md#임시-폴더)).
- 환경 변수는 모두 비우고 다음만 넣습니다. 케이스의 `env`가 마지막에 더해지고 같은 이름이면 덮어씁니다.
  - `PATH`: rustport를 실행한 환경의 값
  - `HOME`, `TMPDIR`: 작업 폴더와 다른, 비어 있는 임시 폴더(각각 따로)
  - `LC_ALL=C.UTF-8`, `TZ=UTC`, `PYTHONHASHSEED=0`, `NO_COLOR=1`
- stdin은 `stdin` 파일 내용이고, 없으면 바로 끝(EOF)입니다. 실행 전에 그 파일을 실행의 임시 폴더로 복사해서 넘기므로, 프로그램이 `/dev/stdin`을 경로로 다시 열어도(`readFileSync("/dev/stdin")`, `fopen("/dev/stdin")`) 격리 안에서 읽힙니다. 케이스 폴더 자체(`expected/`가 있는 곳)는 격리 안에서 읽을 수 없습니다.
- `record`는 원본 출력에 `Permission denied`나 `Operation not permitted`가 있거나 원본이 `SIGXFSZ`로 끝나면, 격리나 자원 상한 때문일 수 있다는 경고와 해당 케이스 이름을 stderr에 한 줄 냅니다(`--check`도 같음). 기록은 그대로 합니다. 원본이 원래 그렇게 동작하는지 확인하세요.
- 실행은 격리 안에서 합니다([docs/sandbox.md](sandbox.md)). 원본은 샘플 `src/`를, Rust는 빌드한 실행 파일만 읽을 수 있고, 둘 다 자기 작업 폴더와 `HOME`, `TMPDIR`에만 쓸 수 있습니다. 그 위의 실행 폴더(`../`)를 포함해 다른 곳에 쓰면 `Permission denied`로 실패합니다. 소켓은 만들 수 없습니다. 파일 하나 64MiB, 프로세스 하나의 데이터 메모리 2GiB 같은 자원 상한이 걸립니다.
- umask는 rustport를 실행한 계정과 관계없이 `0022`로 시작합니다. 복사한 `input/` 파일은 `0644`(원래 실행 비트가 있으면 `0755`), 폴더는 `0755`로 맞춥니다. 그래서 기록한 계정과 비교하는 계정의 umask나 체크아웃 상태가 달라도 같은 권한 비트가 나옵니다(issue #71).
- 프로그램은 자기 프로세스 그룹에서 실행합니다. 프로그램이 끝나거나 시간 제한을 넘기거나 출력 상한을 넘기면 그룹 전체를 종료합니다. `setsid`로 그룹을 벗어난 프로세스도 프로그램이 끝날 때 rustport가 찾아서 끝냅니다(rustport가 자식 회수자입니다). 그래서 프로그램이 남긴 프로세스는 다음 케이스 전에 모두 끝납니다.
- 시간 제한을 넘기면 그 케이스는 `error`이고 문구에 "시간 초과"가 들어갑니다.
- stdout과 stderr는 각각 16MiB까지 받습니다. 넘으면 그 케이스는 `error`입니다.
- 작업 폴더와 `input/`, `expected/files/`는 파일과 폴더를 합쳐 1만 개, 파일 크기 합계 64MiB까지 읽습니다. 작업 폴더에 링크나 일반 파일이 아닌 항목이 생기면 그 케이스는 `error`입니다. 목록을 만든 뒤 각 파일은 그 폴더에서부터 링크를 따라가지 않고 엽니다. 그 사이에 파일이나 중간 폴더가 링크로 바뀌어 있으면 읽지 않고 `error`로 끝냅니다.

### 비교 항목

| 항목 | 비교 방법 |
|---|---|
| stdout | 바이트 단위로 같아야 합니다. |
| stderr | 기본은 바이트 단위로 같아야 합니다. `stderr = "ignore"`면 비교하지 않습니다. |
| 종료 코드 | 같아야 합니다. 신호로 끝나면 `signal N`으로 적고 비교합니다. |
| 파일 | 실행 뒤 작업 폴더에 새로 생기거나 내용이 바뀐 파일의 경로와 내용(바이트)이 같아야 합니다. |
| 지운 파일 | 원본이 지운 `input/` 파일을 똑같이 지워야 하고, 원본이 지우지 않은 파일을 지우면 안 됩니다. |
| 권한 비트 | 작업 폴더에 새로 생기거나 바뀐 파일, 새로 만든 폴더(빈 폴더 포함), `HOME`과 `TMPDIR`에 남긴 파일과 폴더의 목록과 권한 비트(umask 적용 뒤)가 같아야 합니다. `HOME`, `TMPDIR`에 남긴 것은 내용은 보지 않고 경로와 권한만 봅니다. |

- 권한 비트는 `expected/modes.json`이 있는 기록에서만 비교합니다. 그 파일이 없는 이전 기록은 권한 비트를 비교하지 않고, `record`로 다시 기록하면 생깁니다.
- 보고서의 경로는 작업 폴더 기준 상대 경로이고, 폴더는 `/`로 끝납니다(`out/`). `HOME`과 `TMPDIR`에 남긴 것은 `/HOME/<경로>`, `/TMPDIR/<경로>`로 적습니다(작업 폴더의 경로는 `/`로 시작하지 않습니다).
- 케이스는 `HOME`이나 `TMPDIR`에 이름이 실행마다 바뀌는 파일을 남기지 않아야 합니다(`record`의 두 번 실행이 달라져 기록하지 못합니다).
- 수정 시각은 비교하지 않습니다.
- 줄 번호는 1부터 셉니다. 줄은 `\n`까지 포함해 비교하므로, 마지막 줄바꿈만 다른 경우도 그 줄의 차이로 잡힙니다.

## expected/

`rustport record`가 원본으로 씁니다.

```
expected/
  stdout          stdout 그대로
  stderr          stderr 그대로(stderr = "ignore"인 케이스도 기록은 합니다)
  exit_code       "0\n", "2\n", "signal 9\n" 같은 한 줄
  files/<경로>    실행 뒤 새로 생기거나 바뀐 파일(있을 때만 폴더가 생깁니다)
  deleted         원본이 지운 input 파일 경로, 한 줄에 하나(있을 때만)
  modes.json      권한 비트 비교 항목: 경로에서 8진수 네 자리 문자열로 가는 JSON 객체
                  ({"out/": "0755", "out/report.txt": "0600"}). 비어 있어도 씁니다.
  requested_modes.json
                  같은 케이스를 umask 0으로 한 번 더 실행해 만든 것의 권한 비트, modes.json과
                  같은 형식({"out/": "0775"}). 원본이 요청한 비트이고, convert의 권한 상한
                  안전망만 읽습니다(PR #74 리뷰). compare는 보지 않습니다.
```

`expected/`와 그 바로 아래 파일(`stdout`, `stderr`, `exit_code`, `deleted`, `modes.json`, `requested_modes.json`)은 링크가 아닌 진짜 폴더와 일반 파일이어야 합니다. 링크면 따라가지 않고 그 케이스를 `error`로 보고합니다. 샘플과 함께 받은 `expected/`가 샘플 밖 파일을 가리켜도 그 내용이 보고서나 프롬프트로 나가지 않게 하기 위해서입니다.

- `record`는 케이스마다 원본을 두 번 실행합니다. 두 결과가 위 비교 항목에서 하나라도 다르면 그 케이스를 실패로 알리고 `expected/`를 쓰지 않습니다(기존 기록은 그대로 둡니다).
- 두 결과가 같으면 umask 0으로 한 번 더 실행해 `requested_modes.json`을 씁니다. 이 실행의 출력은 비교하지 않습니다. 케이스 umask 0o022는 그룹·기타 쓰기 비트를 지우므로(0o664 요청이 0644로 남음), 원본이 실제로 요청한 비트는 이 실행에서만 보입니다.
- 케이스를 실행하는 임시 폴더는 만든 직후 0o700으로 바꿔 setgid를 지웁니다(issue #79). 리눅스는 setgid 폴더 안에 만든 폴더에 요청과 상관없이 setgid를 붙이므로, 캐시 폴더(`$XDG_CACHE_HOME`)가 setgid이면 원본이 만든 폴더가 모두 `2755`처럼 기록되어, setgid가 없는 환경의 기록과 compare나 `record --check`가 맞지 않았습니다. 이제 두 환경의 기록은 바이트 단위로 같습니다.
- 새 `expected/`는 케이스 폴더 안의 임시 폴더에 먼저 쓰고, 다 쓴 뒤 기존 폴더를 지우고 이름을 바꿉니다.
- `record --check`는 아무것도 쓰지 않고, 원본을 한 번 실행해 저장된 `expected/`와 비교만 합니다. `requested_modes.json`이 있으면 umask 0 실행도 한 번 더 해서 같은지 봅니다. CI가 이 명령으로 기록이 원본과 맞는지 확인합니다.

## rustport compare

```sh
rustport compare <샘플 폴더> --rust <크레이트 폴더> [--json] [--target-dir <폴더>] [--no-sandbox]
```

- 크레이트 폴더를 임시 폴더로 복사한 뒤(`target/`, `.git/` 제외) `cargo build --release --frozen`으로 빌드합니다. 크레이트 폴더에는 `Cargo.lock`이나 `target/`이 생기지 않습니다. 빌드 시간 제한은 900초입니다.
- 빌드 전에 사본을 검사합니다. 빌드 스크립트, cargo 설정, 허용 목록 밖 의존성, `src/` 밖의 소스가 있으면 빌드하지 않고 모든 케이스를 `error`로 보고합니다. 빌드는 격리 안에서, 깨끗한 환경으로 합니다. 자세한 것은 [docs/sandbox.md](sandbox.md#cargo-빌드)에 있습니다.
- `--rust`가 그 샘플의 `reference-rust/`가 아니면 신뢰하지 않는 크레이트로 봅니다. 이 커널에서 Landlock을 쓸 수 없으면 신뢰하지 않는 크레이트는 거절합니다(종료 코드 2). `--no-sandbox`를 주면 격리 없이 실행합니다.
- `--target-dir`를 주지 않으면 매번 새 임시 폴더에 빌드한 뒤 지웁니다.
- `--target-dir`를 주면 그 폴더를 cargo 빌드 폴더로 다시 써서 의존성 빌드를 재사용합니다.
  - 상대 경로는 rustport를 실행한 폴더 기준입니다.
  - 새 폴더나 빈 폴더, 이미 cargo가 빌드한 폴더(`.rustc_info.json`)에는 `CACHEDIR.TAG`를 씁니다. 그 밖의 비어 있지 않은 폴더는 사용법 오류(종료 코드 2)로 거절합니다. 잘못 준 경로를 지우지 않기 위해서입니다.
  - 같은 폴더를 쓰는 compare는 잠금 파일(`.rustport.lock`)로 한 번에 하나씩만 실행합니다. 크레이트 복사도 잠금을 잡은 뒤에 합니다.
  - `CACHEDIR.TAG`가 일반 파일이 아니면(링크 포함) 사용법 오류로 거절하고, `.rustport.lock`이 링크면 잠그지 못한 것으로 끝냅니다. 어느 쪽도 링크가 가리키는 파일을 쓰거나 만들지 않습니다.
  - 폴더 안의 `release`가 진짜 폴더가 아니면(링크 포함) 사용법 오류로 거절합니다. cargo가 링크 너머에 빌드하고 rustport가 거기서 실행 파일을 지우고 실행하게 되기 때문입니다. 이 확인은 `release` 한 단계만 봅니다. 이전 실행 파일을 지울 때도 링크를 따라가지 않고, 이 삭제를 `cargo clean` 앞과 `cargo build` 바로 앞에서 한 번씩 합니다(`compare --partial`은 빌드 폴더를 잠근 직후와 `cargo build` 바로 앞). 그래서 확인 뒤에 `release`가 링크로 바뀌면 그다음 cargo 명령이 그 폴더를 받기 전에 "이전 빌드 결과를 지우지 못했습니다"로 멈춥니다. 삭제 직후부터 그 cargo 명령이 끝날 때까지 사이에 바뀌는 경우는 격리(Landlock)가 켜져 있을 때만 막힙니다.
  - 같은 새 폴더로 compare 둘을 동시에 시작해도 둘 다 그 폴더를 씁니다(먼저 온 쪽이 쓴 `CACHEDIR.TAG`를 나중 쪽이 받아들입니다).
  - 빌드 전에 `cargo clean -p <패키지>`로 이 크레이트 패키지의 이전 결과만 지웁니다(의존성은 남깁니다). 이름이 같은 패키지는 같은 자리에 빌드되고 cargo는 파일 시각으로 다시 빌드할지 정하므로, 지우지 않으면 다른 크레이트의 빌드 결과를 "최신"으로 보고 그대로 실행할 수 있습니다. `[rust] bin` 이름의 이전 실행 파일은 그보다 먼저 지우고, `cargo build` 바로 앞에서 한 번 더 지웁니다.
- 케이스마다 원본도 한 번 더 실행해 실행 시간을 잽니다. 실행 시간은 보고만 하고 판정에는 쓰지 않습니다.
- Rust 빌드가 실패하면 cargo 출력 끝부분을 stderr에 보여 주고, 모든 케이스를 `error`로 보고합니다.

### 상태

- `pass`: 모든 비교 항목이 같습니다.
- `fail`: Rust 프로그램이 끝까지 실행됐지만 다른 항목이 있습니다. `mismatches`에 항목이 하나 이상 있습니다.
- `error`: 판정할 결과가 없습니다. 빌드 전 검사 거절, 빌드 실패, 시간 초과, 실행 실패, 출력 상한 초과, `expected/` 없음이 여기에 해당합니다. `mismatches`는 비어 있고, 이유는 텍스트 보고서(또는 `--json`일 때 stderr)에 한 줄로 나옵니다.

### --json 보고서 (schema_version 2)

stdout에 JSON 객체 하나와 줄바꿈 하나만 씁니다. 다른 안내와 오류는 모두 stderr로 갑니다.

```json
{"schema_version":2,"sample":"ledger","cases":[{"name":"bad-date","status":"pass","error_reason":null,"mismatches":[],"original_ms":143.649,"rust_ms":1.499},{"name":"main","status":"fail","error_reason":null,"mismatches":[{"field":"stdout","first_diff_line":2},{"field":"file","path":"out.txt","kind":"content","first_diff_line":1},{"field":"file","path":"trash.txt","kind":"not_deleted"}],"original_ms":21.004,"rust_ms":1.2},{"name":"slow","status":"error","error_reason":"timeout","mismatches":[],"original_ms":20.5,"rust_ms":null}],"summary":{"passed":1,"total":3}}
```

| 키 | 타입 | 뜻 |
|---|---|---|
| `schema_version` | 정수 | 항상 `2`. 형식이 바뀌면 올립니다. |
| `sample` | 문자열 | `sample.toml`의 `name` |
| `cases[].name` | 문자열 | 케이스 폴더 이름 |
| `cases[].status` | 문자열 | `pass`, `fail`, `error` |
| `cases[].error_reason` | 문자열 또는 `null` | `status`가 `error`일 때만 문자열이고, 그 밖에는 `null`입니다. 값은 아래 표 |
| `cases[].mismatches[].field` | 문자열 | `stdout`, `stderr`, `exit_code`, `file` |
| `cases[].mismatches[].path` | 문자열, 선택 | `field`가 `file`일 때만 있습니다. 작업 폴더 기준 `/` 구분 상대 경로 |
| `cases[].mismatches[].kind` | 문자열, 선택 | `field`가 `file`일 때만 있습니다. 값은 아래 표 |
| `cases[].mismatches[].first_diff_line` | 정수, 선택 | 처음 달라지는 줄(1부터). stdout, stderr, 양쪽에 다 있는 파일의 내용이 다를 때(`kind`가 `content`)만 있습니다. 종료 코드, 한쪽에만 생긴 파일, 지운 파일 차이에는 없습니다. |
| `cases[].original_ms` | 실수 또는 `null` | 원본 실행 시간(밀리초, 소수 셋째 자리). 재지 못하면 `null` |
| `cases[].rust_ms` | 실수 또는 `null` | Rust 실행 시간. 실행하지 못했으면(`error`) `null` |
| `summary.passed`, `summary.total` | 정수 | `pass` 수, 전체 케이스 수 |

`error_reason` 값:

| 값 | 뜻 |
|---|---|
| `expected_missing` | 케이스에 `expected/`가 없습니다(`record`를 하지 않음). |
| `expected_invalid` | `expected/`를 읽지 못했습니다. |
| `setup_failed` | rustport가 빌드나 실행을 준비하지 못했습니다(임시 폴더, 잠금, 격리 규칙, 입력 복사, stdin 파일). |
| `crate_refused` | 빌드 전 크레이트 검사에서 거절했습니다. 모든 케이스가 이 값입니다. |
| `build_failed` | cargo가 실패했습니다(`Cargo.lock` 만들기, 의존성 내려받기, 컴파일, 이름이 `[rust] bin`인 실행 파일 없음). 모든 케이스가 이 값입니다. |
| `spawn_failed` | Rust 프로그램을 시작하지 못했습니다. |
| `timeout` | 시간 제한을 넘겼습니다. |
| `output_too_large` | stdout이나 stderr가 16MiB를 넘었습니다. |
| `workdir_invalid` | 실행 뒤 작업 폴더를 비교할 수 없습니다(링크나 특수 파일, 파일 수나 크기 상한 초과). |
| `run_failed` | 그 밖의 이유로 실행이 끝나지 않았습니다(종료를 기다리지 못함, 프로세스 그룹을 벗어난 자식이 출력을 붙잡음). |

파일 차이의 `kind` 값:

| 값 | 뜻 |
|---|---|
| `missing` | 기대 결과에는 만들어지거나 바뀐 파일(또는 만든 폴더, `HOME`·`TMPDIR`에 남긴 것)인데, Rust 실행에서는 그렇지 않습니다. |
| `unexpected` | Rust 실행에서만 만들어지거나 바뀐 파일(또는 만든 폴더, `HOME`·`TMPDIR`에 남긴 것)입니다. |
| `content` | 양쪽 모두 만들거나 바꿨지만 내용이 다릅니다. `first_diff_line`이 함께 나옵니다. |
| `not_deleted` | 기대 결과에서는 지운 입력 파일을 Rust 실행은 지우지 않았습니다. |
| `wrongly_deleted` | Rust 실행이 지우지 말아야 할 입력 파일을 지웠습니다. |
| `mode` | 양쪽에 있지만 권한 비트가 다릅니다(issue #71). 텍스트 보고서에 양쪽 값이 나옵니다. |

- 차이 목록 순서: stdout, stderr, exit_code, 그다음 파일을 경로순으로, 그다음 권한 비트와 폴더 차이를 경로순으로.
- `kind`의 `mode` 값은 schema_version 2 안에서 더했습니다. 키와 다른 값의 뜻은 바뀌지 않았으므로 버전을 올리지 않았습니다.
- 샘플이나 인자가 잘못되면(종료 코드 2) JSON을 쓰지 않습니다. 원본 빌드가 실패해도 JSON 없이 종료 코드 1로 끝납니다.
- schema_version 1과의 차이: `cases[].error_reason`과 `mismatches[].kind`가 생겼습니다. 나머지 키와 뜻은 같습니다.

### 종료 코드

모든 명령이 같습니다.

- `0`: 모든 케이스 통과(`record`는 모든 케이스 기록 또는 일치)
- `1`: 불일치나 실행 실패가 있음(빌드 전 검사 거절, 빌드 실패, 시간 초과 포함). `convert`는 변환을 끝내지 못한 경우입니다(`docs/convert.md`).
- `2`: 사용법 오류(잘못된 인자, 없는 폴더, 잘못된 `sample.toml`/`case.toml`, `cases/` 아래의 링크, 링크인 `src`·`cases`·`sample.toml`·`case.toml`, `--target-dir`의 링크인 `CACHEDIR.TAG`나 `release`, Landlock이 없어 신뢰하지 않는 크레이트를 거절한 경우)

`record`와 `compare`의 텍스트 출력 머리에는 실제로 건 격리가 한 줄로 나옵니다(예: `격리: Landlock ABI 4(파일, TCP), seccomp(소켓, 밖으로 보내는 신호, 다른 프로세스의 상한과 스케줄, 권한 변경), 자원 상한`). 격리 없이 실행하면 stderr에 경고가 한 줄 나옵니다.

오류 문구는 `rustport: `로 시작하는 한국어 한 줄입니다. 빌드 실패처럼 원인 출력이 있으면 그 아래에 `  | `로 시작하는 줄로 덧붙입니다.

## reference-rust 규칙

- 사람이 손으로 옮긴 정답 크레이트입니다. 비교 실행기가 맞게 판정하는지 확인하고, 자동 변환 결과의 품질과 속도를 견주는 기준이 됩니다.
- safe Rust만 씁니다(`unsafe` 0).
- 의존성은 표준 라이브러리가 먼저이고, 필요하면 허용 목록 `clap`(derive), `serde`, `serde_json`, `regex`, `indexmap` 안에서만 씁니다. 이 허용 목록은 자동 변환 결과에도 그대로 적용하고, `compare`가 빌드 전에 검사합니다([docs/sandbox.md](sandbox.md#빌드-전-크레이트-검사)). 지금 세 샘플의 reference-rust는 표준 라이브러리만 씁니다.
- 각 reference-rust는 저장소 Cargo 워크스페이스에서 빠진(`exclude = ["samples"]`) 독립 크레이트입니다.
- **변환기는 reference-rust를 절대 읽지 않습니다.** 정답이 변환 입력이나 LLM 프롬프트로 새면 판정이 의미를 잃습니다. 변환기에는 `src/`(그리고 필요하면 `cases/`)만 넘깁니다.
- `tests/samples.rs`가 `compare`와 같은 빌드 전 검사로 세 reference-rust를 검사하고, `unsafe`가 0인지 확인합니다.

## 샘플 작성 규칙

- 그 언어를 평소에 쓰는 방식 그대로 짭니다. Rust로 옮기기 쉽게 모양을 맞추지 않습니다.
- 표준 라이브러리만 쓰고, 모듈 2개 이상으로 나눕니다.
- 오류는 정해진 문구 한 줄로 내고 트레이스백을 내지 않습니다. 사용법 오류는 종료 코드 2, 실행 오류는 1입니다.
- 결과가 매번 같아야 합니다. 현재 시각, 난수, PID, 절대 경로, 해시 순서에 따라 출력이 바뀌면 안 되고, 정렬은 동률까지 순서를 정합니다.
- 케이스는 8개 이상이고 다음을 모두 포함합니다(`tests/samples.rs`가 검사합니다): 사용법 오류(종료 코드 2), 실행 오류(종료 코드 1), 결과 파일을 쓰는 케이스, stdin을 쓰는 케이스, 한글이 들어간 입력.
- Python 샘플은 3.12와 3.14에서 결과가 같아야 합니다. CI는 러너 기본 `python3`(지금 3.14)으로 모든 샘플을 확인하고, `actions/setup-python`으로 설치한 3.12로 `record samples/python/csvsum --check`를 한 번 더 돌립니다. 이 서버에서는 `PATH=/usr/bin:$PATH rustport record <샘플> --check`로 3.12를 확인할 수 있습니다(`/usr/bin/python3`이 3.12). argparse의 `choices` 오류 문구와 `--help` 형식은 버전마다 달라서 케이스로 쓰지 않습니다.
- TypeScript 샘플은 타입 제거로 실행되지 않는 문법(enum, namespace, 생성자 매개변수 프로퍼티, 데코레이터)을 쓰지 않고, `localeCompare`와 `Intl`처럼 ICU 버전에 따라 결과가 달라지는 API를 쓰지 않습니다.
- C 샘플은 `-Werror`로 경고 없이 빌드합니다.
- Java 샘플은 다음을 지킵니다.
  - 예외는 모두 잡아 한 줄로 알립니다. 잡지 않은 예외는 스택의 줄 번호까지 stderr에 찍습니다.
  - 실행마다 순서가 달라지는 것을 출력하지 않습니다. `Set.of`와 `Map.of`의 순회, `hashCode`를 정하지 않은 클래스나 enum을 키로 쓴 `HashMap`의 순회가 그렇습니다. 문자열 키의 `HashMap` 순서는 늘 같아서 출력해도 됩니다.
  - 임시 파일은 폴더를 정해서 만듭니다. `Files.createTempFile("a", ".txt")`는 `TMPDIR`과 상관없이 `/tmp`에 만들려 하고, 격리가 거절합니다.
- Kotlin 샘플은 Java 샘플의 규칙에 더해 다음을 지킵니다.
  - `mutableMapOf`, `mapOf`, `groupBy`, `associate`의 결과는 넣은 순서를 지키므로 순회해도 됩니다. `HashMap`과 `hashMapOf`는 Java와 같은 규칙입니다.
  - 컴파일러 판에 따라 달라지는 글을 출력하지 않습니다. 람다의 `toString`, null이 아닌 매개변수에 null이 왔을 때의 예외 문구가 그렇습니다.
  - `readln`과 `readlnOrNull`은 UTF-8이 아닌 표준 입력에서 예외를 던집니다. `File.bufferedReader`는 같은 바이트를 `U+FFFD`로 바꿉니다.
- 파일 권한 변경(`chmod`, `fs.chmodSync`, `os.chmod`)의 결과나 오류에 기대는 케이스는 만들지 않습니다. 케이스 실행에서는 권한 변경이 아무것도 바꾸지 않고 항상 성공하기 때문에(없는 파일도 성공), 그런 케이스는 실제 동작과 다른 기대 결과를 기록하고 틀린 변환도 통과시킵니다([docs/sandbox.md](sandbox.md)의 케이스 실행 권한 규칙).

## 새 샘플 추가 순서

1. `sample.toml`, `src/`, `cases/<이름>/case.toml`과 입력 파일을 씁니다.
2. `rustport record <샘플>`로 `expected/`를 만들고(종료 코드 0), 몇 개를 열어 확인합니다.
3. `reference-rust/`를 쓰고 `rustport compare <샘플> --rust <샘플>/reference-rust`가 종료 코드 0이 될 때까지 고칩니다.
4. `cargo test`로 `tests/samples.rs`의 규칙 검사를 통과시킵니다.
