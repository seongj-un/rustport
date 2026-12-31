# 중간 표현

언어 프런트엔드가 소스 폴더를 읽어 내는 JSON입니다. 뼈대 생성기(`src/skeleton/`)는 이것만 읽습니다. Rust 정의는 `src/ir.rs`이고, 이 문서와 정의가 다르면 정의가 맞습니다. 프런트엔드는 TypeScript(`frontends/ts/extract.mjs`)와 Python(`frontends/python/extract.py`)이고, 3단계(C) 프런트엔드도 같은 형식을 씁니다. Java(`frontends/java`, issue #344)와 Kotlin(`frontends/kotlin`, issue #345) 프런트엔드도 같고, Kotlin은 아직 `convert`가 부르지 않습니다. 언어 고유 정보는 다른 프런트엔드가 비워 둘 수 있는 필드(`throws`, `mutates_this`, `error_chain` 등)로 둡니다. 한 언어만 채우는 필드는 비어 있으면 JSON에서 빠지므로, 다른 언어의 문서는 그 필드 때문에 바뀌지 않습니다.

## 원칙

- 타입은 프런트엔드의 타입 검사기가 정한 그대로입니다. 반환 타입을 적지 않은 함수도 추론된 타입이 들어갑니다.
- 아무것도 조용히 버리지 않습니다. 표현하지 못한 구문은 `unsupported`에 위치와 함께 남습니다.
- 짝 없는 서러게이트는 나오지 않습니다. JSON의 `"\ud800"` 이스케이프는 Rust가 읽지 못합니다. Python 프런트엔드는 그런 값을 비우고 `unsupported`에 남기며, 읽는 글(파일 이름, 정규식 오류 문구)에 남은 것은 `\ud800`이라는 글자 여섯 개로 씁니다(issue #135). TypeScript의 리터럴 타입(`type L = "\uD800" | "b"`)에 있으면 그 자리만 `other`입니다(issue #223). TypeScript 상수의 값에 있으면 읽기를 거절합니다.
- 모르는 필드가 있으면 읽기를 거절합니다(`deny_unknown_fields`). 두 쪽이 모르게 어긋나지 않게 하기 위해서입니다.
- `schema_version`이 다르면 거절합니다. 지금은 2입니다(2에서 아래 "Python 필드"를 더했습니다).
- 읽을 때 검사하는 것: 모듈 파일이 겹치지 않음, 한 모듈 안 이름이 겹치지 않음(TypeScript는 값과 타입의 이름을 따로 셉니다. `const Color`와 `type Color`는 두 항목이고, `named`는 타입 쪽을 가리킵니다. issue #144), `named` 타입이 실제 선언을 가리킴.

## 구조

```json
{
  "schema_version": 2,
  "lang": "typescript",
  "frontend": "typescript 6.0.3",
  "modules": [
    {
      "file": "report.ts",
      "imports": [{"from": "./ledger.ts", "file": "ledger.ts", "names": [{"name": "Ledger", "alias": "Ledger", "type_only": true}]}],
      "items": [],
      "statements": [{"span": {"line": 63, "column": 1, "end_line": 63}, "source": "process.exitCode = main(process.argv.slice(2));"}]
    }
  ],
  "unsupported": [{"file": "odd.ts", "line": 3, "column": 1, "construct": "enum", "excerpt": "enum Color { Red }"}]
}
```

- `modules`: 파일 이름순. `file`은 소스 폴더 기준 `/` 경로입니다.
- `json_reads`(TypeScript, 비어 있으면 빠짐): 타입을 모르는 값(`any`, `unknown`)에 선언한 타입이 붙는 자리. `file`, `line`, `ty`, 그리고 선언에 없는 키가 드러날 자리를 프로그램에서 찾지 못했으면 `keys_unseen: true`(아니면 빠짐). `JSON.parse`를 쓰는 프로그램만 채우고, `string[]`이나 `Record<string, number>`처럼 객체가 들 수 없는 타입은 적지 않습니다. `any`나 `unknown`인 값이 정말 `JSON.parse`에서 왔는지는 따지지 않습니다. 검사를 거쳐 `any[]`나 `object`가 된 값은 프로그램 안에서 거슬러 올라가 `JSON.parse`나 `any`, `unknown` 값에 닿을 때만 적습니다(issue #189).
- `imports[].file`: 프로젝트 안 파일이면 그 경로, `node:fs` 같은 런타임 모듈이면 `null`. `names[].name`은 내보낸 이름이고 기본 import는 `default`, 네임스페이스 import는 `*`입니다.
- `regex_patterns`(Python만, issue #182): 규칙이 `py::pattern::Pattern`으로 쓸 패턴. `file`, `line`, `source`(`re` 호출), `rust`(번역한 패턴), `groups`(이름과 번호), `repeats`(`sub`·`split`·`findall`·`finditer`도 Python과 같은지), `uses`(쓰는 줄), 그리고 `name`과 `constant`(모듈 상수), `class`(클래스 속성. 그 클래스의 `fields`에는 없습니다). 없으면 빠집니다.
- `enum_values`(TypeScript만, issue #271): 다른 파일에 선언한 `enum`의 멤버를 쓰는 곳. `file`, `line`, `declared`(선언한 파일), `enum`, `member`(쓴 그대로, `Result.HomeWin`), `value`(`"H"`나 `5`). `enum` 자체를 쓰는 곳(`Object.keys(Level)`)에는 멤버를 모두 적습니다. 실행 중에 계산하는 값은 적지 않습니다. 없으면 빠집니다.
- `waits`(TypeScript만, issue #269): `async` 함수가 시작하는 줄과 약속을 기다리는 줄(`await f()`, 진입 파일의 마지막 `main()`). `file`과 `line`. 모두 적힌 순서대로 실행되므로 뼈대에서는 보통 함수와 호출이고, 프롬프트에 그렇게 적습니다. 없으면 빠집니다.
- `copy_changes`(TypeScript만, issue #156): 함수, 메서드, getter가 준 최상위 값이나 객체의 일부를 받은 쪽이 바꾸는 자리. `file`, `line`, `from`(준 함수의 이름), `values`(그 값이거나 그 값을 담은 상수의 `file`과 `name`), `of_object`(그 메서드를 부른 객체의 일부), `of_params`(넘긴 인자가 그 값이거나 그 값을 담은, `from`의 매개변수 이름. 없으면 빠집니다. issue #278), `by_interface`(trait이 된 interface로 부른 메서드가 줌, issue #157. `false`면 빠짐). Rust에서는 사본이므로 뼈대가 프롬프트에 원래 자리에서 바꾸라고 적습니다. 준 함수가 그 값을 꺼내고 비웠으면(`const all = this.rows; this.rows = []; return all;`) 더는 객체의 일부가 아니므로 넣지 않습니다. 다른 열쇠를 지우거나, 지운 뒤 다른 `return`이나 `throw`로 끝나는 가지는 세지 않습니다. 꺼냈는지 알 수 없는 것(`this.rows = this.rows.filter(..)`)이 있으므로 프롬프트는 "값이 아직 그 안에 있으면"이라고 적습니다. 한 문장에는 값 5개, 한 슬롯에는 문장 8개까지만 적고 나머지는 개수와 줄 번호로 적습니다. 없으면 빠집니다.
- `prints`(TypeScript만, 비어 있으면 빠짐, issue #268): `console.log`, `info`, `debug`, `error`, `warn`이 문자열 하나가 아닌 것을 찍는 자리. `file`, `line`, `shapes`(문자열, 숫자, 불리언이 아닌 인자마다 `text`는 인자의 소스, `shape`는 Node가 보여 주는 모양)
- `statements`: 선언이 아닌 최상위 문장(진입점의 `main` 호출 등), 소스 순서.
- `library_calls`: C와 Go, Java만 채우고, 비어 있으면 JSON에서 빠집니다. Java는 아래 "Java 필드"에 적은 대로 쓰고, 다음은 C와 Go의 설명입니다. 프로그램이 부르는 표준 함수 중 런타임 설명을 프롬프트에 넣을지 정하는 것들의 이름입니다(C는 `sscanf`, `getline`, `rand` 등, `skeleton::RUNTIME_C_ON_USE`, issue #184. Go는 `fmt.Scan`과 `Fscan`, `Sscan` 계열, `skeleton::RUNTIME_GO_SCAN`, issue #312).
- `before_main`, `at_exit`: C만 채우고, 비어 있으면 빠집니다(issue #316). C가 `main` 앞과 프로그램이 끝날 때 저절로 부르는 함수(`constructor`, `destructor` 속성)의 모듈 `file`과 `name`을 실행되는 순서로 적습니다. `src/main.rs`가 이 순서로 부릅니다. 원본처럼 부를 수 없는 함수는 여기에 넣지 않고 `unsupported`에 적습니다.
- 모든 선언과 함수에는 `snippet`(`span`과 원문 `source`)이 있습니다. 모델에게 보내는 원문이 이것입니다.

## 선언(`items[]`, `item` 필드로 구분)

- `type_alias`: `name`, `exported`, `type_params`, `ty`(한 단계 펼친 타입). 속성 없이 인덱스, 호출, 생성 시그니처만 있는 interface도 이 항목입니다(`interface Lines { [word: string]: number }`의 `ty`는 `record`).
- `interface`: `fields`(상속한 속성 포함, 선언 순서. TypeScript에서 키가 드러나는 타입은 프로그램이 객체를 만드는 순서, issue #224). 속성과 함께 있는 다른 시그니처는 `unsupported`에 적습니다(상속한 인덱스 시그니처는 `index signature of an extended interface`, 메서드는 `interface member other than a property`). 필드는 `name`, `ty`(선택 속성이 더하는 `undefined` 제외), `optional`, `readonly`. Go는 `methods`와 `shared`(패키지 변수가 그 값을 담을 수 있음)를 채웁니다.
  - 프로그램이 클래스의 객체를 넣는, 메서드가 있는 TypeScript interface에는 `objects`가 있습니다(issue #157). `classes`(`name`, `file`), `changed`(interface로 바꿀 수 있는 속성), `lent`(여러 이름이 가리킬 수 있는 객체를, 다른 코드도 돌리면서 빌리기만 하는 함수에 주는 자리. 없으면 빠짐), `refused`(옮길 수 없는 이유와 자리. 없으면 빠짐)입니다. 거절하지 않은 interface의 메서드는 `fields`가 아니라 `methods`이고, 클래스들의 메서드 가운데 하나라도 던지거나 `this`를 바꾸면 `throws`나 `mutates_this`가 참입니다. 거절한 interface는 `unsupported`에도 `object of a class as the interface Sink: ..`로 적습니다.
- `class`: `extends`, `error_chain`(`Error`까지 거슬러 올라간 클래스 이름, 가장 아래부터. `Error`를 상속하지 않으면 빈 목록), `fields`(`is_static`, `private`, `initializer` 원문 포함), `constructor`, `methods`. 생성자 매개변수 속성도 필드이고, 선언한 필드보다 앞이며 `initializer`가 `null`입니다(issue #157).
  - 필드의 `mutated`(Python만, issue #182): 프로그램이 바꾸는 클래스 속성이고, 바꾸는 자리를 프런트엔드가 모두 압니다. `initializer`는 숫자, `True`/`False`, JSON 문자열, 빈 컬렉션 중 하나입니다. `false`면 빠집니다.
  - 필드의 `class_value`(Python만, issue #398): 메서드가 객체에도 쓰는 클래스 속성입니다. 객체의 필드이고(`is_static`은 `false`) `initializer`에서 시작하며, 그 값은 클래스 자체의 값이기도 합니다. `initializer`는 숫자, 문자열, `True`/`False`, `None` 중 하나입니다. `false`면 빠집니다.
  - 메서드는 `function`과 `is_static`, `private`, `mutates_this`(this의 속성에 대입하거나, this에서 닿는 값에 `push`/`set` 같은 바꾸는 메서드를 부르거나, 그런 메서드를 부름)입니다. Go는 `writes_receiver`(부르면 같은 값을 가진 다른 곳에서 보이는 것이 바뀔 수 있음. `shared` 인터페이스가 있는 프로그램에서만)와 `keeps_receiver`(부르면 그 포인터가 다른 곳에 남을 수 있음. 여러 곳이 `go::Ptr`로 함께 가지는 타입에서만)도 채웁니다. 클래스와 정의 타입(`type_alias`)의 `by_effect`(Go만, 거짓이면 빠짐, issue #231)는 리시버가 `&self`인지 `&mut self`인지를 소스의 리시버 종류가 아니라 `writes_receiver`로 정하는 타입이라는 뜻입니다. 그 메서드를 부르는 매개변수의 `mutated`도 같은 판단으로 채우므로 뼈대는 이 값을 읽고 따로 정하지 않습니다. 그런 타입의 `in_place`(거짓이면 빠짐)는 포인터 없이 패키지 변수이거나 그 안의 필드나 원소인 값이 있을 수 있다는 뜻이고, 뼈대는 그 메서드가 `&go::Ptr<T>`를 받게 하지 않습니다.
  - TypeScript에서 자기 객체를 돌려주는 메서드는 `returns_this`가 참입니다(issue #156): 모든 `return`이 `this`나 `undefined`, `null`, 또는 그런 메서드를 자기 객체에서 부른 값(`return this.add(x)`)입니다. 반환 타입 `this`는 같은 클래스라는 뜻일 뿐이라 보지 않습니다(`plus(m): this { return new Money(..) as this; }`는 다른 객체). 반환 타입이 그 클래스가 아니면(`move(n): Point`) 참이 아닙니다. 받은 쪽이 그 객체를 바꿀 수 있으므로 `mutates_this`도 참입니다.
  - `sets_name`(TypeScript): 다른 클래스가 상속한 오류 클래스의 생성자가 `name`에 주는 값의 원문(`"AppError"`)입니다. 만들어지는 클래스의 이름이면(`this.constructor.name`, `new.target.name`) `constructor.name`입니다.
  - TypeScript의 접근자는 메서드이고 `accessor`가 `get`이나 `set`입니다(issue #156). 속성을 읽으면 getter를, 대입하면 setter를, `b.size += 1`이면 둘 다 부른 것으로 보아 `throws`와 `mutates_this`가 호출처럼 퍼집니다.
  - TypeScript의 정적 필드는 `fields`가 아니라 클래스 바로 뒤의 `const` 항목 `Shop.count`입니다(비공개면 `Shop.#count`). 함수를 담고 다시 대입하지 않는 정적 필드는 `function` 항목입니다.
- `function`: `type_params`, `params`, `returns`, `generator`, `is_async`, `arrow`(`const f = () => ...` 형태), `throws`. TypeScript의 `Promise<T>`는 어디에서나 `T`로 적습니다(issue #269).
  - `throws`: 함수 안에서 잡지 않는 `throw`, 던지는 프로젝트 함수 호출, 던지는 것으로 알려진 런타임 호출(`readFileSync`, `JSON.parse` 등)이 있으면 참입니다. 호출 관계를 따라 위로 전파됩니다.
    TypeScript에서는 던지는 프로젝트 함수를 부르지 않고 값으로 쓴 자리도 부른 것으로 칩니다(`xs.map(pick)`, `const table = { pick }`, `return pick`; issue #288). 같은 자리에 적은 화살표 함수와 같은 규칙입니다. `catch`가 있는 `try` 안이거나 비교만 하면(`g === pick`) 세지 않습니다. 자기 이름에 다시 묶는 `this.read = this.read.bind(this)`도 세지 않습니다. 그 메서드를 부르는 자리에서 셉니다. 함수를 받아 부르기만 하는 쪽(`function each(xs, f)`)과, 모듈 상수나 class 필드에 담긴 함수를 꺼내 부르는 쪽(`table[name](x)`)은 여전히 거짓입니다.
  - TypeScript에서 오버로드가 있는 함수, 메서드, 생성자는 본문이 있는 선언 하나만 항목이 되고, 오버로드 시그니처는 `unsupported`에 `overload signature`로 남습니다. 부르는 코드는 그 본문을 부르는 것으로 봅니다(issue #281).
  - Go는 `returns_fresh`(그 자리에서 만든 포인터를 돌려주고, 그때 그 포인터를 가진 다른 곳이 없음), `returns_kept`(그 자리에서 만든 포인터를 다른 곳에도 담은 뒤 돌려줌), `may_be_nil`(`shared` 인터페이스 값을 오류 없이 nil로 돌려줄 수 있음), `reentrant`(부르면 패키지 변수가 담은 값의 메서드에 닿을 수 있음)를 참일 때만 적습니다.
  - 매개변수: `name`(구조 분해면 `arg<N>`), `ty`, `optional`, `rest`, `default` 원문, `pattern`(구조 분해 원문), `mutated`(함수가 그 값을 바꿈. Python은 리스트의 `+=`처럼 제자리에서 바꾸는 대입 연산자도 셈, issue #292), `kept`(함수가 빌리지 않고 `Rc`를 받음. 참일 때만 적음. TypeScript와 Python의 함수 타입 매개변수는 호출이 끝난 뒤에도 남을 수 있을 때이고(issue #158), TypeScript의 `objects`가 있는 interface가 타입인 매개변수는 객체를 담아 두거나 프로그램의 다른 코드를 실행할 때입니다(issue #157)).
- `const`: `ty`, `literal`(초기값이 문자열, 숫자, 불리언, 치환 없는 템플릿이면 계산된 값, 아니면 `null`), `mutated`(어떤 코드가 값을 그 자리에서 바꾸거나 다시 대입함). TypeScript의 최상위 `let`·`var`와 최상위 구조 분해가 묶는 이름도 `const` 항목입니다(issue #155). `literal`: C의 문자열 표(`char *T[]`, `char T[n][m]`)는 원소마다 문자열이나 `null`(`NULL`)인 배열입니다. C의 다른 배열과 구조체는 원소나 필드 순서대로의 배열이고, 적지 않은 칸(0)은 `null`입니다. 초기값이 없는 C 변수는 `0`입니다.
  - `pattern`(TypeScript만): 구조 분해 하나가 묶는 이름 전부, 소스 순서. 그 이름들의 항목이 모두 같은 목록을 갖습니다. 이름이 하나뿐이면 빠집니다.
  - `in_order`(TypeScript, Python): 처음 값이 언제 계산하느냐에 따라 달라지거나 값을 주는 것 말고 다른 일도 하므로, 최상위 문장 사이의 그 자리에서 한 번 계산해야 함. TypeScript에서는 부를 때마다 이어지는 것을 담은 함수(`counter()`, `memoize(..)`가 준 것)나 그런 함수를 담은 값도 같습니다(issue #239). `false`면 빠집니다.
  - `ty`는 타입 검사기가 정한 타입에, 검사기가 말하지 않는 `undefined`를 더한 것입니다: 초기값 없는 `let`, 튜플이 아닌 배열이나 사전에서 기본값 없이 꺼낸 이름.

## 타입(`kind` 필드로 구분)

속성의 타입은 소스에 적힌 대로 읽어 별칭의 이름을 지킵니다(TypeScript). 제네릭의 인자나 매핑된 타입이 그 타입을 바꾼 자리(`Box<number>`의 `v: T`)는 검사기가 준 타입을 읽습니다.

- 기본: `number`, `string`, `boolean`, `bigint`, `void`, `undefined`, `null`, `unknown`, `any`, `never`
  - TypeScript에서 Node API가 주는 값은 런타임에 있는 것(`frontends/ts/node.d.ts`에 선언한 것)만 타입이 있고, 나머지는 `any`입니다(issue #159).
- `literal` (`value`: 문자열, 숫자, 불리언)
- `array` (`element`), `tuple` (`elements`), `map` (`key`, `value`), `set` (`element`), `record` (`key`, `value`. `Record<K, V>`와, 인덱스 시그니처 하나만 있는 타입)
- `union` (`types`), `intersection` (`types`)
- `object` (`fields`): 타입 리터럴, `Pick` 같은 유틸리티 타입의 결과, 객체 리터럴의 추론 타입, 모듈 최상위가 아닌 곳에 선언한 interface
- `function` (`params`, `returns`, 그 타입의 함수가 던지면 `throws: true`): 호출 시그니처 하나만 있는 타입. 매개변수의 `mutated`는 그 타입의 함수가 그 값을 바꾼다는 뜻입니다(issue #158). 자기 타입 매개변수가 있는 함수(`<T>(x: T) => T`)는 `other`
- `named` (`name`, `file`, `args`): 프로젝트의 모듈 최상위에 선언된 interface, class, type alias. 함수, 블록, `namespace` 안에 선언한 것은 항목이 아니라서 쓰이는 자리에 내용을 적고, class면 `other`입니다
- `type_param` (`name`): 둘러싼 선언의 타입 매개변수
- `generator` (`element`): 제너레이터가 내는 값
- `regexp`, `error`(런타임 `Error` 클래스)
- `other` (`text`): 그 밖의 타입, 검사기가 출력한 그대로. 출력이 이름뿐이면 옮기지 못하는 이유를 괄호에 붙입니다(`Stats (an index signature beside properties)`).
  - 한 타입이 두 가지를 겸할 때: 속성과 함께 있는 인덱스 시그니처, 두 개인 인덱스 시그니처, 다른 멤버와 함께 있는 호출 시그니처
  - 내용을 풀어 쓰는 타입을 다 쓰지 못할 때(TypeScript): 자기 자신 안에서 다시 나올 때(`interface Options { nested?: Partial<Options> }`의 안쪽 `nested`, issue #141. 함수 안에 선언한 `type Step = (next: Step) => Step`도 같음), 이름 없는 객체 타입이 24겹을 넘을 때, 그 자리의 JSON이 110단을 넘을 때, 그리고 전에 풀어 쓴 타입을 다시 풀어 쓰면서 읽은 타입이 프로젝트 전체에서 20만 개를 넘은 뒤에 또 다시 풀어 쓸 때(issue #168. 처음 쓰는 타입은 세지도 자르지도 않습니다)
  - 프로젝트가 선언한 `Date`는 `Date (of the project)`로 적어 라이브러리의 `Date`와 구분합니다

## Python 필드

Python 프런트엔드만 채우고, 비어 있으면 JSON에서 빠집니다.

- 문서: `notes`(프런트엔드가 정하지 못해 보고하는 것. 타입 힌트와 실행 중 관찰이 어긋남, 힌트도 관찰도 없는 함수 등), `entry`(진입 파일. 프런트엔드는 비워 두고 `convert`가 `sample.toml`의 `[original] run`에서 채웁니다), `float_sums`(더하는 값이 모두 `int`라고 확인하지 못한 내장 `sum` 호출의 `file`과 `line`, issue #188), `inputs`(내장 `input`의 이름이 나오는 줄의 `file`과 `line`, issue #250), `python`(케이스를 실행한 Python의 버전. `convert`가 관찰 단계에서 채웁니다).
- 모듈: `main_guard`(`if __name__ == "__main__":`의 본문. 진입 파일일 때만 실행되므로 `statements`에 넣지 않습니다).
- 선언 `enum`: `Enum`, `IntEnum`, `StrEnum`을 상속한 클래스. `base`, `members`(`name`, 리터럴이면 `value`, 원문 `source`). C의 `base`는 `int`입니다.
- 클래스: `decorators`(`dataclass` 등). dataclass의 `constructor`는 생성되는 `__init__`입니다. 필드마다 매개변수 하나이고, 필드의 기본값이 매개변수 기본값입니다. 예외 클래스의 `error_chain`은 표준 예외 이름(`Exception`, `ValueError` 등)에서 끝납니다.
- 메서드: `decorators`(`property`, `staticmethod`, `classmethod`).
- 함수
  - `raises`: 함수 안에서 잡히지 않고 밖으로 나갈 수 있는 예외 클래스 이름.
  - `throws_because`: `throws`의 근거. 원인마다 한 줄이고 줄 번호를 적습니다(`raise CsvSumError (line 52)`, `float() raises ValueError (line 50)`, `calls parse_value (line 90)`).
  - `observed_returns`: 케이스를 실행하며 본 반환 타입 이름.
  - `decorators`.
- 매개변수: `observed`(케이스 실행 중 본 타입 이름), `keywords`(`**kwargs`).
- 타입: `int`, `float`, `num`(같은 자리에 `int`와 `float`이 모두 오는 수. `self.total = 0`으로 시작한 힌트 없는 필드에 실행 중 `float`도 온 것 포함, issue #212), `counter`(`key`, `value`), `default_dict`(`key`, `value`), `runtime`(`name`, `args`. 런타임이 대신하는 표준 모듈 타입. `typing.TextIO`, `csv.DictReader`, `argparse.Namespace`, `pathlib.Path` 등). Python의 `None` 값 타입은 `null`, 아무것도 돌려주지 않는 함수의 반환은 `void`입니다.
- 문서의 `system_calls`: 런타임의 `py::ospath`와 `py::time`이 맡는 `os.path`, `os.getcwd`, `time.sleep`을 쓰는 곳의 `file`, `line`, `call`(issue #256).
- 문서의 `outside_uses`: 진입 파일에서 닿는 코드가 쓰는데 변환한 프로그램에는 없는 것(issue #271). `file`, `line`, `kind`(`standard`, `star_import`(런타임에 있는 `os`, `time`의 함수를 `from .. import *`로 받은 것), `package`, `project_module`, `run_time_code`, `construct`), `name`(`datetime.datetime.now`처럼 원래 이름). 진입 파일은 프런트엔드의 `--entry`로 받습니다. `convert`는 이 목록이 있으면 모델을 부르지 않습니다([convert-python.md](convert-python.md)). 프로젝트 폴더에서 `src` 옆에 있는 모듈은 `convert`가 `package`를 `project_module`로 바꿉니다.

## Java 필드

Java 프런트엔드만 채우고(issue #344), 비어 있거나 거짓이면 JSON에서 빠집니다. 확실하지 않은 사실은 언제나 안전한 쪽으로 적습니다(null이 올 수 있음, 바뀜, 던짐).

- 문서
  - `main_class`: 시작하는 클래스(`name`, `file`). `entry`는 그 파일입니다. `public static void main(String[])`만 봅니다. 하나도 없거나 여럿인데 고를 수 없으면 거절합니다(이름을 받았거나 `MANIFEST.MF`의 `Main-Class`가 있으면 그것).
  - `library_calls`: 프로그램이 쓰는 JDK 멤버 전부. 허용 목록(`frontends/java/LibraryTable.java`)의 표기입니다(`java.util.List.get(int)`). 목록에 있다는 것은 프런트엔드가 동작을 안다는 뜻이고, 런타임에 있다는 뜻은 아닙니다.
  - `library_uses`: 그 멤버를 쓰는 자리의 `member`, `file`, `line`. 멤버마다 앞의 세 곳까지 적고, `line`은 멤버의 이름이 있는 줄입니다(여러 줄에 걸친 이어 부르기에서도). 정규식을 받는 멤버(`split`, `replaceAll`, `replaceFirst`, `matches`)에는 `regex`에 그 값이 있고(`"\\s+"`가 아니라 `\s+`), 이때는 정규식마다 세 곳까지 적으므로 쓰인 정규식이 모두 나옵니다. 순서는 멤버, 정규식, 자리입니다. 값을 모르거나, 1000자가 넘거나, 서로 다른 것을 모두 합쳐 100000자가 넘으면 `unsupported`이고 `regex`는 비웁니다.
  - `unsupported`: 범위 밖 구문, 목록에 없는 라이브러리, 실행마다 달라지는 순서와 글(`Set.of`, `Map.of`, 키에 자기 `hashCode`가 없는 `HashMap`, `Object`의 `toString`), 원문의 낱말을 바꾸는 유니코드 이스케이프([convert-java.md](convert-java.md)의 범위 밖), 상위 클래스의 메서드가 지운 타입만 같아 실행할 때만 인터페이스의 메서드를 대신하는 클래스(`javac`는 다른 메서드로 보지만 JVM은 그것을 부름), 여러 타입으로 부르는 컨테이너에 넣은 값이 너무 많은 프로그램(타입이 다른 배열 1,000개를 한 `Object[]`로 넘기고 1,000가지를 넣는 정도). 한 파일에서 같은 구문은 5개까지 적고 나머지는 `notes`에 셉니다. 이런 구문 때문에 분석이 끝까지 가지 못하면 `modules`가 비고 `main_class`가 없습니다.
- 항목: 클래스, 레코드, 열거형은 `class`, 인터페이스는 `interface`이고 둘 다 `jvm`이 있습니다. 이름은 바깥 클래스를 붙여 적습니다(`Main.Row`). 메서드 안의 클래스는 `Main.1Local`, 이름 없는 클래스는 `Main.1`입니다. `constructor`는 언제나 `null`이고, 인터페이스의 상수는 `fields`가 아니라 `jvm.fields`에 있습니다. `error_chain`은 `java.lang.Throwable`에서 끝나는 바이너리 이름입니다.
- `jvm`(클래스와 인터페이스)
  - `kind`(`class`, `record`, `enum`, `interface`), `binary_name`(`shop.Main$Row`), `modifiers`(언어가 붙이는 것 포함), `type_bounds`(타입 매개변수의 상한), `implements`, `permits`(봉인된 타입을 잇는 클래스, 적지 않았어도 채움).
  - `outer`(둘러싼 클래스), `holds_outer`(바깥 객체를 정말 쓸 때만 참), `local`(선언한 메서드의 `signature`), `anonymous`, `captures`(가져다 쓰는 지역 변수).
  - `changed`: 만들어진 뒤에, 또는 다른 코드가 볼 수 있게 된 뒤에 필드가 바뀌는 객체가 있음. 이때 뼈대는 공유 손잡이를 씁니다. 상속으로 이어진 클래스는 함께 참입니다. 필드가 담은 컬렉션이나 배열을 바꾸는 것은 세지 않습니다(그 컬렉션이 따로 객체입니다). `changed_because`에 이유를 5개까지 적습니다.
  - `identity`: 두 객체가 같은 객체인지 묻는 코드가 있음(`==`, `Object`의 `equals`나 `hashCode`). 자기 `equals`가 없는 클래스를 집합이나 맵이 견주는 것(원소와 키를 넣거나 찾는 호출, `Collectors.toSet()`, `Set.copyOf`)과 `super.equals(o)`도 셉니다. `Collections.singleton`과 `singletonMap`은 만들 때 견주지 않으므로, 그 뒤에 `contains`나 `get`처럼 견주는 호출이 있을 때만 셉니다.
  - `lambda`: 이 인터페이스의 객체가 되는 람다나 메서드 참조가 있음. `(Sorted) (a, b) -> 0`처럼 JDK에 넘기는 것도 셉니다. 그 위의 인터페이스에는 따로 적지 않습니다(`interface Named extends Op`의 람다는 `Named`에만).
  - `constants`(열거형: `name`, `source`, `line`, 몸이 있는 상수면 그 클래스 `body`), `constructors`.
  - `static_init`: 클래스를 처음 쓸 때 한 번 도는 것을 도는 순서로. 열거형의 상수, 그 뒤에 컴파일 시점 상수가 아닌 정적 필드와 `static { .. }`. `field`가 없으면 블록입니다. `static_plain`이 참이면 값만 만들어서 언제 돌아도 차이가 없습니다. `static_raises`는 그 코드가 끝날 수 있는 예외이고, 그때 클래스를 처음 쓴 자리는 `ExceptionInInitializerError`로 끝납니다. 초기화가 부르지 않고 담아 두기만 하는 람다의 것(`DIV((a, b) -> a / b)`)은 넣지 않습니다. `instance_init`은 `super(..)` 뒤에 객체마다 도는 것입니다.
- 필드의 `literal`: 컴파일 시점 상수의 값(`char`는 숫자). NaN과 무한대는 JSON에 숫자로 쓸 수 없어 `"NaN"`, `"Infinity"`, `"-Infinity"`로 적습니다. Kotlin 프런트엔드는 아직 이 셋을 적지 않습니다. `mutated`: 바뀌는 것이 다른 코드에 보임. 객체(정적 필드는 클래스)가 만들어진 뒤에 바뀌거나, 값을 넣기 전에 읽습니다(생성자가 부른 메서드, 정적 초기화 도중에 부른 코드). 넣기 전에 읽을 수 있는 필드에는 `jvm_nullable`도 붙습니다.
- `jvm`(메서드와 생성자)
  - `signature`: 이름과 지운 매개변수 타입(`add(java.lang.String,int)`). 이름이 같은 메서드가 여럿이라 이것으로 구분합니다. `type_bounds`, `modifiers`, `overrides`(재정의한 메서드), `overridden`(프로그램의 다른 메서드가 재정의함. 원문에 없는 메서드가 대신하는 것도 셈: 레코드의 접근자, 열거형의 `name()`, JDK 클래스에서 물려받은 `getMessage()`), `compact`(레코드의 짧은 생성자), `implicit`(Java가 만든 생성자. 원문이 비어 있음), `leaks_this`(생성자가 끝나기 전에 다른 코드가 객체를 볼 수 있음: `this`를 넘기거나, 그 메서드를 부르거나, `this`를 쓰는 람다나 안쪽 클래스의 객체를 만듦. 필드 초기식과 초기화 블록, 먼저 부르는 `super(..)`와 `this(..)`가 그러는 것도 셈. 자기 필드를 읽고 넣기만 하면 아님). 레코드의 접근자처럼 Java가 만든 메서드는 적지 않습니다.
  - `mutates_this`(메서드의 필드): 자기 객체의 필드에 대입하거나, 그런 메서드를 자기 객체에서 부르거나, 그런 메서드가 재정의함. 필드가 담은 컬렉션을 바꾸는 것과 바깥 객체의 필드에 대입하는 것은 세지 않습니다.
  - `declared_throws`: `throws` 절.
  - `raises`(함수의 필드)와 `traps`: 잡히지 않고 밖으로 나갈 수 있는 예외의 바이너리 이름. `traps`는 함수의 코드와 그 안의 람다에서 연산과 JDK 호출이 내는 검사하지 않는 예외(`a[i]`, `list.get(i)`, null) 가운데 프로그램의 어떤 코드도 알아차릴 수 없는 것입니다. 위로 올라가는 길에 잡는 `catch`도, 도는 `finally`나 `close()`도 없어서 그 자리에서 스택 추적과 상태 1로 끝납니다. `throw`가 던지는 것과 나머지는 `raises`이고, `raises`가 있을 때만 `throws`가 참입니다. 재정의되는 메서드의 `raises`는 재정의한 메서드들의 것을 합칩니다. null이 올 수 있는 값을 자연 순서나 JDK가 그것으로 만든 비교 함수(`reverseOrder()`, 키가 null일 수 있는 `comparing(..)`)로 견주는 정렬과 컬렉션에는 `NullPointerException`이 적힙니다. `nullsFirst`나 `nullsLast`로 정렬할 때 안의 비교 함수가 자연 순서이거나 그것을 뒤집은 것이면 적히지 않습니다. 안에서 키를 꺼내거나(`nullsFirst(comparing(..))`), 뒤에 `thenComparing(..)`을 잇거나, 그것으로 만든 `TreeSet`이나 `TreeMap`에 null을 넣으면 JDK가 받아들이는 null에도 적힐 수 있습니다.
- `file_modes`: 파일이나 폴더를 만드는 호출. `target`은 경로의 원문이고, 권한을 줄 수 있는 호출은 범위 밖이라 `mode`는 언제나 `null`, `bound`는 파일 438(0666), 폴더 511(0777)입니다. `folder`가 참이면 폴더를 만드는 호출입니다(`Files.createDirectory`는 이름에 `mkdir`가 없어 이름으로는 모릅니다). `options`는 파일을 어떻게 여는지 정하는 인자의 원문입니다: 여는 옵션(그 배열을 담은 변수 포함), 덧쓸지 정하는 참과 거짓(`new FileWriter(name, true)`의 `true`), 부르는 쪽이 정하는 메서드 참조이면 그 참조. 인자의 타입이 아니라 불리는 메서드가 무엇을 받는지로 정하므로 `Boolean`이나 `T`인 값도 적힙니다. 원문만 있으니 값을 모르는 식(`more`, `set.get("k")`)이면 덧쓰는지는 모르는 것입니다. 그런 인자가 없을 때만 `null`이고 새로 씁니다. 메서드 말고도 `jvm.constructors`와, `static_init`과 `instance_init`의 단계에 있습니다.
- 타입
  - `jvm_int`(`bits` 8, 16, 32, 64), `jvm_float`(`bits` 32, 64), `jvm_char`(UTF-16 단위). `jvm_int`는 언제나 부호가 있습니다. Kotlin의 `UInt`는 `runtime`입니다(아래 "Kotlin 필드").
  - `jvm_boxed`(`of`): `Integer` 같은 객체. `jvm_array`(`element`). `jvm_wildcard`(`bound`: `none`, `extends`, `super`. `none`이 아니면 `target`).
  - `jvm_nullable`(`target`): null이 올 수 있음. 이것이 없는 참조 타입에는 null이 오지 않음을 프로그램 전체의 값 흐름으로 확인했습니다. 제네릭에서는 null을 넣은 쪽에 붙습니다.
    - 클래스나 메서드가 스스로 넣으면 `T`에 붙습니다(`return all.isEmpty() ? null : all.get(0)`, `this.held = null`). 이때 그 클래스를 쓰는 모든 곳에서 null이 올 수 있습니다.
    - 쓰는 쪽이 넣으면 쓰는 쪽의 타입 인자에 붙습니다: `Box<String?>`, `extends Base<String?>`, `implements Visitor<String?>`, `<B extends Base<String?>>`. `T`로 적힌 멤버에 null이 오는지는 `T` 자리의 인자까지 봐야 압니다. 하위 클래스는 `extends`와 `implements`의 인자를 봅니다.
    - 재정의한 메서드와 재정의된 메서드의 타입은 언제나 서로 맞습니다. 재정의한 쪽 하나가 null을 만들면 위의 메서드에도 붙습니다.
    - 안쪽 클래스의 타입에는 바깥 클래스의 인자가 적히지 않습니다. 그래서 다른 객체의 안쪽 객체에 null을 넣으면(`b.new In(..).kept = null`) 안쪽 클래스의 `T`에 붙습니다.
    - 값이 `Object`처럼 안에 든 것을 말하지 않는 타입을 거쳐 `Box<?>`나 `List<?>`로 되돌아오면(`instanceof`, 형 변환, 레코드 패턴) 안에 든 것에는 언제나 null이 올 수 있다고 봅니다. 실행마다 달라지는 순서와 글은 그 값을 따라가므로 되돌아온 뒤에도 `unsupported`에 적힙니다.
    - 컨테이너 하나를 여러 타입으로 부르면(`Box<String>[]`이면서 `Object[]`인 배열, `List<String>`이었다가 `Object`에서 되돌아온 `List<?>`) 한 이름으로 넣은 null은 다른 이름에도 붙습니다. `T[]`나 `Object` 매개변수, 제네릭 메서드와 안쪽 클래스의 `T`, 필드, 컬렉션, `toArray(배열)`, `Arrays.fill`, `System.arraycopy`를 거쳐도 같고, 안에 든 것의 타입을 선언에 적은 클래스(`class Named extends Box<String>`)도 같습니다. 아무것도 넣지 않으면 붙지 않습니다. 넣은 값이 `Object`나 `T`를 거쳤으면 그 값 안에 든 것에는 null이 없어도 붙을 수 있습니다.
  - JDK의 클래스는 `runtime`(`java.util.List`), `String`은 `string`입니다.
- 알려진 빈틈(적지 않습니다): `StackOverflowError`와 `OutOfMemoryError`, 더 좁은 타입의 배열을 넓은 타입으로 받아 넣을 때의 `ArrayStoreException`, 도는 중인 컬렉션을 다른 메서드가 바꾸거나 다른 이름으로 바꿀 때의 `ConcurrentModificationException`, 기본 로캘에 따라 달라지는 서식(C 로캘로 봅니다).

## Kotlin 필드

Kotlin 프런트엔드(issue #345)는 위의 "Java 필드"를 같은 뜻으로 채웁니다. 뜻이 같은 두 프로그램은 필드와 값이 같습니다(`tests/fixtures/twins`의 Java와 Kotlin 쌍으로 확인). 아래는 Java에 없는 것과, 값을 정하는 방식이 다른 것입니다. 비어 있거나 거짓이면 JSON에서 빠집니다.

- 문서
  - `main_class`: `fun main()`이나 `fun main(args: Array<String>)`이 있는 클래스. 최상위 함수면 파일의 클래스(`MainKt`)이고, `object`나 `companion object`의 `@JvmStatic` 함수도 봅니다. 한 클래스에 둘 다 있으면 JVM은 `args`를 받는 쪽을 시작합니다. 여러 클래스 가운데 고르는 규칙은 Java와 같습니다.
  - `library_calls`: JDK 멤버와 Kotlin 표준 라이브러리의 멤버. 클래스 밖의 함수는 패키지 이름 아래에, 받는 값을 첫 매개변수로 적습니다(`kotlin.text.trim(String)`). JDK 멤버는 Java의 표를, `kotlin.*`는 `frontends/kotlin/KotlinTable.java`를 봅니다.
  - `library_uses`: 멤버마다 쓰는 자리(`file`, `line`) 앞의 세 곳. 정규식을 받는 멤버(`Regex(..)`, `toRegex()`와 JDK의 것)는 정규식(`regex`)마다 세 곳입니다. 값을 모르거나 1000자가 넘으면 `unsupported`이고 `regex`는 비웁니다.
- 클래스의 `jvm`
  - `file`: 파일에서 클래스 밖에 있는 함수와 값을 담는, JVM이 만드는 클래스(`MainKt`, `@file:JvmName`이면 그 이름). 멤버는 모두 정적이고 `snippet`은 파일 전체입니다.
  - `kind`가 `data`: `data class`, `data object`, 값 클래스(`@JvmInline value class`). 컴파일러가 더하는 `equals`, `hashCode`, `toString`, `copy`, `component1()`은 메서드로 적지 않고, 그것들이 쓰는 필드를 `components`에 순서대로 적습니다. `toString`은 `Row(name=a, qty=1)` 모양이고, `data object`는 이름만입니다.
  - `object`: 값으로 쓰이는 `object`. 하나뿐인 객체가 정적 필드 `INSTANCE`에 있고, `static_init`에서 그 이름을 적은 마지막 단계가 만듭니다. 이름으로만 쓰이는 `object`는 멤버가 모두 정적인 클래스이고, 그런 `companion object`의 멤버는 바깥 클래스의 정적 멤버입니다.
  - `lambda`: 람다나 함수 참조가 객체가 되는 인터페이스(`fun interface`).
  - `static_plain`: 표준 라이브러리의 호출은 값을 만들거나 받은 함수를 담아 두기만 하는 것(`listOf(1, 2)`, `lazy { .. }`)일 때만 참입니다. 람다를 그 자리에서 돌리는 것(`run`, `map`, `buildString`)과 읽고 쓰는 것이 있으면 거짓입니다.
  - `captures`의 `changed`: 가져다 쓰는 지역 `var`를 객체가 만들어진 뒤에 어느 한쪽이 바꾸고, 둘 다 그 값을 봅니다.
- 메서드의 `jvm`
  - `property`(`name`, `kind`): 프로퍼티의 접근자(`getArea()`는 `{"name": "area", "kind": "get"}`). 접근자를 따로 쓰지 않은 프로퍼티는 필드만 적습니다. 그 접근자가 재정의하거나 재정의되거나 추상이면 `implicit`으로 적습니다.
  - `extension`: 확장 함수와 확장 프로퍼티. 받는 값은 이름이 `this`인 첫 매개변수입니다.
  - `sets`(기본 생성자): 필드이기도 한 매개변수(`class Row(val name: String)`). 필드에 넣는 코드가 원문에 없습니다.
  - `leaks_this`(생성자): 뜻은 Java와 같습니다. 접근자를 직접 쓴 프로퍼티나 추상 프로퍼티를 읽는 것은 메서드를 부르는 것이고, 필드만 있는 프로퍼티를 읽는 것은 아닙니다. `by lazy`의 람다는 생성자가 그 값을 읽을 때만 셉니다. 객체를 쓰지 않는 `object : ..`와 람다는 세지 않습니다(Java에서는 이름 없는 클래스가 언제나 바깥 객체를 가집니다).
  - 기본값이 있는 매개변수는 원문을 `default`에 적습니다. 인자를 빼고 부르는 메서드(`shout$default`)는 적지 않습니다.
- 실행마다 달라지는 글, 순서, 해시 코드는 Java처럼 값을 따라가 찾고, 쓰는 자리를 `unsupported`에 적습니다. 타입 매개변수가 뜻하는 것은 쓰는 곳마다 따로 봅니다: `Box(list).v.add(x)`로 넣은 값은 `list`에도 있고, `Box<Sure>`는 다른 곳의 `Box<Odd>` 때문에 멈추지 않습니다. 타입 매개변수가 없는 자리(`val all: MutableList<Val>`)와 `is Box<*>`로 되찾은 값은 프로그램에 자리가 하나라서, 그곳을 쓰는 다른 코드도 함께 멈출 수 있습니다.
- `raises`와 `traps`는 Java와 같습니다. Kotlin에는 검사하는 예외가 없으므로 `declared_throws`는 `@Throws`가 적은 것입니다. `inline` 함수와 표준 라이브러리에 준 람다는 부른 자리에서 도는 것으로 셉니다.
- 타입
  - 원문의 `?`는 언제나 `jvm_nullable`입니다(null이 오지 않아도). JDK가 준 값처럼 Kotlin이 null인지 모르는 타입은 Java와 같은 값 흐름으로 정합니다. 컴파일러는 그런 값이 `String`인 자리로 갈 때 검사하지만 타입 인자가 될 때는 하지 않으므로, `listOf(System.getenv("A"))`는 `List<String>`이라고 적었어도 원소가 `jvm_nullable`이고 거기서 꺼낸 값도 그렇습니다. 원문에 `?`가 없어도 값을 넣기 전에 읽을 수 있는 필드에는 붙습니다. `lateinit`는 언제나 그렇고, 읽는 곳에 `UninitializedPropertyAccessException`이 붙습니다.
  - `Int`는 `jvm_int`, `Int?`와 `List<Int>`의 `Int`는 `jvm_boxed`입니다. `kotlin.collections.List`와 `MutableList`는 둘 다 `java.util.List`입니다.
  - 함수 타입은 `runtime`의 `kotlin.Function1`이고 마지막 인자가 돌려주는 타입입니다. `by lazy`의 필드는 `kotlin.Lazy`입니다.
  - `UInt`, `ULong`, `UByte`, `UShort`는 `runtime`의 `kotlin.UInt` 등입니다. 나눗셈과 비교가 부호 있는 정수와 달라서 `jvm_int`로 적지 않고, 그 연산을 `library_calls`에 적습니다(`kotlin.UInt.div(UInt)`).
- 범위 밖(`unsupported`): 코루틴, 리플렉션, `by lazy` 말고의 위임, `reified` 타입 매개변수, 스레드, 씨앗 없는 난수, 시각, Java 소스와 섞인 폴더, `.kts`. 표준 라이브러리 말고의 의존성을 적은 빌드 파일은 거절합니다.

## 프런트엔드 실행

- `rustport convert`가 `node frontends/ts/extract.mjs <src>`를 실행합니다. 다른 자식 프로세스와 같이 `exec::run`으로 만들고, Landlock이 있으면 격리 안에서(소스 폴더, 프런트엔드, 런타임 읽기, 빈 임시 폴더 쓰기만), 빌드 자원 상한과 깨끗한 환경으로 돕니다.
- TypeScript 컴파일러는 npm `typescript` 6.0.3으로 고정합니다(`frontends/ts/package-lock.json`). 먼저 `npm ci --prefix frontends/ts`가 필요합니다. `RUSTPORT_TS_FRONTEND`에 절대 경로를 주면 다른 위치의 프런트엔드를 씁니다.
- 시험: `tests/fixtures/ts/<이름>/src`의 작은 픽스처마다 중간 표현을 `ir.json` 스냅숏과 비교합니다(`tests/frontend.rs`). `RUSTPORT_UPDATE_SNAPSHOTS=1`이면 스냅숏을 새로 씁니다.
- Java 프런트엔드(`frontends/java`, issue #344)는 JDK만 쓰는 Java 프로그램이고 `convert`가 `frontend_jvm::extract_java`로 부릅니다([convert-java.md](convert-java.md)). `PATH`의 JDK 17 이상으로 처음 쓸 때 빌드해 rustport 캐시(`java-frontend/<키>`)에 두고, 키는 프런트엔드 소스와 JDK 버전으로 만듭니다. 프로젝트의 클래스를 싣거나 실행하지 않고, 애너테이션 처리기도 돌리지 않습니다(`-proc:none`). `RUSTPORT_JAVA_FRONTEND`에 절대 경로를 주면 다른 위치의 소스를 씁니다. 시험은 `tests/frontend_java.rs`이고 픽스처는 `tests/fixtures/java/<이름>`입니다.
- Kotlin 프런트엔드(`frontends/kotlin`, issue #345)는 표준 라이브러리만 쓰는 Kotlin 프로그램이고 `frontend_jvm::extract_kotlin`이 부릅니다(`convert`에는 아직 잇지 않았습니다). `PATH`의 `kotlinc` 2.5.0 배포본에 든 컴파일러를 플러그인으로 부르고, 다른 판이면 이유와 함께 멈춥니다. 컴파일러가 만든 중간 표현을 읽은 뒤 클래스 파일을 만들기 전에 끝냅니다. 짓고 캐시에 두는 방법은 Java와 같고(`kotlin-frontend/<키>`), 키에 `kotlinc`의 판도 들어갑니다. `RUSTPORT_KOTLIN_FRONTEND`에 절대 경로를 주면 다른 위치의 소스를 씁니다. 표의 멤버가 라이브러리에 정말 있는지는 시험이 `--check-table`로 확인합니다. 시험은 `tests/frontend_kotlin.rs`이고, 픽스처는 `tests/fixtures/kotlin/<이름>`과 Java와 견주는 `tests/fixtures/twins/<이름>`입니다.
