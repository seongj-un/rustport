# 실행 격리

1단계부터 rustport는 자기가 쓰지 않은 코드를 빌드하고 실행합니다. LLM이 쓴 Rust 코드, 사용자가 준 프로젝트, 샘플의 원본 프로그램이 모두 여기에 들어갑니다. rustport를 실행하는 계정에는 보통 gh 로그인, Claude 구독 로그인, 다른 프로그램의 설정과 비밀 값이 있습니다. 그래서 rustport가 실행하는 프로그램은 모두 아래의 격리 안에서 돕니다.

구현은 `src/sandbox/`(Landlock, seccomp, 자원 상한), `src/exec.rs`(실행과 자손 프로세스 정리), `src/crate_check.rs`(빌드 전 검사), `src/commands.rs`(명령별 허용 범위)에 있습니다.

## 무엇에 적용되나

- 원본의 `build` 명령, 원본과 Rust의 모든 케이스 실행, `cargo clean`과 `cargo build`
- 격리 밖에서 도는 것은 두 가지뿐입니다.
  - `cargo generate-lockfile`, `cargo fetch`: `Cargo.lock` 만들기와 의존성 내려받기입니다. 크레이트 코드는 실행하지 않고, 아래의 빌드 전 검사를 통과한 크레이트에만 합니다.
  - `claude` CLI(LLM 백엔드): 로그인 정보와 네트워크가 필요합니다. 대신 `--tools ""`로 모든 도구를 끄고 프롬프트는 stdin으로만 넘깁니다.

## 격리의 층

### 1. Landlock (파일, TCP, 범위)

Linux의 Landlock으로 프로세스가 열 수 있는 파일을 허용 목록으로 제한합니다. 목록 밖 파일의 내용은 읽기, 쓰기, 실행이 모두 막힙니다. 파일의 메타데이터(있는지, 크기, 권한, 시각)는 Landlock이 다루지 않습니다. 권한과 소유자 변경은 아래 seccomp가 막고(빌드에서는 일부만), 나머지는 "남은 위험"에 적었습니다. 자식 프로세스도 같은 제한을 물려받고, 한번 걸면 풀 수 없습니다.

허용 목록:

- 읽기와 실행
  - 시스템 폴더: `/usr`, `/bin`, `/sbin`, `/lib`, `/lib32`, `/lib64`, `/libx32`
  - 자식의 `PATH`에 있는 폴더(절대 경로만). 링크를 모두 따라간 실제 폴더로 판단하고 그 실제 폴더를 넣습니다. Landlock 규칙은 링크가 가리키는 폴더에 걸리기 때문입니다. 다음은 넣지 않습니다.
    - `/`, 홈 폴더와 그 상위 폴더
    - `~/.ssh`, `~/.gnupg`, `~/.claude`, `~/.config`와 그 아래 모든 폴더
    - `~/.local`, `~/.cargo`, `~/.hermes`, `CARGO_HOME` 폴더 자체(그 아래 도구 폴더, 예를 들어 `~/.cargo/bin`, `~/.hermes/tools/node-*/bin`은 넣습니다). `~/.hermes` 아래에는 도구와 함께 `~/.hermes/.env` 같은 비밀 파일이 있어서 폴더 자체만 뺍니다.
  - 실행하는 프로그램의 설치 폴더. `python3`, `node`, `cc`처럼 명령의 첫 단어를 `PATH`에서 찾아 그 파일과, 그 파일이 든 `bin/`의 상위 폴더를 허용합니다. 링크를 따라간 실제 위치와 링크 자체의 위치에서 각각 찾습니다(가상 환경의 `pyvenv.cfg`는 링크 쪽에 있습니다). 폴더는 위와 같이 실제 폴더로 판단해서, 상위 폴더가 위에서 뺀 폴더이면 `bin/` 폴더만 넣습니다.
  - Kotlin 원본의 빌드에만: `PATH`에서 찾은 `java`의 설치 폴더. 이유는 아래 "5. JVM"에 있습니다.
  - 원본 실행: 원본에 빌드 단계가 있으면 그 빌드 결과 폴더
  - Rust 실행: 빌드한 실행 파일 하나. 샘플 폴더(`src/`, `cases/*/expected/`)는 읽을 수 없습니다.
  - cargo 빌드에만: `RUSTUP_HOME`(툴체인), `CARGO_HOME/bin`
- 읽기만
  - `/etc`, `/sys`, `/dev/random`, `/dev/urandom`
  - `/proc`에서는 프로세스와 무관한 파일만: `cpuinfo`, `meminfo`, `stat`, `loadavg`, `uptime`, `version`, `filesystems`, `sys/kernel`, `sys/vm`. `/proc/<pid>/`는 허용하지 않습니다. 같은 계정의 다른 프로세스의 `/proc/<pid>/environ`에는 그 프로세스의 비밀 값이 들어 있기 때문입니다.
  - 원본 실행과 원본 빌드: 샘플 `src/`
  - Kotlin 프런트엔드의 빌드와 실행에만: `PATH`에서 찾은 `kotlinc` 배포본의 `lib/`. 이유는 아래 "5. JVM"에 있습니다.
  - cargo 빌드: 크레이트 사본, `CARGO_HOME`의 `registry/`, `git/`, `config.toml`, `~/.cargo/config.toml`. `CARGO_HOME/credentials.toml`은 읽을 수 없습니다.
- 읽기와 쓰기: `/dev/null`, `/dev/zero`, `/dev/full`
- 모든 권한: 케이스 실행의 작업 폴더, `HOME`, `TMPDIR`(세 폴더를 담은 실행 폴더 자체는 아닙니다. 거기에 쓴 것은 비교되지 않기 때문입니다, issue #71), 원본 빌드 폴더, cargo의 target 폴더와 임시 폴더
- 읽기: 케이스 실행의 stdin 사본 파일 하나(`/dev/stdin`을 경로로 다시 여는 프로그램용)
- 케이스 실행은 umask `0022`로 시작합니다(`Limits::CASE`). 케이스가 만든 파일과 폴더의 권한 비트를 비교하기 때문입니다([docs/samples.md](samples.md#비교-항목)).

ABI별로 더 막는 것:

- ABI 3 이상(Linux 6.2 이상)이어야 격리를 씁니다. ABI 2 이하는 파일 자르기(`truncate`)를 막지 못해 거절합니다.
- ABI 4 이상(Linux 6.7 이상): 모든 TCP bind와 connect를 막습니다. 아래 seccomp가 소켓 자체를 막으므로 이중으로 막습니다.
- ABI 6 이상(Linux 6.12 이상): 격리 밖 프로세스로 신호를 보내는 것과 격리 밖의 추상 유닉스 소켓에 연결하는 것을 막습니다.

### 2. seccomp (소켓, 신호, 다른 프로세스의 상한과 스케줄, 소유자와 권한)

Landlock ABI 4가 막지 못하는 것을 seccomp 필터로 막습니다. 구현은 `src/sandbox/seccomp.rs`입니다. x86_64에서 32비트 호출과 x32 호출은 모두 `EPERM`입니다.

필터는 네 가지 중 하나를 겁니다. Landlock ABI가 5 이하인지(신호 규칙을 넣는지)와, 빌드인지 케이스 실행인지(권한 변경을 어떻게 다루는지)로 고릅니다(`sandbox::rules_for`). 빌드는 원본의 `build` 명령과 cargo, 케이스 실행은 원본과 Rust 실행 파일의 케이스 실행입니다. 원본과 Rust는 케이스 실행에서 같은 필터를 받습니다.

- **소켓**: `socket(2)`은 모든 종류를 `EACCES`로 거절합니다. Landlock ABI 4는 UDP와 유닉스 소켓을 막지 못합니다. 유닉스 소켓으로는 같은 계정의 systemd와 D-Bus 세션, GPG/SSH 에이전트, 브라우저 제어 소켓에 닿을 수 있고, 이것들은 격리 밖에서 명령을 실행할 수 있습니다. netlink도 막습니다. netlink로는 밖에 닿지 못하지만 호스트의 네트워크와 소켓 목록을 볼 수 있고, 변환할 명령줄 프로그램에는 필요 없습니다(세 샘플과 cargo 빌드가 netlink 없이 통과합니다). `io_uring_setup`도 거절합니다(io_uring의 소켓 생성은 seccomp를 거치지 않습니다). `socketpair(2)`는 밖에 닿지 않으므로 허용합니다.
- **신호**(Landlock ABI 5 이하에서만): `kill`은 rustport가 띄운 프로세스 자신과 그 프로세스 그룹(`0`, 또는 그 pid의 음수)에만 보낼 수 있습니다. `tkill`, `tgkill`, `rt_sigqueueinfo`, `rt_tgsigqueueinfo`는 그 프로세스에만, `pidfd_send_signal`은 아무 데도 보낼 수 없습니다. 같은 계정의 모든 프로세스가 신호 대상이 될 수 있어서, 막지 않으면 `kill(-1, SIGKILL)` 한 줄로 Hermes 게이트웨이까지 끝납니다. 그 pid는 자식 프로세스가 exec 직전에 `getpid()`로 얻어, 미리 만든 필터의 사본(스택)에 넣고 설치합니다.
  - 파일 소유자로 가는 신호: 커널은 `O_ASYNC`를 건 파일에 입출력이 생기면 그 파일의 소유자로 `SIGIO`를 보냅니다(기본 동작은 종료). 소유자를 밖의 pid로 정하면 `kill` 없이 신호를 보낼 수 있어서, `fcntl(F_SETOWN)`은 인자가 0(소유자 없음)이거나 rustport가 띄운 프로세스일 때만 허용하고, `fcntl(F_SETOWN_EX)`와 같은 일을 하는 `ioctl`의 `FIOSETOWN`, `SIOCSPGRP`는 거절합니다(모두 `EPERM`).
  - 이 규칙 때문에 막히는 정상 동작: 프로그램이 자기 자식에게 pid로 보내는 신호(그룹으로 보내는 것은 됩니다), 그리고 자손 프로세스가 자기 자신이나 자기 스레드에 보내는 신호(`raise`, `abort`, `pthread_kill`)입니다. 자손의 pid는 필터에 든 pid와 다르기 때문입니다. rustport가 띄운 프로세스 자신은 `raise`와 `abort`를 쓸 수 있습니다. 셸 스크립트 원본이 다른 프로그램을 거쳐 실행되면(아래 `docs/samples.md`의 래퍼 권장) 그 프로그램은 자손이 됩니다.
  - 측정: 세 샘플의 `record --check`와 `compare`는 이 규칙에서 모두 통과합니다. cargo 빌드에서는 rustc(cargo의 자식)가 jobserver 도우미 스레드를 끝내려고 자기 스레드에 `tgkill`을 10ms 간격으로 100번 보내고, 모두 거절되면 기다리지 않고 넘어갑니다. ledger 크레이트의 rustc 한 번에서 이것이 두 번(약 1초씩) 일어났습니다(strace로 확인). 빌드는 성공하지만 rustc 한 번마다 약 2초가 늘어납니다(ledger `compare`가 7.7초에서 9.1~10.3초, 이 서버 Linux 6.8).
  - Landlock ABI 6 이상(Linux 6.12 이상, CI의 Linux 7.0은 ABI 8)에서는 Landlock이 격리 밖 프로세스로 가는 신호를 막고(파일 소유자로 가는 `SIGIO` 포함), 격리 안끼리의 신호는 허용합니다. 그때는 이 seccomp 신호 규칙을 넣지 않습니다.
  - 시험: CI는 ABI 8이라 rustport가 이 규칙을 고르지 않습니다. 그래서 `exec` 시험은 ABI를 4로 낮춰 고정한 격리(`Policy::confine(4, ...)`)로 이 규칙을 실제 커널에 걸고, 밖의 프로세스에 `kill -TERM`, `F_SETOWN`+`O_ASYNC`, `FIOSETOWN`+`O_ASYNC`, `sched_setscheduler(SCHED_IDLE)`가 모두 EPERM으로 거절되는 것, 자기 그룹 `kill -0 0`과 자기 자신 `kill -TERM $$`는 되는 것을 확인합니다. 밖의 프로세스는 120초 동안 살아 있게 띄우고, 탐침이 끝난 직후 `/proc/<pid>/stat`으로 살아 있는지와 스케줄 정책이 그대로인지 본 뒤 시험이 직접 끝냅니다. 같은 시도를 격리 없이 하면 세 프로세스가 실제로 끝나고 하나는 `SCHED_IDLE`이 되는 것도 확인합니다. 이 서버와 CI 모두에서 돕니다.
- **다른 프로세스의 자원 상한과 스케줄**: `prlimit64`는 pid 인자가 0(자기 자신, `setrlimit`이 쓰는 형태)일 때만 허용합니다. 막지 않으면 다른 프로세스의 `RLIMIT_NOFILE` hard limit을 낮춰 그 프로세스가 재시작 전까지 망가집니다. `setpriority`와 `ioprio_set`은 프로세스 하나(`PRIO_PROCESS`, `IOPRIO_WHO_PROCESS`)이고 그것이 자기 자신(0)이거나 rustport가 띄운 프로세스일 때만 허용합니다(`PRIO_USER`는 계정의 모든 프로세스를 바꿉니다). `sched_setscheduler`, `sched_setparam`, `sched_setattr`, `sched_setaffinity`도 pid가 0이거나 rustport가 띄운 프로세스일 때만 허용합니다. 막지 않으면 밖의 프로세스를 `SCHED_IDLE`로 바꿔 거의 멈추게 할 수 있습니다. 신호 규칙과 같은 형태로, rustport가 띄운 프로세스 자신(pid, 또는 0)만 됩니다. 다른 스레드를 tid로 지정하는 호출(`pthread_setaffinity_np`, `pthread_setschedparam`, 스레드별 `setpriority`)과 자손 프로세스의 호출(0이 아닌 자기 pid)은 거절됩니다.
- **소유자**: `chown`, `fchown`, `lchown`, `fchownat`은 빌드와 케이스 실행 모두 거절합니다.
- **권한(케이스 실행)**: `chmod`, `fchmod`, `fchmodat`, `fchmodat2`와 ACL을 바꾸는 확장 속성 호출(`setxattr`, `removexattr`과 그 `l`, `f`, `at` 형태)은 아무것도 바꾸지 않고 성공(0)을 돌려줍니다(`SECCOMP_RET_ERRNO`에 errno 0). 막지 않으면 격리된 코드가 허용 목록 밖의 폴더를 `0000`으로 바꿀 수 있습니다. `~/.hermes`라면 게이트웨이가 설정을 읽지 못하고, 재시작해도 풀리지 않습니다. 오류로 거절하지 않고 성공을 돌려주는 이유는, `std::fs::copy`(복사본에 `fchmod`)나 `shutil.copy` 같은 흔한 호출이 실패해서 맞게 변환된 프로그램이 실패로 판정되지 않게 하기 위해서입니다. 파일을 만들 때 준 권한 비트(`open`, `mkdir`의 mode와 umask)는 비교 항목이지만(issue #71), 만든 뒤의 권한 변경과 그 오류는 판정에서 보이지 않습니다. 없는 파일에 대한 `chmod`(ENOENT)나 잘못된 fd에 대한 `fchmod`(EBADF)도 성공하므로, 그 오류를 처리하는 원본은 "성공"으로 기록되고, `chmod`를 빼먹은 변환도 같은 출력을 내서 통과합니다(`docs/samples.md`의 샘플 작성 규칙).
  - 이 규칙 때문에 동작이 달라지는 프로그램: `chmod +x`로 실행 권한을 붙인 뒤 그 파일을 실행하는 프로그램은, 권한이 붙지 않아 실행이 `Permission denied`로 실패합니다. 원본과 Rust가 같은 조건이라 판정은 공정하지만, 그런 프로그램은 케이스로 검증할 수 없습니다. 파일의 권한을 읽어 출력하는 프로그램도 원래와 다른 값을 봅니다(원본과 Rust 모두 같은 값). 확장 속성을 쓰는 프로그램도 쓴 값이 남지 않습니다.
- **권한(빌드)**: 빌드에서는 mode에 setuid나 setgid 비트(`06000`)가 있을 때만 거절합니다. 계정 소유의 실행 파일에 setuid를 붙이면 그 파일을 실행할 수 있는 다른 계정이 hermes 권한을 얻습니다(이 서버의 `/home`은 nosuid가 아닙니다).
  - 빌드에서 권한 변경 전체를 막지 않는 이유: C 샘플의 원본 빌드에서 시스템 링커(`/usr/bin/ld`)가 결과 파일을 경로로 `chmod(path, 0775)`해 실행 권한을 붙입니다(strace로 확인). 경로를 볼 수 없는 seccomp로 이것만 허용할 방법이 없어서, 전체를 막거나 무효로 하면 원본 실행 파일에 실행 권한이 없어 C 샘플이 깨집니다(변이 시험에서 wordstat `record` 0/17). 빌드에 남는 위험은 "남은 위험"에 적었습니다.

### 3. 자원 상한

`setrlimit`로 겁니다. 프로그램과 그 자식 모두에 적용됩니다. 현재 hard limit보다 높게는 걸지 않습니다.

| 상한 | 케이스 실행 | 빌드(원본 `build`, cargo) |
|---|---|---|
| 파일 하나의 크기(`RLIMIT_FSIZE`) | 64MiB(작업 폴더 상한과 같음) | 1GiB |
| 프로세스 하나의 데이터 메모리(`RLIMIT_DATA`) | 2GiB | 2GiB |
| 작업 수(`RLIMIT_NPROC`) | 시작할 때 계정의 작업 수 + 2048 | 같음 |
| 코어 덤프(`RLIMIT_CORE`) | 0 | 0 |

- 파일 크기를 넘겨 쓰면 그 프로세스는 `SIGXFSZ`로 끝납니다.
- 메모리는 `RLIMIT_AS`가 아니라 `RLIMIT_DATA`로 겁니다. Node(V8)는 시작할 때 주소 공간을 크게 잡아 두어서 `RLIMIT_AS` 1GiB에서는 시작도 하지 못합니다. `RLIMIT_DATA`는 쓰기 가능한 메모리를 셉니다. 쓰기 가능으로 잡아 두기만 하고 쓰지 않은 것도 들어갑니다. x86-64의 Node는 512MiB에서는 시작하지 못하고 1GiB부터 시작해서, 2GiB로 정했습니다.
- 케이스 실행의 2GiB는 `node`에도 같습니다. 그래서 TypeScript 원본이 실제로 쓸 수 있는 것은 그보다 적습니다(issue #385). Node 24는 컴파일한 코드용 영역을 시작할 때 쓰기 가능으로 잡아 두므로(아래 프런트엔드 항목), 아무것도 하지 않은 `node`가 이미 x86-64에서 602MiB(그 영역 511MiB, CI), arm64에서 307MiB(256MiB, Docker)입니다. 둘 다 Node 24.24.0이고 상주 메모리는 45MiB와 46MiB입니다. 남는 것은 x86-64에서 약 1.4GiB, arm64에서 약 1.7GiB입니다. 신뢰하지 않는 프로그램의 상한이라 그 영역만큼 올리지 않았습니다.
  - 케이스의 `node`에는 힙 옵션을 주지 않습니다. Node 24.24.0은 힙 상한을 `RLIMIT_DATA`에 맞춰 정하고(2GiB에서 1,120MiB), Node 24.14.0은 컴퓨터 메모리에서 정합니다(16GiB에서 4,288MiB). libuv 1.52.1은 `RLIMIT_DATA`를 읽고 1.51.0은 읽지 않기 때문입니다(소스로 확인).
  - 메모리를 다 쓴 TypeScript 케이스는 `signal 6`으로 끝나고, stderr에 `FATAL ERROR: ... JavaScript heap out of memory`가 남습니다. arm64에서 상한을 768MiB로 낮추고 배열, 객체, 문자열, `Buffer`, `Map`을 끝없이 만드는 프로그램을 네 번씩 돌렸고, 스무 번 모두 그렇게 끝났습니다. `Buffer`는 상한 768MiB를 다 채운 뒤 커널이 거절해서, 배열과 객체는 그보다 먼저 힙 상한에서 끝났습니다. 커널이 먼저 거절하면 다른 글이나 신호로도 끝날 수 있습니다. C++ 쪽 할당이면 `std::bad_alloc`(`signal 6`)이고, 힙 상한을 컴퓨터 메모리에서 정하는 Node 22.24.0에서는 객체를 만드는 프로그램이 두 번 가운데 한 번 V8의 확인 실패(`# Fatal error in`, `signal 5`)로 끝났습니다.
  - `record`는 그 끝을 경고 없이 기대 결과로 적습니다(`exit_code`는 `signal 6`, stdout은 그때까지 나온 것). stderr에는 주소와 시각이 있어 실행마다 다르므로 `stderr = "ignore"`가 아니면 `record --check`가 `다름`입니다. `compare`는 변환한 프로그램이 같은 신호로 끝나지 않으면 `fail`입니다.
  - `tests/partial_ts.rs`의 `a_typescript_case_that_fills_its_memory_ends_with_signal_6`이 상한을 코드용 영역의 세 배(x86-64 1,536MiB, arm64 768MiB)로 낮춰 이 끝을 확인하고, 시작 크기와 최대값, 끝난 까닭을 한 줄로 적습니다(통과해도 보임).
- `RLIMIT_NPROC`은 상한을 건 프로세스가 fork하거나 스레드를 만들 때, 그 순간 계정 전체의 작업 수(스레드 포함)와 비교합니다. 그래서 상한을 "시작할 때의 계정 작업 수 + 2048"로 정합니다. 프로그램이 무한히 fork하면 2048개 근처에서 멈춥니다. 상한은 격리된 쪽에만 걸리므로 같은 계정의 다른 프로그램은 자기 상한(이 서버는 15187)을 그대로 씁니다. 반대로 실행 도중 다른 프로그램의 작업이 2048개 넘게 늘면 격리된 쪽이 스레드나 프로세스를 만들지 못해 실패할 수 있습니다("남은 위험" 참고).
- 프런트엔드(소스를 읽어 중간 표현이나 사실을 내는 rustport 자신의 프로그램)는 더 작은 상한으로 돕니다(`Limits::FRONTEND`). 파일 하나 64MiB, 데이터 메모리 1GiB이고 나머지는 위 표와 같습니다. 작은 공유 서버에서 변환 하나가 메모리를 다 쓰지 않게 하려는 값입니다(issue #55). `node`로 도는 프런트엔드의 `RLIMIT_DATA`는 여기에 V8이 컴파일한 코드용으로 잡아 두는 영역의 크기를 더한 값입니다(x86-64 1,536MiB, arm64 1,280MiB, 그 밖의 아키텍처는 1GiB 그대로, `frontend::node_limits`). 까닭은 아래에 적습니다.
- 런타임은 `RLIMIT_DATA`를 모르거나 일부만 헤아리므로 그 값에 맞춘 크기를 알려 줍니다. Go 프런트엔드에는 `GOMEMLIMIT`(상한의 3/4)을 줍니다. `node`로 도는 프런트엔드(`extract.mjs`, `partial_facts.mjs`, `partial_link.mjs`)에는 `--max-semi-space-size=16 --max-old-space-size=464`를 줍니다(issue #364, `frontend::node_memory_flags`).
  - 알려 주지 않으면 `node`는 힙의 크기를 컴퓨터 메모리에서 정합니다(메모리 16GiB인 컴퓨터의 Node 24.14.0에서 힙 상한 4,288MiB). Node 24.24.0은 `RLIMIT_DATA`가 더 작으면 그 절반쯤으로 정하지만, 아래의 코드용 영역이 같은 상한에 들어 있는 것은 헤아리지 않습니다. 어느 쪽이든 힙이 차기 전에 상한에 닿을 수 있고, 커널이 거절한 것이 C++ 쪽 할당이면 힙을 모을 기회 없이 `std::bad_alloc`으로 끝납니다. CI에서 이름 4,000개짜리 입력을 읽다가 14번에 1번쯤 그렇게 끝났습니다.
  - 힙은 1GiB의 절반(512MiB)까지입니다. 젊은 세대가 48MiB(`--max-semi-space-size`의 세 배)이고 오래된 세대가 464MiB입니다. 힙이 차면 V8이 먼저 모으고, 그래도 모자라면 Node가 `FATAL ERROR: ... JavaScript heap out of memory`를 적고 끝납니다.
  - 나머지 절반은 `node`가 힙 밖에 잡는 것의 몫입니다(스레드 스택과 C++ 쪽 할당). V8이 컴파일한 코드용으로 잡는 영역은 이 1GiB에 넣지 않고 `RLIMIT_DATA`에 따로 더합니다.
  - Node 24의 V8(13.6)은 시작할 때 그 영역 전체를 쓰기·실행 가능으로 잡고, 코드를 컴파일해 넣을 때까지 건드리지 않습니다(V8의 `src/heap/code-range.cc`, `CodeRange::InitReservation`). 크기는 x86-64에서 512MiB, arm64에서 256MiB입니다(`src/common/globals.h`의 `kMaximalCodeRangeSize`). `RLIMIT_DATA`는 쓰지 않은 주소도 셉니다. CI(x86-64, Node 24.24.0)에서 `node`는 소스를 읽기 전에 이미 602MiB였고 그 가운데 511MiB가 이 영역이었습니다. 이름 4,000개를 읽는 동안에는 위의 힙 옵션을 준 뒤에도 최대 1,018MiB와 1,050MiB였습니다(CI 두 번, 상주 메모리는 471MiB와 492MiB). 상한이 1GiB이면 6MiB가 남거나 넘는 값입니다. `std::bad_alloc`이 나던, 옵션이 없던 때의 값은 Linux에서 재지 않았습니다.
  - 그래서 `node`로 도는 프런트엔드의 `RLIMIT_DATA`에 그 영역의 크기를 더합니다. 늘어난 몫은 V8이 잡아만 두는 주소이고, 프런트엔드는 rustport의 스크립트만 실행하므로 그 안에 채워지는 것은 그 스크립트를 컴파일한 코드뿐입니다. `node`가 그 밖에 쓸 수 있는 메모리는 다른 프런트엔드와 같은 1GiB이고, 힙은 그 절반입니다. Python, Go, Java, C 프런트엔드의 상한은 바꾸지 않았습니다.
  - 이것은 Node 24부터 맞는 말이어서, 받는 가장 낮은 판이 Node 24입니다(issue #385). Node 22의 V8(12.4)은 그 영역을 시작할 때 잡지 않고 컴파일할 때마다 잡습니다. 그래서 Node 22에서는 더한 만큼(x86-64 512MiB, arm64 256MiB)이 `node`가 힙 밖에서 쓸 수 있는 자리가 됩니다. arm64에서 Node 22.24.0은 시작할 때 48MiB였고 그 영역은 없었습니다. `Buffer`를 끝없이 만들게 하자 상한 1,280MiB를 다 채웠습니다(상주 메모리 1,273MiB). V8 12.4와 13.6의 소스에서도 확인했고, 그 사이 판은 보지 않았습니다.
  - Node 22에서도 스크립트는 오류 없이 돕니다. 상한이 적힌 것보다 느슨해질 뿐이라 겉으로는 알 수 없습니다. 그래서 `extract.mjs`, `partial_facts.mjs`, `partial_link.mjs`는 다른 파일보다 먼저 `node_version.mjs`를 불러 `process.versions.node`를 보고, 24보다 낮으면 `Node 24 이상이 필요합니다. PATH의 node는 22.24.0입니다: /usr/local/bin/node` 한 줄을 적고 종료 코드 2로 끝납니다. 판을 알려고 `node`를 한 번 더 시작하지 않습니다. `package.json`의 `engines`도 `>=24`이지만 `npm`은 경고만 합니다.
  - arm64에서도 실제 영역이 256MiB였습니다(Linux, Docker, Node 24.24.0, 시작 크기 306MiB). 실제 영역이 더 크면 `node`의 몫이 그만큼 줄고, 더 작으면 그 차이만큼 상한이 느슨해집니다. 아래의 시험을 그 아키텍처에서 돌리면 두 경우 모두 실패로 나옵니다. 그 밖의 아키텍처는 영역의 크기를 확인하지 않아서 더하지 않습니다.
  - Node 24.14.0의 `node --v8-options`에는 그 영역의 크기를 정하는 옵션이 없습니다. 영역을 잡지 않게 하는 옵션은 `--jitless`뿐인데, 이 옵션을 주면 프런트엔드가 실행하는 명령어가 2.8배로 늘어서(macOS에서 잰 값) 쓰지 않았습니다.
  - 젊은 세대의 반쪽(semi-space)은 그대로 두면 64MiB이고(같은 컴퓨터), 작은 소스를 읽을 때도 반쪽 둘이 다 잡혀 있습니다. 16MiB로 주면 같은 소스를 약 100MB 적게 쓰고 읽습니다. 반쪽의 크기는 2의 거듭제곱으로 줍니다. V8은 다른 값을 2의 거듭제곱으로 올려 잡으므로(`Heap::ConfigureHeap`), 젊은 세대가 준 값의 세 배보다 커집니다. 코드가 컴파일할 때 이것을 확인합니다.
  - 잰 값(macOS, Node 24.14.0, 입력마다 한 번에서 네 번): 부분 변환의 사실(`partial_facts.mjs`)을 읽을 때 최대 메모리가 이름 4,000개 입력에서 586~595MB → 480~487MB, typeorm의 `src` 전체에서 약 390 → 265~284MB, zod 323~336 → 222~231MB, date-fns 약 420 → 310MB입니다. 출력은 바이트까지 같았고, 실행한 명령어 수는 많아야 11% 늘었습니다.
  - 힙 512MiB에 들지 않는 소스는 아래의 메모리 부족 오류로 끝납니다. macOS에서 `extract.mjs`는 typeorm의 `src` 전체를 읽었고(힙 최대 441MB), zod와 date-fns의 `src` 전체는 읽지 못했습니다. 이 둘은 오래된 세대를 720MiB와 784MiB로 주어야 읽혔고, 그때 최대 메모리가 899MB와 973MB였습니다. Linux에서는 이 셋을 재지 않았습니다.
  - 힙의 몫을 더 올리지 않은 까닭(issue #385): Linux에서 힙 밖의 메모리를 쟀습니다(arm64, Docker, Node 24.24.0, 이름 4,000개, 최대 `VmData`에서 코드용 영역과 V8이 잡은 힙의 최대값을 뺀 값).

    | 읽은 것 | `--max-old-space-size` | 최대 `VmData` | 코드용 영역 | 힙 | 힙 밖 | 끝 |
    |---|---|---|---|---|---|---|
    | `partial_facts.mjs` | 464(세 번) | 760~774MiB | 256MiB | 347~358MiB | 156~161MiB | 읽음 |
    | `partial_facts.mjs` | 592, 720 | 772, 756MiB | 256MiB | 361, 349MiB | 156, 151MiB | 읽음 |
    | `extract.mjs` | 464(두 번) | 842, 844MiB | 256MiB | 469MiB | 117, 119MiB | 힙이 참 |
    | `extract.mjs` | 592 | 981MiB | 256MiB | 598MiB | 127MiB | 힙이 참 |
    | `extract.mjs` | 720 | 1,115MiB | 256MiB | 724MiB | 135MiB | 힙이 참 |

    힙을 1GiB의 3/4(768MiB)으로 올리면 힙 밖에 256MiB가 남습니다. 위의 값으로 계산하면 여유는 arm64에서 약 95MiB, 시작 크기가 41MiB 더 큰 x86-64에서 약 54MiB입니다. 커널이 먼저 거절하면 까닭을 알기 어려운 `std::bad_alloc`이 되므로 절반을 유지했습니다. 5/8(640MiB)은 여유가 있지만, 위에서 읽지 못한 zod와 date-fns는 그 힙으로도 읽히지 않습니다(macOS에서 잰 값). x86-64의 큰 입력에서 힙과 힙 밖을 나눠 잰 값은 없습니다.
  - macOS는 `RLIMIT_DATA`를 걸지 않아서, 상한이 실제로 세는 값은 Linux에서 시험이 잽니다. `tests/partial_ts.rs`의 `ts_facts_run_node_inside_the_data_limit`이 두 줄을 적습니다(통과해도 보임). 첫 줄은 `node`가 시작할 때의 `VmData`와 그 가운데 쓰기·실행 가능한 영역, 이름 4,000개를 읽는 동안의 최대 `VmData`와 상주 메모리, 스레드 수, 그 프런트엔드에 실제로 걸린 `RLIMIT_DATA`입니다. 둘째 줄은 힙을 가득 채운 `node`의 최대 `VmData`와 끝난 까닭입니다.
  - 같은 시험이 다음을 확인합니다. 사실을 읽는 `node`에 위의 옵션과 `RLIMIT_DATA`가 걸렸습니다. 시작할 때의 쓰기·실행 영역은 더한 크기보다 16MiB 넘게 크지도 작지도 않습니다. 그 영역을 뺀 시작 크기에 힙 상한과 128MiB(힙 밖 할당의 몫, 1GiB의 1/8)를 더한 값이 1GiB 안입니다. 시작 크기에 같은 둘을 더한 값이 `RLIMIT_DATA` 안입니다. 힙을 가득 채운 `node`는 Node의 메모리 부족 보고로 끝나고, 그때까지의 최대 `VmData`에 128MiB를 더해도 `RLIMIT_DATA` 안입니다.
- 프런트엔드가 신호로 끝났고 stderr에 메모리가 모자랐다는 줄이 있으면 오류 글에 까닭과 실제로 건 상한을 적습니다. `node`로 도는 프런트엔드는 힙 상한과 `RLIMIT_DATA`를 함께 적습니다: `TypeScript 프런트엔드가 메모리 부족으로 소스를 읽지 못했습니다(힙 상한 512MiB, 데이터 메모리 한도 1536MiB, 종료 코드 signal 6): <소스 폴더>`(x86-64의 값). 그 밖의 프런트엔드는 전과 같이 `RLIMIT_DATA`만 적습니다: `...(데이터 메모리 한도 1GiB, 종료 코드 ...)`.
  - 그런 줄은 셋입니다: `terminate called after throwing an instance of 'std::bad_alloc'`(C++ 런타임), `FATAL ERROR: `로 시작하고 `out of memory`가 있는 줄(Node), `# Fatal `로 시작하고 `out of memory`가 있는 줄(V8).
  - 로그는 그 줄부터 40줄을 보여 줍니다. Node의 보고에는 그 줄 뒤에 네이티브 스택이 길게 붙어서, 끝의 40줄만 보여 주면 까닭이 잘려 나갑니다.
  - 종료 코드로 끝난 실패와 위의 줄이 없는 신호는 전과 같은 글(`... 프런트엔드가 소스를 읽지 못했습니다(종료 코드 ...)`)과 끝의 40줄입니다. Go 프런트엔드의 오류 글은 바꾸지 않았습니다.

### 4. 자손 프로세스 정리

- 프로그램은 `setsid()`로 만든 새 세션(과 그 세션의 프로세스 그룹)에서 돕니다. 새 그룹만 만들면(`process_group(0)`) 같은 세션 안의 다른 그룹, 예를 들어 rustport를 띄운 셸의 그룹으로 `setpgid`해서 그 그룹에 신호를 보낼 수 있습니다. 세션이 다르면 다른 세션의 그룹으로 옮길 수 없습니다. 그룹 번호는 프로그램의 pid와 같습니다. 프로그램이 끝나거나, 시간 제한이나 출력 상한을 넘기면 그룹 전체를 `SIGKILL`로 끝냅니다. 그룹을 끝내는 것은 프로그램을 회수(reap)하기 전에 하므로, 그 그룹 번호가 다른 그룹에 다시 쓰였을 수 없습니다.
- rustport는 자식 회수자(`PR_SET_CHILD_SUBREAPER`)입니다. `setsid`로 그룹을 벗어난 프로세스도 부모가 끝나면 rustport의 자식이 됩니다. 프로그램이 끝나면 rustport가 기다리는 중이 아닌 자식을 모두 끝내고 회수합니다. 끝낸 프로세스의 자식이 다시 넘어오므로 남은 것이 없을 때까지(최대 2초) 되풀이합니다.
- 그래서 프로그램이 남긴 프로세스는, 그룹 안이든 밖이든 rustport가 다음 케이스로 넘어가기 전에 끝납니다.
- 한계: 한 rustport 프로세스 안에서 여러 실행이 동시에 돌면(라이브러리 시험), 한 실행의 정리가 다른 실행이 남긴 고아를 조금 일찍 끝낼 수 있습니다. `rustport` 명령은 케이스를 하나씩 돌리므로 해당하지 않습니다.
- 규칙: rustport 안에서 자식 프로세스는 `exec::run`(그리고 이를 쓰는 `exec::run_case`)으로만 띄웁니다. 정리는 rustport의 자식 중 `exec::run`이 기다리는 중이 아닌 것을 모두 고아로 보고 끝냅니다. 그래서 `std::process::Command`로 직접 띄운 자식은 다른 실행이 끝나는 순간 `SIGKILL`로 끝날 수 있습니다. 지금은 `cargo fetch`, `cargo generate-lockfile`, `claude` 백엔드를 포함한 모든 자식이 `exec::run`을 거칩니다. 격리 없이 띄울 것은 `Spec`의 `confine`을 `None`으로 둡니다. 이 규칙은 `clippy.toml`의 `disallowed-methods`가 지킵니다. `std::process::Command::new`는 `src/exec.rs`의 한 곳(`#[allow]`)에서만 쓸 수 있고, 시험 코드도 같습니다. 통합 시험은 `rustport` 바이너리를 `tests/common`의 `Run`(`exec::run`으로 끝까지 실행)으로, 오래 살아 있어야 하는 밖의 프로세스는 `exec::run`을 도는 스레드로 띄웁니다.

### 5. JVM

Java 샘플(`samples/java/*`)의 `javac`와 `java`, Kotlin 샘플(`samples/kotlin/*`)의 `java`도 위의 규칙 그대로 돕니다. JVM 때문에 더한 허용은 아래 "Kotlin 빌드"의 하나뿐이고, 나머지는 아래 옵션을 `sample.toml`의 명령에 적어 맞춥니다. 이유는 OpenJDK 25의 소스에서 확인했습니다.

| 옵션 | 이유 |
|---|---|
| `-Xmx256m`, 빌드는 `-J-Xmx512m`(`javac`)와 `-J-Xmx1g`(`kotlinc`) | JVM은 힙의 최댓값을 컴퓨터 메모리의 1/4로 정합니다. 메모리가 8GiB를 넘으면 `RLIMIT_DATA`(2GiB)보다 커집니다. |
| `-XX:ActiveProcessorCount=2` | GC와 컴파일러의 스레드 수가 컴퓨터마다 달라지지 않습니다. |
| `-XX:+UseSerialGC` | GC 스레드와 GC용 메모리가 가장 적습니다. |
| `-XX:-UsePerfData` | JVM은 `/tmp/hsperfdata_<계정>/<pid>`에 성능 자료를 씁니다. 격리 안에서는 쓰지 못하고, `--no-sandbox`에서는 실행 폴더 밖에 파일이 남습니다. |

- **메모리**: JVM은 힙, 클래스 영역(1GiB), 컴파일한 코드 영역(240MiB)의 주소를 `PROT_NONE`으로 먼저 잡습니다. `RLIMIT_DATA`는 쓰기 가능한 메모리만 세므로 실제로 쓰기 시작한 만큼만 들어갑니다.
- **읽지 못하는 `/proc` 파일**: 컨테이너 확인(`/proc/self/cgroup`, `/proc/self/mountinfo`)과 `/proc/self/coredump_filter`는 거절되고, JVM은 아무 말 없이 넘어갑니다. 컨테이너의 메모리와 CPU 상한을 알 수 없으므로 위 옵션으로 직접 정합니다.
- **소켓**: 파일을 처음 열 때 함께 올라오는 네트워크 라이브러리가 IPv4와 IPv6를 쓸 수 있는지 소켓을 만들어 봅니다. 거절되면 없는 것으로 보고 넘어갑니다.
- **신호**: JVM이 자기 스레드에 보내는 신호는 rustport가 띄운 프로세스 안의 것이라 ABI 5 이하의 신호 규칙에서도 됩니다. `java`를 셸 스크립트로 감싸면 자손이 되어 거절됩니다.
- **임시 폴더**: `java.io.tmpdir`은 `TMPDIR`을 따르지 않고 늘 `/tmp`입니다. 폴더를 정하지 않은 `Files.createTempFile`은 케이스 실행에서 `AccessDeniedException`으로 끝납니다.
- **홈 폴더와 계정**: `user.home`과 `user.name`은 `HOME`을 따르지 않고 계정 정보에서 옵니다. 격리 안에서는 실제 홈을 읽거나 쓰는 것이 거절되고, `--no-sandbox`에서는 실제 홈에 씁니다. 이 값을 출력하면 녹화에 계정 이름이 남습니다.
- **시험**: `tests/java.rs`가 커널의 ABI와 ABI 4의 규칙에서 `tabbook`과 같은 옵션으로 작은 Java 프로그램을 짓고 실행합니다. 메모리 100MiB와 스레드 64개를 쓰는 것, stderr가 비어 있는 것, `HOME`과 `TMPDIR`에 아무것도 남기지 않는 것, 밖의 파일과 소켓이 거절되는 것을 봅니다.

**Kotlin 빌드**: `kotlinc`는 `PATH`의 `java`를 띄우는 bash 스크립트입니다. 명령의 첫 단어로 열리는 것은 `kotlinc`의 설치 폴더이고, JDK는 `PATH`에 있는 `bin/`만 열려서 `java`가 `lib/`의 자기 라이브러리를 읽지 못하고 끝납니다. 그래서 `lang = "kotlin"`인 원본의 `build`에만 `PATH`에서 처음 찾은 `java`의 설치 폴더를 읽기와 실행으로 더 엽니다(`src/commands.rs`의 `build_policy`). Java 샘플의 `java`가 받는 것과 같은 범위이고, 홈 폴더나 비밀 폴더를 빼는 위의 판단도 똑같이 거칩니다. 쓰기, 소켓, 신호, 자원 상한은 그대로이고, Kotlin 원본의 케이스 실행과 다른 언어의 빌드에는 더하지 않습니다.

- `JAVA_HOME`은 보지 않습니다. 환경 변수가 가리키는 폴더를 열지 않고, 빌드의 환경에도 넣지 않습니다. `kotlinc`는 `JAVA_HOME`이 있으면 그쪽 `java`를 먼저 쓰므로, 넣으면 연 것과 다른 JDK를 부르게 됩니다.
- `java`를 `kotlinc`가 띄우므로 컴파일러의 JVM은 rustport가 띄운 프로세스가 아니라 그 자손입니다. ABI 5 이하에서는 자기 스레드로 보내는 신호가 거절됩니다. 케이스 실행은 `java`를 바로 부르므로 해당하지 않습니다.
- `kotlinc`는 컴파일 전에 `java -version`을 한 번 더 부릅니다. 이 실행에는 `sample.toml`의 `-J` 옵션이 가지 않습니다.
- 컴파일러는 메시지에 색을 넣으려고 네이티브 라이브러리를 `/tmp`에 풉니다. 격리가 거절하면 빌드는 되지만 stderr에 그 말이 한 줄 섞이므로 `-Dkotlin.colors.enabled=false`로 끕니다.
- 시험: `src/commands.rs`의 단위 시험이 언어마다 빌드의 허용 목록을 견주어, Kotlin에만 그 JDK가 읽기와 실행으로 더해지는 것을 봅니다. `tests/kotlin.rs`는 격리 안에서 `kotlinc`로 짓고, 같은 빌드가 JDK 폴더와 샘플의 `src/`에 쓰지 못하는 것, rustport의 `JAVA_HOME`이 빌드에 닿지 않는 것, ABI 4의 규칙에서 `stride`가 기록과 같은 것을 봅니다.

**Kotlin 프런트엔드**: `frontends/kotlin`은 Kotlin 컴파일러에 붙는 플러그인이라, 빌드할 때도 실행할 때도 `kotlin-compiler.jar`와 그 옆의 표준 라이브러리를 읽습니다. 그래서 이 둘에만 `PATH`에서 찾은 `kotlinc`의 `lib/`를 읽기로 더 엽니다(`src/frontend_jvm.rs`의 `jvm_policy`). 링크를 모두 푼 `kotlinc`의 옆 폴더 하나이고, 실행은 허용하지 않습니다. 컴파일러는 이미 연 JDK의 `java`가 읽어서 돌립니다. 그 폴더가 배포본의 모양(`lib/kotlin-compiler.jar`, `build.txt`의 `2.5.0`)이 아니거나 `lib`가 링크이면 열지 않고 이유와 함께 멈춥니다. Java 프런트엔드와 다른 언어, 케이스 실행에는 더하지 않습니다. 시험은 `src/frontend_jvm.rs`의 단위 시험입니다.

## 신뢰 구분과 Landlock이 없을 때

| | Landlock 있음 | Landlock 없음 |
|---|---|---|
| 샘플(`record`, `compare`의 원본)과 그 샘플의 `reference-rust/` | 격리 | 격리 없이 실행, 경고 한 줄 |
| 그 밖의 크레이트(변환 결과, 사용자 프로젝트) | 격리 | 거절, 종료 코드 2 |
| `--no-sandbox`를 준 경우 | 격리 없이 실행, 경고 한 줄 | 격리 없이 실행, 경고 한 줄 |

- 샘플은 이미 믿는 코드로 봅니다. `sample.toml`의 `build`와 `run`은 임의 명령이라, 샘플 폴더를 받아 `record`나 `compare`를 실행하는 것은 그 코드를 실행하는 것과 같습니다. 남이 준 샘플 폴더는 남이 준 프로그램처럼 다뤄야 합니다.
- `--rust`가 그 샘플의 `reference-rust/` 폴더(링크를 따라간 실제 경로가 같을 때)이면 샘플과 같은 신뢰로 봅니다. 그 밖의 모든 크레이트는 신뢰하지 않습니다.
- `--no-sandbox`는 격리만 끕니다. 자원 상한, 자손 프로세스 정리, 깨끗한 cargo 환경, 빌드 전 검사는 그대로입니다.
- `convert`는 변환 결과를 늘 신뢰하지 않는 크레이트로 다루고 `--no-sandbox`가 없습니다. Landlock이 없으면 아무것도 변환하지 않고 종료 코드 2로 끝납니다. TypeScript 프런트엔드(`node frontends/ts/extract.mjs`)는 rustport의 코드라 Landlock이 있으면 격리(소스 폴더, 프런트엔드, 런타임 읽기와 빈 임시 폴더 쓰기만)로, 없으면 자원 상한과 깨끗한 환경만으로 돕니다.
- 격리를 걸지 못하면(규칙을 만들 수 없음 등) 그 실행은 시작하지 않고 오류로 끝납니다. 격리 없이 대신 실행하는 일은 없습니다.
- 텍스트 보고서의 머리에 `격리: Landlock ABI 4(파일, TCP), seccomp(소켓, 밖으로 보내는 신호, 다른 프로세스의 상한과 스케줄, 권한 변경), 자원 상한`처럼 실제로 건 격리를 적습니다. ABI 6 이상에서는 신호가 Landlock 쪽에 적힙니다(`Landlock ABI 8(파일, TCP, 신호), seccomp(소켓, 다른 프로세스의 상한과 스케줄, 권한 변경), 자원 상한`). "권한 변경"은 소유자 변경 거절, 빌드의 set-id 거절, 케이스 실행의 권한 변경 무효를 함께 가리킵니다.
- `record`는 원본 출력에 권한 거절(`Permission denied`, `Operation not permitted`를 대소문자 구분 없이, 또는 Node가 쓰는 `EACCES`, `EPERM`)이 있거나 원본이 `SIGXFSZ`로 끝나면, 격리나 자원 상한 때문일 수 있다고 케이스 이름과 함께 경고합니다. 그 출력이 그대로 기대 출력이 되기 때문입니다.

## cargo 빌드

1. 크레이트를 임시 폴더로 복사합니다(`target/`, `.git/` 제외). 이후 모든 단계는 사본에 합니다.
2. 사본에 빌드 전 검사(아래)를 합니다. 통과하지 못하면 빌드하지 않고 모든 케이스를 `error`로 보고합니다(종료 코드 1).
3. 사본의 `Cargo.toml`에 `[workspace]`가 없으면 빈 `[workspace]`를 붙입니다. cargo가 사본 위쪽 폴더의 `Cargo.toml`을 워크스페이스로 잡지 않게 하기 위해서입니다.
4. 격리 밖: `Cargo.lock`이 없으면 `cargo generate-lockfile --offline`(실패하면 네트워크를 써서 한 번 더), 의존성이 있으면 `cargo fetch --locked`.
5. 격리 안: `cargo clean -p <패키지>`(`--target-dir`를 줬을 때), `cargo build --release --frozen`. `--frozen`은 네트워크를 쓰지 않고 `Cargo.lock`을 바꾸지 않습니다.

cargo는 모든 단계에서 깨끗한 환경으로 돕니다.

- 넣는 값: `PATH`, `LC_ALL=C.UTF-8`, 빌드마다 새로 만든 `TMPDIR`, 빈 `RUSTC_WRAPPER`
- 호스트에서 가져오는 값: `HOME`, `CARGO_HOME`, `RUSTUP_HOME`, `RUSTUP_TOOLCHAIN`, `CARGO_BUILD_JOBS`(있을 때만)
- 그 밖의 호스트 변수는 넘기지 않습니다. `env!`, `option_env!`, 빌드 스크립트가 빌드할 때의 환경 값을 실행 파일 안에 넣을 수 있고, 그 값이 비교 보고서에 그대로 나올 수 있기 때문입니다. `RUSTFLAGS`, `CARGO_TARGET_DIR`도 넘기지 않습니다.
- 빈 `RUSTC_WRAPPER`는 사용자 cargo 설정의 컴파일러 래퍼(예: sccache)를 끕니다. 래퍼는 격리 밖의 서버와 통신하려 하기 때문입니다.

## 빌드 전 크레이트 검사

모든 크레이트(`reference-rust` 포함)를 빌드 전에 검사합니다. `Cargo.toml`은 TOML로 읽고, Rust 소스는 토큰으로 읽습니다. 그래서 주석과 문자열 안의 글자는 세지 않습니다. 다음이 하나라도 있으면 거절하고, 찾은 문제를 모두 한 줄씩 보여 줍니다.

- 빌드할 때 실행되는 코드: `build.rs`, `[package] build`(`false` 제외), `[package] links`, `[lib] proc-macro`, `[lib] crate-type`(`crate_type` 포함)에 `"lib"`, `"rlib"` 말고 다른 값(`"proc-macro"`, `"dylib"`, `"cdylib"`, `"staticlib"` 등)
- cargo나 rustup 설정을 바꾸는 파일: `.cargo/` 폴더, `rust-toolchain`, `rust-toolchain.toml`
- `Cargo.toml`의 최상위 항목: `package`, `dependencies`, `features`, `bin`, `lib`, `profile`, `lints`, 빈 `workspace`만 쓸 수 있습니다. `[build-dependencies]`, `[dev-dependencies]`, `[target]`, `[patch]`, `[replace]`를 포함해 그 밖의 항목은 모두 거절합니다. `[package]`의 워크스페이스 상속(`edition.workspace = true` 등)과 `workspace` 키도 거절합니다.
- 의존성: 실제 크레이트 이름이 허용 목록(`clap`, `serde`, `serde_json`, `regex`, `indexmap`)에 있어야 합니다. `package = "..."`로 이름을 바꾼 경우와 `[dependencies.x]` 표 형식도 실제 이름으로 판단합니다. 의존성 표에는 `version`, `features`, `default-features`, `optional`, `package`만 쓸 수 있습니다(`git`, `path`, `registry` 불가).
- `src/` 밖의 소스: `[lib]`, `[[bin]]`의 `path`는 `src/` 안의 상대 경로여야 합니다. `#[path = "..."]`(`cfg_attr` 안 포함)와 `include!`, `include_str!`, `include_bytes!`의 경로는 `..`이 없는 상대 경로여야 하고, 인자는 이스케이프 없는 문자열 리터럴 하나여야 합니다(`concat!`, `env!`, 매크로 인자는 거절). `include`, `include_str`, `include_bytes`라는 식별자가 `!` 없이 나오면 거절합니다. 이름이 `!` 없이 나오는 길은 두 가지이고, 둘 다 위 경로 검사를 피합니다.
  - `use std::include_str as read;`로 이름을 바꿔 `read!("/etc/passwd")`처럼 씁니다.
  - 매크로 인자로 이름을 넘깁니다. `macro_rules! m { ($n:ident) => { $n!("/etc/hostname") } }` 뒤 `m!(include_str)`이라고 쓰면 호출 자리(`$n!`)에는 경로 검사를 할 리터럴 이름이 없습니다.
  - 그래서 `use ... as`만 보는 좁은 규칙으로는 부족하고, 이름 자체를 거절합니다. 같은 이름의 변수나 필드도 함께 거절됩니다.
- 다른 프로그램 실행: `process::` 뒤에는 `ExitCode`, `exit`, `abort`, `Termination`만 올 수 있습니다(`process::Command`, `process::{Stdio}`, `std::os::unix::process::CommandExt` 등은 거절). `std::process`를 다른 이름으로 가져오는 것(`use std::process as p;`, 함수 안을 포함한 `use std::process::{self as P};`)과 `process::*`도 거절합니다. 이름을 그대로 두는 `process::{self, ExitCode}`는 됩니다. 원본 소스를 문자열로 품고 `node`나 `python3`을 불러 케이스를 통과하는 "변환"을 막기 위해서입니다. 어떻게 가져오든 `std::process`의 항목은 `process::` 뒤에 이름이 나오므로 이 규칙으로 걸립니다. 예외는 매크로가 인자로 경로를 조립하는 경우입니다(`macro_rules! start { ($m:ident, $c:ident) => { std::$m::$c::new("node") } }`와 `start!(process, Command)`). 그래서 `std::`, `core::`, `alloc::` 바로 뒤에 매크로 변수(`$`)가 오는 경로와, 매크로 호출의 인자나 `macro_rules!` 본문에 `::`나 `as` 없이 나오는 `process`도 거절합니다. `process`라는 이름의 메서드나 변수(`self.process(c)`, 매크로 인자 안의 `x.process()`)는 해당하지 않습니다. 다만 매크로 인자로 넘기는 `process`라는 변수는 거절됩니다. 그래서 변환 결과의 모듈 이름으로 `process`는 쓰지 않습니다. 매크로 호출은 키워드가 아닌 이름 뒤의 `!`와 괄호(`name!(...)`)로 봅니다. `if !(a)`나 `= !(b)` 같은 부정은 매크로 호출이 아닙니다.
- 변환된 크레이트(`convert`가 쓴 것)의 파일 시스템: 런타임 파일 밖에서는 경로나 `use`에 `fs` 모듈이 나오면 거절합니다(`std::fs`, `std::os::unix::fs`, `use std::{fs}`). 런타임 파일은 그 크레이트 언어의 것만 인정합니다(TS `src/js.rs`, Python `src/py.rs`와 `src/py/`, C `src/c.rs`, Go `src/go.rs`와 `src/go/`, Java `src/jvm.rs`와 `src/jvm/`). 런타임 파일은 이 검사를 하지 않으므로, rustport가 쓴 런타임과 바이트 단위로 같아야 하고 다른 언어의 런타임 경로에는 어떤 파일도 둘 수 없습니다(issue #101, PR #100 Argus 3차 참고 1). 전에는 네 언어의 런타임 경로 어느 것이든 내용과 상관없이 런타임 파일로 봤고, 생성기의 모듈 이름 예약(`docs/partial.md`)만이 프로젝트 모듈이 그 경로에 쓰이는 것을 막았습니다. 크레이트 언어는 생성기가 런타임 파일을 고를 때 쓰는 값(`Skeleton::runtime`)과 같아서, 쓰는 쪽과 검사하는 쪽이 어긋나지 않습니다. 변환된 프로그램은 격리 없이 실행되므로, 파일을 바꾸는 일을 런타임의 `rt_` 함수로만 하게 해서 응답 검사가 모든 변경을 이름으로 보게 하기 위해서입니다. 다섯 언어의 런타임 모두 파일을 바꾸는 함수의 이름이 `rt_`로 시작하고 그 목록이 응답 검사가 보는 목록과 같은 것은 `src/skeleton/tests.rs`의 시험이 봅니다. 응답 검사가 함수마다 먼저 거절하고(`docs/convert.md`), 이 검사는 그 뒤의 안전망입니다. 변환의 모든 빌드는 `commands::prepare_converted_build`를 거칩니다. 같은 이름의 필드, 메서드, 변수(`self.fs`, `let fs`)는 해당하지 않습니다. 프로젝트의 TypeScript 메서드 이름 `fs`도 `fs_`가 되므로, 응답 검사를 지난 코드가 이 검사에서만 걸려 변환 전체가 멈추는 일은 없습니다.
  - `compare --rust`로 사람이 준 크레이트(`reference-rust` 포함)에는 이 규칙을 두지 않습니다. 사람이 쓴 코드는 원본처럼 파일을 다룰 수 있어야 하고, rustport 안에서는 격리 안에서만 실행되기 때문입니다. 변환된 크레이트를 `compare --rust`로 다시 비교할 때도 같은 이유로 이 규칙은 걸리지 않습니다(변환할 때 이미 거쳤습니다).
- 토큰으로 읽을 수 없는 Rust 소스

검사는 `unsafe` 키워드 수도 셉니다. `tests/samples.rs`는 같은 검사로 세 `reference-rust`의 `unsafe`가 0인지 확인합니다.

## 임시 폴더

rustport의 모든 임시 폴더는 `$XDG_CACHE_HOME/rustport/tmp`(절대 경로일 때만) 또는 `~/.cache/rustport/tmp` 아래에 만듭니다. `rustport`와 `tmp` 폴더는 0700이고 이 사용자의 것이어야 합니다(링크면 거절). 여러 계정이 쓰는 `/tmp` 아래에 만들면, cargo가 상위 폴더의 `.cargo/config.toml`을, Claude Code가 상위 폴더의 `CLAUDE.md`를 읽어서 다른 계정이 설정을 끼워 넣을 수 있기 때문입니다. `XDG_CACHE_HOME`을 바꿀 때는 다른 계정이 쓸 수 없는 폴더를 주세요.

## 남은 위험

격리가 막지 못하는 것입니다. 네임스페이스나 전용 계정을 쓰면 더 막을 수 있지만, 이 서버에서는 sudo가 필요해서(`bwrap` 없음, `kernel.apparmor_restrict_unprivileged_userns = 1`) v1 범위 밖입니다.

- 빌드 단계의 일반 권한 변경: 원본의 `build` 명령과 cargo 빌드에서는 setuid/setgid가 없는 `chmod`와 ACL 변경이 허용 목록 밖 파일에도 됩니다. 예를 들어 `~/.config/gh/hosts.yml`을 모든 계정이 읽을 수 있게(0644) 바꾸거나 폴더를 `0000`으로 바꿀 수 있습니다. 위 seccomp 절의 이유(링커의 경로 `chmod`)로 막지 않았습니다. 빌드에서 코드가 실행되는 길은 원본의 `build` 명령(믿는 샘플만)과 rustc 자체뿐입니다. 크레이트의 코드는 빌드 전 검사가 `build.rs`와 proc-macro를 거절해서 빌드 중에 실행되지 않습니다. 케이스 실행에서는 무효입니다(위 절).
- 시각 변경: `utimensat`은 허용 목록 밖 파일에도 됩니다.
- 메타데이터 조회: `stat`으로 허용 목록 밖 파일이 있는지, 크기와 시각을 알 수 있습니다. 내용은 읽지 못합니다.
- 같은 계정의 다른 프로세스 디버깅(`ptrace`, `process_vm_readv`): Landlock이 자기 격리 밖의 프로세스를 추적하지 못하게 막습니다(ABI 1부터). Yama 설정(`kernel.yama.ptrace_scope`, 이 서버는 1)도 자기 자손이 아닌 프로세스를 막습니다. 직접 탐침하지는 않았습니다.
- 시스템 폴더와 `PATH` 폴더 읽기: `/etc`처럼 모든 계정이 읽을 수 있는 파일은 읽힙니다. `PATH`에 비밀 파일이 든 폴더를 넣지 마세요.
- 디스크 사용량: 파일 하나는 64MiB(빌드는 1GiB)까지지만 파일 수는 제한하지 않습니다. 작업 폴더는 실행 뒤에 1만 개, 64MiB까지만 읽고 넘으면 그 케이스를 `error`로 보지만, 그 전에 디스크를 쓸 수는 있습니다. 시간 제한(최대 600초) 안에서만입니다.
- CPU 사용: 시간 제한으로만 막습니다.
- 메모리 합계: `RLIMIT_DATA`는 프로세스 하나마다 2GiB입니다. 프로세스를 여러 개 띄우면 합계는 작업 수 상한까지 늘 수 있습니다. 실행 하나의 합계를 묶으려면 cgroup(`memory.max`, `pids.max`)이 필요한데, 사용자 cgroup 위임 확인이 필요해서 이번에는 넣지 않았습니다.
- 작업 수 상한의 거짓 실패: 위 자원 상한 절처럼 `RLIMIT_NPROC`은 계정 전체를 셉니다. 실행 도중 같은 계정의 다른 프로그램(브라우저, 다른 빌드)이 작업을 2048개 넘게 늘리면, 맞는 프로그램도 스레드나 프로세스를 만들지 못해 `fail`이나 `error`가 될 수 있습니다. cgroup의 `pids.max`로 바꾸면 그 실행의 작업만 셀 수 있습니다.
- 소켓이 필요한 프로그램은 격리 안에서 원본과 Rust 모두 실패합니다. 판정은 같은 조건이라 공정하지만, 그런 프로그램은 변환 대상으로 맞지 않습니다.
