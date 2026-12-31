# Python 변환

Python 프로젝트의 `src/`를 Rust 크레이트로 옮기는 경로입니다. 전체 흐름, 옵션, 보고서, 격리는 TypeScript와 같으니 [convert.md](convert.md)를 먼저 보세요. 이 문서는 Python에서 다른 점과 v1이 지원하는 범위를 적습니다.

`rustport convert <프로젝트> --out <폴더>`가 규칙으로 뼈대를 만들고, 함수 본문을 모델이 채운 뒤 케이스로 검증합니다(TypeScript와 같은 검증 루프). `--skeleton-only`는 모델을 부르지 않고 뼈대만 만들어 `cargo check`로 확인합니다.

```sh
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-rs --target-dir target/convert          # 실제 모델 호출
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-rs \
    --replay tests/replay/py-csvsum --target-dir target/convert                                              # 녹화로 재현
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-skel --skeleton-only --target-dir target/convert
```

## 단계

1. **타입 관찰** `frontends/python/observe.py`: 프로젝트가 샘플이면 `cases/`의 케이스마다 원본을 한 번씩 실행하면서, 함수마다 매개변수와 반환값, 프로젝트 클래스 인스턴스의 속성에 들어온 **타입 이름만** 기록합니다(`sys.setprofile`). 값은 기록하지 않습니다. 속성은 그 클래스의 파일이나 그것이 상속한 프로젝트 클래스의 파일에 식별자로 적힌 이름만 남깁니다(issue #402). `setattr(self, key, value)`의 `key`처럼 데이터에만 있는 이름은 빠집니다. Python은 비공개 필드 `self.__x`를 클래스마다 `_클래스__x`라는 이름으로 따로 두므로(클래스 이름 앞의 밑줄은 뗌), `__x`를 적은 클래스의 `__x`로 되돌려 남깁니다. 상속한 클래스마다 같은 `__x`가 있어도 저마다의 필드입니다(issue #409). `__x__`는 비공개 이름이 아닙니다. 실행은 `compare`와 같은 격리(`exec::run`, Landlock, 깨끗한 환경 변수, 같은 작업 폴더와 `sys.argv[0]`)이고, 원본 실행에 더해 관찰기 폴더 읽기만 허용합니다. `expected/`와 `reference-rust/`는 읽지 않습니다. 값이 새지 않는지는 입력과 기대 결과에 넣은 표식 문자열이 기록과 중간 표현에 나오지 않는 시험(`tests/frontend_py.rs`)으로 확인합니다. 원소는 컬렉션마다 16개까지, 중첩은 4단계까지 봅니다.
2. **프런트엔드** `frontends/python/extract.py`: 표준 라이브러리 `ast`와 `symtable`만으로 `src/`를 읽어 중간 표현(`docs/ir.md`, `schema_version` 2)을 stdout으로 냅니다. 서드파티 타입 검사기는 쓰지 않습니다. 실행은 `python3 -I -B`이고 TypeScript 프런트엔드처럼 격리 안에서 부릅니다. 지원하지 않는 구문은 버리지 않고 위치와 함께 `unsupported`에 남깁니다. `src/` 안의 링크(파일이든 폴더든)를 만나면 TypeScript처럼 멈추고, 변환이 소스를 다시 읽을 때도 링크를 따라가지 않습니다(소스는 프롬프트와 녹화에 들어가므로). 이름이 `.`으로 시작하는 폴더와 `__pycache__`, `venv`, `node_modules`, `target` 폴더는 어느 깊이에 있든 읽지 않습니다. 목록은 `frontends/python/source_dirs.py`에 있고 부분 변환의 `partial_facts.py`도 같은 것을 씁니다(issue #187).
3. **뼈대(규칙)** `src/skeleton/`: 아래 "뼈대 규칙".
4. **런타임** `src/skeleton/runtime_py/`: 생성 크레이트에 `src/py.rs`와 `src/py/{argparse,csv,folders,json,ospath,pattern,re,time}.rs`로 그대로 복사하는 고정 파일입니다. 아래 "런타임".
5. **채우기와 검증 루프**: TypeScript와 같습니다([convert.md](convert.md)의 "채우기와 응답 검사", "검증 루프", "상한"). Python에서 다른 점은 아래 "채우기".

입력 규칙은 TypeScript와 같습니다. 변환이 읽는 것은 `sample.toml`과 `<프로젝트>/src`뿐이고, 관찰 단계만 `cases/`의 입력(인자, stdin, 입력 파일)으로 원본을 실행합니다.

## 기준 Python

원본의 기준은 `record`와 `compare`가 실제로 부르는 `python3`(`PATH`에서 찾음)입니다. 보고서의 `frontend` 항목과 관찰 단계 출력에 그 버전이 남습니다. 판정에 쓰는 동작은 3.12와 3.14에서 같아야 하므로, `samples/python/csvsum`은 두 버전 모두 `record --check`를 통과합니다(CI도 3.12로 한 번 더 확인합니다). 런타임의 기대값은 서버의 python3(3.14.9)로 뽑았습니다. 프런트엔드와 관찰 단계는 Python 3.12 이상이 있어야 돕니다.

## 채우기

- **시스템 프롬프트** `SYSTEM_PY`(`src/fill/prompt.rs`): 고정 규칙만 넣습니다. 원본의 기준은 CPython(`python3`)이고, Python 동작을 런타임 이름으로 옮기는 규칙을 적습니다. 숫자 출력(`py::str`, `py::repr`, 형식 지정 `py::format`, `%`는 `py::percent`), 나눗셈과 반올림(`py::true_div`, `py::floor_div`, `py::modulo`, `py::round`), 코드 포인트 문자열 함수, 안정 정렬(`py::sorted`, `reverse=True` 포함), 출력은 런타임으로만(`println!` 금지), `open`/`pathlib`/`json`/`csv`/`argparse`는 런타임, 예외는 `Result<_, Exception>`과 `is_instance`, 아무도 잡지 않는 예외는 traceback 마지막 줄(`클래스: 메시지`)을 stderr에 쓰고 종료 코드 1입니다. TypeScript의 `SYSTEM`과 프롬프트 문구는 바이트 단위로 그대로입니다(녹화 키).
- **프롬프트**: 런타임 개요가 크레이트 개요보다 먼저 옵니다. 런타임 개요는 변환 내내 같아서 프롬프트 캐시가 앞부분을 다시 쓸 수 있기 때문입니다. 개요는 `src/py.rs`와 하위 모듈(파일과 `pub mod sys` 같은 안쪽 모듈)의 공개 항목 시그니처와 문서 주석, `derive`, 트레이트 구현 이름(`impl PyStr for f64 {}`)입니다. 시험 전용 항목과 비공개 항목은 넣지 않습니다. `py::pattern`과 `py::folders`(issue #182), `py::ospath`와 `py::time`(issue #256)은 그것을 쓰는 자리가 있는 프로그램의 프롬프트에만 나옵니다. 그래서 다른 프로그램의 프롬프트는 전과 같습니다. 원문은 ```` ```python ```` 블록이고, 함수 자리는 "Python `이름`", 케이스 수정 요청은 "python3로 실행한 원본과 다르게 동작하는 케이스"라고 씁니다.
- **응답 검사**(TypeScript 규칙에 더해):
  - `std::process`는 `exit`도 쓸 수 없습니다. 런타임의 `py::sys::exit`/`exit_message`가 stdout을 먼저 비우고 종료하기 때문입니다(2단계 결정 7). `std::process`와 `process::exit` 같은 경로, `use std::{process}`, `::std::process`를 모두 거절합니다.
  - 파일을 바꾸는 일은 런타임으로만 합니다. 모델이 쓴 코드는 원본이 파일을 바꾸든 안 바꾸든 `std::fs`를 어떤 형태로도 쓸 수 없습니다(TypeScript와 같은 규칙, [convert.md](convert.md)).
    - 읽기: `py::TextIO::open(path, encoding, newline)`(읽기만 합니다), `py::Path`의 `read_text`, `exists`, `is_file`, `is_dir`, `TextIO`를 받는 `py::csv`의 reader, `py::ospath`의 `exists`, `is_file`, `is_dir`, `env::getsize`(아래 "`os.path`, `os.getcwd`, `time.sleep`")
    - 바꾸기(`rt_` 이름): `py::TextIO::rt_open_write(path, mode, encoding, newline)`(`open(p, "w")`, `"a"`, `"x"`), `py::Path::rt_write_text`(`write_text`), `py::Path::rt_mkdir(parents, exist_ok, mode)`(`mkdir`). `os.mkdir`·`os.makedirs`는 `py::folders::rt_mkdir(path, mode)`·`py::folders::rt_makedirs(path, exist_ok, mode)`입니다(issue #182). 오류 문구에 경로를 쓴 그대로(`'a//b/'`) 넣는데, `Path.mkdir`는 정규화한 경로(`'a/b'`)를 넣기 때문에(issue #29) 함수가 따로 있습니다. 그 호출이 있는 자리의 프롬프트에 어느 함수를 부를지 적습니다. `dir_fd`, `*`, `**`가 있는 호출은 전처럼 멈추고, NUL이 든 경로는 실행 중에 "outside rustport v1"로 멈춥니다. `mode`는 원본의 `mode=0o700`을 `Some(0o700)`으로 옮긴 것이고 없으면 `None`(기본값 0o777)입니다. CPython처럼 umask가 적용되고 마지막 폴더만 그 권한을 받으며, `parents`로 만드는 위 폴더는 기본값을 받습니다(CPython 3.14.9와 3.12.3에서 확인, issue #21). 쓰는 `TextIO`가 있어야 하는 `py::csv`의 writer와 `print(..., file=f)`도 `rt_open_write`를 거칩니다.
    - 폴더 권한 상한(issue #71): 프런트엔드가 `x.mkdir(..)`, `os.mkdir(..)`, `os.makedirs(..)`마다 줄 수 있는 비트의 최대를 `folder_modes`에 적습니다(기본값 0o777, 리터럴, 한 번만 묶은 모듈 상수와 그 산술, `parents`가 참일 수 있거나 `makedirs`이면 0o777을 더함; 매개변수, 함수가 다시 묶는 상수, `**kwargs`는 상한 없음). 모듈 상수는 그 이름이 다른 곳에서 묶이지 않을 때만 씁니다(issue #72). 다른 묶기에는 어느 함수의 매개변수, `except .. as`, `import .. as`, match 캡처, `def`·`class`가 들어갑니다. `from m import *`가 있으면 모듈 상수를 쓰지 않습니다. `mode = 0o700` 옆의 `def make(d, mode=0o755)`가 0755 폴더를 만드는데 상한이 0o700이 되던 것을 막습니다. 규칙이 그 합을 `main`의 첫 줄 `py::seal_mode_caps(Some(0o750));`로 봉인하고, `rt_mkdir`는 상한을 넘는 비트를 `PermissionError`(`permission bits 0777 are more than the original program gives (0750): 'out'`)로 거절합니다. 파일은 런타임이 늘 0o666으로 만들어 상한이 없습니다. 응답 검사는 권한 인자의 모양을 보지 않으므로 기본값 매개변수(`mode: Option<i64>`)를 `mode.unwrap_or(0o750) as u32`처럼 바꿔 넘겨도 됩니다.
    - 다른 모듈이 속성으로 다시 묶는 상수(`main.py`의 `consts.DIR_MODE = 0o775`, `+=`, `del`, 반복문 대상 포함)는 상한에 쓰지 않습니다. 뼈대도 그 상수를 `const`가 아니라 모듈의 공유 상태(`DIR_MODE_STATE`)로 둡니다(PR #74 리뷰). 전에는 `pub const DIR_MODE: i64 = 493;`으로 써서 바뀐 값을 읽을 수 없었습니다. 프런트엔드는 import를 읽기 전에 이것을 정하므로, 파일 안 어디서든 import 문을 직접 읽습니다. 같은 이름의 매개변수나 지역 변수에 대입해도 셉니다(상수 하나를 잃을 뿐, 상한이 작아지지는 않습니다).
      - 읽는 import(issue #79): `import consts`, `import consts as c`, `import app.settings`(이름 `app`을 묶음), `from app import settings`, `from . import consts`, `from ..pkg import settings`(상대 import의 level 포함). `from pkg import name`은 `name`이 하위 모듈 파일이면, 패키지의 `__init__.py`가 같은 이름을 묶어도 모듈로 셉니다.
      - 속성 사슬(`app.settings.X = ..`)은 사슬 위의 프로젝트 모듈마다 그다음 이름의 쓰기로 셉니다. `app/__init__.py`가 있으면 그 모듈의 `settings`도 셉니다(상수가 아니라 잃는 것이 없습니다).
      - 다른 이름으로 다시 내보낸 모듈(issue #83): 모듈 최상위의 `from . import consts as settings`(패키지 `app/__init__.py`에서 흔함), `from x import mod as y`, `import x.mod as y`는 그 모듈의 별칭입니다. 그래서 `app.settings.X = ..`와 `from app import settings` 뒤 `settings.X = ..`도 `app/consts.py`의 `X`를 다시 묶는 것으로 셉니다. 전에는 세지 않아 `pub const`로 굳었습니다.
      - 프로젝트 모듈 객체를 값으로 쓰면(`m = consts`, `f(app.settings)`, `return consts`) 그 뒤의 대입을 따라갈 수 없으므로 `project module used as a value`로 멈춥니다. 속성을 읽거나 부르는 것(`consts.make()`, `print(app.settings.X)`)은 그대로 받습니다. `convert`는 이 표시가 있으면 모델을 부르지 않고 멈춥니다(보고서 `constants_changed`, issue #120. 아래 "클래스 속성"). `setattr(consts, "MODE", 5)`와 `vars(consts)`도 모듈을 값으로 쓰는 것이라 같습니다.
        - 모듈을 묻기만 하는 것은 멈추지 않습니다(PR #140 리뷰). `is`·`is not` 비교, `not`, `if`·`while`·`assert`·조건식·컴프리헨션의 조건, `hasattr`의 첫 인자, 이름을 문자열로 적은 `getattr(consts, "MODE")`입니다. `project module only tested or read by name`으로 `notes`에만 남습니다. `getattr`은 이름이 식이거나(`getattr(profiles, name)`), 그 이름이 프로젝트의 모듈이나 클래스이면 전과 같이 멈춥니다. 꺼낸 것을 바꾸는 쓰기를 따라갈 수 없기 때문입니다.
        - 패키지의 `__init__`이 하위 모듈과 같은 이름을 그 하위 모듈이 정의한 것으로 묶으면(`from .run import run`) 읽는 쪽이 받는 것은 함수나 값이므로 모듈로 보지 않습니다. 다른 모듈에서 온 것으로 묶거나(`from .impl import run`), 두 번 묶거나, `__init__`에서 직접 정의한 이름은 어느 쪽인지 import 순서에 달려 있어 모듈로 봅니다.
        - 안쪽 함수가 읽는 이름이 바깥 함수의 매개변수나 지역 변수이면 같은 이름의 모듈이 아닙니다. 바깥 함수가 그 이름을 import하면 모듈입니다.
        - 읽는 곳을 둘러싼 함수, lambda, 클래스가 그 이름을 매개변수나 지역 변수로 직접 묶으면, 또는 그 자리의 컴프리헨션 대상이면 모듈이 아니므로 멈추지 않습니다(`def f(config): return config`, issue #83; symtable로 가립니다). 그 함수가 이름을 import하거나, 바깥 함수에서 읽거나, `global`로 선언하거나, 같은 줄의 lambda 두 개처럼 블록을 가릴 수 없으면 모듈일 수 있으므로 멈춥니다.
        - 클래스 본문은 이름을 묶는 자기 문장이 끝난 뒤에만 그 이름을 클래스 것으로 읽습니다(issue #86). `settings = settings`의 오른쪽, 묶기 전의 읽기, 클래스 본문 안 컴프리헨션의 읽기(클래스 이름을 보지 못함)는 모듈이므로 멈춥니다. 셈하는 묶기는 클래스 본문 바로 아래의 대입(`=`, `+=`, 값이 있는 주석 대입), `def`, `class`입니다. `if`·`for`·`try`·`with`·`match` 안의 묶기와 `:=`는 돌지 않을 수 있어 세지 않고, 그 뒤의 읽기는 모듈로 보아 멈춥니다. 클래스의 첫 묶기는 클래스마다 한 번 찾습니다.
        - 컴프리헨션의 첫 반복 대상(`[c for config in [config]]`의 `[config]`)은 둘러싼 범위에서 돌므로, 그 컴프리헨션의 대상 이름이 아니라 바깥 이름입니다(issue #86).
      - 전에는 `from app import consts`와 `import app.dotted`를 읽지 못해, 다른 모듈이 바꾸는 상수가 `pub const`로 굳었습니다. 케이스는 umask 0o022로 돌아 그 차이가 지워지므로 compare도 통과했습니다(PR #74 2차 리뷰, v1부터 조용히 틀림).
  - 원본 Python 함수가 파일을 바꾸지 않으면 `rt_open_write`, `rt_write_text`, `rt_mkdir`라는 이름을 어디에 나오든 거절합니다(목록 `RUNTIME_PY_WRITES`). `TextIO`에 다른 이름을 붙이거나(`use ... TextIO as T`, `type T = py::TextIO`, 연관 타입 `<() as H>::T`), `impl`을 더하거나, 함수를 값으로 써도 이 이름을 지나므로 걸립니다. `open`은 읽기만 하므로 검사하지 않습니다. 그래서 프로젝트의 `open`(classmethod `Ledger::open`, 모듈 함수 `storage::open`, 메서드, 필드, 지역 변수)은 모두 받습니다(`tests/fixtures/py/opens`).
  - 다른 언어 런타임의 이름(`write_file`, `rt_append_file`)과 이전 이름(`write_text`)은 프로젝트 이름처럼 받습니다. 프로젝트 도우미 `def write_file(...)`을 부르는 함수가 거짓으로 거절되던 문제가 이것으로 풀렸습니다(issue #19).
  - 변환된 프로그램은 격리 없이 실행되므로, 원본이 바꾸지 않는 함수가 파일을 바꾸는 길은 남기지 않습니다. 원본이 바꾸는지는 뼈대 규칙과 같은 기준으로 정합니다(`open(..., "w")`, `write_text`, `mkdir` 등).
  - 거절 이유는 원본 언어를 밝힙니다("원본 Python 함수가 파일을 바꾸지 않으므로 ...").
- **보고서**: `python` 항목에 원본 `python3`의 경로와 버전이 들어갑니다(결정 4). `--skeleton-only` 보고서도 같습니다.
- **녹화**: `tests/replay/py-csvsum/`은 csvsum 실제 변환 한 번(모델 `sonnet`, 요청 3번)을 `--record-llm`으로 남긴 것입니다. 시험(`tests/convert.rs`)과 CI는 이 녹화로 같은 변환을 재현하고 `compare` 17/17을 확인합니다. 타입은 케이스를 실행해 정하므로 원본 `python3` 버전이 달라도 프롬프트가 같아야 합니다. 같은 녹화가 python3.14와 3.12에서 모두 재생됩니다. 녹화가 맞지 않게 되는 경우와 다시 녹화하는 절차는 TypeScript와 같습니다([convert.md](convert.md)의 "다시 녹화하기"). 단, 런타임 `py.rs`와 하위 모듈의 주석도 개요로 프롬프트에 들어가므로, 이것만 바뀌어도 다시 녹화해야 합니다.

## 타입을 정하는 순서

1. 타입 힌트
2. 케이스 실행 중 관찰한 타입. 힌트가 없거나 원소 타입이 빠진 힌트(`list`, `Counter`)를 채웁니다. 힌트가 그런 컨테이너의 프로젝트 타입 별칭(`Rows = list[Any]`, `Counts: TypeAlias = dict`)이어도 별칭이 가리키는 타입을 채워 씁니다(issue #37). 이때 그 자리에서 별칭 이름이 사라지므로 `notes`에 "빠진 원소 타입을 실행 중 관찰로 채웁니다 (타입 별칭 Rows를 펼친 타입으로)"를 남깁니다(PR #38 리뷰).
3. 둘 다 없으면 규칙이 시그니처를 정하지 않고 모델이 함수 전체를 씁니다(TypeScript의 제네릭 함수와 같은 경로). 이유는 보고서 `notes`와 함수별 `unmapped`에 남습니다.

힌트와 관찰이 어긋나면 힌트를 따르고 `notes`에 적습니다. 관찰한 유니언은 원소가 모두 힌트에 맞아야 맞는 것으로 봅니다(`None`과 `str`은 `str | None`에 맞음). 힌트가 가리키는 클래스를 상속한 프로젝트 클래스도 맞는 것으로 봅니다. 단, `float` 자리에 `int`와 `float`이 둘 다 관찰되면(`str()` 출력이 `3`과 `3.0`으로 갈림) 그 자리는 `py::Num`이 됩니다. 이 규칙은 힌트 안쪽까지 따라갑니다. `list[float]`, `dict[str, float]`, `tuple[float, int]`, `float | None`의 `float` 자리가 그렇고, 매개변수, 반환값, 필드(dataclass 생성자 매개변수 포함)에 똑같이 씁니다. 바꿀 때마다 `notes`에 남습니다. 힌트가 프로젝트 타입 별칭(`Pair = tuple[float, float]`)이면 별칭이 가리키는 타입으로 펼쳐서 넓힙니다. 그 자리의 타입은 별칭 대신 넓힌 타입(`(Num, Num)`)이 되고, `notes`에 "타입 별칭 Pair를 펼친 타입으로"가 붙습니다(issue #31). 전에는 비교에서만 펼쳐서, `(1, 2)`가 들어와도 `float`로 남아 `2.0`을 찍었습니다. 힌트 안쪽의 별칭(`Pair | None`, `list[Pair]`, `tuple[Coord, Coord]`)도 같은 식으로 넓히고, `notes`에는 펼친 별칭을 모두 적습니다. 넓힐 것이 없는 별칭은 이름 그대로 둡니다(issue #35).

## 타입 매핑

| Python | Rust |
|---|---|
| `int` | `i64` (넘침은 v1 범위 밖) |
| `float` | `f64` |
| `int`과 `float`이 섞인 자리, `int \| float` | `py::Num` (`3`과 `3.0`을 구분해 출력) |
| `str` | `String` (매개변수는 `&str`) |
| `bool` | `bool` |
| `None` 반환, `NoReturn` | `()` |
| `X \| None`, `Optional[X]` | `Option<X>` |
| `list[T]`, `Sequence[T]`, `Iterable[T]` | `Vec<T>` (매개변수는 `&[T]`, 함수가 바꾸면 `&mut Vec<T>`) |
| `dict[K, V]` | `IndexMap<K, V>` (넣은 순서 유지) |
| `OrderedDict[K, V]` | `IndexMap<K, V>`. `move_to_end`는 받는 쪽을 바꾸는 호출로 봅니다(아래 "OrderedDict") |
| `tuple[A, B]` | `(A, B)` |
| `tuple[T, ...]` | `Vec<T>` |
| `set[T]` | `IndexSet<T>` (Python의 `set` 순회 순서와 다를 수 있음. 순서에 출력이 기대는 코드는 범위 밖) |
| `Literal["a", "b"]` | `enum` (`as_str`, `parse`, `ALL`, `Display`, 코드 포인트 순서 비교) |
| 숫자, 문자열, `None`이 섞인 JSON형 값 (`dict[str, int \| float \| str \| None]`) | `py::Value` |
| `Counter[K]` | `py::Counter<K, V>` (`V`는 `i64`, `f64`, `py::Num`) |
| `defaultdict[K, V]` | `py::DefaultDict<K, V>` |
| `Callable[[A], R]` | 부르기만 하는 매개변수 `&dyn Fn(A) -> R`, 남기는 매개변수와 그 밖의 자리 `Rc<dyn Fn(A) -> R>`(`docs/convert.md` "함수를 값으로 쓰는 곳"). `R`이 `None`이면 돌려주는 것이 없습니다 |
| 힌트 없는 함수 표 `{"add": add}` | 담은 함수들의 힌트가 모두 있고 서로 같으면 그 함수 타입의 맵, 리스트, 튜플. 아니면 모델이 정합니다 |
| `Callable[..., R]` | 없음. 인자를 모르는 함수라 규칙이 타입을 만들지 않습니다 |
| `typing.TextIO` | `py::TextIO` |
| `csv.DictReader`, `csv.reader` | `py::csv::DictReader`, `py::csv::Reader` (읽으면 상태가 바뀌므로 매개변수는 `&mut`) |
| `csv.DictWriter`, `csv.writer` | `py::csv::DictWriter`, `py::csv::Writer` (`&mut`) |
| `argparse.Namespace`, `argparse.ArgumentParser` | `py::argparse::Namespace`, `py::argparse::ArgumentParser` |
| `argparse._SubParsersAction` | `py::argparse::ArgumentParser`(명령을 더하는 그 파서) |
| `pathlib.Path` | `py::Path` |
| `range` | `py::Range` |
| `@dataclass`, 일반 class | `struct` + `impl` |
| `TypeVar`, `class Stack(Generic[T])`, `class Stack[T]` | 타입 매개변수, `struct Stack<T>` + `impl<T: ..> Stack<T>` (아래 "제네릭 클래스") |
| `Enum`, `IntEnum`, `StrEnum` | `Copy`인 `enum` (`name()`, 값을 알 수 있으면 `value()`) |
| `Exception`을 상속한 class | `message` 필드와 위 예외 클래스의 필드를 가진 `struct`, `Exception`의 변형 하나 |
| 힌트도 관찰도 없는 타입 | 규칙이 정하지 않음(모델이 시그니처까지 씀) |

## 뼈대 규칙

TypeScript 규칙([convert.md](convert.md)의 "뼈대 규칙")을 그대로 쓰고, 다음이 다릅니다.

- **모듈 이름**: `a/b.py`는 `src/a_b.rs`입니다. ASCII가 아닌 글자는 `_`로 바꿉니다(`naïve.py`는 `na_ve`, 남는 글자가 없는 `도구/계산.py`는 `module`. [convert.md](convert.md)의 "뼈대 규칙"). Rust나 뼈대가 쓰는 이름(`main`, `thrown`, `lib`, `std` 등)과 런타임·의존성 이름(`py`, `indexmap`, `serde`, `serde_json`, `regex`)에는 `_py`를 붙입니다(`main.py`는 `main_py`). 모듈 머리에는 `use crate::py;`가 들어갑니다.
- **메서드 이름**: snake_case로 옮기고, 앞의 `_`는 뗍니다. 던더 메서드는 `py_`를 붙입니다(`__str__`은 `py_str`, `__len__`은 `py_len`).
- **상수**: 정수 리터럴은 `i64`, 실수 리터럴은 `f64`인 `pub const`입니다. 그 밖의 상수는 TypeScript와 같이 값을 돌려주는 함수이고, 바뀌는 상수는 스레드 로컬입니다. 프로그램이 다시 대입하는 리터럴 상수(`global VERBOSE; VERBOSE = True`, 최상위 `COUNT += 1`)도 바뀌는 상수입니다. `VERBOSE_STATE` 스레드 로컬에 두고, 처음 값을 돌려주는 함수 `verbose()`의 본문은 규칙이 씁니다.
  - 모듈이 자기 코드로 바꾸는 것도 셉니다(issue #294). 최상위 문장 안쪽(`while ..: items.append(x)`), `if __name__ == "__main__":` 본문(`count += 1`), 다른 상수의 처음 값(`first = queue.pop()`)이 바꾸는 상수, 그 객체를 바꾸는 메서드를 부르거나 바꾸는 함수에 넘긴 상수가 모두 바뀌는 상수입니다. `next(ids)`도 `ids = itertools.count(1)`을 바꾸는 것으로 봅니다. `for i in ids`나 `zip(ids, xs)`가 다음 값을 꺼내는 것은 보지 않습니다.
  - 언제 계산하느냐에 따라 달라지는 처음 값은 원본과 같은 자리에서 한 번만 계산합니다(issue #294, 중간 표현의 `in_order`). 최상위의 `name = input("이름: ")`을 두 번 읽어도 한 번만 묻습니다. 셀(`NAME_CELL`), `init_value_of_name()`, `module_init_2()`처럼 나눈 자리는 TypeScript와 같습니다([convert.md](convert.md)의 "뼈대 규칙", issue #155).
    - 대상은 처음 값이(부르는 프로젝트 함수까지 따라감. 클래스를 부르면 물려받은 `__init__`과 dataclass의 `default_factory`도. `cls()`, `type(self)()`, 물려받은 메서드와 하위 클래스가 다시 정의한 메서드도 따라갑니다, issue #315) 다음 중 하나일 때입니다: `input`, `print`, `open`, `next`나 `sys.stdin`을 쓰거나, 파일을 읽고 쓰거나, `argparse`의 `parse_args`를 부르거나, 표준 라이브러리에서 계산만 하는 것으로 정한 모듈(`math`, `re`, `json`, `collections`, `itertools` 등) 밖의 함수를 부를 때. 프로그램이 바꾸는 상수나 클래스 속성을 읽거나, 이렇게 계산하는 다른 상수를 읽을 때(`account = Account(name)`). 그래서 최상위의 `buf = io.StringIO()`와 그것을 속성에 담은 객체도 하나만 만듭니다. 예외를 낼 수 있을 때(`int(sys.argv[1])`. 조회와 나눗셈은 세지 않습니다).
    - 바뀌는 상수나 바뀌는 클래스 속성(`Task.next_id += 1`)을 쓰거나 `io.StringIO`를 만드는 함수는 부르는 함수를 정하지 못해도 이름으로 따라갑니다(`super().__init__()`, 물려받은 메서드, `cls()`, 프로퍼티). 모듈의 이름은 그것이 가리키는 함수나 클래스로, `x.take`는 프로그램에 있는 모든 `take`로 봅니다. `from zoo import *`로 받은 이름은 `zoo.py`의 것으로 보고, 패키지의 `__init__.py`가 별표로 다시 내보낸 것도 따라갑니다. `ids = itertools.count(1)`에서 번호를 꺼내는 `DOG = Dog.make()`가 읽을 때마다 새로 만들어지면 번호가 계속 올라가기 때문입니다. 타입을 보지 않으므로 이름만 같은 메서드 때문에 제자리에서 계산하는 값이 더 생길 수 있습니다. 원본도 그 자리에서 한 번 계산하므로 값은 달라지지 않습니다. `getattr(self, "take")()`처럼 문자열로만 적힌 이름은 보지 않습니다.
    - 함수를 값으로 넘기면(`sorted(xs, key=ask)`) 부르는 것으로 봅니다. 담기만 하면(`{"a": ask}`) 아니지만, 담은 함수가 바뀌는 값을 쓰면(`SEEN.append(n)`) 그 표도 자리에서 계산하고, 이름이 없는 함수를 부르는 값(`table[k]()`)은 프로그램이 담아 둔 함수 가운데 그런 것이 있을 때 대상입니다.
    - 힌트가 없는 처음 값의 타입은 `input`, `int`, `float`, `len`, `str`과 문자열 메서드로 만든 숫자와 문자열, `input().split()`, 반환 힌트가 있는 프로젝트 함수의 결과면 규칙이 정합니다. 그 밖에는 모델이 타입까지 쓰고 값은 스레드 로컬에 둡니다.
    - 문장이 안에서 정한 이름(`while True: n = int(input()) ..`)은 그 문장이 든 함수의 지역 변수입니다. 뒤의 문장이 조건에 따라 다시 정하면(`if ..: n = 5`) 앞에서 정한 값이 남을 수 있으므로 앞의 문장부터 셉니다. 그 이름을 읽는 상수(`xs = [0] * n`)와, 정한 문장과 그 이름을 읽는 문장이나 상수 사이에서 자리를 나누게 될 상수는 상수로 두지 않고 문장으로 남깁니다. 그런 상수를 함수, 클래스 본문, main 가드, 다른 모듈이 읽으면 `convert`가 `module value between a name set inside a statement and its use (n)`으로 표시하고 모델을 부르기 전에 멈춥니다(보고서 `names_inside_statements`).
    - 문장이 안에서 정한 이름(`for ..: last = i`, `with open(p) as f:`, `if ..: def f(): ..`)을 함수, 클래스, main 가드, 다른 모듈이 쓰면 `module name set inside a statement and used by other code (last)`로 표시하고 같은 방법으로 멈춥니다(issue #315). main 가드 안에서 정한 이름을 함수가 읽을 때와 `a = b = 0`으로 정한 이름도 같습니다. 힌트에만 쓰는 이름(`if TYPE_CHECKING: Rows = list[int]`)은 표시하지 않습니다. 그 문장 앞에 `last = 0`처럼 처음 값을 따로 두면 바뀌는 상수가 되어 옮겨집니다.
    - 한계: `@property`나 `__str__`처럼 부르는 모양이 없는 호출이 묻거나 출력하는 것도 보지 않습니다.
  - 다른 모듈이 최상위에서 `from state import total`로 가져온 이름을 나중에 함수가 다시 묶으면(`state.py`의 `global total`, 다른 모듈의 `state.total = 5`) `module variable imported by name and set later`로 멈춥니다(issue #182). Python에서 가져온 이름은 그때 값의 사본이라 바뀌지 않는데, 뼈대는 값을 하나만 두기 때문입니다. 함수 안의 `from state import total`(부를 때의 값)과, 제자리에서만 바뀌는 값(`names.append(..)`)은 멈추지 않습니다.
  - 바뀌는 상수의 타입은 처음 값의 타입입니다. 다른 타입을 넣는 것이 분명하면(`total = 0` 뒤 `price: float`를 더하는 `total += price`, `name = ""` 뒤 `name = None`, 정수의 `/`) 타입을 정하지 않고 모델이 처음 값의 함수와 그 타입을 씁니다(issue #182). 분명한 것은 리터럴, `len`·`int`·`float`·`str` 호출, 그런 힌트가 있는 매개변수와 이들의 사칙연산뿐입니다. 처음 값이 정수이고 힌트가 없으면 분명하지 않은 값(최상위 반복문의 변수, `prices[k]`, 힌트 없는 매개변수, 다른 함수의 결과)을 넣기만 해도 타입을 정하지 않습니다. float일 수 있고, 정수의 상태는 float를 담지 못하기 때문입니다(issue #294). `total: int = 0`으로 적으면 정수로 둡니다. 타입을 정하지 않은 상수로 만든 값(`fee = balance * 2`)도 정하지 않고, `int(balance)`처럼 결과가 분명하면 정합니다. 실수, 문자열, 불리언에서 시작하는 상수는 분명하지 않은 값이 타입을 바꿔도 알아내지 못합니다.
- **다른 모듈이 다시 내보낸 이름**(issue #315): `zoo/__init__.py`가 `from .animal import Animal`로 받은 것을 다른 파일이 `from zoo import Animal`로 받으면, 그 이름은 `zoo/animal.py`의 `Animal`입니다. 클래스, 예외, 함수, 상수, 타입 변수, 모듈(`from . import animal`)이 모두 같습니다. `as`로 이름을 바꾸거나, 별표로 받거나, 여러 모듈을 거치거나, `zoo.Animal`, `zoo.animal.Animal`로 써도 정의한 곳까지 따라갑니다. 전에는 `zoo/__init__.py`에서만 찾았습니다. 그래서 알림 없이 상속이 빠지고, 예외를 내는 함수를 부르는 함수에 `Result`가 없고, `name = ask()`를 읽을 때마다 물었습니다.
  - 뼈대의 `use`도 정의한 파일을 가리킵니다(`use crate::zoo_animal::{Animal};`). 두 import가 같은 이름을 묶으면 마지막 것만 씁니다. Rust는 같은 이름의 둘째 `use`를 거절하기 때문입니다. 별표로 받은 것은 그 파일이 쓰는 이름만 적습니다.
  - 한 파일이 함수, 클래스, 값에 같은 이름을 두 번 쓰면(`def size(..)` 둘, `class A` 뒤의 `A = Optional[A]`) `module name defined twice (size)`로 표시하고 모델을 부르기 전에 멈춥니다(보고서 `names_defined_twice`). 어느 것을 읽는지는 부르는 때에 달렸는데 Rust 모듈에는 하나만 둘 수 있습니다. 하나의 이름을 바꾸거나 지우면 됩니다. `@overload`가 붙은 것은 세지 않습니다. 부분 변환도 같은 자리를 적고 멈춥니다([partial.md](partial.md)). 전에는 중간 표현을 읽다가 오류로 끝났습니다.
- **제자리에서 바꾸는 대입 연산자**(issue #292): `xs += [1]`은 `xs.append(1)`과 같이 부른 쪽의 리스트를 바꾸므로 매개변수가 `&mut Vec<T>`입니다. `+=`, `-=`, `*=`, `|=`, `&=`, `^=`가 리스트, 집합, 딕셔너리, `deque`, `bytearray`, `Counter`에 쓰이면 그렇고, 숫자, 문자열, `bytes`, 튜플, `frozenset`, `Decimal`은 이름에 새 값을 붙일 뿐이라 바꾼 것이 아닙니다.
  - 그 값의 다른 이름(`ys = xs`), 안에 든 값(`row = rows[0]`, `for row in rows:`), 필드(`items = self.items`), 상수에도 같은 규칙을 씁니다. 복사(`xs[1:]`, `list(xs)`, `xs.copy()`)를 바꾸는 것은 세지 않습니다.
  - 타입은 힌트, 케이스를 돌려 본 타입, 오른쪽 값의 순서로 봅니다. 모두 모르면 바꾸지 않은 것으로 두고, 어느 줄을 정하지 못했는지 알림에 적습니다.
- **dataclass**: 생성된 `__init__`은 규칙이 씁니다. 필드마다 매개변수 하나를 소유한 값으로 받고, 기본값이 있는 필드는 `Option<T>`로 받아 `None`이면 기본값을 넣습니다(`stock: Option<i64>`이면 `stock.unwrap_or_else(|| 0)`). 기본값이 `None`인 `T | None` 필드는 `Option<T>` 그대로입니다. 규칙이 쓰는 기본값은 숫자, 문자열, `True`/`False`, `None`, `[]`/`list()`, `{}`/`dict()`, `set()`, `Counter()`와 `field(default_factory=list)` 같은 팩토리입니다. 그 밖의 기본값이 있으면 생성자는 모델이 씁니다. `field(init=False)` 필드는 매개변수가 아닙니다. `__post_init__`이 있으면 생성자는 모델이 씁니다(규칙이 정한 시그니처로, `__post_init__`이 내는 예외는 생성자의 예외입니다). `__post_init__`이나 다른 메서드가 `self`에 대입하는 속성도 필드이지만 생성자 매개변수는 아닙니다. 생성된 `__init__`의 매개변수는 CPython처럼 클래스 본문에 선언한 필드뿐입니다. dataclass에 직접 쓴 `__init__`이 있으면 CPython처럼 그것을 그대로 쓰고, 일반 클래스의 생성자와 같습니다.
  - 자기 자신을 담는 dataclass(`left: "Node | None" = None`)의 필드는 `Option<Box<Node>>`이고, 규칙이 쓴 `new`도 그 타입을 그대로 받습니다(`Node::new(1, Some(Box::new(child)), None)`). 일반 클래스의 `__init__`은 전과 같이 `next: Option<&Node>`로 빌려 받습니다. `Box`를 넣는 규칙과 원본과의 차이, 자기 자신을 가리키는 별칭(`Nest: TypeAlias = "dict[str, Nest]"`)은 [convert.md](convert.md)의 "타입"에 있습니다.
- **일반 class**: `__init__`이 있으면 그것이 `new`이고 모델이 씁니다. 메서드는 `self`를 바꾸면 `&mut self`, 아니면 `&self`이고(안에 든 객체를 바꾸는 `self.items[name].sell(n)`도 바꾸는 것, 아래), `@staticmethod`와 `@classmethod`는 받는 값이 없습니다. `@property`는 `&self` 메서드입니다.
  - 안에 든 객체의 메서드는 그 클래스의 것을 봅니다(issue #347). 힌트가 없어 클래스를 모르면(`self._items = {}` 뒤의 `self._items[name].finish()`, 힌트 없는 매개변수의 `item.finish()`) 이름으로 봅니다. 프로그램에 `finish`라는 메서드가 있고 그 가운데 하나라도 객체를 바꾸면 바꾸는 것입니다. 받는 쪽이 dict나 list인 것을 알면(`self._items = {}`의 `self._items.get(name)`) 이름으로 보지 않습니다. 이름만 같은 메서드 때문에 `&mut`가 더 붙을 수 있지만 결과는 달라지지 않습니다. 다만 그 객체를 담은 콜백은 바뀌는 것을 담은 콜백으로 보아 멈춥니다. 반대로 `&self`이면 모델이 사본을 바꾸게 됩니다.
  - 메서드가 돌려준 객체(`self.find(name).finish()`, `self.find(name).tags.append(tag)`)와 `min`, `max`, `next`가 고른 원소를 바꾸는 것도 그것을 담은 객체를 바꾸는 것입니다. `(self.rows + more)[0].finish()`처럼 두 리스트를 합치거나 `(a or b).finish()`처럼 둘 중 하나를 고른 것은 양쪽을 모두 바꾸는 것으로 봅니다.
  - 함수가 돌려준 것도 따라갑니다(issue #369). `def find(tasks, i)`가 `tasks`의 원소를 돌려주면 `find(tasks, i)["done"] = True`는 `tasks`를 바꾸는 것입니다. 새 리스트나 dict, 객체에 담아 돌려준 것(`out.append(task)`, `out[name] = task`, `return Box(rows)`)과 하위 클래스가 덮어쓴 메서드가 돌려준 것도 같고, 무엇을 돌려주는지 알 수 없는 호출(`return use(rows)`)에 넘긴 것은 돌려준 것의 일부로 봅니다. 함수가 새로 만든 값을 돌려주면(`d = row.to_dict()` 뒤의 `d["n"] = 2`) 아닙니다. 한 함수 안에서 객체에 담은 것을 바꾸는 것(`Box(rows).rows.append(1)`)과, 부른 함수가 인자로 받은 그릇에 담는 것(`fill(out, rows)`)은 따라가지 않습니다.
  - 메서드를 타입의 이름으로 부른 것도 같습니다(issue #369). `list.append(xs, 1)`, `dict.setdefault(self.keys, key, [])`, `Stack.push(self.done, 1)`은 첫 인자를 바꾸고, 하위 클래스의 `super().push(x)`는 `self`를 바꿉니다.
  - 새 리스트를 만든 갈래와 만들지 않은 갈래가 있으면(`if n: files = list(files)` 뒤의 `files.append("a")`) 받은 것을 바꾸는 것으로 봅니다(issue #369). `if`, `match`, `try`, 반복문이 모두 같습니다. 모든 갈래가 새로 만들었거나, 만들지 않은 갈래가 `return`이나 `raise`로 끝나면 바꾸지 않는 것입니다. 다만 `except`와 `finally`는 `try` 안에서 `return`이나 `raise`로 끝난 갈래 뒤에도 실행되므로, 그 갈래에서 정한 이름도 봅니다. 반복문의 앞줄이 뒷줄에서 정한 이름을 다음 바퀴에 쓰는 것은 따라가지 않습니다.
- **제네릭 클래스**(issue #161): 모듈 최상위의 `T = TypeVar("T")`는 힌트에만 쓰는 이름이라 상수로 옮기지 않고, 다른 모듈이 `from kinds import T`로 가져와도 `use` 줄을 만들지 않습니다. 인자에 호출이 들어 있거나(`TypeVar(say("T"))`는 실행하면서 다른 일을 할 수 있음), `typing`이 프로젝트의 파일이거나, 그 이름을 다른 값에 다시 묶으면 전과 같이 상수로 봅니다. `class Stack(Generic[T])`와 `class Stack[T]`의 메서드는 시그니처의 `T`를 클래스의 타입 매개변수로 읽으므로 `push(self, x: T)`가 `pub fn push(&mut self, x: &T)`가 됩니다.
  - `impl`의 제약은 `T: Clone + PartialEq + std::fmt::Debug`입니다. 필드나 메서드 시그니처에서 `dict`의 키, `set`의 원소, `Counter`의 키로 쓴 매개변수는 해시해야 하므로 `K: Clone + Eq + std::hash::Hash + std::fmt::Debug`이고, `struct`에도 `K: Eq + std::hash::Hash`가 붙습니다. 그런 클래스를 `Cache[K, int]`처럼 담은 클래스의 `K`도 같습니다. 그 자리에 해시할 수 없는 타입을 준 힌트(`Cache[float, int]`)는 규칙이 옮기지 않습니다.
  - 모델이 시그니처를 정하는 것(이유는 `notes`): `Hashable`과 `object` 말고 다른 `bound`가 있거나 타입을 고르는 `TypeVar("N", int, float)`가 시그니처에 나오는 메서드(`impl`의 제약으로는 더하기나 비교를 할 수 없음), 클래스의 것이 아닌 `TypeVar`를 쓰는 함수와 메서드(제네릭 함수), 타입 인자를 적지 않은 힌트(`def size(s: Stack)`)를 가진 함수. 이 이유에는 매개변수 이름을 앞의 3개만 적습니다(`Many[T0, T1, T2 외 3997개]`).
  - 매개변수의 이름은 원본의 것을 그대로 쓰되, Rust에서 다른 것을 가리키는 이름이면 바꿉니다. 뼈대가 쓰는 이름(`String`은 `String2`), 원본에서 이름이 다른 타입의 Rust 이름(`class _T`가 `T`가 되는 모듈의 `T`는 `T2`), 소문자로 시작하는 이름(예약어 `type`은 `Type`), 자기 클래스와 같은 이름(`class T[T]`의 매개변수는 `T2`, issue #205)입니다. 이 규칙은 TypeScript에도 적용합니다.
  - 한계: `impl`의 제약에는 `py::PyStr`과 `py::PyRepr`이 없습니다. 제네릭 클래스의 메서드가 `T` 값을 `str()`, `repr()`, f-string으로 찍으면 본문을 채우지 못할 수 있습니다.
  - `class IntStack(Stack[int])`처럼 인자를 붙인 상위 클래스도 상속으로 봅니다(예외 클래스나 런타임 클래스가 아니면 그 클래스를 옮기지 않고 이유를 남김). 전에는 상속이 표시 없이 빠졌습니다. 호출로 쓴 상위 클래스(`class A(made())`)와, 클래스가 아니라 값인 이름(`Base = made()` 뒤의 `class A(Base)`)도 같습니다.
- **`namedtuple(..)`를 상속한 클래스**: `class P(namedtuple("P", ["x", "y"], defaults=[0]))`와 `class P(NamedTuple("P", [("x", int)]))`는 그 필드를 가진 `NamedTuple` 클래스로 옮깁니다. `namedtuple`의 필드에는 힌트가 없으므로 타입은 실행 중 관찰에서 오고, 관찰도 없으면 "필드 x: 타입 힌트도 실행 중 관찰한 타입도 없음"이라고 알리고 옮기지 않습니다. 본문의 `__slots__ = ()`는 버립니다. 기본값이 `None`인 필드는 케이스에서 `None`을 보지 못했어도 `Option`입니다(issue #205). 다음 클래스는 위의 상속으로 보고 옮기지 않습니다: 클래스 이름, 필드 이름, 기본값이 상수가 아닌 것, `namedtuple`이라는 이름을 프로그램이 다시 묶은 것, `rename=True`처럼 다른 인자가 있는 것, `__new__`나 `__init__`을 직접 쓴 것, 본문이 필드 이름을 다시 쓰거나 힌트를 붙인 이름을 더한 것, 메서드가 `self`에 속성을 대입하는 것.
- **OrderedDict**: `dict`와 같은 `IndexMap`입니다. `move_to_end(key)`는 `shift_remove`한 뒤 다시 넣기, `popitem(last=False)`는 `shift_remove_index(0)`으로 쓸 수 있습니다. 원본과 다른 점이 두 가지 있습니다. `OrderedDict`끼리의 `==`는 순서까지 비교하지만 `IndexMap`의 `==`는 순서를 보지 않고, `print(d)`와 `repr(d)`의 `OrderedDict(..)` 표기는 런타임에 없습니다. 앞의 비교는 `notes`에 줄 번호와 함께 남깁니다. 힌트나 `OrderedDict(...)` 대입으로 타입을 아는 이름끼리의 `==`와 `!=`만 찾으므로, `OrderedDict` 필드를 가진 dataclass끼리의 `==`나 함수가 돌려준 값의 비교는 알리지 않습니다.
- **상수를 읽는 `float()`와 `int()`**: 인자가 모두 리터럴이고 키워드 인자가 없으면(`float("-inf")`, `int("ff", 16)`) 프런트엔드가 Python으로 직접 계산해 보고, 실패하지 않는 호출은 예외를 내는 호출로 세지 않습니다. 그래서 `self.best: float = float("-inf")`만 있는 `__init__`은 `Result`가 아니라 `Self`를 돌려줍니다. 힌트가 없으면 그 값의 타입(`float`, `int`)도 쓰되, `i64`에 들어가지 않는 정수(`int("99999999999999999999")`)의 타입은 모르는 것으로 둡니다. 모듈이나 함수가 `float`나 `int`라는 이름을 다른 것에 묶었으면 계산하지 않습니다. 실패하는 호출(`float("1,5")`)과 키워드 인자가 있는 호출(`int("ff", base=16)`), 변수가 든 호출은 그대로 `ValueError`를 낼 수 있는 호출입니다.
- **클래스 속성**: 리터럴 값(`currency = "EUR"`)은 연관 상수(`Shop::CURRENCY`)입니다. 다른 값을 가진 클래스 속성이 있으면 그 클래스를 옮기지 못합니다(이유는 `notes`). `re.compile(..)`인 속성은 규칙이 패턴으로 쓰면(아래 `re`) 필드가 아니라 모듈의 static입니다.
  - **바뀌는 클래스 속성**(issue #182): `Account._counter += 1`처럼 번호를 매기거나 목록에 모으는 속성은 상수가 아니라 모듈의 스레드 로컬 `ACCOUNT_COUNTER_STATE`입니다. 처음 값도 규칙이 쓰고, 읽고 바꾸는 방법은 그 선언의 주석에 있습니다. 클래스의 뼈대를 규칙이 쓰지 못해도 이 상태는 나옵니다. 프런트엔드가 다음을 모두 확인한 속성만 해당합니다(IR의 `mutated`).
    - 프로젝트에서 그 이름의 속성에 쓰는 자리가 모두 그 클래스의 것입니다: 클래스 이름으로 쓴 것(`Account.x`, 가져온 이름 포함), 하위 클래스가 없을 때 classmethod의 `cls.x`와 메서드의 `type(self).x`·`self.__class__.x`. 관계없는 클래스의 `self.x`는 그 객체의 것이라 상관없습니다.
    - 위아래 클래스가 그 이름을 다시 묶지 않고, 기반 클래스를 모두 압니다(프로젝트 클래스, `object`, `ABC`, `Generic`, `Protocol`).
    - 프로젝트에 실행 중 정해지는 이름으로 속성을 읽거나 쓰는 곳(`getattr(x, name)`, `vars(..)`, `__dict__`)이 없습니다.
    - 처음 값이 숫자·문자열·`True`/`False`이고 모든 쓰기가 그 타입을 지키거나, 처음 값이 빈 `[]`·`{}`·`set()`이고 힌트가 담는 것을 말합니다(`owners: ClassVar[list[str]] = []`. 이것은 다시 대입하지 않아도 채우는 용도라 상태입니다).
    - 그래서 하위 클래스가 있는 클래스의 `cls.x = ..`(하위 클래스가 자기 값을 갖습니다), 같은 이름의 `self.x = ..`, 타입이 바뀌는 쓰기, 처음 값이 `None`인 속성, 모듈을 거친 쓰기(`shop.Shop.sold += 1`), 별칭과 `setattr`는 아래처럼 멈춥니다.
  - 위에 해당하지 않는데 클래스 본문 밖에서 프로젝트 클래스의 속성에 대입하거나 지우면(`Config.MODE = ..`, `from app.klass import Config` 뒤 같은 대입, `app.klass.Config.MODE = ..`, classmethod 안의 `cls.COUNT += 1`, 데코레이터 없이 클래스를 받는 `__new__`·`__init_subclass__`·`__class_getitem__`의 첫 매개변수에 쓰는 것) 상수로 굳으면 바뀐 값을 읽을 수 없으므로 `class attribute set outside its class body`로 멈춥니다(issue #83). 다른 모듈이 다시 내보낸 클래스도 따라갑니다. 클래스 이름과 같은 매개변수나 지역 변수는 클래스가 아닙니다. `self.x = ..`는 인스턴스 속성이라 해당하지 않습니다.
    - 클래스 이름을 쓰지 않는 쓰기도 멈춥니다(issue #86). 객체의 클래스를 거치는 `type(self).count += 1`, `obj.__class__.MODE = 3`은 어느 클래스인지와 상관없이 `class attribute set through type(..) or __class__`로 멈춥니다(클래스가 없는 파일도). 프로젝트 클래스를 대입받은 이름(`alias = Config` 뒤 `alias.MODE = 4`, 그 이름을 다시 받은 이름, 안쪽 함수에서 읽는 바깥 함수의 이름)도 그 클래스로 봅니다. 별칭은 묶인 함수(또는 모듈)별로 따지고, 대입 사슬을 소스 순서와 상관없이 한 번씩 따라가므로 시간은 대입 수에 비례합니다. 인자로 받은 클래스(`def bump(k): k.MODE = 4`에 `bump(Config)`)는 아직 따라가지 않습니다.
      - 객체의 클래스를 대입받은 이름도 같습니다(issue #89). `cls = type(self)` 뒤 `cls.count += 1`, `k = self.__class__` 뒤 `k.count += 1`, 그 이름을 다시 받은 이름(`again = k`), 안쪽 함수에서 읽는 바깥 함수의 이름, `del k.count`는 바로 쓴 `type(self).count += 1`과 같은 이유(`class attribute set through type(..) or __class__`)로 `unsupported`에 남습니다. 어느 클래스인지와 상관없고, 클래스가 없는 파일도 같습니다. 전에는 아무 표시 없이 클래스 속성이 처음 값의 상수로 굳었습니다. 읽기만 하는 것(`cls.__name__`)과 그 클래스로 만든 객체(`made = type(self)()` 뒤 `made.count = 1`)는 해당하지 않습니다. 이 이름들도 대입 사슬을 한 번씩 따라가므로 시간은 대입 수에 비례합니다.
      - 이 절의 표시가 하나라도 있으면 `convert`는 모델을 부르기 전에 멈춥니다(issue #120). 뼈대가 상수로 쓴 값은 모델이 채운 함수로 바꿀 수 없어서, 처음 값만 읽는 크레이트가 빌드되고 "변환 완료"로 끝나기 때문입니다(원본은 5, 변환본은 1을 찍는 작은 프로그램으로 확인). 보고서에 `stopped`와 `constants_changed`(자리 목록)를 남기고 종료 코드는 1입니다. `--skeleton-only`는 뼈대를 그대로 쓰고 표시를 `notes`에 적습니다. `suggest`는 전과 같이 그 줄이 든 함수를 뺍니다. 전에는 표시가 `notes`에만 남고 변환이 계속됐습니다.
        - 같은 이유로 멈추는 표시는 `class attribute set ..`, `project module used as a value`(위 "응답 검사"의 모듈 객체), `module variable imported by name and set later`(위 "상수"), `module global set through globals()`입니다. 마지막 것은 `globals()["MODE"] = 5`, `del globals()["MODE"]`, `globals().update(MODE=5)`처럼 `globals()`로 모듈 상수를 바꾸는 자리이고, 함수 안과 모듈 최상위를 모두 봅니다. `globals()["MODE"]`처럼 읽기만 하는 것은 멈추지 않습니다.
        - 클래스를 설명하기만 하는 `__module__`, `__qualname__`, `__doc__`에 쓰는 것은 프로젝트가 그 이름을 읽지 않으면 멈추지 않고 `notes`에만 남습니다(`BadInput.__module__ = "app"`, PR #140 리뷰). 규칙이 상수로 쓰지 않는 이름이기 때문입니다. 어느 파일이든 `x.__module__`처럼 읽거나, 그 이름이 든 문자열(`getattr(x, "__doc__")`)이 있으면 멈춥니다. docstring은 세지 않습니다. `__qualname__`은 `dataclass`(repr이 씀)가, `__doc__`은 `getdoc`이 프로젝트에 있어도 멈춥니다. `__name__`은 이 목록에 없습니다. 한계: 이름을 적지 않고 읽는 것(`print(BadInput)`의 repr, `vars(BadInput)`)은 보지 않습니다.
        - `setattr(Config, "MODE", 5)`와 `delattr`는 대상이 이 절의 규칙으로 클래스일 때 `Config.MODE = 5`와 같이 표시합니다(`cls`, `type(self)`, 별칭 포함). 대상이 인스턴스인 `setattr(self, ..)`는 `setattr()` 표시만 남고 멈추지 않습니다.
      - `nonlocal`로 대입한 이름은 그 이름을 가진 바깥 함수의 것입니다(issue #120). 안쪽 함수가 `nonlocal k; k = type(shop)`으로 대입하면 바깥 함수와 형제 함수의 `k.count = 1`도 표시합니다. 전에는 안쪽 함수의 이름으로만 세어 놓쳤습니다.
      - 다른 모듈의 최상위 별칭도 따라갑니다(issue #120). `a.py`의 `kind = type(SHOP)`이나 `kind = Config`를 `from a import kind` 뒤 `kind.count = 1`, `a.kind.count = 2`로 쓰거나, 다른 모듈이 다시 내보낸 이름으로 써도 표시합니다. 모듈 최상위에 바로 있는 대입만 봅니다(`if`나 `try` 안의 대입은 아닙니다).
      - 한계: 별칭은 흐름이 아니라 대입 위치 기준입니다(issue #89). 함수(또는 모듈) 안 어디서든 클래스를 대입받은 이름은 그 함수 전체에서 클래스로 봅니다. 그래서 `made = Config; made = made(); made.MODE = 8`처럼 다른 값으로 다시 묶은 뒤의 인스턴스 속성 쓰기와, 클래스를 대입하는 줄보다 앞에 있는 쓰기도 멈춥니다. `k = type(self); k = k(); k.count = 1`도 같습니다. 클래스 속성 쓰기가 아닌 것까지 표시하는 쪽으로만 틀립니다. 처음부터 객체만 받은 이름(`made = Config()`, `k = type(self)()`)은 표시하지 않으니, 다시 묶는 값에 다른 이름을 쓰면 피할 수 있습니다.
      - 한계: 따라가는 것은 이름 하나에 대입한 것(`k = type(self)`, `a = b = Config`, 값이 있는 주석 대입)뿐입니다. 튜플 대입(`a, b = type(self), 0`), `:=`, `for`·`with` 대상, 속성에 담은 클래스(`self.k = type(self)` 뒤 `self.k.count = 1`), 조건식(`k = type(self) if ok else None`), 함수가 돌려준 클래스(`k = kind_of(self)`), 인자로 넘긴 클래스(`bump(type(self))`), 매개변수 기본값(`def f(k=Config)`), `match` 캡처(`case k:`), 컴프리헨션 대상(`for k in [Config]`), 다른 식 안의 클래스(`type(self) or None`, `[type(self)][0]`)는 `Config`와 `type(..)` 모두 따라가지 않습니다. 객체의 클래스를 다르게 꺼내는 `type(self).__mro__[0]`, `type(self).__base__`, `getattr(self, "__class__")`, 다른 이름으로 부른 `t = type; t(self)`도 같습니다. 모듈을 다르게 꺼내는 `consts.__dict__["MODE"] = 5`, `sys.modules["consts"].MODE = 5`와 `exec`로 바꾸는 것도 이 표시가 없습니다. 클래스 본문에서 나중에 감싼 classmethod(`add = classmethod(add)`)의 `cls`, `globals()`를 이름에 담은 뒤의 쓰기(`g = globals(); g["MODE"] = 5`), 모듈 최상위의 `vars()["MODE"] = 5`와 `locals()["MODE"] = 5`, `f.__globals__["MODE"] = 5`, `type.__setattr__(Config, "MODE", 5)`, 다른 이름으로 부른 `s = setattr; s(Config, "MODE", 5)`도 없습니다. 이런 모양으로 쓴 값은 멈추지 않고 상수로 굳습니다(issue #120).
      - 한계: 클래스 속성 쓰기가 아닌데 표시해 멈추는 모양도 있습니다(issue #120). 모듈에 별칭 `K = Config`가 있으면, 바깥 함수의 같은 이름 매개변수를 안쪽 함수가 읽는 쓰기(`def f(K): def inn(): K.count = 1`)도 표시합니다. 안쪽 함수의 읽기가 바깥 함수의 이름인지 모듈의 이름인지 가리지 않고 둘 다 후보로 보기 때문입니다. `type`을 다른 것으로 가린 파일의 `k = type(o); k.count = 1`도 표시합니다. 틀려도 멈추는 쪽이고, 이름을 바꾸면 피할 수 있습니다.
    - 클래스인 이름은 파일마다 최상위 문장을 한 번 읽어 모으고, 가져온 이름과 별칭을 한 번씩 따라가 정합니다. 그래서 시간은 문장 수에 비례합니다. 같은 이름을 여러 번 가져오면 마지막 것입니다. 전에는 이름마다 파일 최상위를 처음부터 훑어, 패키지가 이름 n개를 다시 내보내면 n²이 들었습니다(n=8000에서 37초, issue #86).
- **짝 없는 서러게이트가 든 문자열**(issue #135): Python `str`은 `"\ud800"`처럼 짝 없는 서러게이트(U+D800~U+DFFF)를 담을 수 있지만 Rust `String`과 JSON은 담지 못합니다. 그런 문자열 상수가 있는 자리를 프런트엔드가 `unpaired surrogate in a string`으로 `unsupported`에 남기고, 값은 중간 표현에 넣지 않습니다. 나머지 코드는 그대로 읽습니다. 전에는 하나만 있어도 프런트엔드가 `UnicodeEncodeError`로 끝나 `suggest`와 `convert`가 모두 멈췄습니다.
  - 보는 자리: 상수, 기본값, enum 값, `Literal[..]`(문자열 힌트 안도), dict 키, f-string 조각과 형식 지정, `match` 패턴, 클래스 속성, 함수 본문의 문자열. `"\ud83d\ude00"`처럼 이스케이프 두 개로 쓴 것도 Python에서는 짝 없는 서러게이트 두 개라 표시합니다. `"\U0001F600"`은 글자 하나라 그대로 받습니다.
  - docstring처럼 아무도 받지 않는 문자열은 표시하지 않습니다. 프로젝트 소스에 `__doc__`이라는 글자가 있으면 표시합니다.
  - `convert`는 모델을 부르지 않고 이유와 자리를 적고 멈춥니다(보고서 `stopped`, `unpaired_surrogates`, 종료 코드 1). 뼈대에 넣을 수 없는 값이므로 `--skeleton-only`도 멈춥니다.
  - `suggest`는 그 줄이 든 함수와, 그런 값으로 만든 모듈 수준 이름이나 클래스(`BAD`, `MADE = BAD + "x"`)를 쓰는 함수만 `unsupported`로 뺍니다. 나머지 함수는 후보이고 `convert --partial`로 옮길 수 있습니다. 이름은 대입뿐 아니라 모듈 최상위의 `for`·`with` 대상, `:=`, `match`로 묶은 것도 보고, 여러 문장이 묶은 이름은 묶은 것 각각을 따라갑니다(issue #106의 규칙). `import *`로 받은 이름은 무엇인지 정할 수 없으므로, 그런 이름을 읽는 함수는 `dynamic`으로 빠집니다.
  - 이름이 UTF-8이 아닌 소스 파일은 `unpaired surrogate in a file name`으로 남기고 읽지 않습니다. `convert`는 같은 이유로 멈춥니다.
  - 실행 중에 만들어지는 서러게이트(`chr(0xD800)`, `errors="surrogateescape"`로 읽은 글자)는 소스에 보이지 않아 표시하지 않습니다.
- **같은 이름을 묶는 모듈 import 두 개**: 모듈 최상위의 `import app`과 `import app.klass`(또는 `import app.a`와 `import app.b`)는 둘 다 이름 `app`을 묶습니다. 뼈대의 `use crate::app_init as app;`와 `use crate::app_klass as app;`가 겹쳐 컴파일되지 않으므로(E0252) 두 번째 import에서 `two module imports bind the name app`으로 멈춥니다(issue #83). `import app.klass as klass`나 `from app import klass`는 받습니다.
- **런타임 클래스 상속**: `class CliParser(argparse.ArgumentParser)`처럼 런타임 타입을 상속한 클래스는 그 타입을 `base` 필드로 감싸고 `Deref`/`DerefMut`로 런타임 메서드를 그대로 쓰게 합니다. `new(base)`는 규칙이 씁니다. 다른 클래스 상속, 다중 상속, 메타클래스는 범위 밖입니다.
  - **객체가 따로 갖는 클래스 속성**(issue #398): 메서드가 `self.status_code = ..`로 클래스 본문의 이름에 쓰면 그 이름은 객체의 필드이고, 처음 값은 클래스 본문의 값입니다. 클래스의 값(`ApiError.status_code`)도 연관 상수로 남습니다(IR의 `class_value`). 본문의 값이 숫자·문자열·`True`/`False`·`None`일 때만 해당하고, 다른 값이면 위와 같이 그 클래스를 옮기지 못합니다.
    - 쓰기로 세는 것은 `self`를 받는 메서드의 대입, `+=`, 여러 이름에 한 번에 넣는 대입, `for`와 `with`의 대상, `setattr(self, "x", ..)`입니다. classmethod와 staticmethod, 자기 `self`를 받는 안쪽 함수, 값이 없는 `self.x: int`는 세지 않습니다. `ClassVar`나 `x: T = v`로 적은 힌트는 적은 대로 믿습니다.
    - 타입은 본문의 값과 메서드가 넣는 값을 모두 합친 것입니다(`500`과 `int | None`이면 `Option<i64>`, `1`과 `float`이면 `Num`). `if x is not None:`이나 `if x:` 안에서 넣은 매개변수는 `None`이 아닌 것으로 봅니다. 넣는 값의 타입을 소스에서 알 수 없으면 실행 중 관찰로 채우고, 관찰도 없으면 아는 값의 타입으로 두고 참고에 남깁니다. 아는 값이 `None`뿐이면 그 클래스를 옮기지 못합니다.
    - 예외 클래스의 하위 클래스가 본문에 값만 다시 적으면(`Bad.status_code = 400`) 하위 클래스의 객체는 그 값에서 시작합니다. 생성자는 모델이 쓰고, 처음 값은 프롬프트가 알려 줍니다. 위의 필드가 그 값을 담을 수 없으면(`status_code = None`) 하위 클래스는 두 타입을 합친 자기 필드를 갖습니다.
    - 클래스 밖에서 객체에 쓰는 것(`error.status_code = 1`)은 보지 않습니다. 그 속성은 상수로 남습니다.
- **Enum**: 멤버는 선언 순서의 변형입니다. 밑줄 두 개로 시작하는 이름(`__base`)은 Python에서도 멤버가 아니므로 뺍니다. 클래스 이름이 밑줄로 시작하면 `__base`는 멤버이고, 이름은 Python이 붙이는 `_Level__base`입니다. 밑줄뿐인 이름(`__`)도 멤버입니다(CPython 3.12~3.14의 동작, issue #201, #280). 열거형의 동작을 정하는 대입(`__str__ = ..`, `_ignore_ = ..`, `_order_ = ..`)과 람다는 메서드 정의와 같은 이유(`enum member other than NAME = value`)로 멈춥니다. `__doc__`, `__module__`, `__qualname__`, `__slots__`는 빼기만 합니다. 값이 모두 정수이거나 모두 문자열이고, 나머지가 `auto()`나 `enum.auto()`이면 `value()`가 있습니다(`Enum`과 `IntEnum`의 `auto()`는 앞에 나온 가장 큰 값에 1을 더한 값이고 앞에 값이 없으면 1, `StrEnum`의 `auto()`는 소문자 이름. `i64`에 들어가지 않는 값이 있으면 `value()`가 없습니다). JSON으로 쓸 수 있는 것은 `StrEnum`과 `IntEnum`뿐이므로 이 둘만 `serde::Serialize`(값으로)를 받습니다. 순서 비교는 만들지 않습니다(`IntEnum`은 `value()`로 비교).
- **예외**: `src/thrown.rs`의 `Exception`은 프로젝트 예외 클래스마다 변형 하나와, 표준 라이브러리 예외를 담는 `Error(py::PyErr)`입니다. `message()`는 `str(exc)`, `class_name()`은 `type(exc).__name__`이고, `is_instance("OSError")`는 클래스 사슬을 따라가므로 `except` 절이 원본과 같은 범위를 잡습니다(`FileNotFoundError`는 `OSError`에 잡히고, `NotFound(AppError)`는 `AppError`에 잡힘). 예외를 낼 수 있는 함수(본문의 `raise`, 예외를 내는 표준 함수 호출, 그런 함수를 부르거나, 받은 함수를 부르는 표준 호출(`map`, `filter`, `reduce`, `sorted`·`min`·`max`·`list.sort`의 `key`, `cmp_to_key`, `itertools`, `re.sub`·`subn`)에 이름이나 `partial(rank)`로 넘기는 함수. 근거는 중간 표현의 `throws_because`)는 `Result<T, Exception>`을 돌려줍니다. 메서드 호출은 받는 쪽의 클래스를 알 때 그 메서드로 이어집니다. 매개변수의 힌트, 클래스로 만든 지역 변수(`store = Store(p)`), 반환 힌트가 프로젝트 클래스인 함수나 classmethod가 돌려준 지역 변수(`store = open_store(p)`, `cfg = Config.load(p)`), 클래스로 표시한 지역 변수, `self.속성`의 필드 타입, 힌트가 있는 클래스 목록을 도는 반복 변수, 그런 목록이나 표의 원소와 메서드가 돌려준 객체(`self.rows[0].sell(1)`, `self.find(0).sell(1)`, issue #368)가 그 근거입니다. 원소가 두 클래스 중 하나이면(`list[Dog | Cat]`) 둘 다 셉니다. 타입이 `Pet`인 객체는 `Pet`을 상속한 `Dog`일 수 있으므로, `Dog`가 덮어쓴 메서드가 바꾸고 내는 것도 셉니다. 클래스를 모르는 받는 쪽에서는(`self._items = {}` 뒤의 `self._items[name].sell(1)` 포함) 같은 이름의 프로젝트 메서드가 내는 예외를 모두 낼 수 있다고 봅니다(`Result`가 하나 남는 편이 빠지는 것보다 안전합니다). 다만 str, list, dict, 파일, 런타임 타입에 있는 메서드 이름(`get`, `append`, `read` 등)은 예외입니다. `IOError`와 `EnvironmentError`는 `OSError`의 다른 이름입니다. 첨자(`d[k]`는 `KeyError`, `xs[i]`는 `IndexError`, 타입을 모르면 둘 다. 지역 변수의 타입은 함수가 만든 모양으로도 압니다: `Counter()`, `defaultdict(...)`, `{}`/`dict(...)`/dict 컴프리헨션, `[]`/`list(...)`/리스트 컴프리헨션, 힌트를 붙인 지역 변수. 그래서 지역 `Counter`/`defaultdict`의 `c[k] += 1`은 세지 않습니다)와 나눗셈(`/`, `//`, `%`의 `ZeroDivisionError`)은 프로그램의 어떤 `except` 절이 그 예외나 그 기반 클래스(`LookupError`, `ArithmeticError`. `Exception`과 맨 `except`는 제외)를 이름으로 잡을 때만 예외를 내는 곳으로 셉니다. 복합 대입 `d[k] += n`은 `d[k]`를 먼저 읽으므로 첨자로 셉니다. 값으로 찾는 `xs.remove(x)`(리스트는 `ValueError`, 집합은 `KeyError`, 타입을 모르거나 `list[int] | None`, `deque`, 별칭처럼 둘 중 하나로 정할 수 없으면 둘 다)와 `xs.index(x)`, `s.index(t)`, `s.rindex(t)`(`ValueError`)는 잡는 절이 없어도 셉니다. `Result`가 없으면 없는 값을 알림 없이 지나치는 본문이 되기 때문입니다(issue #253). 기본값 없는 `d.pop(k)`(`KeyError`)와 `xs.pop()`(`IndexError`)은 첨자와 같은 조건으로 셉니다. 0이 아닌 수 리터럴로 나누는 것(`x / 2`, `n /= -2`, `i % 10`)은 예외를 낼 수 없으므로 세지 않습니다. `Counter`와 `defaultdict`의 첨자는 예외를 내지 않습니다. 잡히지 않은 예외의 traceback 재현은 범위 밖입니다.
- **예외 클래스의 상속**(issue #388): 규칙은 TypeScript와 같습니다([convert.md](convert.md)의 "오류 클래스의 상속"). 다음이 다릅니다.
  - `__init__`이 대입하는 필드는 그 `__init__`이 불려야 있습니다. 자기 `__init__`이 위의 `__init__`을 부르지 않는 클래스에는(`Exception.__init__(self, ..)`만 부르는 것도) 위에서 클래스 본문에 값을 적은 필드(`level: int = 1`)만 들어갑니다.
  - 규칙이 본문을 쓰려면 위의 `__init__`이 `self`를 필드에 대입할 때와 `super().__init__(..)`에만 써야 합니다. `self.status`를 읽으면 자식이 덮어쓴 클래스 속성일 수 있어 모델이 씁니다. 물려받은 `__init__`이 있는데 자식이 같은 이름을 클래스 본문에 다시 적은 것, 위의 `__init__`을 `@dataclass`가 만든 것도 모델이 씁니다. 그 클래스나 위 클래스에 `__str__`이 있는 것도 같습니다(`message`가 `str(exc)`라 클래스마다 다를 수 있음).
  - 필드가 있는 dataclass 예외를 상속한 dataclass는 생성자를 시그니처까지 모델이 씁니다. 생성되는 `__init__`이 위의 필드도 받는데 중간 표현에는 자기 필드만 있습니다.
  - 위 클래스가 `__init__`에서 넣는 필드의 타입은 상속한 클래스의 객체에서 본 것도 합쳐서 정합니다. 프로그램은 흔히 `NotFound(AppError)`만 만들고 `AppError`는 만들지 않는데, 관찰은 객체를 그 클래스의 이름으로만 적기 때문입니다. 자식이 스스로 대입하는 이름은 자식의 것이라 올리지 않습니다. 합친 타입을 옮길 수 없고 위 클래스의 객체에서 본 타입은 옮길 수 있으면 뒤의 것만 쓰고 참고에 남깁니다.
- **시작**: `src/main.rs`의 `main`은 `sys.argv[0]`을 진입 파일 이름으로 정하고(`argparse`의 `prog`가 이것을 씀), 진입 파일이 불러오는 모듈의 최상위 문장(`module_init`)과 그 사이에서 계산하는 상수를 불러오는 순서대로 실행한 뒤, 진입 파일의 `if __name__ == "__main__":` 본문(`main_guard`, 새 자리 종류 `entry_point`)을 부르고 `py::sys::exit(0)`(stdout을 비우고 종료)으로 끝냅니다. 진입 파일은 `sample.toml`의 `[original] run`에서 `{src}/` 아래의 `.py` 인자로 정하고, 샘플이 아니면 `if __name__ == "__main__":`이 있는 유일한 모듈입니다.
- **파일 쓰기**: 함수가 파일을 써도 되는지(`writes_files`)는 쓰기 모드의 `open(..., "w")`(`w`, `a`, `x`, `+`), `.write_text(`, `.mkdir(`, `.unlink(`, `os.remove(`, `shutil.` 같은 호출로 판단합니다.

## 런타임 `src/py.rs`

Python과 Rust가 다르게 동작하는 곳을 모은 고정 파일입니다. 생성 코드는 이 동작이 필요할 때 직접 구현하지 않고 런타임을 부릅니다. `std::process::exit`은 런타임 안(`py::sys::exit`)에서만 씁니다.

- 수: `str()`/`repr()`의 float 표기(`1.0`, `1e+16`, `1e-05`. 가장 짧은 표기 둘이 똑같이 가까우면 끝자리가 짝수인 쪽: `992800745259014.25` → `992800745259014.2`, issue #196), 형식 지정(`format`, f-string의 `:,.2f`, `%` 형식), `round`(은행가 반올림, 십진 정확성, 정수의 음수 자릿수 `round(1234, -2)`), `//`와 `%`(부호, 0으로 나누기 `ZeroDivisionError`), `int()`/`float()` 파싱과 오류 문구
- `sum`(`py::sum(items, start)`, issue #188): CPython은 3.12부터 float를 더할 때 반올림으로 잃은 몫을 모았다가 끝에 더합니다. 그래서 `sum([0.1, 0.2, 0.3])`은 `0.6`이고, 차례로 더하면 `0.6000000000000001`입니다. 런타임은 `int`와 `float`가 섞인 경우, `start`, 빈 목록(`0`), `inf`와 `nan`까지 CPython과 같습니다.
  - 프런트엔드가 내장 `sum` 호출 가운데 더하는 값이 모두 `int`라고 확인하지 못한 줄을 IR `float_sums`에 적습니다. 이 목록이 비어 있지 않은 프로그램의 프롬프트에만 `py::sum`을 쓰라는 한 줄이 붙습니다. 타입을 알 수 없는 호출도 목록에 들어갑니다(빠뜨리면 값이 알림 없이 달라지기 때문입니다).
    - 정수로 시작한 리스트, 집합, dict, 힌트 없는 필드는 나중에 넣는 값(`totals[i] += p`, `xs.append(p)`, `self.total += p`)까지 모두 `int`일 때만 `int`로 봅니다(issue #212). 다른 이름에 담거나 함수에 넘기거나 돌려준 리스트, 한 문장이 이름 두 개를 붙인 리스트(`a = b = [0, 0]`, `f(a := [0])`), 리스트를 담은 리스트, `Counter`의 값, 다른 파일이 쓰는 모듈 변수(그 모듈을 `import *`로 받는 파일이 있으면 모든 변수), import로도 묶이는 이름은 알 수 없는 것으로 봅니다. 컴프리헨션 안의 `:=`는 바깥 함수의 이름에 넣는 값으로 봅니다. 필드에 넣는 값은 `getattr(self, "xs")[0] = p`와 `self.__dict__["n"] = p`로 넣은 것도 세고, 이름이 실행 중에 정해지면 모든 필드에 넣은 것으로 셉니다(issue #280). 힌트는 적힌 대로 믿습니다.
  - 3.12와 3.13은 float 합에 더하는 `int`를 보정하지 않고, 3.14는 보정합니다(`sum([98.81, 63, 437, 48.35, 6.66])`은 3.13에서 `653.8199999999999`, 3.14에서 `653.82`). 케이스를 실행한 Python이 3.14보다 낮으면 `src/main.rs`가 `py::set_python_minor(13)`처럼 그 버전을 런타임에 알립니다. 프롬프트는 버전과 관계없이 같습니다.
  - 응답이 `py::sum`을 실제로 불렀는지는 검사하지 않습니다. 케이스 비교가 차이를 잡습니다.
- 문자열: 길이, 인덱스, 슬라이스, `ljust`/`rjust`/`center`/`zfill`(코드 포인트 기준), `split`/`strip`/`splitlines`(Python의 공백과 줄바꿈 정의), `repr`의 따옴표와 이스케이프
- 정렬: `sorted`/`sort`/`min`/`max`의 `key`, `reverse=True`도 안정 정렬, `Counter.most_common`
- 출력과 종료: `print`(`sep`, `end`, `file=sys.stderr`), `sys.exit`(정수와 문자열, 종료 전 stdout 비움), `sys.argv`, `sys.stdin`, 넘겨줄 스트림 객체로서의 `sys.stdout`과 `sys.stderr`(`csv.writer(sys.stdout)`, `print`와 같은 경로로 써서 순서가 같습니다)
- 파일: `open`(`r`, `w`, `a`, `x`, `encoding`, `utf-8-sig`, `newline`)과 `pathlib.Path`(정규화, `name`, `suffix`, `stem`, `parent`, `read_text`, `write_text`, `mkdir(parents=, exist_ok=)`), 덧붙여 쓰기(`open(p, "a")`)와 폴더 만들기의 결과와 오류는 CPython 3.14.9로 뽑은 대조 표(`FILE_WRITES`, `MKDIRS`)와 같습니다(3.12.3도 같음), `OSError` 계열과 문구(`[Errno 2] No such file or directory: 'x'`, `exc.strerror`), UTF-8 디코딩 오류 문구(`'utf-8' codec can't decode byte 0xff in position 2: invalid start byte`)
- `json`: `dumps`/`dump`(기본 `ensure_ascii=True`, `indent`, `separators`, `sort_keys`, float은 `repr`, `NaN`/`Infinity`), `loads`/`load`와 `JSONDecodeError` 문구
- `csv`: `excel` 방언의 `reader`/`DictReader`(따옴표, 따옴표 안 줄바꿈, `line_num`, 짧은 행과 긴 행, 빈 줄, `csv.Error` 문구)와 `writer`/`DictWriter`
- `argparse` 부분집합: 위치 인자와 옵션, `nargs`(`?`, `*`, `+`, 숫자), `action`(`store`, `store_const`, `store_true`, `store_false`, `append`, `count`, `help`, `version`), `type`(`int`, `float`, `Path`, 프로그램의 함수와 `ArgumentTypeError`), `choices`, `default`, `required`, `metavar`, `dest`, 도움말의 `%(default)s` 등, `prog`/`description`/`epilog`/`usage`, `add_help=False`, `set_defaults`(`set_default`), 하위 클래스의 `error()` 재정의(`set_error_handler`). 하위 명령(`add_subparsers`의 `dest`, `required`, `metavar`, `help`, `title`, `description`과 `add_parser`의 `help`, `aliases`, `description`, `epilog`, `add_help=False`, 명령 파서의 `set_defaults`): 명령 파서의 `prog`는 부모 `prog`, 명령 앞 위치 인자, 명령 이름을 이은 것(`notes add`)이고, 명령의 `-h`와 오류는 명령 파서의 사용법과 `prog`로 나오며, 명령 파서가 받지 못한 문자열은 부모의 `unrecognized arguments`가 됩니다. 긴 옵션 줄임, `--opt=value`, `-xVALUE`, 묶은 짧은 옵션, `--`, 음수 인자를 CPython 규칙대로 읽고, 사용법과 도움말(출력이 터미널이 아닐 때처럼 `COLUMNS` 또는 80열 기준 줄바꿈), 오류 문구, 종료 코드 2를 CPython과 같게 냅니다.
- `collections.Counter`, `collections.defaultdict`(`IndexMap` 기반, 넣은 순서 유지), `range`, JSON형 값 `py::Value`

`src/skeleton/runtime_py/tests.rs`가 위 항목마다 CPython의 실제 출력과 대조합니다. 대조값은 `src/skeleton/runtime_py/cpython_expected.py`가 서버 python3로 뽑아 `expected.rs`에 고정한 것이라, 시험과 CI는 Python 없이 돕니다. 입력을 바꾸면 스크립트를 다시 돌려 `expected.rs`를 새로 씁니다.

```sh
python3 -I src/skeleton/runtime_py/cpython_expected.py > src/skeleton/runtime_py/expected.rs
```

### 알려진 차이

- `int()`와 `float()`는 ASCII 숫자만 읽습니다. Python은 다른 문자 체계의 숫자(`'٣'`, Unicode `Nd`)도 읽습니다. 유니코드 표를 런타임에 넣지 않기로 했습니다. 그래서 원본이 정규식 `\d`로 검사한 뒤 `int()`로 읽으면, 모델이 숫자 표를 직접 만들어 메울 수 있습니다. 그 표는 일부 문자 체계만 담을 수 있어서, 표에 없는 숫자(수학 굵은 숫자 U+1D7CE~, 아들람 숫자 U+1E950~ 등)는 CPython과 다르게 실패할 수 있습니다(issue #12의 2번).
- `int`는 `i64`입니다. 넘치는 정수, 64비트를 넘는 JSON 정수(런타임은 float으로 읽음)는 범위 밖입니다. 런타임의 정수 연산, `round(x)`, `Counter` 합은 넘치면 값을 잘라 내거나 되감지 않고 "outside rustport v1" 문구로 프로그램을 멈춥니다.
- 짝 없는 서로게이트(`"\ud800"`)는 Rust `char`가 될 수 없어 `json.loads`가 U+FFFD로 바꿉니다.
- `csv`는 `excel` 방언만 지원합니다(`delimiter`, `quotechar` 등을 바꾸는 방언, `QUOTE_*` 설정은 범위 밖).
- `argparse`의 인자 그룹과 상호 배타 그룹, `parse_known_args`, `formatter_class`, `fromfile_prefix_chars`는 범위 밖입니다. 하위 명령 안의 하위 명령, 같은 파서에 `add_subparsers`를 두 번 부르는 것(Python도 오류), `add_subparsers`의 `parser_class`/`action`/`option_string`, `add_parser`의 `deprecated`(3.13~)도 범위 밖입니다.
- **하위 명령의 Rust 모양**: Python의 subparsers 객체에 대응하는 Rust 값은 없습니다. `sub = parser.add_subparsers(...)`와 `sub.add_parser(...)`는 같은 파서의 `parser.add_subparsers(Subparsers::new()...)`와 `parser.add_parser(name, SubParser::new()...)`가 됩니다. 프런트엔드는 `argparse._SubParsersAction` 힌트(제네릭 포함)와 관찰된 그 클래스를 `argparse.ArgumentParser`로 읽고, `add_argument`, `add_subparsers`, `add_parser`, `set_defaults`를 부르는 함수는 파서를 `&mut`로 받습니다.
- **`set_defaults(func=handler)`**: `ArgValue`에 함수 값이 없어서 함수를 그대로 넣을 수는 없습니다. 런타임 주석(프롬프트의 런타임 개요)은 명령 파서마다 처리 함수 이름을 문자열로 넣고(`set_default("func", "cmd_add")`) 그 이름으로 처리 함수를 고르라고 안내합니다. 원본의 `dest`는 그대로 둡니다. `dest`가 없는 원본에 모델이 `dest`를 더하면 잘못된 명령과 빠진 명령의 오류 문구가 `argument {add,rm}:`에서 `argument command:`로 바뀌기 때문입니다. 대조 표의 `handlers` 파서(`dest` 없음, `required=True`)가 이 오류 문구를 CPython과 맞춥니다. `args.func`나 `vars(args)`를 출력하면 다릅니다(Python은 `<function cmd_add at 0x...>`, 런타임은 `'cmd_add'`).
- **`set_defaults`를 `add_argument`보다 먼저 부르는 경우**: Python처럼 뒤에 더한 인자가 `default=` 없이 오면 그 값이 기본값이 됩니다(`store_true`도 같음). `default=`를 준 인자는 그 값을 씁니다(대조 표의 `early` 파서).
- **명령 이름이 가장 긴 도움말의 열 위치**(`synchronize`처럼 다른 줄보다 넓은 명령 이름): 런타임은 3.14를 따라 도움말을 같은 줄의 넓힌 열에 씁니다(`    synchronize  sync all`). 3.12는 도움말 열을 더 왼쪽에 두고 긴 이름 뒤에서 줄을 바꿉니다(`    synchronize` 다음 줄에 `               sync all`). `options:` 아래 `-h, --help`의 열도 그만큼 다릅니다.
- **하위 명령 이름 앞의 `--`**(`notes -- add x`): 런타임은 3.14처럼 `--`를 건너뛰고 명령으로 읽습니다. 3.12는 `--`를 명령 이름으로 읽어 `invalid choice: '--'` 오류를 냅니다.
- 메서드가 돌려준 객체를 거쳐 원본을 바꾸는 코드(`self.get(name).tags.append(tag)`)는 Python에서는 저장된 객체를 바꿉니다. 이런 메서드는 `&mut self`이지만(issue #347) `get`의 시그니처는 값을 돌려주므로(`fn get(&self, ..) -> Result<Item, Exception>`) 모델이 저장된 값을 직접 바꿔야 합니다. 케이스가 이런 차이를 잡습니다.
- **stdin의 줄바꿈**(issue #247): 리눅스와 맥의 CPython은 `sys.stdin`을 `newline="\n"`으로 엽니다. 그래서 `\r\n`과 `\r`이 그대로 남고 줄은 `\n`에서만 끝납니다. `input()`은 끝의 `\n` 하나만 떼므로 `\r\n` 입력에서는 `\r`이 남습니다. 런타임의 `py::sys::stdin()`도 같고, 몇 번을 불러도 같은 스트림이라 `readline()` 다음의 `for line in sys.stdin`은 남은 줄부터 읽습니다. `open()`으로 연 파일은 `newline=`에 따라 나눕니다(없으면 모든 줄바꿈이 `\n`). 표 `STDIN`과 `FILE_LINES`를 CPython 3.14로 만들어 비교합니다.
- **`input()`**(issue #250): 런타임의 `py::input(prompt)`은 안내문을 표준 출력에 쓰고 비운 뒤 `py::sys::stdin()`과 같은 스트림에서 한 줄을 읽습니다. 끝의 `\n` 하나만 떼고, 읽을 것이 없으면 `EOFError: EOF when reading a line`을 냅니다. CPython처럼 표준 입력이 터미널이 아닐 때의 동작이고, 터미널의 줄 편집(`readline` 모듈)은 없습니다.
  - 프런트엔드는 내장 `input`이 `EOFError`를 낸다고 보므로, 잡지 않고 부르는 함수의 서명은 `Result`입니다. `input`의 이름이 나오는 줄은 IR `inputs`에 적고, 이 목록이 비어 있지 않은 프로그램의 프롬프트에만 `py::input`을 쓰라는 문단이 붙습니다. 모듈이나 그 이름을 감싼 함수, 람다, 클래스 본문, 컴프리헨션이 `input`을 묶으면(정의, 대입, import, 매개변수, `for`·`with`·`except`의 이름) 내장이 아니므로 적지 않고 `EOFError`도 세지 않습니다. 매개변수만은 무엇을 받는지 알 수 없으므로(`def ask(input=input)`) 적지 않되 예외는 내장처럼 셉니다. `int`, `float` 같은 다른 내장도 같습니다. Python 2와 3을 함께 지원하는 `input = raw_input`은 내장 그대로로 봅니다. 부분 변환의 core는 `py::input`을 쓸 수 없으므로 문단이 붙지 않습니다.
  - `sys.stdin`의 `readline()`과 `input()`은 그 줄까지만 읽습니다. 터미널에서 다음 줄은 앞 줄의 답을 본 뒤에 입력되기 때문입니다. `lines()`와 `read()`는 남은 것을 끝까지 읽으므로, 중간에 멈추거나 안에서 `input()`을 부르는 `for line in sys.stdin`은 `readline()`의 반복으로 쓰라고 프롬프트에 적습니다.
- **대소문자 표의 판**: `str.lower()`와 `upper()`는 그 Python이 가진 유니코드 표를, 변환된 코드는 Rust의 표를 씁니다. 두 표의 판이 다르면 그 사이에 더해진 글자에서 결과가 갈립니다. `"\ua7ce".lower()`는 Python 3.14.6에서 그대로이고, Rust 1.100.1의 `to_lowercase()`는 `"\ua7cf"`를 돌려줍니다(PR #417 리뷰).
- **stdin 디코딩**: 케이스는 `LC_ALL=C.UTF-8`로 돕니다. 이때 CPython의 `sys.stdin`은 `errors="surrogateescape"`라서 잘못된 UTF-8도 오류 없이 읽습니다. 런타임은 `UnicodeDecodeError`를 냅니다. `open()`으로 연 파일은 둘 다 엄격하게 읽어 같습니다.
- **`json`의 serde 경로**: `py::json::Value`를 거치는 `dumps`는 `NaN`/`Infinity`를 CPython처럼 씁니다. 하지만 serde로 직렬화하는 `dumps_value`(구조체를 그대로 쓸 때)는 NaN과 무한대를 `null`로 쓰고, 직렬화 오류도 `null`이 됩니다.
- **`argparse`의 `action="version"`**: 기본 도움말 문장("show program's version number and exit")이 없고, 기본값이 SUPPRESS가 아니어서 `--help` 출력과 `vars(args)`가 CPython과 다릅니다. `help=`를 직접 주면 도움말은 같습니다.
- **float의 음수 자릿수 `round(1234.5, -2)`**: 런타임에 없습니다(정수의 `round(1234, -2)`만 있습니다). 모델이 직접 써야 합니다.
- **`Path("foo.").suffix`**: 런타임은 3.12 규칙(`''`)을 따릅니다. 3.14는 `'.'`입니다.
- **`csv` 리더의 복사**: Python에서는 같은 리더 객체를 함께 쓰지만, Rust에서 리더를 `clone()`하면 스트림은 함께 쓰고 읽은 위치(`line_num`)는 따로 셉니다. 리더를 필드로 둔 클래스가 `Clone`을 받기 위한 것이라, 생성 코드는 리더를 복사하지 않아야 합니다.
- `math`, `itertools`, `functools`에는 런타임 래퍼가 없습니다. 모델이 Rust 표준 라이브러리로 씁니다. `re`는 모델이 `regex`로 쓰고, 런타임에는 MULTILINE이 아닌 `$`를 위한 도우미 `py::re::search`·`py::re::match_`(아래 issue #57)와 규칙이 쓰는 패턴 `py::pattern::Pattern`(아래 issue #182)만 있습니다.
- `re`(issue #50): `regex` 크레이트는 Python과 문법이 다르고, `$`는 끝 줄바꿈 앞에서 맞지 않습니다. 그래서 프런트엔드가 `re.compile`, `search`, `match`, `fullmatch`, `findall`, `finditer`, `split`, `sub`, `subn`의 패턴을 보고, 다음은 v1 밖으로 표시해 모델 호출 전에 멈춥니다.
  - 보는 자리: 함수·메서드 본문, 모듈 최상위 문장과 상수, main 가드에 더해, 정의할 때 한 번 도는 코드도 봅니다(issue #62). 메서드 밖 클래스 본문, 함수·람다의 기본값, 데코레이터, 클래스의 기반 클래스·키워드입니다. 모듈마다 한 번 훑어 찾습니다.
  - 기본값, 매개변수 주석, 데코레이터, 기반 클래스는 그 함수나 클래스 안이 아니라 둘러싼 코드에서 돕니다. 그래서 그 안의 이름도 둘러싼 범위에서 찾습니다. 클래스 본문의 `def m(self, ok=re.search(P, s))`에서 `P`는 같은 이름의 모듈 상수가 있어도 클래스 속성 `P`입니다.
  - 실행 중 정해지는 패턴(인자, 파일 내용, 매개변수)과 실행 중 정해지는 flags. 패턴은 다음만 고정된 것으로 봅니다.
    - 문자열 리터럴, `+`, 모듈에서 한 번만 묶은 상수, `re.escape(...)` 부분(f-string 안 포함)
    - 고정된 문자열에 고정된 인자로 부른 str 메서드(`replace`, `join`(리스트·튜플 리터럴), `format`, `upper`/`lower`, `strip` 계열 등)와 `%`, 고정 값만 넣은 f-string(issue #59). 프런트엔드가 CPython으로 값을 직접 계산해 그 값을 검사합니다. 결과가 10만 자를 넘거나 경우가 64개를 넘으면 계산하지 않고 멈춥니다. 결과 길이는 만들기 전에 상한으로 봅니다(PR #61 리뷰). `join`은 항목 길이 합과 구분자 길이 x (개수-1), `format`·`%`는 템플릿 길이에 필드 수 x (가장 긴 인자의 `ascii()` 길이 + 템플릿의 가장 큰 숫자), 채우기(`ljust`, `center`, `zfill` 등)는 폭, `upper` 계열은 3배, `+`와 f-string은 길이 합입니다. 속성을 읽는 필드(`{0.__doc__}`)와 폭을 인자로 받는 필드(`{:{}}`)는 상한을 모르므로 계산하지 않습니다. 한 번 실행에서 계산하는 문자열 전체도 800만 자까지입니다. 그래서 작은 소스(`"".join([A] * 10000)`, A는 10만 자)가 메모리를 크게 잡지 않습니다.
    - 모듈 최상위 함수의 매개변수(issue #59): 그 함수를 쓰는 곳이 모두 같은 모듈 안의 호출이고, 호출마다 그 자리에 고정 패턴을 넘기거나 고정 기본값을 둘 때. 값마다 따로 검사합니다. 함수를 값으로 쓰거나(`f = rule`), 데코레이터가 있거나, 다른 모듈이 그 이름을 가져오거나, 함수 안에서 매개변수를 다시 묶거나, `*args`/`**kwargs`로 부르면 실행 중 정해지는 패턴으로 멈춥니다.
  - 고정된 패턴 중 앞보기·뒤보기, 역참조, 조건 그룹, 원자 그룹, 소유 반복이 있는 것(`regex`에 없음)
  - Python이 거절하는 패턴(`(?<n>x)` 등). `regex`는 받아들일 수 있어서, 원본에서 오류인 패턴이 변환본에서 동작하게 됩니다.
  - MULTILINE이 아닌 `$` 중 같은 결과로 옮길 수 없는 것. Python의 `$`는 문자열 끝과 끝 줄바꿈 하나 앞에서 맞고, Rust `regex`의 `\z`는 문자열 끝에서만 맞습니다.
    - Rust `regex`는 `\Z`를 거절합니다. 변환된 코드는 Python의 `\Z`(문자열 끝)를 `\z`로 써야 합니다.
    - `re.fullmatch`의 `$`는 그 뒤에 패턴이 더 없으면(맨 끝이거나, 맨 끝 그룹·선택지의 끝) 멈추지 않습니다. 전체 일치는 문자열 끝에서만 끝나므로 그 `$`는 `\z`와 같습니다. 변환된 코드는 `\z`로 씁니다. `$` 뒤에 패턴이 이어지거나(`a$\n`) 반복 안에 있으면(`(a$)+`) 멈춥니다.
    - `re.search`·`re.match`(issue #57): 뒤에 패턴이 더 없는 `$`가 아래 A·B·C(`re.escape` 부분이 있으면 D도) 중 하나에 맞으면 멈추지 않습니다. 변환된 코드는 그 `$`를 `\z`로 쓰고 런타임의 `py::re::search(&re, text)`·`py::re::match_(&re, text)`로 부릅니다. 도우미는 패턴을 문자열 전체에 한 번, 끝 줄바꿈 하나를 뗀 문자열에 한 번 돌리고, 더 앞에서 시작하는 일치를 고릅니다. 시작이 같으면 전체 문자열 쪽을 고릅니다. 네 규칙 모두 일치 여부와 span, 그룹 span까지 Python과 같습니다.
      - A: `$`가 어느 단계의 선택지(`|`) 안에도 없고, `$` 앞 패턴이 마지막으로 먹는 글자가 줄바꿈일 수 없을 때. 비어 있을 수 있는 요소는 건너뛰고 봅니다(`^(\w+)\s+(\w+)$`, `^[^=]+=.*$`, `^\d+(\.\d+)?$`). 그 결과는 끝 줄바꿈을 뗀 문자열의 일치입니다.
      - B: `$` 바로 앞이 줄바꿈에 맞는 한 글자의 욕심 많은 무한 반복일 때(`\s*$`, `\s+$`, `[^:]*$`, DOTALL의 `.*$`). 선택지 안에 있어도 됩니다(`x|^cmd\s*$`). 그 결과는 전체 문자열의 일치입니다.
      - C: `$`가 그룹의 마지막 선택지 하나이고, 그보다 앞 선택지에 줄바꿈에 맞는 한 글자가 있을 때(`^(?:go|make)(?:\s|$)`). 그 결과는 전체 문자열의 일치입니다.
      - 멈추는 반례: 제한된 반복(`\s?$`), 지연 반복(`\s*?$`), `$`가 앞 선택지인 것(`(?:$|\s)`), 선택지 안의 A(`(?:a|b$)`, `.+(?:\b|$)`. 앞 선택을 거친 경로가 끝 줄바꿈 앞에서 먼저 끝날 수 있음), 같은 패턴의 `\Z`(도우미가 줄바꿈을 뗀 문자열에서 돌리면 그 앞에서도 맞음)
      - `re.escape(...)` 부분(PR #61 리뷰): 실제 값은 줄바꿈으로 끝나거나 비어 있을 수 있으므로, A에서 그 자리는 줄바꿈일 수 있는 글자로 봅니다. 그래서 `$` 앞 마지막 글자 후보가 그 부분이면 A로는 통과하지 않고, 다음 D일 때만 통과합니다.
      - D: 패턴에 `|`가 없고, 모든 요소가 폭이 정해진 것(한 글자, 위치 단언, 그 묶음, `{n}` 반복)이라 경로 선택이 없을 때(`re.escape(x) + "$"`, `^{re.escape(x)}$`, `^\d{2}{re.escape(x)}$`). 한 시작에서 끝나는 자리가 하나뿐이라 전체 문자열과 끝 줄바꿈을 뗀 문자열의 일치가 같은 시작을 가질 수 없고, 더 앞의 시작이 Python의 일치입니다. 선택지나 지연·가변 반복이 함께 있으면 멈춥니다. 예: `^(?:{re.escape(a)}|{re.escape(b)})$`는 a=`x`, b=`x\n`, 텍스트 `x\n`에서 Python이 `(0, 1)`, 도우미가 `(0, 2)`입니다. `|`가 있으면 D도 쓰지 않습니다. 파서가 `(?:{re.escape(a)}|\n)`을 한 글자 클래스로 바꾸고 공통 앞부분을 묶어, 실제 값의 길이 차이를 감추기 때문입니다.
      - `re.compile`로 만든 패턴은 쓰이는 곳을 모두 찾을 수 있을 때만 통과합니다. `re.compile(p).search(s)`처럼 바로 부르거나, 한 번만 묶은 이름(다른 모듈이 가져오지 않는 모듈 상수, 또는 안쪽 함수가 읽지 않는 지역 변수)을 `NAME.search(s)`·`NAME.match(s)`·`NAME.fullmatch(s)`로만 쓸 때입니다. `.sub`·`.split`·`.findall`·`.finditer`로도 쓰면 아래 "규칙이 쓰는 패턴"으로 넘어갑니다. `pos`·`endpos` 인자, 리스트·튜플·반환값에 넣는 것처럼 쓰임을 따라갈 수 없으면 멈춥니다.
      - 클래스 속성으로 둔 패턴(`LINE = re.compile(...)`, issue #62)은 프로그램에서 그 이름의 속성을 읽는 곳을 모두 쓰임으로 봅니다. `self.LINE`, `Parser.LINE`, `p.LINE`처럼 받는 쪽이 무엇이든 셉니다. 다른 클래스의 같은 이름 속성은 쓰임을 늘릴 뿐이라 판정을 보수적으로 만듭니다. 클래스 본문 안에서 이름으로 읽는 `LINE`도 쓰임입니다. 다음 경우에는 따라가지 않고 멈춥니다.
        - 다른 모듈이 `.LINE`을 읽거나 `LINE`이라는 이름을 가져올 때
        - 어디서든 `.LINE`에 대입하거나 지울 때
        - 어느 모듈이든 `"LINE"`을 문자열로 쓸 때(`getattr(p, "LINE")`)
        - 이름이 실행 중 정해지는 `getattr`·`setattr`·`delattr`, `vars(...)`, `__dict__`를 쓸 때
      - 프런트엔드는 도우미가 필요한 호출의 줄을 IR `regex_helper_calls`에 적습니다. 그 줄을 담은 함수의 프롬프트에 도우미를 쓰라는 문장이 붙고, 응답 검사는 그 함수의 답이 `py::re::search`나 `py::re::match_`를 부르지 않으면 다시 묻습니다.
        - 기본값과 데코레이터의 줄은 그 함수의 자리에 들어갑니다.
        - 클래스 전체를 원본으로 받는 생성자 자리(필드 초기값으로 만드는 `new`, dataclass가 만든 `__init__`)는 메서드 밖 클래스 본문의 줄만 봅니다(issue #62). 메서드의 줄은 그 메서드 자리의 것입니다.
        - 리터럴이 아닌 클래스 속성이 있는 클래스는 뼈대가 옮기지 못하므로(위 "클래스 속성") 그 클래스의 자리는 없습니다.
      - 검증: 런타임 표(`runtime_py/expected.rs`의 `REGEX_DOLLAR`, 패턴 17개 x 텍스트 30개 x search·match)를 CPython 3.14.9로 만들고, 3.12.3에서도 바이트까지 같음을 확인했습니다. 프런트엔드 규칙은 무작위 패턴과 텍스트로 Python과 도우미 방식(Python 엔진으로 흉내)을 비교해 두 버전에서 차이가 없었습니다. `re.escape` 부분은 줄바꿈으로 끝나거나 빈 값을 넣어 따로 비교했습니다(시드 3개, 버전마다 약 31만 회, 차이 0건).
    - 규칙이 쓰는 패턴(issue #182): 도우미로 같게 할 수 없는 `$`(위의 반례, `sub`·`subn`·`split`·`findall`·`finditer`)와 도우미의 규칙에 맞지 않는 `re.compile`은 프런트엔드가 번역하고, 규칙이 `pub static LINE_RE: py::pattern::Pattern`으로 씁니다. 모델은 그 메서드(`search`, `match_`, `fullmatch`, `finditer`, `findall`, `findall_groups`, `split`, `sub`, `subn`, `sub_with`)를 부르기만 합니다. 모듈 상수는 그 이름(다른 모듈도 가져옵니다), 클래스 속성은 `PARSER_ITEM`, 지역 변수와 바로 쓴 호출은 줄 번호가 든 이름(`REGEX_LINE_22`)입니다. 그 패턴을 쓰는 자리의 프롬프트에 이름을 적습니다.
      - 번역: 런타임은 패턴을 돌리기 전에 텍스트의 줄바꿈을 끝의 하나만 남기고 모두 NUL로 바꿉니다. 그러면 `(?m:$)`가 Python의 `$`와 같은 두 자리에서 맞습니다(`re.sub("$", "X", "a\n")`은 `'aX\nX'`). 줄바꿈에 맞는 글자 묶음은 NUL에도 맞게 씁니다. 끝 줄바꿈을 NUL로 바꾸고 `regex`의 줄 끝 글자를 NUL로 정하는 방법은 쓰지 않습니다. `regex-automata` 0.4.19의 역방향 검색이 그 설정에서도 `\n`을 줄 끝으로 보아, 무작위 비교에서 다른 결과가 나왔기 때문입니다. `\w`, `\d`, `\s`, `.`와 IGNORECASE의 짝 글자는 CPython이 읽은 대로 풀어 써서, 이 패턴에서는 아래 "남는 차이"가 없습니다. 위치는 Python처럼 코드 포인트로 셉니다.
      - 번역할 수 없으면 `$ without MULTILINE, with a group in a repeat`처럼 이유를 붙여 멈춥니다: 반복 안의 그룹(`(?:(\w)-)*$`), 비어 있을 수 있는 것의 반복, `\B`, MULTILINE의 `^`·`$`와 섞인 것, 빈 일치를 긴 일치보다 먼저 시도하는 패턴의 `sub`·`split`·`findall`·`finditer`(`a??$`), 앞보기 등 `regex`에 없는 것, `re.escape` 부분이 있는 것.
      - 실행 중에 "outside rustport v1"로 멈추는 것: NUL이 든 텍스트, `\b`가 있는 패턴에서 유니코드의 `\w`와 `str.isalnum`이 다르게 보는 글자(결합 문자, `½` 등)가 든 텍스트, `split`이 `None`을 담는 결과, 런타임이 읽지 못하는 `sub` 틀의 이스케이프.
      - 한계: 응답 검사는 모델이 이 static을 실제로 썼는지 보지 않습니다. 같은 패턴을 `regex`로 다시 쓴 답은 케이스가 잡아야 합니다.
      - 검증: 런타임 표(`REGEX_CARRIED`, 패턴 16개 x 텍스트 26개, 메서드 모두)를 CPython 3.14로 만들었습니다.
  - 모듈 상수 이름으로 쓴 패턴은 모듈 전체에서 그 이름을 묶는 곳이 하나이고(최상위 안쪽 블록과 `global`로 다시 묶는 함수 포함), 호출 자리에서 그 이름이 지역 변수·매개변수·클로저 변수·컴프리헨션 변수가 아닐 때만(`symtable`) 고정 패턴으로 봅니다. 그 밖은 실행 중 정해지는 패턴으로 멈춥니다.
  - 남는 차이(멈추지 않음): `\w`, `\s`, `\b`가 드문 문자에서 다릅니다(Python의 `\s`는 `\x1c`~`\x1f`를 포함하고, `\w`는 `①` 같은 숫자 문자를 포함하며 결합 문자는 포함하지 않습니다). `\B`는 빈 문자열에서 CPython 3.14만 맞고 3.12는 맞지 않습니다. 반복 안에서 빈 문자열에도 맞는 캡처 그룹의 span도 다릅니다(`$`와 관계없음, PR #61 리뷰). `re.search(r"(a?)+b", "aab")`의 그룹 1은 Python이 `(2, 2)`, `regex`가 `(1, 2)`입니다. Python은 끝에서 빈 반복을 한 번 더 돌고 `regex`는 돌지 않기 때문입니다.
- **`math` 정의역 밖 값의 `ValueError` 문구는 Python 버전마다 다릅니다**(issue #27의 3번). 이 서버의 CPython 3.14.9와 3.12.3에서 확인했습니다.

  | 호출 | 3.14 | 3.12 |
  |---|---|---|
  | `sin`·`cos`·`tan`의 무한대 | `expected a finite input, got inf` | `math domain error` |
  | `sqrt(-1.0)` | `expected a nonnegative input, got -1.0` | `math domain error` |
  | `log(0.0)`, `log10(-2.0)` | `expected a positive input, got 0.0` | `math domain error` |
  | `acos(2.0)`, `asin(-2.0)` | `expected a number in range from -1 up to 1, got 2.0` | `math domain error` |

  - 두 버전에서 같은 것: `pow(0.0, -1.0)`은 `math domain error`, `exp(1000.0)`은 `OverflowError: math range error`, NaN은 오류 없이 `nan`입니다.
  - Rust `f64` 연산은 오류 없이 `NaN`이나 무한대를 돌려줍니다. 그래서 원본이 이 오류를 잡아 문구를 출력하면, 모델이 케이스에서 본 버전의 문구로 직접 씁니다.
  - 기대 출력은 `record`를 돌린 `python3`의 문구입니다. `record`와 `compare`가 같은 버전을 써야 맞습니다. 다른 버전으로 `record --check`를 하면 이 줄이 다릅니다.
  - 런타임 래퍼를 두지 않은 이유:
    - 함수마다 문구가 다르고, 버전마다도 다릅니다.
    - 변환된 프로그램은 Python 없이 돌기 때문에, 버전을 크레이트에 상수로 넣어야 합니다.
    - 그런데 그 상수가 `record` 때의 버전과 같다는 보장이 없습니다.

## v1 지원 범위

Cassandra의 보지 않은 샘플은 이 범위 안에서 만듭니다.

### 표준 모듈

| 모듈 | 지원 | 비고 |
|---|---|---|
| `argparse` | 위 부분집합(하위 명령 `add_subparsers` 포함) | 런타임 `py::argparse` |
| `sys` | `argv`, `exit`, `stdin`, `stdout`, `stderr` | 런타임 `py::sys` |
| `json` | `dumps`, `dump`, `loads`, `load` | 런타임 `py::json` |
| `csv` | `reader`, `writer`, `DictReader`, `DictWriter` (`excel` 방언) | 런타임 `py::csv` |
| `pathlib` | `Path`와 읽기·쓰기, 이름 연산 | 런타임 `py::Path` |
| `collections` | `Counter`, `defaultdict`, `OrderedDict` | 런타임 `py::Counter`, `py::DefaultDict`, `IndexMap` |
| `dataclasses` | `@dataclass`, `field(default_factory=...)`, `field(init=False)`, `__post_init__` | 생성된 생성자는 규칙이 씀(`__post_init__`이 있으면 모델) |
| `enum` | `Enum`, `IntEnum`, `StrEnum`, `auto()` | 규칙이 `enum`으로 |
| `typing`, `collections.abc` | 타입 힌트(`Optional`, `Literal`, `TextIO`, `Callable`, `Iterable`, `Sequence`, `Mapping`, `TypeVar`, `Generic` 등) | |
| `math` | 일부 | 모델이 Rust `f64` 연산으로 씀 |
| `re` | 일부 | 모델이 `regex`로 씀. MULTILINE이 아닌 `$`는 `py::re`나 규칙이 쓴 `py::pattern::Pattern` |
| `os` | `mkdir`, `makedirs`, `getcwd` | 런타임 `py::folders`, `py::ospath`. 나머지는 `unsupported`에 남음 |
| `os.path` | `exists`, `isfile`, `isdir`, `getsize`, `join`, `split`, `dirname`, `basename`, `splitext`, `normpath`, `abspath` | 런타임 `py::ospath`. 나머지는 `unsupported`에 남음 |
| `time` | `sleep` | 런타임 `py::time`. 나머지(`time.time` 등)는 `unsupported`에 남음 |
| `itertools`, `functools` | 일부 | 모델이 Rust 반복자로 씀 |
| `__future__` | `annotations` | |

위에 없는 표준 모듈(`datetime`, `random`, `subprocess`, 네트워크 등)과 서드파티 패키지를 불러오면 `unsupported`에 남습니다. 실행되는 코드가 그 이름을 쓰면 `convert`는 모델을 부르지 않고 멈춥니다(바로 아래). 계산만 하는 이름 몇 가지는 알림만 남기고 변환합니다([목록](#계산만-하는-이름은-알림만-남깁니다)).

#### 변환한 프로그램에 없는 것을 쓰면 멈춥니다

issue #271의 규칙입니다. 전에는 알림만 남기고 모델을 불렀습니다. 그래서 케이스가 그 부분을 지나지 않으면 "변환 완료"만 보였습니다.

| 실행되는 코드가 쓰는 것 | 예 | 할 수 있는 일 |
|---|---|---|
| 현재 시각, 난수 | `datetime.now`, `date.today`, `time.time`, `random`, `uuid`, `secrets` | 값을 명령줄 인자나 입력 파일로 받게 바꿉니다. 실행마다 결과가 다른 프로그램은 케이스로 비교할 수도 없습니다. |
| 환경과 시스템 정보 | `os.environ`, `os.listdir`, `os.sep`, `platform`, `getpass` | 명령줄 인자나 표준 입력으로 받게 바꿉니다(파일 이름의 목록도). |
| 다른 프로그램, 네트워크, 데이터베이스, 화면, 스레드 | `subprocess`, `socket`, `urllib`, `sqlite3`, `tkinter`, `threading`, `asyncio` | 바꿔 쓸 것이 없습니다. 그 부분을 Python에 두고 계산하는 함수만 옮깁니다([partial.md](partial.md)). |
| `from .. import *`로 받은 `os`, `time`의 함수 | `from common import *` 뒤의 `os.path.exists(..)`, `from time import *` | 런타임에 있는 함수입니다. 쓰는 파일에서 직접 `import os`, `import time`으로 받습니다. |
| 계산을 돕는 표준 모듈 | `copy`, `textwrap`, `statistics`, `decimal`, `hashlib`, `logging`, `datetime.datetime` | 쓰는 함수를 프로젝트 안에 직접 쓰거나, 그 부분만 Python에 둡니다. |
| 외부 패키지 | `click`, `requests`, `yaml` | 위와 같습니다. 없어도 도는 선택 패키지(`try: import yaml`, `except ImportError:`)면 그것을 쓰는 갈래를 지우고 변환합니다. 프로젝트의 모듈인데 패키지로 나오면 그 파일이 `src` 폴더 안에 있는지 확인합니다. |
| 찾지 못한 프로젝트 모듈 | `from .store import total`인데 `store.py`가 없음, `src` 옆에 있는 `shop/` | `src`가 프로그램을 실행하는 폴더인지 확인하고, 빠진 파일을 넣습니다. |
| 실행 중에 만드는 코드 | `eval`, `exec`, `compile`, `__import__` | 읽을 값의 형식을 정해 직접 읽거나 `json.loads`를 씁니다. |
| 빠져도 컴파일 오류가 나지 않는 구문 | 프로젝트의 데코레이터(`@timed`), 기반 클래스 둘 이상, `metaclass=`, `__getattr__` | 데코레이터가 하던 일을 함수 안에서 부르고, 기반 클래스를 하나로 줄입니다. |
| 표준 모듈과 내장 함수의 이름에 다른 값을 넣거나 지우는 것(issue #229) | `builtins.print = log`, `json.dumps = dump`, `setattr(json, "dumps", dump)`, `del os.environ`, `j = json` 뒤의 `j.dumps = dump` | 변환된 프로그램은 늘 런타임의 것을 부릅니다. 새 함수를 그 이름으로 직접 부릅니다. `sys.path`와 `sys.dont_write_bytecode`는 Rust에서 할 일이 없어 멈추지 않습니다. |
| `defaultdict`가 부르는 함수가 예외를 내는 것(issue #237) | `defaultdict(make)`, `defaultdict(partial(make, 1))`이고 `make`에 `raise`가 있음, `defaultdict(Row)`이고 `Row`의 `__init__`에 `raise`가 있음 | 런타임의 `DefaultDict`는 없는 키를 읽을 때 예외를 낼 수 없습니다. `if key not in table:`에서 함수를 직접 부릅니다. |
| `sys.stdout`, `sys.stderr`, `sys.stdin`에 다른 값을 넣는 것 | `sys.stdout = io.StringIO()`, `setattr(sys, "stdout", f)`, `s = sys` 뒤의 `s.stdout = f`(issue #315) | 런타임의 `print`는 늘 실제 표준 출력에 씁니다. 스트림을 함수의 인자로 넘기고 `print(.., file=out)`으로 씁니다. 인코딩만 정하는 줄(`sys.stdout = open(sys.stdout.fileno(), "w", encoding="utf-8")`)에서도 멈춥니다. 변환된 프로그램은 늘 UTF-8로 쓰므로 그 줄은 지우면 됩니다. |

- 이름마다 한 줄로 알려 줍니다. `datetime.datetime.now: main.py:12, main.py:40, store.py:3 외 2곳`처럼 처음 세 곳과 남은 수를 적고, 종류마다 이유를 한 번 적습니다. 보고서 `outside_uses`에는 `kind`, `name`, 모든 자리(`places`)가 있습니다.
- 모듈이 아니라 쓰는 이름을 봅니다. `import random`이 있어도 실행되는 코드가 쓰지 않으면 멈추지 않습니다. 타입 힌트에만 쓴 이름과 `if TYPE_CHECKING:` 안의 import도 세지 않습니다. `string`의 상수(`string.digits` 등)와 `abc`의 `ABC`, `ABCMeta`, `abstractmethod`는 없어도 옮길 수 있어 멈추지 않습니다.
- 프로젝트의 모듈을 거쳐 받은 이름도 봅니다(`from common import *` 뒤의 `random.randint(..)`, `util.random.random()`). 쓰는 줄을 적습니다.
- 표에 있는 모듈(`math`, `re`, `itertools` 등)에서 런타임에 없는 이름을 쓰는 것은 여기서 보지 않습니다. `from math import *`도 전처럼 알림만 남깁니다. `os`, `os.path`, `time`은 아래 절의 규칙으로 봅니다.
- 실행되는 코드는 진입 파일에서 시작해 이름을 따라갑니다. 진입 파일은 `sample.toml`의 `[original] run`에 있는 파일이고, 없으면 `if __name__ == "__main__":`이 있는 유일한 파일입니다. 어느 쪽도 아니면 모든 파일을 진입 파일로 봅니다.
  - 진입 파일과 거기서 import하는 모듈의 최상위 코드, 그 코드가 이름을 쓰는 함수와 클래스, 이름을 쓰는 클래스의 메서드 가운데 이름이 나오는 것을 셉니다. 타입이 아니라 이름을 따라가므로 실제보다 많이 셀 수 있습니다(`x.close()`는 이름이 나온 모든 클래스의 `close`를 셉니다). `import pkg.util` 뒤의 `pkg.util.go()`는 그 모듈의 `go`를 셉니다. 모듈을 값으로 쓰면(`m = util`, `run(util)`) 그 모듈의 모든 함수를 셉니다.
  - 계산한 이름으로 읽는 코드(`getattr(self, "do_" + word)`, `globals()`, `eval`)가 있으면 불러온 모듈의 모든 함수를 셉니다.
- 아무도 부르지 않는 코드에만 있으면 전처럼 알림으로만 남습니다.
- `--skeleton-only`는 멈추지 않고 뼈대를 쓰며, 같은 줄을 `notes`에 남깁니다. 일부만 옮기는 변환(`--partial`)에는 이 규칙이 없습니다.

##### 계산만 하는 이름은 알림만 남깁니다

아래 이름은 바깥을 건드리지 않고 모델이 Rust로 직접 쓸 수 있어서 멈추지 않습니다. `import`한 줄이 `unsupported`에 알림으로 남습니다. 런타임에 대신하는 함수는 없으므로 결과는 케이스로 확인해야 합니다. 이 모듈들의 다른 이름은 전처럼 멈춥니다.

| 모듈 | 이름 |
|---|---|
| `heapq` | `heapify`, `heappush`, `heappop`, `heappushpop`, `heapreplace`, `merge`, `nlargest`, `nsmallest` |
| `bisect` | `bisect`, `bisect_left`, `bisect_right`, `insort`, `insort_left`, `insort_right` |
| `operator` | 연산자 함수(`add`, `truediv`, `eq`, `not_`, `getitem` 등), `itemgetter`, `attrgetter` |
| `io` | `StringIO` |
| `datetime` | `timedelta`, `date`(`today`와 `fromtimestamp` 제외) |

- 첫 인자를 바꾸는 함수(`heappush`, `heappop`, `insort` 등)는 `h.append(x)`처럼 그 인자를 바꾸는 것으로 봅니다. 그래서 `def push(h, x): heapq.heappush(h, x)`의 `h`는 `&mut`로 받습니다. 프로젝트의 다른 모듈을 거쳐 부른 것(`util.heapq.heappush(h, x)`, `from util import heappush`)도 같습니다. 규칙이 그 호출을 알아보지 못하면 멈춥니다: 함수를 값으로 쓰는 것(`push = heapq.heappush`), `heappush(*pair)`.
- `operator.setitem`, `iadd`처럼 인자를 바꾸는 함수와 `methodcaller`(부르는 메서드가 받은 값을 바꿀 수 있음)는 멈춥니다. `attrgetter`는 제 이름으로 바로 부를 때만 됩니다.
- `date`는 부르거나(`date(2024, 1, 2)`, `date.fromisoformat(s)`) 타입으로 쓸 때(`isinstance(x, date)`, `list[date]`)만 됩니다. `D = date`처럼 값으로 쓰면 뒤에서 `D.today()`를 부를 수 있어 멈춥니다.
- 이 이름을 기반 클래스로 쓰면(`class Log(io.StringIO)`) 멈춥니다.
- `date(..)`, `date.fromisoformat(..)` 등은 `ValueError`를 낼 수 있는 호출로 봅니다(`date(2024, 1, 2)`처럼 올바른 날짜를 리터럴로 쓴 것 제외). `operator.indexOf`도 같습니다. `heappop`의 `IndexError`와 `operator.truediv`의 `ZeroDivisionError`는 `xs.pop()`, `a / b`와 같이 프로그램이 그 예외를 잡을 때만 셉니다. `heapq.nlargest(n, xs, key=f)`와 `bisect.insort(xs, x, key=f)`에 넘긴 `f`의 예외는 `sorted(xs, key=f)`처럼 그 자리에서 나는 것으로 봅니다.

#### `os.path`, `os.getcwd`, `time.sleep`

issue #256의 규칙입니다. 전에는 `import os`나 `import time`이 있으면 무엇을 쓰든 `unsupported`에 남았고, 런타임에 맞는 함수가 없었습니다.

- 프런트엔드가 이 함수를 쓰는 줄을 IR `system_calls`에 적고, 그 줄이 있는 자리의 프롬프트에 어느 런타임 함수를 부를지 적습니다. `import os.path`, `from os import path`, `from os.path import exists`, `from time import sleep as nap`처럼 어떤 이름으로 불러와도 같습니다. 매개변수나 지역 변수가 모듈과 이름이 같으면 세지 않습니다.
- `py::Path`와 달리 경로를 쓴 그대로 읽습니다. `pathlib`은 `""`를 `.`으로, `a//b/`를 `a/b`로 바꾸지만 `os.path.exists("")`는 거짓이고 `os.path.exists("파일/")`도 거짓입니다. `Path` 값은 `py::str(&p)`로 바꿔 넣습니다.
- 결과는 CPython 3.14로 만든 표와 비교합니다(`cpython_expected.py`): `/`, `.`, `a`로 만든 4글자까지의 모든 경로와 한글, 이모지, NUL이 든 경로, 없는 경로, 깨진 링크, 자기를 가리키는 링크, 끝의 `/`, `..`, 빈 문자열입니다.
- `getsize`는 `OSError`를, `sleep`은 `ValueError`(음수, NaN)와 `OverflowError`(너무 큰 수)를 냅니다. 그래서 이 함수를 부르는 함수는 `Result`를 돌려줍니다. `sleep`의 인자가 음수가 아닌 숫자 리터럴이거나 그런 값으로 한 번만 묶은 모듈 상수이면 오류가 없는 호출로 봅니다.
- `sleep`은 출력을 비우지 않습니다. Python도 비우지 않습니다. 원본의 `sys.stdout.flush()`와 `print(..., flush=True)`는 `py::time::stdout::flush()`입니다. 터미널에 쓸 때는 `\r`이 든 글도 Python처럼 바로 나옵니다(`print("\r10%", end="")` 뒤의 `sleep`).
- 아래는 전처럼 `import`한 줄에 `import of a standard module outside the v1 range (os.environ, os.sep)`으로 남습니다. 괄호 안은 그 `import`에서 온 것 가운데 런타임에 없는 쓰임입니다(다섯 개까지).
  - 표에 없는 이름, 모듈을 값으로 넘기는 것(`p = os.path`), 대입과 `del`, 다른 모듈이 그 이름을 가져가는 것
  - 문자열이 아닌 상수 인자(`exists(0)`, `isfile(b"x")`), 맞지 않는 키워드와 인자 수, 첫 인자가 `*`인 `join(*parts)`
  - `getsize`와 `sleep`을 값으로 쓰는 것. `sorted(names, key=os.path.getsize)`처럼 받은 함수를 부르는 것으로 아는 호출은 됩니다.
  - `__file__`이나 `sys.argv[0]`의 폴더로 만든 인자(`os.path.dirname of __file__`). 변환한 프로그램의 위치는 원본과 다르기 때문입니다. `os.path.basename(sys.argv[0])`은 됩니다.
- 작업 폴더가 없어졌거나 이름이 UTF-8이 아니면 `getcwd`와 `abspath`는 실행 중에 "outside rustport v1"로 멈춥니다. Python은 그런 이름을 서로게이트로 주는데 Rust `String`에는 담을 수 없습니다. 서로게이트가 든 문자열 상수는 전처럼 변환을 멈춥니다.
- `getcwd`나 `abspath`의 결과를 그대로 찍는 케이스는 `compare`에서 항상 다르다고 나옵니다. 원본과 변환한 프로그램이 서로 다른 임시 폴더에서 돌기 때문입니다([samples.md](samples.md)).

### v1에서 옮기지 못하는 파일 작업

런타임에 없는 파일 변경은 프런트엔드가 `unsupported`에 `file operation outside the v1 range (<이름>)`으로 남기고, `convert`는 모델을 부르지 않고 멈춥니다([convert.md](convert.md)). 모델은 `std::fs`를 쓸 수 없으니 이런 함수는 채워지지 않기 때문입니다.

| v1(런타임) | 범위 밖(모델 호출 전에 멈춤) |
|---|---|
| `open(p, "w")`, `"a"`, `"x"`, `Path.write_text`, `Path.mkdir(parents=, exist_ok=)`, `os.mkdir`, `os.makedirs` | `Path`의 `unlink`, `rmdir`, `rename`, `replace`, `touch`, `write_bytes`, `symlink_to`, `hardlink_to`, `chmod`, `lchmod` |
| | `os.remove`, `unlink`, `rename`, `renames`, `replace`, `rmdir`, `removedirs`, `truncate`, `symlink`, `link`, `chmod`, `utime` |
| | `shutil`의 `rmtree`, `copy`, `copy2`, `copyfile`, `copytree`, `copymode`, `copystat`, `move`, `chown`, `make_archive`, `unpack_archive`, `tempfile`의 모든 함수 |

`Path`의 메서드는 받는 값이 `Path`로 알려진 때만 셉니다. 힌트나 관찰로 타입이 `pathlib.Path`인 값, `Path(...)` 호출, `p / "x"`, 이런 값으로 만든 지역 변수입니다. 그래서 프로젝트 클래스의 `touch` 같은 메서드는 해당하지 않습니다. 타입을 모르는 값의 `unlink()`는 표시되지 않고 모델에게 갑니다. 그러면 모델은 `std::fs` 없이 옮기지 못하고, 그 함수는 실패로 보고됩니다.

### 문법

| 지원 | 범위 밖(`unsupported`에 남음) |
|---|---|
| 함수(위치, 기본값, 키워드 전용 매개변수), 람다, 클로저, 컴프리헨션, 제너레이터(`Vec`으로) | `async`/`await`, 스레드, 멀티프로세싱 |
| `if`/`for`/`while`/`try`/`except`/`finally`/`with`/`match` | `eval`, `exec`, `compile`, `globals`, `setattr` 같은 동적 실행과 동적 속성 |
| 클래스, `@dataclass`, `@property`, `@staticmethod`, `@classmethod`, 단일 상속(예외 클래스, 런타임 클래스) | 메타클래스, 다중 상속, 중첩 클래스, 함수 안의 클래스, `__getattr__`/`__slots__` 같은 동적 던더, 계산한 이름의 `getattr`, 몽키 패칭 |
| 프로젝트 예외 클래스와 표준 예외의 `raise`/`except` | `except*`, 잡히지 않은 예외의 traceback |
| 모듈 최상위 문장, `if __name__ == "__main__":` | 최상위 구조 분해 대입, `from x import *`, 같은 이름을 두 번 정한 함수나 클래스, 문장이 안에서 정했는데 함수나 main 가드도 쓰는 이름, 그런 이름과 그 사용 사이에 있으면서 함수도 읽는 상수(위 "상수") |
| `@functools.cache`, `@lru_cache`, `@total_ordering` | 그 밖의 데코레이터 |
| f-string, `%` 형식, `str.format` | `set` 순회 순서에 출력이 기대는 코드, 넘치는 `int`, 짝 없는 서러게이트가 든 문자열 |
