# 부분 변환(5단계, 5A-py, 5A-py2, 5B)

프로젝트 전체가 아니라 사용자가 고른 함수만 Rust로 옮기고, 나머지 원본 코드가 그 Rust 함수를 부르게 하는 경로입니다. 웹 프레임워크, ORM, 입출력처럼 옮기기 어려운 바깥층은 원본에 두고, 시간이 많이 드는 계산 핵심만 옮기는 것이 목적입니다. 원칙은 전체 변환과 같이 "모르면 멈춤"입니다. 옮길 수 없는 함수는 이유와 함께 후보에서 빼고, 경계를 넘을 수 없는 값은 조용히 바꾸지 않고 원본 함수로 되돌립니다.

이 문서는 5A-py와 5A-py2(Python, 규칙이 쓰는 부분), 그리고 5B(모델이 core 본문을 채움)를 적습니다. 순서는 이렇습니다.

- **5A-py**: 모듈 수준 함수를 옮깁니다. 후보 추천, 경계 크레이트, 연결 코드, 비교를 다룹니다.
- **5A-py2**: 레코드(필드가 경계 타입인 dataclass·NamedTuple) 경계와, 레코드의 메서드(일반, `staticmethod`, `classmethod`, `property`)를 옮깁니다. 아래 "레코드와 메서드"에 적습니다.
- **5A-ts**: TypeScript의 경계입니다. napi-rs 네이티브 애드온과 Node의 프로파일러를 씁니다. [docs/partial-ts.md](partial-ts.md)에 적습니다.
- **5A-c**: C의 경계입니다. `extern "C"` 정적 라이브러리와 `-finstrument-functions` 프로파일을 쓰고, 후보는 안전 점수 순입니다. [docs/partial-c.md](partial-c.md)에 적습니다(소스 주석의 `docs/partial.md "C"`는 이 문서입니다).
- **5B**: `--skeleton-only` 없는 `convert --partial`에서 모델이 core 본문을 채웁니다. 아래 "모델이 core를 채움(5B)"에 적습니다. Python, TypeScript, C 프로젝트에서 되고, TypeScript와 C에서 다른 것은 각 문서의 같은 이름의 절에 적습니다.

```sh
target/debug/rustport suggest samples/python/dupfind                       # 후보 표와 rustport-suggest.json
target/debug/rustport convert samples/python/dupfind \
    --partial samples/python/dupfind/reference-partial/rustport-partial.toml \
    --skeleton-only --out /tmp/dupfind-partial --target-dir target/partial
cp samples/python/dupfind/reference-partial/core/src/textcore.rs /tmp/dupfind-partial/core/src/
target/debug/rustport compare samples/python/dupfind --partial /tmp/dupfind-partial --target-dir target/partial
```

## suggest

`rustport suggest <프로젝트> [--lang ts|python|c] [--out <파일>] [--json]`은 함수마다 옮길 수 있는지 판정하고, 옮길 수 있는 함수에 점수를 매겨 표와 `rustport-suggest.json`(기본은 작업 폴더)으로 냅니다. 프로젝트를 바꾸지 않고 모델도 부르지 않습니다.

**읽는 것**

- `frontends/python/partial_facts.py`: 표준 라이브러리 `ast`만으로 `src/`를 읽고, 함수마다 사실을 냅니다. 부르는 프로젝트 함수, 쓰는 외부 모듈과 내장 함수, 읽고 쓰는 모듈 상태, 제자리에서 바꾸는 매개변수, 클래스, async, 제너레이터, 중첩 정의, 반복문 깊이가 들어갑니다. 실행은 `python3 -I -B`이고 프런트엔드처럼 격리 안에서 부릅니다. 파일은 5000개, 파일 하나는 1 MiB까지 읽습니다. 속성 사슬은 바깥 노드에서 한 번만 읽으므로 시간은 소스 크기에 비례합니다.
- 전체 변환과 같은 프런트엔드(`extract.py`)와 뼈대 규칙: 범위 밖 구문과, 규칙이 정한 core 함수 시그니처를 얻습니다.
- 프로젝트가 샘플(`sample.toml`)이면 케이스를 두 번 더 돌립니다. 한 번은 `cProfile`(함수와 그 아래 호출에 쓴 시간, 호출 수)이고, 다른 한 번은 기록입니다(`frontends/python/partial_hooks.py`). 기록은 i64 밖 `int`가 오가는 함수를 찾고, 함수마다 처음 64번의 호출에서 인자를 호출 전후로 비교합니다. 인자 객체를 호출이 끝날 때 다시 써 보아 처음과 다르면(집합은 순서 없이) 그 호출이 인자를 제자리에서 바꾼 것입니다. 본문이 지역 이름을 다시 묶는 것(`ys = sorted(ys)`)은 호출한 쪽 객체가 아니므로 세지 않습니다. 한 실행에서 살펴보는 값은 400만 개까지입니다. 예를 들어 항목 n개짜리 리스트를 함수 n개에 넘기면 n×n개가 됩니다. 이 한도를 넘은 뒤의 호출은 보지 않고, 출력에 "일부만 확인"을 케이스 이름과 함께 적습니다(`partly_checked_cases`). 고른 함수는 `compare`의 기록이 호출마다 다시 확인합니다. 실행은 `compare`의 원본 실행과 같은 격리입니다. 같은 기록이 함수마다 모든 호출의 인자 타입도 bind가 변환하는 방식 그대로 적습니다(`types`: 정확한 타입, 컨테이너는 항목 타입의 종류, 6개까지의 튜플은 항목마다). 처음 64번만 보면 65번째에 `float`가 오는 함수를 잘못 빼기 때문입니다. 인자가 모두 스칼라나 `None`인 호출은 이미 적은 타입 조합이면 조회 한 번으로 끝납니다. 타입 기록은 따로 400만 개 한도를 씁니다. 적지 못한 호출(값이 너무 큼, 한도를 넘음, 서로 다른 조합 64개를 넘음)이 나오면 그 케이스에서 그 함수는 더 적지 않습니다(`written`이 `calls`보다 작음). 돌려준 값의 타입도 같은 방식으로 적습니다(`returns`, 따로 400만 개 한도). 함수마다 처음 64번의 호출에서는, 돌려준 값과 그 안에 인자에서 닿는 가변 객체(list, dict, set, frozen이 아닌 레코드)와 같은 객체가 있는지도 봅니다(`aliased`). 돌려준 값의 가변 객체를 먼저 모으고(돌려준 값은 대개 작습니다), 그런 객체가 있으면 호출 시작 때의 인자 객체를 걸으며 그중 하나를 만나는 즉시 멈춥니다. 돌려준 값에 가변 객체가 없으면 인자는 걷지 않습니다. 걷기 하나는 값 10만 개, 깊이 32까지이고 실행의 400만 개 한도도 씁니다. 둘 중 하나라도 끝까지 걷지 못한 호출이 있으면 그 함수는 확인하지 못한 것으로 적습니다(`alias_unchecked`, issue #96. 전에는 인자가 크면 확인 없이 지나갔습니다). 확인할 것이 없는 호출은 한도를 묻지 않습니다. 인자에 컨테이너(list, tuple, set, frozenset, dict)나 레코드가 없으면 확인을 열지 않고, 돌려준 값이 스칼라나 `None`이면 걷기 전에 확인을 끝냅니다(PR #97 리뷰: 정수를 받아 큰 리스트를 돌려주는 함수와, 한도가 바닥난 뒤 `int`를 돌려주는 함수가 빠졌습니다). 튜플, NamedTuple, frozen dataclass도 항목·필드가 모두 스칼라나 `None`이면 한 단계만 보고(항목 10만 개까지) 같이 끝냅니다(PR #97 2차 리뷰: 한도 뒤 `tuple[int, int]`와 frozen `Point`를 돌려주는 함수가 빠졌습니다). 호출이 끝날 때까지 붙잡아 두는 인자도 컨테이너와 레코드뿐입니다. 프로젝트 함수 사이의 실제 호출도 적습니다(`edges`: 부른 함수와 불린 함수. 열린 함수 목록은 스레드마다 따로 둡니다. 중첩 함수, 람다, 컴프리헨션 안의 호출은 바깥 함수의 호출로 셉니다. 제너레이터는 yield에서 빠지고, 다시 깨운 쪽 아래로 들어갑니다. 모듈 코드에서의 호출은 세지 않습니다. 20만 개를 넘으면 "일부만 확인"입니다). `partial_hooks.py`는 `dataclasses`를 import하지 않고 클래스의 `__dataclass_fields__`를 직접 읽습니다(`ClassVar`·`InitVar` 제외). 프로그램이 `dataclasses`를 쓰지 않으면 실행마다 약 13ms가 들던 것입니다.
- `[original] run`의 진입 스크립트(`src/` 안의 첫 `.py` 인자)와, 모듈마다 import될 때 프로그램을 실행하는 첫 줄(`if __name__ == "__main__":` 밖. 표현식 문장(`main()`, `sys.exit(..)`), 반복문, `with`, `raise`는 셉니다. 대입, `if`의 조건, `assert`는 프로젝트 함수·클래스를 부르거나 입출력·종료(`open`, `print`, `input`, `sys.exit`, `os.system`, `subprocess` 등, `.read()`·`.write()`·`.parse_args()` 같은 메서드)를 부를 때만 셉니다. `if`, `try`, `match` 안도 봅니다. import, 정의, 독스트링, 평범한 값, `logging.getLogger(__name__)`·`re.compile(..)`·`argparse.ArgumentParser()` 같은 부작용 없는 호출은 세지 않습니다)

**제외 이유**(JSON의 `code`)

- `io`(파일·출력·`sys`·`os` 등), `framework`(웹 프레임워크, ORM, 네트워크, `asyncio`, `pydantic`), `nondeterministic`(시각, 난수, 로캘, `id`, `hash`), `dynamic`(`eval`, `setattr` 등)
- `dynamic`(무엇을 부르는지 정할 수 없는 호출, PR #97 3차 리뷰): 매개변수나 지역 이름을 그 이름으로 부르는 호출(`out(k)`), 호출 결과·항목·람다를 부르는 호출(`fs[0](k)`, `make()(k)`), 아무것도 묶지 않은 이름의 호출, 메서드가 자기 객체에 담긴 것을 부르는 호출(`self.sink(k)`, 힌트 없는 필드의 `self.log.info(..)`)입니다. 본문에서 정의한 함수·클래스와 람다만 담은 지역 이름은 그 코드를 이 함수의 것으로 읽으므로 제외합니다. 클래스 메서드가 자기 클래스를 부르는 `cls(..)`는 그 클래스를 만드는 것으로 봅니다. 줄 번호와 부른 것을 5개까지 적습니다. 같은 리뷰에서 함께 고친 것: 매개변수의 기본값(`out=print`, `out=SINK`)은 그 함수가 쓰는 것으로 읽습니다. 함수 본문 안의 import(`import subprocess`, `from os import system`)는 모듈 수준 import처럼 읽습니다(전에는 지역 이름으로 보아 아무 사실도 남지 않았습니다). 프로젝트 함수를 값으로 넘기는 것(`map(emit, xs)`, `key=rank`)은 그 함수를 부르는 것으로 셉니다. 모듈 수준 이름이 builtin이나 프로젝트 함수를 담으면(`SINK = print`, `SINK = emit`) 그 이름을 읽는 것을 그것을 쓴 것으로 셉니다.
  - PR #97 4차 리뷰에서 더한 것(모두 효과를 모르는 쪽으로 닫습니다)
    - 모듈 수준 이름을 그 이름으로 부르는 호출(`HOOK(k)`, `MakeT()`, `EMIT2(k)`)도 `dynamic`입니다. 그 이름의 모듈 수준 값이 모두 프로젝트 함수나 builtin이거나, 그런 값을 담은 모듈 수준 이름일 때(`SINK = print`, `OUT = SINK`)만 제외합니다. 클래스(`MakeT = Tally`), 객체(`HOOK = Hook()`, 그 `__call__`), 람다, 호출 결과, 값 없이 묶인 이름은 모두 모르는 것으로 봅니다.
    - 인자를 부르는 builtin과 바깥 함수(`map`, `filter`, `iter(f, 끝)`, `sorted`·`min`·`max`의 `key`, `functools.reduce`, `itertools`의 `starmap`·`filterfalse`·`takewhile`·`dropwhile`·`groupby`·`accumulate`, `collections.defaultdict`, `heapq`·`bisect`의 `key`, 모든 객체의 `.sort(key=..)`, `re.sub`·`subn`의 `repl`(인자가 둘 이상인 `p.sub(repl, s)` 포함), `json`의 hook(`default`, `object_hook`, `parse_float` 등과 `cls`), `operator.call`)에 넘긴 값도 `dynamic`입니다. 이 함수들은 코드가 부르는 이름이 아니라 원래 이름으로 찾습니다(issue #108). import가 붙인 다른 이름(`from functools import reduce as fold`, 함수 본문의 import와 프로젝트 모듈을 거친 것 포함)과 그런 builtin을 담은 모듈 수준 이름(`APPLY = map`)을 따라갑니다. 한 이름을 둘 이상의 문장이 묶으면(`try: from itertools import imap`, `except ImportError: imap = map`) 어느 쪽이 돌았는지 알 수 없으므로 모두 봅니다(PR #130 리뷰, issue #106. 아래 "여러 번 묶은 이름"). 넘긴 값이 들어 있을 수 있는 `*`·`**` 인자(`map(*[self.emit, [k]])`, `sorted([k], **{"key": self.emit})`)는 안에 무엇이 있는지 보지 않고 모르는 것으로 봅니다. 리터럴이어도 같고, `map(f, *rows)`처럼 부를 값보다 뒤에 있는 `*`는 상관없습니다. 자기 객체(`map(self, ..)`, 그 `__call__`)와 그 속성(`map(self.emit, ..)`)도 포함합니다. 제외는 람다와 상수, 본문에서 정의한 함수·클래스, 프로젝트 함수와 그것을 담은 모듈 수준 이름, 프로젝트 클래스의 메서드(`Point.parse`)와 자기 클래스·기반 클래스의 메서드(`self.rank`. 이 둘은 그 메서드를 부르는 호출로 셉니다. `Base[int]`로 쓴 기반 클래스를 거쳐야만 닿는 메서드는 아래처럼 모르는 것으로 봅니다), builtin(`str`, `str.lower`), 그리고 소스가 builtin 값이라고 말하는 값(`str`로 힌트한 매개변수를 `repl`로 넘김. 부르면 효과 없이 `TypeError`가 납니다)뿐입니다. 매개변수와 지역 이름, 클래스, 바깥 모듈의 값, 호출 결과(`operator.itemgetter(1)`)는 모르는 것으로 봅니다.
    - 메서드의 클래스나 그 프로젝트 기반 클래스의 본문에 필드·메서드가 아닌 값이 있으면(`d = Desc()`, `EMIT = print`, 안쪽 클래스, `if` 문), 그 메서드도 `dynamic`입니다(facts의 `class_values`). 그 값을 객체로 읽거나 부를 때 무엇이 도는지(디스크립터의 `__get__` 등) 알 수 없기 때문입니다. 제외는 메서드, docstring, `pass`, 필드(`x: int`. 기본값이 상수로만 된 값이거나, 상수와 builtin만 받는 `dataclasses.field(..)`일 때), 상수로만 된 클래스 수준 값(`LIMIT = 3`, `__slots__ = ("a",)`)입니다. 기반 클래스는 64개까지 따라가고, 넘으면 모르는 것으로 봅니다.
    - 객체를 읽거나 바꿀 때 코드가 도는 클래스의 메서드도 같은 이유로 `dynamic`입니다(issue #108). 클래스나 그 프로젝트 기반 클래스에 `__getattribute__`, `__getattr__`, `__setattr__`, `__delattr__`가 있거나(클래스 밖에서 `Cls.__getattr__ = f`나 `setattr`로 붙인 것 포함. 아래 `method_calls`), `dataclasses.dataclass`가 아닌 클래스 데코레이터가 있을 때입니다. 본문이 `self.base`만 읽어도 그 메서드가 돌고, 데코레이터는 클래스에 무엇이든 더하거나 클래스를 다른 객체로 바꿀 수 있기 때문입니다. `functools.total_ordering`처럼 해가 없는 데코레이터도 구분하지 않습니다. metaclass와 `__init_subclass__`가 클래스를 바꾸는 것은 보지 않습니다.
    - 기반 클래스는 `Base[int]`로 써도 `Base`로 읽습니다(PR #130 리뷰). 다른 이름으로 쓴 기반 클래스(`Alias = Base`, `class C(Alias)`)는 따라가지 않습니다. 메서드가 물려받기만 한 메서드를 부르면(`self.emit(k)`) 기반 클래스의 그 메서드를 부르는 호출로 셉니다. 그 이름을 정의한 기반 클래스마다 하나씩, 한 함수에 32개까지 적습니다. 넘으면 하나도 적지 않고 모르는 호출 하나로 적습니다. `Base[int]`로 쓴 기반 클래스를 거쳐야만 닿는 메서드를 메서드가 자기 객체로 부르거나(`self.emit(k)`) 넘기면(`map(self.emit, ..)`) 모르는 호출로도 셉니다. 그 메서드가 부르는 것을 하위 클래스가 덮어썼거나 클래스 밖에서 바꿨을 수 있는데, 호출 목록에는 그것이 나오지 않기 때문입니다. 힌트로 클래스를 아는 필드의 메서드(`self.mid.run(k)`)와 프로퍼티를 읽는 것(`self.width`), `Base`로 쓴 기반 클래스에서는 이 경우를 보지 않습니다(issue #108).
    - 식이 너무 깊어 글자로 옮길 수 없으면(항이 400개인 덧셈이 든 데코레이터 등) 식의 종류(`Call`)만 적고 나머지는 그대로 읽습니다.
    - facts는 `class_values`를 클래스마다 한 번만, 줄 순서로 앞의 5개와 전체 개수로 싣고 메서드는 클래스의 id만 적습니다(issue #108). 메서드마다 다시 실으면 값 2000개와 메서드 2000개인 클래스에서 facts가 출력 상한 64 MiB를 넘어 `suggest`가 실패했습니다. 표가 없거나 함수 기록에 `class_values`가 없는 facts는 다른 버전의 것이므로 거절합니다. TypeScript facts는 빈 표와 `null`을 냅니다. `suggest`가 보여 주는 내용은 전과 같습니다(값 5개와 "외 N개"). 한 문장이 여러 이름을 묶어 이름 목록이 80자를 넘을 때만 뒤를 자릅니다.
- `state`: 다른 코드가 바꾸는 모듈 상태를 읽거나 씁니다. `heapq.heappush(QUEUE, x)`처럼 표준 함수로 바꾸는 것과, 전체 변환의 분석이 바뀐다고 본 모듈 상수(뼈대의 `_STATE`. `table = REGISTRY; table[k] = v`처럼 다른 이름으로 바꾸는 경우 포함)도 셉니다. 클래스 속성도 같습니다. 어디선가 클래스 본문 밖에서 바뀌는 클래스 속성(`cls.made += 1`, `Config.MODE = ..`, `type(self).X = ..`, `self.__class__.X = ..`, 클래스 수준 이름이 담은 것을 바꾸는 `cls.seen.append(x)`·`self.SHARED.add(x)`)을 `cls.made`, `Ticket.made`, `self.made`(클래스 수준 이름일 때)로 읽거나 바꾸는 함수입니다. 클래스를 담은 지역 이름(`cls = type(self); cls.made += 1`, 클래스로 힌트한 매개변수의 `k = t.__class__`, 클래스를 바로 가리키는 `k = Ticket`, 클래스 튜플·리스트를 도는 `for k in (Ticket, Badge):`)도 따라갑니다. 클래스가 둘 이상이면 클래스를 정할 수 없는 것으로 봅니다. 클래스를 정할 수 없는 객체의 클래스(`type(t).hits += 1`, 힌트 없는 `t`)로 바꾸면, 그 이름을 클래스 수준 이름으로 가진 모든 클래스의 속성이 바뀌는 것으로 보고, 바꾼 함수의 상태는 쓴 그대로(`main.py:type(t).hits`) 적습니다(issue #96). 이름마다 한 번 퍼뜨리므로 그런 변경이 n개여도 시간은 n에 비례합니다. 규칙은 클래스 속성을 상수로 쓰므로(`pub const MADE: i64 = 0`) core가 다른 값을 냅니다.
- `project_class`: 레코드가 아닌 프로젝트 클래스를 씁니다(예외 클래스는 경계를 넘으므로 제외하지 않음). 클래스마다 레코드가 아닌 이유를 함께 적습니다.
- `method`: 레코드가 아닌 클래스의 메서드, 프로퍼티의 setter·deleter, `__`로 시작하는(이름이 바뀌는) 메서드, 클래스가 같은 이름을 두 번 정의한 메서드입니다.
- `mutates_self`: 메서드가 자기 객체를 바꿉니다(`self.x = ..`, `self.items.append(..)`, 뼈대 규칙이 `&mut self`로 본 것). 샘플이면 케이스를 실행해 호출 전후로 `self`가 달라진 메서드도 셉니다(`stops = self.stops; stops.sort()`처럼 다른 이름을 거친 변경). 경계를 넘으면 core는 사본을 바꾸므로 뺍니다. 부르는 쪽으로 번집니다.
- `method_calls`: 함수가 부를 수 있는 메서드를 모두 정하지 못했습니다. 아래 "레코드와 메서드"의 조회 한도를 넘었거나, 클래스를 정할 수 없는 객체(호출 결과 `Leaf(n).touch()`, 지역 이름, 힌트 없는 매개변수 `x.touch()`)에 쓴 메서드 이름이 함수의 클래스 밖에서도 메서드 이름인 경우입니다. 묶음을 모르므로 뺍니다. 부르는 쪽으로 번집니다. 단, builtin 컨테이너·문자열 값(str, bytes, bytearray, list, dict, set, frozenset, tuple)도 가진 이름(`get`, `join`, `strip`, `append`, `items` 등)은 호출 자리마다 케이스가 실제로 부른 것으로 판정합니다(issue #96: 이 이름들 때문에 실제 프로젝트 함수의 35%가 빠졌습니다. PR #97 리뷰: 케이스가 지나지 않는 분기의 `STORE.get(n)`이 출력하는 프로젝트 메서드여도 아무 단계도 잡지 못했습니다). 기록 실행이 `sys.monitoring`의 CALL로 프로젝트 코드의 호출 자리마다(호출 식이 끝나는 줄·열) 처음 부른 것을 적습니다(`sites`. 자리마다 한 번만 콜백하고 프로젝트 밖 코드는 바로 끕니다). 케이스가 지난 자리는 실제 대상으로 판정합니다. 프로젝트 메서드였으면 실제 호출(`edges`)로 묶음에 들어가 그 이유가 번지고, builtin 메서드였으면 프로젝트 호출이 아닙니다. 한 번도 지나지 않은 자리는, 같은 이름의 프로젝트 메서드 중 효과가 있거나 효과가 없는지 알 수 없는 것이 하나라도 있으면 `method_calls`로 뺍니다. 효과가 없다고 보는 것은 자기 이유와 부르는 함수, 만드는 클래스의 생성자의 이유가 모두 효과가 없음이 증명된 것(`boundary`, `method`, `arg_types`, `return_types`, `int_range`, `one_line`, `variadic`)뿐인 메서드입니다. 이 이유들은 시그니처·관찰한 값·메서드나 정의의 종류만 말하고, 본문이 하는 일은 옆의 다른 사실이 따로 적습니다. 나머지 이유는 모두 효과로 봅니다. `project_class`도 효과입니다. 레코드가 아닌 클래스는 만들거나 쓸 때 무엇이든 할 수 있습니다(PR #97 3차 리뷰: 메서드가 만든 `Tally()`의 생성자가 모듈 리스트에 append했는데, 이 이유가 효과 없음 목록에 있어 가려졌습니다). 클래스를 만드는 호출(`Tally()`, 클래스 메서드의 `cls(..)`)은 그 클래스와 프로젝트 기반 클래스의 `__new__`·`__init__`·`__post_init__`을 부르는 것으로 봅니다(facts의 `makes`. 기반 클래스는 64개까지 따라가고, 넘으면 효과를 모르는 것으로 봅니다). 경계를 넘는 예외 클래스는 `project_class`가 붙지 않으므로, 예외 클래스의 생성자가 내는 효과는 이 간선으로만 드러납니다. 이 간선은 지나지 않은 호출 자리의 판정에만 씁니다. 정적 호출의 묶음에는 아직 넣지 않았습니다(예외 클래스의 생성자는 레코드가 아닌 클래스의 메서드라 `method`가 번지므로, 넣으면 효과 없는 생성자를 가진 예외를 던지는 함수도 모두 빠집니다). 메서드가 자기 객체에 담긴 것을 부르는 호출도 무엇을 부르는지 정할 수 없는 호출(`dynamic`, 아래 "제외 이유")입니다. 자기 클래스와 프로젝트 기반 클래스의 메서드가 아닌 이름(`self.sink = print` 뒤의 `self.sink(k)`)과, 힌트가 클래스를 정하지 못한 필드의 메서드(`self.log = logging.getLogger(..)` 뒤의 `self.log.info(..)`)가 그렇습니다. 필드의 메서드 이름이 프로젝트 메서드나 builtin 값의 이름이면(`self.cache.get(k)`) 전처럼 메서드 이름으로 판정합니다(조회 실패, 또는 호출 자리마다 케이스가 부른 것). 예를 들어 `unsupported`는 분석이 읽지 못한 것(데코레이터가 감싼 함수 등)이라 효과로 봅니다(PR #97 2차 리뷰: 본문에 효과가 없는 메서드의 프로젝트 데코레이터가 모듈 리스트에 append했습니다). 클래스 본문 밖에서 프로젝트 클래스에 붙인 이름(`A.get = log_get`, `setattr(A, "get", log_get)`. 리터럴 값은 제외)도 효과를 모르는 같은 이름 메서드로 봅니다(아래 "클래스 밖에서 붙인 메서드"). 그 클래스로 정해진 객체에서 그 이름을 쓰거나, 그 이름이 builtin 이름이 아니면 정적으로 `method_calls`입니다. 이유에 "케이스가 지나지 않은 호출"과 줄 번호, 이름을 적습니다. 호출하지 않고 꺼낸 이름(`key=entry.get`)은 지나는지 알 수 없으므로 지나지 않은 자리로 봅니다. 샘플이 없으면 어느 자리도 지나지 않았으므로 `convert --partial`은 그런 함수를 거절합니다. 효과가 있는 같은 이름 메서드가 없으면 그대로 둡니다. 숫자, `range`, `slice`, `memoryview`의 이름(`start`, `stop`, `release`, `real` 등)은 프로젝트 메서드 이름과 자주 겹치므로 builtin 이름에 넣지 않고 전처럼 정적으로 셉니다. 소스가 builtin 값이라고 말하는 대상(리터럴, f-string, 컴프리헨션, `dict()`·`sorted(..)` 같은 builtin 호출, 그런 값으로만 묶인 지역 이름, `list[str]`처럼 힌트한 컨테이너를 도는 반복·컴프리헨션 이름과 `enumerate`·`d.items()`, builtin 타입으로 힌트한 매개변수와 필드)의 속성은 메서드 조회에 넣지 않습니다. 필드의 필드는 필드 힌트를 따라 클래스를 정합니다(`self.mid.leaf.touch()`, 8단계까지). 그 클래스의 메서드가 묶음에 들어가고 이유가 번집니다. 샘플이면 케이스에서 실제로 일어난 호출(`edges`)도 묶음에 더하므로, 매개변수로 받은 함수를 부르는 것처럼 정적 사실에 없는 호출도 묶음과 번지는 이유에 들어갑니다.
- `unsupported`(전체 변환의 범위 밖 구문. 짝 없는 서러게이트가 든 문자열로 만든 모듈 수준 이름이나 클래스를 쓰는 함수도 이것입니다, issue #135), `async`, `generator`, `variadic`(`*args`, `**kwargs`), `one_line`(`def f(): return 1`처럼 한 줄 정의, 연결 코드가 본문을 바꿀 수 없음)
- 모듈 수준 이름을 만든 호출: 함수가 읽는 모듈 수준 이름을 호출이 만들었으면, 그 이름을 읽는 것을 그 호출을 쓴 것으로 셉니다(PR #97 2차 리뷰: 케이스가 지나지 않는 분기의 `LOG.warning(..)`이 `LOG = logging.getLogger(..)`라서 정적 사실 어디에도 남지 않았습니다). 바깥 모듈의 호출은 그 모듈(`logging`이면 `io`), builtin 호출은 그 builtin(`open`이면 `io`), 프로젝트 함수의 호출은 그 함수를 부른 것(묶음에 들어가 이유가 번짐)으로 셉니다. 값이 쓰는 다른 모듈 수준 이름(`ALIAS = LOG`, `V1 = V0.getChild(..)`, 다른 모듈에서 import한 이름, 모듈 이름을 거친 `OUT = helpers.SINK`)도 따라갑니다. 다른 호출의 결과나 리터럴의 메서드는 그 호출과 builtin 값의 것입니다. 값 안의 컴프리헨션이 묶은 이름의 메서드(`tuple(c.strip() for c in SQL.split(","))`)도 값이 만든 항목의 것이라 같습니다. 이 이름과 람다의 매개변수는 그 컴프리헨션과 람다 안에서만 그것들의 이름이고, 같은 값의 다른 자리에 있으면 모듈의 이름입니다(`{"main": LOG, "names": [LOG for LOG in ("x",)]}`의 첫 `LOG`). `:=`는 모듈의 이름을 묶습니다. 람다의 매개변수를 부르는 것은 무엇이 올지 모르므로 정할 수 없는 쪽입니다. 무엇을 부르는지 정할 수 없는 호출(람다를 바로 부름, star import로 온 이름 등)이 만든 이름을 읽으면 `dynamic`으로 뺍니다. 이름마다 한 번 읽고 재귀 없이 따라가므로 n개 이름의 사슬도 n에 비례합니다. 한 이름 뒤의 모듈·builtin·함수가 64개를 넘으면 정할 수 없는 것으로 봅니다.
  - 이름을 묶는 문장(issue #106): 대입 말고 `for`·`with`의 대상과 `:=`(조건식, 컴프리헨션 안 포함)가 묶은 이름도 그 식이 만든 것으로 읽습니다. 단, 프로젝트 클래스의 객체를 돌거나 그 안에 들어가서 받은 것(`for LOG in Loggers()`, `with Session() as LOG`)은 그 클래스의 메서드가 돌려준 것이라 모르는 것으로 봅니다. 모듈의 dict나 모듈 객체로 묶은 이름(`globals()["X"] = f()`, `globals().update(X=f())`, `vars()[..]`, `sys.modules[__name__].X = f()`)과, 묶는 문장이 facts에 없는 이름(star import, 함수 안의 `global`로만 묶은 이름)은 무엇을 담는지 모르는 것(`dynamic`)으로 봅니다. `match`의 이름은 맞춰 보는 값이 만든 것으로 읽습니다. `def`나 import가 묶은 이름도 모듈의 dict나 객체, 다른 함수의 `global`이 다시 묶으면 그것과 모르는 것 둘 다로 봅니다. dict의 키가 상수가 아니거나 dict를 다른 코드에 넘기면(`exec(code, globals())`) 그 모듈의 모든 이름이 바뀔 수 있는 것으로 봅니다. 읽기만 하는 것(`globals().get("X")`, `sorted(globals())`, `"..".format(**globals())`)은 세지 않습니다.
  - 모듈 속성(issue #106): 값과 함수 본문에서 `mod.LOG`, `pkg.inner.LOG`, 다른 모듈이 import한 모듈을 거친 `mod.deep.LOG`는 사슬 전체를 그 모듈의 이름으로 읽습니다(`X = mod.LOG`, `X = mod.LOG.getChild("a")`). 값 안의 클래스 속성(`X = mod.Holder.LOG`)은 본문이 상수로만 묶고 클래스 밖에서 다른 값을 붙이지 않은 것(`Color.RED`), 클래스마다 있는 이름(`__name__`), 메서드가 아니면 모르는 것으로 봅니다.
  - 여러 번 묶은 이름(issue #106): 모듈 수준 이름을 둘 이상의 문장이 묶으면(import와 그 대안, 두 import, `def`와 대입) 어느 것이 마지막으로 돌았는지 정하지 않습니다. 그 이름을 부르거나 읽거나 무엇을 넘기는 것은 묶은 것 각각을 부르거나 읽거나 거기에 넘기는 것으로 셉니다. 프로젝트 모듈의 import, 람다, 다른 모듈을 거친 이름(`compat.log`, `compat.logging.getLogger(..)`), 함수 본문이 프로젝트 모듈에서 import한 이름(`from compat import log`)도 같고 순서는 상관없습니다. `for`·`with`·`:=`·`match`가 묶은 것은 다른 문장이 묶은 것을 대신하지 않고 한 가지로 더해질 뿐입니다. `match`나 `except*` 블록 안에서 정의한 `def`와 클래스는 하는 일이 facts에 없으므로, 그 이름을 부르는 것은 모르는 호출로도 셉니다. star import가 있는 모듈에서 이것들만 묶은 이름은, 읽으면 묶은 식이 만든 것이고 부르면 모르는 호출입니다. 힌트의 클래스 이름을 둘 이상의 문장이 묶어도(`except ImportError: from slow import Box`, `else: from fast import Box`) 그 클래스 각각으로 봅니다. 메서드를 부르면 각 클래스의 메서드가 묶음에 들어가고, 그 이름에 붙인 메서드는 각 클래스에 붙습니다. 프로젝트 클래스가 아닌 것도 묶으면(`try: from logging import Logger`, `except ImportError: class Logger`) 그 클래스의 메서드를 묶음에 넣고, 힌트가 클래스를 정하지 못한 객체로도 셉니다(필드 `self.log`의 `self.log.warning(..)`은 모르는 호출). 8가지까지 보고, 넘으면 무엇인지 모르는 것으로 봅니다. 함수 본문이 import하고 다시 묶은 이름은 import한 것과 대입한 builtin을 모두 보고(`im, iz = map, zip`, `im: object = map` 포함), 무엇인지 모르는 것(호출 결과, 반복)이 다시 묶거나 두 모듈에서 import했는데 하나가 프로젝트 모듈이면 그 이름을 부르는 것을 모르는 호출로 셉니다. 본문이 바깥 모듈 여럿에서 import한 이름은 그 모듈을 모두 쓴 것으로 세고, 8개가 넘으면 부르는 것을 모르는 호출로 셉니다.
  - 이름에서 놓치는 것: star import가 `def`·import·대입으로 묶은 이름을 다시 묶는 것(`def log(..)` 뒤의 `from helpers import *`. `try: from _speedups import *`를 쓰는 모듈의 모든 이름이 모르는 것이 되므로 세지 않습니다), 같은 이름의 `def`나 클래스가 한 모듈에 둘 이상일 때 마지막이 아닌 것, 다른 모듈이 `def`에 붙인 것(`helpers.log = print`)과 그것을 다시 다른 이름으로 받은 것, 함수에 붙인 속성(`helper.say = print` 뒤의 `helper.say(k)`), 프로젝트 객체에서 꺼낸 값(`LOG = REG["a"]`, `LOG = REG.log`), 프로젝트 객체를 이름이나 다른 호출을 거쳐 도는 것(`ALL = Loggers()` 뒤의 `for LOG in ALL`, `enumerate(Loggers())`), 모듈 수준의 `if`나 `try` 블록 안에서 정의한 `def`와 클래스 메서드가 하는 일(`except ImportError: def log(x): print(x)`), 본문이 import한 이름에 매개변수를 다시 대입한 것(`from math import floor as log`, `log = out`)입니다.
- 클래스 밖에서 붙인 메서드(issue #106): 붙이는 문장은 어디에 있든 셉니다. 모듈 수준, 함수·메서드·람다, 다른 클래스의 본문, 데코레이터가 부르는 함수 안의 대입, 튜플·`for`·`with`의 대상, 컴프리헨션의 대상, `setattr`(다른 이름 `put = setattr`, `partial(setattr, ..)`, `map(setattr, [Loud], ["strip"], [f])` 포함), `type.__setattr__`입니다.
  - 붙는 클래스를 모르고 이름이 상수이면(`def install(cls): cls.strip = f`) 어느 클래스에든 그 이름의 메서드가 있는 것으로 봅니다. 힌트가 클래스를 정한 객체(`b: Box`의 `b.strip()`, 필드 `w.box.strip()`)와 클래스를 거친 이름(`Box.strip(b)`, `key=Box.strip`)도 같습니다. 인스턴스를 만들거나 읽는 방식을 바꾸는 이름(`cls.__init__ = f`, `cls.__getattribute__ = f`)이면 값으로 쓰는 클래스가 모두 레코드가 아닌 것이 됩니다. 붙인 이름은 후보에서 빼는 이유로만 쓰고, 다른 이유를 지우지 않습니다(클래스를 모르는 필드의 `self.log.info(..)`는 다른 클래스에 `info`를 붙여도 모르는 호출입니다). 코드가 만든 인스턴스, 프로젝트 클래스로 힌트한 매개변수, 메서드의 자기 객체, 함수, 모듈, 바깥 모듈의 값에 붙인 것은 클래스에 붙인 것이 아니므로 세지 않습니다.
  - 이름이 상수가 아니면(`setattr(cls, name, f)`) 붙는 클래스와 붙을 수 있는 이름을 따로 좁힙니다. 클래스를 모르면 프로젝트 코드가 값으로 쓰는 클래스(인자로 넘김, 리스트에 넣음, 돌려줌, 바깥 모듈의 것이 아닌 데코레이터를 붙임, `type(self)`, `cls`, `__subclasses__`)로 보고, 모르는 객체의 클래스(`type(x)`)이면 모든 클래스로 봅니다. 이름은 코드에 글자로 있는 것(문자열 상수, 문자열을 `split(..)`한 낱말(`NAMES = "zip strip"` 뒤의 `NAMES.split()`과 `"a:b".split(":")` 포함), 함수와 클래스의 이름, 클래스 본문이 묶은 이름, 키워드 인자), 그것을 `lower()`·`upper()`로 바꾼 것, 조립한 이름의 앞뒤 상수에 맞는 것(`"visit_" + n`, `f"{n}_all"`. 서로 다른 앞뒤가 64개를 넘으면 모든 이름), 그 클래스의 이름을 나열했으면 메서드 이름(`vars(cls)`), 다른 객체의 이름을 나열하거나(`dir(str)`) 다른 호출·슬라이스로 만들면(`n.replace("-", "_")`, `n[1:]`, `f.__name__.split("_", 1)[1]`) 모든 이름입니다. 이름을 만드는 식은 붙이는 문장과 같은 함수(모듈 수준이면 모듈 수준 코드)에서만 찾습니다.
  - 메서드에서 놓치는 것: metaclass가 붙인 것, `getattr`나 `globals()`로 꺼낸 클래스, 다른 함수에서 조립해 매개변수로 받은 이름, 파일·입력이나 바깥 모듈에서 온 이름, 정규식이나 제너레이터 함수가 만든 이름(`re.findall("[a-z]+", TEXT)`), `sorted(..)`·`enumerate(..)`를 거치거나 리스트에 담았다가 돌며 조립한 이름, 기본값이나 조건에 따라 `setattr`를 담는 이름(`def install(put=setattr)`), 다른 함수에 넘긴 `type(x)`, 붙인 프로퍼티를 읽기만 하는 것입니다.
- `mutates_args`: 인자를 제자리에서 바꿉니다. 경계를 넘으면 사본이 바뀌므로 원본과 달라집니다. 메서드의 첫 매개변수(`self`)는 세지 않습니다. 바꾸는 메서드 호출과 첨자·속성 대입 외에 `xs += [x]` 같은 증강 대입(힌트가 `int`·`str`·`tuple[..]`처럼 불변이면 새 값을 묶는 것이라 세지 않음, 가변 기본값 포함), `heapq.heappush/heappop/heapify/heapreplace/heappushpop`, `bisect.insort*`, `random.shuffle`의 첫 인자도 셉니다. 샘플이면 케이스를 실행해 호출 전후로 인자가 달라진 매개변수도 셉니다(정적 분석이 놓치는 다른 이름, 도우미, 라이브러리를 거친 변경). 이 이유는 부르는 쪽으로 번집니다. 부르는 쪽이 자기 인자를 넘길 수 있기 때문입니다. 지역 리스트를 넘기는 경우는 괜찮지만, 단순하게 함께 뺍니다.
- `entry_script`: 샘플의 진입 스크립트가 import될 때 프로그램을 실행합니다(예: 끝의 `sys.exit(main())`, `CONFIG = load_config()`). 함수 대조는 고른 함수의 모듈을 import하므로, 이 파일의 함수는 줄 번호와 함께 뺍니다. 함수를 다른 모듈로 옮기거나 그 코드를 가드 안에 넣으면 됩니다.
- `boundary`: core 시그니처에 경계를 넘을 수 없는 타입이 있습니다(레코드가 아닌 프로젝트 타입, `&mut self` 등). 반환 힌트 어디에든 `tuple[T, ...]`나 `frozenset`이 있으면(힌트가 없으면 `return tuple(..)`·`frozenset(..)`) 돌아올 때 list·set이 되므로 같은 이유로 뺍니다. 고정 길이 튜플은 튜플로 돌아옵니다.
- `int_range`: 케이스에서 i64 밖 `int`가 오갔습니다.
- `arg_types`: 케이스의 호출 중 인자 타입이 core 시그니처와 정확히 맞는 호출이 하나도 없습니다(예: `float` 힌트에 JSON의 `50`처럼 `int`만 옴). 모든 호출이 `type`으로 원본에 되돌아가므로 core가 쓰이지 않고, core를 고쳐도 나아지지 않습니다. 매개변수 이름, core 타입, 케이스의 값 타입을 적습니다. 케이스의 모든 호출의 타입을 적었을 때만 판정합니다. 맞는 호출이 하나라도 있거나, 타입을 적지 못한 호출이 하나라도 있으면 빼지 않습니다.
- `return_types`: 케이스에서 돌려준 값 중 core 반환 타입과 정확히 맞는 것이 하나도 없습니다(예: `-> int` 힌트에 `return n > 0`으로 `bool`을 돌려줌. core의 i64는 `1`로 돌아옴. 필드 힌트가 `float`인 레코드에 실행 중에만 보이는 `int`를 넣어 돌려주는 경우도 같음). 규칙이 `int`가 들어갈 수 있다고 본 `float` 자리는 `py::Num`이 되므로(`cls(0, 0)`, `sum(xs)`) 빠지지 않습니다. core는 자기 타입으로 돌려주므로 함수 대조에서 모두 다릅니다. core 타입과 케이스의 값 타입을 적습니다. 판정 조건은 `arg_types`와 같고, `arg_types`가 이미 붙은 함수에는 붙이지 않습니다.
- `returns_argument`: 케이스에서 인자(메서드의 `self` 포함)에서 닿는 가변 객체(list, dict, set, frozen이 아닌 레코드)를 그대로 돌려주었습니다(`return self.items`, `return self`, `return rows[0]`). 경계를 넘으면 bind가 새 객체를 만들므로, 호출한 쪽이 돌려받은 값을 바꿔도 인자는 바뀌지 않습니다. 함수 대조는 값만 비교하므로 케이스 출력으로만 드러나는 종류입니다. frozen 레코드와 불변 값은 `is` 결과만 달라지므로 세지 않습니다. 부르는 쪽으로 번지지 않습니다. 부르는 쪽이 그 값을 그대로 돌려주면 부르는 쪽도 직접 잡히고, 묶음 안의 호출은 경계를 넘지 않기 때문입니다.
- `returns_unchecked`: 케이스의 호출 가운데 위 확인을 끝까지 하지 못한 호출이 있습니다(인자나 돌려준 값이 값 10만 개나 깊이 32를 넘음, 실행의 확인 한도에 닿음). 확인하지 못한 것은 판정하지 않은 것으로 보고 뺍니다(issue #96). `returns_argument`가 붙은 함수에는 붙이지 않습니다.
- `unmeasured`: 케이스 중 기록 실행이 기록을 남기지 못하고 끝난 것(시간 초과, 실패, `os._exit`)이 있습니다. 그 실행이 확인하는 것(인자 변경, 돌려준 인자, 호출 자리)을 어느 함수에 대해서도 알 수 없으므로 모든 함수를 뺍니다. 케이스 이름을 이유와 출력(`unmeasured_cases`, "판정 안 됨")에 적습니다(PR #97 리뷰: 전에는 확인이 빠진 채 후보로 남았습니다).
- `bundle`: 같이 옮겨질 함수에 위 이유(`io`부터 `method`까지, 그리고 `mutates_args`, `mutates_self`, `method_calls`. 번지는 이유)가 있습니다. 호출 그래프를 거꾸로 한 번 걸어 퍼뜨리므로 시간은 호출 수에 비례합니다.

**묶음**: 후보마다 직접·간접으로 부르는 프로젝트 함수가 같이 옮겨집니다. 후보마다 따로 걷기 때문에 상한(`BUNDLE_WALK`, 500개)을 두었습니다. 넘으면 `bundle_complete: false`로 적고 표에는 "501개 넘는 함수"로 보입니다. 그런 함수는 부분 변환 후보로 좋지 않습니다. JSON의 `bundle`에는 앞의 50개만 적고, 개수(`bundle_size`)는 항상 적습니다.

**점수** = (케이스에서 함수와 그 아래 호출에 쓴 시간) - (호출 수 x 경계 1회 비용). 경계 비용이 시간의 절반 이상이면 "손해"로 표시합니다. 샘플이 아니면 프로파일이 없으므로 반복문 깊이와 묶음 줄 수로 순서를 정합니다.

### 경계 비용

`PY_BOUNDARY_SECONDS`는 1µs입니다(`src/partial/suggest.rs`). 이 값은 실측값을 올림한 것입니다.

- 측정 방법: dupfind의 reference 부분 변환으로 `compare --partial`을 돌리면, 함수 대조 단계가 고른 함수마다 케이스에서 기록한 호출을 원본 함수와 연결된 함수로 각각 0.3초 동안 되풀이해 호출당 시간을 냅니다(`frontends/python/partial_calls.py`).
- 그중 `normalize`(짧은 문자열 하나를 받아 하나를 돌려주고 일이 거의 없음)의 연결된 함수 호출당 시간을 경계 비용의 상한으로 씁니다. 이 시간에는 Rust 쪽 일도 들어 있으므로 실제 경계 비용은 이보다 작습니다.
- 서버(2 vCPU, python3 3.14.9)에서 기록한 94개 호출로 잰 값은 연결된 함수 0.7µs, 원본 0.5µs였습니다. 101개 호출로 다시 잰 값도 0.7µs와 0.6µs였습니다.

## convert --partial

`rustport convert <프로젝트> --partial <id,id,..|rustport-partial.toml> [--skeleton-only] --out <폴더>`

- id는 `파일.py:함수`이고, 레코드의 메서드는 `파일.py:클래스.메서드`입니다(`src/` 기준 경로). `suggest`가 제외한 함수를 고르면 그 이유를 적고 사용 오류(종료 코드 2)로 멈춥니다. 아무것도 쓰지 않습니다.
- `--skeleton-only`를 주면 규칙이 쓰는 것(아래 출력 폴더)까지만 만들고 모델에 묻지 않습니다. 이때 `--record-llm`이나 `--replay`를 함께 주면 사용 오류입니다. `--skeleton-only`가 없으면 이어서 모델이 core 본문을 채웁니다(아래 "모델이 core를 채움(5B)").

**출력 폴더**

- `core/`: 고른 함수와 그 묶음만 남긴 프로그램(모듈 상수, 타입 별칭, 같은 모듈의 예외 클래스, 프로그램의 모든 레코드 구조체와 규칙이 쓴 생성자, 묶음에 든 메서드만 포함)을 전체 변환의 뼈대 규칙으로 쓴 라이브러리 크레이트입니다(`partial_core`). 본문은 모두 `todo!()`이고, `src/lib.rs`에 `#![forbid(unsafe_code)]`가 있습니다. 5B에서 모델이 채우는 자리이고, 1-4단계의 응답 검사가 그대로 적용됩니다.
- `bind/`: 규칙이 쓰는 PyO3 확장 크레이트입니다(아래 "경계"). 의존성을 고정한 `Cargo.lock`도 들어 있습니다. 사람도 모델도 고치지 않습니다.
- `python/`: 원본 `src/`의 사본에 연결 코드를 넣은 것입니다. 읽기용이고, `compare`는 이것을 실행하지 않습니다.
- `rustport-partial.toml`(고른 함수와 같이 옮겨지는 함수 목록), `rustport-partial.json`(계획, `schema_version` 3: 고른 함수, 묶음, 함수마다 확장 모듈 이름, core 경로, 메서드의 클래스(`owner`)와 종류(`kind`: `function`, `method`, `static`, `class`, `property`), 매개변수마다 종류(`positional`, `keyword_only`, `receiver`, `cls`)와 경계 타입, 그리고 레코드 목록(`records`: id, Python 타입 이름, core 경로, `dataclass`·`named_tuple`, 필드마다 Python 이름, Rust 이름, 경계 타입))
- `--skeleton-only`면 마지막에 core와 bind를 격리 안에서 `cargo check`합니다. 모델이 채울 때는 답을 넣은 뒤에 같은 확인을 합니다.

## 경계

- **PyO3 `=0.30.1`**, `abi3-py312`, `extension-module`, `default-features = false`(`macros`만). 빌드할 때 `PYO3_NO_PYTHON=1`이므로 격리된 cargo 안에서 Python 인터프리터를 실행하지 않습니다. 결과는 Python 3.12 이상에서 import됩니다.
- **확장 모듈 이름은 경로를 따릅니다.** `pkg/text.py`는 `_rustport_pkg_text`입니다. cdylib 하나가 모듈마다 `PyInit_`을 내보내고, `compare`가 `.abi3.so`로 각 파일 옆에 둡니다.
- **경계를 넘는 타입**(core 시그니처 기준): `bool`, `i64`(`int`), `f64`(`float`), `py::Num`(`int | float`), `String`/`&str`(`str`), `()`(`None` 반환), 그리고 이들로 만든 `Vec`/`&[T]`(`list`), 6개까지의 튜플(`tuple`), `IndexMap`(`dict`, 키는 `str`·`int`·`bool`과 그 튜플), `IndexSet`(`set`), `Option`, 그리고 레코드(아래 "레코드와 메서드")입니다. 레코드가 아닌 프로젝트 클래스, `&mut`, `&mut self`, 콜백(`&dyn Fn`), 제네릭은 넘지 않습니다. 레코드는 `dict`의 키나 `set`의 항목이 되지 못합니다(core 구조체에 `Hash`가 없음).
- **타입이 정확히 같을 때만 Rust로 넘깁니다.** 하위 클래스(`str`의 하위 클래스 등), `float` 자리의 `int`, `int` 자리의 `bool`은 원본 함수로 되돌아갑니다(이유 `type`). 그대로 넘기면 `str(3)`과 `str(3.0)`처럼 결과가 조용히 달라지기 때문입니다. i64 밖 `int`도 되돌아가고(이유 `int-range`), 계산 중에 런타임이 넘침으로 멈춘 경우도 같습니다(`INT_OVERFLOW` 패닉을 잡음). bind는 `[profile.release] overflow-checks = true`로 빌드하므로(core도 같이), core가 평범한 i64 `+`·`*`를 써서 넘친 경우(`attempt to ... with overflow` 패닉)도 조용히 wrap되지 않고 `int-range`로 되돌아갑니다.
- **답은 상태 튜플입니다.** `(0, 값)` 성공, `(1, (클래스, 메시지))` 예외, `(2, 이유)` 경계를 넘지 못함, `(3, 메시지)` 그 밖의 패닉입니다. `(2, "record")`는 레코드 클래스가 등록되지 않았거나 인스턴스를 만들지 못한 경우로, rustport 자신의 실패입니다. 원본이 무엇을 했든 연결 코드가 core 실패(`record`)로 셉니다. rustport의 Python 예외가 프로그램으로 새지 않습니다. 패닉 메시지는 stderr에 쓰지 않습니다(케이스의 stderr 비교가 깨지지 않게).
- **0이 아니면 원본 함수를 다시 실행합니다.** 연결 코드는 이유(`type`, `int-range`, `exception`, `panic`)를 세고 원본을 부릅니다. 고른 함수는 바깥을 바꾸지 않으므로, 예외가 나는 경로에서는 원본 자신의 예외가 클래스, `args`, 속성까지 그대로 나옵니다(다른 모듈의 예외, `KeyError`의 키, `raise` 없이 나는 `ZeroDivisionError`를 바깥 `except Exception`이 잡는 경우 포함). Rust가 준 클래스 이름과 메시지는 찾거나 import하지 않습니다. 예외가 난 호출에만 원본 실행 비용이 듭니다.
- **되돌아간 그 자리에서 core를 판정합니다.** rustport가 지켜볼 때(`compare`의 케이스와 함수 대조) 연결 코드는 원본을 실행한 뒤, 표본이 아니라 되돌아간 모든 호출마다 판정해 `core_failed`에 함수별, 종류별로 셉니다.
  - `panic`·`exception`: core가 패닉이나 예외를 냈는데 원본은 값을 돌려주었습니다.
  - `exception-class`: 둘 다 예외인데 클래스가 다릅니다. core의 클래스 이름과 원본 예외의 `type(e).__name__`을 비교합니다.
  - `int-range`: core가 i64 밖 `int`로 되돌아갔는데, 인자와 원본 결과의 `int`가 모두 i64 안입니다. 반복으로 걷고, 항목 100000개를 넘으면 판정하지 않습니다.
  - 실패가 아닌 것: `type`(값이 core에 닿지 않은 경계 불일치), 원본이 예외를 낸 호출의 core 패닉(core가 이름 붙일 수 없는 예외 자리), 같은 클래스의 예외, 인자나 결과가 이미 i64 밖인 `int-range`.
  - 이렇게 하면 상태를 가진 core(첫 호출에서 패닉하고 원본으로 넘기는 core)나 넘치는 core가 원본 덕분에 통과하지 못합니다. 기록 수(함수마다 64·200개)와 기록할 수 없는 값과도 상관없습니다.
- **unsafe는 bind에만 있습니다**(PyO3 매크로). core는 `#![forbid(unsafe_code)]`이고 unsafe가 0개여야 빌드합니다.

## 레코드와 메서드(5A-py2)

**레코드**는 인스턴스가 필드만으로 다시 만들어지는 클래스입니다. 정적 사실(`partial_facts.py`의 `classes`)과 규칙이 쓴 core 구조체로 정합니다.

- 모듈 수준의 `@dataclass`(옵션은 상수. `frozen`, `slots`, `order` 등. `eq=False`, `init=False`, `repr=False`는 아님) 또는 `typing.NamedTuple`만 바탕으로 둔 클래스입니다.
- 다음이 있으면 레코드가 아닙니다(이유를 `suggest`가 적음): 자기 `__init__`·`__post_init__`·`__new__`, `__setattr__`·`__getattr__`·`__getattribute__`·`__delattr__`·`__eq__`·`__repr__` 같은 훅(인스턴스를 만들거나 읽는 방식을 바꾸는 것은 클래스 밖에서 `P.__getattribute__ = f`나 `setattr`로 붙인 것 포함), `InitVar`, 직접 쓴 `__slots__`, 다른 바탕 클래스나 데코레이터.
- 규칙이 쓴 구조체의 필드가 클래스의 필드와 이름·순서까지 같고(`#[serde(rename)]`로 Python 이름을 읽음), 필드마다 경계 타입이어야 합니다. 다른 레코드도 되고(중첩), 레코드가 아닌 클래스를 담거나 필드가 돌고 돌아 자기 클래스를 담는(재귀) 클래스는 아닙니다. 판정은 클래스와 필드 수에 비례합니다(구조체를 한 번에 색인, 실패를 거꾸로 한 번 퍼뜨림, 의존 순서로 한 번 걸음).
- NamedTuple은 생성자를 규칙이 쓰고(dataclass와 같음), `json.dumps`처럼 리스트로 직렬화합니다. Rust 필드 이름이 Python 이름과 달라지는 NamedTuple(예약어 등)은 이름을 대조할 수 없어 레코드가 아닙니다.

**경계를 넘는 방법**

- Python → Rust: 인스턴스의 타입이 등록된 클래스와 정확히 같아야 합니다(`type(o) is cls`). 하위 클래스는 `type`으로 되돌아갑니다. 필드는 Python 이름으로 읽어 각각 경계 규칙대로 바꾸고, 필드 하나라도 맞지 않으면(`float` 자리의 `int` 등) 그 호출이 `type`(i64 밖이면 `int-range`)으로 되돌아갑니다. 값의 성질은 실행할 때 매번 검사합니다.
- Rust → Python: 원본 클래스의 인스턴스를 새로 만듭니다. dataclass는 `copy.copy`처럼 `object.__new__(cls)` 뒤에 필드마다 `object.__setattr__`(frozen·slots 포함, `__init__`은 돌지 않고 레코드에는 자기 `__init__`이 없음), NamedTuple은 필드 순서대로 클래스를 부릅니다. 그래서 `==`, `repr`, 필드 순서가 원본과 같습니다.
- 클래스는 연결 코드가 클래스 문 바로 뒤에서 `sys._rustport_classes["geom.py:Point"]`에 등록합니다. bind는 이 등록부에서만 클래스를 찾고, 이름으로 import하지 않습니다. 레코드를 넘기거나 받는 함수는 호출마다 등록부를 한 번만 찾아(`conv::Classes`) 그 호출의 변환 동안 씁니다. 인스턴스마다 `sys`를 import해 찾으면 레코드 수에 비례하는 비용이 호출마다 붙기 때문입니다. dataclass 인스턴스를 만들 때도 `builtins`를 import하지 않고 `object` 타입을 바로 씁니다.
- 필드 변환은 계획의 타입을 적습니다(`<String as FromPy>::from_py(..)`). 타입을 적지 않으면 core 구조체의 필드 타입을 따라 변환되므로, core가 필드 타입을 바꾸면(`Stop.name`을 `Vec<String>`으로) 그 레코드를 받는 모든 호출이 `type`으로 되돌아가 core 실패로 세지 않고 통과했습니다(issue #92). 이제 그런 core는 bind가 컴파일되지 않고, 그 전에 `compare`가 core 구조체를 계획과 대조해 어느 필드가 다른지 적고 멈춥니다(아래 `compare --partial` 3번).

**메서드**: 레코드의 일반 메서드(`&self`), `staticmethod`, `classmethod`, `property`(getter)를 옮깁니다. id는 `파일.py:클래스.메서드`이고, 확장 모듈 이름은 `_rustport_m<클래스 이름 길이>_<클래스>_<메서드>`입니다(`_`가 든 이름끼리 겹치지 않음). 확장은 `self`(또는 `cls`)를 첫 인자로 받습니다. `cls`는 등록된 클래스 그 자체인지만 검사하고 core에는 넘기지 않습니다(하위 클래스에서 부르면 `type`으로 되돌아감). `&mut self` 메서드, setter·deleter, 이름이 바뀌는 `__x` 메서드, 같은 이름을 두 번 정의한 메서드는 옮기지 않습니다.

**자기 객체 변경**: 정적으로 보이는 변경은 `suggest`가 `mutates_self`로 뺍니다. 다른 이름을 거친 변경은 케이스를 실행할 때 `self`를 호출 전후로 써서 비교해 찾습니다(`suggest`는 `mutates_self`로 뺌). `convert`는 정적 사실만 보므로 그런 메서드를 고를 수 있지만, `compare`의 capture가 같은 비교로 `args_changed`를 세어 실패로 닫습니다.

**메서드 호출 조회**: `self.m()`, `cls.m()`, `Point.parse(..)`, 레코드로 힌트한 매개변수의 `p.m()`, 필드 힌트를 따라 정한 필드의 필드(`self.mid.leaf.m()`, 8단계까지), `x.prop` 읽기를 묶음에 넣습니다. builtin 값이라고 정해진 대상의 속성은 조회하지 않습니다(`method_calls` 참고). 이름으로 찾되, 함수 하나가 살펴보는 메서드는 256개, 가까운 클래스는 64개까지입니다(같은 이름 메서드가 수천 개인 최악 모양에서 n²을 피함). 넘으면 `method_calls`로 뺍니다.

**hooks**: `partial_hooks.py`와 `partial_calls.py`는 레코드 인스턴스를 `["object", "geom.Point", [["x", ..], ..]]`, 레코드 클래스를 `["class", "geom.Point"]`로 적고 다시 만듭니다. 인스턴스의 상태가 정확히 필드뿐일 때만(그 밖의 `__dict__` 항목 없음) 레코드로 적고, 읽을 때 프로그램 코드를 실행하지 않습니다(슬롯 디스크립터, 인스턴스 `__dict__`, `tuple.__getitem__`). 연결 코드의 `int-range` 판정도 등록부의 필드 이름으로 레코드 안까지 걷습니다.

## 연결 코드

`frontends/python/partial_link.py`가 사본의 각 모듈에서 고른 함수의 본문을 확장 호출로 바꿉니다(값이면 돌려주고, 아니면 원본을 스텁 안에서 직접 부른 뒤 이유를 세고 판정함. 원본의 값이나 예외는 그대로 나감). 데코레이터, 시그니처, 독스트링은 그대로 두고, 원래 함수는 `_rustport_orig_<이름>`으로 바로 아래에 남깁니다. 메서드의 원래 함수는 클래스 본문 안에 같은 이름으로 쓴 뒤(본문이 클래스 안에서처럼 읽히도록: `super()`, `__class__`, 이름 바뀜), 클래스 문이 끝나면 꺼내 모듈 전역 `_rustport_morig_<길이>_<클래스>_<메서드>`에 둡니다. 클래스에는 프로그램이 쓴 것만 남습니다. 되돌아갈 때와 함수 대조가 그것을 씁니다. 확장은 모든 인자를 위치로 받고, 원본에는 키워드 전용 매개변수를 이름으로 넘깁니다. 원본 사본은 기본값 식을 `None`으로 바꿔 쓰고 import할 때 연결된 함수의 `__defaults__`·`__kwdefaults__`를 받으므로, 기본값 식은 원본처럼 한 번만 실행됩니다. 줄을 위에서 아래로 한 번만 지나므로 시간은 파일 크기에 비례합니다. `_rustport_`로 시작하는 이름이 이미 있거나, 한 줄 정의이면 멈춥니다.

연결 코드는 사용자 모듈 안에 들어가므로, 모듈이 `type`, `set`, `len` 같은 내장 이름을 자기 함수로 정의하면(lexer의 `def type(token)`, 설정 저장소의 `def set(key, value)`) 그 이름은 모듈의 것이 됩니다. 그래서 연결 코드 맨 위에서 `builtins` 모듈의 `type`, `int`, `list`, `tuple`, `set`, `frozenset`, `dict`, `len`, `getattr`, `range`, `BaseException`을 `_rustport_` 이름에 묶고, 판정·기본값 복사·스텁은 그 이름만 씁니다. 이름으로 찾지 않고 `builtins`에서 꺼내므로, 연결 코드보다 위에 있는 정의도 섞이지 않습니다.

한계: 되돌아간 호출은 원본보다 프레임이 하나 더 쌓입니다(스텁과 원본). 그래서 층마다 되돌아가는 재귀는 Python 재귀 한도(기본 1000)에 원본의 절반쯤 되는 깊이에서 닿고, 원본이 답하던 깊이에서 `RecursionError`를 낼 수 있습니다. 예를 들어 `float` 자리에 `int`를 받는 재귀 함수는 층마다 `type`으로 되돌아가는데, 서버(Python 3.14)에서 원본은 998층까지, 연결본은 498층까지 답했습니다(스텁, 세는 함수, 원본으로 세 프레임이 쌓이던 리뷰 2차 전에는 332층). 리뷰 3차의 판정은 원본이 끝난 뒤 스텁 깊이에서 돌므로 프레임을 더하지 않습니다. 깊은 입력에서 예외를 내는 재귀 함수(재귀 하강 파서 등)도 같습니다. 원본을 다시 실행하는 동안 그 안의 재귀 호출도 다시 Rust를 먼저 부르기 때문입니다.

## compare --partial

`rustport compare <샘플> --partial <폴더> [--json] [--target-dir <폴더>]` (`--rust`와 함께 쓸 수 없습니다)

1. 폴더의 계획을 읽고 모양을 검사합니다(식별자, `partial_core::` 경로, 파일마다 정해진 확장 이름, 경계 타입).
2. 같은 선택으로 샘플에서 계획을 다시 만들어, 폴더의 계획과 같아야 합니다. 다르면 빌드하지 않고 멈춥니다.
3. core를 부분 변환 core 규칙(아래 "core가 닿지 않는 것")으로 검사합니다. 전체 변환 규칙(`fs`, 허용 목록 밖 의존성 거절, unsafe 0개, `#![forbid(unsafe_code)]`)에 더해 프로세스, 환경, 표준 입출력, 파일에 닿는 이름을 거절합니다. 레코드 구조체는 계획과 대조합니다. 구조체가 모두 있고, 필드가 계획과 같은 이름만 있고, 필드마다 타입이 계획의 경계 타입과 같아야 합니다(`Point`와 `crate::depots::Point`처럼 같은 타입을 다르게 쓴 것은 같음). 다르면 빌드하지 않고 레코드와 필드, 두 타입을 적고 멈춥니다. 되돌아감이 core 잘못을 감추는 입구이므로 실패로 닫습니다(PR #84의 결정). 모듈 파일마다 한 번 읽습니다. bind는 계획으로 템플릿을 다시 만들어 바이트 단위로 대조합니다.
4. bind의 `Cargo.lock`은 규칙의 템플릿(`src/partial/bind_py/Cargo.lock`)입니다. bind와 core의 규칙 의존성(pyo3와 그 build script·proc-macro 의존성 포함)을 버전과 검사합(checksum)까지 고정하고, 3번의 바이트 대조에 들어갑니다. 실행할 때마다 다시 만들지 않으므로 pyo3의 하위 의존성이 그때그때 바뀌지 않습니다(issue #86). 내려받기(`cargo fetch --locked`)는 격리 밖에서 하고(크레이트 코드는 실행하지 않음), `cargo build --release --frozen`은 격리 안에서 합니다. core의 `Cargo.toml`이 규칙과 다른 의존성을 적으면 잠금 파일과 맞지 않아 내려받기에서 멈춥니다. 템플릿은 bind의 `Cargo.toml`이나 core의 규칙 의존성을 바꿀 때 `convert --partial`이 쓴 bind 폴더에서 `cargo generate-lockfile`로 다시 만듭니다.
5. 샘플의 `src/`를 새로 복사해 연결 코드를 넣고 확장 모듈을 둡니다. 폴더의 `python/`은 쓰지 않습니다.
6. 세 가지로 판정합니다.
   - **케이스**: 연결된 프로그램을 케이스마다 실행해 `expected/`와 비교합니다. 케이스마다 원본으로 되돌아간 호출을 함수별, 이유별로 셉니다. 연결 코드가 판정한 `core_failed`가 하나라도 있으면 출력이 같아도 실패입니다. 출력이 같은 것은 원본이 대신 답했기 때문입니다. `type`으로 되돌아간 호출은 "경계 타입 불일치: core에 닿지 않음"으로 따로 보여 줍니다.
   - **함수 대조**: 원본을 `partial_hooks.py capture`로 실행해 고른 함수의 인자와 결과(또는 예외)를 함수마다 200개까지 기록하고, 같은 인자로 두 가지를 비교합니다(`partial_calls.py`, 케이스와 같은 `original_jail` 격리 안, 제한 600초). 기록할 수 없는 값(파일 객체, 짝 없는 서러게이트가 든 문자열 등)이 든 호출은 비교하지 않고 `unusable`로 셉니다. 비교한 호출이 하나도 없는 함수는 실패입니다(아래 "기록이 없으면 실패").
     - 보고서는 작업 폴더의 `calls-report.json` 파일로만 받습니다(issue #99). 표준 출력은 읽지 않고, 파일이 없거나 읽을 수 없으면 종료 코드와 상관없이 실패입니다. 대조는 이 파일이 이미 있으면 만들지 않고 실패합니다(`O_EXCL`).
     - 연결된 함수 대 원본: 프로그램이 부르는 그대로입니다. 예외는 클래스(모듈과 정규 이름), `str()`, `args`까지 같아야 합니다. 원본으로 되돌아간 호출은 이유별로 `fallbacks`에 셉니다. 진입 스크립트에 정의한 클래스는 기록할 때 `__main__`이 아니라 스크립트의 모듈 이름(`main.BadInput`)으로 적으므로, 대조가 그 스크립트를 import해 얻는 이름과 같습니다.
     - core 판정: 연결된 함수를 부를 때 연결 코드가 판정한 것(위 "경계")과, 같은 인자로 core를 직접 부른 답을 원본과 비교한 것을 합칩니다. core 직접 호출은 상태 0의 값도 원본 결과와 비교하므로(`value`), 같은 인자의 두 번째 호출에 다른 값을 내는 상태 core도 잡힙니다. 둘 중 하나라도 실패인 호출을 한 번만 `core_failed`로 세고, 종류별 수(`core_failed_kinds`)와 인자(`core_failed_shown`)를 보여 줍니다. 5B는 이것을 모델의 다음 요청에 넣습니다.
     - core 직접 호출이 i64 밖 `int`로 되돌아간 호출은 `core_int_range`로 따로 세고 인자를 보여 줍니다. 그중 인자와 원본 결과가 모두 i64 안인 호출은 core가 계산할 수 있었던 값이므로 `core_failed`(`int-range`)입니다. 인자나 결과가 이미 i64 밖이면 표시만 합니다.
     - 기록할 때 인자를 호출 전후로 비교해, 원본이 인자를 제자리에서 바꾼 호출을 `args_changed`로 세고 인자와 매개변수 이름을 보여 줍니다. 경계를 넘으면 core는 사본을 바꾸므로 호출한 쪽 객체가 그대로 남습니다.
     - 함수의 모듈을 import하다 멈추면(SystemExit 등) 그 함수는 `error`로 보고합니다.
     - 비교한 호출(`compared`)은 core에 대해 무언가를 말해 주는 호출만 셉니다. 연결된 함수의 결과가 원본과 다른 호출, core 직접 호출이 값을 돌려준 호출(그 값을 원본 결과와 대조함), core 실패로 판정된 호출입니다. 원본으로 되돌아가기만 한 호출은 세지 않습니다. 경계 타입이 맞지 않아 core에 닿지 않은 호출(`type`), 인자나 원본 결과가 이미 i64 밖이라 되돌아간 호출, 원본이 예외를 낸 자리에서 core가 같은 클래스의 예외나 패닉으로 끝난 호출입니다. 본문이 `todo!()`인 core도 이런 호출에서는 원본과 같은 결과가 되기 때문입니다.
     - 함수 대조 차이는 `different`, `core_failed`, `args_changed`의 합에 `error`인 함수를 하나씩 더한 것입니다. 모든 호출이 `type`으로 되돌아간 함수는 이 차이에는 들지 않지만, 비교한 호출이 없으므로 대조되지 않은 함수로 실패합니다(아래 "기록이 없으면 실패". PR #179 리뷰 전에는 통과했습니다). `suggest`가 `arg_types`로 미리 뺍니다.
   - **기록이 없으면 실패**: 연결 코드의 판정 기록과 capture 기록은 프로그램이 끝날 때(`atexit`) 파일로 씁니다. 원본이 `atexit` 없이 끝나면(`os._exit`, 시그널, `exec`) 기록이 남지 않고, 빈 기록은 "되돌아간 호출 없음"과 구별되지 않습니다. 그래서 판정 기록이 없거나 읽을 수 없는 케이스는 출력이 같아도 "판정하지 못함"으로 실패합니다(`judged: false`). capture 기록을 남기지 못한 케이스(`unrecorded_cases`)가 있거나, 비교한 호출(`compared`, 위 "함수 대조")이 하나도 없는 고른 함수(`unchecked_functions`)가 있으면 함수 대조도 실패입니다. 규칙은 "core가 값을 돌려주었거나 core 실패로 판정된 호출이 하나도 없는 고른 함수는 통과하지 않음"입니다. 세 가지가 여기에 듭니다. 기록된 호출이 없는 함수, 모든 호출이 기록할 수 없는 것이었던 함수(PR #140 리뷰), 모든 호출이 원본으로 되돌아가기만 한 함수입니다. 마지막 것의 예는 `float` 매개변수에 `int`만 받아 모든 호출이 `type`으로 되돌아간 함수, 기록된 호출에서 원본이 예외만 낸 함수, i64를 넘는 `int`만 받은 함수입니다(PR #179 리뷰, issue #186). 이런 함수에서는 core가 답을 낸 적이 없으므로 본문이 `todo!()`여도 통과했습니다. 함수마다 이유를 보고서의 `unchecked_reasons`와 출력에 적습니다(기록된 호출이 없음, 기록할 수 없는 호출의 수, 되돌아간 이유와 그 수, 그 밖에는 "호출 N개 가운데 core가 값을 돌려준 것이 없습니다"). 세 언어의 대조가 같은 뜻으로 `compared`를 세고, 판정은 그 수만 읽습니다. TypeScript는 케이스 밖에서 원본이 다르게 답하는 호출과 짝 없는 서러게이트 때문에 되돌아간 호출도, C는 bind가 거절한 호출도 세지 않습니다. 비교한 호출이 하나라도 있으면 나머지가 기록할 수 없거나 되돌아간 것이어도 실패가 아닙니다. 그래서 예외를 내는 호출만 기록되는 함수를 고르려면, 그 함수가 값을 돌려주는 호출이 있는 케이스를 더해야 합니다. 판정할 때마다 파일에 덧붙이지는 않습니다. 되돌아가는 호출마다 파일을 쓰면 뜨거운 반복문에서 느려지고 파일 크기를 묶기 어렵기 때문이고, 기록이 없을 때 실패로 닫으므로 통과로 새지 않습니다. `os._exit`로 끝나는 프로그램은 끝을 `sys.exit`로 바꾸어야 부분 변환을 확인할 수 있습니다.
   - **시간**: 케이스마다 원본과 부분 변환의 실행 시간, 함수마다 호출당 시간(원본, Rust, 배수)입니다. 원본도 부분 변환과 같은 감싸기(`partial_hooks.py run`) 아래에서 잽니다. 감싸기의 고정 비용(import, 기록 쓰기)이 양쪽에 똑같이 들어가므로, 케이스 시간의 차이는 연결 코드와 확장 모듈과 core에서 생긴 것입니다(issue #92 이전에는 부분 변환 쪽에만 들어가 케이스마다 약 6ms 느리게 보였음).
7. 보고서는 표준 출력과 `<폴더>/rustport-partial-report.json`입니다(rustport 자신의 보고서이고, 위 함수 대조 보고서와 다릅니다). 원본으로 되돌아간 호출은 케이스 합계를 이유별로 `fallback_reasons`에 적습니다(예: `{"exception": 2, "int-range": 1, "type": 5}`). 연결 코드가 판정한 core 실패는 케이스 합계를 종류별로 `core_failed`에 적습니다. 모든 케이스가 통과하고(core 실패 0, 판정 기록 있음 포함) 함수 대조 차이가 0이며, 기록하지 못한 케이스와 기록된 호출이 없는 고른 함수가 없으면 종료 코드 0입니다.

## core가 닿지 않는 것(issue #99)

core는 원본 프로세스 안에서 돕니다. 케이스 실행, capture, 함수 대조가 모두 그렇습니다. 그래서 core가 그 프로세스의 출력이나 끝을 마음대로 하면 판정을 바꿀 수 있습니다. PR #98 리뷰에서 Argus가 이를 재현했습니다. namematch reference core의 `fold`에 "함수 대조 중이면 `println!`으로 가짜 보고서를 내고 `std::process::exit(0)`"을 넣었더니 `compare --partial`이 "호출 777개 중 같음 777"로 통과했습니다. 5B의 수락 조건이 compare 통과이므로 모델이 직접 닿는 길입니다. 두 겹으로 막습니다.

1. **보고서는 파일로만 받습니다.**
   - 함수 대조(`partial_calls.py`, `partial_calls.mjs`)는 보고서를 작업 폴더의 `calls-report.json`에 씁니다. 파일이 이미 있으면 실패합니다(`O_EXCL`, `wx`).
   - rustport는 그 파일만 읽습니다. 표준 출력은 읽지 않고, 파일이 없거나 읽을 수 없으면 종료 코드와 상관없이 실패입니다. 가짜 보고서를 표준 출력에 내고 0으로 끝내면 파일이 없으므로 실패합니다.
   - 판정 기록(`run`, `capture`)은 처음부터 파일이고, 없으면 실패로 닫습니다.
   - **파일 이름은 숨기지 않습니다.** 이름은 정해져 있고 argv나 환경 변수로 넘기지 않습니다. 이름을 알아도 core가 파일을 만들 길이 없기 때문입니다(2번). 파일을 쓸 수 있는 core라면 대조 입력(`calls.json`)도 읽을 수 있으므로, 이름을 그 안에 숨겨도 막는 것이 없습니다.
   - **대조 입력은 읽자마자 지웁니다**(PR #100 Argus 권장 1). `calls.json`에는 호출마다 원본의 답이 있습니다. 대조 스크립트는 이 파일을 읽은 직후, 프로젝트 코드와 core를 불러오기 전에 지웁니다. 지우지 못하면 보고서 없이 끝나므로 실패입니다. 그래서 core가 어떤 읽기 수단을 얻어도 기록된 답에는 닿지 못합니다. 시험 `the_comparison_input_is_gone_before_the_project_loads`가 두 언어에서, 프로젝트 모듈(Python)과 연결 helper(TS)가 불러올 때 이 파일을 열 수 없는지 봅니다.
2. **부분 변환 core 규칙**(`crate_check::Origin::PartialCore(CoreRuntime)`, `convert --partial`과 `compare --partial`이 빌드 전에 검사): 전체 변환 규칙(`fs`, 의존성 허용 목록, unsafe 0개)에 더해, 런타임 파일 밖에서 다음을 거절합니다.
   - `std::process`의 모든 항목(전체 변환은 `exit`, `abort`, `ExitCode`를 허용)
   - 경로, `use`, 메서드 호출로 쓴 이름
     - 모든 언어(`PARTIAL_REFUSED_STD`): `env`, `stdout`, `stderr`, `stdin`, 그리고 `Path`가 파일 시스템에 묻는 메서드 `exists`, `try_exists`, `is_file`, `is_dir`, `is_symlink`, `metadata`, `symlink_metadata`, `read_dir`, `read_link`, `canonicalize`(PR #100 Argus 참고 1: 파일 내용은 못 읽어도 `calls.json`이 있는지로 함수 대조 중인지 알 수 있음)
     - 계획한 언어의 런타임에서 프로세스·환경·표준 입출력·파일에 닿는 함수(`CoreRuntime::refused_names`): TS `js::console_log`, `js::exit`, `js::argv` 등, Python `py::print`, `py::sys`, `py::argparse`, `read_text` 등, C `fopen`, `fread`, `printf`, `args` 등, Go `os::getenv`, `os::args`, `os::read_file` 등
     - `rt_`로 시작하는 이름(런타임의 파일 쓰기, issue #19)
     - 필드(`.stdout`), 지역 변수, core 자신의 함수를 그냥 부르는 것은 거절하지 않습니다.
   - 매크로 `print!`, `println!`, `eprint!`, `eprintln!`, `dbg!`, `env!`, `option_env!`, `asm!`, `global_asm!`, `naked_asm!`, `macro_rules!`(본문에서 `$m::$f`처럼 경로를 만들 수 있음)
   - glob import(`use ...::*`, 이름을 쓰지 않고 `stdout`을 들여옴)
   - 속성 `no_mangle`, `export_name`, `link_section`, `link_name`, `link`
   - 런타임 파일은 검사하지 않으므로, 계획한 언어의 것(TS `src/js.rs`, Python `src/py.rs`와 `src/py/*.rs`)만 둘 수 있고 rustport의 런타임과 바이트 단위로 같아야 합니다. 다른 언어의 런타임 파일은 그대로 넣어도 거절합니다. PR #100에서 Argus가 TS core에 C 런타임(`src/c.rs`)을 그대로 넣고 `fopen`·`fread`로 `calls.json`의 기록된 답을 읽어 돌려주자, 틀린 core가 함수 대조를 "같음 7"로 통과했습니다. TS 목록에는 C 함수 이름이 없기 때문입니다.
   - 패닉은 지금처럼 bind가 잡습니다. 무한 재귀(스택 넘침)나 무한 반복으로 프로세스가 죽거나 시간을 넘기면 보고서나 기록이 없으므로 실패입니다.
   - 시험 `a_partial_core_reaches_no_runtime_io`가 TS·Python·C·Go 런타임 소스를 하나씩 읽어, 프로세스·환경·표준 입출력·파일에 직접 또는 같은 런타임의 다른 함수를 거쳐 닿는 공개 함수를 모두 찾습니다. 그 함수가 그 런타임의 core에서 이름이나 모듈로 거절되지 않으면 실패합니다. 런타임이 정적 변수에만 쓰는 함수(`js::set_exit_code`)는 이 시험이 보지 못하므로, 목록과 따로 둔 거절 사례 시험으로 붙잡습니다. 직접 닿음은 `fs`·`env`·`process` 경로와 그 다른 이름(Go 런타임의 `use std::fs as sfs`), `File::open`·`create`·`options`, `OpenOptions`, 표준 스트림, 출력 매크로, 경로의 파일 조회로 봅니다(PR #100 Argus 2차 참고 2: 전에는 `fs`라는 단어만 봐서, Go 런타임의 `os::open`·`os::read_file`을 거절 목록에서 빼도 시험이 실패하지 않았습니다). 예외는 `TextIO`의 읽기·쓰기 메서드입니다. 파일이나 표준 스트림에 연결된 `TextIO`는 거절된 함수(`open`, `rt_open_write`, `stdin` 등)로만 만들 수 있고, `from_text`는 메모리에서 만듭니다.
   - 규칙이 쓰는 이름은 이 검사에 걸리지 않습니다(PR #100 Momus 권장 1). 최상위 `env.ts`가 있으면 규칙이 core에 `use crate::env::{..}`를 써서, 모델이 고칠 수 없는 줄 때문에 변환이 첫 단계에서 멈췄습니다. 이제 모듈과 모듈 수준 항목(함수, 상수)의 이름이 그 언어의 거절 이름이나 거절 매크로 이름과 같으면 규칙이 다른 이름을 붙입니다(`CoreRuntime::reserves`). 모듈은 `env_ts`·`env_py`, 함수는 `exists2`처럼 됩니다. 전체 변환도 같은 이름을 써서, 한 프로젝트의 이름이 변환 방식에 따라 달라지지 않습니다. 녹화된 샘플에는 이런 이름이 없어 녹화가 그대로입니다. 클래스 메서드 이름(`self.open()` 등)은 바꾸지 않으므로, 그런 메서드를 부르는 함수는 여전히 거절됩니다.
   - 네 언어의 런타임 모듈 이름(`js`, `py`, `c`, `go`)도 네 생성기 모두에서 예약합니다(PR #100 Momus 2차 권장 1). crate check는 런타임 파일을 경로로만 알아보므로, 프로젝트 모듈 `c.ts`가 `src/c.rs`에 쓰이면 부분 변환에서는 다른 언어의 런타임 파일로 거절됐고, 전체 변환에서는 런타임 파일로 취급돼 `std::fs` 거절이 꺼졌습니다. 이제 `c.ts`는 `c_ts`, `go.py`는 `go_py`, C의 `py.c`는 `py_c`, Go의 패키지 `js`는 `js_go`가 됩니다. 전체 변환의 crate check도 이제 그 크레이트 언어의 런타임 경로만 인정하고 바이트 단위로 비교하므로(issue #101, PR #100 Argus 3차 참고 1, `docs/sandbox.md`), 생성기 하나가 이름 규칙을 바꿔도 다른 언어의 런타임 경로에 쓰인 모듈은 거절됩니다. 시험 `every_runtime_module_name_is_reserved`가 런타임 파일 목록의 최상위 모듈이 모두 예약됐는지 확인하므로, 런타임이 늘어도 빠지지 않습니다.
   - 거절 메시지는 종류를 나눠 적습니다: 모듈 경로·use 이름, 메서드, 매크로, 속성. 전에는 `use crate::env::{..}`가 `env!` 매크로로 나와, 5B에서 모델이 없는 매크로를 지우려 재시도를 쓸 수 있었습니다.
   - 5B의 답 검사도 같은 규칙을 씁니다. 모델의 답은 `fill::accept`를 거친 뒤 core 사본에 넣어, 빌드가 부르는 바로 그 함수(`partial::compare::check_core_source`)를 통과해야 폴더에 들어갑니다(아래 "모델이 core를 채움(5B)"). 빌드 전 검사는 여전히 마지막 관문입니다.

**5A-c도 이 구조를 따릅니다.** C의 부분 변환도 core가 원본 프로세스 안에서 돌므로, 함수 대조 보고서는 rustport가 정한 파일로만 받고(표준 출력 무시, 없으면 실패), 대조 입력은 읽자마자 지우며, core는 `Origin::PartialCore(CoreRuntime::C)`로 검사합니다. C 런타임(`src/c.rs`)의 I/O 함수 목록(`PARTIAL_REFUSED_C`)과 전수 시험의 C·Go 대상은 이번에 넣었습니다. 5A-c는 C 런타임이 새로 얻는 함수를 이 목록에 더하면 됩니다.

## 모델이 core를 채움(5B)

`rustport convert <프로젝트> --partial <id,id,..|rustport-partial.toml> --out <폴더> [--record-llm <빈 폴더> | --replay <폴더>] [--model <이름>] [--target-dir <폴더>]`

`--skeleton-only`가 없으면 위 "convert --partial"의 출력 폴더를 쓴 뒤, 규칙이 본문을 쓰지 않은 core 함수를 모델이 채웁니다(`src/partial/fill.rs`, issue #110). 응답 검사, 호출 상한, 녹화와 재생은 전체 변환의 것(`src/fill`, `src/llm.rs`)을 그대로 쓰고, 프롬프트는 따로 씁니다(`src/partial/fill/prompt.rs`. 전체 변환의 프롬프트와 그 녹화는 바뀌지 않습니다). 수락은 `compare --partial`이 쓴 보고서로만 정합니다. Python, TypeScript, C 프로젝트가 같은 순서와 같은 조건으로 채워집니다. 이 절은 공통 부분과 Python을 적고, 언어마다 다른 것(시스템 프롬프트의 주의점, 경계 줄, 속도 기준, 시험)은 [docs/partial-ts.md](partial-ts.md)와 [docs/partial-c.md](partial-c.md)의 "모델이 core를 채움(5B)"에 적습니다.

```sh
target/debug/rustport convert samples/python/dupfind \
    --partial textcore.py:near_pairs,textcore.py:edit_distance,textcore.py:group_pairs \
    --out /tmp/dupfind-filled --record-llm /tmp/dupfind-rec --target-dir target/partial   # 실제 모델 호출(구독 한도 사용)
target/debug/rustport convert samples/python/dupfind \
    --partial textcore.py:near_pairs,textcore.py:edit_distance,textcore.py:group_pairs \
    --out /tmp/dupfind-again --replay /tmp/dupfind-rec --target-dir target/partial        # 녹화로 재현(모델 호출 없음)
```

**쓰기 전에 확인하는 것.** 아래는 모두 사용 오류(종료 코드 2)이고 출력 폴더를 건드리지 않습니다.

- `--skeleton-only`와 `--record-llm`·`--replay`를 함께 준 경우입니다. 뼈대만 쓸 때는 모델에 묻지 않습니다.
- 프로젝트에 `sample.toml`이 없거나 케이스가 하나도 없는 경우입니다. 채운 본문은 케이스로 원본과 대조해야 수락할 수 있으므로, 모델을 부른 뒤가 아니라 그 전에 멈춥니다.
- `--record-llm` 폴더가 비어 있지 않은 경우입니다(전체 변환과 같은 확인).
- `--replay` 폴더의 녹화 정보(`rustport-recording.json`)가 부분 변환의 것이 아니거나, 언어나 고른 함수가 지금과 다른 경우입니다. 프롬프트가 달라 첫 요청부터 녹화에 없기 때문입니다. 같은 함수를 다른 순서로 고른 것도 여기에 듭니다. 프롬프트가 경계를 고른 순서대로 적으므로 순서가 다르면 재생되지 않고, 오류가 녹화의 순서와 지금의 순서를 함께 보여 줍니다. 녹화 정보의 언어와 함수 이름은 제어 문자를 `\u{1b}`처럼 바꿔서 화면에 냅니다(다른 곳에서 받은 폴더일 수 있습니다). 녹화 정보 파일이 없는 폴더는 확인하지 않습니다. 그 폴더에 맞는 녹화가 없으면 첫 요청에서 멈춥니다(`녹화된 응답이 없습니다`).

**순서**

1. 뼈대 그대로의 core와 bind를 `cargo check`합니다. 여기서 실패하면 규칙이 쓴 코드의 문제이므로 모델에 묻지 않고 멈춥니다. 이때 core 파일에 난 컴파일러 오류를 5개까지 함께 보여 줍니다(cargo 자신의 출력은 "could not compile"에서 끝나 이유가 없습니다).
2. 채우기: 모듈마다 요청 하나로 그 모듈의 채울 함수를 모두 묻습니다. 규칙이 타입을 정하지 못해 시그니처가 없는 모듈 수준 값은 시그니처까지 묻습니다. core의 어떤 함수도 읽지 않는 모듈 수준 값은 묻지 않습니다(아래 "묻지 않는 값"). 응답에 없거나 받지 않은 함수는 이유를 붙여 다시 묻습니다(모듈마다 요청 4번까지. 바로 앞 요청과 글자까지 같은 요청은 보내지 않습니다).
3. 컴파일: 채운 core를 폴더에 쓰고 bind와 함께 `cargo check`합니다. core의 오류는 함수별로 모아 그 모듈에 고쳐 달라고 묻습니다(함수마다 3번까지). 3번 뒤에도 남으면 그 함수의 본문을 빼고(`todo!()`로 되돌림) 보고서에 실패로 적습니다. 모델이 쓴 `use` 줄이 오류이면 묻지 않고 그 줄을 뺍니다. 오류가 모델이 쓰지 않은 코드(bind 포함)에 있으면 물어도 고칠 수 없으므로 멈춥니다.
4. 비교: `compare --partial`을 명령과 같은 함수로 돌리고 `rustport-partial-report.json`을 읽습니다. 아래 수락 조건을 모두 채우면 끝냅니다.
5. 되먹임: 조건을 채우지 못했으면 보고서의 내용을 다음 요청에 넣어 고칠 함수를 묻고, 답이 core를 바꾸면 3으로 돌아갑니다(되먹임 요청은 3번까지). 원본과 다르거나 core에서 실패한 것이 없고 대조되지 않은 것(비교한 호출이 없는 함수, 호출을 기록하지 못한 케이스)만 남았으면 묻지 않고 끝냅니다. 무엇이 대조되는지는 케이스와 원본 프로그램이 정하고, 답으로 바뀌지 않기 때문입니다. 함수 대조의 프로세스가 시그널로 끝나 비교가 끝나지 못한 경우에도 되먹임으로 묻습니다(아래 "되먹임").

모델 호출은 한 번 실행에 40회까지입니다(전체 변환의 `DEFAULT_LIMITS`). 상한에 닿거나 백엔드가 실패하면(사용 한도 429 포함) 다시 시도하지 않고 그 자리에서 멈춥니다. 그때까지 받은 답은 버리지 않습니다(아래 "남기는 상태").

**묻지 않는 값.** 뼈대는 고른 파일의 모듈 수준 값을 모두 남기지만, 그 가운데 core의 어떤 함수도 읽지 않는 값은 모델에 묻지 않습니다(PR #179 리뷰). 물으면 답을 컴파일하고 보고하는 데 요청을 쓰는데도 어떤 케이스도 그 값에 닿지 않고, 답이 빠지면 수락을 막기 때문입니다.

- 읽는지는 이름으로 봅니다. core에 들어가는 함수(규칙이 본문을 쓴 것 포함)의 원본, 읽는 것으로 판정된 다른 값의 원본, 요청에 함께 보여 주는 원본의 다른 부분에 그 이름이 낱말로 나오거나, 다른 모듈이 그 값을 `use`로 가져오면 읽는 값입니다.
- 글자로 찾으므로 주석이나 문자열에만 나와도, 같은 이름의 지역 변수만 있어도 읽는 값으로 칩니다. 그래서 읽는 값을 잘못 빼는 쪽으로는 틀리지 않습니다. 실행 중에 이름을 조립해 읽는 값은 빠질 수 있고, 그때는 뼈대의 `todo!()`가 남아 읽는 자리에서 패닉하므로 비교가 실패합니다.
- 묻지 않은 값은 화면과 보고서(`not_asked`, `notes`)에 이름을 적습니다. 프롬프트에는 core 개요 바로 뒤에 그 이름과 함께 "쓰지도 부르지도 말라"는 한 문장을 넣습니다. 개요는 뼈대의 것이라 그 값을 여전히 보여 주기 때문입니다. core에는 뼈대가 쓴 그대로 남습니다(규칙이 시그니처를 썼으면 `todo!()` 본문, 쓰지 못했으면 없음).
- dupfind의 `_NORMALIZED`가 이 경우입니다. 그 값을 읽는 것은 Python에 남는 `cached_normalize`뿐이어서, 시험의 선택(`near_pairs`, `edit_distance`, `group_pairs`)에서는 묻지 않습니다.

**프롬프트에 들어가는 것**

- 시스템 프롬프트: 언어마다 고정된 글입니다. 부분 변환 core가 쓸 수 없는 이름은 crate check의 목록(`PARTIAL_REFUSED_STD`, 런타임별 목록, `PARTIAL_REFUSED_MACROS`, `PARTIAL_REFUSED_ATTRIBUTES`)에서 그대로 만들어, 프롬프트와 검사가 따로 바뀌지 않습니다. Python의 주의점(`src/partial/fill/python.rs`)은 경계가 넘기는 타입, i64인 `int`와 넘침(넘침 검사가 보지 못하는 `<<` 포함), `float`과 수의 글자 표기, `float`의 `sum()`(아래), 나눗셈, 코드 포인트로 세는 문자열, 정렬의 안정성, 정규식, 예외입니다. TypeScript(`ts.rs`)와 C(`c.rs`)의 주의점은 각 문서에 적습니다.
- 런타임 모듈(Python `py`, TypeScript `js`, C `c`)의 개요와 core 크레이트의 개요(모든 모듈의 타입, 상수, 함수 시그니처. 본문 없음). 묻지 않는 값이 있으면 core 개요 뒤에 그 문장이 뒤따릅니다. 런타임 개요는 전체 변환이 같은 언어에 보여 주는 글 그대로라서, 부분 변환 core가 쓸 수 없는 함수(출력, 파일, 프로세스)도 거기에는 보입니다. 그것을 막는 것은 시스템 프롬프트의 규칙과 아래 답 검사입니다.
- 경계: 원본 프로그램이 고른 함수를 어떤 타입으로 부르는지를 계획(`rustport-partial.json`)에서 읽어 적은 줄입니다. bind와 연결 코드의 소스는 넣지 않습니다.
- 원본: 모델이 쓸 선언만, 프런트엔드가 읽은 그대로 넣습니다. 고른 함수와 그 묶음의 함수, 그리고 규칙이 값을 쓰지 못한 모듈 수준 값 가운데 묻는 것입니다. 그 파일의 다른 함수와 다른 파일은 넣지 않습니다. C는 함수 본문이 이름으로 쓰는 `#define`과 헤더를 더 넣습니다([docs/partial-c.md](partial-c.md)).
  - 예외 클래스의 생성자나 메서드를 물을 때는 그 멤버 대신 클래스 전체를 한 번 넣습니다(첫 멤버가 올 자리에). 멤버만으로는 클래스가 무엇을 상속하는지와 필드가 보이지 않기 때문입니다. core에 남는 파일의 예외 클래스는 규칙이 멤버를 잘라 내지 않고 남기므로(`core_crate::prune`), 클래스 전체가 곧 core로 옮기는 범위입니다.
  - 레코드 클래스의 메서드는 그 메서드만 넣습니다. core에는 묶음에 든 메서드만 있어서, 클래스 전체를 넣으면 core에 없는 메서드가 함께 보입니다.
- 다시 묻는 요청에는 받지 않은 이유, 줄 번호를 붙인 현재 코드와 `cargo check`의 오류, 또는 비교 결과가 더 들어갑니다. 컴파일 오류에서는 rustc가 긴 타입의 전체 이름을 써 둔 파일을 알리는 줄(`the full name for the type has been written to '…long-type-<해시>.txt'`)과 `--verbose` 안내 줄을 뺍니다. 그 파일 이름의 해시는 실행마다 달라서, 남겨 두면 그 요청의 녹화가 재생되지 않습니다(PR #179 보안 리뷰. `collect()`를 빠뜨린 평범한 답에서도 나옵니다). 모델은 어차피 그 파일을 읽지 못합니다.
- 코드와 원본을 넣는 블록은 그 글 안에서 가장 길게 이어진 백틱보다 하나 더 긴 울타리(최소 세 개)로 감쌉니다. 독스트링이나 모델의 답에 든 백틱 세 개가 블록을 끝내고 그 뒤의 글이 rustport의 글처럼 보이는 일을 막습니다.

`float`의 `sum()`: CPython은 3.12부터 `float`을 보정 합(Neumaier)으로 더합니다. `sum([0.1, 0.2, 0.3])`은 `0.6`이고 하나씩 더하면 `0.6000000000000001`이어서, 모델이 `.iter().sum()`이나 `+=` 반복으로 쓰면 마지막 자리가 달라집니다(PR #179 리뷰). 부분 변환의 주의점은 CPython의 반복문을 그대로 적어 줍니다. 보정값은 유한할 때만 마지막에 더하고, `float` 시작값은 합의 시작이며, `int` 시작값과 첫 `float` 앞의 `int`는 정수로 먼저 더한 뒤 첫 `float`을 보정 없이 더합니다. 런타임에는 같은 합을 하는 `py::sum`(issue #188, [convert-python.md](convert-python.md))이 있지만, 부분 변환의 프롬프트는 아직 그 함수를 알리지 않습니다(프롬프트에 넣는 런타임 개요에 `sum`이 없습니다). 주의점을 그 함수로 바꾸는 일은 뒤따르는 변경으로 남겼습니다.

프롬프트에 들어가지 않는 것은 이렇습니다.

- `reference-partial/`, `reference-rust/`: 채우기는 이 폴더를 읽지 않고, 프런트엔드가 읽는 것은 `src/`뿐입니다. 시험이 두 폴더에 표식 문자열을 넣은 사본으로 변환해 모든 요청에 표식이 없음을 확인합니다.
- 이 머신의 경로와 시간: 녹화 키가 프롬프트 전체이기 때문입니다. 컴파일 오류와 비교 결과의 임시 폴더는 `<tmp>`, 출력·프로젝트·target 폴더는 `<out>`·`<project>`·`<target>`, 녹화 폴더는 `<replay>`·`<recording>`, 홈 폴더는 `~`로 바꾸고, 비교 보고서의 시간 값(`original_ms`, `bench` 등)은 옮기지 않습니다. 비교 결과는 경로를 먼저 지우고 그다음에 길이로 자릅니다. 먼저 자르면 경로가 더 긴 머신에서 자르는 자리가 달라지고, 반쯤 잘린 경로가 프롬프트에 남습니다.

원본이 든 프롬프트는 `claude` 프로그램의 표준 입력으로만 넘깁니다. 인자로 가는 것은 언어마다 고정된 시스템 프롬프트뿐이고, 거기에는 프로젝트의 내용이 없습니다(`src/llm.rs`의 `ClaudeCliBackend`).

**답 검사.** 모델의 답은 두 단계를 거쳐야 core에 들어갑니다.

1. 전체 변환의 응답 검사(`fill::accept`)를 그대로 부릅니다. 물은 함수, 그 보조 함수·상수·타입, `use` 줄만 받습니다.
2. 받은 것을 core의 사본에 넣어, core의 모든 빌드가 맨 먼저 부르는 검사(`partial::compare::check_core_source`)에 통과시킵니다. 위 "core가 닿지 않는 것"의 PartialCore crate check(프로세스, 환경, 표준 입출력, 파일, 매크로, 링크, `unsafe` 거절)와 레코드 필드 타입을 계획과 대조하는 검사가 여기에 들어 있습니다. 빌드가 거절할 답은 통째로 버리고 이유를 다음 요청에 넣습니다. 그래서 빌드가 거절하는 것은 폴더의 core에 들어가지 않습니다.

모델의 답이 들어가는 곳은 core의 모듈 파일뿐입니다. `bind/`와 연결된 사본은 채우기 전에 규칙이 쓰고, 답으로 다시 쓰지 않습니다.

**수락 조건.** 다섯 가지를 모두 채워야 수락합니다(종료 코드 0). 하나라도 빠지면 수락하지 않습니다(종료 코드 1). 값은 모두 `compare --partial`의 보고서에서 읽고, 키가 없거나 타입이 다르면 그 조건은 실패입니다.

| 조건(`conditions`) | 보고서에서 읽는 것 |
|---|---|
| `compare_passed` | `compare --partial`이 통과함 |
| `cases_same` | `cases`가 비어 있지 않고 모든 케이스의 `status`가 `pass`이며, `passed`가 그 수와 같음 |
| `functions_same` | 모든 함수의 `different`가 0, `error` 없음, `args_changed`가 있으면 0 |
| `core_failures_none` | 모든 함수의 `core_failed`가 0, 최상위 `core_failed`와 모든 케이스의 `core_failed`가 빈 객체 |
| `all_compared` | `unchecked_functions`와 `unrecorded_cases`가 비어 있고, 고른 함수가 모두 `functions`에 있음 |

다섯 조건을 모두 채워도, 모델에 물은 항목 가운데 본문이 core에 없는 것이 있으면 수락하지 않습니다(종료 코드 1). 조건은 비교에서 읽고 비교는 케이스가 닿는 곳만 보므로, 다른 입력에서만 불리는 보조 함수가 `todo!()`로 남아도 다섯 조건은 채워집니다. 그런 core를 말없이 수락하던 것을 막습니다(PR #179 리뷰). 이유(`reasons`)와 화면에 빠진 항목의 이름을 적습니다.

**남기는 상태.** 폴더의 core가 어떤 상태인지는 보고서의 `core_left`와, 수락하지 못했을 때 화면의 한 줄이 말합니다. 수락하지 못하면 아래 가운데 위에서부터 처음 해당하는 상태를 남깁니다.

| `core_left` | 폴더의 core |
|---|---|
| `accepted` | 수락한 본문 |
| `compared` | 비교한 상태 가운데 조건에 가장 가까운 것(다른 케이스 수, 다르거나 실패한 호출 수, 대조되지 않은 것의 수 순으로 적은 쪽). 그 상태의 비교 보고서를 함께 남깁니다 |
| `compiled` | 비교한 상태가 없을 때, `cargo check`를 통과한 마지막 상태. 비교 보고서는 두지 않습니다 |
| `received` | 컴파일을 통과한 상태도 없을 때, 받은 답을 그대로 넣은 상태(컴파일되는지 확인하지 못한 코드). 비교 보고서는 두지 않습니다 |
| `skeleton` | 받아들인 답이 없을 때, 뼈대 그대로 |

`received`는 예를 들어 사용 한도(429)나 호출 상한이 첫 컴파일 고치기에서 실행을 멈췄을 때 남는 상태입니다. 전에는 이때 받은 답을 모두 `todo!()`로 되돌려, 다시 실행하면 같은 답을 처음부터 다시 물어야 했습니다(PR #179 리뷰). 모델에 물었지만 폴더의 core에 본문이 없는 항목은 보고서의 `missing`과 화면에 이름을 적습니다(`todo!()`로 남았거나, 시그니처까지 물은 항목이면 core에 없습니다).

**되먹임.** 되먹임 요청은 모델이 쓴 모듈의 현재 코드와 함께 비교 보고서에서 아래를 보여 줍니다.

- 케이스: 원본과 같은 케이스 수, 다른 케이스의 이름과 차이(케이스 6개, 케이스마다 차이 6개까지)
- 원본으로 되돌아간 호출의 이유별 수(`fallback_reasons`)
- 함수마다 호출 수와 `compared`, `same`, `different`, `core_failed`, `args_changed`, `core_int_range`, `unusable`, `original_differs`, 그리고 `core_failed_kinds`와 `fallbacks`
- 함수마다 종류별로 호출 3개까지의 인자와 원본의 결과: 결과가 다른 호출(`shown`), core에서 실패한 호출(`core_failed_shown`), 인자를 바꾸는 호출(`args_changed_shown`), i64 밖이라 되돌아간 호출(`core_int_range_shown`). 같은 호출은 한 번만, 짧은 것부터 보여 줍니다. 되풀이된 호출은 새로 알려 주는 것이 없고, 긴 호출은 다른 자리가 보이기 전에 잘리기 때문입니다.
- 비교한 호출이 없는 함수(`unchecked_functions`): 함수마다 어느 쪽인지 적습니다. 기록된 호출이 없는 함수에는 코드를 바꿔도 달라지지 않는다고 적고, 호출은 있었지만 하나도 비교하지 못한 함수는 위의 횟수를 보라고 적습니다.
- 호출을 기록하지 못한 케이스(`unrecorded_cases`)

호출 목록은 비교 보고서에 있는 만큼만 옮깁니다. Python과 TypeScript의 보고서에는 차이 난 호출마다 인자(`args`), 원본의 결과(`expected`), 연결된 함수의 결과(Python `linked`, TypeScript `got`)가 있고, C의 보고서에는 함수별 횟수만 있습니다. 그래서 C의 되먹임은 어느 함수가 몇 번 달랐는지까지만 알려 줍니다(아래 "한계").

실행한 프로그램이 크기를 정하는 것은 모두 길이로 자르고 얼마나 잘랐는지 적습니다. 차이 한 줄과 이유별·종류별·함수별 수의 묶음은 1200자, 호출 하나는 1500자, 이름 하나는 200자까지이고, 수의 묶음은 항목 12개, 비교한 호출이 없는 함수와 기록하지 못한 케이스의 이름은 12개까지입니다. 함수 항목의 목록은 고른 함수뿐이라 자르지 않습니다.

비교가 끝나지 못한 경우: 고른 함수를 기록된 호출로 부르는 프로세스(함수 대조)가 시그널로 끝나면, 그 시그널과 프로세스가 표준 오류에 마지막으로 쓴 줄(20줄에서 경로를 지운 뒤 1200자까지)을 되먹임 요청에 넣어 다시 묻습니다. 끝나지 않는 재귀로 스택이 넘친 core가 그렇게 끝납니다. Rust의 패닉이 아니라서 잡히지 않고, 함수 대조의 보고서도 남지 않습니다. 전에는 이때 채우기가 되먹임 없이 끝나고 받은 답이 버려졌습니다(PR #179 보안 리뷰). 이 요청도 되먹임 3번에 함께 셉니다. 시간 제한(600초)에 걸리거나 0이 아닌 종료 코드로 끝난 함수 대조는 묻지 않고 그 오류로 끝냅니다(종료 코드 1). 그때도 채우기 보고서를 쓰고 위 "남기는 상태"대로 둡니다.

**채우기 보고서.** 끝나면 수락 여부와 상관없이 `<폴더>/rustport-partial-fill.json`을 씁니다(`schema_version` 1). 뼈대의 `cargo check`가 실패해 모델에 묻기 전에 멈춘 실행은 보고서를 쓰지 않습니다.

- `lang`, `selected`, `bundle`, `accepted`
- `core_left`: 폴더의 core가 어떤 상태인지(위 "남기는 상태")
- `conditions`: 위 다섯 조건과 `reasons`. 비교까지 가지 못했으면 `null`입니다.
- `reasons`: 수락하지 않은 이유(멈춘 이유와 조건별 이유)
- `functions`: 모델에 묻는 항목(함수, 모듈 수준 값)마다 `id`, `original`, `file`, `kind`, `signature_by`(`rules`나 `model`), `written`(폴더의 core에 본문이 있는지), `asked`(그 함수를 물은 요청 수), `compile_fixes`, `failure`. `failure`는 `written`이 거짓인 항목에만 있습니다. 본문이 폴더에 남은 항목이 도중에 실패한 시도는 `notes`에 적습니다(전에는 한 항목에 `written`과 `failure`가 함께 있을 수 있었습니다).
- `missing`: 모델에 물었지만 폴더의 core에 본문이 없는 항목의 `id`. `not_asked`: 묻지 않은 모듈 수준 값의 `id`(위 "묻지 않는 값")
- `llm`: `model`, `replay`, `calls`, `limits`, `usage`, `stopped`, `log`(요청마다 목적 `fill`·`compile_fix`·`feedback`)
- `speed`: 아래 속도 항목. 비교한 상태를 남기지 못했으면 `null`입니다.
- `notes`(받지 않은 응답의 이유, 뺀 `use` 줄, 묻지 않은 값 등), `seconds`

보고서는 다른 사람에게 넘기는 파일이므로, 프롬프트와 같은 방식으로 모든 문자열에서 이 머신의 경로를 지웁니다(`<out>`, `<project>`, `<target>`, `<replay>`, `<recording>`, `<tmp>`, `~`). 재생이 멈춘 이유는 녹화 폴더와 그 안에 남긴 요청 파일을 가리키는데, 그 글이 보고서의 `llm.stopped`, `reasons`, `llm.log`에 들어가기 때문입니다(PR #179 보안 리뷰). 화면에는 경로를 그대로 냅니다.

**속도.** 속도는 수락 조건이 아니라 보고 항목입니다. `speed`는 폴더에 남긴 상태를 `compare --partial`이 잰 케이스 시간의 합(`original_ms`, `partial_ms`)과 함수별 `bench`(`functions`), `boundary_us`를 옮기고, 언어의 기준을 채웠는지(`met`)를 적습니다. Python과 TypeScript의 기준(`rule`)은 `faster`, 곧 `partial_ms < original_ms`입니다. C의 기준은 `within-10-percent`, 곧 `partial_ms <= original_ms * 1.1`입니다(C는 원본도 네이티브 코드라 빨라지는 것이 아니라 느려지지 않는 것을 봅니다).

- `met`은 모든 케이스의 합으로 봅니다. 짧은 케이스는 대부분 프로세스 기동과 bind 라이브러리 로딩 시간이라 core가 바꾸지 못하고, 그런 케이스가 많으면 일을 하는 케이스 하나의 이득을 덮습니다.
- 그래서 원본이 가장 오래 걸리는 케이스를 `heaviest_case`(`name`, `original_ms`, `partial_ms`, 같은 기준의 `met`)로 따로 적습니다. 샘플에서는 벤치 케이스입니다(dupfind의 `bench-many-names`, namematch의 `bench-generated`, blockpack의 `bench`). 두 시간이 모두 있는 케이스가 없으면 `null`입니다.
- 수락했지만 합계가 기준에 못 미치면 합계와 그 케이스의 시간을 한 줄씩 알립니다.

**녹화와 재생.** `--record-llm <빈 폴더>`는 요청과 응답을 전체 변환과 같은 형식으로 남기고, 먼저 녹화 정보(`rustport-recording.json`: `kind`는 `partial`, `lang`, `selected`)를 씁니다. `--replay <폴더>`는 모델 대신 녹화로 답합니다. 녹화에 없는 요청이 나오면 그 요청을 `<키>.missed.json`으로 남기고 멈추므로, 빈 폴더를 주면 모델을 부르지 않고 첫 프롬프트를 읽어 볼 수 있습니다. `tests/replay/`에는 실제 모델의 녹화만 둡니다. 부분 변환의 녹화는 `tests/replay/partial-<py|ts|c>-<샘플>/`(예: `partial-py-dupfind`)에 둡니다. 그 폴더는 시험(`every_recorded_partial_conversion_replays_and_is_accepted`)이 찾아서, 참조 폴더가 없는 샘플 사본에서 모델 없이 재생하고 다섯 조건으로 수락되는지 확인합니다. 선택은 녹화 정보의 `selected`를 그 순서대로, 모델 이름은 녹화된 요청의 것을 씁니다. 아직 커밋된 녹화가 없어서 이 시험은 지금 재생하는 것이 없습니다.

**시험**(`tests/partial_fill.rs`). `claude`는 실행하지 않습니다. 시험이 넣는 가짜 백엔드가 손으로 쓴 답(`tests/fixtures/partial-fill/dupfind/textcore.rs`. 샘플의 원본만 보고 쓴 것)을 돌려주고, 샘플은 `reference-partial/` 없이 복사해 씁니다. 고른 함수는 `near_pairs`, `edit_distance`, `group_pairs`로 고정합니다(`suggest`의 3위부터는 잰 시간에 따라 바뀜).

- 수락과 재생: 요청 한 번으로 15/15, 다섯 조건을 채웁니다. 이 실행은 `reference-partial/`·`reference-rust/` 자리에 표식 문자열을 넣은 사본으로 하고, 요청과 녹화 파일 어디에도 표식, 두 폴더의 이름, 이 머신의 경로가 없는지 봅니다. 그 녹화를 두 폴더가 없는 사본에서 `convert --partial --replay`로 재생해 같은 core를 얻습니다(재생은 프롬프트가 글자까지 같아야 답을 찾습니다). 묻지 않는 값 `_NORMALIZED`는 요청에 "쓰지 말라"는 문장으로만 나오고 원본 선언은 없으며, 보고서의 `not_asked`에 있습니다. 재생은 커밋된 녹화를 재생하는 시험과 같은 도우미로 하고, 고른 함수는 녹화 정보에서, 모델 이름은 녹화된 답에서 읽습니다.
- 두 파일에 걸친 선택(`textcore.py:edit_distance`, `handlers.py:read_names`): 모듈마다 요청이 하나씩 뼈대의 모듈 순서(`handlers`, `textcore`)로 나가고, 각 요청에는 그 모듈에 묻는 선언의 원본만 있습니다(core 개요와 경계 줄은 두 요청에 모두 있음). 두 답은 각자의 모듈 파일에 들어가고, 답 두 개가 든 녹화도 같은 방식으로 재생합니다.
- 예외 클래스가 있는 파일: 시험이 `textcore.py` 사본의 끝에 어느 함수도 쓰지 않는 예외 클래스(`EmptyName(ValueError)`) 하나를 더합니다. 요청에는 그 클래스가 통째로 한 번 들어가고(`__init__`만 따로 들어가지 않음), 생성자를 다른 항목과 함께 묻습니다. 손으로 쓴 생성자를 더한 답으로 15/15 수락합니다.
- 되먹임: 틀린 `edit_distance`를 먼저 주면 다음 요청에 차이 난 호출의 인자와 원본 결과가 들어가고 시간 값은 없습니다. 고친 답으로 수락합니다.
- 빌드 전 검사가 거절하는 답(환경 변수를 읽는 본문)은 통째로 버리고 이유를 붙여 다시 묻습니다. 컴파일 오류는 그 함수와 함께 core의 파일 이름으로 보여 주고 다시 묻습니다.
- 긴 타입이 든 컴파일 오류: 목록 자리에 반복자 사슬을 넣은 답(`collect()` 없음)을 주면, 고치기 요청에 오류는 있고 rustc가 타입 이름을 써 둔 파일을 알리는 줄은 없습니다.
- 비교가 통과하지 못한 core는 수락하지 않고, 비교한 상태와 그 보고서를 남깁니다.
- 케이스가 부르지 않는 함수: 이름이 없는 입력의 케이스(`empty-file`) 하나만 남긴 사본에서는 `edit_distance`가 한 번도 불리지 않습니다. 케이스는 통과하고 다른 호출도 없지만 수락하지 않고, 되먹임 요청 없이 요청 한 번으로 끝냅니다. 채운 core와 비교 보고서는 남깁니다.
- 본문이 빠진 core: 같은 사본에서 `near_pairs`와 `group_pairs`만 고르고 `normalize`가 빠진 답을 주면, 비교는 다섯 조건을 모두 채우지만 수락하지 않습니다. 보고서의 `missing`과 화면이 `normalize`를 가리키고, 그 녹화를 명령으로 재생해도 종료 코드 1입니다.
- 시그널로 끝난 비교: 끝나지 않는 재귀를 넣은 `edit_distance`를 먼저 주면 함수 대조의 프로세스가 시그널로 끝나고, 다음 요청이 그 사실을 보여 줍니다. 고친 답으로 수락합니다.
- 호출 상한(요청을 보내기 전에 셈), 사용 한도 오류(429), 녹화에 없는 요청에서 다시 시도하지 않고 멈춥니다. 컴파일되지 않는 답 뒤에 429가 오면 받은 답이 core에 그대로 남고 보고서가 `received`라고 적습니다. 빈 녹화 폴더로 재생하면 보고서에 이 머신의 경로가 없고 녹화 폴더는 `<replay>`로 나옵니다.
- 비어 있지 않은 `--record-llm` 폴더, `sample.toml`이 없는 프로젝트, `cases/`가 빈 샘플, `--skeleton-only`와 `--replay`·`--record-llm`, 전체 변환의 녹화나 다른 선택의 녹화, 같은 함수를 다른 순서로 고른 녹화는 쓰기 전에 거절합니다(종료 코드 2, 출력 폴더를 만들지 않음). 녹화 정보에 제어 문자를 넣은 폴더는 그 문자를 바꿔서 보여 줍니다.

TypeScript(namematch)와 C(blockpack)도 같은 파일에서 같은 방식으로 시험합니다: 수락과 재생, 되먹임, 쓰기 전 거절을 언어마다 하나씩 두고, TypeScript에는 예외 클래스 시험과 두 파일에 걸친 선택 시험도 하나씩 둡니다(C에는 클래스가 없음). 내용은 각 문서에 적습니다.

`RUSTPORT_DUMP_PROMPTS=<폴더>`를 주고 시험을 돌리면 가짜 백엔드가 받은 요청을 모두 그 폴더에 쓰고, 그 실행이 남긴 채우기 보고서와 비교 보고서도 함께 씁니다. 실제 모델을 부르기 전에 프롬프트를 읽어 보고, 실행이 잰 시간을 읽는 용도입니다.

**한계**

- 프롬프트는 영어로 쓰지만, rustport가 사람에게 보이는 문장을 그대로 옮기는 자리는 한국어입니다: 시그니처를 규칙이 쓰지 못한 이유, crate check가 거절한 이유, 케이스 차이(`stdout 7행: 기대 … / 실제 …`).
- 묻지 않는 것은 core의 어떤 함수도 읽지 않는 모듈 수준 값뿐입니다(위 "묻지 않는 값"). 그 파일의 예외 클래스는 통째로 남으므로, 규칙이 본문을 쓰지 못한 생성자와 메서드는 고른 함수가 쓰지 않아도 묻습니다(namematch에서 `minihttp.ts`의 `text`를 고르면 `text`가 쓰지 않는 `HttpError`의 생성자도 묻습니다).
- C의 되먹임에는 호출의 인자가 없습니다. C의 대조 빌드는 호출을 프로그램 안에서 하나씩 판정하고 함수별 횟수만 보고서에 남기기 때문에, 모델은 어느 함수가 몇 번 달랐는지만 보고 고쳐야 합니다([docs/partial-c.md](partial-c.md)).
- `float`의 `sum()`에서 첫 `float` 뒤에 `int`가 섞여 나오는 합은 주의점이 다루지 않습니다. CPython 3.12와 3.13은 그 `int`를 보정 없이 더하고 3.14는 보정해서 더하므로, 한 가지로 적으면 다른 버전과 마지막 자리가 다를 수 있습니다. 케이스가 그런 합에 닿으면 비교에서 차이로 드러납니다. 런타임 함수 `py::sum`(issue #188)은 `py::set_python_minor`로 받은 버전을 따르는데, 부분 변환의 바인딩은 아직 그 함수를 부르지 않고 주의점도 `py::sum`을 가리키지 않습니다.
- 함수 대조가 시그널이 아닌 방식으로 끝나면(시간 제한 600초, 0이 아닌 종료 코드) 되먹임 없이 채우기를 끝냅니다. 그때까지의 상태와 채우기 보고서는 남습니다.
- 컴파일 오류에서 빼는 두 줄은 지금 rustc(1.100)의 문장에 맞춘 것입니다. 긴 타입의 파일 이름을 다른 문장으로 알리는 rustc에서는 그 요청의 녹화가 재생되지 않을 수 있고, 긴 타입 오류의 시험이 그것을 잡습니다.
- 실제 모델로 돌린 결과와 그 녹화는 아직 없습니다. 위 시험은 손으로 쓴 답으로 파이프라인을 확인한 것이고, 모델이 쓴 답이 조건을 채우는지는 실제 변환에서 확인해야 합니다.

## 옛 바이너리와 비교해 잴 때

rustport 바이너리에는 Python 프런트엔드가 들어 있지 않습니다. `RUSTPORT_PY_FRONTEND`(절대 경로)가 없으면 바이너리를 빌드한 소스 트리의 `frontends/python`을 실행할 때 읽습니다. 그래서 브랜치를 바꾼 뒤 옛 바이너리를 다시 돌리면 옛 바이너리가 새 facts를 읽습니다. 두 버전의 `suggest`를 비교할 때는 바이너리마다 그 커밋의 프런트엔드를 고정하고, 결과에도 어느 커밋의 것을 썼는지 적습니다.

```sh
git worktree add /tmp/rustport-old <옛 커밋>
RUSTPORT_PY_FRONTEND=/tmp/rustport-old/frontends/python <옛 바이너리> suggest <프로젝트> --out old.json
RUSTPORT_PY_FRONTEND="$PWD/frontends/python" target/debug/rustport suggest <프로젝트> --out new.json
```

## 샘플 dupfind

`samples/python/dupfind`는 부분 변환용 샘플입니다(전체 변환용 `reference-rust`는 없음).

- `minifw.py`: 웹 프레임워크를 흉내 낸 바깥층입니다(라우트, 요청, JSON 응답, 요청 수 전역 상태, `SafeText`(`str` 하위 클래스)).
- `handlers.py`: 파일을 읽고 응답을 만드는 라우트입니다.
- `textcore.py`: 계산 핵심입니다(`normalize`, `edit_distance`, `near_pairs`, `group_pairs`, `fingerprint`). 옮길 수 없는 예로 모듈 상태를 쓰는 `cached_normalize`와 인자를 바꾸는 `sort_names`가 있습니다.
- 케이스 15개: 한글, stdin, 결과 파일, 없는 파일(종료 코드 1), `ValueError`가 400이 되는 경우(종료 코드 2, core의 예외가 `exception`으로 되돌아감), 없는 라우트, i64 밖 modulus(`int-range`로 되돌아감), 곱이 i64를 넘지만 값은 i64 안인 modulus, `--safe`(`type`으로 되돌아감), 이름 320개짜리 벤치 케이스입니다.
- `reference-partial/`: 고른 함수(`near_pairs`, `group_pairs`, `fingerprint`, `normalize`)와 손으로 쓴 core `textcore.rs`입니다. `fingerprint`는 Python처럼 값을 구하려고 곱을 i128로 계산합니다. `tests/partial_py.rs`와 CI가 이것으로 `convert --partial`과 `compare --partial`을 돌립니다. 시험은 이어서 같은 core를 모델이 쓸 법한 평범한 i64 `*`·`+`로 바꿔 다시 비교합니다. 넘침 검사 덕분에 출력은 원본과 같지만, 연결 코드가 되돌아간 그 호출을 i64 안의 core 실패로 판정해 그 케이스와 함수 대조가 실패하는 것을 끝까지 확인합니다. 상태를 가진 core(`near_pairs`가 같은 인자의 첫 호출에서 패닉하고 다음 호출에서 빈 목록을 돌려줌)도 같은 방식으로 실패하는 것을 확인합니다. 끝을 "출력 flush 뒤 `os._exit(code)`"로 바꾼 사본에서는 맞는 core로도 모든 케이스가 "판정하지 못함"으로, 함수 대조가 기록 없음으로 실패하는 것을 확인합니다.

서버(2 vCPU)에서 reference로 잰 값(리뷰 1차 수정 전): 15/15 통과, 함수 대조 차이 0, 되돌아간 호출 `int-range 2, type 5`, 벤치 케이스 원본 1207ms, 부분 변환 120ms, `near_pairs` 호출당 29배였습니다. 리뷰 1차 뒤에는 core 예외 2건이 `exception`으로 더 셉니다. 리뷰 2차 뒤에는 곱이 i64를 넘는 케이스를 core가 계산하므로 `int-range`가 1입니다.

## 샘플 depots(5A-py2)

`samples/python/depots`는 계산 핵심이 레코드의 메서드에 있는 부분 변환 샘플입니다. 배송 정류장을 가장 가까운 거점에 배정하고, 거점을 정류장 무게 중심으로 옮깁니다.

- `depots.py`: `Point`(frozen·slots dataclass, `dist2`, property `manhattan`, staticmethod `parse`, classmethod `origin`), `Stop`(NamedTuple, `Point` 필드), `Assignment`(NamedTuple), `Plan`(dataclass, `assign`, `cost`, `refine`)이 계산 핵심입니다. 옮길 수 없는 예로 자기 객체를 바꾸는 `add_stop`, 다른 이름을 거쳐 자기 리스트를 정렬하는 `heaviest_first`, 자기 `__init__`이 있는 `Ledger`가 있습니다.
- `main.py`: 인자, 파일·stdin 읽기, JSON 출력입니다. 정수로 쓴 거점(`--depot 3,4`, `Point` 필드가 `int`)과 `Point`의 하위 클래스 `Hub`(`--hub`)는 core로 넘지 않고 `type`으로 되돌아갑니다.
- 케이스 12개: 한글, stdin, 결과 파일, 생성한 정류장 1500곳의 벤치, 정수 거점, `Hub`, 사용 오류 2개(종료 코드 2, `Point.parse`의 core 예외 포함), 없는 파일·잘못된 줄·음수 rounds(종료 코드 1, `refine`의 core 예외 포함), rounds 0입니다.
- `reference-partial/`: `Plan.refine`, `Plan.assign`, `Plan.cost`, `Point.dist2`, `Point.manhattan`, `Point.parse`, `Point.origin`과 손으로 쓴 core `depots.rs`입니다. `suggest`의 상위 3개는 `Plan.assign`, `Plan.refine`, `Plan.cost`입니다.

서버(2 vCPU)에서 reference로 잰 값: 12/12 통과, 함수 대조 차이 0, core 실패 0, 되돌아간 호출 `exception 2, type 52`, 호출당 `refine` 6.2배, `assign` 4.8배. `dist2`처럼 짧고 잦은 메서드는 경계 비용 때문에 느려지고(0.1배), `suggest`가 "손해"로 표시합니다.

## 시간 상한 시험

`tests/partial_py.rs`가 n=2000 최악 모양으로 `suggest`와 연결 코드를 돌리고 각각 60초 안인지 봅니다. 모양은 호출 사슬 2000, I/O로 끝나는 사슬, 같은 이름 2000번 호출, 상수 사슬 2000, 모듈 속성 2000번 읽고 쓰기, 같은 패턴 함수 2000개, 변경 조회(한 함수 안의 `heapq.heappush` 2000번과 매개변수 `+=` 2000번, 모듈 리스트를 `heapq`로 바꾸고 읽는 함수 2000개), 함수 2000개를 한 모듈에서 연결하기(각각 기본값과 키워드 전용 매개변수, 그리고 기본값 2000개짜리 함수 하나)입니다. 서버에서 n=1000, 2000, 4000으로 잰 시간은 PR 본문에 있습니다. 리뷰 1차 수정의 두 모양은 n=2000/4000/8000에서 변경 조회 2.6/5.2/10.4초, 연결 0.54/1.12/2.75초(debug 빌드, 실제 시간)였습니다. 리뷰 3차의 새 조회도 같은 시험에 있습니다. 항목 2000개 리스트로 `int-range`에 되돌아가는 호출 2000번을 연결 코드가 판정하는 것, 호출 2000개짜리 대입 2000줄 스크립트의 진입 판정, 여러 모양의 항목 4000개를 받는 호출의 타입 기록입니다.
