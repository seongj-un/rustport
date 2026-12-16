# 부분 변환: C(5A-c)

[docs/partial.md](partial.md)의 부분 변환을 C 프로젝트에 씁니다. 후보 판정, `core` 크레이트, 계획, 판정 구조는 Python·TypeScript와 같습니다. `bind` 크레이트는 `extern "C"` 함수를 내보내는 정적 라이브러리(`librustport_bind.a`)이고, 연결된 원본 복사본이 원래 이름의 C 함수에서 그 함수를 부릅니다. 모델은 부르지 않습니다(`--skeleton-only`).

```sh
target/debug/rustport suggest samples/c/blockpack
target/debug/rustport convert samples/c/blockpack \
    --partial samples/c/blockpack/reference-partial/rustport-partial.toml \
    --skeleton-only --out /tmp/blockpack-partial --target-dir target/partial-c
cp samples/c/blockpack/reference-partial/core/src/pack.rs /tmp/blockpack-partial/core/src/
target/debug/rustport compare samples/c/blockpack --partial /tmp/blockpack-partial --target-dir target/partial-c
```

함수 ID는 `파일.c:함수`입니다(예: `pack.c:pack_block`). 헤더에 있는 정의는 후보가 아닙니다.

## suggest

사실은 C 프런트엔드가 이미 읽는 clang 구문 트리에서 함께 냅니다(파일마다 clang 한 번, 부분 변환에서는 c2rust를 돌리지 않습니다). 함수마다 정의의 자리(바이트 범위, 이름의 위치), 프로젝트 안 호출, 그 밖의 호출, 쓰는 전역과 static 지역 변수, `FILE` 사용, 반복문 깊이, 안전 점수를 셉니다.

**빼는 함수와 이유**

- `io`: 입출력(`printf`, `fopen`, `read` 등), `FILE`, `errno`, `exit`·`abort`
- `state`: 바뀌는 전역이나 static 지역 변수를 읽거나 쓰는 함수
- `nondeterministic`: 시각, 난수, 로캘
- `dynamic`: 비지역 점프(`setjmp`), 시그널, 동적 로딩
- `variadic`: 가변 인자 함수
- `header`, `macro`, `inline`: 헤더 안의 정의, 매크로가 펼친 정의, static이 아닌 `inline` 정의
- `boundary`: 아래 "경계"에서 넘지 못하는 타입(포인터의 포인터, 포인터 반환, 길이 없는 배열 포인터 등)
- `bundle`: 함께 옮겨야 하는 함수 가운데 빠지는 함수가 있음

**순위**: C 후보는 안전 점수가 먼저입니다. 안전 점수는 포인터 연산 x2, 포인터를 통한 읽기·쓰기 x1, 버퍼 복사(`memcpy` 등) x3, 메모리 관리(`malloc` 등) x3이고, 종류마다 상한까지만 셉니다. 호출 지점마다 세므로 `memcpy` 세 번은 3입니다. 점수는 함께 옮기는 묶음의 합입니다. 경계 비용이 프로파일 시간의 절반 이상인 함수는 뒤로 갑니다. 프로파일 시간은 Python·TS처럼 순위를 정하는 데 쓰지 않고, 느려지지 않는지 보는 데만 씁니다.

**프로파일**: `[original] build` 뒤에 `-finstrument-functions`와 프로파일러 파일(`__rustport_prof.c`)을 더한 사본을 원본 빌드와 같은 격리로 빌드하고, 케이스를 케이스 격리로 돌립니다. 번역 단위마다 constructor가 함수 주소를 ID로 등록하고, 호출 수와 가장 바깥 진입부터의 시간을 셉니다.

## 경계

core 시그니처는 전체 변환의 규칙(`c_rules`)이 쓴 것이고, C 타입과 나란히 읽어 넘는 방법을 정합니다.

- 수와 `bool`: ABI 폭과 부호 그대로 넘깁니다. `char`는 x86_64 Linux에서 `i8`이고, core가 `u8`이면 비트를 그대로 받습니다.
- 수·`bool`·그런 구조체로만 된 구조체: 값으로 넘기며 `#[repr(C)]` 미러를 씁니다. 배치는 rustport가 계산하고, 연결 코드가 컴파일러와 맞는지 `_Static_assert`(크기, 정렬, 필드마다 오프셋)로 확인합니다.
- `const T *` + 길이: `&[T]`. 길이는 바로 다음 정수 매개변수입니다.
- `T *` + 길이: core에서 `&mut [std::mem::MaybeUninit<T>]`.
- 길이 없는 `const char *`: NUL로 끝나는 문자열로, NUL을 뺀 `&[u8]`.
- 수 하나를 가리키는 포인터: `&T`, 쓰는 포인터는 core에서 `&mut std::mem::MaybeUninit<T>`.
- 구조체 하나를 가리키는 `const` 포인터: `&S`.

**쓰는 버퍼는 `MaybeUninit`**: C 프로그램의 출력 버퍼는 `malloc`으로 잡아 초기화하지 않은 경우가 흔합니다. 그런 메모리 위의 `&mut [T]`는 안전한 코드가 초기화되지 않은 바이트를 읽게 하므로, 고른 함수가 포인터로 쓰는 것은 `MaybeUninit`으로 넘깁니다. bind는 프로그램의 메모리를 복사 없이 넘기고, core는 `slot.write(v)`로 쓰기만 합니다(읽으려면 unsafe가 필요하고 core에는 unsafe가 없습니다). core가 쓰지 않은 바이트는 프로그램이 가졌던 그대로입니다. 쓴 것을 다시 읽는 함수는 자기 버퍼에 먼저 쓰고 옮깁니다(`blockpack`의 `unpack_block`). 규칙의 시그니처는 고른 함수에 한해 고치고(`partial/c/convert.rs`의 `uninit_outputs`), 규칙의 글자 모양이 아니면 멈춥니다.

## bind 크레이트

부분 변환에서 unsafe가 있는 유일한 크레이트입니다. 고른 함수마다 두 함수를 내보냅니다.

- `__rustport_c<i>`: 검사만 합니다.
- `__rustport_f<i>`: 검사한 뒤 core를 `catch_unwind` 안에서 부르고(패닉 훅은 조용히), 값을 포인터로 돌려줍니다.

상태 코드는 0(값), 1(core 패닉), 2(항목이 있는데 널 포인터), 3(음수 길이, 가장 큰 슬라이스를 넘는 길이, 1 GiB 안에 NUL이 없는 문자열), 4(타입에 맞지 않는 정렬), 5(쓰는 버퍼와 겹치는 포인터)입니다. 검사는 참조를 만들기 전에 원시 포인터에서 하므로, 거절된 호출은 프로그램 메모리에 닿지 않습니다. 길이 0은 포인터와 상관없이 빈 슬라이스입니다.

`Cargo.lock`은 rustport가 함께 둔 것을 그대로 씁니다(`--locked`, 오프라인).

## 연결 코드

원본 사본만 고칩니다.

- 고른 함수의 정의는 `static __rustport_orig_<이름>`으로 남기고, 앞에 프로토타입을 둡니다. 파일 끝에 원래 이름과 시그니처의 새 정의를 둡니다.
- **실행 빌드**: core의 값을 돌려줍니다. bind가 인자를 거절하면(상태 2~5) 원본으로 되돌아가고 이유별로 셉니다. core 패닉은 core 실패로 세고, 원본 결과로 덮지 않습니다.
- **대조 빌드**: 호출마다 원본과 core를 함께 돌립니다. core는 쓰는 버퍼의 사본에 쓰고, 값과 버퍼 전체를 원본 결과와 바이트 단위로 비교하며 각각의 시간을 잽니다.
- 두 빌드 모두 종료 때(`atexit`) 기록을 한 번 씁니다(`O_CREAT|O_EXCL`, 0600). 기록 버퍼가 넘치면 쓰지 않아 그 케이스는 실패입니다.
- 인자와 반환의 C 타입은 `_Generic`으로 bind의 타입과 맞는지 컴파일러가 확인합니다.
- 편집은 clang이 준 바이트 위치에서 파일마다 한 번에 합니다(편집 수와 파일 크기에 선형).

## compare --partial

계획을 샘플에서 다시 만들고, core(C 런타임을 둔 부분 변환 core)와 bind를 격리해 빌드합니다. 그다음 샘플 소스의 사본으로 원본, 실행 빌드, 대조 빌드를 `[original] build`로 빌드합니다. 원본 빌드는 시간만 잽니다. 실행 빌드는 케이스를 `expected/`와 비교하고, 되돌아간 호출을 이유별로 셉니다. 대조 빌드는 고른 함수의 호출을 하나씩 판정합니다.

실패로 닫는 경우는 다음과 같습니다.
- 기록이 없는 케이스(`_exit`, 시그널, `exec`, `abort`로 끝나 `atexit`이 돌지 않은 경우 포함)
- 기록에 함수나 필드가 빠진 경우
- 고른 함수 가운데 한 번도 대조되지 않은 함수

## 샘플 blockpack

파일을 4 KiB 블록으로 나눠 RLE로 압축하고 Adler-32를 붙이거나 되돌리며 블록 통계를 내는 CLI입니다. 바깥층(`main.c`, `cli.c`: 표에 등록한 명령, 전역 설정, 가변 인자 로그, 옵션, 파일과 표준 스트림, 시드 난수)과 계산 핵심(`pack.c`: 길이가 따르는 버퍼 함수, 값으로 돌려주는 구조체, 모듈 합계와 static 캐시)이 섞여 있습니다. 출력 버퍼는 `malloc`으로 잡습니다. 케이스 14개(bench: 32 MiB를 4 KiB 블록으로 압축, `pack_block` 8192번 호출), `reference-partial/`에 고른 다섯 함수의 손으로 쓴 core가 있습니다.

reference core의 결과(이 서버): suggest 상위 3은 `pack_block`, `rle_encode`, `unpack_block`이고, compare는 14/14, 함수 대조 차이 0, 되돌아간 호출 0, bench는 원본 312.8ms, 부분 변환 333.0ms(+6.5%)입니다.

## 한계

- `[original] build`는 링크까지 하는 `cc`·`gcc`·`clang[-N]` 한 번이어야 합니다. 뒤에 프로파일러·연결 파일과 `librustport_bind.a`, 시스템 라이브러리를 더해야 하므로 `make`나 셸 스크립트는 받지 않습니다.
- x86_64 Linux의 ABI만 계산합니다(구조체 배치, `char`의 부호, `long`의 폭). 다른 대상이면 `_Static_assert`가 컴파일 단계에서 멈춥니다.
- 입력으로 들어온 내용을 읽고 고치는 버퍼(in-out, 예: 제자리 정렬)는 core가 `MaybeUninit`이라 읽을 수 없어 옮길 수 없습니다. 대조 빌드에서 "다름"으로 드러나지만, suggest가 미리 빼지는 않습니다.
- 포인터를 돌려주는 함수, 포인터의 포인터, 함수 포인터, union, enum, `T *`로 닿는 구조체 배열은 넘기지 않습니다.
- 원본이 `atexit` 없이 끝나는 프로그램은 기록이 없어 실패합니다.

## 시간 상한 시험

새 조회마다 n=2000의 최악 모양을 재고, 두 배가 세 배 더하기 1초 안이어야 합니다(`tests/partial_c.rs`, `src/partial/c/link.rs`).

- 사실 읽기: n개 함수의 호출 사슬(각각 `memcpy`, 포인터 연산, 전역 쓰기), 파일 끝에서는 다음 파일의 함수를 부릅니다. 1000과 2000을 잽니다.
- 경계 읽기: n개 구조체가 각자의 함수로 값으로 넘고, 슬라이스와 쓰는 포인터가 함께 넘는 모양입니다. 1000과 2000을 잽니다.
- 연결 코드 편집: 한 파일에 n개 정의, 정의마다 편집 두 개입니다. 2000과 4000을 잽니다.

앞의 둘은 함수를 파일 250개씩 나눕니다. 이 모양에서 clang 구문 트리가 함수 하나에 약 50 KB라, 한 파일에 2000개면 C 프런트엔드의 48 MB 상한을 넘어 거절되기 때문입니다. n에 따라 커지는 것은 프로젝트 전체를 보는 부분(파일을 건너는 호출 해석, 구조체 합치기, 모든 경계 읽기)입니다. TS 시험처럼 4000까지 재지 않는 것은 프런트엔드가 모든 파일의 트리를 들고 있어(2000에서 JSON 약 100 MB) 그 두 배는 이 서버의 시험 메모리를 넘기 때문입니다.
