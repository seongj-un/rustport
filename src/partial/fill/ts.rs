//! What a TypeScript partial conversion adds to the fill (stage 5B): the
//! system prompt's TypeScript part and how the boundary calls the core.

use std::fmt::Write as _;
use std::sync::OnceLock;

use crate::crate_check::CoreRuntime;
use crate::partial::ts::TsBoundFn;
use crate::partial::ts::shape::Pass;

/// The sentence before the runtime's outline, as a whole conversion
/// writes it.
pub const RUNTIME_INTRO: &str =
    "The runtime module `crate::js` (src/js.rs), imported in every module as `js`:";

/// The TypeScript part of the system prompt: the types at the boundary,
/// `number`, strings and errors. The names are the runtime's
/// (`crate::js`), as a whole conversion's prompt gives them, without the
/// ones a partial core may not use (output, files, the process).
const NOTES: &str = "\
TypeScript and the boundary:
- The boundary passes a call on to your function only when every argument is exactly what the \
signature declares: a number, a string without lone surrogates, a plain array without holes, a \
plain object with exactly the properties of its interface, a Map with string (or number) keys. Any \
other call is answered by the original function and never reaches your code.
- Types are the signatures': number is f64, always. There is no integer type at the boundary, and \
-0, NaN and the infinities cross bit for bit: compute in f64 as JavaScript does, and go through an \
integer type only for an index or a count. string is String (&str as an argument), boolean is bool, \
`T | null` and `T | undefined` are Option<T>, T[] is Vec<T> (&[T] as an argument), an interface is \
the struct the module declares, Map<string, T> is IndexMap<String, T> and Map<number, T> is \
IndexMap<js::NumKey, T> (js::NumKey::new(n), .value()).
- What you return is built new: a struct with the fields its interface declares (an optional \
property is an Option field), a new Vec or IndexMap. Do not change an argument or keep one: the \
comparison also checks that the arguments are as they were.
- Turn a number into text with js::number_to_string (String(n), template literals, string \
concatenation), never with format!(\"{}\") on an f64. toFixed is js::to_fixed; Number(s), parseInt \
and parseFloat are js::parse_number, js::parse_int and js::parse_float. Math.round is \
js::math_round; `x | 0` and the other 32-bit operators work on js::to_int32(x).
- A shift uses only the low five bits of its count, and `>>>` reads its left side as unsigned: \
with `let n = (js::to_int32(count) & 31) as u32;`, `a << count` is `(js::to_int32(a) << n) as f64`, \
`a >> count` is `(js::to_int32(a) >> n) as f64` and `a >>> count` is `((js::to_int32(a) as u32) >> \
n) as f64`. So `-1 >>> 0` is 4294967295 and `1 << 32` is 1; a count of 32 or more that is not cut \
to five bits panics in Rust.
- String length, indexes, slice and padding count UTF-16 code units: use js::len, js::slice, \
js::pad_start, js::pad_end. s.charCodeAt(i) is the i-th unit of s.encode_utf16(). \
String.prototype.trim is js::trim.
- Array.prototype.sort is stable: use sort_by, with js::ordering(n) to turn a comparator result into \
an Ordering. sort() without a comparator compares strings by UTF-16 code units: js::compare_strings. \
`<` and `>` on strings also compare UTF-16 code units.
- Map and Set keep insertion order: IndexMap and IndexSet. Deleting keeps the order of the rest: use \
shift_remove.
- JavaScript regular expressions: the regex crate has no lookaround and no backreferences; rewrite \
such patterns by hand. Regex::new on a fixed pattern may use expect. In the regex crate \\d, \\w \
and \\b are Unicode-aware, in JavaScript they are ASCII: write [0-9], [A-Za-z0-9_] and (?-u:\\b).
- Errors: a function that can throw returns Result<_, Exception> (crate::thrown::Exception). \
`throw new X(...)` of a class of the program is `return Err(X::new(...).into())`; an error of \
JavaScript's own classes (Error, RangeError, TypeError and others) is \
`Exception::Error(js::JsError::new(name, message))`. try/catch is a match on the Result; `err \
instanceof X` is `matches!(err, Exception::X(_))`, err.message is err.message(). Where the original \
throws, return an Err with the same name and the same message, character for character: the \
comparison checks both. Where it returns a value, return that value and no Err.
";

/// The system prompt of a TypeScript partial fill.
pub fn system() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| super::prompt::system("TypeScript", CoreRuntime::Js, NOTES))
}

/// How the linked TypeScript program calls the core, one line per chosen
/// function, from the plan: what each argument is at the boundary and how
/// it is passed, what comes back, and whether an `Err` is thrown.
pub fn boundary(functions: &[TsBoundFn]) -> String {
    let mut out = String::from(
        "How the TypeScript program calls the core (through the boundary crate rustport wrote):\n",
    );
    for function in functions {
        let mut params = Vec::new();
        for param in &function.params {
            let how = match param.pass {
                Pass::Value => "by value",
                Pass::Ref => "by reference",
                Pass::OptDeref => "as `.as_deref()`",
                Pass::OptRef => "as `.as_ref()`",
            };
            params.push(format!(
                "`{}`: `{}` {how} (TypeScript `{}`)",
                param.name,
                param.shape.owned(),
                param.shape.ts()
            ));
        }
        let params = if params.is_empty() {
            "no arguments".to_string()
        } else {
            params.join(", ")
        };
        let _ = write!(
            out,
            "- TypeScript function `{}` of `{}` calls `{}`: {params}; the result is `{}` (TypeScript `{}`)",
            function.name,
            function.file,
            function.rust_path,
            function.returns.owned(),
            function.returns.ts()
        );
        out.push_str(if function.throws {
            ", and an `Err` is thrown in TypeScript.\n"
        } else {
            ".\n"
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partial::ts::TsParam;
    use crate::partial::ts::shape::{NoneKind, Shape};

    fn function(name: &str, params: Vec<TsParam>, returns: Shape, throws: bool) -> TsBoundFn {
        TsBoundFn {
            id: format!("matchcore.ts:{name}"),
            file: "matchcore.ts".to_string(),
            name: name.to_string(),
            export: "f0".to_string(),
            rust_path: format!("partial_core::matchcore::{name}"),
            params,
            returns,
            throws,
        }
    }

    fn param(name: &str, shape: Shape, pass: Pass) -> TsParam {
        TsParam {
            name: name.to_string(),
            shape,
            pass,
        }
    }

    #[test]
    fn the_boundary_lines_give_each_argument_its_types_and_how_it_is_passed() {
        let strings = Shape::Array {
            item: Box::new(Shape::String),
        };
        let functions = vec![
            function(
                "rank",
                vec![
                    param("catalog", strings.clone(), Pass::Ref),
                    param("limit", Shape::Number, Pass::Value),
                    param(
                        "note",
                        Shape::Option {
                            inner: Box::new(Shape::String),
                            none: NoneKind::Undefined,
                        },
                        Pass::OptDeref,
                    ),
                ],
                strings,
                true,
            ),
            function("version", Vec::new(), Shape::Number, false),
        ];
        assert_eq!(
            boundary(&functions),
            "\
How the TypeScript program calls the core (through the boundary crate rustport wrote):
- TypeScript function `rank` of `matchcore.ts` calls `partial_core::matchcore::rank`: `catalog`: `Vec<String>` by reference (TypeScript `string[]`), `limit`: `f64` by value (TypeScript `number`), `note`: `Option<String>` as `.as_deref()` (TypeScript `string | undefined`); the result is `Vec<String>` (TypeScript `string[]`), and an `Err` is thrown in TypeScript.
- TypeScript function `version` of `matchcore.ts` calls `partial_core::matchcore::version`: no arguments; the result is `f64` (TypeScript `number`).
"
        );
    }

    #[test]
    fn the_system_prompt_names_no_function_a_core_may_not_use() {
        let text = system();
        // What a whole conversion's prompt says of output, files and the
        // process is left out: a core that followed it would be refused.
        for refused in [
            "js::console_log",
            "js::console_error",
            "js::stdout_write",
            "js::stderr_write",
            "js::argv",
            "js::exit",
            "js::set_exit_code",
            "js::read_file_utf8",
            "js::read_stdin_utf8",
            "js::exists",
            "js::rt_",
        ] {
            assert!(!text.contains(refused), "{refused}");
        }
        assert!(
            text.starts_with(
                "You translate TypeScript functions into Rust for a partial conversion."
            )
        );
        assert!(text.contains("js::number_to_string"));
        assert!(text.ends_with("return that value and no Err.\n"));
        // The same text every time: a recording is keyed on it.
        assert!(std::ptr::eq(system(), text));
    }

    /// `js::to_int32` alone gives `-1 >>> 0` as -1, and a count of 32 or
    /// more panics in a Rust shift (review of PR #180).
    #[test]
    fn the_system_prompt_says_how_a_shift_counts_and_that_one_is_unsigned() {
        let text = system();
        for said in [
            "A shift uses only the low five bits of its count, and `>>>` reads its left side as unsigned:",
            "`let n = (js::to_int32(count) & 31) as u32;`",
            "`a << count` is `(js::to_int32(a) << n) as f64`",
            "`a >> count` is `(js::to_int32(a) >> n) as f64`",
            "`a >>> count` is `((js::to_int32(a) as u32) >> n) as f64`",
            "So `-1 >>> 0` is 4294967295 and `1 << 32` is 1;",
        ] {
            assert!(text.contains(said), "{said}");
        }
        // What the note says, worked out the way it says to.
        let to_int32 = |x: f64| x as i64 as i32;
        let count = |c: f64| (to_int32(c) & 31) as u32;
        assert_eq!(((to_int32(-1.0) as u32) >> count(0.0)) as f64, 4294967295.0);
        assert_eq!((to_int32(1.0) << count(32.0)) as f64, 1.0);
        assert_eq!((to_int32(-8.0) >> count(33.0)) as f64, -4.0);
        assert_eq!((to_int32(1.0) << count(31.0)) as f64, -2147483648.0);
    }
}
