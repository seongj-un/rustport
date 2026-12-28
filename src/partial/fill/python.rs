//! What a Python partial conversion adds to the fill (stage 5B): the
//! system prompt's Python part and how the boundary calls the core.

use std::borrow::Cow;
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
- sum() over floats is not a plain loop. Since Python 3.12 it keeps what each addition rounds \
away and adds it at the end (Neumaier summation): sum([0.1, 0.2, 0.3]) is 0.6, and adding one by \
one gives 0.6000000000000001. Never write `.iter().sum()`, a fold or a `+=` loop for a Python \
sum() that may add a float. Write sum(items) as py::sum(items, 0) and sum(items, start) as \
py::sum(items, start): `pub fn sum<T: Into<Num>>(items: impl IntoIterator<Item = T>, start: impl \
Into<Num>) -> Num` (.as_f64() gives an f64; the sum of no items is `start`, the int 0 when the \
original gives none). It adds an int among the floats as the Python that runs the program does: \
3.12 and 3.13 differ from 3.14 there. sum() over ints only is an ordinary int sum, and a `+=` \
loop the original writes out itself stays a plain loop.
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

/// A function's original without the type hints of its own signature:
/// what follows a parameter's `:` up to its `=` or its end, and `->` with
/// what follows it. A hint names types. The Rust signature holds them
/// already, and a module value named only there (`UserId =
/// NewType("UserId", int)` and `Names = Sequence[str]` stay values in the
/// frontend) is read by no code. Default values stay: they are computed.
///
/// The text is cut by its brackets, strings and comments, not parsed.
/// What this does not make out is given back whole, which counts a hint
/// as reading: a signature with a `lambda` or with type parameters, a
/// string or a bracket that does not end. Everything after the signature
/// stays too, so the hints of local variables and of functions inside
/// the function count as reading.
pub fn without_hints(source: &str) -> Cow<'_, str> {
    let hints = signature_hints(source.as_bytes()).unwrap_or_default();
    if hints.is_empty() {
        return Cow::Borrowed(source);
    }
    // Every range starts and ends at an ASCII character, so the pieces
    // are whole characters.
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    for (start, end) in hints {
        out.push_str(&source[at..start]);
        at = end;
    }
    out.push_str(&source[at..]);
    Cow::Owned(out)
}

/// Whether `c` can be part of a Python name. Every byte of a character
/// outside ASCII counts as one: no keyword has such a character.
fn name_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// Whether the word `word` stands at `at`, not as a part of a longer
/// name.
fn word_at(b: &[u8], at: usize, word: &[u8]) -> bool {
    b[at..].starts_with(word)
        && !b.get(at + word.len()).is_some_and(|c| name_byte(*c))
        && !(at > 0 && name_byte(b[at - 1]))
}

/// The index after the string whose first quote is at `at`: one line
/// between single quotes, any text between triple ones. A backslash takes
/// the next character with it, in a raw string as well. `None` when the
/// string does not end.
fn string_end(b: &[u8], at: usize) -> Option<usize> {
    let quote = b[at];
    let triple = b.get(at + 1) == Some(&quote) && b.get(at + 2) == Some(&quote);
    let mut i = at + if triple { 3 } else { 1 };
    loop {
        let c = *b.get(i)?;
        if c == b'\\' {
            i += 2;
        } else if c == quote && !triple {
            return Some(i + 1);
        } else if c == quote && b.get(i + 1) == Some(&quote) && b.get(i + 2) == Some(&quote) {
            return Some(i + 3);
        } else if c == b'\n' && !triple {
            return None;
        } else {
            i += 1;
        }
    }
}

/// The index of the line break that ends the comment starting at `at`,
/// or the end of the text.
fn comment_end(b: &[u8], at: usize) -> usize {
    b[at..]
        .iter()
        .position(|c| *c == b'\n')
        .map_or(b.len(), |n| at + n)
}

/// The index of the `(` that opens the parameters of the first `def` of
/// the text, which stands at the start of a line after any decorators.
/// `None` without one, or when something else than the parameters comes
/// after the name (type parameters).
fn parameters_open(b: &[u8]) -> Option<usize> {
    let blank = |at: usize| b.get(at).is_some_and(|c| *c == b' ' || *c == b'\t');
    let (mut i, mut depth, mut line_start) = (0usize, 0usize, true);
    while let Some(&c) = b.get(i) {
        if line_start && depth == 0 && !c.is_ascii_whitespace() {
            let mut at = i;
            if word_at(b, at, b"async") {
                at += b"async".len();
                while blank(at) {
                    at += 1;
                }
            }
            if word_at(b, at, b"def") {
                at += b"def".len();
                while blank(at) {
                    at += 1;
                }
                while b.get(at).is_some_and(|c| name_byte(*c)) {
                    at += 1;
                }
                while blank(at) {
                    at += 1;
                }
                return (b.get(at) == Some(&b'(')).then_some(at);
            }
        }
        match c {
            b'\'' | b'"' => {
                i = string_end(b, i)?;
                line_start = false;
                continue;
            }
            b'#' => {
                i = comment_end(b, i);
                continue;
            }
            b'\n' => line_start = true,
            b' ' | b'\t' | b'\r' => {}
            b'(' | b'[' | b'{' => {
                depth += 1;
                line_start = false;
            }
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                line_start = false;
            }
            _ => line_start = false,
        }
        i += 1;
    }
    None
}

/// Where the hints stand in the signature of the first `def` of the
/// text: byte ranges, in order. `None` when the signature is not made
/// out ([`without_hints`]).
fn signature_hints(b: &[u8]) -> Option<Vec<(usize, usize)>> {
    let open = parameters_open(b)?;
    let mut hints = Vec::new();
    // Among the parameters: the brackets open inside them, the `:` of the
    // hint being read, and whether the `=` of this parameter has come.
    let (mut depth, mut hint, mut default) = (0usize, None::<usize>, false);
    let mut i = open + 1;
    let close = loop {
        let c = *b.get(i)?;
        match c {
            b'\'' | b'"' => {
                i = string_end(b, i)?;
                continue;
            }
            b'#' => {
                i = comment_end(b, i);
                continue;
            }
            // A default value `lambda a, b: a` has a `,` and a `:` of
            // its own.
            b'l' if word_at(b, i, b"lambda") => return None,
            b'(' | b'[' | b'{' => depth += 1,
            b')' if depth == 0 => {
                hints.extend(hint.take().map(|start| (start, i)));
                break i;
            }
            b')' | b']' | b'}' => depth = depth.checked_sub(1)?,
            b',' if depth == 0 => {
                hints.extend(hint.take().map(|start| (start, i)));
                default = false;
            }
            b'=' if depth == 0 => {
                hints.extend(hint.take().map(|start| (start, i)));
                default = true;
            }
            b':' if depth == 0 && hint.is_none() && !default => hint = Some(i),
            _ => {}
        }
        i += 1;
    };
    // `-> hint`, up to the colon that ends the signature.
    let mut i = close + 1;
    while b.get(i).is_some_and(|c| *c == b' ' || *c == b'\t') {
        i += 1;
    }
    if b[i..].starts_with(b"->") {
        let start = i;
        let mut depth = 0usize;
        i += 2;
        loop {
            let c = *b.get(i)?;
            match c {
                b'\'' | b'"' => {
                    i = string_end(b, i)?;
                    continue;
                }
                b'#' => {
                    i = comment_end(b, i);
                    continue;
                }
                b'l' if word_at(b, i, b"lambda") => return None,
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.checked_sub(1)?,
                b':' if depth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        hints.push((start, i));
    }
    Some(hints)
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
        // digit (review of PR #179). The runtime adds as CPython does
        // (`py::sum`, issue #188). Its outline leaves that function out,
        // so the prompt gives the signature: the runtime's own, the one a
        // whole conversion's prompt names.
        let text = system();
        assert!(text.contains(
            "sum([0.1, 0.2, 0.3]) is 0.6, and adding one by one gives 0.6000000000000001"
        ));
        assert!(text.contains("Never write `.iter().sum()`, a fold or a `+=` loop"));
        assert!(text.contains(
            "Write sum(items) as py::sum(items, 0) and sum(items, start) as py::sum(items, start): `pub fn sum<"
        ));
        let signature = "pub fn sum<T: Into<Num>>(items: impl IntoIterator<Item = T>, start: impl Into<Num>) -> Num";
        assert!(text.contains(&format!("`{signature}` (.as_f64() gives an f64;")));
        let runtime = include_str!("../../skeleton/runtime_py/mod.rs");
        assert!(runtime.contains(&format!("\n{signature} {{\n")));
        assert!(crate::fill::prompt::PY_FLOAT_SUM.contains(&format!("`{signature}`")));
        // What depends on the version is the runtime's to follow (the
        // bind crate tells it which Python loaded the core).
        assert!(
            text.contains(
                "It adds an int among the floats as the Python that runs the program does"
            )
        );
        // The loop a model had to write out before the runtime had the
        // function is gone.
        assert!(!text.contains("let (mut total, mut c)"));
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

    #[test]
    fn the_hints_of_a_signature_are_taken_out_and_nothing_else() {
        let cut = |source: &str| without_hints(source).into_owned();
        // Parameters, a default value after a hint, and the result.
        assert_eq!(
            cut(
                "def f(a: UserId, b: Names = DEFAULT, *rest: int, **more) -> Names:\n    return wrap(a)\n"
            ),
            "def f(a, b= DEFAULT, *rest, **more) :\n    return wrap(a)\n"
        );
        // Decorators and `async`, a signature over several lines with a
        // comment, hints that hold brackets, a string and a colon.
        assert_eq!(
            cut(
                "@cached(TABLE)\nasync def f(\n    a: Dict[str, \"Na:mes\"],  # the key: a name\n    b: Callable[[int], str] = len,\n) -> Optional[Names]:\n    pass\n"
            ),
            "@cached(TABLE)\nasync def f(\n    a,  # the key: a name\n    b= len,\n) :\n    pass\n"
        );
        // A method, indented as in its file; a default value that is a
        // string with a parenthesis and a colon, and one that compares.
        assert_eq!(
            cut("    def m(self, a: Names = \"):\", b=X == 1):\n        pass\n"),
            "    def m(self, a= \"):\", b=X == 1):\n        pass\n"
        );
        // A text outside ASCII is cut between whole characters.
        assert_eq!(
            cut("def 이름(값: 이름들 = 기본) -> 이름들:\n    return 값\n"),
            "def 이름(값= 기본) :\n    return 값\n"
        );
    }

    #[test]
    fn a_text_whose_signature_has_no_hint_or_is_not_made_out_stays_whole() {
        for whole in [
            // Nothing to take out. What the body annotates stays: a local
            // variable, a function inside the function.
            "def f(x, y=LIMIT):\n    return x\n",
            "def f(x):\n    total: Names = []\n    def g(y: Names) -> int:\n        return 1\n    return g(x)\n",
            // A lambda among the default values has a `,` and a `:` of
            // its own; type parameters come before the parameters.
            "def f(a: Names, key=lambda a, b: TABLE[a]) -> int:\n    pass\n",
            "def f[T: Names](a: T) -> T:\n    return a\n",
            // No `def`.
            "f = lambda a: Names\n",
            "class C:\n    x: Names = 1\n",
            "",
            // A string or a bracket that does not end, a text cut short.
            "def f(a: \"Names) -> int:\n    pass\n",
            "def f(a: Dict[str, int) -> int:\n    pass\n",
            "def f(a: int",
            "def f(a: int) -> Dict[str",
        ] {
            assert!(matches!(without_hints(whole), Cow::Borrowed(_)), "{whole}");
        }
        // A longer name that only starts with `lambda` or `def` is a name.
        assert_eq!(
            without_hints("def f(lambdas: Names = defs):\n    pass\n"),
            "def f(lambdas= defs):\n    pass\n"
        );
    }
}
