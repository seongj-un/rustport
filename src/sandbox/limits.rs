//! Resource limits set on a child between fork and exec.

use std::fs;
use std::io;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// Resource limits for one program run. They hold for the program and every
/// process it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest file the program may write (`RLIMIT_FSIZE`); a larger write
    /// ends it with `SIGXFSZ`.
    pub file_size: u64,
    /// Largest data segment and private writable memory of one process
    /// (`RLIMIT_DATA`).
    pub data: u64,
    /// How many more tasks (processes and threads) the user may have than
    /// when the program started. `RLIMIT_NPROC` is checked against every
    /// task of the user, so other programs of the same account count too:
    /// the headroom is large enough that they rarely reach it, and only stops
    /// a runaway fork (`docs/sandbox.md`).
    pub tasks_headroom: u64,
    /// The file mode creation mask the program starts with; `None` keeps
    /// rustport's own. Case runs fix it (issue #71): the permission bits
    /// of what a case makes are compared, and must not depend on the
    /// umask of the account that records or compares.
    pub umask: Option<u32>,
}

/// Tasks a run may add on top of the account's count at its start.
const TASKS_HEADROOM: u64 = 2048;

/// The umask of every case run: what a program makes with mode 0o666 is
/// 0o644, with 0o777 0o755.
pub const CASE_UMASK: u32 = 0o022;

impl Limits {
    /// Case runs: files up to the 64 MiB work folder limit, umask 0o022.
    /// The `node` of a TypeScript original has the region V8 maps for
    /// compiled code inside `data`, not on top as a frontend does: what a
    /// program nobody checked may fill is not raised for it (issue #385,
    /// `docs/sandbox.md`).
    pub const CASE: Limits = Limits {
        file_size: 64 * MIB,
        data: 2 * GIB,
        tasks_headroom: TASKS_HEADROOM,
        umask: Some(CASE_UMASK),
    };
    /// The frontends: one reads the source and prints JSON, so it needs
    /// far less than a build; 1 GiB keeps one conversion from taking the
    /// memory of a small shared server (issue #55). The Go frontend's
    /// `GOMEMLIMIT` is three quarters of `data`, and the heap `node` is
    /// told is half of it (`frontend::node_memory_flags`, issue #364).
    ///
    /// A `node` frontend runs with more `data` than this
    /// (`frontend::node_limits`: 512 MiB more on x86-64, 256 MiB on arm64,
    /// nothing elsewhere). The addition is the region V8 maps for compiled
    /// code when `node` starts (`CodeRange::InitReservation` in V8's
    /// `src/heap/code-range.cc`, its size `kMaximalCodeRangeSize` in
    /// `src/common/globals.h`): addresses V8 reserves and does not touch
    /// until it compiles into them, and `RLIMIT_DATA` counts them all the
    /// same. On CI (x86-64, Node 24.24.0) `node` had 602 MiB of data
    /// before it read a source, 511 MiB of it that region, and reading
    /// the largest input of the tests it took 1018 MiB at most while 471
    /// MiB were resident. What `node` can fill is still this 1 GiB. That
    /// holds from Node 24 (V8 13.6) on, the oldest version the frontends
    /// run on (`frontend::NODE_CODE_RANGE`).
    pub const FRONTEND: Limits = Limits {
        file_size: 64 * MIB,
        data: GIB,
        tasks_headroom: TASKS_HEADROOM,
        umask: None,
    };
    /// Builds (an original's build command, cargo): build outputs are larger.
    pub const BUILD: Limits = Limits {
        file_size: GIB,
        data: 2 * GIB,
        tasks_headroom: TASKS_HEADROOM,
        umask: None,
    };

    /// The limits as `setrlimit` values, never above the current hard limits
    /// (raising a hard limit needs privileges). Core dumps are off.
    pub fn prepare(&self) -> io::Result<Prepared> {
        let tasks = user_tasks()?.saturating_add(self.tasks_headroom);
        let wanted = [
            (libc::RLIMIT_FSIZE, self.file_size),
            (libc::RLIMIT_DATA, self.data),
            (libc::RLIMIT_NPROC, tasks),
            (libc::RLIMIT_CORE, 0),
        ];
        let mut values = [(
            0,
            libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            },
        ); 4];
        for (slot, (resource, value)) in values.iter_mut().zip(wanted) {
            let mut current = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            // SAFETY: `current` is a valid rlimit for the kernel to fill.
            if unsafe { libc::getrlimit(resource, &mut current) } != 0 {
                return Err(io::Error::last_os_error());
            }
            let value = value.min(current.rlim_max);
            *slot = (
                resource,
                libc::rlimit {
                    rlim_cur: value,
                    rlim_max: value,
                },
            );
        }
        Ok(Prepared {
            values,
            umask: self.umask,
        })
    }
}

/// Limits ready to set in a child.
#[derive(Clone, Copy)]
pub struct Prepared {
    values: [(libc::__rlimit_resource_t, libc::rlimit); 4],
    umask: Option<u32>,
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut list = f.debug_list();
        for (resource, value) in &self.values {
            list.entry(&(resource, value.rlim_cur));
        }
        list.finish()
    }
}

impl Prepared {
    /// Sets the limits on the calling process. Runs in the child between fork
    /// and exec, so it only makes system calls.
    pub fn apply(&self) -> io::Result<()> {
        for (resource, value) in &self.values {
            // SAFETY: `value` is a valid rlimit.
            if unsafe { libc::setrlimit(*resource, value) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        if let Some(mask) = self.umask {
            // SAFETY: umask only sets the calling process's mask; it
            // cannot fail.
            unsafe { libc::umask(mask as libc::mode_t) };
        }
        Ok(())
    }
}

/// Tasks (threads of every process) whose real user is this process's real
/// user, from `/proc/<pid>/status`.
fn user_tasks() -> io::Result<u64> {
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() }.to_string();
    let mut total = 0u64;
    for entry in fs::read_dir("/proc")?.flatten() {
        let name = entry.file_name();
        if !name
            .to_str()
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let Ok(status) = fs::read_to_string(entry.path().join("status")) else {
            continue;
        };
        let mut real_uid = None;
        let mut threads = None;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                real_uid = rest.split_whitespace().next();
            } else if let Some(rest) = line.strip_prefix("Threads:") {
                threads = rest.trim().parse::<u64>().ok();
            }
        }
        if real_uid == Some(uid.as_str()) {
            total += threads.unwrap_or(1);
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_limits_cap_at_the_hard_limits_and_count_own_tasks() {
        let tasks = user_tasks().unwrap();
        // This test thread's process alone has at least one task.
        assert!(tasks >= 1);
        let prepared = Limits::CASE.prepare().unwrap();
        let get = |resource| {
            prepared
                .values
                .iter()
                .find(|(r, _)| *r == resource)
                .unwrap()
                .1
                .rlim_cur
        };
        assert!(get(libc::RLIMIT_FSIZE) <= 64 * MIB);
        assert!(get(libc::RLIMIT_DATA) <= 2 * GIB);
        assert_eq!(get(libc::RLIMIT_CORE), 0);
        let mut hard = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `hard` is a valid rlimit for the kernel to fill.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NPROC, &mut hard) }, 0);
        let nproc = get(libc::RLIMIT_NPROC);
        assert!(
            nproc == hard.rlim_max || nproc >= tasks + Limits::CASE.tasks_headroom / 2,
            "{nproc} for {tasks} tasks"
        );
    }
}
