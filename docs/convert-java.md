# Java 변환

Java 프로젝트(`src/`의 `.java` 파일, JDK 표준 라이브러리만)를 Rust로 옮깁니다(issue #344). 규칙이 타입, 시그니처, 정적 필드와 초기화 순서를 쓰고, 함수 본문은 모델이 채웁니다.

**실제 모델로는 아직 한 번도 확인하지 않았습니다.** 본문을 채워 끝까지 가는 길은 사람이 손으로 쓴 응답으로만 시험했습니다(아래 "시험"). 모델이 Java를 얼마나 잘 옮기는지는 모릅니다. 부분 변환(`suggest`, `--partial`)은 없습니다.

```
target/debug/rustport convert <Java 프로젝트> --out /tmp/app --target-dir target/convert
target/debug/rustport convert <Java 프로젝트> --out /tmp/skel --skeleton-only --target-dir target/convert
```

## 단계

1. Java 프런트엔드(`frontends/java`)가 소스를 읽어 IR(JSON)을 만듭니다([ir.md](ir.md)의 "Java 필드").
2. 범위 밖이 하나라도 있으면 멈춥니다(종료 코드 1). 프런트엔드가 적은 것(`unsupported`), 규칙이 뼈대로 쓰지 못하는 것, 런타임에 아직 없는 JDK 멤버를 모두 `파일:줄: 이유: 발췌`로 적습니다. 보고서에서는 파일 작업이 `file_operations_outside_v1`, 나머지가 `java_outside_range`입니다. 다른 언어와 달리 `--skeleton-only`에서도 멈춥니다. 런타임에 없는 것을 쓰는 뼈대는 채울 수 없는데 채울 수 있는 것처럼 보이기 때문입니다.
3. 뼈대 규칙(`src/skeleton/jvm_rules/`)이 파일마다 Rust 모듈을 씁니다.
4. 런타임(`src/jvm.rs`, `src/jvm/*.rs`)을 함께 넣습니다. 다른 언어처럼 그 언어의 런타임 파일을 모두 넣습니다. 외부 크레이트는 쓰지 않습니다. `--skeleton-only`는 여기서 격리 안의 `cargo check`로 끝납니다.
5. 모델이 모듈마다 본문을 채우고(아래 "모델 채우기"), 빌드 오류와 다른 케이스를 돌려주며 고칩니다. [convert.md](convert.md)의 공통 단계와 같습니다.

샘플 `samples/java/tabbook`은 지금 2단계에서 멈춥니다. 런타임에 `split("\\s+")`(`BookReader.java:52`)가 없습니다.

## 모델 채우기

- 시스템 프롬프트(`src/fill/prompt.rs`의 `SYSTEM_JAVA`)는 뼈대와 런타임이 정한 것을 본문에서 어떻게 쓰는지만 적습니다.
  - 정수는 넘칩니다: `+`는 `wrapping_add`, `/`는 `jvm::div(a, b)?`. `byte`, `short`, `char`는 먼저 `i32`가 됩니다. 글자의 길이와 자리는 UTF-16 단위입니다.
  - 예외는 `Err`와 `?`이고, `Result`가 없는 함수에서는 `.or_throw()`입니다. `try`는 언제나 `jvm::attempt(|| ..)`입니다. `Result`가 없는 호출에서 나온 예외도 여기서 잡히기 때문입니다. `catch`는 적힌 순서로 보고, 잡지 않은 것은 그대로 넘깁니다.
  - `finally`는 `catch`까지 끝난 뒤 한 번 돌고, 거기서 나온 것이 앞의 것을 대신합니다. try-with-resources는 자원마다 `try` 하나로, 앞의 것 안에 다음 것이 들어갑니다. 그래서 다음 것을 열다가 실패해도 앞의 것은 닫습니다. 닫다가 난 예외는 먼저 난 예외에 `add_suppressed`로 붙고, 모두 닫은 뒤에 `catch`와 `finally`로 갑니다.
  - 정적 초기화는 규칙이 합니다. 본문은 `class_init()`을 부르지 않고, `hello`와 `hello_body`가 있으면 `hello`를 부릅니다.
  - 출력과 종료, 파일은 런타임으로만 합니다. 파일이나 폴더를 만드는 함수는 이름이 `rt_`로 시작하고, 원본의 그 함수가 부르는 곳에서 부르는 만큼만 부릅니다.
- 사용자 프롬프트는 런타임 개요, 크레이트 개요, 그 모듈의 Java 소스, 채울 자리의 순서입니다. 런타임 개요는 한 변환에서 언제나 같습니다. 자리마다 그 함수가 끝날 수 있는 예외의 이름을 1,000자까지 적고, 나머지는 개수로 적습니다.
- 런타임 개요(`src/fill/runtime_java.rs`)는 런타임의 소스에서 읽은 공개 시그니처와 문서입니다. JVM 런타임은 다른 언어의 것보다 커서(전부 약 13만 7천 자) 그 프로그램에 필요한 파일만 보여 줍니다.
  - 언제나 있는 것: `jvm`의 함수와 매크로, `Object`, `objects`, `JString`, `Throwable`, `attempt`와 `or_throw`
  - 프로그램이 부르는 JDK 멤버의 함수가 있는 파일, 그 함수의 시그니처에 나오는 타입, 크레이트의 타입과 힌트가 부르는 이름, 그 손잡이가 서 있는 타입(`Stack`이면 `List`)
  - 보여 주지 않는 파일의 타입을 쓰는 함수는 개요에서도 뺍니다(`Stream`이 없는 프로그램의 `list.stream()`). 그래서 개요에 나오는 런타임의 타입은 모두 그 안에 선언되어 있습니다. 프런트엔드가 받고 런타임에 있는 JDK 멤버 하나하나에 대해, 그것만 쓰는 프로그램의 개요에 그 함수가 있는지 시험합니다.
  - 런타임 안쪽의 모듈(`tables`, `tree`, `disk` 등), 규칙과 `main.rs`만 부르는 함수는 나오지 않습니다.
  - 매크로로 쓴 메서드(`List`, `Set`, `Queue`의 공통 메서드)는 풀어서 한 번만 보여 주고, 나머지 타입에는 같다고 한 줄로 적습니다.

프롬프트의 크기(글자 수). 견줄 네 샘플은 녹화된 변환의 것입니다. 가장 큰 프롬프트는 시스템 프롬프트를 뺀 사용자 프롬프트 하나의 크기입니다.

| 프로그램 | 시스템 | 런타임 개요 | 크레이트 개요 | 모듈 | 가장 큰 프롬프트 |
|---|---|---|---|---|---|
| `samples/c/wordstat` | 4,520 | 6,084 | 3,412 | 3 | 20,228 |
| `samples/ts/ledger` | 5,008 | 9,534 | 13,919 | 4 | 30,901 |
| `samples/python/csvsum` | 5,531 | 33,905 | 4,433 | 3 | 43,627 |
| `samples/go/invstock` | 6,202 | 34,792 | 6,715 | 3 | 46,766 |
| `samples/java/tabbook` | 10,036 | 75,830 | 18,628 | 9 | 99,953 |
| 범위 안의 공개 Java 프로그램 28개 | 10,036 | 19,721~47,076 | 309~13,782 | 1~8 | 26,197~68,429 |

## 필요한 것

- JDK 17 이상. `PATH`의 `javac`와 `java`를 씁니다. 프로젝트의 클래스를 실행하지 않습니다.
- 런타임의 동작은 JDK 25에 맞춥니다.

## 뼈대 규칙

### 이름

- 파일 하나가 모듈 하나입니다. 모든 파일에 공통인 앞 폴더는 뺍니다(`tabbook/Line.java`는 `line`). `Main.java`는 `main_java`입니다.
- 타입은 자기 이름입니다. 안쪽 클래스 `Main.Row`는 `Row`이고, 같은 이름이 있으면 `Row2`입니다. 나머지는 snake_case입니다.
- Rust의 예약어는 `r#match`로, `self`와 `crate`처럼 그것도 안 되는 것은 `self_`로 씁니다. 규칙이나 Rust가 모든 타입에 주는 메서드의 이름(`clone`, `into`, `new`, `from`, `class_init` 등, `naming.rs`의 `OWN_METHODS`)도 뒤에 `_`를 붙입니다. null일 수 있는 값은 `Option`이라, 그것이 스스로 답하는 `is_some`과 `is_none`도 그렇게 합니다.
- `rt_`로 시작하게 되는 이름은 앞에 `n_`을 붙입니다(`rtWrite(String)`은 `n_rt_write_string`, 필드 `rtLevel`은 `n_rt_level`). `rt_`는 런타임에서 파일을 바꾸는 함수의 이름입니다(아래 "파일 권한"). `RtOpen.java`의 모듈은 `rt_open_java`입니다.
- 이름이 같은 메서드가 둘 이상이면 **모두** 매개변수 타입을 붙입니다(`add(int)`는 `add_int`, `add(Object)`는 `add_object`). 하나라도 원래 이름을 남기면, `remove(int)`와 `remove(Integer)`처럼 Rust에서 인자 타입이 같은 둘 중 틀린 것을 불러도 컴파일되기 때문입니다. 재정의한 메서드는 언제나 같은 이름입니다. `equals`는 `equals(Object)`만 그 이름이고, 다른 타입을 받는 것은 하나뿐이어도 `equals_q`입니다. 생성자는 `new`이고 여럿이면 `new_int_int`입니다.

### 타입

| Java | Rust |
|---|---|
| `int` `long` `short` `byte` | `i32` `i64` `i16` `i8` |
| `char` | `u16`(UTF-16 단위) |
| `double` `float` `boolean` | `f64` `f32` `bool` |
| `Integer` 등 | 같은 기본 타입. null이 올 수 있으면 `Option<i32>` |
| `String` | `jvm::JString` |
| `Object` | `jvm::V` |
| `T[]` | `jvm::Array<T>` |
| JDK의 클래스 | 런타임의 같은 이름. `ArrayList<T>`와 `List<T>`는 둘 다 `jvm::List<T>` |
| `java.util.function`의 인터페이스 | `jvm::Func0`, `Func1`, `Func2` |
| `java.util.stream`의 스트림과 `Collector` | `jvm::Stream<'static, T>`, `jvm::IntStream<'static>`, `jvm::Collector<'static, T, R>` |
| 예외 | `jvm::Throwable` |

- null이 올 수 있는 자리만 `Option<T>`입니다. IR의 `jvm_nullable`이 정하고, 없으면 `T`입니다.
- 인자는 `Copy`이면 값, 아니면 `&T`입니다. 생성자의 인자는 담아 두는 것이라 값입니다. 돌려주는 것은 값입니다.
- 매개변수, 반환값, 필드의 스트림은 `'static`이라 클로저가 쓰는 것을 가져야 합니다(`move`와 `clone()`). 한 함수 안에서만 쓰는 스트림의 클로저는 둘레의 변수를 빌려도 됩니다.
- 예외가 밖으로 나갈 수 있는 함수(IR의 `raises`)는 `Result<T, jvm::Throwable>`을 돌려줍니다. 프로그램의 어떤 코드도 잡지 않는 것(`traps`)뿐이면 `T`를 그대로 돌려주고, 본문이 그 자리에서 `.or_throw()`로 끝냅니다.
- 제네릭의 매개변수는 `T: jvm::Object`입니다. 타입 인자에 null이 올 수 있으면 그 자리가 `Option`입니다(`Maker<Option<jvm::JString>>`). 이때 제네릭 타입의 `T?`는 `Option` 안의 `Option`이 되는데, 런타임의 `equals`, `is_null`, 글로 바꾸기는 둘을 같은 null로 봅니다. `T`로 받는 인자는 숫자나 열거형이어도 빌려 받습니다: `Typed<Integer>`의 `who(T)`는 `who(&5)`이고, 그것을 구현한 클래스의 `who(Integer)`는 `who(5)`입니다.

### 클래스와 레코드

- 클래스의 객체는 손잡이입니다: `struct Tab(pub Rc<TabFields>)`. `Clone`한 것은 같은 객체이고, `Deref`로 필드를 읽습니다. 메서드는 언제나 `&self`를 받습니다.
- 만들어진 뒤에 바뀌는 필드만 `jvm::Field<T>`입니다. `get()`은 복사한 값을 주고 `set(x)`로 바꿉니다. 빌린 채로 다른 코드를 부르는 일이 없으므로, Java에서 되는 재귀와 콜백이 여기서도 됩니다.
- 레코드는 값입니다: `#[derive(Clone)] struct Line { .. }`. 규칙이 접근자와 숨은 생성자를 씁니다. 두 객체가 같은 객체인지 묻는 코드가 있거나(`==`), `equals`를 직접 썼거나 그런 타입의 객체를 담을 수 있거나, 자기 자신을 담으면 클래스처럼 손잡이입니다.
- 객체를 만들지 않는 클래스는 이름만 있습니다(`struct Main;`).
- 타입마다 `impl jvm::Object`가 있습니다. 직접 쓴 `equals`, `hashCode`, `toString`, `compareTo`로 잇고, 없으면 레코드는 필드로, 클래스는 객체 자체로 답합니다. 레코드의 필드는 JDK 25처럼 마지막 것부터 견주고, 레코드가 손잡이이면 같은 객체인지 먼저 봅니다. 자기 `toString`이 없는 객체를 글로 만들면(`Tab@1b6d3586`) 실행마다 다르므로 런타임이 프로그램을 멈춥니다.
- 직접 쓴 `equals(Object)`는 클래스가 다른 객체에 대해서도 그대로 불립니다(`equals_v`). `Object`에 담긴 `a`와 `b`를 견주면 Java처럼 왼쪽 객체의 `equals`가 답하고, `List.contains(x)`와 `Map`의 키는 `x`의 것이 답합니다. `Objects.equals`나 `HashMap`처럼 같은 객체인지 먼저 보는 곳에서는 묻지 않습니다. 상위 클래스의 `compareTo`도 그 아래의 다른 클래스와 견줍니다.
- 생성자의 원문에는 필드의 초기값과 `{ .. }` 블록을 도는 순서로 앞에 붙입니다. Java가 만든 생성자는 초기값이 리터럴이면 규칙이 씁니다.

### 열거형

- `Copy`인 Rust enum과 `impl jvm::Enum`입니다. 필드가 있으면 상수마다 필드 묶음(`OpFields`)을 처음 쓸 때 만들고 `Deref`로 읽습니다.
- 몸이 있는 상수(`PLUS { int apply(..) { .. } }`)의 메서드는 열거형의 `plus_apply`이고, `apply`는 규칙이 `match self`로 씁니다.
- 열거형의 메서드에서 부른 `super.toString()`은 `java.lang.Enum`의 것이라 상수의 이름이고, 상수의 몸에서 부른 것은 그 열거형의 `toString()`입니다. 어느 쪽이든 규칙이 쓴 `super_to_string()`입니다. 한 열거형(`Shape`)에 둘이 다 있으면 앞의 것은 `enum_super_to_string()`, 뒤의 것은 `shape_super_to_string()`입니다.

### 상속과 인터페이스

프로그램 전체를 읽으므로 한 타입 뒤에 올 수 있는 클래스를 모두 압니다.

- 닫힌 것은 enum입니다. 인터페이스, 추상 클래스, 하위 클래스가 있는 클래스가 `enum Shape { Circle(Circle), Square(Square) }`가 되고, `switch`와 `instanceof`는 `match`가 됩니다. 갈래는 실제로 객체가 있는 클래스마다 하나이고, 중간의 인터페이스는 갈래가 되지 않습니다. 넓히는 것은 `.into()`, 좁히는 것은 `as_circle()`과 `Shape::from_v(&v)`입니다.
- 열린 것은 `Rc<dyn ..>`를 담은 손잡이입니다. 람다나 메서드 참조가 될 수 있는 인터페이스와, 구현하는 클래스가 타입 인자를 정해 버린 인터페이스(`implements Visitor<Double>`)입니다. 람다는 `Rule::from_fn(|x| ..)`로 만듭니다.
- 재정의되는 메서드는 함수가 둘입니다. 부르는 쪽이 쓰는 이름(`describe`)은 객체의 클래스를 보고 고르고, 그 클래스 자신의 코드는 `shape_describe`입니다. `super.describe()`는 규칙이 쓴 `super_describe()`입니다. 그 클래스가 재정의하지 않은 메서드도 같습니다. 이때 `self.describe()`를 부르면 하위 클래스의 것이 불릴 수 있습니다. 인터페이스의 이름을 적은 `Loud.super.describe()`는 그 인터페이스의 것입니다. 한 클래스가 이런 호출로 서로 다른 메서드를 부르면 함수가 여럿이고, 인터페이스의 것은 `loud_super_describe()`입니다.
- 상위 클래스의 메서드는 인터페이스를 몰라도 그 기본 메서드를 이깁니다. 같은 메서드인지는 그 클래스가 정한 타입 인자를 넣어 봅니다: `class Won extends Base implements Named<String>`에서 `Base`의 `who(String)`은 `Named<T>`의 `who(T)`입니다.
- 인터페이스가 선언한 `name()`, `toString()`, `getMessage()`처럼 JDK의 상위 클래스가 이미 가진 메서드는, 프로그램에 코드가 없으면 규칙이 JDK의 것으로 잇습니다.
- JDK의 인터페이스를 구현하는 클래스는 규칙이 런타임의 타입으로 잇습니다: `Iterator`와 `Iterable`은 `jvm::Iterate`와 `jvm::Iterable`의 구현, `Runnable`과 `java.util.function`의 것은 `.into()`로 `jvm::Func0` 등. 코드가 하위 클래스나 상수의 몸에만 있으면(`enum Op implements IntBinaryOperator { ADD { .. } }`) 위의 타입에 객체를 보고 고르는 메서드를 둡니다.
- 상위 클래스의 필드는 `base: ShapeFields`에 있고 `Deref`로 이어집니다. 하위 클래스가 있는 클래스의 생성자는 필드 묶음(`ShapeFields::new`)을 만듭니다.
- 하위 클래스가 있는 클래스의 생성자가 만들고 있는 객체를 쓰면(`ALL.add(this)`, 자기 메서드 호출, 람다, 안쪽 객체) 다른 코드가 하위 클래스의 생성자보다 먼저 그 객체를 봅니다. 그래서 상속으로 이어진 클래스 모두가 Java와 같은 순서로 만들어집니다. 규칙이 쓴 `new`가 `ShapeFields::blank()`(0, `false`, null. 컴파일 시점 상수인 `final int n = 3`은 처음부터 3)로 객체를 먼저 만들고 `construct`를 부르며, 모델은 `construct`에서 필드를 `set`으로 채웁니다. `super(..)`는 `Shape::from(self.clone()).construct(..)`입니다. 값을 받기 전에는 null인데 타입이 null을 모르는 필드는 `jvm::Late<T>`이고, 값을 받기 전에 읽으면 프로그램이 멈춥니다.
- 안쪽 클래스가 바깥 객체를 쓰면 `outer`에, 메서드 안의 클래스가 쓰는 지역 변수는 그 이름의 필드에 담습니다. 생성자가 그것을 먼저 받습니다.
- 안쪽 클래스가 바깥의 타입 매개변수를 쓰면(`class Chain<T> { class Node { T value; } }`) 그 매개변수를 자기 것으로 더합니다: `Node<T>`.

### 정적 필드와 정적 초기화

- 컴파일 시점 상수는 `pub const`입니다(글자는 `&'static str`).
- 나머지는 `thread_local` 칸입니다. `Main::count()`로 읽고 `Main::set_count(x)`로 바꿉니다. 같은 이름의 메서드가 있으면 필드 쪽에 숫자를 붙입니다(`lines2()`).
- `class_init()`은 규칙이 씁니다. 처음 쓸 때 한 번, 원본의 순서대로 초기값을 만들고 `static { .. }`을 돕니다. 상위 클래스가 먼저입니다. 도는 중에 다시 부르면 그대로 지나갑니다. 예외로 끝나면 `ExceptionInInitializerError`, 그 뒤로는 `NoClassDefFoundError`입니다. 모두 Java와 같습니다.
- 초기화가 언제 도는지 보일 수 있는 클래스(출력, 다른 클래스의 상태 등. IR의 `static_plain`이 거짓)는 생성자와 정적 메서드도 `class_init()`을 먼저 부릅니다. 이때 모델이 쓰는 본문은 `hello_body`에 있습니다(그런 이름의 메서드가 있으면 `hello_body2`). `main`이 있는 클래스는 `main`보다 먼저 돕니다.

### 예외

- 프로그램의 예외도 `jvm::Throwable`입니다. 클래스마다 그 `Throwable`을 보는 타입이 있습니다. `NotFound::catch(&e)`는 그 클래스나 하위 클래스의 예외일 때만 `Some`이고, `catch` 절의 순서대로 부르면 됩니다.
- 예외가 선언한 필드는 `Throwable`에 함께 실려 다니고 `e.fields.code`로 읽습니다.
- 생성자는 `NotFound::with_super(<super(..)로 만든 것>, NotFoundFields { .. })`입니다. `Throwable`을 담는 칸은 `jvm::Declared`라 `with_super`와 `catch`만 만들 수 있습니다. 구조체를 통째로 만들거나 상위 클래스가 아닌 예외를 넘긴 본문은 컴파일되지 않습니다. 인자를 `super(..)`에 넘기기만 하는 생성자는 규칙이 씁니다.
- 하위 클래스의 `with_super`는 상위 클래스의 생성자가 만든 것으로 새 `Throwable`을 만듭니다. 그래서 하위 클래스가 있는 예외의 생성자는 만들고 있는 객체를 쓸 수 없고, 쓰면 변환이 멈춥니다. 하위 클래스가 없는 예외는 `with_super`로 객체를 만든 뒤에 씁니다.

### 모델이 채울 자리

본문은 `todo!()`이고, 자리마다 원문과 시그니처가 있습니다. 원문에 보이지 않는 사실만 문장으로 붙입니다: 어떤 예외가 `Err`로 나가는지와 그 까닭, 어떤 예외가 그 자리에서 프로그램을 끝내는지, 제네릭 코드와 `Object`에서 null을 어떻게 묻는지(`jvm::Object::is_null(&x)`. `Object`의 null은 `None`과 `Some(V::Null)` 둘입니다), 만들고 있는 객체의 생성자를 어느 이름으로 부르는지, Java에서는 이름이 하나인데 런타임에서는 둘인 것(`list.remove(i)`는 `remove_at(i)`, `list.remove(x)`는 `remove(&x)`, `orElse(null)`은 `into_option()`, `writer.write(text)`는 `write_text(text)`), 이름이 다른 것(`new FileReader(name)`은 `jvm::FileReader::open(name)?`, `file.length()`는 `file_length()`, `new FileWriter(name)`은 `jvm::FileWriter::rt_open(name)?`).

### 응답 검사

모델이 쓴 본문은 `src/fill/accept.rs`를 지나야 크레이트에 들어갑니다. 언어 공통 규칙은 [convert.md](convert.md)에 있고, Java에서 더하는 것은 다음과 같습니다.

- `std::process`는 모두 거절합니다. `System.exit(n)`은 `jvm::system::exit(n)`입니다.
- `std`의 출력 매크로(`println!`, `print!`, `eprintln!`, `eprint!`, `dbg!`)와 `std::io`의 `stdout`·`stderr`·`stdin`을 거절합니다. `System.out.print`는 바로 나가는데 `std`의 stdout은 줄바꿈까지 담아 두므로, 물음이 입력보다 늦게 나오거나 `System.err`와 순서가 바뀔 수 있습니다. 표준 입력은 `jvm::system::input()`을 읽는 `Scanner`나 `BufferedReader`가 먼저 가져간 글자를 잃습니다. 런타임의 매크로는 `jvm::printf!`와 `jvm::eprintf!`뿐이라 이름이 겹치지 않습니다.
- `rt_` 쓰기 함수는 원본 메서드가 파일을 바꿀 때만 받고, 부르는 횟수는 멤버의 이름으로 셉니다. 원본의 호출 하나가 런타임 호출 하나입니다.

| 원본의 멤버 | 런타임 함수 |
|---|---|
| `new FileOutputStream(..)`, `new FileWriter(..)`, `new PrintWriter(이름)` | `rt_open`, `rt_open_with` (세 타입과 두 함수를 함께 셉니다) |
| `File.createNewFile()`, `mkdir()`, `mkdirs()` | `rt_create_new_file`, `rt_mkdir`, `rt_mkdirs` |
| `Files.write(..)` | `rt_write`, `rt_write_lines` (둘을 함께 셉니다) |
| `Files.writeString(..)`, `newBufferedWriter(..)` | `rt_write_string`, `rt_new_buffered_writer` |
| `Files.createFile(..)`, `createDirectory(..)`, `createDirectories(..)` | `rt_create_file`, `rt_create_directory`, `rt_create_directories` |

- `try`의 본문은 Rust에서 `jvm::attempt(|| ..)`의 클로저가 됩니다. 런타임이 그 자리에서 한 번만 부르므로 함수 리터럴로 보지 않고, 그 안의 쓰기는 메서드 본문의 쓰기처럼 셉니다. 그 자리에 쓴 클로저일 때만 그렇습니다. 본문에 `use crate::jvm;`처럼 `jvm::`이 아닌 `jvm`이 있거나 매개변수의 이름이 `jvm`이면 알아보지 못해 그 안의 쓰기를 거절합니다. 다른 클로저와 중첩 함수 안의 쓰기는 원본의 쓰기가 람다나 메서드 참조 안에 있을 때만 받습니다.
- 이미 열린 `Writer`나 `OutputStream`에 쓰는 것(`write`, `print`, `append`)은 세지 않습니다. 파일은 위의 함수로만 열립니다.

스트림을 쓰는 자리에는 클로저와 끝 연산이 `Result`를 주는 것, 주고받는 스트림의 클로저가 `move`여야 하는 것, 배열의 스트림을 만드는 함수(`jvm::arrays::int_stream(&a)`)를 적습니다(`streams.rs`).

## 범위 밖

멈출 때 적는 이유와 함께 봅니다.

- 프런트엔드가 멈추는 것: 스레드, 리플렉션, 시각, 허용 목록(`frontends/java/LibraryTable.java`)에 없는 JDK 멤버와 라이브러리, 실행마다 달라지는 순서와 글. [ir.md](ir.md)의 `unsupported`에 있습니다.
  - 상위 클래스의 메서드가 실행할 때만 인터페이스의 메서드를 대신하는 클래스: `interface Greeter<T> { default String greet(T t) }`와 `class Base { public String greet(Object o) }`가 있을 때의 `class Hello extends Base implements Greeter<String>`. `javac`에게는 다른 메서드이지만 JVM은 `Base`의 것을 부릅니다. 컴파일러가 더한 메서드도 같습니다(`class Base implements Fn<CharSequence>`의 `greet(CharSequence)`는 JVM에 `greet(Object)`로도 있습니다). 한쪽 메서드의 이름을 바꾸면 됩니다(`Hello`에 `greet(String)`을 적으면 컴파일되지 않습니다).
- 원문을 쓰인 그대로 읽으면 Java와 다른 낱말이 되는 글자(`frontends/java/Escapes.java`). Java는 낱말을 나누기 전에 유니코드 이스케이프를 그 글자로 바꾸므로 `"\u0022 + f() + \u0022"`는 `f()`를 부르는 코드인데, 규칙은 원문을 그대로 읽습니다.
  - 멈추는 것: 리터럴과 주석 밖의 이스케이프(`spl\u0069t`), 따옴표·역슬래시·줄바꿈이 되는 이스케이프(주석 안도), 주석을 끝내는 이스케이프(`\u002a/`), 8진 이스케이프를 잇는 이스케이프(`"\1\u0032"`), 이름 속의 보이지 않는 글자(U+200D 등)
  - 글자 하나를 나타낼 뿐인 것(`"\uAC00"`, `"\u001b[0m"`)과 이스케이프가 아닌 것(`"\\u0022"`)은 그대로 받습니다.
- 위에 프로그램의 타입이 한 줄로 25개를 넘는 타입. 타입마다 아래의 모든 타입을 담는 enum과 위의 모든 타입으로 가는 변환을 쓰므로 뼈대가 깊이의 세제곱으로 커집니다(200단이면 139 MB).
- 런타임에 없거나 규칙의 이름표에 아직 넣지 않은 JDK 멤버와 타입: `the JVM runtime has no java.lang.Math.sin(double)`.
  - 있는지는 런타임의 소스에서 읽습니다. 표(`library.rs`의 `TABLE`)는 어느 이름으로 찾을지만 정하므로, 런타임에 함수가 더해지면 따로 고치지 않아도 통과합니다. 본문이 `todo!()`이거나 그런 함수를 부르는 함수는 없는 것으로 칩니다.
  - 이름이 같고 인자의 타입만 다른 것은 표에 하나씩 적습니다(`write(int)`는 `write`, `write(String)`은 `write_text`, `write(byte[])`는 `write_bytes`). 적지 않은 것은 이름만으로 찾습니다. 파일이나 폴더를 만드는 멤버는 함수의 이름이 `rt_`로 시작해서 모두 적습니다.
  - `Math.sin`, `cos`, `tan`, `exp`, `log`처럼 마지막 비트까지 같다고 할 수 없는 것은 런타임에 두지 않으므로 여기서 멈춥니다.
- `Locale.ROOT`, `US`, `ENGLISH`가 아닌 로캘. 이 셋은 `printf`와 `format`의 결과가 로캘이 없을 때와 같아서 규칙이 빼고, 다른 로캘(`Locale.GERMANY`, `Locale.getDefault()`, 매개변수로 받은 `Locale`)은 소수점과 자릿점이 달라질 수 있어 멈춥니다. 문자 집합도 `StandardCharsets.UTF_8`만 받습니다. `Charset` 타입의 필드, 매개변수, 레코드의 칸, 반환값은 값이 `UTF_8`이어도 멈춥니다(`the JVM runtime has no java.nio.charset.Charset`). 메서드 안의 변수에 담는 것은 괜찮습니다.
- 정규식이 필요한 `split`: `the JVM runtime has no String.split with the pattern "\\s+"`. 글자 그대로인 패턴(`","`, `"\\|"`, `"[.]"`)만 됩니다. 패턴의 값을 모르면 프런트엔드가 `regular expression outside the v1 range`로 멈춥니다.
- 실행마다 달라지는 값: 씨앗 없는 `new Random()`, `Math.random()`, 지금 시각. 출력이 실행마다 달라 똑같이 실행되는지 확인할 수 없습니다. 씨앗을 주거나(`new Random(42L)`) 인자로 받게 고치면 됩니다.
- 스트림
  - 변환 전에 멈추는 것: `parallel()`과 `parallelStream()`, 허용 목록에 없는 멤버(`Collectors.teeing`, `mapMulti`, `Stream.builder`, `onClose`).
  - 순서가 실행마다 달라지는 원천(`Set.of(1, 2).stream()`)에서 그 순서가 드러나는 것. 끝 연산이 순서와 상관없어도(`count`, `sum`, `sorted`) 스트림에 준 함수가 출력하거나 자기 것이 아닌 것을 바꾸면 멈춥니다. 자기 것으로 보는 것은 그 함수 안에서 `new`나 배열로 만든 것(그것을 담은 지역 변수, `subList`나 `keySet`처럼 그것의 한 부분도)과 받은 원소 자체뿐입니다. 필드, 매개변수, 메서드가 돌려준 것(`groups.get(k).add(x)`), `for`가 꺼낸 것, 배열 안의 배열은 바꾸면 멈춥니다. `Iterator`나 `Random`에서 다음 값을 꺼내는 것도 바꾸는 것입니다.
    `flatMap`이나 `Collectors.flatMapping`의 함수가 그런 스트림을 줄 때 그 뒤에 준 함수와, 순서가 실행마다 달라지는 `Set`과 `Map`의 `removeIf`와 `replaceAll`에 준 함수도 같은 기준으로 봅니다. `removeIf`와 `replaceAll`은 변수에 담긴 함수를 주면 무엇을 하는지 보지 않고 멈춥니다.
  - 실행 중에 이유를 말하고 멈추는 것: 스트림이 도는 동안 바뀐 `LinkedList`, `TreeSet`, `TreeMap`, 비어 있지 않은 맵에 모으는 `groupingBy`, 그 맵을 다 채우기 전이나 도중에 난 예외 뒤에 쓰는 것, `Collector`끼리의 `equals`. JDK의 결과가 내부 구조에 달려 있습니다.
  - 순서가 실행마다 달라지는 원천에서 모은 결과에 그 순서가 드러나면 실행 중에 멈춥니다: 목록과 `joining`, 원소가 둘 이상인 `LinkedHashMap`과 `LinkedHashSet`, 한 칸에 열쇠가 둘 이상이거나 표의 크기가 순서에 달린 `HashMap`(도는 순간), 직접 쓴 `equals`나 `compareTo`가 같다고 하는 두 객체 가운데 하나만 남는 것.
- `StackOverflowError`, `OutOfMemoryError`, `VirtualMachineError`를 잡는 `catch`. Rust에서는 스택이 넘치거나 메모리가 모자라면 잡을 수 없이 끝납니다.
- 규칙이 쓰지 못하는 것
  - JDK의 클래스를 잇는 클래스(예외와 `Object` 제외), 표에 없는 JDK 인터페이스의 구현, JDK 인터페이스를 넓히는 인터페이스
  - 다른 타입과 비교하는 `Comparable`
  - `Object`에 담긴 값이 무엇인지 런타임이 답할 수 없는 `instanceof`와 `case`: `List`, `Set`, `Map`이 아닌 컬렉션(`o instanceof ArrayList`), JDK의 인터페이스와 추상 클래스(`Runnable`, `Comparable`, `CharSequence`, `Number`, `Record`), 객체의 배열(`Object[]`, `String[]`), 바이트와 글자의 스트림(`o instanceof BufferedReader`. 런타임은 `FileReader`와 `InputStreamReader`를 모두 `jvm::Reader`로 봅니다). `int[]`는 물을 수 있지만, 프로그램에 `Integer[]`(또는 `T[]`)도 있거나 컬렉션이나 `Stream`의 `toArray()`를 부르면 둘 다 `jvm::Array<i32>`여서 멈춥니다. 레코드 패턴 안의 타입과 한 `case`의 둘째 패턴도 같고(`case Box(ArrayList<?> a)`), 레코드에 적힌 타입 그대로면 묻는 것이 아니어서 괜찮습니다. 규칙이 읽지 못하는 패턴(애너테이션이 붙은 것)도 멈춥니다. `import static up.Low.*`로 쓰는, `Low`가 위에서 물려받은 타입도 멈춥니다(IR에서 `import up.Low.*`와 같아 보이는데, 이것은 물려받은 타입을 들여오지 않습니다). 런타임은 객체의 Rust 타입 하나만 알고, `ArrayList`와 `LinkedList`는 둘 다 `jvm::List`입니다. 상자 타입, `String`, `StringBuilder`, 예외, `File`, `Path`, `Scanner`, `int[]` 같은 기본형 배열, 프로그램의 타입은 그대로 물을 수 있습니다.
  - 그런 컬렉션, 인터페이스와 추상 클래스, 객체의 배열로 바꾸는 형 변환(`(LinkedList<String>) o`, `(Runnable) o`, `(CharSequence) o`, `(String[]) o`). 객체를 보지 않아도 되는 것은 괜찮습니다: 람다에 타입을 적는 `(Comparator<String>) (a, b) -> 0`(람다를 받는 호출 `(Runnable) pick(o, () -> { })`는 아닙니다), 이미 배열인 값을 바꾸는 `(T[]) new Object[n]`과 `(String[]) list.toArray(..)`. `(Object[]) o`는 받습니다. 원소가 같은 Rust 타입이면 그 배열이고, 배열이 아니면 `ClassCastException`이고, 원소의 타입이 다르면(`String[]`) 실행 중에 이유를 말하며 멈춥니다.
  - `int[]`와 `Integer[]`(또는 `T[]`, 컬렉션이나 `Stream`의 `toArray()`가 준 `Object[]`)가 함께 있는 프로그램의 `Arrays.deepEquals`. Java는 둘을 언제나 다르다고 하는데 런타임에서는 같은 `jvm::Array<i32>`입니다. 다른 기본형도 같습니다.
  - 컬렉션보다 길 수 있는 배열을 넘기는 `toArray(there)`. Java는 그 배열을 채워서 돌려주고 런타임은 새로 만듭니다. `new T[0]`, `new T[] {}`, `list.toArray(new T[list.size()])`, `T[]::new`는 괜찮습니다. `next().toArray(new T[next().size()])`처럼 크기를 묻는 쪽이 호출이면 같은 컬렉션인지 알 수 없어 멈춥니다. `map.keySet()`, `values()`, `entrySet()`과 `map.get(k)`, 맵 항목의 `getValue()`, 필드 하나를 돌려주기만 하는 메서드(`getItems()`)는 괜찮습니다. 배열을 받는 함수로 쓰는 `list::toArray`도 어떤 배열이 올지 알 수 없어 멈춥니다.
  - JDK의 인터페이스를 구현하는 클래스인데, 그 인터페이스의 디폴트 메서드를 하위 클래스만 재정의한 것(`Iterator`의 `remove`)
  - `getMessage`, `getCause`, `toString`, `equals`, `hashCode` 등을 재정의한 예외
  - 규칙이 더하는 함수와 이름이 같아지는 멤버(`super.who()`를 쓰는 클래스의 정적 필드 `superWho`): `two functions of Low with the name super_who in Rust`
  - 람다가 될 수 있거나 타입 인자가 정해진 인터페이스의 제네릭 메서드(`<R> R accept(Visitor<R> v)`)
  - 인터페이스가 선언하고 JDK의 상위 클래스가 답하는 메서드 중 규칙이 모르는 것(`the method .. of an interface, which .. has from the JDK`)
  - 예외나 열거형이 구현한 인터페이스의 기본 메서드 가운데 JDK의 상위 클래스에도 있는 것(`Throwable`의 `getMessage`, `FileSystemException`의 `getFile`, `Enum`의 `name`). Java에서는 클래스의 메서드가 이깁니다: `the default getMessage() of Main.Reason, which Main.Ex has from java.lang.Throwable`
  - 이름과 지운 매개변수 타입은 같고 돌려주는 타입이 달라, Java에서 서로 다른 두 메서드를 상위 클래스와 인터페이스에서 받는 클래스. `class Base { public String who(Object x) }`와 `interface Named<T> { default Object who(T x) }`가 있을 때의 `class Won extends Base implements Named<String>`입니다. `Named`로 부르면 `Named`의 것이, `Base`로 부르면 `Base`의 것이 불립니다: `the class Main.Won with the method who of Main.Base and that of Main.Named, which differ in what they give`. 둘을 함께 재정의한 다른 클래스(`class Own extends Base implements Named<Object>`)나, `Named`의 것을 재정의한 인터페이스를 거쳐도 같습니다. 그런 클래스나 인터페이스가 있으면 매개변수 타입이 다른 두 메서드도 Rust에서 함수 하나가 되어 멈춥니다. `class Bag { public String take(ArrayList<String> x) }`와 `interface Taker<T> { default String take(T x) }`를 함께 재정의한 클래스가 있을 때의 `class Crate extends Bag implements Taker<List<String>>`이고, `Crate`가 `take(List<String> x)`를 스스로 써도 멈춥니다: `the class Main.Crate with the method take of Main.Bag and that of Main.Taker, which differ in what they take`
  - 만들고 있는 객체를 쓰는(`register(this)`, 자기 메서드 호출) 열거형의 생성자와, 하위 클래스가 있는 예외의 생성자. 필드 초기식과 초기화 블록, 상위 클래스의 생성자가 쓰는 것과 `getMessage()`처럼 JDK에서 물려받은 메서드를 부르는 것도 셉니다: `a constructor that uses the object it makes, in an exception with others below it (Main.App)`. 하위 클래스가 있는 다른 클래스는, 그 클래스가 바깥 객체나 메서드의 지역 변수를 쓸 때만 멈춥니다.
  - 하위 클래스가 제네릭 상위 클래스의 타입 인자를 정하는 것(`class Names extends Bag<String>`)
  - 필드가 있는 몸을 가진 열거형 상수, 열거형에는 없고 상수의 몸에만 있는 `toString`
  - 필드를 채우는 것 말고 다른 일을 할 수 있는 열거형의 정적 초기화, 디폴트 메서드가 있는 인터페이스의 정적 초기화
  - 제네릭 클래스의 안쪽 클래스를 그 클래스 밖에서 이름으로 쓰는 것(`Chain<String>.Node`), `native` 메서드

## 알려진 차이

- 스택이 넘치거나 메모리가 모자라면 Java는 `StackOverflowError`와 `OutOfMemoryError`를 던지고, 옮긴 프로그램은 그 자리에서 끝납니다. 이름을 적어 잡는 `catch`는 변환을 멈추지만, `catch (Error e)`와 `catch (Throwable t)`는 다른 오류를 잡는 데도 흔히 쓰므로 멈추지 않습니다. 이런 프로그램은 두 경우에만 다르게 끝납니다.

- Java는 `o instanceof Box<?>`에서 클래스만 보고, Rust는 `Box<String>`과 `Box<Integer>`를 다른 타입으로 봅니다. `Object`에 담긴 제네릭 클래스를 다른 타입 인자로 묻거나 비교하면, 또는 제네릭 클래스가 구현한 인터페이스인지 물으면(`o instanceof Shown`) 거짓이라고 하지 않고 이유를 말하며 멈춥니다. 뼈대가 제네릭 클래스에 적는 `GENERIC`(Java 이름)으로 알아봅니다.

- null에서 필드를 읽거나 메서드를 부르면 Java는 `NullPointerException`에 이유를 적습니다(`Cannot invoke "String.length()" because "<local1>" is null`). 옮긴 프로그램의 예외에는 메시지가 없습니다. `getMessage()`는 null이고, 잡지 않았을 때 오류 출력에는 클래스 이름만 나옵니다. 프로그램이나 JDK가 메시지를 준 것(`Objects.requireNonNull(x, "message")`)은 같습니다.

- 순서가 실행마다 달라지는 스트림에서, 스트림에 준 함수가 부르는 프로그램의 메서드나 변수에 담긴 함수가 출력하거나 값을 바꾸는 것(`Set.of(1, 2).stream().map(this::show).count()`)과, 원소마다 다른 예외를 던지는 것은 알아보지 못합니다. 원본도 실행마다 다르게 출력하는 프로그램이고, 옮긴 프로그램은 언제나 한 순서로 돕니다. 원소의 일부만 보는 `equals`로 `distinct()`를 부르는 것, 꺼낸 순서를 기억하는 `LinkedHashMap`(`new LinkedHashMap<>(16, 0.75f, true)`)을 스트림의 함수 안에서 쓰는 것, `toMap`이나 `toCollection`이 채우고 있는 맵이나 집합을 보는 것은 런타임이 알아보고 이유를 말하며 멈춥니다.

- 스트림의 크기를 미리 알고 배열에 다 담을 수 없으면(2,147,483,639개부터) Java처럼 원소를 하나도 만들지 않고 던집니다: `sorted()`는 `IllegalArgumentException`, `toArray()`와 `toList()`는 `OutOfMemoryError`. 이보다 적어도 Java는 JVM의 메모리에 다 들어가지 않으면 던지지만, 옮긴 프로그램은 컴퓨터의 메모리를 씁니다.

- 반복문이 중간 연산을 수만 개 이어 붙인 스트림은 돌 때 연산마다 스택을 씁니다. `map` 50,000개는 릴리스 빌드와 JDK 25에서 모두 돌고, 100,000개는 Java가 `StackOverflowError`를 던지는 자리에서 옮긴 프로그램이 끝나 버릴 수 있습니다. 디버그 빌드는 20,000개까지입니다. `Stream.concat`을 이어 붙인 것은 버릴 때도 그만큼 씁니다.

- `equals`를 쓰고 `hashCode`는 쓰지 않은 클래스를 원소가 셋 이상인 `Set.of`나 둘 이상인 `Map.of`에 넣고 값이 같은 다른 객체로 찾으면, Java의 답이 실행마다 다릅니다. 런타임은 답을 고르지 않고 이유를 말하며 멈춥니다. 그런 객체를 필드로 가진 레코드도 같습니다.

- 한꺼번에 열어 둘 수 있는 파일의 수가 다를 수 있습니다. JVM은 시작할 때 이 한도를 시스템이 허락하는 최대까지 올리고, 옮긴 프로그램은 실행한 셸의 한도(`ulimit -n`)를 그대로 씁니다. 그보다 많이 열면 Java보다 먼저 예외가 납니다. Rust의 표준 라이브러리에는 이 한도를 바꾸는 방법이 없고, 만든 크레이트는 `unsafe`를 쓰지 않습니다.

- 표준 입력에서 읽는 `Reader.ready()`는, 입력이 아직 오지 않았으면 Java에서는 곧바로 `false`이고 옮긴 프로그램에서는 다음 글이나 입력의 끝이 올 때까지 기다립니다. Rust의 표준 라이브러리에는 기다리지 않고 묻는 방법이 없습니다. 입력이 파일이거나 이미 끝까지 온 파이프면 둘이 같습니다.

## 파일 권한

다른 언어와 같은 원칙입니다([convert.md](convert.md)의 파일 권한). Java가 파일을 만드는 호출은 권한 인자가 없어 언제나 0666, 폴더는 0777이고 프로그램의 상한도 그것입니다. 생성자와 초기값 안의 호출, 메서드 참조(`File::mkdirs`)도 셉니다.

`fn main()`의 첫 문장이 상한을 런타임에 알립니다(`jvm::seal_mode_caps(Some(0o666), Some(0o0))`). 원본에 폴더를 만드는 호출(`File.mkdir`, `mkdirs`, `Files.createDirectory`, `createDirectories`)이 없으면 폴더의 상한은 0이고, 파일을 만드는 호출이 없으면 파일의 상한이 0입니다. 상한을 넘는 것은 만들기 바로 앞에서 `SecurityException`으로 멈추고, 상한을 알리기 전에는 아무것도 만들지 못합니다. 그런 호출이 있는데 어느 코드에 있는지 프런트엔드가 적지 않았으면 변환을 멈춥니다(`a folder that java.io.File.mkdir() makes in code the front end does not name`).

파일이나 폴더를 만들거나 쓰려고 파일을 여는 런타임 함수는 다른 언어처럼 공개 함수이고 이름이 `rt_`로 시작합니다. 목록은 `RUNTIME_JVM_WRITES`이고, 시험 `runtime_functions_that_change_files_are_the_listed_rt_names`가 다른 런타임과 함께 확인합니다.

| Java | 런타임 |
|---|---|
| `new FileOutputStream(name)`, `new FileWriter(name)`, `new PrintWriter(name)` | `jvm::FileOutputStream::rt_open(name)?`, `jvm::FileWriter::rt_open(name)?`, `jvm::PrintWriter::rt_open(name)?` |
| `new FileOutputStream(name, append)`, `new FileWriter(name, append)` | `jvm::FileOutputStream::rt_open_with(name, append)?`, `jvm::FileWriter::rt_open_with(name, append)?` |
| `File`의 `createNewFile`, `mkdir`, `mkdirs` | `rt_create_new_file()?`, `rt_mkdir()`, `rt_mkdirs()` |
| `Files.write`(바이트, 줄들), `Files.writeString` | `jvm::files::rt_write`, `rt_write_lines`, `rt_write_string` |
| `Files.newBufferedWriter` | `jvm::files::rt_new_buffered_writer` |
| `Files.createFile`, `createDirectory`, `createDirectories` | `jvm::files::rt_create_file`, `rt_create_directory`, `rt_create_directories` |

이미 열린 스트림에 쓰는 것(`write_text`, `println`, `flush`, `close`)은 이름이 그대로입니다. 읽으려고 여는 것도 그대로입니다(`jvm::FileReader::open(name)?`). 지우기, 이름 바꾸기, 복사는 아직 받지 않아 변환이 멈춥니다.

## 시험

- `tests/skeleton_java.rs`: 규칙마다 작은 Java와 기대하는 Rust, 멈추는 이유, 샘플 `tabbook`과 픽스처의 뼈대가 컴파일되는 것. 몇 개는 본문을 손으로 채워 실행하고 같은 입력을 준 JDK 25의 출력과 비교합니다. JDK가 필요합니다.
- `src/skeleton/jvm_rules/`의 단위 시험: 이름 규칙, 리터럴, 원문 읽기, 런타임에 있는지의 판단, 파일과 입력의 JDK 멤버가 어느 런타임 함수로 가는지의 표
- `src/skeleton/runtime_jvm/`의 단위 시험: JDK 25 출력 대조 표
- `tests/convert.rs`: 범위 밖이 뼈대 앞에서 멈추는 것과 보고서
- `tests/convert_java.rs`: 본문을 채워 격리 빌드와 케이스까지 가는 것. 응답(`tests/fixtures/java-bodies/`)은 사람이 손으로 쓴 것이고 실제 모델의 녹화가 아닙니다.
  - `tabbook`의 아홉 모듈을 채우면 모든 케이스가 Java 25의 기록과 같습니다. `convert`는 이 샘플에서 멈추므로 그 아래의 검증 루프에 바로 넣습니다. `split("\\s+")`는 응답이 손으로 나눕니다.
  - 작은 프로그램 `tests/fixtures/convert/tally`는 같은 응답을 녹화로 남겨 `convert --replay`로 끝까지 갑니다. 컴파일되지 않는 응답, 출력이 다른 응답, 거절된 응답을 다시 묻는 길도 여기서 봅니다.
- `tests/fill_java.rs`와 `src/fill/runtime_java.rs`의 단위 시험: 프롬프트와 런타임 개요
