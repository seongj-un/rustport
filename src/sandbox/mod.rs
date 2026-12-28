//! Confinement of the programs rustport builds and runs (`docs/sandbox.md`):
//! Landlock rules on files and TCP, a seccomp filter against new sockets,
//! signals and resource-limit changes aimed at other processes, ownership
//! changes and set-id bits, and resource limits. The parent builds
//! everything; the child only makes system calls between fork and exec.

mod landlock;
mod limits;
mod seccomp;

pub use seccomp::Rules;

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io;
use std::os::fd::RawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub use limits::{Limits, Prepared as PreparedLimits};

/// The lowest Landlock ABI rustport confines with. ABI 3 adds `TRUNCATE`;
/// below it a confined program could still truncate any file it can name.
pub const MIN_ABI: u32 = 3;

/// What this kernel offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Support {
    Landlock { abi: u32 },
    Missing(String),
}

/// Probes Landlock once per process.
pub fn support() -> &'static Support {
    static SUPPORT: OnceLock<Support> = OnceLock::new();
    SUPPORT.get_or_init(|| match landlock::abi() {
        Ok(abi) if abi >= MIN_ABI => Support::Landlock { abi },
        Ok(abi) => Support::Missing(format!(
            "Landlock ABI {abi}은 너무 낮습니다({MIN_ABI} 이상 필요, Linux 6.2 이상)"
        )),
        Err(e) if e.raw_os_error() == Some(libc::ENOSYS) => {
            Support::Missing("커널에 Landlock이 없습니다".to_string())
        }
        Err(e) if e.raw_os_error() == Some(libc::EOPNOTSUPP) => {
            Support::Missing("Landlock이 꺼져 있습니다(부팅 옵션 lsm=에 landlock 필요)".to_string())
        }
        Err(e) => Support::Missing(format!("Landlock을 확인하지 못했습니다: {e}")),
    })
}

/// How one `record` or `compare` runs programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolation {
    /// Landlock with this ABI, the seccomp filter and resource limits.
    Confined { abi: u32 },
    /// Resource limits only.
    Off,
}

impl fmt::Display for Isolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Isolation::Confined { abi } => write!(
                f,
                "Landlock ABI {abi}{}, seccomp({}다른 프로세스의 상한과 스케줄, 권한 변경), 자원 상한",
                if *abi >= SIGNAL_SCOPE_ABI {
                    "(파일, TCP, 신호)"
                } else if *abi >= 4 {
                    "(파일, TCP)"
                } else {
                    "(파일)"
                },
                if *abi >= SIGNAL_SCOPE_ABI {
                    "소켓, "
                } else {
                    "소켓, 밖으로 보내는 신호, "
                }
            ),
            Isolation::Off => f.write_str("없음(자원 상한만)"),
        }
    }
}

const READ: u64 = landlock::READ_FILE | landlock::READ_DIR;
const READ_EXEC: u64 = READ | landlock::EXECUTE;
const DEVICE: u64 =
    landlock::READ_FILE | landlock::WRITE_FILE | landlock::TRUNCATE | landlock::IOCTL_DEV;

/// System folders every program may read and run from.
const SYSTEM_READ_EXEC: &[&str] = &[
    "/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32",
];
/// System files and folders every program may read. Of `/proc` only global,
/// non-process entries: `/proc/<pid>/environ` of the user's other processes
/// holds their secrets.
const SYSTEM_READ: &[&str] = &[
    "/etc",
    "/sys",
    "/dev/random",
    "/dev/urandom",
    "/proc/cpuinfo",
    "/proc/filesystems",
    "/proc/loadavg",
    "/proc/meminfo",
    "/proc/stat",
    "/proc/sys/kernel",
    "/proc/sys/vm",
    "/proc/uptime",
    "/proc/version",
];
const DEVICES: &[&str] = &["/dev/null", "/dev/zero", "/dev/full"];

/// The paths a confined program may use. Every other file is out of reach.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    rules: Vec<(PathBuf, u64)>,
}

impl Policy {
    /// System folders, the usual device files, and every folder on `path_var`
    /// (the child's `PATH`).
    pub fn base(path_var: Option<&OsStr>) -> Policy {
        let mut policy = Policy::default();
        for dir in SYSTEM_READ_EXEC {
            policy.rules.push((PathBuf::from(dir), READ_EXEC));
        }
        for dir in SYSTEM_READ {
            policy.rules.push((PathBuf::from(dir), READ));
        }
        for dev in DEVICES {
            policy.rules.push((PathBuf::from(dev), DEVICE));
        }
        let home = real_home();
        for dir in path_dirs(path_var) {
            // A `PATH` entry that is a link to the home folder or to
            // `~/.ssh` must be judged by where it points.
            if let Some(real) = real_dir(&dir)
                && !too_broad(&real, home.as_deref())
            {
                policy.rules.push((real, READ_EXEC));
            }
        }
        policy
    }

    pub fn read(&mut self, path: &Path) -> &mut Policy {
        self.rules.push((path.to_path_buf(), READ));
        self
    }

    pub fn read_exec(&mut self, path: &Path) -> &mut Policy {
        self.rules.push((path.to_path_buf(), READ_EXEC));
        self
    }

    pub fn write(&mut self, path: &Path) -> &mut Policy {
        self.rules.push((path.to_path_buf(), landlock::ALL_FS));
        self
    }

    /// A program named as in a command (`python3`, `cc`, an absolute path)
    /// and the installation it belongs to: the program file, and the folder
    /// above its `bin/` both as found on `path_var` and with links resolved
    /// (an interpreter reads its library there; a virtualenv's `pyvenv.cfg`
    /// sits above the link). Folders that would open too much ([`too_broad`]:
    /// `/`, the home folder and its parents, `~/.ssh`, `~/.config` and the
    /// like) are left out, judged with links resolved.
    pub fn program(&mut self, path_var: Option<&OsStr>, program: &OsStr) -> &mut Policy {
        let Some(found) = find_program(path_var, program) else {
            return self;
        };
        let home = real_home();
        let mut paths = vec![found.clone()];
        if let Ok(real) = found.canonicalize() {
            paths.push(real);
        }
        for path in paths {
            // The program file itself: what the command runs.
            self.rules.push((path.clone(), READ_EXEC));
            let Some(dir) = path.parent() else { continue };
            let prefix = match dir.file_name().and_then(OsStr::to_str) {
                Some("bin" | "sbin") => dir.parent().unwrap_or(dir),
                _ => dir,
            };
            for candidate in [prefix, dir] {
                if let Some(real) = real_dir(candidate)
                    && !too_broad(&real, home.as_deref())
                {
                    self.rules.push((real, READ_EXEC));
                    break;
                }
            }
        }
        self
    }

    /// What `cargo build --offline` needs from the Rust installation: the
    /// rustup toolchains, the cargo and rustup programs, downloaded crate
    /// sources and the user's cargo settings (read only). Credentials in
    /// `CARGO_HOME` stay out of reach.
    pub fn toolchain(&mut self, cargo_home: &Path, rustup_home: &Path) -> &mut Policy {
        self.rules.push((rustup_home.to_path_buf(), READ_EXEC));
        self.rules.push((cargo_home.join("bin"), READ_EXEC));
        for name in ["registry", "git", "config.toml", "config"] {
            self.rules.push((cargo_home.join(name), READ));
        }
        if let Some(home) = home() {
            // cargo also reads ~/.cargo/config.toml as a parent folder's
            // settings when the working folder is under the home folder.
            for name in ["config.toml", "config"] {
                self.rules.push((home.join(".cargo").join(name), READ));
            }
        }
        self
    }

    /// Builds the Landlock ruleset for `abi` and picks the seccomp filter
    /// for `abi` and `stage`. Paths that do not exist are skipped. A lower
    /// `abi` than the kernel offers is allowed: tests use it to run the
    /// older kernels' rules anywhere.
    pub fn confine(&self, abi: u32, stage: Stage) -> io::Result<Confinement> {
        let ruleset = landlock::Ruleset::new(abi)?;
        for (path, access) in &self.rules {
            ruleset.allow(path, *access).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("격리 규칙을 만들지 못했습니다: {}: {e}", path.display()),
                )
            })?;
        }
        Ok(Confinement {
            ruleset,
            seccomp: seccomp_program(rules_for(abi, stage)),
        })
    }

    #[cfg(test)]
    fn paths(&self) -> Vec<&Path> {
        self.rules.iter().map(|(p, _)| p.as_path()).collect()
    }
}

/// From this Landlock ABI on, Landlock keeps signals inside the sandbox and
/// the seccomp filter leaves signals alone.
pub const SIGNAL_SCOPE_ABI: u32 = 6;

/// What a confined program is doing; the seccomp filter differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// An original's build command, cargo, a frontend: the linker must be
    /// able to make its output executable, so only setuid and setgid bits
    /// are refused.
    Build,
    /// A case of the original or of the Rust binary: mode and ACL changes
    /// succeed without doing anything.
    Case,
}

/// The seccomp variant for a Landlock `abi` and a `stage`.
pub fn rules_for(abi: u32, stage: Stage) -> seccomp::Rules {
    seccomp::Rules {
        limit_signals: abi < SIGNAL_SCOPE_ABI,
        freeze_modes: stage == Stage::Case,
    }
}

fn seccomp_program(rules: seccomp::Rules) -> &'static seccomp::Program {
    static PROGRAMS: [OnceLock<seccomp::Program>; 4] = [const { OnceLock::new() }; 4];
    let slot = usize::from(rules.limit_signals) * 2 + usize::from(rules.freeze_modes);
    PROGRAMS[slot].get_or_init(|| seccomp::program(rules))
}

/// A ready Landlock ruleset and seccomp filter for one child.
pub struct Confinement {
    ruleset: landlock::Ruleset,
    seccomp: &'static seccomp::Program,
}

impl fmt::Debug for Confinement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Confinement")
            .field("ruleset", &self.ruleset)
            .finish_non_exhaustive()
    }
}

impl Confinement {
    /// The seccomp variant this confinement installs.
    pub fn rules(&self) -> seccomp::Rules {
        self.seccomp.rules()
    }

    /// Restricts the calling process: no new privileges, the Landlock
    /// ruleset, then the seccomp filter with the process's own pid filled
    /// in. Runs in the child between fork and exec, so it only copies to the
    /// stack and makes system calls.
    pub fn enter(&self) -> io::Result<()> {
        let fd: RawFd = self.ruleset.raw_fd();
        landlock::restrict_self(fd)?;
        seccomp::install(self.seccomp)
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
}

/// Folders under the home folder that hold secrets or settings. A program
/// rule never opens them or anything below them.
const SECRET_HOMES: &[&str] = &[".ssh", ".gnupg", ".claude", ".config"];

/// Folders under the home folder that hold secrets next to tools
/// (`~/.hermes/.env` beside `~/.hermes/tools/node-*/`). A program rule never
/// opens the folder itself; a tool folder below it is fine.
const SHARED_HOMES: &[&str] = &[".local", ".cargo", ".hermes"];

/// The folder with every link resolved, as Landlock will see it: a rule on
/// a link opens the folder it points to. `None` when it does not exist.
fn real_dir(dir: &Path) -> Option<PathBuf> {
    dir.is_absolute().then(|| dir.canonicalize().ok()).flatten()
}

/// The home folder with links resolved, to compare with [`real_dir`]s.
fn real_home() -> Option<PathBuf> {
    home().map(|h| h.canonicalize().unwrap_or(h))
}

/// Folders a program-based rule must not open: the root, the home folder
/// and its parents, secret folders under the home folder with everything
/// below them, and shared tool homes. `dir` and `home` must have their links
/// resolved already ([`real_dir`], [`real_home`]).
fn too_broad(dir: &Path, home: Option<&Path>) -> bool {
    if dir == Path::new("/") || !dir.is_absolute() {
        return true;
    }
    let Some(home) = home else { return false };
    if home.starts_with(dir) {
        return true;
    }
    if SECRET_HOMES
        .iter()
        .any(|secret| dir.starts_with(home.join(secret)))
    {
        return true;
    }
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .and_then(|p| real_dir(&p));
    SHARED_HOMES
        .iter()
        .map(|shared| Some(home.join(shared)))
        .chain([cargo_home])
        .flatten()
        .any(|shared| shared == dir)
}

fn path_dirs(path_var: Option<&OsStr>) -> Vec<PathBuf> {
    path_var
        .map(|p| {
            std::env::split_paths(p)
                .filter(|d| d.is_absolute())
                .collect()
        })
        .unwrap_or_default()
}

/// Where a command's program is: a path with a `/` as given, else the first
/// executable file of that name on `path_var`.
pub fn find_program(path_var: Option<&OsStr>, program: &OsStr) -> Option<PathBuf> {
    let as_path = Path::new(program);
    if program.as_encoded_bytes().contains(&b'/') {
        return std::path::absolute(as_path).ok();
    }
    path_dirs(path_var)
        .into_iter()
        .map(|dir| dir.join(program))
        .find(|candidate| {
            std::fs::metadata(candidate)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// `CARGO_HOME` and `RUSTUP_HOME` as cargo and rustup find them.
pub fn rust_homes() -> (Option<PathBuf>, Option<PathBuf>) {
    let from_env = |name: &str, default: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home().map(|h| h.join(default)))
    };
    (
        from_env("CARGO_HOME", ".cargo"),
        from_env("RUSTUP_HOME", ".rustup"),
    )
}

/// The value of `PATH` children get.
pub fn host_path() -> OsString {
    std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_who_scopes_signals() {
        let line = |abi| Isolation::Confined { abi }.to_string();
        assert_eq!(
            line(4),
            "Landlock ABI 4(파일, TCP), seccomp(소켓, 밖으로 보내는 신호, 다른 프로세스의 상한과 스케줄, 권한 변경), 자원 상한"
        );
        assert_eq!(
            line(8),
            "Landlock ABI 8(파일, TCP, 신호), seccomp(소켓, 다른 프로세스의 상한과 스케줄, 권한 변경), 자원 상한"
        );
    }

    #[test]
    fn the_filter_follows_the_abi_and_the_stage() {
        use seccomp::Rules;
        let rules = |limit_signals, freeze_modes| Rules {
            limit_signals,
            freeze_modes,
        };
        assert_eq!(rules_for(3, Stage::Build), rules(true, false));
        assert_eq!(rules_for(4, Stage::Build), rules(true, false));
        assert_eq!(rules_for(5, Stage::Case), rules(true, true));
        assert_eq!(
            rules_for(SIGNAL_SCOPE_ABI, Stage::Build),
            rules(false, false)
        );
        assert_eq!(rules_for(8, Stage::Case), rules(false, true));
        // And a real confinement carries what it was built for: ABI 4 rules
        // load on any kernel with Landlock ABI 4 or later.
        let Support::Landlock { abi } = support() else {
            panic!("Landlock is required for these tests")
        };
        let low = (*abi).min(4);
        for stage in [Stage::Build, Stage::Case] {
            let confined = Policy::default().confine(low, stage).unwrap();
            assert_eq!(confined.rules(), rules_for(low, stage));
            assert!(confined.rules().limit_signals);
        }
    }

    #[test]
    fn program_grants_the_installation_but_not_the_home_folder() {
        let home = home().unwrap();
        let tools = tempfile::tempdir().unwrap();
        let bin = tools.path().join("tool-1.0/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("toolx");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path_var = OsString::from(format!("/nonexistent:{}", bin.display()));
        let mut policy = Policy::default();
        policy.program(Some(&path_var), OsStr::new("toolx"));
        let real_prefix = tools.path().join("tool-1.0").canonicalize().unwrap();
        assert!(
            policy.paths().contains(&real_prefix.as_path()),
            "{:?}",
            policy.paths()
        );
        assert!(policy.paths().contains(&exe.as_path()));

        assert!(too_broad(Path::new("/"), Some(&home)));
        assert!(too_broad(&home, Some(&home)));
        assert!(too_broad(home.parent().unwrap(), Some(&home)));
        assert!(too_broad(&home.join(".local"), Some(&home)));
        assert!(!too_broad(&home.join(".local/share/tool"), Some(&home)));
        assert!(!too_broad(Path::new("/usr"), Some(&home)));
        for secret in [".ssh", ".gnupg", ".claude", ".config"] {
            assert!(too_broad(&home.join(secret), Some(&home)), "{secret}");
            assert!(
                too_broad(&home.join(secret).join("x/bin"), Some(&home)),
                "{secret}"
            );
        }
        assert!(too_broad(&home.join(".hermes"), Some(&home)));
        assert!(!too_broad(
            &home.join(".hermes/tools/node/bin"),
            Some(&home)
        ));
    }

    #[test]
    fn path_folders_are_judged_where_their_links_point() {
        let home = real_home().unwrap();
        let links = tempfile::tempdir().unwrap();
        let to_home = links.path().join("to-home");
        std::os::unix::fs::symlink(&home, &to_home).unwrap();
        let tools = links.path().join("tool-2.0/bin");
        std::fs::create_dir_all(&tools).unwrap();
        let exe = tools.join("tooly");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let to_tools = links.path().join("to-tools");
        std::os::unix::fs::symlink(&tools, &to_tools).unwrap();
        let path_var = OsString::from(format!("{}:{}", to_home.display(), to_tools.display()));

        let policy = Policy::base(Some(&path_var));
        let paths = policy.paths();
        assert!(!paths.contains(&to_home.as_path()), "{paths:?}");
        assert!(!paths.contains(&home.as_path()), "{paths:?}");
        let real_tools = tools.canonicalize().unwrap();
        assert!(paths.contains(&real_tools.as_path()), "{paths:?}");
        assert!(!paths.contains(&to_tools.as_path()), "{paths:?}");

        // A program found through the link: its folder rules name the real
        // folders, and the link's parent (the folder holding the links,
        // `links/`) is never opened.
        let mut policy = Policy::default();
        policy.program(Some(&path_var), OsStr::new("tooly"));
        let paths = policy.paths();
        let real_prefix = links.path().join("tool-2.0").canonicalize().unwrap();
        assert!(paths.contains(&real_prefix.as_path()), "{paths:?}");
        let real_links = links.path().canonicalize().unwrap();
        assert!(!paths.contains(&real_links.as_path()), "{paths:?}");
        assert!(!paths.contains(&links.path()), "{paths:?}");
        assert!(!paths.contains(&to_tools.as_path()), "{paths:?}");
    }

    #[test]
    fn base_policy_keeps_process_folders_out() {
        let policy = Policy::base(Some(OsStr::new("/usr/bin:relative/bin")));
        let paths = policy.paths();
        assert!(paths.contains(&Path::new("/usr/bin")));
        assert!(!paths.contains(&Path::new("relative/bin")));
        assert!(!paths.iter().any(|p| *p == Path::new("/proc")));
        assert!(!paths.iter().any(|p| p.starts_with("/proc/self")));
        assert!(!paths.iter().any(|p| p.starts_with("/tmp")));
    }
}
