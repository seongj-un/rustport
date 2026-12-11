//! Issue #71: the caps on the permission bits a converted program may give
//! the files and folders it makes, from the frontend's records.
//!
//! Each record ([`ir::FileMode`]) carries `bound`, every bit its call can
//! give in the original. A kind's cap is the union of its records' bounds:
//! files (`writeFileSync`, `appendFileSync`, `os.WriteFile`, `os.OpenFile`,
//! `os.Create`) and folders (`mkdirSync`, `os.Mkdir`, `os.MkdirAll`,
//! `Path.mkdir`). A record without a bound (a value the frontend could not
//! follow to constants) leaves its kind without a cap; a kind the original
//! never makes is capped at no bits. `main` hands the caps to the runtime
//! before anything else runs ([`super::Skeleton::main_rs`]), and the
//! runtime's `rt_` functions refuse a mode past them right before the
//! system call. This replaces checking how the answer writes its mode
//! argument (names, operators, chains): whatever the answer computes, the
//! system never gets a bit the original could not give.

use crate::ir::{self, Item, Program};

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

/// Whether `call` (`mkdirSync`, `os.MkdirAll`, `Path.mkdir` ..) makes a
/// folder rather than a file.
fn makes_folder(call: &str) -> bool {
    call.to_ascii_lowercase().contains("mkdir")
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
        }
    }
    out
}

/// The caps of `program`'s writes.
pub fn mode_caps(program: &Program) -> ModeCaps {
    let (mut file, mut folder) = (Cap::Bits(0), Cap::Bits(0));
    for record in records(program) {
        if makes_folder(&record.call) {
            folder = folder.add(record.bound);
        } else {
            file = file.add(record.bound);
        }
    }
    ModeCaps {
        file: file.get(),
        folder: folder.get(),
    }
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
}
