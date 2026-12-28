//! Issue #71: the caps on the permission bits a converted program may give
//! the files and folders it makes, from the frontend's records.
//!
//! Each record ([`ir::FileMode`]) carries `bound`, every bit its call can
//! give in the original. A kind's cap is the union of its records' bounds:
//! files (`writeFileSync`, `appendFileSync`, `os.WriteFile`, `os.OpenFile`,
//! `os.Create`) and folders (`mkdirSync`, `os.Mkdir`, `os.MkdirAll`,
//! `Path.mkdir`, `os.makedirs`). A record without a bound (a value the frontend could not
//! follow to constants) leaves its kind without a cap; a kind the original
//! never makes is capped at no bits. `main` hands the caps to the runtime
//! before anything else runs ([`super::Skeleton::main_rs`]), and the
//! runtime's `rt_` functions refuse a mode past them right before the
//! system call. This replaces checking how the answer writes its mode
//! argument (names, operators, chains): whatever the answer computes, the
//! system never gets a bit the original could not give.

use crate::ir::{self, Item, Program};
use crate::text::escape_controls;

/// The most permission bits the converted program may give a file and a
/// folder it makes; `None`: no cap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModeCaps {
    pub file: Option<u32>,
    pub folder: Option<u32>,
}

/// One kind's cap while the records are read.
#[derive(Clone, Copy)]
enum Cap {
    Bits(u32),
    Unbounded,
}

impl Cap {
    fn add(self, bound: Option<u64>) -> Cap {
        match (self, bound.and_then(|b| u32::try_from(b).ok())) {
            (Cap::Bits(bits), Some(more)) => Cap::Bits(bits | more),
            _ => Cap::Unbounded,
        }
    }

    fn get(self) -> Option<u32> {
        match self {
            Cap::Bits(bits) => Some(bits),
            Cap::Unbounded => None,
        }
    }
}

/// Whether the call (`mkdirSync`, `os.MkdirAll`, `Path.mkdir`,
/// `os.makedirs` ..) makes a folder rather than a file. The frontend says so
/// where the name does not (Java: `Files.createDirectory`).
fn makes_folder(record: &ir::FileMode) -> bool {
    let call = record.call.to_ascii_lowercase();
    record.folder || call.contains("mkdir") || call.contains("makedirs")
}

/// Every file-making record of `program`.
fn records(program: &Program) -> Vec<&ir::FileMode> {
    let mut out: Vec<&ir::FileMode> = Vec::new();
    for module in &program.modules {
        out.extend(&module.file_modes);
        for item in &module.items {
            match item {
                Item::Function(f) => out.extend(&f.file_modes),
                Item::Const(c) => out.extend(&c.file_modes),
                Item::Class(c) => {
                    if let Some(f) = &c.constructor {
                        out.extend(&f.file_modes);
                    }
                    for m in &c.methods {
                        out.extend(&m.function.file_modes);
                    }
                }
                Item::TypeAlias(t) => {
                    for m in &t.methods {
                        out.extend(&m.function.file_modes);
                    }
                }
                Item::Interface(i) => {
                    for m in &i.methods {
                        out.extend(&m.function.file_modes);
                    }
                }
                Item::Enum(_) => {}
            }
            // Java: what runs for the class and for each of its objects.
            if let Some(jvm) = item.jvm() {
                for f in &jvm.constructors {
                    out.extend(&f.file_modes);
                }
                for step in jvm.static_init.iter().chain(&jvm.instance_init) {
                    out.extend(&step.file_modes);
                }
            }
        }
    }
    out
}

/// Go's `syscallMode` on a frontend bound (issue #79): the Unix bits the
/// system gets, so that caps are Unix bits in every language. Go's
/// `os.ModeSetuid`, `os.ModeSetgid` and `os.ModeSticky` (1<<23, 1<<22,
/// 1<<20) become 0o4000, 0o2000 and 0o1000; Go's other high bits and a
/// Unix 0o1000 written as a number reach the system as nothing.
fn go_system_bits(bound: u64) -> u64 {
    let mut bits = bound & 0o777;
    for (go_bit, unix_bit) in [(1u64 << 23, 0o4000), (1 << 22, 0o2000), (1 << 20, 0o1000)] {
        if bound & go_bit != 0 {
            bits |= unix_bit;
        }
    }
    bits
}

/// The caps of `program`'s writes, as Unix bits: the safety net compares
/// them with recorded modes, and every runtime checks the bits the system
/// would get.
pub fn mode_caps(program: &Program) -> ModeCaps {
    let go = program.lang == "go";
    let (mut file, mut folder) = (Cap::Bits(0), Cap::Bits(0));
    for record in records(program) {
        let bound = if go {
            record.bound.map(go_system_bits)
        } else {
            record.bound
        };
        if makes_folder(record) {
            folder = folder.add(bound);
        } else {
            file = file.add(bound);
        }
    }
    ModeCaps {
        file: file.get(),
        folder: folder.get(),
    }
}

/// The bits of a recorded mode the safety net compares with the caps
/// (review of PR #74): the permission bits and sticky, which the program's
/// request alone decides when the case runs with umask 0. Setuid and
/// setgid are left out: Linux gives a folder made in a setgid folder
/// setgid whatever the request (a setgid cache folder would otherwise
/// lift every folder cap), and may clear setgid on a file.
pub const REQUESTABLE_BITS: u32 = 0o1777;

/// Issue #72: clears the cap of each kind a recorded mode passes
/// ([`super::Skeleton::widen_mode_caps`]), with one note per kind
/// cleared: `made` is `(case, path, bits)`, a folder's path ending in `/`,
/// the bits the original asked for (`expected/requested_modes.json`).
pub(super) fn widen(caps: &mut ModeCaps, made: &[&(String, String, u32)]) -> Vec<String> {
    let mut notes = Vec::new();
    for (case, path, bits) in made.iter().copied() {
        let bits = *bits & REQUESTABLE_BITS;
        let (cap, kind) = if path.ends_with('/') {
            (&mut caps.folder, "폴더")
        } else {
            (&mut caps.file, "파일")
        };
        if let Some(c) = *cap
            && bits & !c != 0
        {
            notes.push(format!(
                "케이스 {}에서 원본이 {}에 요청한 권한 {bits:04o}가 규칙이 계산한 {kind} 권한 상한 {c:04o}보다 넓어 {kind}에는 상한을 두지 않습니다(issue #72)",
                escape_controls(case),
                escape_controls(path)
            ));
            *cap = None;
        }
    }
    notes
}

/// A cap as Rust source: `Some(0o644)` or `None`.
pub(super) fn show(cap: Option<u32>) -> String {
    match cap {
        Some(bits) => format!("Some({bits:#o})"),
        None => "None".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(call: &str, bound: Option<u64>) -> ir::FileMode {
        ir::FileMode {
            call: call.to_string(),
            line: 1,
            options: None,
            mode: None,
            in_function_literal: false,
            bound,
            target: None,
            folder: false,
        }
    }

    fn program(records: Vec<ir::FileMode>) -> Program {
        let mut program = Program::from_json(
            r#"{"schema_version":2,"lang":"typescript","frontend":"test","modules":[{"file":"a.ts","imports":[],"items":[],"statements":[]}],"unsupported":[]}"#,
        )
        .unwrap();
        program.modules[0].file_modes = records;
        program
    }

    #[test]
    fn caps_are_the_union_of_each_kinds_bounds() {
        // Neither record alone gives the cap: it is their union, not the
        // first or the last.
        let caps = mode_caps(&program(vec![
            record("writeFileSync", Some(0o640)),
            record("os.OpenFile", Some(0o604)),
            record("mkdirSync", Some(0o750)),
            record("Path.mkdir", Some(0o705)),
        ]));
        assert_eq!(
            caps,
            ModeCaps {
                file: Some(0o644),
                folder: Some(0o755)
            }
        );
        // A record without a bound leaves its kind without a cap; a kind
        // with no record gets none of the bits.
        let caps = mode_caps(&program(vec![
            record("os.WriteFile", Some(0o600)),
            record("os.Create", None),
        ]));
        assert_eq!(
            caps,
            ModeCaps {
                file: None,
                folder: Some(0)
            }
        );
        assert_eq!(
            mode_caps(&program(vec![record("os.MkdirAll", Some(1 << 40))])).folder,
            None
        );
        assert_eq!(show(Some(0o644)), "Some(0o644)");
        assert_eq!(show(None), "None");
    }

    /// Issue #72: a recorded mode with a bit its kind's cap lacks lifts
    /// that cap (a file made 0755 under a cap of 0o666), and only that
    /// kind's; a mode within the cap, or a kind already uncapped, changes
    /// nothing.
    #[test]
    fn recorded_modes_past_a_cap_lift_it() {
        let mut caps = ModeCaps {
            file: Some(0o666),
            folder: Some(0o700),
        };
        // Review of PR #74: the kernel's setgid on a folder made in a
        // setgid folder (0o2700) and a setuid request are not compared.
        let made = [
            ("a".to_string(), "out.txt".to_string(), 0o644),
            ("b".to_string(), "loop/493".to_string(), 0o755),
            ("b".to_string(), "/HOME/x".to_string(), 0o600),
            ("c".to_string(), "d/".to_string(), 0o2700),
            ("c".to_string(), "s".to_string(), 0o4600),
        ];
        let notes = widen(&mut caps, &made.iter().collect::<Vec<_>>());
        assert_eq!(
            caps,
            ModeCaps {
                file: None,
                folder: Some(0o700)
            }
        );
        assert_eq!(
            notes,
            [
                "케이스 b에서 원본이 loop/493에 요청한 권한 0755가 규칙이 계산한 파일 권한 상한 0666보다 넓어 파일에는 상한을 두지 않습니다(issue #72)"
            ]
        );
        // Sticky is the program's request, compared as the other bits.
        let sticky = ("e".to_string(), "shared/".to_string(), 0o1700);
        let notes = widen(&mut caps, &[&sticky]);
        assert_eq!(caps.folder, None);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(widen(&mut caps, &[&sticky]).is_empty());
        assert_eq!(REQUESTABLE_BITS, 0o1777);
    }

    /// Issue #79: a Go program's caps are the Unix bits its calls give the
    /// system, as the recordings the net reads: `os.ModeSticky|0o755` caps
    /// folders at 0o1755, so the folder it makes (recorded 1755) keeps the
    /// cap; Go's setuid and setgid become 0o4000 and 0o2000, and a Unix
    /// 0o1000 written as a number gives nothing, as in Go.
    #[test]
    fn go_caps_are_the_unix_bits_the_system_gets() {
        let mut go = program(vec![
            record("os.Mkdir", Some((1 << 20) | 0o755)),
            record("os.WriteFile", Some((1 << 23) | (1 << 22) | 0o600)),
            record("os.OpenFile", Some(0o1644)),
        ]);
        go.lang = "go".to_string();
        let mut caps = mode_caps(&go);
        assert_eq!(
            caps,
            ModeCaps {
                file: Some(0o6644),
                folder: Some(0o1755)
            }
        );
        let made = ("a".to_string(), "shared/".to_string(), 0o1755);
        assert!(widen(&mut caps, &[&made]).is_empty());
        assert_eq!(caps.folder, Some(0o1755));
        // TypeScript and the others already give Unix bits.
        let ts = program(vec![record("mkdirSync", Some(0o1755))]);
        assert_eq!(mode_caps(&ts).folder, Some(0o1755));
        assert_eq!(go_system_bits(1 << 31 | 0o755), 0o755);
    }

    /// Issue #344: a Java class also makes files in its constructors, in the
    /// initialisers of its static fields and in those of its objects, and an
    /// interface in those of its constants. Each place alone gives its kind
    /// the cap; without them the runtime would refuse every write.
    #[test]
    fn java_caps_count_constructors_and_initialisers() {
        const FILE: &str = r#"[{"call":"java.nio.file.Files.writeString(Path,CharSequence,OpenOption[])","line":3,"options":null,"mode":null,"bound":438}]"#;
        const FOLDER: &str =
            r#"[{"call":"java.io.File.mkdirs()","line":4,"options":null,"mode":null,"bound":511}]"#;
        // Their names do not say that they make a folder.
        const NAMED: [&str; 2] = [
            r#"[{"call":"java.nio.file.Files.createDirectory(Path,FileAttribute[])","line":5,"options":null,"mode":null,"bound":511,"folder":true}]"#,
            r#"[{"call":"java.nio.file.Files.createDirectories(Path,FileAttribute[])","line":6,"options":null,"mode":null,"bound":511,"folder":true}]"#,
        ];
        let snippet = r#"{"span":{"line":1,"column":1,"end_line":1},"source":""}"#;
        let step = |modes: &str| format!(r#"[{{"snippet":{snippet},"file_modes":{modes}}}]"#);
        let constructor = |modes: &str| {
            format!(
                r#"[{{"name":"Main","exported":true,"type_params":[],"params":[],"returns":{{"kind":"void"}},"generator":false,"is_async":false,"arrow":false,"throws":false,"snippet":{snippet},"file_modes":{modes},"jvm":{{"signature":"Main()","modifiers":[]}}}}]"#
            )
        };
        let class = |parts: &str| {
            format!(
                r#"{{"item":"class","name":"Main","exported":true,"type_params":[],"extends":null,"error_chain":[],"fields":[],"constructor":null,"methods":[],"snippet":{snippet},"jvm":{{"kind":"class","binary_name":"Main","modifiers":[]{parts}}}}}"#
            )
        };
        let interface = |parts: &str| {
            format!(
                r#"{{"item":"interface","name":"Main","exported":true,"type_params":[],"fields":[],"methods":[],"snippet":{snippet},"jvm":{{"kind":"interface","binary_name":"Main","modifiers":[]{parts}}}}}"#
            )
        };
        let caps = |item: String| {
            let json = format!(
                r#"{{"schema_version":2,"lang":"java","frontend":"test","modules":[{{"file":"Main.java","imports":[],"items":[{item}],"statements":[]}}],"unsupported":[]}}"#
            );
            let caps = mode_caps(&Program::from_json(&json).unwrap());
            (caps.file, caps.folder)
        };
        // A program that makes nothing may make nothing.
        assert_eq!(caps(class("")), (Some(0), Some(0)));
        let (file, folder) = (Some(0o666), Some(0o777));
        for (part, make) in [
            ("constructors", &constructor as &dyn Fn(&str) -> String),
            ("static_init", &step),
            ("instance_init", &step),
        ] {
            let one = |modes: &str| caps(class(&format!(r#","{part}":{}"#, make(modes))));
            assert_eq!(one(FILE), (file, Some(0)), "{part}");
            assert_eq!(one(FOLDER), (Some(0), folder), "{part}");
            for named in NAMED {
                assert_eq!(one(named), (Some(0), folder), "{part} {named}");
            }
        }
        assert_eq!(
            caps(interface(&format!(r#","static_init":{}"#, step(FOLDER)))),
            (Some(0), folder)
        );
        // A program that makes a folder and a file in it: 0666 and 0777, not
        // 0777 for both or nothing for the folder.
        let methods = format!(
            r#","static_init":{},"instance_init":{}"#,
            step(FILE),
            step(NAMED[1])
        );
        assert_eq!(caps(class(&methods)), (file, folder));
        // The parts of one class together.
        let both = format!(
            r#","constructors":{},"static_init":{}"#,
            constructor(FILE),
            step(FOLDER)
        );
        assert_eq!(caps(class(&both)), (file, folder));
    }
}
