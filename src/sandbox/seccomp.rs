//! A seccomp filter that refuses new sockets other than netlink, and
//! io_uring (whose socket operation would bypass the filter).
//!
//! Landlock on older kernels (6.8 has ABI 4) leaves UDP and unix sockets
//! open. A unix socket reaches the user's systemd and D-Bus session, an SSH
//! or GPG agent or a browser control socket, any of which can run commands
//! outside the sandbox; UDP can carry data out. Programs under conversion are
//! command-line programs that need no sockets, so `socket(2)` is refused for
//! every family but `AF_NETLINK`. `socketpair(2)` stays allowed: it cannot
//! reach anything outside.

use std::io;

/// `BPF_LD | BPF_W | BPF_ABS`
const BPF_LD_W_ABS: u16 = 0x20;
/// `BPF_JMP | BPF_JEQ | BPF_K`
const BPF_JMP_JEQ_K: u16 = 0x15;
/// `BPF_JMP | BPF_JGE | BPF_K`
#[cfg(target_arch = "x86_64")]
const BPF_JMP_JGE_K: u16 = 0x35;
/// `BPF_RET | BPF_K`
const BPF_RET_K: u16 = 0x06;

const RET_ALLOW: u32 = 0x7fff_0000;
const RET_ERRNO: u32 = 0x0005_0000;

/// Offsets in `struct seccomp_data`.
const OFFSET_NR: u32 = 0;
const OFFSET_ARCH: u32 = 4;
/// The low 32 bits of the first argument (little endian).
const OFFSET_ARG0_LOW: u32 = 16;

#[cfg(target_arch = "x86_64")]
mod arch {
    pub const AUDIT_ARCH: u32 = 0xc000_003e;
    pub const NR_SOCKET: u32 = 41;
    pub const NR_IO_URING_SETUP: u32 = 425;
    /// System calls of the x32 ABI carry this bit.
    pub const X32_BIT: u32 = 0x4000_0000;
}

#[cfg(target_arch = "aarch64")]
mod arch {
    pub const AUDIT_ARCH: u32 = 0xc000_00b7;
    pub const NR_SOCKET: u32 = 198;
    pub const NR_IO_URING_SETUP: u32 = 425;
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("rustport's seccomp filter supports x86_64 and aarch64 only");

fn stmt(code: u16, k: u32) -> libc::sock_filter {
    libc::sock_filter {
        code,
        jt: 0,
        jf: 0,
        k,
    }
}

fn jump(code: u16, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter { code, jt, jf, k }
}

/// The filter program. Jumps count instructions to skip.
pub fn program() -> Vec<libc::sock_filter> {
    let eacces = RET_ERRNO | libc::EACCES as u32;
    let eperm = RET_ERRNO | libc::EPERM as u32;
    let mut p = vec![
        stmt(BPF_LD_W_ABS, OFFSET_ARCH),
        // Another ABI (32-bit calls on x86_64) goes to the last instruction.
        jump(BPF_JMP_JEQ_K, arch::AUDIT_ARCH, 0, 0),
        stmt(BPF_LD_W_ABS, OFFSET_NR),
    ];
    #[cfg(target_arch = "x86_64")]
    p.push(jump(BPF_JMP_JGE_K, arch::X32_BIT, 0, 0));
    let socket_at = p.len();
    p.push(jump(BPF_JMP_JEQ_K, arch::NR_SOCKET, 0, 0));
    let uring_at = p.len();
    p.push(jump(BPF_JMP_JEQ_K, arch::NR_IO_URING_SETUP, 0, 0));
    p.push(stmt(BPF_RET_K, RET_ALLOW));
    let check_family = p.len();
    p.push(stmt(BPF_LD_W_ABS, OFFSET_ARG0_LOW));
    p.push(jump(BPF_JMP_JEQ_K, libc::AF_NETLINK as u32, 0, 1));
    p.push(stmt(BPF_RET_K, RET_ALLOW));
    p.push(stmt(BPF_RET_K, eacces));
    let deny = p.len();
    p.push(stmt(BPF_RET_K, eperm));

    let skip = |from: usize, to: usize| u8::try_from(to - from - 1).expect("short filter");
    p[1].jf = skip(1, deny);
    #[cfg(target_arch = "x86_64")]
    {
        p[3].jt = skip(3, deny);
    }
    p[socket_at].jt = skip(socket_at, check_family);
    p[uring_at].jt = skip(uring_at, deny);
    p
}

/// Installs `filter` on the calling process. Runs in the child between fork
/// and exec, after `PR_SET_NO_NEW_PRIVS`, so it only makes system calls.
pub fn install(filter: &[libc::sock_filter]) -> io::Result<()> {
    let prog = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_ptr() as *mut libc::sock_filter,
    };
    // SAFETY: `prog` points to a valid program that outlives the call; the
    // kernel copies it.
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

    /// Follows the program for one system call, as the kernel would.
    fn verdict(nr: u32, arch_value: u32, arg0: u32) -> u32 {
        let p = program();
        let mut acc = 0u32;
        let mut pc = 0usize;
        loop {
            let ins = p[pc];
            match ins.code {
                BPF_LD_W_ABS => {
                    acc = match ins.k {
                        OFFSET_NR => nr,
                        OFFSET_ARCH => arch_value,
                        OFFSET_ARG0_LOW => arg0,
                        other => panic!("load from {other}"),
                    };
                    pc += 1;
                }
                BPF_RET_K => return ins.k,
                code => {
                    let taken = if code == BPF_JMP_JEQ_K {
                        acc == ins.k
                    } else {
                        acc >= ins.k
                    };
                    pc += 1 + usize::from(if taken { ins.jt } else { ins.jf });
                }
            }
        }
    }

    #[test]
    fn sockets_other_than_netlink_are_refused() {
        let a = arch::AUDIT_ARCH;
        let eacces = RET_ERRNO | libc::EACCES as u32;
        for family in [
            libc::AF_UNIX,
            libc::AF_INET,
            libc::AF_INET6,
            libc::AF_PACKET,
        ] {
            assert_eq!(
                verdict(arch::NR_SOCKET, a, family as u32),
                eacces,
                "{family}"
            );
        }
        assert_eq!(
            verdict(arch::NR_SOCKET, a, libc::AF_NETLINK as u32),
            RET_ALLOW
        );
        assert_eq!(
            verdict(arch::NR_IO_URING_SETUP, a, 0),
            RET_ERRNO | libc::EPERM as u32
        );
        // read, write, socketpair: allowed
        for nr in [0, 1, 53, 63, 64, 199] {
            assert_eq!(verdict(nr, a, libc::AF_INET as u32), RET_ALLOW, "{nr}");
        }
        assert_eq!(verdict(0, 0x4000_0003, 0), RET_ERRNO | libc::EPERM as u32);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn x32_calls_are_refused() {
        assert_eq!(
            verdict(
                arch::X32_BIT | 41,
                arch::AUDIT_ARCH,
                libc::AF_NETLINK as u32
            ),
            RET_ERRNO | libc::EPERM as u32
        );
    }
}
