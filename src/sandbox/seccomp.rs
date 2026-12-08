//! A seccomp filter for what Landlock on older kernels leaves open (6.8 has
//! ABI 4; `docs/sandbox.md`):
//!
//! - New sockets. A unix socket reaches the user's systemd and D-Bus
//!   session, an SSH or GPG agent or a browser control socket, any of which
//!   can run commands outside the sandbox; UDP can carry data out. Programs
//!   under conversion are command-line programs that need no sockets, so
//!   `socket(2)` is refused for every family, netlink included (it only
//!   shows host network and socket tables, which no such program needs).
//!   `socketpair(2)` stays allowed: it cannot reach anything outside.
//!   `io_uring_setup` is refused too: io_uring's socket operation does not
//!   pass through this filter.
//! - Signals to other processes, on Landlock ABI 5 and lower
//!   ([`Rules::limit_signals`]; ABI 6 scopes signals to the sandbox itself,
//!   and then these rules are left out). Otherwise every process of the
//!   account is a valid target, the Hermes gateway included. `kill` may name
//!   the run's own process (the one rustport started) or its process group
//!   (`0` or minus its pid); `tkill`, `tgkill`, `rt_sigqueueinfo` and
//!   `rt_tgsigqueueinfo` only that process; `pidfd_send_signal` nothing.
//!   The kernel also signals the owner of a file on input or output
//!   (`O_ASYNC`, SIGIO by default, whose default action ends the process),
//!   so `fcntl(F_SETOWN)` may name only that process or nobody (0),
//!   `fcntl(F_SETOWN_EX)` is refused, and so are the `FIOSETOWN` and
//!   `SIOCSPGRP` ioctls that set the same owner. The pid is filled in by the
//!   child right before it installs the filter. A program can therefore not
//!   signal its own children by pid (only through its group), and a
//!   descendant cannot signal itself or its own threads (`raise`, `abort`,
//!   `tgkill`; its pid differs): rustc signals its jobserver helper thread
//!   100 times, 10 ms apart, before it gives up, twice per run, so each
//!   rustc of a build takes about 2 seconds longer (`docs/sandbox.md`).
//! - Other processes' resource limits and scheduling: `prlimit64` only for
//!   pid 0 (the caller, what `setrlimit` uses); `setpriority` and
//!   `ioprio_set` only for one process (`PRIO_PROCESS`/`IOPRIO_WHO_PROCESS`)
//!   that is the caller (0) or the run's process; `sched_setscheduler`,
//!   `sched_setparam`, `sched_setattr` and `sched_setaffinity` only for the
//!   caller or the run's process.
//! - Ownership and modes. `chown`, `fchown`, `lchown`, `fchownat` are always
//!   refused. In builds ([`Rules::freeze_modes`] off) `chmod`, `fchmod`,
//!   `fchmodat`, `fchmodat2` are refused when the mode has a setuid or
//!   setgid bit: the system linker makes its output executable with a path
//!   `chmod`, and the filter cannot see paths. In case runs they, and the
//!   extended-attribute calls that set ACLs (`setxattr`, `removexattr` and
//!   their `l`, `f` and `at` forms), return success without doing anything:
//!   a program can no longer open a file outside its run to others or lock
//!   the account out of a folder (`chmod 0000 ~/.hermes`), and
//!   `std::fs::copy` (which `fchmod`s its target) keeps working. File modes
//!   are not compared, so neither changes a verdict.
//!
//! Calls of another ABI (32-bit calls and x32 on x86_64) are refused.

use std::io;

/// `BPF_LD | BPF_W | BPF_ABS`
const BPF_LD_W_ABS: u16 = 0x20;
/// `BPF_JMP | BPF_JEQ | BPF_K`
const BPF_JMP_JEQ_K: u16 = 0x15;
/// `BPF_JMP | BPF_JGE | BPF_K`
const BPF_JMP_JGE_K: u16 = 0x35;
/// `BPF_JMP | BPF_JSET | BPF_K`
const BPF_JMP_JSET_K: u16 = 0x45;
/// `BPF_RET | BPF_K`
const BPF_RET_K: u16 = 0x06;

const RET_ALLOW: u32 = 0x7fff_0000;
const RET_ERRNO: u32 = 0x0005_0000;
/// `SECCOMP_RET_ERRNO` with errno 0: the call returns 0 and does nothing.
const RET_PRETEND: u32 = RET_ERRNO;

/// Offsets in `struct seccomp_data`.
const OFFSET_NR: u32 = 0;
const OFFSET_ARCH: u32 = 4;

/// The low 32 bits of argument `i` (little endian). Pids, modes, `fcntl`
/// and `ioctl` commands and `which`/`who` are 32-bit values for the kernel,
/// so the high half is never looked at.
const fn arg(i: u32) -> u32 {
    16 + 8 * i
}

/// The longest program [`install`] accepts: it copies the program to the
/// stack to fill in the pid, without allocating after the fork.
pub const MAX_LEN: usize = 128;

/// Mode bits a confined build may not set.
const SET_ID_BITS: u32 = 0o6000;
const PRIO_PROCESS: u32 = 0;
const IOPRIO_WHO_PROCESS: u32 = 1;
const F_SETOWN: u32 = 8;
const F_SETOWN_EX: u32 = 15;
const FIOSETOWN: u32 = 0x8901;
const SIOCSPGRP: u32 = 0x8902;

#[cfg(target_arch = "x86_64")]
mod arch {
    pub const AUDIT_ARCH: u32 = 0xc000_003e;
    /// System calls of the x32 ABI carry this bit.
    pub const X32_BIT: u32 = 0x4000_0000;
    /// Path calls only x86_64 has; aarch64 has the `*at` forms only. The
    /// second value is the argument that holds the mode.
    pub const CHMOD: &[(u32, u32)] = &[(libc::SYS_chmod as u32, 1)];
    pub const CHOWN: &[u32] = &[libc::SYS_chown as u32, libc::SYS_lchown as u32];
}

#[cfg(target_arch = "aarch64")]
mod arch {
    pub const AUDIT_ARCH: u32 = 0xc000_00b7;
    pub const CHMOD: &[(u32, u32)] = &[];
    pub const CHOWN: &[u32] = &[];
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("rustport's seccomp filter supports x86_64 and aarch64 only");

/// Newer calls, numbered alike on every architecture (Linux 6.6 and 6.13).
const SYS_FCHMODAT2: u32 = 452;
const SYS_SETXATTRAT: u32 = 463;
const SYS_REMOVEXATTRAT: u32 = 466;

/// Extended-attribute calls that change a file (ACLs live there).
const XATTR_WRITES: &[u32] = &[
    libc::SYS_setxattr as u32,
    libc::SYS_lsetxattr as u32,
    libc::SYS_fsetxattr as u32,
    libc::SYS_removexattr as u32,
    libc::SYS_lremovexattr as u32,
    libc::SYS_fremovexattr as u32,
    SYS_SETXATTRAT,
    SYS_REMOVEXATTRAT,
];

/// Which variant of the filter a run gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rules {
    /// Refuse signals to other processes (Landlock ABI 5 and lower).
    pub limit_signals: bool,
    /// Case runs: mode and ACL changes succeed without doing anything.
    /// Builds: only setuid and setgid bits are refused.
    pub freeze_modes: bool,
}

/// Where a jump goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum To {
    Next,
    Allow,
    Eperm,
    Eacces,
    /// Succeed without running the call.
    Pretend,
    /// The first instruction of handler block `n`.
    Block(usize),
}

/// What the child writes into an instruction's `k` before installing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fill {
    None,
    Pid,
    MinusPid,
}

#[derive(Debug, Clone, Copy)]
struct Ins {
    code: u16,
    k: u32,
    jt: To,
    jf: To,
    fill: Fill,
}

fn load(offset: u32) -> Ins {
    Ins {
        code: BPF_LD_W_ABS,
        k: offset,
        jt: To::Next,
        jf: To::Next,
        fill: Fill::None,
    }
}

fn jeq(k: u32, jt: To, jf: To) -> Ins {
    Ins {
        code: BPF_JMP_JEQ_K,
        k,
        jt,
        jf,
        fill: Fill::None,
    }
}

fn jeq_pid(fill: Fill, jt: To, jf: To) -> Ins {
    Ins {
        fill,
        ..jeq(0, jt, jf)
    }
}

/// A finished filter: the instructions and where the pid goes.
#[derive(Debug, Clone)]
pub struct Program {
    rules: Rules,
    filter: Vec<libc::sock_filter>,
    pid_slots: Vec<usize>,
    minus_pid_slots: Vec<usize>,
}

/// The filter program for `rules` (pid slots still 0).
pub fn program(rules: Rules) -> Program {
    let mut head: Vec<Ins> = vec![
        load(OFFSET_ARCH),
        jeq(arch::AUDIT_ARCH, To::Next, To::Eperm),
        load(OFFSET_NR),
    ];
    #[cfg(target_arch = "x86_64")]
    head.push(Ins {
        code: BPF_JMP_JGE_K,
        k: arch::X32_BIT,
        jt: To::Eperm,
        jf: To::Next,
        fill: Fill::None,
    });
    let mut blocks: Vec<Vec<Ins>> = Vec::new();
    let mut dispatch = |nr: u32, to: To| head.push(jeq(nr, to, To::Next));
    let mut block = |ins: Vec<Ins>| {
        blocks.push(ins);
        To::Block(blocks.len() - 1)
    };

    // Sockets and io_uring.
    dispatch(libc::SYS_socket as u32, To::Eacces);
    dispatch(libc::SYS_io_uring_setup as u32, To::Eperm);

    // Signals.
    if rules.limit_signals {
        let only_self_or_group = block(vec![
            load(arg(0)),
            jeq(0, To::Allow, To::Next),
            jeq_pid(Fill::Pid, To::Allow, To::Next),
            jeq_pid(Fill::MinusPid, To::Allow, To::Eperm),
        ]);
        let only_self = block(vec![load(arg(0)), jeq_pid(Fill::Pid, To::Allow, To::Eperm)]);
        let owner_is_self = block(vec![
            load(arg(1)),
            jeq(F_SETOWN_EX, To::Eperm, To::Next),
            jeq(F_SETOWN, To::Next, To::Allow),
            load(arg(2)),
            jeq(0, To::Allow, To::Next),
            jeq_pid(Fill::Pid, To::Allow, To::Eperm),
        ]);
        let no_owner_ioctl = block(vec![
            load(arg(1)),
            jeq(FIOSETOWN, To::Eperm, To::Next),
            jeq(SIOCSPGRP, To::Eperm, To::Allow),
        ]);
        dispatch(libc::SYS_kill as u32, only_self_or_group);
        for nr in [
            libc::SYS_tkill,
            libc::SYS_tgkill,
            libc::SYS_rt_sigqueueinfo,
            libc::SYS_rt_tgsigqueueinfo,
        ] {
            dispatch(nr as u32, only_self);
        }
        dispatch(libc::SYS_pidfd_send_signal as u32, To::Eperm);
        dispatch(libc::SYS_fcntl as u32, owner_is_self);
        dispatch(libc::SYS_ioctl as u32, no_owner_ioctl);
    }

    // Other processes' limits and scheduling.
    let only_caller = block(vec![load(arg(0)), jeq(0, To::Allow, To::Eperm)]);
    let caller_or_run = block(vec![
        load(arg(0)),
        jeq(0, To::Allow, To::Next),
        jeq_pid(Fill::Pid, To::Allow, To::Eperm),
    ]);
    let one_process = |which: u32| {
        vec![
            load(arg(0)),
            jeq(which, To::Next, To::Eperm),
            load(arg(1)),
            jeq(0, To::Allow, To::Next),
            jeq_pid(Fill::Pid, To::Allow, To::Eperm),
        ]
    };
    let one_process_priority = block(one_process(PRIO_PROCESS));
    let one_process_io = block(one_process(IOPRIO_WHO_PROCESS));
    dispatch(libc::SYS_prlimit64 as u32, only_caller);
    dispatch(libc::SYS_setpriority as u32, one_process_priority);
    dispatch(libc::SYS_ioprio_set as u32, one_process_io);
    for nr in [
        libc::SYS_sched_setscheduler,
        libc::SYS_sched_setparam,
        libc::SYS_sched_setattr,
        libc::SYS_sched_setaffinity,
    ] {
        dispatch(nr as u32, caller_or_run);
    }

    // Ownership and modes.
    if rules.freeze_modes {
        for &(nr, _) in arch::CHMOD {
            dispatch(nr, To::Pretend);
        }
        for nr in [
            libc::SYS_fchmod as u32,
            libc::SYS_fchmodat as u32,
            SYS_FCHMODAT2,
        ] {
            dispatch(nr, To::Pretend);
        }
        for &nr in XATTR_WRITES {
            dispatch(nr, To::Pretend);
        }
    } else {
        let mode_at = |i: u32| {
            vec![
                load(arg(i)),
                Ins {
                    code: BPF_JMP_JSET_K,
                    k: SET_ID_BITS,
                    jt: To::Eperm,
                    jf: To::Allow,
                    fill: Fill::None,
                },
            ]
        };
        let mode_arg1 = block(mode_at(1));
        let mode_arg2 = block(mode_at(2));
        for &(nr, mode) in arch::CHMOD {
            dispatch(nr, if mode == 1 { mode_arg1 } else { mode_arg2 });
        }
        dispatch(libc::SYS_fchmod as u32, mode_arg1);
        dispatch(libc::SYS_fchmodat as u32, mode_arg2);
        dispatch(SYS_FCHMODAT2, mode_arg2);
    }
    for &nr in arch::CHOWN {
        dispatch(nr, To::Eperm);
    }
    dispatch(libc::SYS_fchown as u32, To::Eperm);
    dispatch(libc::SYS_fchownat as u32, To::Eperm);

    // Layout: head, `allow`, blocks, then the returns.
    let mut all = head;
    all.push(Ins {
        code: BPF_RET_K,
        k: RET_ALLOW,
        jt: To::Next,
        jf: To::Next,
        fill: Fill::None,
    });
    let mut block_at = Vec::new();
    for b in &blocks {
        block_at.push(all.len());
        all.extend(b.iter().copied());
    }
    let allow_at = all.len();
    let eperm_at = allow_at + 1;
    let eacces_at = allow_at + 2;
    let pretend_at = allow_at + 3;
    let ret = |k| Ins {
        code: BPF_RET_K,
        k,
        jt: To::Next,
        jf: To::Next,
        fill: Fill::None,
    };
    all.push(ret(RET_ALLOW));
    all.push(ret(RET_ERRNO | libc::EPERM as u32));
    all.push(ret(RET_ERRNO | libc::EACCES as u32));
    all.push(ret(RET_PRETEND));
    assert!(all.len() <= MAX_LEN, "seccomp program too long");

    let resolve = |from: usize, to: To| -> u8 {
        let target = match to {
            To::Next => from + 1,
            To::Allow => allow_at,
            To::Eperm => eperm_at,
            To::Eacces => eacces_at,
            To::Pretend => pretend_at,
            To::Block(n) => block_at[n],
        };
        u8::try_from(target - from - 1).expect("forward jump within 255")
    };
    let mut program = Program {
        rules,
        filter: Vec::with_capacity(all.len()),
        pid_slots: Vec::new(),
        minus_pid_slots: Vec::new(),
    };
    for (i, ins) in all.iter().enumerate() {
        let jumps = ins.code != BPF_LD_W_ABS && ins.code != BPF_RET_K;
        program.filter.push(libc::sock_filter {
            code: ins.code,
            jt: if jumps { resolve(i, ins.jt) } else { 0 },
            jf: if jumps { resolve(i, ins.jf) } else { 0 },
            k: ins.k,
        });
        match ins.fill {
            Fill::None => {}
            Fill::Pid => program.pid_slots.push(i),
            Fill::MinusPid => program.minus_pid_slots.push(i),
        }
    }
    program
}

impl Program {
    pub fn rules(&self) -> Rules {
        self.rules
    }

    /// The program with `pid` filled in.
    fn filled(&self, pid: i32, out: &mut [libc::sock_filter; MAX_LEN]) -> usize {
        let len = self.filter.len();
        out[..len].copy_from_slice(&self.filter);
        for &i in &self.pid_slots {
            out[i].k = pid as u32;
        }
        for &i in &self.minus_pid_slots {
            out[i].k = pid.wrapping_neg() as u32;
        }
        len
    }
}

/// Installs `program` on the calling process with the caller's pid filled
/// in. Runs in the child between fork and exec, after `PR_SET_NO_NEW_PRIVS`,
/// so it only copies to the stack and makes system calls.
pub fn install(program: &Program) -> io::Result<()> {
    let empty = libc::sock_filter {
        code: 0,
        jt: 0,
        jf: 0,
        k: 0,
    };
    let mut filter = [empty; MAX_LEN];
    let pid = rustix::process::getpid().as_raw_nonzero().get();
    let len = program.filled(pid, &mut filter);
    let prog = libc::sock_fprog {
        len: len as u16,
        filter: filter.as_mut_ptr(),
    };
    // SAFETY: `prog` points to a valid program on this stack frame that
    // outlives the call; the kernel copies it.
    let ret = unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &prog as *const libc::sock_fprog,
        )
    };
    if ret != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PID: i32 = 4242;
    const OTHER: u32 = PID as u32 + 1;
    const EPERM: u32 = RET_ERRNO | libc::EPERM as u32;
    const EACCES: u32 = RET_ERRNO | libc::EACCES as u32;

    const BUILD_ABI4: Rules = Rules {
        limit_signals: true,
        freeze_modes: false,
    };
    const CASE_ABI4: Rules = Rules {
        limit_signals: true,
        freeze_modes: true,
    };

    /// Follows the program for one system call, as the kernel would.
    fn verdict_of(rules: Rules, nr: i64, arch_value: u32, args: [u32; 6]) -> u32 {
        let mut p = [libc::sock_filter {
            code: 0,
            jt: 0,
            jf: 0,
            k: 0,
        }; MAX_LEN];
        program(rules).filled(PID, &mut p);
        let mut acc = 0u32;
        let mut pc = 0usize;
        loop {
            let ins = p[pc];
            match ins.code {
                BPF_LD_W_ABS => {
                    acc = match ins.k {
                        OFFSET_NR => nr as u32,
                        OFFSET_ARCH => arch_value,
                        k if (16..64).contains(&k) && (k - 16) % 8 == 0 => {
                            args[((k - 16) / 8) as usize]
                        }
                        other => panic!("load from {other}"),
                    };
                    pc += 1;
                }
                BPF_RET_K => return ins.k,
                code => {
                    let taken = match code {
                        BPF_JMP_JEQ_K => acc == ins.k,
                        BPF_JMP_JGE_K => acc >= ins.k,
                        BPF_JMP_JSET_K => acc & ins.k != 0,
                        other => panic!("code {other:#x}"),
                    };
                    pc += 1 + usize::from(if taken { ins.jt } else { ins.jf });
                }
            }
        }
    }

    fn call_with(rules: Rules, nr: i64, args: &[u32]) -> u32 {
        let mut all = [0u32; 6];
        all[..args.len()].copy_from_slice(args);
        verdict_of(rules, nr, arch::AUDIT_ARCH, all)
    }

    fn call(nr: i64, args: &[u32]) -> u32 {
        call_with(BUILD_ABI4, nr, args)
    }

    #[test]
    fn every_variant_fits_and_refuses_sockets() {
        for limit_signals in [false, true] {
            for freeze_modes in [false, true] {
                let rules = Rules {
                    limit_signals,
                    freeze_modes,
                };
                assert!(program(rules).filter.len() <= MAX_LEN);
                assert_eq!(program(rules).rules(), rules);
                for family in [
                    libc::AF_UNIX,
                    libc::AF_INET,
                    libc::AF_INET6,
                    libc::AF_PACKET,
                    libc::AF_NETLINK,
                ] {
                    assert_eq!(
                        call_with(rules, libc::SYS_socket, &[family as u32]),
                        EACCES,
                        "{family}"
                    );
                }
                assert_eq!(call_with(rules, libc::SYS_io_uring_setup, &[0]), EPERM);
                for nr in [libc::SYS_read, libc::SYS_write, libc::SYS_socketpair] {
                    assert_eq!(
                        call_with(rules, nr, &[libc::AF_INET as u32]),
                        RET_ALLOW,
                        "{nr}"
                    );
                }
                assert_eq!(verdict_of(rules, 0, 0x4000_0003, [0; 6]), EPERM);
            }
        }
    }

    #[test]
    fn signals_reach_only_the_run_and_its_group() {
        let minus = |p: i32| p.wrapping_neg() as u32;
        assert_eq!(call(libc::SYS_kill, &[0, 15]), RET_ALLOW, "own group");
        assert_eq!(call(libc::SYS_kill, &[PID as u32, 9]), RET_ALLOW, "itself");
        assert_eq!(
            call(libc::SYS_kill, &[minus(PID), 9]),
            RET_ALLOW,
            "its group"
        );
        assert_eq!(call(libc::SYS_kill, &[minus(1), 9]), EPERM, "kill(-1)");
        assert_eq!(call(libc::SYS_kill, &[OTHER, 9]), EPERM);
        assert_eq!(call(libc::SYS_kill, &[minus(7), 9]), EPERM, "another group");
        for nr in [
            libc::SYS_tkill,
            libc::SYS_tgkill,
            libc::SYS_rt_sigqueueinfo,
            libc::SYS_rt_tgsigqueueinfo,
        ] {
            assert_eq!(call(nr, &[PID as u32, 99, 10]), RET_ALLOW, "{nr}");
            assert_eq!(call(nr, &[OTHER, PID as u32, 10]), EPERM, "{nr}");
            assert_eq!(call(nr, &[0, 0, 10]), EPERM, "{nr}");
        }
        assert_eq!(call(libc::SYS_pidfd_send_signal, &[3, 9]), EPERM);
    }

    #[test]
    fn file_owners_that_get_sigio_are_the_run_or_nobody() {
        let fcntl = |cmd: u32, value: u32| call(libc::SYS_fcntl, &[3, cmd, value]);
        assert_eq!(fcntl(F_SETOWN, OTHER), EPERM);
        assert_eq!(fcntl(F_SETOWN, (-7i32) as u32), EPERM, "another group");
        assert_eq!(fcntl(F_SETOWN, PID as u32), RET_ALLOW);
        assert_eq!(fcntl(F_SETOWN, 0), RET_ALLOW);
        assert_eq!(fcntl(F_SETOWN_EX, 0), EPERM);
        // Other commands are untouched.
        for cmd in [libc::F_GETFL, libc::F_SETFL, libc::F_GETFD, libc::F_GETOWN] {
            assert_eq!(fcntl(cmd as u32, OTHER), RET_ALLOW, "{cmd}");
        }
        let ioctl = |request: u32| call(libc::SYS_ioctl, &[3, request, 0]);
        assert_eq!(ioctl(FIOSETOWN), EPERM);
        assert_eq!(ioctl(SIOCSPGRP), EPERM);
        assert_eq!(ioctl(0x5401), RET_ALLOW, "TCGETS");
        assert_eq!(ioctl(0x541b), RET_ALLOW, "FIONREAD");
    }

    #[test]
    fn limits_and_scheduling_stay_with_the_run() {
        assert_eq!(call(libc::SYS_prlimit64, &[0, 7]), RET_ALLOW);
        assert_eq!(call(libc::SYS_prlimit64, &[OTHER, 7]), EPERM);
        assert_eq!(
            call(libc::SYS_setpriority, &[PRIO_PROCESS, 0, 5]),
            RET_ALLOW
        );
        assert_eq!(
            call(libc::SYS_setpriority, &[PRIO_PROCESS, PID as u32, 5]),
            RET_ALLOW
        );
        assert_eq!(call(libc::SYS_setpriority, &[PRIO_PROCESS, 77, 5]), EPERM);
        // PRIO_USER with who 0 means every process of the account.
        assert_eq!(call(libc::SYS_setpriority, &[2, 0, 5]), EPERM);
        assert_eq!(
            call(libc::SYS_ioprio_set, &[IOPRIO_WHO_PROCESS, 0, 7]),
            RET_ALLOW
        );
        assert_eq!(
            call(libc::SYS_ioprio_set, &[IOPRIO_WHO_PROCESS, 77, 7]),
            EPERM
        );
        // IOPRIO_WHO_USER.
        assert_eq!(call(libc::SYS_ioprio_set, &[3, 0, 7]), EPERM);
        for nr in [
            libc::SYS_sched_setscheduler,
            libc::SYS_sched_setparam,
            libc::SYS_sched_setattr,
            libc::SYS_sched_setaffinity,
        ] {
            assert_eq!(call(nr, &[0, 0, 0]), RET_ALLOW, "{nr}");
            assert_eq!(call(nr, &[PID as u32, 0, 0]), RET_ALLOW, "{nr}");
            assert_eq!(call(nr, &[OTHER, 0, 0]), EPERM, "{nr}");
        }
    }

    #[test]
    fn builds_refuse_set_id_bits_and_owner_changes() {
        assert_eq!(call(libc::SYS_fchmod, &[3, 0o755]), RET_ALLOW);
        assert_eq!(call(libc::SYS_fchmod, &[3, 0o4755]), EPERM);
        assert_eq!(call(libc::SYS_fchmodat, &[3, 0, 0o2755]), EPERM);
        assert_eq!(call(libc::SYS_fchmodat, &[3, 0, 0o644]), RET_ALLOW);
        assert_eq!(call(SYS_FCHMODAT2 as i64, &[3, 0, 0o6000, 0]), EPERM);
        assert_eq!(call(libc::SYS_setxattr, &[0, 0, 0]), RET_ALLOW);
        assert_eq!(call(libc::SYS_fchown, &[3, 1000, 1000]), EPERM);
        assert_eq!(call(libc::SYS_fchownat, &[3, 0, 1000, 1000]), EPERM);
        #[cfg(target_arch = "x86_64")]
        {
            assert_eq!(call(libc::SYS_chmod, &[0, 0o775]), RET_ALLOW);
            assert_eq!(call(libc::SYS_chmod, &[0, 0o4775]), EPERM);
            assert_eq!(call(libc::SYS_chown, &[0, 0, 0]), EPERM);
            assert_eq!(call(libc::SYS_lchown, &[0, 0, 0]), EPERM);
        }
    }

    #[test]
    fn case_runs_change_no_mode_or_acl_but_are_told_they_did() {
        let case = |nr: i64, args: &[u32]| call_with(CASE_ABI4, nr, args);
        for mode in [0o755, 0o000, 0o4755, 0o666] {
            assert_eq!(case(libc::SYS_fchmod, &[3, mode]), RET_PRETEND, "{mode:o}");
            assert_eq!(case(libc::SYS_fchmodat, &[3, 0, mode]), RET_PRETEND);
            assert_eq!(case(SYS_FCHMODAT2 as i64, &[3, 0, mode, 0]), RET_PRETEND);
            #[cfg(target_arch = "x86_64")]
            assert_eq!(case(libc::SYS_chmod, &[0, mode]), RET_PRETEND);
        }
        for &nr in XATTR_WRITES {
            assert_eq!(case(nr as i64, &[0, 0, 0]), RET_PRETEND, "{nr}");
        }
        // Reading attributes, owners and signals are as in builds.
        assert_eq!(case(libc::SYS_getxattr, &[0, 0, 0]), RET_ALLOW);
        assert_eq!(case(libc::SYS_fchown, &[3, 1000, 1000]), EPERM);
        assert_eq!(case(libc::SYS_kill, &[1, 9]), EPERM);
        assert_eq!(case(libc::SYS_fcntl, &[3, F_SETOWN, OTHER]), EPERM);
    }

    #[test]
    fn without_signal_rules_only_signals_are_left_to_landlock() {
        let rules = Rules {
            limit_signals: false,
            freeze_modes: false,
        };
        let on = |nr: i64, args: &[u32]| call_with(rules, nr, args);
        assert_eq!(on(libc::SYS_kill, &[1, 9]), RET_ALLOW);
        assert_eq!(on(libc::SYS_tgkill, &[1, 1, 9]), RET_ALLOW);
        assert_eq!(on(libc::SYS_fcntl, &[3, F_SETOWN, 1]), RET_ALLOW);
        assert_eq!(on(libc::SYS_ioctl, &[3, FIOSETOWN, 0]), RET_ALLOW);
        assert_eq!(on(libc::SYS_prlimit64, &[1, 7]), EPERM);
        assert_eq!(on(libc::SYS_sched_setscheduler, &[1, 5, 0]), EPERM);
        assert_eq!(on(libc::SYS_fchown, &[3, 0, 0]), EPERM);
        assert_eq!(on(libc::SYS_fchmod, &[3, 0o4755]), EPERM);
        assert_eq!(on(libc::SYS_socket, &[libc::AF_UNIX as u32]), EACCES);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn x32_calls_are_refused() {
        assert_eq!(
            verdict_of(
                BUILD_ABI4,
                arch::X32_BIT as i64 | 62,
                arch::AUDIT_ARCH,
                [0; 6]
            ),
            EPERM
        );
    }
}
