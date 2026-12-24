//! What a Python partial conversion adds to the fill (stage 5B): the
//! system prompt's Python part and how the boundary calls the core.

use std::fmt::Write as _;
use std::sync::OnceLock;

use crate::crate_check::CoreRuntime;
use crate::partial::bind_py::{BoundFn, FnKind, INT_OVERFLOW, ParamKind, Pass};

/// The sentence before the runtime's outline, as a whole conversion
/// writes it.
pub const RUNTIME_INTRO: &str =
    "The runtime module `crate::py` (src/py.rs and src/py/), imported in every module as `py`:";

/// The Python part of the system prompt: the types at the boundary, ints
/// and floats, strings, and exceptions. The names are the runtime's
/// (`crate::py`), as a whole conversion's prompt gives them, without the
/// ones a partial core may not use (output, files, the command line).
fn notes() -> String {
    format!(
        "\
Python and the boundary:
- The boundary passes a call on to your function only when every argument has exactly the type \
of the signature. Any other call (a subclass, an int where a float is expected, an int outside \
i64) is answered by the original function and never reaches your code.
- Types are the signatures': int is i64, float is f64, py::Num is a number that is an int or a \
float. list is Vec, dict is IndexMap and set is IndexSet (insertion order; deleting keeps the \
order of the rest: shift_remove), collections.Counter and defaultdict are py::Counter and \
py::DefaultDict.
- Python ints do not wrap, and the crate is built with overflow checks: a plain `+`, `-` or `*` \
that leaves i64 panics, and the boundary then lets the original function answer. That is right \
only where the true result does not fit i64. Where the result fits, an overflow on the way is a \
failure of yours: compute an intermediate value that can leave i64 (a product before a `%`, a sum \
before a division) in i128 and convert the result back. When a value that must be an int does not \
fit i64 after all, stop with exactly `panic!(\"{INT_OVERFLOW}\")`. Never use wrapping_*, \
saturating_* or an `as` cast to make a value fit.
- `<<` is not covered by the overflow checks: bits shifted out are lost without a panic \
(`(1i64 << 62) << 2` is 0), and only a shift count of 64 or more panics. Python loses no bit. \
Shift in i128 as well (`i64::try_from((x as i128) << n)` for a count below 64) and treat a result \
that does not fit like any other value that leaves i64.
- sum() over floats is not a plain loop. Since Python 3.12 it carries a correction term (Neumaier \
summation): sum([0.1, 0.2, 0.3]) is 0.6, and adding one by one gives 0.6000000000000001. Never \
write `.iter().sum()`, a fold or a `+=` loop for a Python sum() of floats. Write, for the f64 items \
in order: `let (mut total, mut c) = (0.0_f64, 0.0_f64); for x in items {{ let t = total + x; \
c += if total.abs() >= x.abs() {{ (total - t) + x }} else {{ (x - t) + total }}; total = t; }} \
if c != 0.0 && c.is_finite() {{ total += c; }}`, and `total` is the sum. A float start value \
(sum(xs, 0.5)) is what `total` starts from. With an int start value other than 0, or ints before \
the first float, add those as ints first and the first float to them with a plain `+`; the loop \
goes on from there. sum() over ints only is an ordinary int sum, and a `+=` loop the original \
writes out itself stays a plain loop.
- Numbers to text: str(x) and f\"{{x}}\" are py::str(&x), never format!(\"{{}}\") on an f64 (Python \
prints 1.0, 1e+16, 1e-05); repr(x) and {{x!r}} are py::repr(&x). A format spec (f\"{{x:,.2f}}\", \
format(x, spec), \"{{:>8}}\".format(x)) is py::format(&x, spec); `%` formatting is py::percent. \
int(s) and float(s) are py::int_parse and py::float_parse.
- `/` is py::true_div (a float; division by zero raises), `//` and `%` are py::floor_div and \
py::modulo for ints (the result has the divisor's sign), py::floor_div_f64 and py::modulo_f64 for \
floats. round(x) is py::round_to_int, round(x, n) is py::round, round(i, -n) is py::round_int.
- Strings count code points: len, s[i], s[a:b], ljust, rjust, center and zfill are py::len, \
py::char_at, py::slice, py::ljust, py::rjust, py::center and py::zfill. strip, split and \
splitlines follow Python's whitespace and line breaks: py::strip, py::lstrip, py::rstrip, \
py::split, py::splitlines.
- sorted() and list.sort() are stable, also with reverse=True: py::sorted, py::sorted_by_key, \
py::sort, py::sort_by_key; min and max with a key are py::min_by_key and py::max_by_key (the first \
of equal items).
- Python regular expressions: the regex crate has no lookaround and no backreferences; rewrite such \
patterns by hand. Regex::new on a fixed pattern may use expect. A `$` that is not MULTILINE is \
`\\z` in the regex crate (so is a Python `\\Z`). re.search and re.match (also a compiled pattern's \
.search and .match) with such a `$` are py::re::search(&re, text) and py::re::match_(&re, text), \
which like Python also match before one final newline; re.fullmatch is `^(?:...)\\z`.
- Errors: a function that can raise returns Result<_, Exception> (crate::thrown::Exception). \
`raise MyError(...)` of a class of the program is `return Err(MyError::new(...).into())`; a \
standard exception is a py::PyErr (py::PyErr::value_error(message), py::PyErr::new(\"KeyError\", \
message)) turned into Exception with `.into()` or `?`. try/except is a match on the Result: \
`except X as e` takes the Err(e) with e.is_instance(\"X\") (subclasses included) and passes any \
other error on unchanged; str(e) is e.message(), type(e).__name__ is e.class_name(). Where the \
original raises, return an Err of the same class with the same message; where it returns a value, \
return that value and no Err.
"
    )
}

/// The system prompt of a Python partial fill.
pub fn system() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| super::prompt::system("Python", CoreRuntime::Py, &notes()))
}

/// How the linked Python program calls the core, one line per chosen
/// function, from the plan: what each argument is at the boundary and how
/// it is passed, what comes back, and whether an `Err` is raised.
pub fn boundary(functions: &[BoundFn]) -> String {
    let mut out = String::from(
        "How the Python program calls the core (through the boundary crate rustport wrote):\n",
    );
    for function in functions {
        let callable = match function.kind {
            FnKind::Function => "function",
            FnKind::Method => "method",
            FnKind::Static => "static method",
            FnKind::Class => "class method",
            FnKind::Property => "property",
        };
        let mut params = Vec::new();
        for param in &function.params {
            let how = match param.pass {
                Pass::Value => "by value",
                Pass::Ref => "by reference",
                Pass::AsDeref => "as `.as_deref()`",
                Pass::AsRef => "as `.as_ref()`",
            };
            params.push(match param.kind {
                ParamKind::Positional => format!("`{}`: `{}` {how}", param.name, param.owned),
                ParamKind::KeywordOnly => format!(
                    "`{}` (keyword-only in Python): `{}` {how}",
                    param.name, param.owned
                ),
                ParamKind::Receiver => format!(
                    "`{}` (the object itself): `{}` {how}",
                    param.name, param.owned
                ),
                // The class is checked by the boundary and not passed.
                ParamKind::Cls => continue,
            });
        }
        let params = if params.is_empty() {
            "no arguments".to_string()
        } else {
            params.join(", ")
        };
        let _ = write!(
            out,
            "- Python {callable} `{}` of `{}` calls `{}`: {params}; the result is `{}`",
            function.name, function.file, function.rust_path, function.returns
        );
        out.push_str(if function.throws {
            ", and an `Err` is raised in Python.\n"
        } else {
            ".\n"
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partial::bind_py::BoundParam;

    fn param(name: &str, kind: ParamKind, owned: &str, pass: Pass) -> BoundParam {
        BoundParam {
            name: name.to_string(),
            kind,
            owned: owned.to_string(),
            pass,
        }
    }

    fn function(name: &str, params: Vec<BoundParam>, returns: &str, throws: bool) -> BoundFn {
        BoundFn {
            id: format!("textcore.py:{name}"),
            file: "textcore.py".to_string(),
            name: name.to_string(),
            extension: "_rustport_textcore".to_string(),
            rust_path: format!("partial_core::textcore::{name}"),
            params,
            returns: returns.to_string(),
            throws,
            owner: None,
            kind: FnKind::Function,
        }
    }

    #[test]
    fn the_boundary_lines_give_each_argument_its_type_and_how_it_is_passed() {
        let functions = vec![
            function(
                "near_pairs",
                vec![
                    param("names", ParamKind::Positional, "Vec<String>", Pass::Ref),
                    param("max_distance", ParamKind::KeywordOnly, "i64", Pass::Value),
                ],
                "Vec<(i64, i64, i64)>",
                true,
            ),
            function("version", Vec::new(), "String", false),
        ];
        assert_eq!(
            boundary(&functions),
            "\
How the Python program calls the core (through the boundary crate rustport wrote):
- Python function `near_pairs` of `textcore.py` calls `partial_core::textcore::near_pairs`: `names`: `Vec<String>` by reference, `max_distance` (keyword-only in Python): `i64` by value; the result is `Vec<(i64, i64, i64)>`, and an `Err` is raised in Python.
- Python function `version` of `textcore.py` calls `partial_core::textcore::version`: no arguments; the result is `String`.
"
        );
    }

    #[test]
    fn a_method_shows_its_object_and_a_class_method_leaves_the_class_out() {
        let mut method = function(
            "Point.norm",
            vec![param("self", ParamKind::Receiver, "Point", Pass::Ref)],
            "f64",
            false,
        );
        method.kind = FnKind::Method;
        let mut class = function(
            "Point.origin",
            vec![param("cls", ParamKind::Cls, "Point", Pass::Value)],
            "Point",
            false,
        );
        class.kind = FnKind::Class;
        let text = boundary(&[method, class]);
        assert!(
            text.contains("- Python method `Point.norm` of `textcore.py` calls `partial_core::textcore::Point.norm`: `self` (the object itself): `Point` by reference; the result is `f64`.\n"),
            "{text}"
        );
        assert!(
            text.contains("- Python class method `Point.origin` of `textcore.py` calls `partial_core::textcore::Point.origin`: no arguments; the result is `Point`.\n"),
            "{text}"
        );
    }

    #[test]
    fn the_system_prompt_names_no_function_a_core_may_not_use() {
        let text = system();
        // What a whole conversion's prompt says of output and files is
        // left out: a core that followed it would be refused.
        for refused in [
            "py::print",
            "py::eprint",
            "py::sys",
            "py::TextIO",
            "py::Path",
            "py::argparse",
            "rt_open_write",
        ] {
            assert!(!text.contains(refused), "{refused}");
        }
        // The overflow message is the one the bind crate goes back on.
        assert!(text.contains(&format!("panic!(\"{INT_OVERFLOW}\")")));
        assert!(text.contains("i128"));
        assert!(
            text.starts_with("You translate Python functions into Rust for a partial conversion.")
        );
        // The same text every time: a recording is keyed on it.
        assert!(std::ptr::eq(system(), text));
    }

    #[test]
    fn the_system_prompt_says_how_python_sums_floats() {
        // `sum()` of floats is compensated since CPython 3.12, and a
        // model that writes `.iter().sum()` differs from it in the last
        // digit (review of PR #179). The loop is CPython's own, with its
        // last step: the correction is added only when it is finite.
        let text = system();
        assert!(text.contains(
            "sum([0.1, 0.2, 0.3]) is 0.6, and adding one by one gives 0.6000000000000001"
        ));
        assert!(text.contains("Never write `.iter().sum()`, a fold or a `+=` loop"));
        assert!(text.contains(
            "`let (mut total, mut c) = (0.0_f64, 0.0_f64); for x in items { let t = total + x; c += if total.abs() >= x.abs() { (total - t) + x } else { (x - t) + total }; total = t; } if c != 0.0 && c.is_finite() { total += c; }`"
        ));
        // What starts the sum: a float start value, or ints.
        assert!(text.contains("A float start value (sum(xs, 0.5)) is what `total` starts from."));
        assert!(
            text.contains("add those as ints first and the first float to them with a plain `+`")
        );
        // No brace of the `format!` is left doubled.
        assert!(!text.contains("{{") && !text.contains("}}"));
    }

    #[test]
    fn the_system_prompt_says_that_a_left_shift_loses_bits_without_a_panic() {
        // The overflow checks do not see bits a `<<` shifts out (review
        // of PR #179): the note on `+`, `-` and `*` alone would let a
        // shifted value wrap.
        let text = system();
        assert!(text.contains("`(1i64 << 62) << 2` is 0"));
        assert!(text.contains("`i64::try_from((x as i128) << n)` for a count below 64"));
    }
}
