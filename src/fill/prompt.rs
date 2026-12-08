//! Prompts. Every prompt is built only from the skeleton, the TypeScript
//! files of `src/` and, while fixing, compiler messages and case
//! differences: no environment values, home folders or credentials
//! (decision 6), and nothing from `reference-rust/` (decision 8).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use quote::ToTokens;

use crate::skeleton::{Filled, RUNTIME_JS, Skeleton, Slot, SlotKind, squash};

use super::accept::Problem;

/// The system prompt: fixed rules only, no code (decision 9).
pub const SYSTEM: &str = "\
You translate TypeScript functions into Rust, inside a crate rustport generated from a TypeScript \
program. The converted program must behave exactly like the original under Node.js: the same \
bytes on stdout and stderr, the same exit code, the same files.

Answer format:
- Reply with Rust code in fenced ```rust blocks and nothing else that matters; explanations are ignored.
- When asked for blocks per file, start each block with the line `// file: src/<module>.rs`.
- Write each requested function completely. When a signature is given, copy it exactly: the same \
receiver, parameter names, parameter types and return type. Never change a given signature; if one \
seems wrong, work with it anyway.
- Put methods inside `impl Type { ... }` blocks and free functions at the top level.
- You may add `use` lines and private helpers: functions, methods in `impl` blocks of this module's \
types, and small helper structs, enums, consts or traits of your own. Do not redefine the types, \
constants or functions the crate already has, and do not add trait impls to its types.

Rules:
- Use only std, indexmap, regex, serde, serde_json and this crate. No unsafe, no extern.
- Do not start processes (std::process only for exit), do not use the network, and write files only \
where the TypeScript code writes files.
- Paths in include_str!, include_bytes! and include! may only be relative string literals; better, do \
not use these macros.
- Numbers are f64. Turn a number into text with js::number_to_string (String(n), template literals, \
string concatenation), never with format!(\"{}\") on an f64.
- String length, indexes, slice and padding count UTF-16 code units: use js::len, js::slice, \
js::pad_start, js::pad_end. String.prototype.trim is js::trim.
- Array.prototype.sort is stable: use sort_by, with js::ordering(n) to turn a comparator result into \
an Ordering. sort() without a comparator compares strings by UTF-16 code units: js::compare_strings. \
`<` and `>` on strings also compare UTF-16 code units.
- Map and Set keep insertion order: IndexMap and IndexSet. Deleting keeps the order of the rest: use \
shift_remove.
- JSON.stringify(v, null, n) is js::json_stringify(&v, n); fields are printed in declaration order, \
Option fields marked skip_serializing_if are left out like undefined, other None fields print null.
- console.log(s) is js::console_log, process.stdout.write(s) is js::stdout_write, console.error is \
js::console_error, process.stderr.write is js::stderr_write. process.argv is js::argv(), \
process.exitCode = n is js::set_exit_code, process.exit(n) is js::exit.
- readFileSync(path, \"utf8\") is js::read_file_utf8, readFileSync(0, \"utf8\") is \
js::read_stdin_utf8, writeFileSync is js::write_file.
- JavaScript regular expressions: the regex crate has no lookaround and no backreferences; rewrite \
such patterns by hand. Regex::new on a fixed pattern may use expect. In the regex crate \\d, \\w \
and \\b are Unicode-aware, in JavaScript they are ASCII: write [0-9], [A-Za-z0-9_] and (?-u:\\b).
- Write every function completely: no todo!() or unimplemented!() (an impossible branch is \
unreachable!()), and no macro definitions (macro_rules!).
- Errors: a function that can throw returns Result<_, Exception>. `throw new X(...)` is \
`return Err(X::new(...).into())`. try/catch is a match on the Result. `err instanceof X` is \
`matches!(err, Exception::X(_))`; err.message is err.message(). Errors Node throws itself \
(TypeError and others) are Exception::Error(js::JsError::new(name, message)).
- Keep the program's behavior, including its quirks; do not add checks, logging or output.
";

/// Signatures (with their documentation) of the public items of the
/// runtime `crate::js`.
pub fn runtime_outline() -> String {
    let Ok(file) = syn::parse_file(RUNTIME_JS) else {
        return String::new();
    };
    let mut out = String::new();
    for item in &file.items {
        let (attrs, text) = match item {
            syn::Item::Fn(f) if matches!(f.vis, syn::Visibility::Public(_)) => (
                f.attrs.clone(),
                format!("{};", squash(&f.sig.to_token_stream().to_string())),
            ),
            syn::Item::Struct(s) if matches!(s.vis, syn::Visibility::Public(_)) => {
                let mut bare = s.clone();
                bare.attrs.clear();
                for field in &mut bare.fields {
                    field.attrs.clear();
                }
                (s.attrs.clone(), squash(&bare.to_token_stream().to_string()))
            }
            syn::Item::Impl(imp) if imp.trait_.is_none() => {
                let ty = squash(&imp.self_ty.to_token_stream().to_string());
                for f in &imp.items {
                    if let syn::ImplItem::Fn(f) = f
                        && matches!(f.vis, syn::Visibility::Public(_))
                    {
                        let _ = writeln!(
                            out,
                            "impl {ty} {{ pub {}; }}",
                            squash(&f.sig.to_token_stream().to_string())
                        );
                    }
                }
                continue;
            }
            _ => continue,
        };
        for line in doc_lines(&attrs) {
            let _ = writeln!(out, "///{line}");
        }
        let _ = writeln!(out, "pub {}", text.trim_start_matches("pub ").trim());
    }
    out
}

fn doc_lines(attrs: &[syn::Attribute]) -> Vec<String> {
    attrs
        .iter()
        .filter(|a| a.path().is_ident("doc"))
        .filter_map(|a| match &a.meta {
            syn::Meta::NameValue(nv) => match &nv.value {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(s),
                    ..
                }) => Some(s.value()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// What the model is asked to write for one slot.
pub fn describe_slot(slot: &Slot) -> String {
    let place = match &slot.owner {
        Some(owner) => format!("method of `{owner}`"),
        None => "free function".to_string(),
    };
    let shared;
    let what = match slot.kind {
        SlotKind::Constant => {
            " It returns the value of the TypeScript constant; it is called wherever the constant is read."
        }
        SlotKind::SharedConstant => {
            let state = crate::skeleton::shared_state_name(&slot.ts_name);
            let declared = if slot.signature.is_some() {
                "the module declares".to_string()
            } else {
                format!(
                    "the rules declare right after this function, typed by its return type (`thread_local! {{ pub static {state}: std::cell::RefCell<R> = std::cell::RefCell::new({}()); }}`, do not write it yourself)",
                    slot.name
                )
            };
            shared = format!(
                " It returns the initial value of a TypeScript constant that functions change. The value lives in the thread-local `{state}` {declared}: everywhere the constant is read or changed, use `{state}.with_borrow(|v| ...)` or `{state}.with_borrow_mut(|v| ...)`, never this function."
            );
            shared.as_str()
        }
        SlotKind::ModuleInit => {
            " It runs the module's top-level statements, in order; main() calls it once at start."
        }
        SlotKind::EntryPoint => {
            " It runs the body of the entry file's `if __name__ == \"__main__\":`; main() calls it once, after the modules are loaded."
        }
        SlotKind::Constructor => " It is the TypeScript constructor and returns the new value.",
        SlotKind::Function | SlotKind::Method => "",
    };
    match &slot.signature {
        Some(sig) => format!("- `{sig}` ({place}, TypeScript `{}`).{what}", slot.ts_name),
        None => format!(
            "- {place} `{}` (TypeScript `{}`): write the signature too; the rules could not map its types ({}). Make it `pub` and usable by its callers.{what}",
            slot.name,
            slot.ts_name,
            slot.unmapped.as_deref().unwrap_or("")
        ),
    }
}

fn push_context(out: &mut String, skeleton: &Skeleton, filled: &Filled) {
    out.push_str("The crate: every module with its types, constants and function signatures (bodies left out).\n\n```rust\n");
    out.push_str(&skeleton.outline(filled));
    out.push_str("```\n\nThe runtime module `crate::js` (src/js.rs), imported in every module as `js`:\n\n```rust\n");
    out.push_str(&runtime_outline());
    out.push_str("```\n\n");
}

fn push_source(out: &mut String, file: &str, source: &str) {
    let _ = write!(out, "TypeScript `{file}`:\n\n```ts\n{source}");
    if !source.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("```\n\n");
}

fn push_problems(out: &mut String, problems: &[Problem]) {
    if problems.is_empty() {
        return;
    }
    out.push_str("Your previous answer was not accepted for these reasons:\n");
    for problem in problems {
        match &problem.id {
            Some(id) => {
                let _ = writeln!(out, "- {id}: {}", problem.message);
            }
            None => {
                let _ = writeln!(out, "- {}", problem.message);
            }
        }
    }
    out.push('\n');
}

/// Asks for the functions of one module.
pub fn fill(
    skeleton: &Skeleton,
    filled: &Filled,
    module: &str,
    sources: &BTreeMap<String, String>,
    slots: &[&Slot],
    problems: &[Problem],
) -> String {
    let mut out = String::new();
    push_context(&mut out, skeleton, filled);
    let ts_file = skeleton
        .modules
        .iter()
        .find(|m| m.name == module)
        .map(|m| m.ts_file.as_str())
        .unwrap_or_default();
    if let Some(source) = sources.get(ts_file) {
        push_source(&mut out, ts_file, source);
    }
    push_problems(&mut out, problems);
    let _ = writeln!(
        out,
        "Write these functions of src/{module}.rs, converted from `{ts_file}`:"
    );
    for slot in slots {
        out.push_str(&describe_slot(slot));
        out.push('\n');
    }
    out.push_str("\nReply with one ```rust block holding these functions (methods inside `impl` blocks), plus any helpers they need.\n");
    out
}

/// Asks to fix the functions of one module that do not compile.
pub fn compile_fix(
    skeleton: &Skeleton,
    filled: &Filled,
    module: &str,
    module_code: &str,
    sources: &BTreeMap<String, String>,
    errors: &[(String, Vec<String>)],
) -> String {
    let mut out = String::new();
    push_context(&mut out, skeleton, filled);
    let ts_file = skeleton
        .modules
        .iter()
        .find(|m| m.name == module)
        .map(|m| m.ts_file.as_str())
        .unwrap_or_default();
    if let Some(source) = sources.get(ts_file) {
        push_source(&mut out, ts_file, source);
    }
    let _ = write!(
        out,
        "The current src/{module}.rs, with line numbers:\n\n```rust\n{}```\n\n",
        numbered(module_code)
    );
    out.push_str("`cargo build` reports these errors:\n\n");
    for (id, messages) in errors {
        let _ = writeln!(out, "In `{id}`:");
        for message in messages {
            out.push_str(message);
            if !message.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push('\n');
    }
    out.push_str("Reply with one ```rust block holding corrected versions of these functions and helpers (methods inside `impl` blocks), each written completely. Keep the signatures the rules gave.\n");
    out
}

/// A case whose Rust run differs from the expected result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseFeedback {
    pub name: String,
    pub args: Vec<String>,
    pub stdin: Option<String>,
    pub env: BTreeMap<String, String>,
    pub input_files: Vec<String>,
    /// Each difference, ready to show.
    pub differences: Vec<String>,
}

/// Asks to fix whichever functions make cases fail.
pub fn case_fix(
    skeleton: &Skeleton,
    filled: &Filled,
    sources: &BTreeMap<String, String>,
    modules: &BTreeMap<String, String>,
    cases: &[CaseFeedback],
) -> String {
    let mut out = String::new();
    push_context(&mut out, skeleton, filled);
    for (file, source) in sources {
        push_source(&mut out, file, source);
    }
    out.push_str("The current Rust modules:\n\n");
    for (name, code) in modules {
        let _ = write!(out, "```rust\n// file: src/{name}.rs\n{code}");
        if !code.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("```\n\n");
    }
    out.push_str("The crate builds, but these cases behave differently from the TypeScript program run with Node.js:\n\n");
    for case in cases {
        let _ = writeln!(out, "Case `{}`", case.name);
        let _ = writeln!(out, "- arguments: {:?}", case.args);
        match &case.stdin {
            Some(stdin) => {
                let _ = writeln!(out, "- stdin:\n```\n{stdin}\n```");
            }
            None => out.push_str("- stdin: empty\n"),
        }
        if !case.env.is_empty() {
            let _ = writeln!(out, "- environment: {:?}", case.env);
        }
        if !case.input_files.is_empty() {
            let _ = writeln!(out, "- files in the working folder: {:?}", case.input_files);
        }
        for difference in &case.differences {
            out.push_str(difference);
            if !difference.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push('\n');
    }
    out.push_str("Find the functions that cause these differences and reply with corrected versions only of the functions you change, each written completely, with the same signatures. Put the code of each module in its own ```rust block whose first line is `// file: src/<module>.rs`.\n");
    out
}

fn numbered(code: &str) -> String {
    let mut out = String::new();
    for (i, line) in code.lines().enumerate() {
        let _ = writeln!(out, "{:>4} | {line}", i + 1);
    }
    out
}
