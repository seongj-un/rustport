# 부분 변환: TypeScript(5A-ts)

[docs/partial.md](partial.md)의 부분 변환을 TypeScript 프로젝트에 씁니다. 후보 판정, `core` 크레이트, 계획, 판정 구조는 Python과 같고, 도구가 Node의 것으로 바뀝니다. `bind` 크레이트는 napi-rs 네이티브 애드온이고, 연결된 원본 복사본이 `require("./rustport.node")`로 그 애드온을 부릅니다. 모델은 부르지 않습니다(`--skeleton-only`).

```sh
target/debug/rustport suggest samples/ts/namematch
target/debug/rustport convert samples/ts/namematch \
    --partial samples/ts/namematch/reference-partial/rustport-partial.toml \
    --skeleton-only --out /tmp/namematch-partial --target-dir target/partial-ts
cp samples/ts/namematch/reference-partial/core/src/matchcore.rs /tmp/namematch-partial/core/src/
target/debug/rustport compare samples/ts/namematch --partial /tmp/namematch-partial --target-dir target/partial-ts
```

언어는 `convert`와 같이 고릅니다(`--lang`, `sample.toml`의 `lang`, 없으면 파일 확장자). 함수 ID는 `파일.ts:이름`입니다.

## suggest

- **정적 분석**: `frontends/ts/partial_facts.mjs`가 TypeScript 컴파일러로 함수마다 위치, 크기, 매개변수, 부르는 프로젝트 함수, 쓰는 바깥 모듈과 전역, 읽고 쓰는 모듈 상태, 제자리에서 바꾸는 매개변수, 반복문 깊이를 냅니다. 프로젝트 코드는 실행하지 않습니다. 조회는 모두 checker의 심벌이나 파일마다 한 번 만든 표로 하고, 속성 사슬은 쓰기 자리(대입, 바꾸는 메서드의 대상)에서만 뿌리까지 올라갑니다.
- **옮기는 함수**: 모듈 수준 `function`과 `const`에 묶인 화살표·함수 표현식입니다.
- **제외 이유**(코드는 Python과 같음):
  - `io`: `console`, `process`, `require`, `fetch`, `Buffer`, 타이머, `fs`·`net`·`http`·`child_process` 같은 Node 모듈
  - `nondeterministic`: `Math.random`, `Date`, `performance`, `crypto`, `Intl`, 로캘 메서드(`localeCompare`, `toLocale*`)
  - `dynamic`: `eval`, `Function`, `globalThis`, `Proxy`, `Reflect`, `import()`, `import.meta`, `arguments`, `this`, `vm`·`module` 모듈
  - `framework`: 그 밖의 프로젝트 밖 모듈
  - `state`, `project_class`(Error를 잇는 클래스는 예외로 넘으니 제외하지 않음), `unsupported`, `method`, `async`, `generator`
  - `variadic`: 나머지 매개변수, 구조 분해 매개변수
  - `mutates_args`: 정적으로, 또는 실행 시점 비교로 찾은 제자리 변경
  - `boundary`: 아래 경계 모양에 없는 타입, 규칙이 시그니처를 정하지 못한 함수
  - `arg_types`: 케이스의 모든 호출이 경계 타입과 맞지 않음
  - `entry_script`: 진입 파일이 import 때 코드를 실행함
  - `bundle`: 함께 옮길 함수의 이유가 퍼진 것
- **모듈 상태와 전역 별칭**(issue #94)
  - 모듈 수준 바인딩은 모두 상태입니다. 원시 리터럴로 초기화한 `const`(숫자, 문자열, 치환 없는 템플릿, 불리언, `null`, `undefined`), 함수, 전역의 별칭만 뺍니다.
  - **전역 별칭**: 초기값이 전역이나 그 속성(`const out = console`, `const m = Math`, `const { random } = Math`, 별칭의 별칭)이면 상태가 아니라 별칭입니다. 함수 안의 지역 별칭도 같습니다. 쓰는 곳에서 그 전역 이름을 `builtins`에 더하므로(`out.log`는 `console.log`, `m.random()`은 `Math.random`) 위의 `io`·`nondeterministic`이 그대로 붙습니다. 별칭을 64단계 넘게 거치면 상태로 남습니다.
  - **짧은 표기**(issue #131): `{ TABLE }`은 `{ TABLE: TABLE }`과 같게 봅니다. 모듈 상태, 프로젝트 함수와 클래스, import한 이름, 전역, 다른 모듈의 이름공간이 모두 그렇습니다. 전에는 checker가 주는 속성의 심볼을 보아서, 바뀌는 상태를 읽는 함수(`return { cur }`)가 아무것도 읽지 않는 것으로 나왔습니다. 공개 저장소 세 개의 함수 4,860개에서는 1개가 바뀌었고, 실제로 모듈 상태를 내보내는 함수입니다.
  - **초기값의 전역**: 상태를 읽는 함수에는 그 초기값이 부른 전역도 더합니다(`const NOW = Date.now()`를 읽으면 `Date`). 초기값이 읽는 다른 모듈 상태의 전역도 따라갑니다. 초기값 안 함수의 본문은 보지 않습니다. 호출될 때만 실행되고, 그런 값을 거친 호출은 아래처럼 상태 쓰기입니다.
  - **읽기만 하는 표**: 상태를 읽기만 하는 함수는 그 상태를 바꾸지 않습니다. 대입, 바꾸는 메서드(`push`, `set` 등), `delete`는 상태 쓰기입니다. `g`·`y` 플래그가 없는 정규식(`lastIndex`를 남기지 않음)과 원시값이 되는 초기값(`2 * Math.PI`, `` `${a}` ``, `String.fromCharCode(27)`, `"-".repeat(4)`, 원시값만 돌려주는 프로젝트 함수의 호출)은 상태로 보지 않습니다.
  - **불투명 바인딩은 실패로 닫습니다**(issue #99, PR #98 Argus 리뷰). 그 밖의 바인딩을 함수가 쓰는 방법 중 읽기는 두 가지뿐입니다.
    - 표준 라이브러리가 Array, Map, Set, String, Object에 선언한 메서드 호출(`byName.get(k)`, `NAMES.map(f)`)
    - 결과를 부르지 않는 속성 읽기(`TABLE[k]`, `LIMITS.max`)
    - 나머지는 모두 쓰기입니다. 그 이름을 부르거나 그 이름을 거쳐 코드를 부르는 것(`log(..)`, `COMMANDS[0].run()`), 인자로 넘김(`[x].forEach(log)`, `Array.prototype.push.call(ARR, x)`), 이름에 묶음(`const f = nextId`, `const { bump } = store`, 기본 인자값), 쉼표·조건식의 결과, 전개, 산술·템플릿 강제 변환, 돌려줌, 다른 객체나 배열에 넣음이 여기에 들어갑니다. 값만 확인하는 것(`if (X)`, `!X`, `X === y`, `typeof X`)은 읽기입니다.
  - **값 등급**: 초기값으로 바인딩마다 등급을 정합니다. 원시값, 데이터(원시값으로 된 배열·객체 리터럴, `JSON.parse`, 그것을 담은 표준 Map·Set), 평범한 값(접근자 없이 함수나 정규식을 담음), 코드(getter, setter, `valueOf`, `toString`, `toJSON`, 계산된 멤버(`[Symbol.iterator]`), `__proto__`, 프로젝트 클래스의 인스턴스, `Object.create`, 모르는 호출의 결과, 모듈 수준에서 `Object.defineProperty`·`setPrototypeOf`로 바꾼 것)입니다. 프로젝트 함수 호출은 그 함수가 돌려주는 것의 등급이고, `const sq = square`는 상태가 아니라 `square`의 호출입니다(Momus 참고 2).
    - 코드 등급은 속성 읽기도 쓰기입니다. 리터럴 안에서 읽는 속성이 이름으로 정해지면 그 값의 등급을 씁니다(같은 객체의 다른 getter는 읽기를 막지 않음).
    - 데이터 등급은 반복(`for .. of`), 읽기만 하는 표준 함수(`Object.keys(T)`, `JSON.stringify`), 전역 함수 호출 안의 전개(`Math.max(...XS)`), 연산자와 `in`의 오른쪽에도 씁니다. `g`(`y` 없음) 정규식은 `replace`·`replaceAll`·`match`·`matchAll`·`split`·`search`에 넘겨도 됩니다(시작할 때 `lastIndex`를 0으로 두거나 되돌림).
    - 평범한 값의 일부를 넘기면, checker가 그 식의 타입을 원시값으로 볼 때만 읽기입니다(`COMMANDS.find(..)?.name`). 함수일 수 있는 값이 나가면 받은 쪽이 부를 수 있기 때문입니다.
  - **넘겨받은 이름을 따라갑니다**: 속성 읽기나 표준 메서드의 결과를 받은 지역 이름(`const h = handlers.onItem`, `const row = ROWS.get(k)`), `for .. of` 변수, 콜백의 매개변수(`FNS.forEach((f) => ..)`)는 그 바인딩의 일부를 담습니다. 그 이름을 부르거나, 부를 수 있는 메서드에 넘기거나, 그 이름을 거쳐 바꾸면(`row.n += 1`, `ROWS.find(..)!.tags.push(x)`, `BY_ROW.get(k)!.n = x`) 바인딩 쓰기입니다. 데이터 일부를 프로젝트 함수에 넘기면, 그 함수가 매개변수를 바꿀 때 쓰기입니다(`bump(ROWS[1])`, 아래 "데이터의 일부와 복사"에서 넓힘). `reduce`의 누적값은 콜백이 누적값만 돌려줄 때 시작값으로 봅니다.
  - **데이터의 일부와 복사**(PR #100 Momus 참고 3·4): 데이터 등급의 일부(`TABLE.rows`)도 바인딩 자체와 같은 규칙으로 봅니다. 원시값이 아닌 일부를 돌려주거나 다른 객체에 넣으면 쓰기입니다. 전에는 일부를 어디에 써도 읽기여서, `return TABLE.rows`를 받은 쪽이 바꿀 수 있는데도 후보로 남았습니다. 원시값만 담은 데이터(원시값 배열·Set, 멤버가 원시값인 객체 리터럴)를 배열·객체 리터럴에 전개하거나(`[...BASE, x]`, `{ ...DEFAULTS }`), `new Set(KEYWORDS)`에 넣거나, `Object.assign`의 원본으로 주는 것은 읽기입니다. 복사본은 바인딩의 어떤 부분도 나눠 갖지 않기 때문입니다. 원소가 배열이면 복사본이 같은 배열을 담으므로 쓰기입니다. 여기에 쓴 콜백을 받은 `map`·`flatMap`·`reduce`(시작값 있음)의 결과와 원시값 배열의 `filter`·`slice` 등의 결과는 새 배열이라 그 뒤 쓰임은 바인딩과 상관없습니다. 콜백이 일부를 돌려주거나 어딘가에 넣으면 그 자리에서 이미 쓰기입니다.
    - 바인딩이나 그 일부를 프로젝트 함수에 넘기면, 다음을 모두 만족할 때만 읽기입니다. 그 함수의 반환 타입이 checker로 원시값이고(인자를 돌려줄 수 없음), 그 함수와 그 함수가 직접·간접으로 부르는 함수 중 어느 것도 매개변수를 바꾸거나 모듈 상태를 쓰거나 프로젝트 클래스나 프로젝트 밖 모듈에 닿지 않고, 같은 호출의 다른 인자가 함수일 수 없어야 합니다(함수 리터럴, 호출 시그니처나 함수 멤버가 있는 타입, `any`·`unknown`). 전에는 일부를 넘기면 그 함수가 매개변수를 직접 바꿀 때만 쓰기여서, 인자를 그대로 돌려주는 `pick(TABLE.rows)`가 후보로 남았습니다. 바인딩 전체는 넘기기만 해도 쓰기였는데, 이제 같은 규칙이라 원시값을 돌려주는 순수 함수에 넘기는 `dot(x, WEIGHTS)`는 읽기입니다. 콜백으로 넘긴 프로젝트 함수(`NAMES.map(capitalize)`)는 결과를 따로 따라가므로 반환 타입은 보지 않습니다.
    - 매개변수를 다른 이름으로 바꾸는 것도 매개변수를 바꾸는 것입니다(PR #100 Momus 2차 참고 2). 매개변수(의 일부)를 받은 지역 이름(`const b = a; b.push(1)`), `for .. of` 변수(`for (const r of a) r.n += 1`), 매개변수의 메서드에 넘긴 콜백의 매개변수(`a.reduce((s, x) => { x.n = 0; .. })`), 구조 분해 매개변수(`({ rows }) => rows.push(1)`), `arguments`를 거쳐 바꾸면, 그 함수는 `mutates_args`로 빠지고 그 함수에 모듈 상태를 넘기는 함수는 쓰기가 됩니다. 전에는 이름이 매개변수 자체일 때만 보아서, 이런 함수는 후보로 남고 넘기는 쪽도 읽기였습니다. `??`·`||`의 양쪽, `&&`의 오른쪽, 조건식(`?:`)의 두 갈래도 그 값일 수 있으므로 모두 따라갑니다(issue #101, PR #100 Momus 3차 참고 1). 지역 이름을 거치든(`const xs = a ?? []; xs.push(1)`, ui-tui `measureTextNode`의 `const elem = own ? node : node.parentNode`), 그 자리에서 바꾸든(`(a ?? []).push(1)`, `(first ? a : b).n = 0`), 콜백을 받는 쪽이든(`(a ?? []).forEach(..)`) 같습니다. 조건식의 조건은 값을 확인만 하므로 따라가지 않습니다. `&&`의 왼쪽은 거짓일 때(`false`, `0`, `""`, `null`, `undefined`)만 값이 되므로, 바꿀 수 있는 객체가 아니라서 따라가지 않습니다(`ok && a`면 `a`만, PR #105 Momus 참고 1). 지역 이름은 쓴 이름에서 끝까지 거슬러 올라갑니다(issue #124: 전에는 8단계에서 멈추고 남은 이름을 조용히 버려, 이름을 9개 거쳐 바꾼 매개변수가 적히지 않았습니다). 함수마다 그 함수 안의 선언 하나와 그 값이 나온 식 하나를 단계(값 자체, 그 안)마다 한 번씩만 보므로 이름 사슬이 길어도 걷는 양은 길이에 비례합니다. 함수 밖의 선언은 그 함수의 매개변수를 담지 않으므로 거기서 멈춥니다(PR #126 1차 보안 리뷰). checker가 이름마다 타입을 구하는 시간은 따로 들고, 선언보다 먼저 쓰는 이름이 길게 이어지면 길이보다 빨리 늘어납니다. 그 자리에서 바꾸는 식은 64단계까지 보고, 그 안에 갈래를 다 보지 못하면 모든 매개변수를 바꾼 것으로 셉니다(아래 "갈래 걷기가 64단계에서 끊기면"). 그래서 갈래가 겹겹이 있어도 함수 크기에 비례합니다. `reduce`의 누산기는 초기값을 따라갑니다(`[]`면 새 배열). 원시값의 메서드 결과(`arg.trim().split(..)`)와, 배열을 돌려주지 않는 배열 메서드가 원시값이나 원시값 배열로 만든 결과(`weights.map(..)`, 숫자 배열의 `slice()`)는 새 값이라 따라가지 않습니다. 단, 원소가 원시값이 아닌 배열의 `reduce`·`reduceRight`는 원소를 그대로 돌려줄 수 있어(`rows.reduce((x, y) => (x.length > y.length ? x : y))`) 따라갑니다. 콜백은 읽지 않으므로 `rows.reduce<number[]>((s, r) => s.concat(r), [])`의 새 배열을 바꾸는 함수도 매개변수를 바꾼 것으로 셉니다(`rows.flat()`은 새 값). 객체 배열의 `filter`·`slice`·`map` 결과 같은 사본은 원소를 나눠 가질 수 있습니다. 그래서 사본을 거친 이름은 원소를 바꾸는 쓰기(`xs[0].n = 0`, `for (const r of xs) r.n = 0`, 콜백 매개변수, `find`로 찾은 원소, 원소 배열의 `push`)만 매개변수를 바꾼 것으로 보고, 사본 배열 자체를 바꾸는 것(`push`·`pop`·`sort`·`splice`, `xs[0] = v`, `xs.length = 0`, `delete xs[0]`)은 세지 않습니다(issue #101, PR #100 Momus 3차 참고 2). 사본은 checker가 배열로 보는 값의 `map`·`filter`·`slice`·`concat`·`flat`·`flatMap`·`toSorted`·`toReversed`·`toSpliced`·`with` 결과입니다. 쓴 이름마다 쓰기가 값 자체에 닿는지(0) 그 안에 닿는지(1)를 적고, 속성·원소·구조 분해·`for .. of`·콜백 매개변수를 지나면 1, 사본을 지날 때 0이면 거기서 멈춥니다. 선언마다 두 단계로 한 번씩만 보므로 여전히 함수 크기에 비례합니다. `sort`·`reverse`·`fill`·`copyWithin`은 받은 배열을 돌려주므로 단계를 그대로 두고 따라갑니다. 프로젝트 메서드의 결과는 그 안의 것으로 봅니다(사본이 아니면 매개변수를 바꾼 것으로 셈). hermes-agent 코퍼스(함수 3,229개)에서 상태 판정은 하나도 바뀌지 않았고, 15개가 새로 `mutates_args`로 빠졌습니다. 14개는 넘겨받은 객체를 실제로 바꾸는 함수입니다(`zeroLayoutRecursive`의 `c.layout.left = 0`, `editItem`의 `item.text = ..`, 구조 분해한 `expose.current`). 나머지 1개인 apps/shared `featuredPicks`는 `entries.map(..)`으로 만든 사본을 거르고 정렬할 뿐이라 바꾸지 않는데, 사본 자체의 `sort`까지 세어 빠졌습니다. 이 사본 규칙으로 다시 후보가 됩니다. 처음에는 `arg.trim().split(..)`과 `weights.map(..)`이 만든 새 배열을 바꾸는 함수 3개도 빠져서, 표준 메서드의 새 결과는 따라가지 않게 했습니다. 배열로 보는 값은 배열, readonly 배열, 튜플, 그 합집합(`Row[] | Row2[]`), 그리고 그런 타입을 제약으로 둔 타입 매개변수(`T extends Row[]`)입니다. 판정 전에 `null`·`undefined`를 뺍니다(`a?.slice()`, PR #105 Momus 참고 2). `any`는 무엇이든 될 수 있으므로 사본으로 보지 않습니다. `Array`를 상속한 클래스로 선언된 값도 사본으로 보지 않습니다. 그 클래스의 `slice`는 자기 자신을 돌려줄 수 있기 때문입니다. 지역 이름 없이 그 자리에서 바꾸는 식도 같은 규칙으로 봅니다(PR #105 Argus 참고 1(1), Momus 참고 3).
      - 사본의 원소를 바꾸면 매개변수를 바꾼 것입니다: `a.slice()[0].n = 1`, `a.filter(..)[0].n = 0`, `a.slice().find(..)!.n = 1`, `a.map((r) => r)[0].n = 1`, `a.toSorted(..).at(0)!.n = 1`, `(f ? a : b).slice()[0].n = 1`.
      - 사본 자체만 바꾸면 매개변수를 바꾼 것이 아닙니다: `a.slice()[0] = v`, `a.filter(..).push(x)`, `delete a.slice()[0]`.
      - checker가 사본으로 확인하지 못한 값(`any`나 `Array`를 상속한 클래스의 `slice()`)을 그 자리에서 바꾸면 받는 쪽을 바꾼 것으로 봅니다. 지역 이름에 담았을 때와 같은 판정입니다.
      - 전에는 이런 식을 사본에서 멈추고 뿌리를 잃어서, 원소를 바꾸는 함수가 후보로 남았습니다.
      - 사본과 원소 쓰기 사이에 받은 배열을 그대로 돌려주는 표준 메서드(`sort`·`reverse`·`fill`·`copyWithin`)가 끼어도 단계를 그대로 두고 받는 쪽으로 걷습니다(issue #107, PR #105 2차 리뷰 Argus 권장 1·Momus 1번): `a.filter(..).sort(by)[0].n = 1`, `a.slice().reverse()[0].n = 1`, `a.slice().sort(by).at(0)!.n = 1`, `a.toSorted(..).reverse()[0].n = 1`은 매개변수를 바꾼 것입니다. 지역 이름에 담았을 때(`const xs = a.slice().sort(by); xs[0].n = 1`)와 같은 판정입니다. 사본 자체만 바꾸는 `a.slice().sort(by).push(x)`, `a.slice().sort(by)[0] = v`, `a.slice().reverse()`, `a.slice().fill(a[0])`은 그대로 매개변수를 바꾼 것이 아닙니다. 이 네 메서드는 표준 메서드인지 묻지 않고 이름으로 따라갑니다(지역 이름 쪽과 같음). 이 이름의 호출은 이미 이름만으로 받는 쪽을 바꾸는 것으로 세고, 프로젝트가 `Array.prototype.sort`를 `return this`로 끝나는 함수로 바꿔도 받는 쪽을 돌려주기 때문입니다. 리뷰가 제안한 대로 표준 메서드(`containerMethod`)일 때만 따라가면 그런 프로젝트에서 이 쓰기를 다시 놓칩니다(`ts_facts_follow_a_replaced_sort_to_its_receiver`). 전에는 이 호출에서 뿌리를 잃어 원소를 바꾸는 함수가 후보로 남았습니다(main부터 있던 빈틈). 함수 안에서는 모듈 상태가 main에서도 쓰임으로 이미 쓰기였습니다(`TABLE.slice().sort(by)[0].n = 0`). 모듈 수준 코드에 같은 식을 쓰면(`M.slice().sort(by)[0].n = 2`) main도 지금도 보지 못해서, 그 표를 읽는 함수가 바뀌는 상태를 읽는 것으로 나오지 않습니다. 모듈 수준의 쓰기는 호출을 지나 따라가지 않기 때문입니다(`M.sort(by)[0].n = 2`처럼 바꾸는 메서드를 표에 바로 부른 것은 봅니다).
      - 쓴 식이 `<T>x` 타입 단언이나 쉼표 식을 거쳐도 뿌리까지 걷습니다(issue #107, PR #105 2차 리뷰 Argus 참고 2·Momus 2번, main부터 있던 빈틈): `(<Row[]>a)[0].n = 1`, `(<Row[]>a.slice())[0].n = 1`, `(0, a)[0].n = 1`, `(0, f ? a : b)[0].n = 1`, `const c = (0, a); c[0].n = 1`은 매개변수를 바꾼 것입니다. 쉼표 식은 오른쪽만 값이므로 오른쪽만 따라갑니다(`(a, [x]).push(x)`는 `a`를 바꾸지 않음). `as`·`!`·`satisfies`는 전에도 지나갔습니다. 모듈 상태도 같습니다: `(<Row[]>LOOSE)[0].n = 0`(`any[]`)은 상태 쓰기이고, 모듈 수준 코드의 `(<Row[]>TOP)[0].n = 2`, `(0, TOP2)[0].n = 2` 뒤에는 그 표를 읽는 함수가 바뀌는 상태를 읽습니다. 전에는 이 셋 모두 놓쳤습니다. 함수 안의 `(0, LOOSE)[0].n = 0`은 쉼표의 결과로 쓰인 것이 이미 쓰기라서 main에서도 상태 쓰기였습니다.
      - 쓴 식을 거슬러 걷는 길이 원소 안에 닿은 뒤에는 노드마다 결과를 기억합니다. 그래서 `a.slice()[0].xs.pop()!.xs.pop()!..`처럼 쓰기마다 앞의 사슬을 다시 걷는 모양도 노드마다 한 번만 걷습니다. 값 자체에 닿는 걷기도 같습니다(PR #109 1차 리뷰 Momus 5번). `a.slice().reverse().reverse()..`는 `reverse`마다 앞 사슬을 쓰는데, 받는 쪽을 돌려주는 호출을 따라가게 된 뒤로는 그 쓰기마다 앞의 링크를 모두 다시 걸어 사슬 길이의 제곱이 들었습니다. 이제 바꾸는 메서드의 받는 쪽에서 시작한 걷기도 노드마다 기억하고, 사슬이 시작하는 이름이 무엇인지도 이름마다 한 번만 풉니다(이름 풀기는 그 이름을 둘러싼 링크를 모두 거슬러 올라갑니다). 결과는 같고 시간만 사슬 길이에 비례합니다.
      - **갈래 걷기가 64단계에서 끊기면 모든 매개변수를 바꾼 것으로 셉니다**(PR #109 1차 리뷰 Argus 1번). `??`·`||`·`?:`의 갈래를 따라가는 걷기는 식 하나에 64단계까지만 봅니다. 전에는 그 안에 보지 못한 갈래를 조용히 버렸습니다. 위의 `sort`·`reverse`, `<T>x`, 쉼표를 따라가게 되면서 먼저 보는 갈래(`?:`의 뒤쪽, `??`·`||`의 오른쪽)가 길면 걸음을 다 써 버려, main이 잡던 다른 갈래의 매개변수를 놓쳤습니다. `(f ? a : b.slice().reverse().sort(by)..)[0].n = 1`에서 `.reverse().sort(by)`가 28쌍까지는 `a`, `b`가 적히지만 29쌍은 `b`만, 30쌍부터는 아무것도 적히지 않았습니다(main은 `a`). 쉼표 30겹(`(0, (0, .. b))`), `<Row[]>` 60개, `(a ?? b.slice().reverse()..)`, `(f ? a : <Row[]>..b).push(x)`도 같았습니다. 이제 볼 갈래가 남은 채 걸음이 끝나면 어느 이름에 쓰는지 모르는 것이므로, 그 쓰기를 함수의 모든 매개변수에 대한 쓰기로 세고(위 식은 `a`, `b`, `f`), 모듈 상태의 일부를 담은 지역 이름도 모두 쓴 것으로 봅니다(`const row = TABLE[0]; (f ? row.xs : d.slice().reverse()..)[0].n = 1`은 `TABLE` 쓰기). 갈래 뒤에 사슬이 길거나(`(f ? a : b).slice().sort(by)..[0].n = 1`) 한 갈래 안의 속성 사슬이 긴(`(f ? a : b.next.next..xs)[0].n = 1`) 모양은 main도 놓쳤는데, 이것도 함께 잡힙니다. 64단계 안에 끝나는 걷기는 전과 같이 닿은 이름만 적습니다.
        - 비용: 새로 만든 지역 배열의 사본만 바꾸는 식도 걷기가 64단계를 넘으면 매개변수를 바꾼 것으로 셉니다. `const c = [..]; c.slice().reverse()..push(x)`는 `.reverse()`가 63개까지는 바뀐 매개변수가 없고 64개부터 모든 매개변수가 적힙니다. 저장소의 TS 폴더 10개(함수 289개)에는 이렇게 긴 식이 없어 출력이 그대로입니다.
        - 갈래에 직접 적힌 모듈 상태 이름은 이 걷기가 아니라 그 이름의 쓰임으로 판정하므로 걸음 수와 상관없습니다(갈래 안팎의 `.reverse()`나 `<Row[]>`가 5개일 때와 70개일 때 상태 판정이 같음). 걷기가 끊겼다고 그 함수가 읽는 모든 상태를 쓰기로 보지는 않습니다.
        - 쓰임 쪽 판정에는 main부터 있는, 걸음 수와 상관없는 빈틈이 있습니다(후속 이슈). 갈래에 적힌 표가 빈 배열로 시작하면(`const S: Box[] = []; (f ? d : S[0].xs)[0].n = 1`) 상태 쓰기로 나오지 않고, 값을 넣어 시작한 표도 `.next`를 5번 거친 `(f ? d : S[0].next.next.next.next.next.xs)[0].n = 1`은 나오지 않습니다(`S[0].xs`, `S[0].next.xs`는 나옴). 갈래 없이 쓴 `S[0].xs[0].n = 1`은 어느 쪽이든 쓰기입니다.
    - 원시값인 일부: enum의 멤버(`Edge.Left`), 상수 객체 리터럴에 글자로 적은 원시값 멤버(`const Edge = { All: 8 } as const`의 `Edge.All`), 원시값만 담은 리터럴의 멤버는 따라가는 개수(64)를 넘어도(100개 이름의 `keyName` 표), `Object.keys`·`Object.getOwnPropertyNames`의 원소는 원시값입니다. 처음에는 이것들이 데이터 등급이라, yoga의 `EDGE_MAP[edge]`를 바깥 메서드에 넘기는 함수 14개가 새로 빠졌습니다.
    - 한계: 바인딩 일부가 다른 바인딩을 담으면(`const BOX = { inner: NESTED.a }`) 그 일부를 내보낸 함수는 `BOX`만 씁니다. `NESTED`를 읽는 함수는 그대로 후보입니다. 이 PR 전부터 있던 별칭 문제라 고치지 않았습니다.
    - 한계(issue #101, PR #100 Momus 3차 참고 1의 handed2): 매개변수를 다음 길로 바꾸는 함수는 보지 못합니다. 원소를 나눠 갖는 복사본(`Object.values(a)`, `Object.entries(a)`, `[...a]`, `Array.from(a)`)의 원소를 바꾸는 것, 선언 뒤에 대입한 지역 이름(`let xs; xs = a; xs.push(1)`, 선언의 초기값만 따라감), 프로젝트 함수에 넘긴 콜백 안에서 바꾸는 것(`each(a, (r) => { r.n = 0; })`)입니다. 새 배열의 원소가 받는 쪽이 아닌 곳에서 오는 경우도 보지 못합니다(PR #105 Argus 참고 1(2)). `map`·`flatMap` 콜백이 돌려준 값(`Object.keys(m).map((k) => m[k])`, `[0].map(() => a)[0].push(..)`)과 `concat`·`with`·`toSpliced`의 인자(`([] as Row[]).concat(a)`, `[..].with(0, b[0])`)가 그렇습니다. 사본 원소에 쓴 것은 받는 쪽으로만 돌리기 때문입니다. 받는 쪽이 매개변수이면 그 매개변수가 바뀐 것으로 잡혀 함수는 빠지므로, 받는 쪽이 리터럴이나 새 값일 때만 놓칩니다.
    - 한계: 프로젝트 함수가 넘겨받은 값을 `throw`하거나, 부른 함수의 결과를 거쳐 바꾸는 것(`f(a).push(x)`)은 보지 못합니다. `Object.freeze`로 얼린 원시값 배열을 돌려주는 것도 쓰기로 봅니다(Momus 참고: 코퍼스의 파일 1개).
  - **표준 prototype 바꾸기**(PR #100 Argus 참고 2): 프로젝트 어디서든 `Map.prototype.get = ..`처럼 Array·Map·Set·String·Object의 prototype 멤버에 대입하거나 `delete`하면, 그 이름의 메서드는 표준 컨테이너 메서드로 보지 않습니다(부르면 쓰기). `Object.defineProperty`·`Reflect.defineProperty`에 키를 글자로 적어 넘기거나, 프로젝트 밖 모듈이나 전역의 `spyOn`(`vi.spyOn(String.prototype, "repeat")`)에 넘기면 그 키의 메서드만 그렇게 봅니다. 그 밖에 prototype을 넘기거나 이름에 묶는 등 멤버 읽기(`Array.prototype.push.call(..)`)가 아닌 쓰임이 하나라도 있으면 모든 표준 메서드를 그렇게 봅니다. 분석 전에 파일마다 한 번 훑습니다. 처음에는 넘기는 쓰임을 모두 "모든 메서드"로 봤는데, ui-tui의 시험 파일 하나가 `vi.spyOn(String.prototype, "repeat")`를 써서 ui-tui의 `Set.has`·정규식 `replace`가 모두 쓰기가 되었습니다(코퍼스에서 main 대비 180개). 시험 파일도 프로젝트 파일이라 그 키는 여전히 막습니다. `const AP = Array.prototype` 같은 별칭은 그 자체가 멤버 읽기가 아니라 모든 메서드를 막습니다. `Object.getPrototypeOf([])`로 얻은 prototype은 보지 못합니다.
    - **바꾼 사본 메서드는 사본이 아닙니다**(issue #107, PR #105 2차 리뷰 Argus 참고 1). 위 사본 규칙(`slice`·`filter`·`map` 등의 결과는 원소만 나눠 가짐)은 선언 타입만 보았습니다. 그래서 프로젝트가 `Array.prototype.slice`를 받는 쪽 자체를 돌려주게 바꾸면 `a.slice().push(x)`와 `const c = a.slice(); c.push(x)`가 매개변수를 바꾸는데도 빠지지 않았습니다(지역 이름 쪽은 PR #105부터 생긴 회귀). 이제 다음 이름은 사본으로 보지 않습니다. 원시값 배열의 결과를 새 값으로 보는 규칙(`nums.slice()`)도 같습니다. 이 규칙은 표준 라이브러리가 `Array`·`ReadonlyArray`에 선언한 메서드에만 씁니다(issue #124, 프로젝트나 패키지의 `.d.ts`가 `interface Array<T>`에 더한 메서드도 표준이 아닙니다): 프로젝트가 `Object.prototype`에 넣어 배열이 물려받는 메서드(`Object.prototype.tap = function () { return this; }`)는 받은 배열을 돌려줄 수 있으므로, `const c = nums.tap(); c.push(1)`은 `nums`를 바꾼 것입니다. 이름에 담지 않고 바로 쓴 `nums.tap().push(1)`은 위 한계의 `f(a).push(x)`처럼 보지 못합니다.
      - 위 규칙으로 `Array.prototype`에서 바뀐 이름(`Array.prototype.slice = ..`, `Object.defineProperty(Array.prototype, "filter", ..)`), 그리고 `Array.prototype`을 멤버 읽기 말고 다르게 써서 모든 메서드가 막힌 경우(`const P = Array.prototype`, `Object.assign(Array.prototype, ..)`, `Reflect.set(Array.prototype, ..)`, `Object.setPrototypeOf(Array.prototype, ..)`, 비교인 `x === Array.prototype`도 포함)는 모든 사본 메서드
      - Object·Map·Set·String의 prototype은 여기에 세지 않습니다(PR #109 1차 리뷰 Momus 1번). 배열의 사본 메서드는 `Array.prototype` 자신의 멤버라서, `Object.prototype`에 같은 이름을 넣어도 가려져 배열에는 닿지 않습니다. 처음에는 다섯 prototype을 모두 세어서, 프로젝트 어디에 `p === Object.prototype`(흔한 isPlainObject)이나 `Object.create(Object.prototype)`, `const { hasOwnProperty } = Object.prototype` 한 줄만 있어도 모든 `slice`·`filter`·`map` 결과가 사본이 아니게 되고, 사본만 고치는 함수(`const c = a.slice(); c.sort(); return c;`)가 모두 매개변수를 바꾸는 것으로 빠졌습니다(탐침의 사본만 바꾸는 함수 8개: main 0개, 고치기 전 8개, 지금 0개). 모듈 상태에 대한 위 규칙(표준 컨테이너 메서드인지)은 전과 같이 다섯 prototype을 모두 봅니다.
      - 프로젝트의 클래스 중 checker가 인스턴스를 배열로 보는 것(`extends Array<Row>`, 그 하위 클래스, 클래스 식)이 스스로 선언한 사본 메서드 이름(`override slice() { return this; }`). 그런 인스턴스는 `Row[]`로 선언한 매개변수에도 넘어올 수 있기 때문입니다. 정적 멤버는 인스턴스의 메서드가 아니라서 세지 않지만, 계산된 이름(`static get [Symbol.species]`: `slice`·`map`·`filter`가 결과를 만드는 생성자)은 모든 사본 메서드로 봅니다.
      - 그런 클래스의 prototype에 대입한 이름(`Shared.prototype.slice = ..`)
      - prototype의 주인을 캐스트하거나 원소 접근으로 적어도 같습니다(PR #109 1차 리뷰 Argus 2번): `(Array as any).prototype.slice = ..`, `(<any>Array).prototype.slice = ..`, `Array["prototype"].slice = ..`, `(Shared as any).prototype.slice = ..`, `Shared["prototype"].slice = ..`. 바꾸는 멤버 자체를 캐스트해도 같습니다(issue #124): `(Array.prototype.slice as unknown) = ..`, `(<unknown>Array.prototype.slice) = ..`, `delete (Array.prototype.slice as any)`. 주인은 괄호·`as`·`<T>`·`!`를 벗겨서 보고, 캐스트 때문에 prototype이 `any`이면 캐스트를 벗긴 주인이 `new`로 만드는 값이 배열인지로 판단합니다. TS에서는 `Array.prototype.slice`에 다른 함수를 대입하면 타입 오류가 나기 쉬워 캐스트를 쓰게 됩니다. 같은 훑기가 모듈 상태 쪽 규칙도 채우므로 `(Map as any).prototype.get = ..`도 `get`을 표준 메서드로 보지 않게 합니다. 주인 자체가 `any` 값이면(`const A: any = Array; A.prototype.slice = ..`, `(globalThis as any).Array.prototype.slice = ..`) 보지 못합니다.
      - 배열이 아닌 클래스의 같은 이름 메서드, 함수의 `prototype`(`any`)에 대입한 것은 세지 않습니다. 클래스와 prototype은 위 파일 훑기에서 모으고, checker에는 처음 사본을 판정할 때 후보마다 한 번만 묻습니다.
  - **이름공간 import**(PR #100 Argus 권장 2): `import * as o from "./other.ts"`의 `o.name`과 `o["name"]`은 checker로 그 export를 풀어, 이름으로 가져와 쓴 것과 똑같이 봅니다(`o.store.bump()`는 `store` 쓰기, `o.bumpAll()`은 `bumpAll` 호출, `[x].forEach(o.log)`는 `log` 쓰기). 다시 내보낸 이름(barrel)과 이름공간 안의 이름공간도 같습니다. 전에는 이름공간을 거친 쓰임을 하나도 보지 않아, 상태를 바꾸는 `o.bumpAll()`이 호출 목록에도 없었습니다. 이름공간 자체를 넘기거나(`f(o)`), 계산된 키로 읽거나(`o[k]`), 내보내지 않은 이름을 읽으면 그 모듈의 무엇이든 부르거나 바꿀 수 있으므로, 그 함수는 `other.ts:*`를 씁니다(상태 이유로 빠짐). 그 모듈이 내보낸 불투명 바인딩은 모두 바뀌는 상태가 되어, 그것을 읽는 다른 함수도 빠집니다. export마다 적지 않고 한 줄로 적어, export n개인 모듈을 넘기는 함수 n개도 선형입니다.
  - **이름 없는 default export**(PR #100 Argus 2차 권장 1): `export default`로 내보낸 화살표 함수·함수 식·객체 리터럴과 이름 없는 default 함수·클래스는 프로젝트 함수도 모듈 바인딩도 아니어서, 이름으로 가져와 부르든(`import addLog from ..`) `o.default(..)`로 부르든 지역 이름처럼 아무것도 적히지 않았습니다. 이제 이런 export는 종류를 모르는 것(`unknown`)으로 보고, 그것을 쓰면 이름공간을 넘긴 것과 같이 그 모듈 전체를 쓴 것(`other.ts:*`)입니다. 그 모듈이 내보낸 불투명 바인딩을 읽는 함수도 빠집니다. 이름 없는 default 함수·클래스 선언(`export default function () {..}`, `export default class {..}`)이 있으면 전에는 TS 추출기(`extract.mjs`)가 TypeError로 끝나서 suggest가 프로젝트 전체에 대해 종료 1로 멈췄고, 이 판정이 쓰일 일이 없었습니다(issue #101, PR #100 Argus 3차 참고 2). 이제 추출기는 그 선언을 `default`라는 항목으로 받고, 이름 있는 default처럼 `export default`를 v1 범위 밖으로 적습니다(전체 변환은 그 줄을 가리키며 멈춤). suggest는 끝까지 돌고 위 판정을 씁니다(`ts_suggest_takes_an_unnamed_default_function_or_class_as_its_whole_module`).
  - **프로젝트 함수가 아닌 모듈 수준 함수 값**: 위 default 화살표, 객체 리터럴의 메서드나 화살표 멤버(`const H = { a: () => SEEN.push(1) }`), 생성자처럼 함수로 따라가지 않는 함수 값이 모듈 상태를 바꾸면, 그 바꿈을 모듈 수준 코드의 바꿈으로 셉니다. 그래서 그 상태를 읽는 함수(`return SEEN.length`)는 바뀌는 상태를 읽는 것으로 빠집니다. 전에는 모듈 수준 코드를 볼 때 함수 값 안으로 들어가지 않아 이런 읽기가 후보로 남았습니다. hermes-agent 코퍼스에서 이 규칙과 위 default 규칙으로 새로 빠진 함수는 0개입니다.
  - **모듈 수준에서 담은 이름공간**(PR #100 Argus 2차 참고 1): 모듈 수준 코드(위 함수 값 안 포함)에서 이름공간이나 종류를 모르는 export를 멤버 읽기 말고 다르게 쓰면(`const NS = o`, 넘기기, 전개), 함수가 이름공간을 넘긴 것과 같이 그 모듈이 내보낸 불투명 바인딩을 모두 바뀌는 상태로 봅니다. 전에는 `NS.COUNTS.push(x)`를 하는 함수 자신만 `NS`를 써서 빠지고, `COUNTS`를 이름으로 읽는 함수는 후보로 남았습니다. 멤버 읽기(`const L = p.LIMIT`)는 그대로 그 export의 쓰임입니다. 코퍼스에서 새로 빠진 함수는 0개입니다.
  - 픽스처: `tests/fixtures/ts/modulestate`에 PR #93 리뷰의 8개 모양과 그 옆의 순수 함수가 있습니다. `tests/fixtures/ts/opaquestate`에 쓰기 모양 22개(PR #98 Argus 리뷰 `tsbypass`·`tsbypass2`의 12개와 `__proto__`, 찾은 것·콜백·반복 변수를 거친 호출, 돌려줌, 일부를 거친 변경 10개)와 읽기 모양 13개가 있습니다(main은 쓰기 22개 중 1개만 잡았습니다). 같은 폴더의 `ns.ts`에는 PR #100 Argus 리뷰 `opq`·`opq2`의 이름공간 모양(쓰기 6개, 호출 1개, 읽기 2개)이 있습니다.
  - hermes-agent의 TS 코드(함수 3,229개): issue #94는 그 전 main보다 117개(3.6%)를 더 뺐습니다. 대부분 nanostores 아톰을 `.get()`/`.set()`하는 함수입니다. issue #99는 main(`fb27ba8`)보다 97개(3.0%)를 더 뺐고, PR #100 리뷰 1차 수정 뒤에는 100개(3.1%)입니다(PR 때보다 10개가 더 빠지고 7개가 돌아옴: 객체를 돌려주는 `return BILLING_REFUSAL_POLICY[code]`류는 빠지고, 원시값 데이터를 복사하거나 순수 함수에 넘기는 함수는 돌아옴. 이름공간 규칙은 이 코퍼스에서 0개). 대부분 모듈 수준 객체를 돌려주거나 다른 객체에 넣는 함수(`return EMPTY`, `style.width = AUTO_VALUE`, `codes.push(INVERSE_CODE)`)입니다. 받은 쪽이 그 객체를 바꾸면 모듈 상태가 바뀌므로 빼는 쪽이 맞습니다. 두 번 모두 main에서 빠지던 함수가 후보로 돌아온 경우는 없습니다.
  - 모듈 바인딩의 타입은 checker에 묻지 않습니다. 물으면 checker가 바인딩마다 모듈의 흐름을 거슬러 걸어(n=2000→4000에 2.5배) 역순 사슬에서는 스택을 넘깁니다. 표준 메서드인지는 함수 안 호출의 심벌로 보고, 그 조회가 스택을 넘기면 상태 쓰기로 봅니다. 등급 계산이 스택을 넘기면 코드 등급입니다.
- **프로파일**: 샘플이면 케이스를 격리 안에서 원본 그대로 `node --cpu-prof --cpu-prof-interval=100`으로 돌립니다(`[original] run`이 `node`로 시작해야 함). 함수의 시간은 가장 바깥 프레임과 그 아래 전부입니다(재귀는 한 번만 셈). V8은 함수를 매개변수 목록의 줄·열로 부르므로, 분석 스크립트가 낸 같은 위치로 맞춥니다.
- **호출 수와 인자 모양**: 같은 케이스를 후보 함수만 감싼 복사본(`partial_link.mjs`의 `watch` 모드)으로 한 번 더 돌립니다. `partial_hooks.mjs`(`node --import`)가 호출 수, 인자 모양, 호출 전후로 달라진 인자를 적습니다. 값은 실행 시점에 확인하고, 한 실행에서 살펴보는 값이 상한을 넘으면 그 뒤 호출은 확인하지 않고 `partly_checked_cases`에 적습니다.
- **점수**: `함수와 그 아래 시간 - 호출 수 x (경계 1회 + 호출당 값 수 x 값 1개 + 호출당 객체 속성 수 x 속성 1개 + 호출당 문자열 길이 x UTF-16 단위 1개)`. 경계 1회는 `TS_BOUNDARY_SECONDS`(0.6µs)입니다. namematch에서 compare가 잰 값(0.45~0.47µs)을 넉넉히 올렸습니다. 값 1개는 `TS_VALUE_SECONDS`(0.3µs), 객체 속성 하나는 그 위에 `TS_FIELD_SECONDS`(1.7µs)입니다. 호출당 값 수와 속성 수는 `partial_hooks.mjs`가 함수마다 처음 200번의 호출에서 인자와 결과가 담은 값(배열·객체·Map 자신, 항목, 필드, 키 하나하나)과 객체 속성을 센 평균입니다(issue #94). 인자를 값 성질까지 확인하며 읽고 결과를 새로 만드는 비용이라, 큰 값을 받는 짧은 함수는 점수가 음수가 됩니다.
  - 두 값은 namematch의 `summarize` core export를 애드온으로 직접 불러 쟀습니다. 빈 배열을 담은 Map 키가 하나 늘 때(값 2개) 0.48~0.52µs, `Match` 객체(속성 3개, 값 4개)가 하나 늘 때 4.7~6.1µs였습니다. 그래서 값 하나 약 0.25µs, 속성 하나 약 1.7µs입니다. 이 값으로 `summarize`는 호출당 148µs를 매기고, compare가 잰 실제 값은 98µs(원본 0.26µs)입니다. `distance`처럼 짧은 문자열 둘을 받는 함수는 호출당 1.5µs입니다.
  - **문자열 길이**(issue #99, PR #98 Momus 참고 1): 문자열과 객체 속성 이름은 값 하나 위에 UTF-16 단위마다 `TS_UNIT_SECONDS`(6ns)를 더합니다. 애드온은 문자열을 통째로 옮겨 쓰므로, 1 MiB 글과 위치를 받아 2,000자만 보는 함수가 값 2개로 세어져 후보 1위에 올랐습니다. namematch의 `rank` export에 빈 목록과 긴 질의를 넣어, 1 KiB와 1 MiB의 차이로 쟀습니다. ASCII는 단위당 5.5~6.0ns(질의를 접는 시간 포함)이고, `matchAll`로 질의를 되돌려 받으면 두 방향에 6.8~7.2ns입니다. 한글(UTF-8 3바이트)은 한 방향에 14.5~15.8ns, 두 방향에 32~34ns라 ASCII 밖 글은 덜 셉니다.
  - **한도 밖의 호출**(issue #99, PR #98 Momus 권장): 한 호출의 값이 10만 개를 넘어 쓸 수 없으면 그쪽(인자나 결과)을 적어도 10만 개로 셉니다. 전에는 세지 않아 가장 큰 호출의 비용이 0이었습니다. 실행 전체의 값 예산을 다 쓴 뒤의 호출은 원시값(숫자, 문자열, 불리언 등)만 주고받으면 걷지 않고 그대로 셉니다. 배열·객체·Map을 주고받으면 셀 수 없으므로, 그 함수는 거기서 세기를 멈춥니다. 그 앞에서 센 호출이 하나도 없으면 `cost_unchecked`로 뺍니다. 전에는 같은 함수라도 예산 앞에서 부르면 -435ms, 뒤에서 부르면 +14ms였습니다. 앞에서 센 호출이 있으면 그 평균을 모든 호출에 씁니다. 처음 200번의 평균을 나머지 호출에 쓰는 것과 같습니다(PR #100 Momus 권장 2: 100개 배열로 50번 세고 예산 뒤에 250번 더 불린 `hot`이 빠졌는데, 예산이 남은 실행에서는 +216ms로 1위였습니다). 쓰다 실패한 값도 예산에서 뺍니다. 전에는 10만 개를 넘는 인자가 매번 10만 개를 걷고도 예산을 쓰지 않았습니다.
- **인자에서 닿는 객체를 돌려주는 함수**(`returns_argument`, issue #94): 같은 실행에서 함수마다 처음 200번의 호출에 대해 결과(또는 결과 안)의 배열·객체·Map을 모으고, 인자를 걸으며 그중 하나를 처음 만나면 멈춥니다. 만나면 뺍니다. core는 새 객체를 돌려주므로 `===`가 달라지고, 호출한 쪽이 돌려받은 값을 바꿔도 인자는 바뀌지 않습니다. Python의 `aliased`와 같은 규칙입니다. 결과나 인자가 모두 원시값이면 걷지 않고 확인한 것으로 봅니다.
  - **확인하지 못한 함수**(`returns_unchecked`, issue #99): 결과나 인자가 10만 개를 넘거나 실행의 값 예산을 다 써서 끝까지 걷지 못한 호출이 하나라도 있으면 뺍니다. 전에는 그런 호출을 건너뛰어, 예산 뒤에 `rows[0]`을 돌려준 `firstLate`가 후보 1위에 남았습니다. Python의 issue #96 규칙과 같습니다.
  - 일부만 확인한 케이스의 안내는 뒤의 호출에서 보지 않은 것(인자 변경, 인자 모양, 돌려준 인자, 경계를 넘는 값의 수)과 그 때문에 빠지는 이유(`returns_unchecked`, `cost_unchecked`)를 적습니다.

## 경계

| TypeScript | Rust | 넘지 않는 값(원본으로 되돌아감) |
|---|---|---|
| `number` | `f64` | 없음. -0, NaN, ±Infinity, 2^53 밖 정수, 비정규 수까지 비트 그대로 |
| `string` | `String`(인자는 `&str`) | 짝 없는 대리 문자(`surrogate`) |
| `boolean` | `bool` | |
| `T \| null` | `Option<T>`(None은 `null`) | |
| `T \| undefined`, `x?: T` | `Option<T>`(None은 `undefined`, 선택 속성은 없음) | |
| `T[]` | `Vec<T>`(인자는 `&[T]`) | 구멍, 하위 클래스, 프록시. 미리 잡는 자리는 4096개까지라, 길이만 큰 구멍 난 배열(길이 2^32-1)도 프로세스를 멈추지 않고 원본으로 돌아갑니다(`edge`의 `huge` 케이스, issue #94) |
| 선언된 `interface`, 객체 `type` | core의 구조체(선언 순서) | 다른 프로토타입, 프록시, 선언에 없는 속성, getter·숨은·심벌 속성, 빠진 필수 속성 |
| `Map<string, T>` | `IndexMap<String, T>`(삽입 순서) | 하위 클래스, 프록시, 문자열이 아닌 키 |
| `Map<number, T>` | `IndexMap<js::NumKey, T>`(삽입 순서) | 하위 클래스, 프록시, 수가 아닌 키 |

- **number를 정수와 실수로 나누지 않는 이유**: JavaScript의 수 타입은 하나이고, 지금 core 규칙도 TS의 `number`를 언제나 `f64`로 씁니다. 값만 보고 `1`과 `1.0`을 가를 근거가 없고, 2^53 밖 정수는 JS에서도 이미 근삿값이라 정수로 바꾸면 오히려 값이 달라집니다.
- **객체와 배열은 새로 만들어 돌려줍니다**: core가 돌려준 객체의 속성은 선언 순서로 들어갑니다. 원본이 다른 순서로 객체를 만들면(`{ label, x }`, 만든 뒤에 선택 속성을 더하는 코드) `Object.keys`나 `JSON.stringify`에 차이가 보입니다. 이때 케이스와 함수 대조가 다름으로 잡아 실패로 닫습니다(`edge`의 `order` 케이스). 원본이 인자를 그대로 돌려주는 경우의 객체 동일성(`===`)은 지켜지지 않으므로, `suggest`가 그런 함수를 `returns_argument`로 뺍니다. core의 객체는 프로토타입이 `Object.prototype`입니다. 원본이 null 프로토타입 객체를 돌려주면 함수 대조의 값 기록(`partial_values.mjs`의 `nullobject`)이 둘을 다르게 적어 다름으로 잡습니다.
- **숫자 키 Map**(issue #94): core 규칙이 `Map<number, T>`를 `IndexMap<js::NumKey, T>`로 씁니다. 전체 변환도 같습니다. `f64`에는 `Hash`가 없어서, 런타임의 `js::NumKey`가 JS `Map`처럼 SameValueZero로 키를 비교합니다.
  - -0과 +0은 같은 키이고 +0으로 남습니다(`m.set(-0, v)`가 +0으로 넣는 것과 같음). NaN끼리도 같은 키입니다.
  - 그 밖의 수는 비트 그대로 다른 키입니다. 2^53 밖 정수도 정수 타입으로 바꾸지 않습니다. 그래서 2^53과 2^53+2는 다른 키이고, 2^53+1은 JS에서도 2^53입니다.
  - 순서는 넣은 순서입니다. 경계를 넘을 때 키는 이미 SameValueZero로 서로 다르므로 합쳐지는 키가 없습니다.
  - core는 `js::NumKey::new(n)`으로 키를 만들고 `.value()`로 수를 읽습니다. JSON에서 키는 `String(n)`으로 씁니다.
  - `Record<number, T>`의 키는 속성 이름(문자열)이라 여기에 들지 않습니다. `Set<number>`도 경계 타입이 아니므로 그대로입니다.
  - 프롬프트: 런타임 개요의 `NumKey`는 crate 개요에 `js::NumKey`가 나오거나, 프롬프트가 보여 주는 TypeScript(채울 함수, 고칠 모듈의 원문, 케이스 고치기의 모든 원문)에 `Map<number`나 `ReadonlyMap<number`(사이 공백 허용)가 있을 때만 보입니다. 뒤의 것은 함수 본문에서만 숫자 키 Map을 쓰는 경우입니다(issue #99, PR #98 Momus 참고 3). 시그니처에 `NumKey`가 없어도 Rust 본문에는 그 키가 필요합니다. 다른 변환의 프롬프트와 그 녹화는 바뀌지 않습니다. 녹화된 샘플(ts-ledger 등)의 원문에는 숫자 키 Map이 없습니다.
  - 시험: 런타임의 `number_keys_compare_as_map_does`, `edge`의 `keyed`(-0/+0, NaN 두 개, 2^53과 2^53+2, -2^70, 1e300, 비정규 수, 빈 Map, 문자열 키는 `type`으로 되돌아감)
- **예외**: core가 `Exception`을 돌려주면 애드온이 `[1, [name, message]]`로 답하고, 스텁이 원본을 실행해 원본의 예외를 던집니다. 이름이나 메시지가 원본과 다르면 core 실패입니다.
- 그 밖의 타입(클래스 인스턴스, 튜플, `Record`, 다른 유니온, 함수, `Set`, 리터럴 타입, `any`, `unknown`)은 경계를 넘지 않습니다.

값은 napi의 변환 대신 원시 N-API 호출로 읽고 만듭니다(`src/partial/ts/bind/conv.rs`). napi의 변환은 문자열을 UTF-8로 읽어 짝 없는 대리 문자를 U+FFFD로 바꾸고, 선언된 타입에 아무 객체나 받고, getter와 프록시 트랩을 실행하기 때문입니다.

## bind 크레이트

- `Cargo.toml`: `napi =3.17.0`(`default-features = false`, `napi6`), `napi-derive =3.8.0`, 빌드 의존성 `napi-build =2.7.0`, `overflow-checks = true`.
- `Cargo.lock`: 규칙의 템플릿(`src/partial/ts/bind/Cargo.lock`, 패키지 48개와 체크섬)입니다. `compare`가 `cargo fetch --locked`로 내려받고 격리 안에서 `cargo build --release --frozen`으로 빌드합니다.
- `build.rs`: napi-build의 링크 설정 한 줄입니다. 빌드 때 실행되는 코드라 다른 파일처럼 바이트 비교한 뒤, 템플릿의 SHA-256(`BUILD_RS_SHA256`)과도 대조합니다.
- `src/conv.rs`: 고정 변환입니다. `src/lib.rs`: 함수마다 `fN` 래퍼(인자 읽기, core 호출, 답 만들기)와 모듈 등록(`napi-derive`의 `module_exports`)입니다. `unsafe`는 이 두 파일에만 있고 core는 `#![forbid(unsafe_code)]`입니다.
- 애드온의 답은 `[0, 값]`, `[1, [이름, 메시지]]`(core 예외), `[2, 이유]`(넘지 않은 값: `type`, `surrogate`, 바인딩 자체 실패 `bind`), `[3, 메시지]`(패닉)입니다. 패닉 메시지는 출력하지 않습니다.

## 연결 코드

`frontends/ts/partial_link.mjs`가 원본 복사본(`ts/`)을 고칩니다.

- 고른 함수의 선언, 타입 매개변수, 매개변수, 반환 타입은 그대로 두고 본문만 애드온 호출로 바꿉니다. 원래 본문은 같은 시그니처의 `__rustport_orig_<이름>`으로 파일 끝에 둡니다.
- 모듈의 첫 문장이 `__rustport_link.cjs`를 엽니다. Node가 그 파일을 ES 모듈로 실행하면 `import * as __rp_link_ns`, CommonJS면 `require`입니다(`.mts`/`.cts`, 가장 가까운 `package.json`의 `type`, 없으면 구문으로 판단). tsc용 타입 선언 `__rustport_link.d.cts`도 함께 둡니다.
  - 스텁과 끝의 등록은 `__rp_link_ns.default`를 쓰고, 없으면 모듈 자체를 씁니다(issue #94). Node의 ES import와 tsc의 `esModuleInterop`은 `module.exports`를 `default`에 두고, `require`와 `esModuleInterop` 없는 tsc CommonJS 출력은 그대로 줍니다. 전에는 default import라서, tsc를 `module: commonjs`, `esModuleInterop: false`로 쓰면 없는 `.default`를 읽어 로드할 때 TypeError가 났습니다.
  - 꺼내는 일은 맨 위에서 한 번이 아니라 스텁마다 합니다. 모듈 순환에서는 이 모듈의 문장이 돌기 전에 다른 모듈이 연결된 함수를 부를 수 있는데, 그때도 namespace 바인딩은 이미 정해져 있기 때문입니다.
- **전역 묶기**: `__rustport_link.cjs`는 처음 로드될 때 `Object.prototype`, `Array.prototype`, `Map`, `Map.prototype.forEach/set/size`, `Object.getOwnPropertyDescriptor`, `util.types.isProxy`를 잡아 애드온의 `init`에 넘기고(Node 환경별 instance data), 그 뒤로는 전역을 찾지 않습니다. 프로그램이 이 전역들과 `JSON.stringify`, `Array.isArray`, `Reflect.apply`를 바꿔도 결과가 같은지 `tests/fixtures/ts/edge`의 `tamper` 케이스로 확인합니다. 연결 코드보다 먼저 평가되는 모듈이 전역을 바꾸는 경우는 막지 못합니다.
- **판정**: 스텁은 애드온 답이 값이 아니면 원본을 실행합니다. rustport가 지켜보는 실행(`compare`의 케이스, 함수 대조)에서만 이유를 세고, 호출마다 core 실패를 판정합니다. 원본은 값을 냈는데 core가 예외나 패닉을 낸 경우, 예외 이름이나 메시지가 다른 경우, `bind`가 core 실패입니다. `type`과 `surrogate`는 core에 닿지 않은 호출로 따로 셉니다.
- `compare`는 폴더의 `ts/`를 실행하지 않고, 샘플 원본에서 다시 연결하고 빌드한 애드온을 `rustport.node`로 옆에 둡니다.
- tsc로 컴파일하는 프로젝트는 tsc 출력 폴더에 `__rustport_link.cjs`와 `rustport.node`를 함께 두면 됩니다. namematch에서 원본과 연결된 복사본의 tsc 오류가 같고(@types/node가 없어 생기는 12개), 컴파일한 JS가 케이스 4개에서 같은 출력을 내는 것을 확인했습니다.
  - 시험 `linked_code_loads_under_every_tsc_module_setting`이 모듈 설정 세 가지를 확인합니다: `module: nodenext`, `module: commonjs` + `esModuleInterop: true`, `module: commonjs` + `esModuleInterop: false`(TS 6에서는 `ignoreDeprecations: "6.0"`이 필요).
  - 세 설정 모두에서 원본과 연결된 복사본이 tsc 오류 없이 컴파일되고 같은 출력을 냅니다. 모든 호출에 "되돌아감"으로 답하는 대역 helper로 스텁 호출 3번과 등록 2번을 셉니다. 모듈 순환으로 모듈 문장보다 먼저 부르는 호출도 들어 있습니다.

## compare --partial

Python과 같은 판정입니다.

- 케이스를 연결된 복사본으로 돌립니다(`node --import=partial_hooks.mjs?mode=run`). 판정 기록은 `process.on("exit")`에서 쓰므로, 시그널이나 `process.abort()`로 끝난 케이스는 기록이 없어 실패로 닫습니다.
- 케이스의 원본 시간도 같은 hooks(`mode=run`) 아래에서 샘플의 원본 소스로 잽니다. hooks를 읽고 기록을 쓰는 고정 비용이 양쪽에 똑같이 들어가므로, 케이스 시간의 차이는 연결 코드와 애드온과 core에서 생긴 것입니다(issue #92. Python과 같은 공용 `run_linked`).
- 고른 함수만 감싼 복사본(`capture`)으로 케이스가 준 인자와 결과를 적고, 호출 전후로 인자가 달라졌으면 실패로 셉니다.
- `frontends/ts/partial_calls.mjs`가 기록된 호출마다 원본, 연결된 함수, core 단독을 돌려 비교하고 시간을 잽니다. 보고서는 작업 폴더의 `calls-report.json`에 쓰고(이미 있으면 실패), rustport는 표준 출력을 읽지 않습니다(issue #99, [docs/partial.md](partial.md)의 "core가 닿지 않는 것"). core는 같은 프로세스에 실리므로, 표준 출력에 가짜 보고서를 내고 끝내도 파일이 없어 실패합니다. core에는 Python과 같은 부분 변환 core 규칙을 씁니다(`js::console_log`, `js::exit`, `js::argv`, `js::rt_write_file` 등 거절). 실행하는 동안 프로젝트가 `process.stdout.write`나 `console.log`로 쓰는 출력(import할 때 출력하는 모듈 등)은 stderr로 돌려, 실패한 대조의 로그에 나오게 합니다(issue #94, `edge` 시험의 `edge.ts`가 import될 때 한 줄을 씁니다). 원본을 잴 때는 원본이 부르는 다른 고른 함수도 원본으로 돌게 해, 원본 시간에 Rust가 섞이지 않게 합니다. 마지막으로 애드온의 고정 함수 `rustportEcho`를 스텁 모양으로 감싸 경계 1회를 잽니다(보고서의 `boundary_us`).

## 샘플 namematch

`samples/ts/namematch`는 제품명 목록에서 오타가 섞인 검색어와 가장 가까운 이름을 찾는 CLI입니다.

- `minihttp.ts`(Express를 흉내 낸 라우터, `HttpError`), `handlers.ts`(요청 해석과 응답), `store.ts`(파일 읽기·쓰기, 이름 생성), `main.ts`(인자)가 바깥층입니다.
- `matchcore.ts`가 계산 핵심입니다: `fold`, UTF-16 단위 편집 거리 `distance`, `similarity`, `rank`, `matchAll`, `summarize`.
- 케이스 14개: 기본, stdin 목록, 한 검색어, 한글과 이모지, 결과 파일, 문턱 미달, 반복 검색어, 일치 없음, limit 0·2.5(core의 `RangeError`), 숫자 아닌 limit, 없는 파일, 사용 오류, 이름 2500개를 만드는 벤치입니다.
- `reference-partial/`: `matchAll`, `rank`, `summarize`를 고르고(함께 옮길 함수 `distance`, `fold`, `similarity`), 손으로 쓴 core `matchcore.rs`를 둡니다.

서버(2 vCPU, Node 26)에서 reference로 잰 값: 14/14 통과, 함수 대조 차이 0, core 실패 0, 되돌아간 호출 `exception 3`, 경계 1회 0.46µs. 벤치 케이스는 원본 423.9ms, 부분 변환 204.1ms입니다. 호출당 `matchAll` 2.8배, `rank` 2.3배 빨라졌습니다(실행마다 조금씩 다릅니다). `summarize`는 원본이 짧은 반복문(0.3µs)이라, 인자의 Match 객체 약 60개를 값 성질까지 확인하며 읽는 비용(약 100µs) 때문에 느려집니다. `suggest`도 이 함수를 6위로 둡니다. 샘플에 넣은 것은 Map, 객체, 선택 속성, `null` 경계를 실제로 지나게 하려는 것입니다. `suggest`의 상위 3개는 `matchAll`, `rank`, `distance`입니다.

## 시간 상한 시험

`tests/partial_ts.rs`가 n=2000과 4000의 최악 모양으로 새 조회를 잽니다. 두 배의 n은 세 배 시간 안이어야 합니다(선형이면 약 두 배, 이차면 네 배). 연결은 빨라서(약 0.6초와 1.3초) 크기마다 두 번 재서 빠른 쪽으로 2.5배 + 0.5초 안이어야 합니다. 한 번에 60초(suggest는 120초) 안이어야 합니다. 모양은 다음과 같습니다.

- 호출 사슬 n
- 같은 이름 메서드를 가진 클래스 n개
- 저마다 interface를 매개변수로 받는 함수 n개(경계 모양 조회)
- 매개변수를 n번 바꾸는 함수
- 화살표 함수 n개
- 한 모듈에서 함수 2n개 연결하기
- 모듈 이름 조회(issue #94): `console` 별칭 사슬 n과 그것을 쓰는 함수 n개, 뒤에 선언된 이름을 가리키는 역순 사슬 n(`Math`로 끝남), `[Date.now()]`에서 시작하는 배열 사슬 n, 호출로 만든 카운터와 `Math`에서 구조 분해한 이름 n개씩, 메서드를 가진 객체와 배열 n개씩. 각 모양이 찾아야 할 사실(`console.log`, `Math.random`, `Date`, 상태 쓰기)도 확인합니다.
- 불투명 바인딩의 쓰임(issue #99, `ts_facts_of_2000_opaque_uses_read_in_time`): 속성 n개인 표의 속성을 하나씩 읽는 함수 n개, 앞 이름을 넘겨받는 지역 이름 n개의 사슬(마지막을 부름), 타입이 붙은 함수 표에서 이름을 찾는 함수 n개, 다음 함수의 호출을 돌려주는 함수로 만든 바인딩 n개, 표의 행을 콜백에 넘기는 함수 n개, export n개인 모듈의 이름공간에서 하나씩 읽는 함수 n개와 이름공간을 넘기는 함수 n개. 사슬과 이름공간을 넘기는 것은 쓰기, 나머지는 읽기인지도 확인합니다.
- 복사와 넘기기(PR #100 리뷰 1차, `ts_facts_of_2000_copies_read_in_time`): 원시값 멤버 n개인 객체를 전개하는 함수 n개, 매개변수를 다음 함수에 넘기는 n단계 사슬(마지막이 바꿈)과 그 사슬의 각 단계에 표의 행을 넘기는 함수 n개, 바꾼 표준 메서드 n개와 바뀌지 않은 표준 메서드를 부르는 함수. 바뀌는 사슬에 넘기는 것은 쓰기, 나머지는 읽기인지도 확인합니다. 위 불투명 바인딩 모양과 한 프로그램에 넣으면 n=4000에서 프런트엔드의 데이터 한도 1 GiB를 넘어서 따로 둡니다. 부분마다 이 규칙 전(`d8d2ba9`)과 후의 최대 메모리를 재 보니 같았습니다(n=4000에서 18만~28만 kB).
- 객체 인자(PR #100 Momus 2차 참고 4, `ts_facts_of_2000_object_arguments_read_in_time`): 멤버 n개인 객체 하나와 모듈 배열을 같은 프로젝트 함수에 넘기는 호출 4개씩을 가진 함수 n개, 화살표 멤버가 있는 객체와 배열을 넘기는 함수 하나. 다른 인자가 함수일 수 있는지 보려고 그 객체의 멤버를 호출마다 훑어 n²였습니다(Momus의 호출 1개 모양에서 n=2000/4000/8000에 2.7/6.2/19.3초, 이 시험 모양에서 5.8/16.9초). 이제 타입마다 한 번만 봅니다(같은 모양 2.3/3.6초). 이전 비율 2.3~2.9배는 3배 + 1초 한도 안이라서, n=4000은 객체 대신 숫자를 넘기는 같은 크기 프로그램의 2배 + 1초 안이어야 한다는 단언도 둡니다. 평범한 멤버의 객체와 같이 넘긴 배열은 읽기, 화살표 멤버가 있는 객체와 같이 넘긴 배열은 쓰기인지도 확인합니다. 화살표 멤버(`{ run: () => 1 }`)는 이 시험을 만들며 찾은 구멍입니다. 전에는 멤버의 선언 모양만 보아서 함수로 보지 못했고, 이제 checker로 멤버 타입을 봅니다(호출 시그니처, `any`, `unknown`). 코퍼스의 판정은 바뀌지 않았습니다.
- `??`·`||`·`&&`·조건식의 갈래(issue #101, `ts_facts_of_2000_either_sides_read_in_time`): 함수 하나에 지역 이름 n개가 저마다 앞의 두 이름 중 하나에서 오고(`(c ? y1 : y0) ?? y1`, 거슬러 가는 길이 이름마다 두 배로 늚) 모두 바뀌며, n개를 모두 담은 `??` 나무 하나를 지역 이름 n개가 더 받아 바꿉니다. 그리고 조건식으로 고른 매개변수를 그 자리에서 바꾸고 `??`로 받은 지역 이름을 바꾸는 함수 n개가 있습니다. 첫 함수의 바뀐 매개변수가 `p`와 `q`이고 나머지가 `a`, `b`, `d`인지도 확인합니다. `??` 나무는 균형을 맞춰 깊이가 log n이라, 프런트엔드와 TypeScript의 재귀가 n 깊이로 내려가지 않습니다.
- 사본과 원소 쓰기(issue #101, `ts_facts_of_2000_changed_copies_read_in_time`): 함수 하나에 지역 이름 n개가 저마다 앞 이름의 `slice()`이고, 모두 `push`와 원소 쓰기를 받아 두 단계로 다 닿습니다. 지역 이름 n개로 된 `??` 나무 하나를 이름 n개로 구조 분해하고 저마다 `push`하는 함수도 있습니다. 이 이름들은 모두 같은 식에서 오므로, 식마다 한 번만 걷는 메모가 없으면 나무를 n번 걷습니다(n=2000에서 메모 없이 157초, 있으면 2초). 그리고 매개변수의 `map` 사본만 정렬하는 함수 n개와 `filter` 사본의 원소를 바꾸는 함수 n개가 있습니다. 첫 함수와 원소를 바꾸는 함수는 매개변수를 바꾸고, 사본만 정렬하는 함수는 바꾸지 않는지도 확인합니다.
- 지역 이름 없는 사본 쓰기(PR #105, `ts_facts_of_2000_writes_through_unnamed_copies_read_in_time`):
  - 첫째 모양은 `.slice()[0].xs.pop()!.xs`를 100번 이은 식 하나를 가진 함수 n/100개입니다. 이 식에서는 `pop`마다 쓰기이므로, 앞의 사본과 `pop`을 모두 거슬러 걷습니다. 사슬 하나를 200번 넘게 이으면 우리 코드보다 TypeScript binder가 먼저 스택을 넘기므로, 사슬 하나의 길이는 100으로 둡니다.
  - 둘째는 `filter` 사본의 원소에 쓰는 함수 n개, 셋째는 `?:`·`??`·사본 두 번·`find`를 거쳐 쓰는 함수 n개입니다.
  - 모든 함수가 받은 매개변수를 바꾸는 것으로 나오는지 확인합니다.
- 정렬·뒤집은 사본을 거친 쓰기(issue #107, `ts_facts_of_2000_writes_through_sorted_copies_read_in_time`): `a.slice()` 뒤에 `.reverse()`를 100번 이어 원소에 쓰는 함수 n/100개(`reverse`마다 앞 사슬을 쓰므로, 그 쓰기마다 앞의 링크를 사본까지 거슬러 걷습니다), 정렬한 `filter` 사본의 원소에 쓰는 함수 n개, `?:`·사본·`sort`·`reverse`를 거쳐 원소 배열에 넣는 함수 n개, 타입 단언·쉼표·`?:`·사본·`reverse`를 거쳐 쓰는 함수 n개입니다. 모든 함수가 받은 매개변수를 바꾸는 것으로 나오는지 확인합니다.
- 쓴 사슬의 길이(PR #109 1차 리뷰 Momus 5번, `ts_facts_of_longer_written_chains_read_in_time`): 위 시험은 사슬이 100으로 고정이고 n은 함수 수만 늘려서, 사슬 길이에 대한 비용은 재지 않았습니다. 이 시험은 `.reverse()` 링크 60,000개를 길이 20인 사슬 3,000개와 길이 600인 사슬 100개로 나눠(길이 1000은 이 스크립트와 상관없이 TypeScript의 binder에서 스택이 넘쳐 읽지 못하고, 스크립트를 직접 돌리면 800까지는 읽힙니다), 긴 쪽이 짧은 쪽의 세 배 더하기 1초 안인지 봅니다. 사슬은 번갈아 사본 뒤(`a.slice().reverse()..[0].n = 1`)와 매개변수 자체(`a.reverse()..[0].n = 1`)에서 시작하고, 모든 함수가 `a`를 바꾸는 것으로 나오는지도 확인합니다. 스크립트를 직접 돌려 잰 값(두 번 중 빠른 쪽, 길이 20 / 600): 고치기 전 1.15초 / 13.9초, 지금 0.74초 / 1.17초, main 0.52초 / 0.44초입니다. 걷기 기억만 끄면 0.89초 / 7.5초, 이름 기억만 끄면 0.95초 / 7.9초라서 둘 다 이 시험이 잡습니다. 사본에서 시작한 사슬은 쓰기마다 갈래 걷기를 64단계까지 한 번 더 하므로 main보다는 느립니다.
- 바꾼 사본 메서드(issue #107, `ts_facts_of_2000_replaced_copies_read_in_time`): `slice`·`map`을 선언하고 prototype의 `map`에 대입하는 배열이 아닌 클래스 n개(후보마다 checker 한 번), `filter`를 바꾼 `Array` 하위 클래스 하나, `filter` 사본을 바꾸는 함수 n개(매개변수를 바꿈)와 `slice` 사본을 바꾸는 함수 n개(여전히 사본)입니다.
- observe 실행의 호출별 확인(issue #94: 인자에서 닿는 객체, 값 수와 속성 수): 함수 2n개가 저마다 배열 n개를 담은 배열을 받고, 절반은 그 안의 배열을, 절반은 새 배열을 돌려줍니다(`ts_observe_of_2000_functions_runs_in_time`). 실행 전체의 값 예산이 확인을 끝내므로 케이스는 일부만 확인한 것으로 남고, 처음 호출은 돌려준 인자를 가려냅니다. 예산 뒤의 마지막 함수는 `cost_unchecked`로 빠집니다(issue #99).

`tests/fixtures/ts/edge`의 `many` 케이스는 숫자 2000개 배열로 2000번 부르는 호출을 기록기가 상한 안에서 확인하는지 봅니다. 프로파일 트리는 깊이 20000의 재귀로 단위 시험합니다.
