# Python 변환

Python 프로젝트의 `src/`를 Rust 크레이트로 옮기는 경로입니다. 전체 흐름, 옵션, 보고서, 격리는 TypeScript와 같으니 [convert.md](convert.md)를 먼저 보세요. 이 문서는 Python에서 다른 점과 v1이 지원하는 범위를 적습니다.

지금(2단계 PR 2A)은 뼈대까지입니다. `rustport convert <프로젝트> --out <폴더> --skeleton-only`가 규칙으로 뼈대를 만들고 `cargo check`로 확인합니다. 함수 본문을 모델이 채우는 것은 PR 2B부터이고, 그 전에는 `--skeleton-only` 없이 Python을 변환하면 사용법 오류(종료 코드 2)입니다.

```sh
target/debug/rustport convert samples/python/csvsum --out /tmp/csvsum-rs --skeleton-only --target-dir target/convert
```

## 단계

1. **타입 관찰** `frontends/python/observe.py`: 프로젝트가 샘플이면 `cases/`의 케이스마다 원본을 한 번씩 실행하면서, 함수마다 매개변수와 반환값, 프로젝트 클래스 인스턴스의 속성에 들어온 **타입 이름만** 기록합니다(`sys.setprofile`). 값은 기록하지 않습니다. 실행은 `compare`와 같은 격리(`exec::run`, Landlock, 깨끗한 환경 변수, 같은 작업 폴더와 `sys.argv[0]`)이고, 원본 실행에 더해 관찰기 폴더 읽기만 허용합니다. `expected/`와 `reference-rust/`는 읽지 않습니다. 값이 새지 않는지는 입력과 기대 결과에 넣은 표식 문자열이 기록과 중간 표현에 나오지 않는 시험(`tests/frontend_py.rs`)으로 확인합니다. 원소는 컬렉션마다 16개까지, 중첩은 4단계까지 봅니다.
2. **프런트엔드** `frontends/python/extract.py`: 표준 라이브러리 `ast`와 `symtable`만으로 `src/`를 읽어 중간 표현(`docs/ir.md`, `schema_version` 2)을 stdout으로 냅니다. 서드파티 타입 검사기는 쓰지 않습니다. 실행은 `python3 -I -B`이고 TypeScript 프런트엔드처럼 격리 안에서 부릅니다. 지원하지 않는 구문은 버리지 않고 위치와 함께 `unsupported`에 남깁니다.
3. **뼈대(규칙)** `src/skeleton/`: 아래 "뼈대 규칙".
4. **런타임** `src/skeleton/runtime_py/`: 생성 크레이트에 `src/py.rs`와 `src/py/{argparse,csv,json}.rs`로 그대로 복사하는 고정 파일입니다. 아래 "런타임".

입력 규칙은 TypeScript와 같습니다. 변환이 읽는 것은 `sample.toml`과 `<프로젝트>/src`뿐이고, 관찰 단계만 `cases/`의 입력(인자, stdin, 입력 파일)으로 원본을 실행합니다.

## 기준 Python

원본의 기준은 `record`와 `compare`가 실제로 부르는 `python3`(`PATH`에서 찾음)입니다. 보고서의 `frontend` 항목과 관찰 단계 출력에 그 버전이 남습니다. 판정에 쓰는 동작은 3.12와 3.14에서 같아야 하므로, `samples/python/csvsum`은 두 버전 모두 `record --check`를 통과합니다(CI도 3.12로 한 번 더 확인합니다). 런타임의 기대값은 서버의 python3(3.14.9)로 뽑았습니다.

## 타입을 정하는 순서

1. 타입 힌트
2. 케이스 실행 중 관찰한 타입. 힌트가 없거나 원소 타입이 빠진 힌트(`list`, `Counter`)를 채웁니다.
3. 둘 다 없으면 규칙이 시그니처를 정하지 않고 모델이 함수 전체를 씁니다(TypeScript의 제네릭 함수와 같은 경로). 이유는 보고서 `notes`와 함수별 `unmapped`에 남습니다.

힌트와 관찰이 어긋나면 힌트를 따르고 `notes`에 적습니다. 관찰한 유니언은 원소가 모두 힌트에 맞아야 맞는 것으로 봅니다(`None`과 `str`은 `str | None`에 맞음). 힌트가 가리키는 클래스를 상속한 프로젝트 클래스도 맞는 것으로 봅니다. 단, `float` 자리에 `int`와 `float`이 둘 다 관찰되면(`str()` 출력이 `3`과 `3.0`으로 갈림) 그 자리는 `py::Num`이 됩니다.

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
| `tuple[A, B]` | `(A, B)` |
| `tuple[T, ...]` | `Vec<T>` |
| `set[T]` | `IndexSet<T>` (Python의 `set` 순회 순서와 다를 수 있음. 순서에 출력이 기대는 코드는 범위 밖) |
| `Literal["a", "b"]` | `enum` (`as_str`, `parse`, `ALL`, `Display`, 코드 포인트 순서 비교) |
| 숫자, 문자열, `None`이 섞인 JSON형 값 (`dict[str, int \| float \| str \| None]`) | `py::Value` |
| `Counter[K]` | `py::Counter<K, V>` (`V`는 `i64`, `f64`, `py::Num`) |
| `defaultdict[K, V]` | `py::DefaultDict<K, V>` |
| `Callable[[A], R]` | 매개변수 `&dyn Fn(A) -> R`, 그 밖의 자리 `Rc<dyn Fn(A) -> R>` |
| `typing.TextIO` | `py::TextIO` |
| `csv.DictReader`, `csv.reader` | `py::csv::DictReader`, `py::csv::Reader` (읽으면 상태가 바뀌므로 매개변수는 `&mut`) |
| `csv.DictWriter`, `csv.writer` | `py::csv::DictWriter`, `py::csv::Writer` (`&mut`) |
| `argparse.Namespace`, `argparse.ArgumentParser` | `py::argparse::Namespace`, `py::argparse::ArgumentParser` |
| `pathlib.Path` | `py::Path` |
| `range` | `py::Range` |
| `@dataclass`, 일반 class | `struct` + `impl` |
| `Enum`, `IntEnum`, `StrEnum` | `Copy`인 `enum` (`name()`, 값을 알 수 있으면 `value()`) |
| `Exception`을 상속한 class | `message` 필드를 가진 `struct`, `Exception`의 변형 하나 |
| 힌트도 관찰도 없는 타입 | 규칙이 정하지 않음(모델이 시그니처까지 씀) |

## 뼈대 규칙

TypeScript 규칙([convert.md](convert.md)의 "뼈대 규칙")을 그대로 쓰고, 다음이 다릅니다.

- **모듈 이름**: `a/b.py`는 `src/a_b.rs`입니다. Rust나 뼈대가 쓰는 이름(`main`, `thrown`, `lib`, `std` 등)과 런타임·의존성 이름(`py`, `indexmap`, `serde`, `serde_json`, `regex`)에는 `_py`를 붙입니다(`main.py`는 `main_py`). 모듈 머리에는 `use crate::py;`가 들어갑니다.
- **메서드 이름**: snake_case로 옮기고, 앞의 `_`는 뗍니다. 던더 메서드는 `py_`를 붙입니다(`__str__`은 `py_str`, `__len__`은 `py_len`).
- **상수**: 정수 리터럴은 `i64`, 실수 리터럴은 `f64`인 `pub const`입니다. 그 밖의 상수는 TypeScript와 같이 값을 돌려주는 함수이고, 바뀌는 상수는 스레드 로컬입니다.
- **dataclass**: 생성된 `__init__`은 규칙이 씁니다. 필드마다 매개변수 하나를 소유한 값으로 받고, 기본값이 있는 필드는 `Option<T>`로 받아 `None`이면 기본값을 넣습니다(`stock: Option<i64>`이면 `stock.unwrap_or_else(|| 0)`). 기본값이 `None`인 `T | None` 필드는 `Option<T>` 그대로입니다. 규칙이 쓰는 기본값은 숫자, 문자열, `True`/`False`, `None`, `[]`/`list()`, `{}`/`dict()`, `set()`, `Counter()`와 `field(default_factory=list)` 같은 팩토리입니다. 그 밖의 기본값이 있으면 생성자는 모델이 씁니다.
- **일반 class**: `__init__`이 있으면 그것이 `new`이고 모델이 씁니다. 메서드는 `self`를 바꾸면 `&mut self`, 아니면 `&self`, `@staticmethod`와 `@classmethod`는 받는 값이 없습니다. `@property`는 `&self` 메서드입니다.
- **클래스 속성**: 리터럴 값(`currency = "EUR"`)은 연관 상수(`Shop::CURRENCY`)입니다. 다른 값을 가진 클래스 속성이 있으면 그 클래스를 옮기지 못합니다(이유는 `notes`).
- **런타임 클래스 상속**: `class CliParser(argparse.ArgumentParser)`처럼 런타임 타입을 상속한 클래스는 그 타입을 `base` 필드로 감싸고 `Deref`/`DerefMut`로 런타임 메서드를 그대로 쓰게 합니다. `new(base)`는 규칙이 씁니다. 다른 클래스 상속, 다중 상속, 메타클래스는 범위 밖입니다.
- **Enum**: 멤버는 선언 순서의 변형입니다. 값이 모두 리터럴이거나 `auto()`이면 `value()`가 있습니다(`Enum`의 `auto()`는 1부터, `StrEnum`의 `auto()`는 소문자 이름). JSON으로 쓸 수 있는 것은 `StrEnum`과 `IntEnum`뿐이므로 이 둘만 `serde::Serialize`(값으로)를 받습니다. 순서 비교는 만들지 않습니다(`IntEnum`은 `value()`로 비교).
- **예외**: `src/thrown.rs`의 `Exception`은 프로젝트 예외 클래스마다 변형 하나와, 표준 라이브러리 예외를 담는 `Error(py::PyErr)`입니다. `message()`는 `str(exc)`, `class_name()`은 `type(exc).__name__`이고, `is_instance("OSError")`는 클래스 사슬을 따라가므로 `except` 절이 원본과 같은 범위를 잡습니다(`FileNotFoundError`는 `OSError`에 잡히고, `NotFound(AppError)`는 `AppError`에 잡힘). 예외를 낼 수 있는 함수(본문의 `raise`, 예외를 내는 표준 함수 호출, 그런 함수를 부르는 함수. 근거는 중간 표현의 `throws_because`)는 `Result<T, Exception>`을 돌려줍니다. 잡히지 않은 예외의 traceback 재현은 범위 밖입니다.
- **시작**: `src/main.rs`의 `main`은 `sys.argv[0]`을 진입 파일 이름으로 정하고(`argparse`의 `prog`가 이것을 씀), 진입 파일이 불러오는 모듈의 최상위 문장(`module_init`)을 불러오는 순서대로 실행한 뒤, 진입 파일의 `if __name__ == "__main__":` 본문(`main_guard`, 새 자리 종류 `entry_point`)을 부르고 `py::sys::exit(0)`(stdout을 비우고 종료)으로 끝냅니다. 진입 파일은 `sample.toml`의 `[original] run`에서 `{src}/` 아래의 `.py` 인자로 정하고, 샘플이 아니면 `if __name__ == "__main__":`이 있는 유일한 모듈입니다.
- **파일 쓰기**: 함수가 파일을 써도 되는지(`writes_files`)는 쓰기 모드의 `open(..., "w")`(`w`, `a`, `x`, `+`), `.write_text(`, `.mkdir(`, `.unlink(`, `os.remove(`, `shutil.` 같은 호출로 판단합니다.

## 런타임 `src/py.rs`

Python과 Rust가 다르게 동작하는 곳을 모은 고정 파일입니다. 생성 코드는 이 동작이 필요할 때 직접 구현하지 않고 런타임을 부릅니다. `std::process::exit`은 런타임 안(`py::sys::exit`)에서만 씁니다.

- 수: `str()`/`repr()`의 float 표기(`1.0`, `1e+16`, `1e-05`), 형식 지정(`format`, f-string의 `:,.2f`, `%` 형식), `round`(은행가 반올림, 십진 정확성, 음수 자릿수), `//`와 `%`(부호, 0으로 나누기 `ZeroDivisionError`), `int()`/`float()` 파싱과 오류 문구
- 문자열: 길이, 인덱스, 슬라이스, `ljust`/`rjust`/`center`/`zfill`(코드 포인트 기준), `split`/`strip`/`splitlines`(Python의 공백과 줄바꿈 정의), `repr`의 따옴표와 이스케이프
- 정렬: `sorted`/`sort`/`min`/`max`의 `key`, `reverse=True`도 안정 정렬, `Counter.most_common`
- 출력과 종료: `print`(`sep`, `end`, `file=sys.stderr`), `sys.exit`(정수와 문자열, 종료 전 stdout 비움), `sys.argv`, `sys.stdin`
- 파일: `open`(`r`, `w`, `a`, `x`, `encoding`, `utf-8-sig`, `newline`)과 `pathlib.Path`(정규화, `name`, `suffix`, `stem`, `parent`, `read_text`, `write_text`), `OSError` 계열과 문구(`[Errno 2] No such file or directory: 'x'`, `exc.strerror`), UTF-8 디코딩 오류 문구(`'utf-8' codec can't decode byte 0xff in position 2: invalid start byte`)
- `json`: `dumps`/`dump`(기본 `ensure_ascii=True`, `indent`, `separators`, `sort_keys`, float은 `repr`, `NaN`/`Infinity`), `loads`/`load`와 `JSONDecodeError` 문구
- `csv`: `excel` 방언의 `reader`/`DictReader`(따옴표, 따옴표 안 줄바꿈, `line_num`, 짧은 행과 긴 행, 빈 줄, `csv.Error` 문구)와 `writer`/`DictWriter`
- `argparse` 부분집합: 위치 인자와 옵션, `nargs`(`?`, `*`, `+`, 숫자), `action`(`store`, `store_const`, `store_true`, `store_false`, `append`, `count`, `help`, `version`), `type`(`int`, `float`, `Path`, 프로그램의 함수와 `ArgumentTypeError`), `choices`, `default`, `required`, `metavar`, `dest`, 도움말의 `%(default)s` 등, `prog`/`description`/`epilog`/`usage`, `add_help=False`, 하위 클래스의 `error()` 재정의(`set_error_handler`). 긴 옵션 줄임, `--opt=value`, `-xVALUE`, 묶은 짧은 옵션, `--`, 음수 인자를 CPython 규칙대로 읽고, 사용법과 도움말(출력이 터미널이 아닐 때처럼 `COLUMNS` 또는 80열 기준 줄바꿈), 오류 문구, 종료 코드 2를 CPython과 같게 냅니다.
- `collections.Counter`, `collections.defaultdict`(`IndexMap` 기반, 넣은 순서 유지), `range`, JSON형 값 `py::Value`

`src/skeleton/runtime_py/tests.rs`가 위 항목마다 CPython의 실제 출력과 대조합니다. 대조값은 `src/skeleton/runtime_py/cpython_expected.py`가 서버 python3로 뽑아 `expected.rs`에 고정한 것이라, 시험과 CI는 Python 없이 돕니다. 입력을 바꾸면 스크립트를 다시 돌려 `expected.rs`를 새로 씁니다.

```sh
python3 -I src/skeleton/runtime_py/cpython_expected.py > src/skeleton/runtime_py/expected.rs
```

### 알려진 차이

- `int()`와 `float()`는 ASCII 숫자만 읽습니다. Python은 다른 문자 체계의 숫자(`'٣'`)도 읽습니다. 유니코드 표를 런타임에 넣지 않기로 했습니다.
- `int`는 `i64`입니다. 넘치는 정수, 64비트를 넘는 JSON 정수(런타임은 float으로 읽음)는 범위 밖입니다.
- 짝 없는 서로게이트(`"\ud800"`)는 Rust `char`가 될 수 없어 `json.loads`가 U+FFFD로 바꿉니다.
- `csv`는 `excel` 방언만 지원합니다(`delimiter`, `quotechar` 등을 바꾸는 방언, `QUOTE_*` 설정은 범위 밖).
- `argparse`의 하위 명령(`add_subparsers`), 인자 그룹과 상호 배타 그룹, `parse_known_args`, `formatter_class`, `fromfile_prefix_chars`는 범위 밖입니다.
- 메서드가 돌려준 객체를 거쳐 원본을 바꾸는 코드(`self.get(name).tags.append(tag)`)는 Python에서는 저장된 객체를 바꾸지만, 뼈대의 시그니처는 값을 돌려주므로(`fn get(&self, ..) -> Result<Item, Exception>`) 모델이 저장된 값을 직접 바꿔야 합니다. 케이스가 이런 차이를 잡습니다.
- `math`, `re`, `itertools`, `functools`에는 런타임 래퍼가 없습니다. 모델이 Rust 표준 라이브러리와 `regex`로 씁니다. `regex`는 되돌아보기와 역참조를 지원하지 않습니다.

## v1 지원 범위

Cassandra의 보지 않은 샘플은 이 범위 안에서 만듭니다.

### 표준 모듈

| 모듈 | 지원 | 비고 |
|---|---|---|
| `argparse` | 위 부분집합 | 런타임 `py::argparse` |
| `sys` | `argv`, `exit`, `stdin`, `stdout`, `stderr` | 런타임 `py::sys` |
| `json` | `dumps`, `dump`, `loads`, `load` | 런타임 `py::json` |
| `csv` | `reader`, `writer`, `DictReader`, `DictWriter` (`excel` 방언) | 런타임 `py::csv` |
| `pathlib` | `Path`와 읽기·쓰기, 이름 연산 | 런타임 `py::Path` |
| `collections` | `Counter`, `defaultdict` | 런타임 `py::Counter`, `py::DefaultDict` |
| `dataclasses` | `@dataclass`, `field(default_factory=...)` | 생성자는 규칙이 씀 |
| `enum` | `Enum`, `IntEnum`, `StrEnum`, `auto()` | 규칙이 `enum`으로 |
| `typing`, `collections.abc` | 타입 힌트(`Optional`, `Literal`, `TextIO`, `Callable`, `Iterable`, `Sequence`, `Mapping` 등) | |
| `math` | 일부 | 모델이 Rust `f64` 연산으로 씀 |
| `re` | 일부 | 모델이 `regex`로 씀 |
| `itertools`, `functools` | 일부 | 모델이 Rust 반복자로 씀 |
| `__future__` | `annotations` | |

위에 없는 표준 모듈(`datetime`, `random`, `os`, `subprocess`, 네트워크 등)과 서드파티 패키지를 불러오면 `unsupported`에 남습니다.

### 문법

| 지원 | 범위 밖(`unsupported`에 남음) |
|---|---|
| 함수(위치, 기본값, 키워드 전용 매개변수), 람다, 클로저, 컴프리헨션, 제너레이터(`Vec`으로) | `async`/`await`, 스레드, 멀티프로세싱 |
| `if`/`for`/`while`/`try`/`except`/`finally`/`with`/`match` | `eval`, `exec`, `compile`, `globals`, `setattr` 같은 동적 실행과 동적 속성 |
| 클래스, `@dataclass`, `@property`, `@staticmethod`, `@classmethod`, 단일 상속(예외 클래스, 런타임 클래스) | 메타클래스, 다중 상속, 중첩 클래스, 함수 안의 클래스, `__getattr__`/`__slots__` 같은 동적 던더, 계산한 이름의 `getattr`, 몽키 패칭 |
| 프로젝트 예외 클래스와 표준 예외의 `raise`/`except` | `except*`, 잡히지 않은 예외의 traceback |
| 모듈 최상위 문장, `if __name__ == "__main__":` | 최상위 구조 분해 대입, `from x import *` |
| `@functools.cache`, `@lru_cache`, `@total_ordering` | 그 밖의 데코레이터 |
| f-string, `%` 형식, `str.format` | `set` 순회 순서에 출력이 기대는 코드, 넘치는 `int` |
