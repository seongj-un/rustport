//! What a C partial conversion adds to the fill (stage 5B): the system
//! prompt's C part, how the boundary calls the core, and what the
//! functions' bodies name that is outside them (`#define`s, headers).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use crate::crate_check::CoreRuntime;
use crate::ir::Program;
use crate::partial::c::{CBoundFn, CPass, CRet, CStruct};

/// The sentence before the runtime's outline, as a whole conversion
/// writes it.
pub const RUNTIME_INTRO: &str = "The runtime module `crate::c` (src/c.rs), imported in every module as `c` (and its `Arg` as `Arg`):";

/// The C part of the system prompt: the types at the boundary, the
/// buffers a function writes and what the boundary's slices rest on.
/// Without what a whole conversion's prompt says of output, files, the
/// process and `errno`: a core may use none of them.
const NOTES: &str = "\
C and the boundary:
- The functions must behave as the original built with cc on x86_64 Linux with glibc. The boundary \
passes a call on to your function only when its own checks of the arguments hold (no null pointer \
where there are items, lengths in range, alignment, no written buffer that overlaps another \
argument); any other call is answered by the original function and never reaches your code.
- Types are the signatures': integers keep their C widths and signs (int i32, long i64, size_t \
usize, unsigned u32, unsigned char u8), and a conversion C makes between them is an `as` cast. \
Unsigned arithmetic wraps in C, and the crate is built with overflow checks: use wrapping_add, \
wrapping_sub, wrapping_mul and wrapping_shl wherever the C value can wrap, or your function \
panics. x86_64 `char` is signed: where C widens a char to int (`int c = s[i]`, `c < 0`, a char in \
arithmetic), write `b as i8 as i32`.
- What the slices rest on: `const T *` followed by its length is `&[T]`, and a `const char *` the \
C code reads as a string is `&[u8]`, its bytes without the NUL. The boundary makes a slice exactly \
as long as its length parameter says (it is still passed, with the same value) because the C code \
itself reaches that far; nothing else is known about the memory behind a pointer. A pointer to one \
value is `&T`, to one struct `&S`. Pointer arithmetic becomes an index into the slice (`p < end` is \
`i < len`); write memcpy, memset, memcmp and strlen with slices.
- A buffer a chosen function writes is `&mut [std::mem::MaybeUninit<T>]` (one value: `&mut \
std::mem::MaybeUninit<T>`): the program's own memory, not a copy, and it may hold anything. Only \
write to it, with `dst[i].write(v)` (`out.write(v)` for one value). Never read it: there is no safe \
way to, and the crate has no unsafe. Where the C code reads back what it wrote, or lets another \
function fill the buffer and then goes on with it, compute into a Vec or an array of your own \
first and write the result out.
- Write exactly the bytes the original writes and no others, also on the paths where it gives up \
after writing part of its output: what you do not write keeps what the program had there, and the \
comparison looks at the whole buffer after every call.
- Only the chosen functions (the ones the boundary calls, listed with each request) have \
`MaybeUninit` parameters; the other functions of the module keep `&mut [T]`. A chosen function \
cannot hand such a function its own output buffer: give it a buffer of your own and write out what \
it left there.
- malloc, calloc and free become a Vec or an array of your own; an allocation that fails cannot be \
reproduced, so leave that branch out. Keep every bound check of the C code, in its order: an index \
past a slice panics in Rust where C reads or writes past the buffer.
- The `#define`s the functions use are shown with their source. Write the ones you need as consts \
of your own (`((size_t)-1)` is `usize::MAX`), or their values in place.
- A struct passed or returned by value is the struct the module declares; build it with every \
field. The <ctype.h> functions are c::isalpha and the rest, taking the int C passes.
- Keep every order the C code produces, and its results for inputs it does not expect (an empty \
buffer, a length of 0).
";

/// The system prompt of a C partial fill.
pub fn system() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| super::prompt::system("C", CoreRuntime::C, NOTES))
}

/// The core struct a plan's struct index names.
fn struct_path(structs: &[CStruct], index: usize) -> &str {
    structs
        .get(index)
        .map_or("a struct of the module", |s| s.rust_path.as_str())
}

/// How the linked C program calls the core, one line per chosen function,
/// from the plan: what each argument is at the boundary (for a pointer,
/// which parameter says how far it reaches), what the function writes and
/// what comes back.
pub fn boundary(functions: &[CBoundFn], structs: &[CStruct]) -> String {
    let mut out = String::from(
        "How the C program calls the core (through the boundary crate rustport wrote):\n",
    );
    for function in functions {
        let mut params = Vec::new();
        for param in &function.params {
            let how = match &param.pass {
                CPass::Value { core, .. } => format!("`{}` by value", core.rust()),
                CPass::Struct { index } => {
                    format!("the struct `{}` by value", struct_path(structs, *index))
                }
                CPass::Slice {
                    core, len, mutable, ..
                } => {
                    let length = function
                        .params
                        .get(*len)
                        .map_or("the next parameter", |p| p.name.as_str());
                    if *mutable {
                        format!(
                            "the program's buffer of `{length}` items, `std::mem::MaybeUninit<{}>` each, to write and never read",
                            core.rust()
                        )
                    } else {
                        format!(
                            "the `{length}` items it points to, a slice of `{}` to read",
                            core.rust()
                        )
                    }
                }
                CPass::Str => "a string that ends at its NUL, its bytes without the NUL as `&[u8]`"
                    .to_string(),
                CPass::Ref { core, mutable, .. } => {
                    if *mutable {
                        format!(
                            "the one value it points to, a `std::mem::MaybeUninit<{}>` to write and never read",
                            core.rust()
                        )
                    } else {
                        format!("the one `{}` it points to, to read", core.rust())
                    }
                }
                CPass::StructRef { index } => format!(
                    "the one struct `{}` it points to, to read",
                    struct_path(structs, *index)
                ),
            };
            params.push(format!("`{}` (`{}`): {how}", param.name, param.c_type));
        }
        let params = if params.is_empty() {
            "no arguments".to_string()
        } else {
            params.join("; ")
        };
        let returns = match &function.returns {
            CRet::Void => "nothing comes back".to_string(),
            CRet::Value { core, .. } => format!(
                "the result is `{}` (C `{}`)",
                core.rust(),
                function.c_returns
            ),
            CRet::Struct { index } => format!(
                "the result is the struct `{}` (C `{}`)",
                struct_path(structs, *index),
                function.c_returns
            ),
        };
        let kind = if function.is_static {
            "static function"
        } else {
            "function"
        };
        let _ = writeln!(
            out,
            "- C {kind} `{}` of `{}` calls `{}`: {params}; {returns}.",
            function.name, function.file, function.rust_path
        );
    }
    out
}

/// The most the prompts show of the project's headers, all of them
/// together, in bytes. Every request of a fill carries them, and a header
/// with a large table would cost its size each time (security review of
/// PR #180). A function that needs a part that is cut away is found by
/// the comparison: it is asked again, not accepted.
const HEADER_BYTES: usize = 32 * 1024;

/// The whole lines at the start of `text` that fit in `limit` bytes: all
/// of it when it fits, nothing when its first line does not.
fn first_lines(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    match text.as_bytes()[..limit].iter().rposition(|b| *b == b'\n') {
        // Right after a line break: between two characters.
        Some(at) => &text[..=at],
        None => "",
    }
}

/// What the prompts show of the original besides the functions, title
/// and text: per module of the core the `#define`s of its files (the `.c`
/// and its own header, as the frontend read them), then the project
/// headers those files include, in the order they are included and up to
/// [`HEADER_BYTES`] in all. A header that does not fit is cut after its
/// last whole line that does, and its title says so; one of which no line
/// fits is only named, in a last block. The functions' bodies name them
/// (`PACK_FAILED`) and no slot of the skeleton holds them. `program` is
/// the program cut down to the core's functions.
pub fn context(program: &Program, sources: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut headers: Vec<&str> = Vec::new();
    for module in &program.modules {
        if !module.macros.is_empty() {
            let mut text = String::new();
            for one in &module.macros {
                text.push_str(&one.source);
                if !one.source.ends_with('\n') {
                    text.push('\n');
                }
            }
            out.push((
                format!("The `#define`s of C `{}` and its own header", module.file),
                text,
            ));
        }
        for header in &module.includes {
            if !headers.contains(&header.as_str()) {
                headers.push(header);
            }
        }
    }
    let cut = format!("the headers are shown up to {HEADER_BYTES} bytes in all");
    let mut left = HEADER_BYTES;
    let mut hidden = String::new();
    for header in headers {
        let Some(text) = sources.get(header) else {
            continue;
        };
        let shown = first_lines(text, left);
        left -= shown.len();
        if shown.len() == text.len() {
            out.push((
                format!("C `{header}`, a header the functions' files include, whole"),
                text.clone(),
            ));
        } else if shown.is_empty() {
            let _ = writeln!(hidden, "{header}");
        } else {
            out.push((
                format!(
                    "C `{header}`, a header the functions' files include, its first {} of {} bytes ({cut})",
                    shown.len(),
                    text.len()
                ),
                shown.to_string(),
            ));
        }
    }
    if !hidden.is_empty() {
        out.push((
            format!("Headers the functions' files include that are not shown ({cut})"),
            hidden,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partial::c::{CParam, Scalar};

    fn value(name: &str, c_type: &str, scalar: Scalar) -> CParam {
        CParam {
            name: name.to_string(),
            c_type: c_type.to_string(),
            pass: CPass::Value {
                c: scalar,
                core: scalar,
            },
        }
    }

    fn function(name: &str, is_static: bool, params: Vec<CParam>, returns: CRet) -> CBoundFn {
        CBoundFn {
            id: format!("pack.c:{name}"),
            file: "pack.c".to_string(),
            name: name.to_string(),
            export: "__rustport_f0".to_string(),
            rust_path: format!("partial_core::pack::{name}"),
            is_static,
            params,
            c_returns: match returns {
                CRet::Void => "void",
                CRet::Value { .. } => "size_t",
                CRet::Struct { .. } => "struct block_stats",
            }
            .to_string(),
            returns,
        }
    }

    #[test]
    fn the_boundary_lines_say_what_each_pointer_reaches_and_what_is_written() {
        let stats = CStruct {
            c_type: Some("struct block_stats".to_string()),
            rust_path: "partial_core::pack::BlockStats".to_string(),
            fields: Vec::new(),
            size: 16,
            align: 4,
        };
        let functions = vec![
            function(
                "rle_encode",
                false,
                vec![
                    CParam {
                        name: "src".to_string(),
                        c_type: "const unsigned char *".to_string(),
                        pass: CPass::Slice {
                            c: Scalar::U8,
                            core: Scalar::U8,
                            len: 1,
                            mutable: false,
                        },
                    },
                    value("src_len", "size_t", Scalar::Usize),
                    CParam {
                        name: "dst".to_string(),
                        c_type: "unsigned char *".to_string(),
                        pass: CPass::Slice {
                            c: Scalar::U8,
                            core: Scalar::U8,
                            len: 3,
                            mutable: true,
                        },
                    },
                    value("dst_size", "size_t", Scalar::Usize),
                ],
                CRet::Value {
                    c: Scalar::Usize,
                    core: Scalar::Usize,
                },
            ),
            function(
                "stats_of",
                true,
                vec![
                    CParam {
                        name: "line".to_string(),
                        c_type: "const char *".to_string(),
                        pass: CPass::Str,
                    },
                    CParam {
                        name: "before".to_string(),
                        c_type: "const struct block_stats *".to_string(),
                        pass: CPass::StructRef { index: 0 },
                    },
                    CParam {
                        name: "lo".to_string(),
                        c_type: "int *".to_string(),
                        pass: CPass::Ref {
                            c: Scalar::I32,
                            core: Scalar::I32,
                            mutable: true,
                        },
                    },
                    CParam {
                        name: "scale".to_string(),
                        c_type: "const double *".to_string(),
                        pass: CPass::Ref {
                            c: Scalar::F64,
                            core: Scalar::F64,
                            mutable: false,
                        },
                    },
                    CParam {
                        name: "seed".to_string(),
                        c_type: "struct block_stats".to_string(),
                        pass: CPass::Struct { index: 0 },
                    },
                ],
                CRet::Struct { index: 0 },
            ),
            function("reset", false, Vec::new(), CRet::Void),
        ];
        assert_eq!(
            boundary(&functions, &[stats]),
            "\
How the C program calls the core (through the boundary crate rustport wrote):
- C function `rle_encode` of `pack.c` calls `partial_core::pack::rle_encode`: `src` (`const unsigned char *`): the `src_len` items it points to, a slice of `u8` to read; `src_len` (`size_t`): `usize` by value; `dst` (`unsigned char *`): the program's buffer of `dst_size` items, `std::mem::MaybeUninit<u8>` each, to write and never read; `dst_size` (`size_t`): `usize` by value; the result is `usize` (C `size_t`).
- C static function `stats_of` of `pack.c` calls `partial_core::pack::stats_of`: `line` (`const char *`): a string that ends at its NUL, its bytes without the NUL as `&[u8]`; `before` (`const struct block_stats *`): the one struct `partial_core::pack::BlockStats` it points to, to read; `lo` (`int *`): the one value it points to, a `std::mem::MaybeUninit<i32>` to write and never read; `scale` (`const double *`): the one `f64` it points to, to read; `seed` (`struct block_stats`): the struct `partial_core::pack::BlockStats` by value; the result is the struct `partial_core::pack::BlockStats` (C `struct block_stats`).
- C function `reset` of `pack.c` calls `partial_core::pack::reset`: no arguments; nothing comes back.
"
        );
    }

    #[test]
    fn the_context_is_each_modules_defines_then_the_headers_it_includes() {
        let program: Program = serde_json::from_value(serde_json::json!({
            "schema_version": 2, "lang": "c", "frontend": "clang", "unsupported": [],
            "modules": [
                {"file": "pack.c", "items": [], "statements": [], "imports": [],
                 "macros": [
                    {"span": {"line": 9, "column": 1, "end_line": 9}, "source": "#define ADLER_MOD 65521u"},
                    {"span": {"line": 11, "column": 1, "end_line": 12}, "source": "#define TWICE(x) \\\n    ((x) * 2)\n"}],
                 "includes": ["limits.h", "types.h"]},
                {"file": "walk.c", "items": [], "statements": [], "imports": [],
                 "includes": ["types.h", "gone.h"]}]
        }))
        .unwrap();
        let sources = BTreeMap::from([
            ("types.h".to_string(), "typedef int cell;\n".to_string()),
            ("limits.h".to_string(), "#define CAP 8\n".to_string()),
            ("pack.c".to_string(), "int unused;\n".to_string()),
        ]);
        assert_eq!(
            context(&program, &sources),
            vec![
                (
                    "The `#define`s of C `pack.c` and its own header".to_string(),
                    "#define ADLER_MOD 65521u\n#define TWICE(x) \\\n    ((x) * 2)\n".to_string()
                ),
                (
                    "C `limits.h`, a header the functions' files include, whole".to_string(),
                    "#define CAP 8\n".to_string()
                ),
                (
                    "C `types.h`, a header the functions' files include, whole".to_string(),
                    "typedef int cell;\n".to_string()
                ),
            ]
        );
        // Nothing to show: no title either.
        let bare: Program = serde_json::from_value(serde_json::json!({
            "schema_version": 2, "lang": "c", "frontend": "clang", "unsupported": [],
            "modules": [{"file": "a.c", "items": [], "statements": [], "imports": []}]
        }))
        .unwrap();
        assert_eq!(context(&bare, &sources), Vec::<(String, String)>::new());
    }

    /// A program whose one file includes `headers`, in this order.
    fn including(headers: &[&str]) -> Program {
        serde_json::from_value(serde_json::json!({
            "schema_version": 2, "lang": "c", "frontend": "clang", "unsupported": [],
            "modules": [{"file": "a.c", "items": [], "statements": [], "imports": [],
                         "includes": headers}]
        }))
        .unwrap()
    }

    /// The headers are shown up to 32768 bytes in all (security review of
    /// PR #180): every request carries them.
    #[test]
    fn the_headers_are_cut_at_a_whole_line_once_they_pass_the_cap() {
        let whole = "C `{}`, a header the functions' files include, whole";
        let title = |name: &str| whole.replace("{}", name);
        const CUT: &str = "the headers are shown up to 32768 bytes in all";
        // 64 bytes a line: 512 lines are the cap exactly.
        let line = format!("{}\n", "x".repeat(63));
        let sources = |texts: &[(&str, &str)]| -> BTreeMap<String, String> {
            texts
                .iter()
                .map(|(name, text)| (name.to_string(), text.to_string()))
                .collect()
        };

        // Exactly the cap: whole. Nothing is left for the next header.
        let exact = line.repeat(512);
        assert_eq!(exact.len(), 32768);
        assert_eq!(
            context(
                &including(&["exact.h", "tail.h"]),
                &sources(&[("exact.h", exact.as_str()), ("tail.h", "int tail;\n")])
            ),
            vec![
                (title("exact.h"), exact.clone()),
                (
                    format!("Headers the functions' files include that are not shown ({CUT})"),
                    "tail.h\n".to_string()
                ),
            ]
        );

        // One line more: the lines that fit, and the title says how much.
        let over = format!("{exact}y\n");
        assert_eq!(
            context(
                &including(&["over.h"]),
                &sources(&[("over.h", over.as_str())])
            ),
            vec![(
                format!(
                    "C `over.h`, a header the functions' files include, its first 32768 of 32770 bytes ({CUT})"
                ),
                exact.clone()
            )]
        );

        // A line that would pass the cap is left out whole; a later header
        // that fits in what is left is shown, one that does not is named.
        let ragged = format!("{}{}\n", line.repeat(511), "z".repeat(100));
        let late = format!("{}\n", "w".repeat(57));
        assert_eq!(
            context(
                &including(&["ragged.h", "small.h", "late.h", "gone.h"]),
                &sources(&[
                    ("ragged.h", ragged.as_str()),
                    ("small.h", "int a;\n"),
                    ("late.h", late.as_str())
                ])
            ),
            vec![
                (
                    format!(
                        "C `ragged.h`, a header the functions' files include, its first 32704 of 32805 bytes ({CUT})"
                    ),
                    line.repeat(511)
                ),
                (title("small.h"), "int a;\n".to_string()),
                (
                    format!("Headers the functions' files include that are not shown ({CUT})"),
                    "late.h\n".to_string()
                ),
            ]
        );

        // A cut never splits a character: the line break before it is taken.
        let wide = format!("{}{}\n", line.repeat(511), "가".repeat(30));
        let shown = context(
            &including(&["wide.h"]),
            &sources(&[("wide.h", wide.as_str())]),
        );
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].1, line.repeat(511));
    }

    #[test]
    fn the_system_prompt_names_no_function_a_core_may_not_use() {
        let text = system();
        // What a whole conversion's prompt says of output, files, the
        // process and errno is left out: a core that followed it would
        // be refused.
        for refused in [
            "c::printf",
            "c::fprintf",
            "c::puts",
            "c::fputs",
            "c::putchar",
            "c::fwrite",
            "c::fopen",
            "c::fgets",
            "c::fread",
            "c::exit",
            "c::stdout",
            "c::stderr",
            "c::stdin",
            "c::rt_",
            "c::errno",
            "c::set_errno",
            "c::perror",
        ] {
            assert!(!text.contains(refused), "{refused}");
        }
        assert!(text.starts_with("You translate C functions into Rust for a partial conversion."));
        assert!(text.contains("`dst[i].write(v)`"));
        assert!(text.ends_with("(an empty buffer, a length of 0).\n"));
        // The same text every time: a recording is keyed on it.
        assert!(std::ptr::eq(system(), text));
    }
}
