"""rustport's Python frontend (docs/ir.md, docs/convert-python.md).

    python3 -I -B extract.py <src> [--observed <file>] [--entry <file>]

Reads every .py file under <src> with `ast` and `symtable` only (no third
party type checker) and writes the intermediate representation as JSON on
stdout. Types come from the type hints; with `--observed` (the type names
`observe.py` wrote while the cases ran) a parameter or return without a
hint takes the types seen, and a hint the run disagrees with is kept and
reported in `notes`. Constructs outside the v1 range are listed in
`unsupported` with their position, never dropped. `--entry` is the file of
<src> the program starts from: `outside_uses` lists what the code it reaches
uses and the converted program would not have.
"""

import ast
import builtins
import datetime
import itertools
import json
import keyword
import os
import re
import string
import sys
import symtable

try:
    from re import _constants as REGEX_CONSTANTS, _parser as REGEX_PARSER
except ImportError:  # Python before 3.11
    import sre_constants as REGEX_CONSTANTS, sre_parse as REGEX_PARSER

# `python3 -I` leaves the folder of the script out.
sys.path.insert(0, os.path.dirname(os.path.realpath(__file__)))
from source_dirs import is_source_dir, shown_dir

SCHEMA_VERSION = 2
EXCERPT_CHARS = 120
LONG_NAME = re.compile(rf"([\w.]{{{EXCERPT_CHARS}}})[\w.]+")

# Standard modules in the v1 range (docs/convert-python.md).
SUPPORTED_MODULES = {
    "__future__", "argparse", "sys", "json", "csv", "math", "re", "collections",
    "collections.abc", "dataclasses", "enum", "typing", "pathlib", "itertools",
    "functools",
}

# Decorators the skeleton knows; any other is listed as unsupported.
KNOWN_DECORATORS = {
    "dataclass", "property", "staticmethod", "classmethod", "cache", "lru_cache",
    "total_ordering", "setter",
}

# Built-in exceptions and the class each derives from.
BUILTIN_EXCEPTIONS = {
    "BaseException": None,
    "SystemExit": "BaseException",
    "KeyboardInterrupt": "BaseException",
    "GeneratorExit": "BaseException",
    "Exception": "BaseException",
    "ArithmeticError": "Exception",
    "ZeroDivisionError": "ArithmeticError",
    "OverflowError": "ArithmeticError",
    "AssertionError": "Exception",
    "AttributeError": "Exception",
    "EOFError": "Exception",
    "ImportError": "Exception",
    "ModuleNotFoundError": "ImportError",
    "LookupError": "Exception",
    "IndexError": "LookupError",
    "KeyError": "LookupError",
    "NameError": "Exception",
    "OSError": "Exception",
    "FileExistsError": "OSError",
    "FileNotFoundError": "OSError",
    "IsADirectoryError": "OSError",
    "NotADirectoryError": "OSError",
    "PermissionError": "OSError",
    "RuntimeError": "Exception",
    "NotImplementedError": "RuntimeError",
    "RecursionError": "RuntimeError",
    "StopIteration": "Exception",
    "TypeError": "Exception",
    "ValueError": "Exception",
    "UnicodeError": "ValueError",
    "UnicodeDecodeError": "UnicodeError",
    "UnicodeEncodeError": "UnicodeError",
    "json.JSONDecodeError": "ValueError",
    "csv.Error": "Exception",
    "argparse.ArgumentError": "Exception",
    "argparse.ArgumentTypeError": "Exception",
}
# Other names of a built-in exception class (`IOError is OSError`).
EXCEPTION_ALIASES = {"IOError": "OSError", "EnvironmentError": "OSError"}
# Exceptions an operator raises, counted only where some `except` in the
# program names them (or a base of them): a subscript (`d[k]`, `xs[i]`)
# and a division (`/`, `//`, `%`).
LOOKUP_ERRORS = {"KeyError", "IndexError"}
DIVISION_ERRORS = {"ZeroDivisionError"}
# Method names of str, list, dict, set, files and the runtime readers: a
# call to one on a receiver of unknown class is not taken for a project
# method of the same name.
BUILTIN_METHOD_NAMES = {
    "append", "extend", "insert", "pop", "remove", "clear", "sort", "reverse", "copy", "count", "index",
    "get", "items", "keys", "values", "update", "setdefault", "popitem", "add", "discard", "union",
    "intersection", "difference", "issubset", "issuperset", "split", "rsplit", "splitlines", "strip",
    "lstrip", "rstrip", "join", "format", "lower", "upper", "title", "capitalize", "casefold",
    "startswith", "endswith", "replace", "find", "rfind", "encode", "decode", "ljust", "rjust", "center",
    "zfill", "isdigit", "isalpha", "isalnum", "isspace", "isupper", "islower", "partition", "rpartition",
    "read", "readline", "readlines", "write", "writelines", "close", "flush", "seek", "tell",
    "writerow", "writerows", "writeheader", "most_common", "total", "elements", "subtract",
    "parse_args", "add_argument", "add_subparsers", "add_parser", "set_defaults", "error", "print_help",
    "print_usage", "exists", "is_file", "is_dir",
    "read_text", "write_text", "open", "resolve", "with_suffix", "group", "groups", "match", "search",
    "fullmatch", "sub", "findall", "finditer",
}
MODULE_EXCEPTIONS = {
    ("json", "JSONDecodeError"): "json.JSONDecodeError",
    ("csv", "Error"): "csv.Error",
    ("argparse", "ArgumentError"): "argparse.ArgumentError",
    ("argparse", "ArgumentTypeError"): "argparse.ArgumentTypeError",
}

# Standard calls known to raise, by (module or None for builtins, name).
RAISING_CALLS = {
    (None, "float"): ["ValueError"],
    (None, "int"): ["ValueError"],
    (None, "open"): ["OSError"],
    (None, "input"): ["EOFError"],
    (None, "next"): ["StopIteration"],
    ("json", "loads"): ["json.JSONDecodeError"],
    ("json", "load"): ["json.JSONDecodeError"],
    ("math", "sqrt"): ["ValueError"],
    ("math", "log"): ["ValueError"],
    ("math", "log2"): ["ValueError"],
    ("math", "log10"): ["ValueError"],
    ("math", "acos"): ["ValueError"],
    ("math", "asin"): ["ValueError"],
    ("os", "mkdir"): ["OSError"],
    ("os", "makedirs"): ["OSError"],
    ("os.path", "getsize"): ["OSError"],
    ("time", "sleep"): ["ValueError", "OverflowError"],
    ("datetime", "date"): ["ValueError"],
    ("datetime.date", "fromisocalendar"): ["ValueError"],
    ("datetime.date", "fromisoformat"): ["ValueError"],
    ("datetime.date", "fromordinal"): ["ValueError"],
    ("operator", "indexOf"): ["ValueError"],
}
# Those that raise as `xs.pop()` and `a / b` do: it counts where a handler of
# the program names it.
RAISING_IF_CAUGHT = {
    ("heapq", "heappop"): {"IndexError"},
    ("heapq", "heapreplace"): {"IndexError"},
    ("operator", "floordiv"): DIVISION_ERRORS,
    ("operator", "getitem"): LOOKUP_ERRORS,
    ("operator", "mod"): DIVISION_ERRORS,
    ("operator", "truediv"): DIVISION_ERRORS,
}
# Methods known to raise, by name, on any receiver: file and path access.
RAISING_METHODS = {
    "read_text": ["OSError", "UnicodeDecodeError"],
    "write_text": ["OSError"],
    "read_bytes": ["OSError"],
    "write_bytes": ["OSError"],
    "mkdir": ["OSError"],
    "unlink": ["OSError"],
    "rename": ["OSError"],
    "iterdir": ["OSError"],
}
# Standard calls that call a function given to them, before they return or
# while what they return is read: its position (None: only by keyword) and
# its keyword. Not `defaultdict(int)`, which gives `int` nothing to read,
# nor `add_argument(type=int)`, whose errors argparse takes.
CALLERS = {
    (None, "map"): (0, None),
    (None, "filter"): (0, None),
    (None, "sorted"): (None, "key"),
    (None, "min"): (None, "key"),
    (None, "max"): (None, "key"),
    ("bisect", "bisect"): (None, "key"),
    ("bisect", "bisect_left"): (None, "key"),
    ("bisect", "bisect_right"): (None, "key"),
    ("bisect", "insort"): (None, "key"),
    ("bisect", "insort_left"): (None, "key"),
    ("bisect", "insort_right"): (None, "key"),
    ("functools", "cmp_to_key"): (0, "mycmp"),
    ("functools", "reduce"): (0, None),
    ("heapq", "merge"): (None, "key"),
    ("heapq", "nlargest"): (2, "key"),
    ("heapq", "nsmallest"): (2, "key"),
    ("itertools", "accumulate"): (1, "func"),
    ("itertools", "dropwhile"): (0, None),
    ("itertools", "filterfalse"): (0, None),
    ("itertools", "groupby"): (1, "key"),
    ("itertools", "starmap"): (0, None),
    ("itertools", "takewhile"): (0, None),
    ("re", "sub"): (1, "repl"),
    ("re", "subn"): (1, "repl"),
}
# The same for methods, on any receiver: a compiled pattern's, a list's.
CALLER_METHODS = {"sub": (0, "repl"), "subn": (0, "repl"), "sort": (None, "key")}
# File operations no runtime function does in v1 (the runtime changes
# files only with open(p, "w"/"a"/"x"), Path.write_text and Path.mkdir):
# marked unsupported with this construct, and convert stops before any
# model call. Path methods count only on a receiver known to be a Path.
FILE_OPERATION_OUTSIDE_V1 = "file operation outside the v1 range"

# Issue #50: `re` calls the regex crate cannot match like Python.
REGEX_OUTSIDE_V1 = "regular expression outside the v1 range"
# `re` functions that take a pattern, and the position of their `flags`.
REGEX_FLAGS_AT = {
    "compile": 1, "search": 2, "match": 2, "fullmatch": 2, "findall": 2,
    "finditer": 2, "split": 3, "sub": 4, "subn": 4,
}


# Issue #135: a Python str may hold a surrogate code point (`"\ud800"`;
# also both halves of a pair written as two escapes, `"\ud83d\ude00"`,
# which Python does not join). No Rust `String` and no JSON text holds one,
# so a string constant with one is marked, its value stays out of the
# intermediate representation, and convert stops. The same for a source
# file whose name is not UTF-8: it is not read.
UNPAIRED_SURROGATE = "unpaired surrogate"
UNPAIRED_SURROGATE_IN_TEXT = f"{UNPAIRED_SURROGATE} in a string (a Rust String cannot hold it)"
SURROGATE = re.compile("[\ud800-\udfff]")


def json_text(value):
    """`value` as JSON, any surrogate left in it written out as the text
    `\\ud800`. Values with one are left out before (`json_literal`), so only
    text to read has one: a file's name, a message of `re`, the format part
    of an f-string (which `ast.unparse` writes as it is)."""
    text = json.dumps(value, ensure_ascii=False)
    return SURROGATE.sub(lambda m: f"\\\\u{ord(m[0]):04x}", text)


def surrogate_in(node):
    """Whether AST node `node` is a string constant with a surrogate."""
    return isinstance(node, ast.Constant) and isinstance(node.value, str) and SURROGATE.search(node.value) is not None


REGEX_SEARCH_USES = {"search", "match"}
# How `regex_difference`'s reasons for such a `$` start.
REGEX_DOLLAR = "$ without MULTILINE"

# Stands for the text of a `re.escape(...)` part when a pattern is checked
# (a private-use character no pattern needs): a run of plain characters of
# any length that may end with a newline (review of #57).
ESCAPE_MARK = "\ue000"

# Issue #59: str methods whose result on fixed texts the frontend computes
# (with CPython itself) to read a pattern built from constants, and the
# limits of what it computes.
STR_METHODS = {
    "replace", "join", "format", "upper", "lower", "casefold", "title", "capitalize", "swapcase",
    "strip", "lstrip", "rstrip", "removeprefix", "removesuffix", "ljust", "rjust", "center", "zfill",
}
STATIC_VALUES_MAX = 64
STATIC_TEXT_MAX = 100_000
# All the texts one run computes, together (review of #57): each is at most
# STATIC_TEXT_MAX, but a module of many constants each built to that size
# would otherwise hold them all.
STATIC_TEXT_TOTAL = 8_000_000
static_text_used = [0]


def combine(parts, fn):
    """`fn` of every combination of the parts' values (each part a tuple of
    values, or None when it is not fixed), without repeats; None when a
    part or a result is not fixed, a text passes STATIC_TEXT_MAX, there
    are more than STATIC_VALUES_MAX combinations, or the texts computed so
    far pass STATIC_TEXT_TOTAL. `fn` bounds the length of a text before it
    builds it (`text_bound`), so a text past the limit is never made."""
    if any(p is None for p in parts):
        return None
    count = 1
    for p in parts:
        count *= len(p)
    if count > STATIC_VALUES_MAX:
        return None
    found = []
    for combo in itertools.product(*parts):
        value = fn(*combo)
        if value is None or (isinstance(value, str) and len(value) > STATIC_TEXT_MAX):
            return None
        if isinstance(value, str):
            static_text_used[0] += len(value)
            if static_text_used[0] > STATIC_TEXT_TOTAL:
                return None
        if value not in found:
            found.append(value)
    return tuple(found)


def joined(texts):
    """The texts joined, when the result stays within STATIC_TEXT_MAX
    (counted before it is built), else None."""
    if sum(len(t) for t in texts) > STATIC_TEXT_MAX:
        return None
    return "".join(texts)


def rendered_max(value, seen):
    """At least the length of str(), repr() and ascii() of a fixed value: a
    text, a list of texts, or a number (|n| <= STATIC_TEXT_MAX). `seen`
    keeps the result per text object, as a list may name one text many
    times."""
    if isinstance(value, str):
        if id(value) not in seen:
            seen[id(value)] = len(ascii(value))  # the longest of the three
        return seen[id(value)]
    if isinstance(value, (list, tuple)):
        return 2 + sum(rendered_max(v, seen) + 2 for v in value)
    # A number: the digits of the largest float (`%f` of 1e308 is 316
    # characters) with signs, separators and an exponent.
    return 600


def text_bound(text, method, args):
    """An upper bound on the length of `text.method(*args)` (`text %
    args[0]` for "%"), worked out without building it (review of #57: a
    join of one 100 000-character constant 10 000 times took gigabytes
    before its length was checked), or None when this cannot bound it."""
    seen = {}
    if method == "join":
        items = args[0] if args else ()
        if isinstance(items, str):
            return len(items) + len(text) * max(len(items) - 1, 0)  # one item per character
        if not isinstance(items, (list, tuple)):
            return 0  # join refuses it
        return sum(len(i) for i in items if isinstance(i, str)) + len(text) * max(len(items) - 1, 0)
    if method == "replace":
        if len(args) < 2 or not all(isinstance(a, str) for a in args[:2]):
            return len(text)  # replace refuses it
        return len(text) + (text.count(args[0]) if args[0] else len(text) + 1) * len(args[1])
    if method in ("ljust", "rjust", "center", "zfill"):
        width = args[0] if args and type(args[0]) is int else 0
        return max(len(text), width)
    if method in ("upper", "lower", "casefold", "title", "capitalize", "swapcase"):
        return 3 * len(text)  # a character may change into three ("ΐ".upper())
    if method in ("strip", "lstrip", "rstrip", "removeprefix", "removesuffix"):
        return len(text)
    widths = [int(d) for d in re.findall(r"\d+", text)]
    if method == "%":
        values = args[0] if isinstance(args[0], tuple) else (args[0],)
        widths += [abs(v) for v in values if type(v) is int]  # `%*s` takes its width from one
        field = max((rendered_max(v, seen) for v in values), default=0) + max(widths, default=0)
        return len(text) + text.count("%") * field
    if method == "format":
        try:
            fields = list(string.Formatter().parse(text))
        except ValueError:
            return 0  # format refuses it
        longest = max((rendered_max(v, seen) for v in args), default=0)
        total = 0
        for literal, name, spec, _ in fields:
            total += len(literal)
            if name is None:
                continue
            if "." in name or "{" in (spec or ""):
                return None  # an attribute (`{0.__doc__}`) or a width from an argument
            total += longest + max(widths, default=0)
        return total
    return None


def text_op(text, method, args):
    """`text.method(*args)` (`text % args[0]` for "%") when the result is a
    text of bounded size, else None. The size is bounded before the text
    is built (`text_bound`)."""
    if not isinstance(text, str):
        return None
    if any(type(a) in (int, float) and abs(a) > STATIC_TEXT_MAX for a in args):
        return None
    if method in ("%", "format") and re.search(r"\d{6,}", text):
        return None  # a field width past the limit
    bound = text_bound(text, method, args)
    if bound is None or bound > STATIC_TEXT_MAX:
        return None
    try:
        value = text % args[0] if method == "%" else getattr(text, method)(*args)
    except (TypeError, ValueError, KeyError, IndexError, AttributeError, OverflowError):
        return None
    return value if isinstance(value, str) else None


def bound_name(node):
    """The name AST node `node` itself binds, or None: an assignment or
    `del` target, `except ... as`, an import, a definition, a match
    capture."""
    if isinstance(node, ast.Name):
        return node.id if isinstance(node.ctx, (ast.Store, ast.Del)) else None
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef, ast.ExceptHandler, ast.MatchAs, ast.MatchStar)):
        return node.name
    if isinstance(node, ast.MatchMapping):
        return node.rest
    if isinstance(node, ast.alias):
        return node.asname or node.name.split(".")[0]
    return None


def binds(node, name):
    """Whether AST node `node` itself binds `name` (`bound_name`)."""
    return bound_name(node) == name


# Library functions and dunders that read an attribute by a name given at
# run time (review of #65): a module using one may reach any class
# attribute without naming it.
ATTRIBUTE_READERS = {"attrgetter", "getmembers", "getmembers_static", "getattr_static", "__getattribute__"}


# The nodes that open a scope of their own (symtable blocks).
SCOPE_KINDS = (
    ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef,
    ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp,
)


def runs_outside(scope, child):
    """Whether `child`, a child node of scope node `scope`, runs in the
    code around the scope, not in it (issue #62): a function's or a
    lambda's parameter list (defaults, annotations) and return annotation,
    decorators, a class's bases and keywords. `def m(self, x=P)` in a
    class body reads the class's `P`, not a name of `m`."""
    if isinstance(scope, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)):
        if child is scope.args or child is getattr(scope, "returns", None):
            return True
    if isinstance(scope, ast.ClassDef) and any(child is b for b in scope.bases + scope.keywords):
        return True
    return any(child is d for d in getattr(scope, "decorator_list", ()))


def objects_class(node):
    """Whether expression `node` is an object's class as found at run time,
    whichever class it is: `type(x)` or `x.__class__`."""
    if isinstance(node, ast.Call):
        return (isinstance(node.func, ast.Name) and node.func.id == "type"
                and len(node.args) == 1 and not node.keywords)
    return isinstance(node, ast.Attribute) and node.attr == "__class__"


def is_private(name):
    """Whether Python keeps the attribute `name` of each class apart, as
    `_Class__name`."""
    return name.startswith("__") and not name.endswith("__")


def first_parameter(function):
    """The name of the first parameter, the `self` of a method, also of `def
    put(self, /, n)`; None when it has none."""
    return next((a.arg for a in function.args.posonlyargs + function.args.args), None)


def sets_globals(node):
    """Whether `node` changes the module's names through `globals()`:
    `globals()["MODE"] = 5`, `del globals()["MODE"]`,
    `globals().update(MODE=5)`."""
    if isinstance(node, ast.Subscript) and isinstance(node.ctx, (ast.Store, ast.Del)):
        names = node.value
    elif isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and node.func.attr in NAMESPACE_WRITES:
        names = node.func.value
    else:
        return False
    return isinstance(names, ast.Call) and isinstance(names.func, ast.Name) and names.func.id == "globals"


def attribute_set_of(node):
    """The object whose attribute `setattr(x, ..)` or `delattr(x, ..)`
    call `node` changes, else None."""
    if (isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id in ("setattr", "delattr")
            and node.args and not isinstance(node.args[0], ast.Starred)):
        return node.args[0]
    return None


def spans(outer, node):
    """Whether node `node` lies within node `outer`'s source span."""
    return ((outer.lineno, outer.col_offset) <= (node.lineno, node.col_offset)
            and (node.end_lineno, node.end_col_offset) <= (outer.end_lineno, outer.end_col_offset))


def regex_difference(text, flags, use="other"):
    """(why, helper) for pattern `text` used by `use`: "search" (re.search
    and re.match), "fullmatch", or "other" (findall, finditer, split, sub,
    subn). `why` says why the regex crate cannot match it like Python, or
    is None: Python refuses it, it uses what the crate lacks, or a `$`
    that is not MULTILINE (Python's matches before a final newline too)
    where the crate's `\\z` cannot stand for it. `helper` is True when the
    converted code must call py::re::search or py::re::match_, which run
    the pattern with `\\z` on the text and on the text without one final
    newline (issue #57).

    A `$` nothing of the pattern follows is fine with "fullmatch" (the end
    of the text either way) and, with "search", when one of these holds
    (issue #57; each gives Python's match, span and group spans):
      A. it is in no alternative (`|`) at any level, and the last
         character the pattern consumes before it can never be a newline
         (`^(\\w+)\\s+(\\w+)$`, `^[^=]+=.*$`);
      B. right before it, a greedy unbounded repeat of one character that
         matches a newline (`\\s*$`, `[^:]+$`);
      C. it is the last alternative of a group, alone, after an
         alternative of one character that matches a newline
         (`(?:\\s|$)`);
      D. the pattern has a `re.escape` part (ESCAPE_MARK, whose text may
         end with a newline, so A does not hold right after it) and is all
         of one width with no choice (`re.escape(x) + "$"`).
    Anything else stops: a bounded or lazy repeat before it (`\\s?$`,
    `\\s*?$`), `$` as an earlier alternative (`(?:$|\\s)`), and `\\Z` in a
    pattern that needs the helper (it would match before the newline)."""
    try:
        parsed = REGEX_PARSER.parse(text, flags)
    except re.error as exc:
        return f"a pattern Python refuses ({exc.msg})", False
    c = REGEX_CONSTANTS
    lacking = {
        c.ASSERT: "lookaround", c.ASSERT_NOT: "lookaround",
        c.GROUPREF: "backreference", c.GROUPREF_EXISTS: "conditional group",
    }
    for name, why in (("ATOMIC_GROUP", "atomic group"), ("POSSESSIVE_REPEAT", "possessive repeat")):
        if hasattr(c, name):
            lacking[getattr(c, name)] = why
    with_newline = {
        getattr(c, n) for n in (
            "CATEGORY_SPACE", "CATEGORY_NOT_DIGIT", "CATEGORY_NOT_WORD", "CATEGORY_LINEBREAK",
            "CATEGORY_UNI_SPACE", "CATEGORY_UNI_NOT_DIGIT", "CATEGORY_UNI_NOT_WORD",
            "CATEGORY_UNI_LINEBREAK", "CATEGORY_LOC_NOT_WORD",
        ) if hasattr(c, n)
    }
    without_newline = {
        getattr(c, n) for n in (
            "CATEGORY_DIGIT", "CATEGORY_NOT_SPACE", "CATEGORY_WORD", "CATEGORY_NOT_LINEBREAK",
            "CATEGORY_UNI_DIGIT", "CATEGORY_UNI_NOT_SPACE", "CATEGORY_UNI_WORD",
            "CATEGORY_UNI_NOT_LINEBREAK", "CATEGORY_LOC_WORD",
        ) if hasattr(c, n)
    }

    def newline_in(op, av, dotall):
        """Whether the one-character item matches "\\n": True, False, or
        None when this does not know the item (a `re.escape` part, whose
        text may end with one)."""
        if op == c.LITERAL:
            return None if av == ord(ESCAPE_MARK) else av == 10
        if op == c.NOT_LITERAL:
            return av != 10
        if op == c.ANY:
            return dotall
        if op != c.IN:
            return None
        negate = hit = False
        for o, a in av:
            if o == c.NEGATE:
                negate = True
            elif o == c.LITERAL and a == ord(ESCAPE_MARK):
                return None  # `(?:a|{re.escape(x)})` is parsed into a class
            elif o == c.LITERAL:
                hit = hit or a == 10
            elif o == c.RANGE:
                hit = hit or a[0] <= 10 <= a[1]
            elif o == c.CATEGORY and a in with_newline:
                hit = True
            elif not (o == c.CATEGORY and a in without_newline):
                return None
        return hit != negate

    def ends(items, dotall):
        """(whether the last character the items consume may be a newline:
        True, False or None for unknown; whether they may consume none)."""
        for op, av in reversed(list(items)):
            if op in (c.LITERAL, c.NOT_LITERAL, c.ANY, c.IN):
                newline, empty = newline_in(op, av, dotall), False
            elif op == c.AT:
                newline, empty = False, True
            elif op == c.SUBPATTERN:
                _, add, delete, sub = av
                newline, empty = ends(sub, bool((dotall or add & re.S) and not delete & re.S))
            elif op == c.BRANCH:
                found = [ends(alt, dotall) for alt in av[1]]
                newline = True if any(f[0] is True for f in found) else None if any(f[0] is None for f in found) else False
                empty = any(f[1] for f in found)
            elif op in (c.MAX_REPEAT, c.MIN_REPEAT):
                newline, empty = ends(av[2], dotall)
                newline, empty = (newline if av[1] else False), (av[0] == 0 or empty)
            else:
                newline, empty = None, True
            if newline is not False:
                return newline, False
            if not empty:
                return False, False
        return False, True

    def one_newline(alt, dotall):
        """Whether alternative `alt` is one character (or a greedy repeat
        of one that may run once) matching a newline."""
        if len(alt) != 1:
            return False
        op, av = alt[0]
        if op == c.MAX_REPEAT and av[0] <= 1 <= av[1] and len(av[2]) == 1:
            op, av = av[2][0]
        return newline_in(op, av, dotall) is True

    def dollar_fits(items, i, dotall, outer, in_branch, branch):
        if i > 0:
            op, av = items[i - 1]
            if op == c.MAX_REPEAT and av[1] == c.MAXREPEAT and len(av[2]) == 1 and newline_in(*av[2][0], dotall) is True:
                return True  # B
        if len(items) == 1 and branch is not None:
            alts, k = branch
            if k == len(alts) - 1 and any(one_newline(alt, dotall) for alt in alts[:k]):
                return True  # C
        if in_branch:
            return False
        newline, empty = ends(items[:i], dotall)
        for seq, j, d in reversed(outer):
            if newline is not False or not empty:
                break
            newline, empty = ends(seq[:j], d)
        return newline is False  # A

    def fixed(items):
        """Whether every way through the items has the same width and no
        choice: one-character items, assertions, groups of those and `{n}`
        repeats, no alternative and no other repeat."""
        for op, av in items:
            if op in (c.LITERAL, c.NOT_LITERAL, c.ANY, c.IN, c.AT):
                continue
            if op == c.SUBPATTERN and fixed(av[3]):
                continue
            if op in (c.MAX_REPEAT, c.MIN_REPEAT) and av[0] == av[1] and fixed(av[2]):
                continue
            return False
        return True

    # D (review of #57): a pattern with a `re.escape` part (plain
    # characters, any of which may be a newline) passes A only when the
    # last character before `$` is known; otherwise only when the whole
    # pattern is of one width with no choice (`re.escape(x) + "$"`,
    # `^{re.escape(x)}$`): a match then ends at the end of the text or
    # right before its final newline, never both from one start, so the
    # helper's earlier start is Python's match. Not with a `|` anywhere:
    # the parser turns `(?:{re.escape(a)}|\n)` into a class of one width
    # and factors `(?:{re.escape(a)}x|{re.escape(b)}y)`, while the real
    # parts may differ in length.
    escaped = ESCAPE_MARK in text and "|" not in text and fixed(parsed)
    helper = False
    end_string = False

    # `tail`: nothing of the pattern follows these items (a repeat's body
    # may run again, so it never is). `outer`: the enclosing sequences as
    # (items, index, dotall); `in_branch`: inside an alternative at some
    # level (A then fails: a path through an earlier choice that ends
    # before the newline may come first, `.+(?:\b|$)`); `branch`:
    # (alternatives, k) for alternative k of a group.
    def walk(items, multiline, dotall, tail, outer, in_branch, branch):
        nonlocal helper, end_string
        items = list(items)
        for i, (op, av) in enumerate(items):
            last = tail and i == len(items) - 1
            if op in lacking:
                return lacking[op]
            if op == c.AT and av == c.AT_END_STRING:
                end_string = True
            if op == c.AT and av == c.AT_END and not multiline:
                if not last or use == "other":
                    return "$ without MULTILINE"
                if use == "search":
                    if not (dollar_fits(items, i, dotall, outer, in_branch, branch) or escaped):
                        return "$ without MULTILINE"
                    helper = True
            why = None
            inner = outer + [(items, i, dotall)]
            if op == c.SUBPATTERN:
                _, add, delete, sub = av
                why = walk(
                    sub, bool((multiline or add & re.M) and not delete & re.M),
                    bool((dotall or add & re.S) and not delete & re.S), last, inner, in_branch, None,
                )
            elif op == c.BRANCH:
                alts = av[1]
                for k, alt in enumerate(alts):
                    why = walk(alt, multiline, dotall, last, inner, True, (alts, k))
                    if why:
                        break
            elif op in (c.MAX_REPEAT, c.MIN_REPEAT):
                why = walk(av[2], multiline, dotall, False, inner, False, None)
            if why:
                return why
        return None

    state = parsed.state.flags
    why = walk(parsed, bool(state & re.M), bool(state & re.S), True, [], False, None)
    if why is None and helper and end_string:
        why = "$ without MULTILINE next to \\Z"
    return why, helper and why is None


# Issue #182: a pattern with a `$` that is not MULTILINE written for the
# runtime's `py::pattern::Pattern`, which gives Python's own match for it in
# every method. The methods, and those that look for one match after another.
PATTERN_METHODS = {"search", "match", "fullmatch", "findall", "finditer", "split", "sub", "subn"}
PATTERN_REPEATED = {"findall", "finditer", "split", "sub", "subn"}
# Characters written as they are in a translated pattern, outside and inside
# a class; every other one is escaped or given by its number.
REGEX_PLAIN = set(string.ascii_letters + string.digits + " _:,;=/@%!'<>")
# A Python category as a class of the regex crate: (of `str` patterns, with
# re.ASCII). `[\s\x1c-\x1f]`: `str.isspace` counts four separators the
# crate's `\s` (White_Space) does not; `\w` is `str.isalnum` or `_`, without
# the marks the crate's `\w` counts.
REGEX_CATEGORIES = {
    "CATEGORY_DIGIT": (r"\p{Nd}", "[0-9]"),
    "CATEGORY_NOT_DIGIT": (r"\P{Nd}", "[^0-9]"),
    "CATEGORY_SPACE": (r"[\s\x1c-\x1f]", r"[\t-\r ]"),
    "CATEGORY_NOT_SPACE": (r"[^\s\x1c-\x1f]", r"[^\t-\r ]"),
    "CATEGORY_WORD": (r"[\p{L}\p{N}_]", "[0-9A-Za-z_]"),
    "CATEGORY_NOT_WORD": (r"[^\p{L}\p{N}_]", "[^0-9A-Za-z_]"),
}
every_character = []


class NotCarried(Exception):
    """Why a pattern cannot be written for `py::pattern::Pattern`."""


def regex_character(code):
    """The character of number `code` in a translated pattern."""
    if 0xD800 <= code <= 0xDFFF:
        raise NotCarried("a surrogate")
    char = chr(code)
    if char in REGEX_PLAIN:
        return char
    # The backslash by its number: `\b` in a translated pattern is then
    # always a word boundary (the runtime looks for it).
    if 32 < code < 127 and char not in "\\\"":
        return "\\" + char
    return "\\x{%x}" % code


def regex_cases(ranges, flags):
    """The ranges of every character that matches one of `ranges` without
    regard to case, as CPython itself decides: with re.IGNORECASE its `i`
    also matches `ı` and `İ`, which the regex crate's does not."""
    if not every_character:
        every_character.append("".join(map(chr, itertools.chain(range(0xD800), range(0xE000, 0x110000)))))
    inside = "".join("\\U%08x-\\U%08x" % pair for pair in ranges)
    found = []
    for char in re.compile(f"[{inside}]", re.I | flags & re.A).findall(every_character[0]):
        code = ord(char)
        if found and found[-1][1] == (0xD7FF if code == 0xE000 else code - 1):
            found[-1][1] = code
        else:
            found.append([code, code])
    return [tuple(pair) for pair in found]


def carried_regex(text, flags):
    """Pattern `text`, which has a `$` that is not MULTILINE, written for
    `py::pattern::Pattern`, as (pattern, group names with their numbers,
    whether it can be looked for again and again). Raises NotCarried where
    that would not be Python's match.

    The runtime changes every newline of the text but a final one into a
    NUL: `(?m:$)` then matches at the end and before that final newline, as
    Python's `$` does, and nowhere else. (Not NUL as the crate's line
    terminator instead: its reverse search, in regex-automata 0.4.19, takes
    a newline for the end of a line all the same.) So here a class takes in
    NUL when it matches a newline, and leaves it out when it does not (the
    runtime stops on a text with a NUL of its own). Every character class
    is written out, also what re.IGNORECASE adds, so no flag of the crate
    decides one.

    Both match the first way through the pattern that fits, trying a
    repeat's longer (or lazy: shorter) runs and the alternatives in the
    same order. Not carried, because they may differ there: a repeat of
    what may be empty, and a group inside a repeat (Python keeps the group
    of an earlier run in some versions). And `\\B` (Python's does not match
    in an empty text), a `^` or `$` that is MULTILINE next to one that is
    not.

    findall, finditer, split and sub go on from an empty match with the
    next one that is not empty at the same place. After an empty match the
    runtime goes one character on, which is the same when an empty match
    is always the last one tried: no lazy repeat, and no alternative that
    may be empty but the last."""
    c = REGEX_CONSTANTS
    try:
        parsed = REGEX_PARSER.parse(text, flags)
    except re.error as exc:
        raise NotCarried(exc.msg) from None
    types = re.A | re.L | re.U
    if parsed.state.flags & ~int(re.I | re.M | re.S | re.X | re.A | re.U):
        raise NotCarried("another flag")
    categories = {getattr(c, name): pair for name, pair in REGEX_CATEGORIES.items()}
    newline_in = {getattr(c, n) for n in ("CATEGORY_SPACE", "CATEGORY_NOT_DIGIT", "CATEGORY_NOT_WORD")}
    nul_in = {getattr(c, n) for n in ("CATEGORY_NOT_SPACE", "CATEGORY_NOT_DIGIT", "CATEGORY_NOT_WORD")}
    groups = [0]
    last_tried = [True]

    def one(ranges, kinds, negate, state):
        """A class of `ranges` and categories `kinds` for one character."""
        if state & re.I and ranges:
            ranges = regex_cases(ranges, state)
        newline, nul = ((any(a <= code <= b for a, b in ranges) or any(k in of for k in kinds)) != negate
                        for code, of in ((10, newline_in), (0, nul_in)))
        if not negate and not kinds and len(ranges) == 1 and ranges[0][0] == ranges[0][1] and not (newline or nul):
            return regex_character(ranges[0][0])
        parts = [regex_character(a) if a == b else f"{regex_character(a)}-{regex_character(b)}" for a, b in ranges]
        parts += [categories[k][bool(state & re.A)] for k in kinds]
        whole = parts[0] if kinds and len(parts) == 1 and not negate else f"[{'^' if negate else ''}{''.join(parts)}]"
        if newline and not nul:
            return f"[{whole}\\x{{0}}]"
        if nul and not newline:
            return f"[{whole}--\\x{{0}}]"
        return whole

    def alternatives(av, state):
        if any(alt.getwidth()[0] == 0 for alt in av[1][:-1]):
            last_tried[0] = False
        return "|".join(write(alt, state) for alt in av[1])

    def write(items, state):
        out = []
        for op, av in items:
            if op == c.LITERAL:
                out.append(one([(av, av)], [], False, state))
            elif op == c.NOT_LITERAL:
                out.append(one([(av, av)], [], True, state))
            elif op == c.ANY:
                out.append("(?s:.)" if state & re.S else r"[^\n\x{0}]")
            elif op == c.IN:
                ranges, kinds, negate = [], [], False
                for each, value in av:
                    if each == c.NEGATE:
                        negate = True
                    elif each == c.LITERAL:
                        ranges.append((value, value))
                    elif each == c.RANGE:
                        ranges.append(value)
                    elif each == c.CATEGORY and value in categories:
                        kinds.append(value)
                    else:
                        raise NotCarried("a class the rules do not know")
                out.append(one(ranges, kinds, negate, state))
            elif op == c.AT:
                if av in (c.AT_BEGINNING, c.AT_END) and state & re.M:
                    raise NotCarried("a MULTILINE ^ or $")
                if av == c.AT_NON_BOUNDARY:
                    raise NotCarried(r"\B")
                written = {
                    c.AT_BEGINNING: r"\A", c.AT_BEGINNING_STRING: r"\A", c.AT_END: "(?m:$)", c.AT_END_STRING: r"\z",
                    c.AT_BOUNDARY: r"(?-u:\b)" if state & re.A else r"\b",
                }.get(av)
                if written is None:
                    raise NotCarried("a place the rules do not know")
                out.append(written)
            elif op == c.SUBPATTERN:
                group, add, delete, sub = av
                inner = ((state & ~types if add & types else state) | add) & ~delete
                if group is not None:
                    groups[0] += 1
                    if group != groups[0]:
                        raise NotCarried("groups out of order")
                # The alternatives of a group need no group of their own.
                body = alternatives(sub[0][1], inner) if len(sub) == 1 and sub[0][0] == c.BRANCH else write(sub, inner)
                out.append(f"({'' if group is not None else '?:'}{body})")
            elif op == c.BRANCH:
                out.append(f"(?:{alternatives(av, state)})")
            elif op in (c.MAX_REPEAT, c.MIN_REPEAT):
                least, most, sub = av
                if sub.getwidth()[0] == 0 or most == 0:
                    raise NotCarried("a repeat of what may be empty")
                before = groups[0]
                body = write(sub, state)
                if groups[0] != before and most != 1:
                    raise NotCarried("a group in a repeat")
                if op == c.MIN_REPEAT:
                    last_tried[0] = False
                count = {(0, c.MAXREPEAT): "*", (1, c.MAXREPEAT): "+", (0, 1): "?"}.get((least, most))
                if count is None:
                    count = "{%s}" % (least if least == most else f"{least}," if most == c.MAXREPEAT else f"{least},{most}")
                single = len(sub) == 1 and sub[0][0] in (c.LITERAL, c.NOT_LITERAL, c.ANY, c.IN)
                out.append(f"{body if single else f'(?:{body})'}{count}{'?' if op == c.MIN_REPEAT else ''}")
            else:
                raise NotCarried(str(op).lower().replace("_", " "))
        return "".join(out)

    written = write(parsed, parsed.state.flags)
    names = sorted(parsed.state.groupdict.items(), key=lambda item: item[1])
    return written, names, last_tried[0] or parsed.getwidth()[0] > 0


PATH_CHANGES_OUTSIDE_V1 = {
    "unlink", "rmdir", "rename", "replace", "touch", "write_bytes", "symlink_to", "hardlink_to", "chmod", "lchmod",
}
STD_CHANGES_OUTSIDE_V1 = {
    ("os", name) for name in (
        "remove", "unlink", "rename", "renames", "replace", "rmdir", "removedirs", "truncate", "symlink", "link",
        "chmod", "utime",
        # Process-wide state and raw descriptors (issue #21): the runtime
        # takes a mode per call instead.
        "umask", "open",
    )
} | {
    ("shutil", name) for name in (
        "rmtree", "copy", "copy2", "copyfile", "copytree", "copymode", "copystat", "move", "chown",
        "make_archive", "unpack_archive",
    )
}

# Iterating these runtime readers can raise (bad CSV, undecodable input).
RAISING_ITERATION = {
    "csv.DictReader": ["csv.Error", "UnicodeDecodeError"],
    "csv.reader": ["csv.Error", "UnicodeDecodeError"],
    "typing.TextIO": ["UnicodeDecodeError"],
}

# Methods that change the list, dict or set they are called on.
MUTATING_METHODS = {
    "append", "extend", "insert", "pop", "remove", "clear", "sort", "reverse",
    "update", "setdefault", "popitem", "add", "discard", "difference_update",
    "intersection_update", "symmetric_difference_update", "subtract",
    "appendleft", "extendleft", "popleft", "move_to_end",
    # argparse: a parser gains an argument, its commands or defaults.
    "add_argument", "add_subparsers", "add_parser", "set_defaults",
}
# Standard functions that change their first argument (issue #271).
CHANGING_FUNCTIONS = {
    "bisect": {"insort", "insort_left", "insort_right"},
    "heapq": {"heapify", "heappop", "heappush", "heappushpop", "heapreplace"},
}
# Methods that give a new container of the receiver's elements: changing it
# leaves the receiver as it was, changing one of its elements does not.
COPYING_METHODS = {"copy", "items", "keys", "values", "most_common", "elements"}
COPYING_FUNCTIONS = {
    ("builtin", None, name)
    for name in ("list", "tuple", "set", "frozenset", "dict", "sorted", "reversed", "enumerate", "zip", "iter", "filter")
} | {
    ("std", "collections", "deque"), ("std", "collections", "OrderedDict"), ("std", "copy", "copy"), ("std", "random", "sample"),
    ("std", "itertools", "chain"), ("std", "itertools", "islice"), ("std", "heapq", "nlargest"), ("std", "heapq", "nsmallest"),
}
# Those whose items may be inside the items of what they are given:
# `dict([("a", row)])`, `chain([row], rows)`.
UNPACKING_FUNCTIONS = {
    ("builtin", None, "dict"), ("std", "collections", "OrderedDict"), ("std", "itertools", "chain"),
}
# Those that give new tuples of the items, as `rows.items()` does.
PAIRING_FUNCTIONS = {("builtin", None, "enumerate"), ("builtin", None, "zip")}
# Functions that give one item of what they are given.
ITEM_FUNCTIONS = {("builtin", None, "min"), ("builtin", None, "max"), ("builtin", None, "next")} | {
    ("std", "random", "choice"), ("std", "heapq", "heappop"),
}
# Types whose methods may be called by the name of the type:
# `list.append(rows, 1)`, `dict.setdefault(self, key, [])`.
CONTAINER_TYPES = {("builtin", None, name) for name in ("list", "dict", "set", "bytearray")} | {
    ("std", "collections", name) for name in ("deque", "OrderedDict", "Counter", "defaultdict")
}
# What a program may set in a standard module without another result: where
# Python looks for modules, and whether it keeps what it compiled.
SET_WITHOUT_EFFECT = {("sys", None, "path"), ("sys", None, "dont_write_bytecode")}
# Methods whose result is a new value unrelated to the receiver (strings).
FRESH_METHODS = {
    "split", "rsplit", "splitlines", "strip", "lstrip", "rstrip", "lower", "upper",
    "title", "capitalize", "casefold", "replace", "join", "format", "encode", "decode",
    "partition", "rpartition", "ljust", "rjust", "center", "zfill", "removeprefix",
    "removesuffix", "startswith", "endswith", "count", "index", "find", "rfind",
    "isdigit", "isalpha", "isalnum", "isspace", "isupper", "islower", "expandtabs",
    "translate", "swapcase",
}
# Those that give a new container, perhaps of what is in what they are given.
GATHERING_FUNCTIONS = {("builtin", None, name) for name in ("map", "sum", "vars")}
# Standard modules, and functions of others, whose values are never a part of
# what they are given.
FRESH_MODULES = {
    "base64", "binascii", "calendar", "cmath", "codecs", "csv", "datetime", "decimal", "difflib", "fnmatch",
    "fractions", "getpass", "glob", "hashlib", "hmac", "html", "io", "json", "locale", "logging", "math", "numbers",
    "os", "pathlib", "platform", "pprint", "random", "re", "secrets", "shlex", "shutil", "socket", "stat",
    "statistics", "string", "struct", "subprocess", "sys", "tempfile", "textwrap", "time", "unicodedata", "urllib",
    "uuid", "zlib",
}
FRESH_FUNCTIONS = {("std", "copy", "deepcopy"), ("std", "dataclasses", "asdict"), ("std", "dataclasses", "astuple")}
# Methods that put what they are given into the receiver, with the index of
# the first argument that they put there; and those that put its items there.
PLACING_METHODS = {"add": 0, "append": 0, "appendleft": 0, "insert": 1, "setdefault": 1}
SPREADING_METHODS = {"extend", "extendleft", "update"}
# Methods of a container that may give back what they are given, the same way.
PASSING_METHODS = {"get": 1, "pop": 1, "setdefault": 1, "symmetric_difference": 0, "union": 0}
IMMUTABLE_HINTS = {"str", "int", "float", "bool", "bytes", "tuple", "frozenset", "None"}

# `xs += ys` changes a value of these types for every name that it has
# (issue #292), and gives `xs` another value for the types after them.
IN_PLACE_OPERATORS = (ast.Add, ast.Sub, ast.Mult, ast.BitOr, ast.BitAnd, ast.BitXor)
CHANGED_IN_PLACE = {
    "list", "List", "set", "dict", "Dict", "deque", "Deque", "bytearray", "Counter", "defaultdict", "DefaultDict",
    "OrderedDict", "MutableSequence", "MutableSet", "MutableMapping", "ndarray", "DataFrame", "Series",
}
REPLACED_BY_OPERATORS = IMMUTABLE_HINTS | {
    "Tuple", "FrozenSet", "complex", "range", "Decimal", "Fraction", "date", "datetime", "time", "timedelta", "Path",
}
IN_PLACE_KINDS = {"array", "set", "map", "counter", "default_dict"}
REPLACED_KINDS = {
    "int", "float", "num", "string", "boolean", "null", "void", "tuple", "literal", "regexp", "function", "runtime", "named",
}

# Annotation names of typing and the standard modules, to IR types.
RUNTIME_TYPES = {
    ("typing", "TextIO"): "typing.TextIO",
    ("typing", "IO"): "typing.TextIO",
    ("csv", "DictReader"): "csv.DictReader",
    ("csv", "DictWriter"): "csv.DictWriter",
    ("argparse", "Namespace"): "argparse.Namespace",
    ("argparse", "ArgumentParser"): "argparse.ArgumentParser",
    # The runtime adds commands on the parser: `sub.add_parser(...)` is
    # `parser.add_parser(...)`, so the subparsers object is the parser.
    ("argparse", "_SubParsersAction"): "argparse.ArgumentParser",
    ("pathlib", "Path"): "pathlib.Path",
    ("pathlib", "PurePath"): "pathlib.Path",
    ("re", "Match"): "re.Match",
    ("typing", "Match"): "re.Match",
}
SEQUENCE_GENERICS = {
    ("typing", "List"), ("typing", "Sequence"), ("typing", "Iterable"),
    ("typing", "Collection"), ("typing", "MutableSequence"),
    ("collections.abc", "Sequence"), ("collections.abc", "Iterable"),
    ("collections.abc", "Collection"), ("collections.abc", "MutableSequence"),
}
ITERATOR_GENERICS = {
    ("typing", "Iterator"), ("typing", "Generator"),
    ("collections.abc", "Iterator"), ("collections.abc", "Generator"),
}
MAPPING_GENERICS = {
    ("typing", "Dict"), ("typing", "Mapping"), ("typing", "MutableMapping"),
    # The order an `OrderedDict` keeps is the order of an `IndexMap`.
    ("collections", "OrderedDict"), ("typing", "OrderedDict"),
    ("collections.abc", "Mapping"), ("collections.abc", "MutableMapping"),
}
SET_GENERICS = {("typing", "Set"), ("typing", "FrozenSet"), ("typing", "AbstractSet"), ("collections.abc", "Set")}
DYNAMIC_CALLS = {"eval", "exec", "compile", "__import__", "globals", "locals", "vars", "setattr", "delattr"}
# Methods Python gives the class as their first argument without a
# `@classmethod` (review of PR #140).
IMPLICIT_CLASS_METHODS = {"__new__", "__init_subclass__", "__class_getitem__"}
# Attributes that only describe a class, which the rules write nowhere, with
# the names of what reads each without naming it (a dataclass's repr
# starts with its `__qualname__`): setting one changes no output of a
# project that reads it nowhere. Not `__name__`, which an enum's and a named
# tuple's repr read too.
CLASS_DESCRIPTIONS = {"__module__": (), "__qualname__": ("dataclass",), "__doc__": ("getdoc",)}
# Bases that give a class no attribute of their own (`class_states`), and
# built-in classes a project class may derive from.
PLAIN_BASES = {"ABC", "Generic", "Protocol"}
LIBRARY_BASES = {"dict", "list", "set", "frozenset", "tuple", "str", "int", "float"}
NAMESPACE_WRITES = {"update", "setdefault", "pop", "popitem", "clear", "__setitem__", "__delitem__"}
DYNAMIC_DUNDERS = {"__getattr__", "__getattribute__", "__setattr__", "__delattr__", "__slots__", "__class_getitem__"}

UNKNOWN = {"kind": "unknown"}


def fail(message):
    print(f"extract.py: {message}", file=sys.stderr)
    sys.exit(2)


# ---------------------------------------------------------------- files


def list_files(root):
    """Every .py file under `root`, as sorted "/"-separated relative paths.
    A link (to a file or a folder) stops the frontend, as in the TypeScript
    one: a source read through it could be any file the frontend may read,
    and sources go into prompts and recordings. A folder that cannot be
    read stops it too: `os.walk` passes over one on its own, and the
    program would be read without its modules (issue #145)."""
    found = []

    def unreadable(error):
        fail(f"cannot read the folder {shown_dir(error.filename, root)}: {error.strerror}")

    for dirpath, dirnames, filenames in os.walk(root, onerror=unreadable):
        rel_dir = os.path.relpath(dirpath, root)

        def rel_of(name):
            rel = name if rel_dir == "." else os.path.join(rel_dir, name)
            return rel.replace(os.sep, "/")

        dirnames[:] = sorted(filter(is_source_dir, dirnames))
        for name in dirnames + sorted(filenames):
            if os.path.islink(os.path.join(dirpath, name)):
                fail(f"links are not supported: {rel_of(name)}")
        for name in sorted(filenames):
            if name.endswith(".py") and not name.startswith("."):
                found.append(rel_of(name))
    return sorted(found)


def module_name_of(rel):
    parts = rel[: -len(".py")].split("/")
    if parts[-1] == "__init__":
        parts = parts[:-1]
    return ".".join(parts)


# ---------------------------------------------------------------- program


def file_operation_outside_v1(call, scope, is_path):
    """The name of a call that changes files in a way no runtime function
    does (`p.unlink()`, `os.remove(p)`, `shutil.rmtree(d)`, `os.umask(m)`,
    `os.open(p, flags)`, `open(p, opener=f)`), or None. `is_path(e)` tells
    whether a receiver is known to be a Path."""
    func = call.func
    if isinstance(func, ast.Attribute) and func.attr in PATH_CHANGES_OUTSIDE_V1 and is_path(func.value):
        return f"Path.{func.attr}"
    found = scope.dotted(func)
    if found and found[0] == "std" and ((found[1], found[2]) in STD_CHANGES_OUTSIDE_V1 or found[1] == "tempfile"):
        return f"{found[1]}.{found[2]}"
    if found and found[0] == "std" and found[1] == "os" and found[2] in OS_FOLDER_CALLS and folder_mode_of(call, found[2]) is None:
        return f"os.{found[2]}"
    opens = (found == ("builtin", None, "open") or found == ("std", "io", "open")
             or (isinstance(func, ast.Attribute) and func.attr == "open" and is_path(func.value)))
    # `opener` is `open`'s 8th parameter, also given by position
    # (`open(p, "w", -1, None, None, None, True, f)`, issue #29).
    given = [k.value for k in call.keywords if k.arg == "opener"]
    if len(call.args) > 7:
        given.append(call.args[7])
    if opens and any(not (isinstance(v, ast.Constant) and v.value is None) for v in given):
        return "open with opener"
    return None


# The parameters of `os.mkdir` and `os.makedirs` the runtime's
# `py::folders` has (issue #182), by position; not `dir_fd`.
OS_FOLDER_CALLS = {"mkdir": ["path", "mode"], "makedirs": ["name", "mode", "exist_ok"]}


def folder_mode_of(call, name):
    """The mode argument of a call of `os.mkdir` or `os.makedirs`, "none"
    when it gives none, or None when the call has an argument the runtime
    does not take or that cannot be seen (`*`, `**`, `dir_fd`)."""
    names = OS_FOLDER_CALLS[name]
    if len(call.args) > len(names) or any(isinstance(a, ast.Starred) for a in call.args):
        return None
    given = dict(zip(names, call.args))
    for k in call.keywords:
        if k.arg not in names or k.arg in given:
            return None
        given[k.arg] = k.value
    return given.get("mode", "none") if names[0] in given else None


COMPREHENSIONS = (ast.ListComp, ast.SetComp, ast.GeneratorExp, ast.DictComp)

# What decides that a module value is computed once, at its place (issue
# #294): calls that read or write outside the program, or take the next
# value of something. Every function of the standard library counts but
# those of these modules, and in them only the names after them.
TIMED_BUILTINS = {"input", "print", "open", "next", "exec", "eval", "__import__", "setattr", "delattr", "exit", "quit", "help", "breakpoint"}
UNTIMED_MODULES = {
    "__future__", "abc", "argparse", "bisect", "collections", "copy", "csv", "dataclasses", "datetime", "decimal", "enum",
    "fractions", "functools", "heapq", "itertools", "json", "math", "operator", "pathlib", "re", "statistics", "string",
    "textwrap", "types", "typing", "unicodedata",
}
UNTIMED_FUNCTIONS = {("os", "getenv"), ("os", "getcwd"), ("os", "fspath"), ("sys", "intern"), ("sys", "getsizeof")}
# Values of these modules, whose methods only read them.
UNTIMED_VALUES = {"sys.argv", "sys.version", "sys.platform", "sys.executable", "sys.path", "os.environ", "os.sep"}
TIMED_NAMES = {
    "load", "dump", "now", "today", "utcnow",
    "read", "readline", "readlines", "write", "writelines", "close", "flush", "seek", "truncate", "writerow", "writerows",
    "writeheader", "read_text", "read_bytes", "write_text", "write_bytes", "open", "exists", "is_file", "is_dir", "stat",
    "iterdir", "glob", "rglob", "mkdir", "touch", "samefile", "isfile", "isdir", "islink", "lexists", "getsize", "getmtime",
    "getctime", "getatime", "realpath", "parse_args", "parse_known_args", "print_help", "print_usage", "exit", "error",
}


# Methods of a text that give a text.
TEXT_FROM_TEXT = {
    "strip", "lstrip", "rstrip", "lower", "upper", "title", "capitalize", "casefold", "swapcase", "replace", "zfill",
    "ljust", "rjust", "center", "expandtabs", "removeprefix", "removesuffix",
}


# The fields of a node that hold hints, which the Rust code does not compute.
HINTS = ("annotation", "returns", "type_params")


def walk_without_hints(node):
    """`ast.walk`, but for the hints."""
    todo = [node]
    while todo:
        node = todo.pop()
        yield node
        for field, part in ast.iter_fields(node):
            if field not in HINTS:
                todo.extend(child for child in (part if isinstance(part, list) else [part]) if isinstance(child, ast.AST))


def names_in_order(node):
    """(name, whether it is set) for the names of the module's code in the
    order it runs, a branch after the other; None for one that is imported.
    Those of the scopes inside are left out, but for what these read from
    outside, and so are those of hints."""
    todo = [node]
    while todo:
        node = todo.pop()
        if isinstance(node, tuple):
            yield node
        elif isinstance(node, ast.Name):
            yield node.id, not isinstance(node.ctx, ast.Load)
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef, ast.Lambda, *COMPREHENSIONS)):
            every = list(walk_without_hints(node))
            own = {n.id for n in every if isinstance(n, ast.Name) and not isinstance(n.ctx, ast.Load)} | {n.arg for n in every if isinstance(n, ast.arg)}
            yield from ((n.id, False) for n in every if isinstance(n, ast.Name) and n.id not in own)
            if hasattr(node, "name"):
                yield node.name, True
        else:
            parts = [part for field, part in ast.iter_fields(node) if field not in HINTS]
            if isinstance(node, (ast.Assign, ast.AnnAssign, ast.AugAssign, ast.For, ast.AsyncFor)):
                # The value before the target.
                first = node.iter if isinstance(node, (ast.For, ast.AsyncFor)) else node.value
                parts = [first, *(part for part in parts if part is not first)]
            nodes = [child for part in parts for child in (part if isinstance(part, list) else [part]) if isinstance(child, ast.AST)]
            if isinstance(node, ast.AugAssign) and isinstance(node.target, ast.Name):
                nodes.insert(0, (node.target.id, False))
            elif isinstance(node, ast.alias):
                nodes.append(((node.asname or node.name).split(".")[0], None))
            elif isinstance(node, (ast.ExceptHandler, ast.MatchAs, ast.MatchStar)) and node.name:
                nodes.insert(0, (node.name, True))
            todo.extend(reversed(nodes))


def always_set(body, known, breaks):
    """The names of `known` and those that the statements `body` set
    whichever way they run to their end; None when they have no end.
    `breaks` gets the names that are set at each `break` out of them. Of the
    loops only `while True` surely runs. An error that a `with` block
    swallows is not seen."""
    for n in body:
        if isinstance(n, ast.Break):
            breaks.append(known)
        if isinstance(n, (ast.Return, ast.Raise, ast.Continue, ast.Break)):
            return None
        if isinstance(n, ast.Expr) and isinstance(n.value, ast.Call) and ast.unparse(n.value.func) in ("sys.exit", "exit", "quit"):
            return None
        ways = [known]
        if isinstance(n, ast.If):
            ways = [always_set(part, set(known), breaks) for part in (n.body, n.orelse)]
        elif isinstance(n, ast.While) and isinstance(n.test, ast.Constant) and n.test.value:
            ways = []
            always_set(n.body, set(known), ways)
        elif isinstance(n, (ast.For, ast.AsyncFor, ast.While)):
            always_set(n.orelse, set(known), breaks)
        elif isinstance(n, ast.Match):
            ways += [always_set(case.body, set(known), breaks) for case in n.cases]
        elif isinstance(n, (ast.Try, ast.TryStar)):
            ways = [always_set(part, set(known), breaks) for part in ([*n.body, *n.orelse], *(h.body for h in n.handlers))]
        elif isinstance(n, (ast.With, ast.AsyncWith)):
            made = {name for each in n.items for name, stored in names_in_order(each) if stored}
            ways = [always_set(n.body, known | made, breaks)]
        else:
            known |= {name for name, stored in names_in_order(n) if stored}
            continue
        ways = [way for way in ways if way is not None]
        if not ways:
            return None
        known = set.intersection(*ways)
        if isinstance(n, (ast.Try, ast.TryStar)):
            known = always_set(n.finalbody, known, breaks)
            if known is None:
                return None
    return known


def run_at_definition(node):
    """The code that a `def` or `class` statement runs itself: class
    bodies, default values and decorators, not function bodies."""
    todo = [node]
    while todo:
        node = todo.pop()
        yield node
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)):
            todo.extend([node.args, *getattr(node, "decorator_list", [])])
        else:
            todo.extend(ast.iter_child_nodes(node))


class Timing:
    """What the value of some code depends on besides its own text."""

    def __init__(self):
        # It reads or writes outside, or takes the next value of something.
        self.timed = False
        # The module values and attributes it reads.
        self.reads = set()
        self.attrs = set()
        # The project functions it may call, and those it only names.
        self.calls = set()
        self.names = set()
        # It calls a function that a variable holds.
        self.given = False
        # A call to the standard library in it can raise.
        self.raises = False


def enum_member(cls, name):
    """The name of the member that `name = value` in the body of the enum
    `cls` makes, None when it makes none, and whether the assignment says
    how the enum behaves (`__str__ = ..`, `_ignore_ = ..`), as CPython (3.12
    to 3.14) reads it. `__base` is no member (issue #201), except in a class
    whose own name starts with `_`: there it is one, under the name that
    Python gives a private name (`_Level__base` in `_Level`)."""
    if name.startswith("__") and not name.endswith("__") and cls.strip("_"):
        name = f"_{cls.lstrip('_')}{name}"
    if len(name) > 4 and name[:2] == name[-2:] == "__" and "_" not in (name[2], name[-3]):
        return None, name not in ("__doc__", "__module__", "__qualname__", "__slots__")
    if len(name) > 2 and name[0] == name[-1] == "_" and "_" not in (name[1], name[-2]):
        return None, True
    if name.startswith(f"_{cls}__") and not name.endswith("__"):
        return None, False
    return name, False


def parameter_names(args):
    """The names a function's or lambda's parameters bind."""
    every = args.posonlyargs + args.args + args.kwonlyargs + [a for a in (args.vararg, args.kwarg) if a is not None]
    return {a.arg for a in every}


def is_path_type(ty):
    """Whether a type is `pathlib.Path`."""
    return ty.get("kind") == "runtime" and ty.get("name") == "pathlib.Path"


ORDER_WRAPPERS = ("sorted", "list", "reversed", "tuple")


def unwrap_iterable(e):
    """`x` of `sorted(x, ...)`, `list(x)`, `reversed(x)` or `tuple(x)`,
    through any number of them (issue #37): the same items. `e` itself
    otherwise. A project function of one of these names is not told
    apart (docs/convert.md)."""
    while (
        isinstance(e, ast.Call) and isinstance(e.func, ast.Name) and e.func.id in ORDER_WRAPPERS
        and e.args and not isinstance(e.args[0], ast.Starred)
    ):
        e = e.args[0]
    return e


def iterates_paths(e, is_path):
    """Whether a loop over `e` gives paths: a path's `iterdir()`,
    `glob(...)` or `rglob(...)`, also inside `sorted(...)`, `list(...)`,
    `reversed(...)` or `tuple(...)`."""
    e = unwrap_iterable(e)
    return (
        isinstance(e, ast.Call) and isinstance(e.func, ast.Attribute)
        and e.func.attr in ("iterdir", "glob", "rglob") and is_path(e.func.value)
    )


def path_targets(target, iterable, over_paths):
    """The names a `for` (or comprehension) target binds to paths: the
    target when the loop goes over paths (`over_paths(iterable)`), and
    the second name of `for i, p in enumerate(x)` when `x` gives paths
    (issue #37)."""
    if isinstance(target, ast.Name):
        return [target.id] if over_paths(iterable) else []
    if (
        isinstance(target, ast.Tuple) and len(target.elts) == 2 and isinstance(target.elts[1], ast.Name)
        and isinstance(iterable, ast.Call) and isinstance(iterable.func, ast.Name)
        and iterable.func.id == "enumerate" and iterable.args
        and not isinstance(iterable.args[0], ast.Starred) and over_paths(iterable.args[0])
    ):
        return [target.elts[1].id]
    return []


# Issue #71: the folders `Path.mkdir` makes, with the most permission bits
# each call can give, for the cap the rules put on the runtime's
# `rt_mkdir`. The runtime makes files only with Python's fixed 0o666, so
# folders are the one place a Python program chooses bits. Every call of
# a method named `mkdir` counts (a project method of that name only widens
# the cap); `parents` other than `False` adds the 0o777 CPython gives the
# parents it makes. `bound` is left out when a value is not a number, a
# module constant bound once to one, or `|`, `^`, `&` and arithmetic of
# such.
PATH_MKDIR_DEFAULT = 0o777
MAX_BOUND_DEPTH = 32
U32_MAX = 0xFFFFFFFF


def const_int(e, constants, depth=0):
    """The value of an integer expression of literals and `constants`
    (`0o750`, `DIR_MODE | 0o100`, `0o777 & ~0o022`), else None."""
    if depth > MAX_BOUND_DEPTH:
        return None
    if isinstance(e, ast.Constant):
        return e.value if type(e.value) is int else None
    if isinstance(e, ast.Name):
        return constants.get(e.id)
    if isinstance(e, ast.UnaryOp) and isinstance(e.op, (ast.USub, ast.UAdd, ast.Invert)):
        v = const_int(e.operand, constants, depth + 1)
        if v is None:
            return None
        return -v if isinstance(e.op, ast.USub) else v if isinstance(e.op, ast.UAdd) else ~v
    if isinstance(e, ast.BinOp):
        a = const_int(e.left, constants, depth + 1)
        b = None if a is None else const_int(e.right, constants, depth + 1)
        if b is None:
            return None
        ops = {
            ast.Add: lambda: a + b, ast.Sub: lambda: a - b, ast.Mult: lambda: a * b,
            ast.BitOr: lambda: a | b, ast.BitAnd: lambda: a & b, ast.BitXor: lambda: a ^ b,
            ast.RShift: lambda: a >> b if b >= 0 else None,
            ast.LShift: lambda: a << b if 0 <= b <= 64 else None,
        }
        op = ops.get(type(e.op))
        return None if op is None else op()
    return None


def mode_bound(e, constants, depth=0):
    """The most bits the mode `e` can have, or None."""
    if depth > MAX_BOUND_DEPTH:
        return None
    exact = const_int(e, constants, depth)
    if exact is not None:
        return exact if 0 <= exact <= U32_MAX else None
    if isinstance(e, ast.BinOp) and isinstance(e.op, (ast.BitOr, ast.BitXor, ast.BitAnd)):
        a = mode_bound(e.left, constants, depth + 1)
        b = mode_bound(e.right, constants, depth + 1)
        if isinstance(e.op, ast.BitAnd):
            # a & b has no bit either side lacks.
            if a is not None and b is not None:
                return a & b
            return a if a is not None else b
        return None if a is None or b is None else a | b
    if isinstance(e, ast.IfExp):
        a = mode_bound(e.body, constants, depth + 1)
        b = mode_bound(e.orelse, constants, depth + 1)
        return None if a is None or b is None else a | b
    return None


def bound_names(node):
    """The names `node` binds other than as an `ast.Name` target: a
    parameter, `except .. as e`, `import a as b` (`import a.b` binds `a`),
    a `def` or `class`, a match capture, a type parameter."""
    if isinstance(node, ast.arg):
        return [node.arg]
    if isinstance(node, ast.ExceptHandler):
        return [node.name] if node.name else []
    if isinstance(node, ast.alias):
        return [node.asname or node.name.split(".")[0]]
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
        return [node.name]
    if isinstance(node, (ast.MatchAs, ast.MatchStar)):
        return [node.name] if node.name else []
    if isinstance(node, ast.MatchMapping):
        return [node.rest] if node.rest else []
    type_params = tuple(getattr(ast, n) for n in ("TypeVar", "ParamSpec", "TypeVarTuple") if hasattr(ast, n))
    if type_params and isinstance(node, type_params):
        return [node.name]
    return []


def module_int_constants(tree, outside=frozenset()):
    """Names the module binds once, at its top level, to an integer
    expression, and never binds or deletes anywhere else (a function's
    `global` assignment, a loop, `:=`, and issue #72: a parameter of the
    same name, `except .. as`, `import .. as`, a match capture, a `def`).
    A bound below the bits the original gives stops a right conversion at
    its write, so any other binding of the name, in any scope, leaves it
    out. `from m import *` may bind any name: then none is a constant.
    `outside`: the names another module rebinds through this one
    (`consts.MODE = 0o775`, review of PR #74), never constants either."""
    stores = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Name) and isinstance(node.ctx, (ast.Store, ast.Del)):
            stores[node.id] = stores.get(node.id, 0) + 1
        elif isinstance(node, (ast.Global, ast.Nonlocal)):
            for name in node.names:
                stores[name] = stores.get(name, 0) + 1
        elif isinstance(node, ast.alias) and node.name == "*":
            return {}
        else:
            for name in bound_names(node):
                stores[name] = stores.get(name, 0) + 1
    constants = {}
    for node in tree.body:
        target = value = None
        if isinstance(node, ast.Assign) and len(node.targets) == 1:
            target, value = node.targets[0], node.value
        elif isinstance(node, ast.AnnAssign) and node.value is not None:
            target, value = node.target, node.value
        if isinstance(target, ast.Name) and stores.get(target.id) == 1 and target.id not in outside:
            v = const_int(value, constants)
            if v is not None:
                constants[target.id] = v
    return constants


def folder_modes(tree, outside=frozenset()):
    """The `file_modes` records of a module: every `x.mkdir(...)`,
    `os.mkdir(...)` and `os.makedirs(...)` call in it, with `bound` where
    every value of its mode is known. `outside` as in
    module_int_constants."""
    constants = module_int_constants(tree, outside)
    records = []
    # What the module's imports, wherever they stand, call `os` and its two
    # functions (issue #182).
    modules, functions = set(), {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            modules.update(a.asname or "os" for a in node.names if a.name == "os" or a.name.startswith("os.") and not a.asname)
        elif isinstance(node, ast.ImportFrom) and node.module == "os" and not node.level:
            functions.update((a.asname or a.name, a.name) for a in node.names if a.name in OS_FOLDER_CALLS)
    for node in ast.walk(tree):
        if isinstance(node, ast.Call):
            func = node.func
            name = functions.get(func.id) if isinstance(func, ast.Name) else (
                func.attr if isinstance(func, ast.Attribute) and isinstance(func.value, ast.Name) and func.value.id in modules else None)
            if name in OS_FOLDER_CALLS:
                mode = folder_mode_of(node, name)
                given = mode if isinstance(mode, ast.AST) else None
                record = {"call": f"os.{name}", "line": node.lineno, "mode": None,
                          "options": None if given is None else " ".join(ast.unparse(given).split())[:120]}
                bound = None if mode is None else PATH_MKDIR_DEFAULT if given is None else mode_bound(given, constants)
                if bound is not None:
                    # The parents `makedirs` makes get the default.
                    record["bound"] = bound | PATH_MKDIR_DEFAULT if name == "makedirs" else bound
                records.append(record)
                continue
        if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and node.func.attr == "mkdir"):
            continue
        mode = parents = None
        opaque = False
        for i, a in enumerate(node.args):
            if isinstance(a, ast.Starred):
                opaque = True
            elif i == 0:
                mode = a
            elif i == 1:
                parents = a
        for k in node.keywords:
            if k.arg is None:
                opaque = True
            elif k.arg == "mode":
                mode = k.value
            elif k.arg == "parents":
                parents = k.value
        options = None if mode is None else " ".join(ast.unparse(mode).split())[:120]
        record = {"call": "Path.mkdir", "line": node.lineno, "options": options, "mode": None}
        bound = None if opaque else PATH_MKDIR_DEFAULT if mode is None else mode_bound(mode, constants)
        if bound is not None and parents is not None and not (isinstance(parents, ast.Constant) and parents.value is False):
            bound |= PATH_MKDIR_DEFAULT
        if bound is not None:
            record["bound"] = bound
        records.append(record)
    records.sort(key=lambda r: r["line"])
    return records


class Program:
    def __init__(self, root):
        self.root = root
        names = list_files(root)
        self.files = [rel for rel in names if not SURROGATE.search(rel)]
        self.by_module = {module_name_of(rel): rel for rel in self.files}
        # Every module and every folder of one (`pkg` of `pkg/util.py`).
        self.packages = {name[:i] for name in self.by_module for i in [*(i for i, c in enumerate(name) if c == "."), len(name)]}
        self.named_methods = None
        # file -> Scope, and what `origin` found.
        self.scopes = {}
        self.origins = {}
        self.known_names = None
        self.star_sources = {}  # (file, name) -> the module a star import has it from
        self.sources = {}
        self.trees = {}
        self.tables = {}
        # A name that is not UTF-8 (`os.walk` gives its bytes as
        # surrogates): no import can name the file, and it is not read.
        self.unsupported = [
            {"file": rel, "line": 1, "column": 1, "construct": f"{UNPAIRED_SURROGATE} in a file name (not UTF-8, the file is not read)", "excerpt": ""}
            for rel in names if SURROGATE.search(rel)
        ]
        # (file, line, column, construct) of every entry of `unsupported`,
        # and each file's lines (mark_unsupported).
        self.unsupported_seen = set()
        self.source_lines = {}
        # Whether some file has the text `__doc__`, once asked
        # (mark_surrogates).
        self.names_doc = None
        # (file, line) of the calls the converted code must make through
        # py::re::search or py::re::match_ (issue #57).
        self.regex_helper_calls = set()
        # (uses key, method) whose lines are in regex_helper_calls, and the
        # regex_difference verdicts by (text, flags, use) (review of #65).
        self.helper_recorded = set()
        self.differences = {}
        # Issue #182: the patterns the rules write (`carry`), and what
        # `carried_regex` gave per (text, flags).
        self.patterns = {}
        self.translated = {}
        self.notes = []
        self.modules = {}
        # file -> names the module binds only to a pathlib.Path.
        self.path_constants = {}
        # (file, name) -> class/enum/alias node info for type references.
        self.declared = {}
        # (file, name) of a module's `T = TypeVar("T")` -> the call
        self.type_vars = {}
        # (file, qualname) -> Unit, for calls and the fixpoints.
        self.units = {}
        # Constants typed by their value, read again once every module's
        # functions are known (a table of functions).
        self.inferred = []
        # (file, name) -> const item, for the mutation pass.
        self.consts = {}
        # file -> (node, const item or None) of the code that loading the
        # module runs, and the units ModuleCode makes of it.
        self.module_code = {}
        self.module_units = []
        # The calls whose result may be a part of what they are given: (key,
        # {parameter or "self": what it is a part of}), with no key where
        # nothing says what is given back (`Analyzer.perhaps`), or HOLDER for
        # what a name has been given to hold. `Analyzer.value` has
        # ("<result>", index, steps) for one, or for what is `steps` into it.
        self.results = []
        # For each, once every function is read: the (who, depth, known) that
        # it is a part of (`Extractor.settle_results`).
        self.result_parts = []
        # file -> names another module rebinds through it (`consts.MODE =
        # 0o775` in main.py), from Extractor.outside_rebinds.
        self.rebound_outside = {}
        # The fields no hint gives a type: (file, class, field).
        self.unstated_fields = set()
        # Those that start as the value of the class (`own_values`) and get
        # something of a type nobody states -> the type of all the rest.
        self.class_values = {}
        # (file, name) -> class item.
        self.classes = {}
        for rel in self.files:
            path = os.path.join(root, rel)
            try:
                with open(path, encoding="utf-8") as handle:
                    text = handle.read()
            except (OSError, UnicodeDecodeError) as exc:
                fail(f"{rel}: cannot read: {exc}")
            try:
                tree = ast.parse(text, filename=rel)
                table = symtable.symtable(text, rel, "exec")
            except SyntaxError as exc:
                fail(f"{rel}:{exc.lineno}: syntax error: {exc.msg}")
            self.sources[rel] = text
            self.trees[rel] = tree
            self.tables[rel] = table

    def caught_names(self):
        """Built-in exceptions some `except` clause of the program names,
        itself or through a base class other than Exception and
        BaseException (`except LookupError` counts for KeyError)."""
        if getattr(self, "_caught", None) is None:
            named = set()
            for tree in self.trees.values():
                for node in ast.walk(tree):
                    if isinstance(node, ast.ExceptHandler) and node.type is not None:
                        types = node.type.elts if isinstance(node.type, ast.Tuple) else [node.type]
                        for each in types:
                            name = ast.unparse(each).split(".")[-1]
                            named.add(EXCEPTION_ALIASES.get(name, name))
            named -= {"Exception", "BaseException"}
            self._caught = {b for b in BUILTIN_EXCEPTIONS if any(is_subclass(self, b, n) for n in named)}
        return self._caught

    def mark_unsupported(self, rel, node, construct):
        """Lists `construct` at `node` once. Each file's lines are split
        once and the entries seen are a set, so n marks cost n, not n²
        (issue #83)."""
        line = getattr(node, "lineno", 1)
        col = getattr(node, "col_offset", 0) + 1
        # A name in it is as long as the program makes it (issue #372).
        construct = LONG_NAME.sub(r"\1...", construct)
        key = (rel, line, col, construct)
        if key in self.unsupported_seen:
            return
        self.unsupported_seen.add(key)
        text = self.source_lines.get(rel)
        if text is None:
            text = self.source_lines[rel] = self.sources[rel].splitlines()
        excerpt = text[line - 1].strip()[:EXCERPT_CHARS] if 0 < line <= len(text) else ""
        self.unsupported.append({"file": rel, "line": line, "column": col, "construct": construct, "excerpt": excerpt})

    def mark_surrogates(self, rel):
        """Marks every string constant of module `rel` that holds an
        unpaired surrogate (issue #135), wherever it stands: a constant, a
        default, an enum value, `Literal[..]`, a dict key, a part of an
        f-string, a pattern. Not a docstring (or another string nothing
        takes) while no file of the project names `__doc__`: its value is
        used nowhere."""
        found, bare = [], set()
        for node in ast.walk(self.trees[rel]):
            if isinstance(node, ast.Expr):
                bare.add(id(node.value))
            elif surrogate_in(node):
                found.append(node)
        if found and self.names_doc is None:
            self.names_doc = any("__doc__" in text for text in self.sources.values())
        if self.names_doc:
            bare = set()
        for node in found:
            if id(node) not in bare:
                self.mark_unsupported(rel, node, UNPAIRED_SURROGATE_IN_TEXT)

    def check_regex(self, rel, call, scope):
        """Marks a `re` call whose pattern the converted code cannot match
        like Python (issue #50): the model writes the regex crate, whose
        syntax and `$` differ. Stops on a pattern chosen at run time (an
        argument, a file's text: it would be read as regex syntax), on
        flags chosen at run time, and on a fixed pattern that uses what the
        regex crate lacks (lookaround, backreferences, conditionals, atomic
        groups, possessive repeats), that Python itself refuses (the regex
        crate may accept it, `(?<n>x)`), or whose `$` is not MULTILINE
        (Python's also matches before a final newline; the crate's does
        not). `re.escape(...)` parts are literal text in both."""
        found = scope.dotted(call.func)
        if not (found and found[0] == "std" and found[1] == "re" and found[2] in REGEX_FLAGS_AT):
            return
        name = found[2]
        args = list(call.args)
        pattern = args[0] if args else next((k.value for k in call.keywords if k.arg == "pattern"), None)
        flags_at = REGEX_FLAGS_AT[name]
        flags = args[flags_at] if len(args) > flags_at else next((k.value for k in call.keywords if k.arg == "flags"), None)
        if pattern is None:
            return
        texts = self.static_values(rel, pattern, scope, 0, False)
        if texts is None:
            self.mark_unsupported(rel, call, f"{REGEX_OUTSIDE_V1}: pattern chosen at run time (re.{name})")
            return
        value = 0 if flags is None else self.static_flags(flags, scope)
        if value is None:
            self.mark_unsupported(rel, call, f"{REGEX_OUTSIDE_V1}: flags chosen at run time (re.{name})")
            return
        if name != "compile":
            use = "search" if name in REGEX_SEARCH_USES else "fullmatch" if name == "fullmatch" else "other"
            for text in texts:
                why, helper = self.difference(text, value, use)
                if why:
                    why = self.carry(rel, call, texts, value, why, {name: [call.lineno]})
                    if why:
                        self.mark_unsupported(rel, call, f"{REGEX_OUTSIDE_V1}: {why} (re.{name})")
                    return
                if helper:
                    self.regex_helper_calls.add((rel, call.lineno))
            return
        # A compiled pattern with a `$` that is not MULTILINE: what it
        # means depends on the methods it is used by (issue #57), so they
        # must all be found: `re.compile(p).search(s)`, or a name bound
        # once (module constant or local) used only as `NAME.method(s)`.
        # The uses come grouped by method, and a pattern is judged once per
        # method, not once per use: n class attributes of one name would
        # otherwise judge n patterns against n uses each (review of #65).
        found = [why for why in (self.difference(text, value, "other")[0] for text in texts) if why]
        if not found:
            return
        # Where no use could take it (lookaround), they are not looked for.
        only = [why for why in found if not why.startswith(REGEX_DOLLAR)]
        if only:
            self.mark_unsupported(rel, call, f"{REGEX_OUTSIDE_V1}: {only[0]} (re.compile)")
            return
        uses = self.compiled_uses(rel, call)
        if uses is None:
            self.mark_unsupported(rel, call, f"{REGEX_OUTSIDE_V1}: {found[0]} (re.compile, uses not followed)")
            return
        key, by_method = uses
        helped = []
        for method, lines in by_method.items():
            use = "search" if method in REGEX_SEARCH_USES else "fullmatch" if method == "fullmatch" else "other"
            for text in texts:
                why, helper = self.difference(text, value, use)
                if why:
                    # Issue #182: one method `py::re` cannot serve: the
                    # rules write the pattern, for all its uses.
                    why = self.carry(rel, call, texts, value, why, by_method)
                    if why:
                        self.mark_unsupported(rel, call, f"{REGEX_OUTSIDE_V1}: {why} (re.compile used by .{method})")
                    return
                # The lines of one name's uses are recorded once, however
                # many patterns of that name need the helper.
                if helper and (key, method) not in self.helper_recorded:
                    helped.append((method, lines))
        for method, lines in helped:
            self.helper_recorded.add((key, method))
            self.regex_helper_calls.update((rel, line) for line in lines)

    def carry(self, rel, call, texts, flags, why, uses):
        """Issue #182: takes the pattern of `re` call `call` (`why`: what
        keeps the regex crate and `py::re` from it) as one the rules write,
        a `py::pattern::Pattern` whose methods give Python's own results,
        and returns None; or why it cannot be one: it is not one text, the
        reason is no `$`, `carried_regex` refuses it, or a method of `uses`
        ({method: [line, ...]}) is not one of the type's."""
        if not why.startswith(REGEX_DOLLAR) or len(texts) != 1 or ESCAPE_MARK in texts[0]:
            return why
        if not PATTERN_METHODS.issuperset(uses):
            return why
        at = (rel, call.lineno, call.col_offset)
        if at in self.patterns:
            return None
        # With every `$` MULTILINE, what else the crate lacks is left.
        other = self.difference(texts[0], flags | re.M, "other")[0]
        if other and not other.startswith(REGEX_DOLLAR):
            return other
        key = (texts[0], flags)
        if key not in self.translated:
            try:
                self.translated[key] = carried_regex(*key)
            except NotCarried as exc:
                self.translated[key] = str(exc)
        got = self.translated[key]
        if isinstance(got, str):
            return f"{why}, with {got}"
        rust, names, repeats = got
        if not repeats and not PATTERN_REPEATED.isdisjoint(uses):
            return f"{why}, in a pattern that may match no text before a longer one"
        # What the pattern is bound to: a constant of the module, an
        # attribute of a class, or a name (or nothing) in other code.
        stmt = self.parents(rel).get(id(call))
        owner = self.parents(rel).get(id(stmt))
        name = None
        if isinstance(stmt, (ast.Assign, ast.AnnAssign)) and stmt.value is call:
            target = stmt.targets[0] if isinstance(stmt, ast.Assign) else stmt.target
            name = target.id if isinstance(target, ast.Name) else None
        # The uses of a class attribute are found by its name alone: with
        # two classes that have one, they could be of either pattern.
        if name is not None and isinstance(owner, ast.ClassDef) and (
                self.class_names_bound(rel).get(name) != 1 or self.parents(rel).get(id(owner)) is not self.trees[rel]):
            return why
        entry = {
            "file": rel,
            "line": call.lineno,
            "source": ast.unparse(call),
            "rust": rust,
            "groups": [list(pair) for pair in names],
            "repeats": repeats,
            "uses": sorted({line for lines in uses.values() for line in lines}),
        }
        if name is not None:
            entry["name"] = name
            if isinstance(owner, ast.Module):
                entry["constant"] = True
            elif isinstance(owner, ast.ClassDef):
                entry["class"] = owner.name
        self.patterns[at] = entry
        return None

    def class_names_bound(self, rel):
        """How many class bodies of module `rel` bind each name, counted
        once per module."""
        cache = self.__dict__.setdefault("_class_names_bound", {})
        if rel not in cache:
            counts = {}
            for node in ast.walk(self.trees[rel]):
                if isinstance(node, ast.ClassDef):
                    names = {bound_name(n) for stmt in node.body if not isinstance(stmt, SCOPE_KINDS) for n in ast.walk(stmt)}
                    names |= {stmt.name for stmt in node.body if isinstance(stmt, SCOPE_KINDS)}
                    for name in names:
                        counts[name] = counts.get(name, 0) + 1
            cache[rel] = counts
        return cache[rel]

    def difference(self, text, flags, use):
        """`regex_difference`, judged once per (text, flags, use): the same
        pattern repeated is parsed once (review of #65)."""
        key = (text, flags, use)
        if key not in self.differences:
            self.differences[key] = regex_difference(text, flags, use)
        return self.differences[key]

    def static_values(self, rel, node, scope, depth, exact):
        """The texts a string fixed in the source can have, as a tuple (at
        most 64), or None: literals, `+`, `%`, f-strings, str methods on
        fixed texts (`BASE.replace("ab", "ef")`, `"|".join([A, B])`), a
        module constant bound once to one, and a parameter of a module
        function every call of which passes fixed texts (issue #59).
        Without `exact`, a `re.escape(...)` part is a placeholder letter
        (pattern checks); with it, such a part is not fixed (str methods
        must see the real text)."""
        if depth > 8:
            return None
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            return (node.value,)
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
            left = self.static_values(rel, node.left, scope, depth + 1, exact)
            right = self.static_values(rel, node.right, scope, depth + 1, exact)
            return combine([left, right], lambda a, b: joined((a, b)))
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Mod):
            left = self.static_values(rel, node.left, scope, depth + 1, True)
            parts = node.right.elts if isinstance(node.right, ast.Tuple) else [node.right]
            args = [self.static_args(rel, p, scope, depth + 1) for p in parts]
            if isinstance(node.right, ast.Tuple):
                return combine([left] + args, lambda t, *a: text_op(t, "%", (tuple(a),)))
            return combine([left] + args, lambda t, a: text_op(t, "%", (a,)))
        if isinstance(node, ast.Call) and scope.dotted(node.func) == ("std", "re", "escape"):
            return None if exact else (ESCAPE_MARK,)
        if isinstance(node, ast.JoinedStr):
            parts = []
            for value in node.values:
                if not isinstance(value, ast.FormattedValue):
                    parts.append((value.value,))
                elif value.conversion != -1 or value.format_spec is not None:
                    return None
                elif not exact and isinstance(value.value, ast.Call) and scope.dotted(value.value.func) == ("std", "re", "escape"):
                    parts.append((ESCAPE_MARK,))
                else:
                    parts.append(self.static_values(rel, value.value, scope, depth + 1, True))
            return combine(parts, lambda *p: joined(p))
        if (
            isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
            and node.func.attr in STR_METHODS and not node.keywords
            and not any(isinstance(a, ast.Starred) for a in node.args)
        ):
            receiver = self.static_values(rel, node.func.value, scope, depth + 1, True)
            args = [self.static_args(rel, a, scope, depth + 1) for a in node.args]
            method = node.func.attr
            return combine([receiver] + args, lambda t, *a: text_op(t, method, a))
        if isinstance(node, ast.Name):
            if not self.global_at(rel, node, node.id):
                return self.parameter_values(rel, node, scope, depth, exact)
            # Per name and depth, so a chain of constants (`A0 = A1 + A1`)
            # is read once per name, not once per path (issue #50 review).
            cache = self.__dict__.setdefault("_constant_patterns", {})
            key = (rel, node.id, depth, exact)
            if key not in cache:
                cache[key] = None  # a name that reaches itself is not fixed
                bound = self.module_constant(rel, node.id)
                if bound is not None:
                    cache[key] = self.static_values(rel, bound, scope, depth + 1, exact)
            return cache[key]
        return None

    def static_args(self, rel, node, scope, depth):
        """The values an argument of a str method fixed in the source can
        have: texts, numbers, or lists of texts (a list or tuple literal,
        for `join`), or None."""
        if isinstance(node, ast.Constant) and type(node.value) in (int, float):
            return (node.value,)
        if isinstance(node, (ast.List, ast.Tuple)):
            items = [self.static_values(rel, e, scope, depth + 1, True) for e in node.elts]
            return combine(items, lambda *e: list(e)) if items else ([],)
        return self.static_values(rel, node, scope, depth, True)

    def parameter_values(self, rel, node, scope, depth, exact):
        """Issue #59: the texts parameter `node` of a function at the top
        of module `rel` can have when every use of the function is a call
        in this module that passes fixed texts there (or leaves a fixed
        default), or None. Not when the function is decorated, used as a
        value, named by another module, or binds the parameter again."""
        inner = None
        for each, first, last in self.around(rel, node):
            if isinstance(each, (ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)):
                for gen in each.generators:
                    if any(isinstance(n, ast.Name) and n.id == node.id for n in ast.walk(gen.target)):
                        return None
            elif inner is None or first >= (inner.lineno, inner.col_offset):
                inner = each
        func = inner
        if not isinstance(func, (ast.FunctionDef, ast.AsyncFunctionDef)) or func.decorator_list:
            return None
        if self.parents(rel).get(id(func)) is not self.trees[rel]:
            return None  # not at the top of the module
        args = func.args
        positional = [a.arg for a in args.posonlyargs + args.args]
        if node.id not in positional and node.id not in [a.arg for a in args.kwonlyargs]:
            return None
        if self.module_bindings(rel).get(func.name, 0) != 1 or self.named_elsewhere(rel, func.name):
            return None
        bound, params, _ = self.names_in(rel, func)
        if bound.get(node.id, 0) or node.id in params:
            return None
        cache = self.__dict__.setdefault("_parameter_values", {})
        key = (rel, func.name, node.id, depth, exact)
        if key in cache:
            return cache[key]
        cache[key] = None  # a parameter that reaches itself is not fixed
        if node.id in positional:
            at = positional.index(node.id)
            first_default = len(positional) - len(args.defaults)
            default = args.defaults[at - first_default] if at >= first_default else None
        else:
            at = None
            default = args.kw_defaults[[a.arg for a in args.kwonlyargs].index(node.id)]
        calls = self.function_calls(rel, func.name)
        if not calls:
            return None
        found = []
        for call in calls:
            if any(isinstance(a, ast.Starred) for a in call.args) or any(k.arg is None for k in call.keywords):
                return None
            if at is not None and at < len(call.args):
                arg = call.args[at]
            else:
                arg = next((k.value for k in call.keywords if k.arg == node.id), default)
            got = None if arg is None else self.static_values(rel, arg, scope, depth + 1, exact)
            if got is None:
                return None
            found.extend(t for t in got if t not in found)
            if len(found) > STATIC_VALUES_MAX:
                return None
        cache[key] = tuple(found)
        return cache[key]

    def function_calls(self, rel, name):
        """The calls of module `rel`'s global `name` when every use of it
        in the module is a call (`name(...)`), else None."""
        cache = self.__dict__.setdefault("_function_calls", {})
        if (rel, name) not in cache:
            parents = self.parents(rel)
            calls = []
            for n in self.names_in(rel, self.trees[rel])[2].get(name, []):
                if not self.global_at(rel, n, name):
                    continue
                call = parents.get(id(n))
                if not (isinstance(call, ast.Call) and call.func is n):
                    calls = None
                    break
                calls.append(call)
            cache[(rel, name)] = calls
        return cache[(rel, name)]

    def parents(self, rel):
        """Each node of module `rel` (by id) to its parent, built once."""
        cache = self.__dict__.setdefault("_parents", {})
        if rel not in cache:
            found = {}
            for n in ast.walk(self.trees[rel]):
                for child in ast.iter_child_nodes(n):
                    found[id(child)] = n
            cache[rel] = found
        return cache[rel]

    def names_in(self, rel, root):
        """For node `root` of module `rel` (the module or a function),
        built once: how many nodes inside it bind each name (`root` itself
        not counted), the parameter names of the functions and lambdas
        inside it, and the `Load` reads of each name in `ast.walk` order.
        The rules that follow a name read these instead of walking the
        module once per name (review of #57: the time grew with the square
        of the module)."""
        cache = self.__dict__.setdefault("_names_in", {})
        key = (rel, id(root))
        if key not in cache:
            bound, params, loads = {}, set(), {}
            own = getattr(root, "args", None)
            for n in ast.walk(root):
                if n is root:
                    continue
                if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Load):
                    loads.setdefault(n.id, []).append(n)
                elif isinstance(n, ast.arguments) and n is not own:
                    params.update(a.arg for a in n.posonlyargs + n.args + n.kwonlyargs + [x for x in (n.vararg, n.kwarg) if x])
                name = bound_name(n)
                if name is not None:
                    bound[name] = bound.get(name, 0) + 1
            cache[key] = (bound, params, loads)
        return cache[key]

    def module_binds(self, rel, name):
        """Whether module `rel` binds `name` to something else than the
        built-in. `input = raw_input` does not: Python 3 has no `raw_input`,
        and a program for both versions keeps the built-in there."""
        bindings = self.module_bindings(rel)
        if name != "input" or name not in bindings or "raw_input" in bindings:
            return name in bindings
        cache = self.__dict__.setdefault("_binds_input", {})
        if rel not in cache:
            for_python2 = [
                n for n in ast.walk(self.trees[rel])
                if isinstance(n, ast.Assign) and isinstance(n.value, ast.Name) and n.value.id == "raw_input"
                and len(n.targets) == 1 and binds(n.targets[0], name) and self.global_at(rel, n, name)
            ]
            cache[rel] = bindings[name] > len(for_python2)
        return cache[rel]

    def builtin_lines(self, name):
        """The lines that name the built-in `name` (`builtin_at`)."""
        lines = {
            (rel, node.lineno)
            for rel, tree in self.trees.items()
            for node in self.names_in(rel, tree)[2].get(name, [])
            if self.builtin_at(rel, node, name)
        }
        return [{"file": file, "line": line} for file, line in sorted(lines)]

    def builtin_at(self, rel, node, name):
        """Whether `name`, read at `node`, is the built-in: neither the
        module nor a function, lambda, class body or comprehension around
        `node` binds it. A block that cannot be told apart from another
        (two lambdas on one line) counts as binding nothing."""
        if self.module_binds(rel, name) or self.bound_here_at(rel, node, name):
            return False
        blocks = [each for each, _, _ in self.around(rel, node) if not isinstance(each, COMPREHENSIONS)]
        if not blocks:
            return True
        kind = "class" if isinstance(blocks[-1], ast.ClassDef) else "function"
        label = "lambda" if isinstance(blocks[-1], ast.Lambda) else blocks[-1].name
        found = self.scope_index(rel).get((kind, blocks[-1].lineno, label), [])
        try:
            symbol = found[0].lookup(name) if len(found) == 1 else None
        except KeyError:
            symbol = None
        return symbol is None or not (symbol.is_imported() or symbol.is_free())

    def names_of(self, block):
        """The names that the code of a function or lambda binds itself,
        without its parameters: since Python 3.12 (PEP 709) its symtable may
        hold the targets of the comprehensions in it too."""
        cache = self.__dict__.setdefault("_names_of", {})
        if id(block) not in cache:
            names = cache[id(block)] = set()
            stack = list(block.body) if isinstance(block.body, list) else [block.body]
            while stack:
                n = stack.pop()
                if isinstance(n, COMPREHENSIONS):
                    names.update(w.target.id for w in ast.walk(n) if isinstance(w, ast.NamedExpr))
                    continue
                names.add(bound_name(n))
                if not isinstance(n, SCOPE_KINDS):
                    stack.extend(ast.iter_child_nodes(n))
        return cache[id(block)]

    def around(self, rel, node):
        """The functions, lambdas, classes and comprehensions of module
        `rel` whose span holds `node`, outermost first, as (node, start,
        end): found among its ancestors, so a lookup costs the depth of the
        tree, not the size of the module (review of #57). A decorator lies
        outside its function's span and is not counted inside it, nor are
        the parameter list, return annotation and class bases, which run
        in the code around (`runs_outside`, issue #62)."""
        parents = self.parents(rel)
        start, end = (node.lineno, node.col_offset), (node.end_lineno, node.end_col_offset)
        found = []
        child, each = node, parents.get(id(node))
        while each is not None:
            if isinstance(each, SCOPE_KINDS) and not runs_outside(each, child):
                first, last = (each.lineno, each.col_offset), (each.end_lineno, each.end_col_offset)
                if first <= start and end <= last:
                    found.append((each, first, last))
            child, each = each, parents.get(id(each))
        found.reverse()
        return found

    def reads_description(self, name):
        """Whether some file may read class attribute `name`, one of
        CLASS_DESCRIPTIONS: an attribute read of that name on anything, a
        string with it (`getattr(x, "__doc__")`, `"{0.__module__}"`; not a
        docstring, nor the name a `setattr` sets), or the name of one of its
        readers. Every file is read once, for all the names."""
        read = self.__dict__.setdefault("_descriptions_read", set())
        if not read:
            read.add(None)
            for tree in self.trees.values():
                skipped = set()
                for n in ast.walk(tree):
                    if isinstance(n, ast.Expr):
                        skipped.add(id(n.value))
                    elif attribute_set_of(n) is not None:
                        skipped.update(id(arg) for arg in n.args[1:2])
                    elif isinstance(n, ast.Attribute) and isinstance(n.ctx, ast.Load):
                        read.add(n.attr)
                    elif isinstance(n, ast.Name) and n.id not in CLASS_DESCRIPTIONS:
                        read.add(n.id)  # `__doc__` alone is the module's
                    elif isinstance(n, ast.alias):
                        read.add(n.name.split(".")[-1])
                    elif isinstance(n, ast.Constant) and isinstance(n.value, str) and id(n) not in skipped:
                        read.update(each for each in CLASS_DESCRIPTIONS if each in n.value)
        return name in read or any(each in read for each in CLASS_DESCRIPTIONS[name])

    def of_enclosing_function(self, rel, node, name):
        """Whether `name`, read at `node` in a function that does not bind
        it, is a parameter or local of a function around that one (not an
        import there, which may be the module)."""
        blocks = [each for each, _, _ in self.around(rel, node)
                  if isinstance(each, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef))]
        if not blocks or not self.free_in(rel, blocks[-1], name):
            return False
        for each in reversed(blocks[:-1]):
            # A class body's names are not seen from inside.
            if isinstance(each, ast.ClassDef) or self.free_in(rel, each, name):
                continue
            label = "lambda" if isinstance(each, ast.Lambda) else each.name
            found = self.scope_index(rel).get(("function", each.lineno, label), [])
            try:
                symbol = found[0].lookup(name) if len(found) == 1 else None
            except KeyError:
                symbol = None
            return symbol is not None and symbol.is_local() and not symbol.is_imported()
        return False

    def named_elsewhere(self, rel, name):
        """Whether another module may reach module `rel`'s `name`: it
        imports a name `name` (`from m import name`), imports `*`, or reads
        an attribute `name` (`m.name`)."""
        cache = self.__dict__.setdefault("_names_used", {})
        for other in self.trees:
            if other == rel:
                continue
            if other not in cache:
                used = set()
                for n in ast.walk(self.trees[other]):
                    if isinstance(n, ast.ImportFrom):
                        used.update(a.name for a in n.names)
                    elif isinstance(n, ast.Attribute):
                        used.add(n.attr)
                cache[other] = used
            if name in cache[other] or "*" in cache[other]:
                return True
        return False

    def method_use(self, rel, node):
        """(method, call) when `node` is only the receiver of a call
        `node.method(text)`, else None. A call with `pos`/`endpos` is
        named so: they move where `$` matches."""
        parents = self.parents(rel)
        attr = parents.get(id(node))
        if not (isinstance(attr, ast.Attribute) and attr.value is node):
            return None
        call = parents.get(id(attr))
        if not (isinstance(call, ast.Call) and call.func is attr):
            return None
        plain = (len(call.args) == 1 and not isinstance(call.args[0], ast.Starred) and not call.keywords) or (
            not call.args and [k.arg for k in call.keywords] == ["string"]
        )
        if attr.attr in REGEX_SEARCH_USES | {"fullmatch", "findall", "finditer"} and not plain:
            return (f"{attr.attr} with pos or endpos", call)
        return (attr.attr, call)

    def compiled_uses(self, rel, call):
        """The uses of the pattern `re.compile(...)` call `call` makes, as
        (key, {method: [line, ...]}) with the methods in first-use order
        and a key naming the list (the same for every pattern that shares
        it), or None when they cannot all be found: it is used directly
        (`re.compile(p).search(s)`), or bound to a name that nothing else
        binds and that is only used as `NAME.method(s)` (a module constant
        no other module names, a function's local no inner function reads,
        or a class attribute: `class_attribute_uses`)."""
        direct = self.method_use(rel, call)
        if direct:
            return (("call", rel, id(call)), {direct[0]: [direct[1].lineno]})
        stmt = self.parents(rel).get(id(call))
        if not (isinstance(stmt, (ast.Assign, ast.AnnAssign)) and stmt.value is call):
            return None
        targets = stmt.targets if isinstance(stmt, ast.Assign) else [stmt.target]
        if len(targets) != 1 or not isinstance(targets[0], ast.Name):
            return None
        name = targets[0].id
        owner = self.parents(rel).get(id(stmt))
        if self.global_at(rel, targets[0], name):
            if self.module_bindings(rel).get(name, 0) != 1 or self.named_elsewhere(rel, name):
                return None
            within = [n for n in self.names_in(rel, self.trees[rel])[2].get(name, []) if self.global_at(rel, n, name)]
            key = ("module", rel, name)
        elif isinstance(owner, ast.ClassDef):
            return self.class_attribute_uses(rel, owner, name)
        else:
            tables = self.scope_index(rel)
            around = [each for each, _, _ in self.around(rel, targets[0])
                      if isinstance(each, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef))]
            func = max(around, key=lambda f: (f.lineno, f.col_offset), default=None)
            if not isinstance(func, (ast.FunctionDef, ast.AsyncFunctionDef)):
                return None
            found = tables.get(("function", func.lineno, func.name), [])
            if len(found) != 1:
                return None
            try:
                symbol = found[0].lookup(name)
            except KeyError:
                return None
            if not symbol.is_local() or symbol.is_global() or symbol.is_parameter():
                return None
            stack = list(found[0].get_children())
            while stack:
                table = stack.pop()
                if name in table.get_identifiers():
                    return None  # an inner function, class or comprehension names it
                stack.extend(table.get_children())
            bound, _, loads = self.names_in(rel, func)
            if bound.get(name, 0) + (func.name == name) != 1:
                return None
            within = loads.get(name, [])
            key = ("local", rel, id(func), name)
        grouped = self.group_uses(rel, within)
        return None if grouped is None else (key, grouped)

    def group_uses(self, rel, nodes):
        """{method: [line, ...]} of the `NODE.method(s)` uses `nodes` are,
        in first-use order, or None when one of them is no such use."""
        grouped = {}
        for n in nodes:
            use = self.method_use(rel, n)
            if use is None:
                return None
            grouped.setdefault(use[0], []).append(use[1].lineno)
        return grouped

    def class_attribute_uses(self, rel, cls, name):
        """Issue #62: the uses, as `compiled_uses` gives them, of class
        attribute `name` bound in the body of class `cls`: every attribute
        `.name` of module `rel` (`class_attribute_reads`) and every `name`
        read inside the class. The attribute part is grouped once per
        (module, name), shared by every class with an attribute of that
        name (review of #65: n classes each with a `LINE` read the n uses
        n times)."""
        cache = self.__dict__.setdefault("_class_attribute_uses", {})
        if (rel, name) not in cache:
            reads = self.class_attribute_reads(rel, name)
            cache[(rel, name)] = None if reads is None else self.group_uses(rel, reads)
        shared = cache[(rel, name)]
        if shared is None:
            return None
        own = self.names_in(rel, cls)[2].get(name, [])
        if not own:
            return (("class", rel, name), shared)
        mine = self.group_uses(rel, own)
        if mine is None:
            return None
        merged = {method: list(lines) for method, lines in shared.items()}
        for method, lines in mine.items():
            merged.setdefault(method, []).extend(lines)
        return (("class", rel, name, id(cls)), merged)

    def class_attribute_reads(self, rel, name):
        """Issue #62: the attribute nodes `.name` of module `rel` that may
        read a class attribute `name`, when they can all be found: every
        one in the module (`self.name`, `Cls.name`, `obj.name`: whatever
        the receiver, each counts as a use, so another class's attribute of
        that name only adds uses). A store or `del` of an attribute `name`
        is among them and is no method use, so it stops the pattern too.
        None when another module reads an attribute `name` or imports a
        name `name`, or some module names it as a text
        (`getattr(x, "name")`) or reaches attributes by a name chosen at
        run time (`attribute_index`)."""
        if self.named_elsewhere(rel, name):
            return None
        for other in self.trees:
            _, texts, dynamic = self.attribute_index(other)
            if dynamic or name in texts:
                return None
        return self.attribute_index(rel)[0].get(name, [])

    def attribute_index(self, rel):
        """For module `rel`, built once (issue #62): its attribute nodes by
        name, the texts of its string constants, and whether it reaches
        attributes by a name chosen at run time: `getattr`, `setattr` or
        `delattr` called with a name that is not a literal or used as a
        value (`ga = getattr`), `vars`, `__dict__`, and the library's
        attribute readers (`operator.attrgetter`, `inspect.getmembers`,
        `__getattribute__`; review of #65)."""
        cache = self.__dict__.setdefault("_attribute_index", {})
        if rel not in cache:
            attrs, texts, dynamic = {}, set(), False
            called = {}
            for n in ast.walk(self.trees[rel]):
                if isinstance(n, ast.Attribute):
                    attrs.setdefault(n.attr, []).append(n)
                    dynamic = dynamic or n.attr == "__dict__" or n.attr in ATTRIBUTE_READERS
                elif isinstance(n, ast.Name) and n.id in ATTRIBUTE_READERS:
                    dynamic = True
                elif isinstance(n, ast.alias) and n.name.split(".")[-1] in ATTRIBUTE_READERS:
                    dynamic = True  # `from inspect import getmembers as members`
                elif isinstance(n, ast.Constant) and isinstance(n.value, str):
                    texts.add(n.value)
                elif isinstance(n, ast.Call) and isinstance(n.func, ast.Name) and n.func.id in ("getattr", "setattr", "delattr"):
                    called[n.func.id] = called.get(n.func.id, 0) + 1
                    given = n.args[1] if len(n.args) > 1 else None
                    dynamic = dynamic or not (isinstance(given, ast.Constant) and isinstance(given.value, str))
                elif isinstance(n, ast.Call) and isinstance(n.func, ast.Name) and n.func.id == "vars":
                    dynamic = True
            # A builtin read more often than it is called is passed around
            # as a value, and may be called with any name.
            loads = self.names_in(rel, self.trees[rel])[2]
            for builtin in ("getattr", "setattr", "delattr", "vars"):
                if len(loads.get(builtin, [])) > called.get(builtin, 0):
                    dynamic = True
            cache[rel] = (attrs, texts, dynamic)
        return cache[rel]

    def check_regex_outside_units(self, rel, scope):
        """Issue #62: checks the `re` calls of module `rel` in code no unit
        and no top-level check walks: function and lambda defaults,
        decorators, class bases and keywords, and the statements of a class
        body other than its methods and nested classes (they run once,
        when the definition runs). One walk of the module finds them, and
        each node is read once (`seen`): a lambda inside a default is not
        read again for its own defaults."""
        roots = []
        for node in ast.walk(self.trees[rel]):
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                roots.extend(node.decorator_list)
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)):
                roots.extend(node.args.defaults)
                roots.extend(d for d in node.args.kw_defaults if d is not None)
            elif isinstance(node, ast.ClassDef):
                roots.extend(node.bases)
                roots.extend(k.value for k in node.keywords)
                roots.extend(s for s in node.body if not isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)))
        seen = set()
        for root in roots:
            stack = [root]
            while stack:
                n = stack.pop()
                if id(n) in seen:
                    continue
                seen.add(id(n))
                if isinstance(n, ast.Call):
                    self.check_regex(rel, n, scope)
                stack.extend(ast.iter_child_nodes(n))

    def module_constant(self, rel, name):
        """The value of the one top-level `name = value` of module `rel`
        when nothing else in the module binds `name`, or None."""
        cache = self.__dict__.setdefault("_module_constants", {})
        if rel not in cache:
            # The values each name is bound to at the top of the module,
            # read once per module, not once per name (review of #57).
            values = {}
            for stmt in self.trees[rel].body:
                if isinstance(stmt, (ast.Assign, ast.AnnAssign)) and stmt.value is not None:
                    targets = stmt.targets if isinstance(stmt, ast.Assign) else [stmt.target]
                    for each in {t.id for t in targets if isinstance(t, ast.Name)}:
                        values.setdefault(each, []).append(stmt.value)
            cache[rel] = values
        bound = cache[rel].get(name, [])
        return bound[0] if len(bound) == 1 and self.module_bindings(rel).get(name, 0) == 1 else None

    def not_negative(self, rel, call):
        """Whether the one argument of `call` is a number that is known not
        to be negative: written there, or the module's constant."""
        if len(call.args) != 1 or call.keywords:
            return False
        value = call.args[0]
        if isinstance(value, ast.Name) and value.id not in self.rebound_outside.get(rel, ()) and self.global_at(rel, call, value.id):
            value = self.module_constant(rel, value.id)
        return isinstance(value, ast.Constant) and type(value.value) in (int, float) and value.value < 1e9

    def scope_index(self, rel):
        """For module `rel`, built once: its symtable blocks by (kind,
        line, name). The blocks around a node are found with `around`."""
        cache = self.__dict__.setdefault("_scope_index", {})
        if rel not in cache:
            tables = {}
            stack = [self.tables[rel]]
            while stack:
                table = stack.pop()
                key = (table.get_type(), table.get_lineno(), table.get_name())
                tables.setdefault(key, []).append(table)
                stack.extend(table.get_children())
            cache[rel] = tables
        return cache[rel]

    def free_in(self, rel, block, name):
        """Whether `name` in function or class `block` is an enclosing
        function's (symtable): it is read or, declared `nonlocal`, bound
        there."""
        kind = "class" if isinstance(block, ast.ClassDef) else "function"
        label = "lambda" if isinstance(block, ast.Lambda) else block.name
        found = self.scope_index(rel).get((kind, block.lineno, label), [])
        try:
            return len(found) == 1 and found[0].lookup(name).is_free()
        except KeyError:
            return False

    def bound_here_at(self, rel, node, name):
        """Whether `name` at `node` is a name the innermost function,
        lambda or class around it binds itself, as a parameter or a local
        (symtable), or a comprehension's target there: a value that is not
        the module's binding of `name` (issue #83). Not when the block
        imports the name (that may be the module), reads it from an
        enclosing function (followed no further), declares it `global`, or
        cannot be told apart from another block (two lambdas on one line):
        then the module's binding may be meant.

        Issue #86: a comprehension's first iterable runs in the scope
        around it, so the comprehension's targets do not bind a name there
        (`[c for config in [config]]`). A class body binds a name for a read
        only after a statement of its own binds it (`settings = settings`
        reads the module's), and a comprehension in a class body does not
        see the class's names at all."""
        tables = self.scope_index(rel)
        inner = None
        hidden = False
        comprehensions = (ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)
        for each, first, last in self.around(rel, node):
            if isinstance(each, comprehensions):
                if spans(each.generators[0].iter, node):
                    continue
                for gen in each.generators:
                    if any(isinstance(n, ast.Name) and n.id == name for n in ast.walk(gen.target)):
                        return True
                hidden = True
            elif inner is None or first >= (inner.lineno, inner.col_offset):
                inner = each
                hidden = False
        if inner is None:
            return False
        kind = "class" if isinstance(inner, ast.ClassDef) else "function"
        label = "lambda" if isinstance(inner, ast.Lambda) else inner.name
        found = tables.get((kind, inner.lineno, label), [])
        if len(found) != 1:
            return False
        try:
            symbol = found[0].lookup(name)
        except KeyError:
            return False
        if symbol.is_imported() or symbol.is_free() or symbol.is_declared_global():
            return False
        if kind == "class":
            return symbol.is_local() and not hidden and self.class_binds_before(inner, node, name)
        return symbol.is_parameter() or symbol.is_local() and name in self.names_of(inner)

    def class_binds_before(self, klass, node, name):
        """Whether class body `klass` binds `name` in a statement of its
        own that ends before `node` starts: only then does a read of `name`
        in the body find the class's binding, not the module's (issue
        #86). Counted: assignments (`=`, `+=`, annotated with a value),
        `def` and `class`; not bindings inside `if`, `for`, `try`, `with`
        or `match`, which may not run, nor `:=` (the read is then taken as
        the module's, which stops the conversion where a module is used as
        a value). The first binding of each name is found once per class,
        so the cost is the class body's size."""
        cache = self.__dict__.setdefault("_class_first_bindings", {})
        firsts = cache.get(id(klass))
        if firsts is None:
            firsts = cache[id(klass)] = {}
            for stmt in klass.body:
                end = (stmt.end_lineno, stmt.end_col_offset)
                if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                    firsts.setdefault(stmt.name, end)
                elif isinstance(stmt, (ast.Assign, ast.AugAssign, ast.AnnAssign)):
                    if isinstance(stmt, ast.AnnAssign) and stmt.value is None:
                        continue
                    targets = stmt.targets if isinstance(stmt, ast.Assign) else [stmt.target]
                    for target in targets:
                        for n in ast.walk(target):
                            if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store):
                                firsts.setdefault(n.id, end)
        end = firsts.get(name)
        return end is not None and end <= (node.lineno, node.col_offset)

    def global_at(self, rel, node, name):
        """Whether `name` at `node` is the module's global: not a local, a
        parameter or a closure variable of the innermost function, lambda
        or class around it (symtable), nor a comprehension's target. Not
        when that block cannot be told apart from another (two lambdas on
        one line)."""
        tables = self.scope_index(rel)
        inner = None
        comprehensions = (ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)
        for each, first, last in self.around(rel, node):
            if isinstance(each, comprehensions):
                for gen in each.generators:
                    if any(isinstance(n, ast.Name) and n.id == name for n in ast.walk(gen.target)):
                        return False
            elif inner is None or first >= (inner.lineno, inner.col_offset):
                inner = each
        if inner is None:
            return True
        kind = "class" if isinstance(inner, ast.ClassDef) else "function"
        label = "lambda" if isinstance(inner, ast.Lambda) else inner.name
        found = tables.get((kind, inner.lineno, label), [])
        if len(found) != 1:
            return False
        try:
            symbol = found[0].lookup(name)
        except KeyError:
            return True
        return symbol.is_global() and not (symbol.is_local() or symbol.is_parameter() or symbol.is_free())

    def constant_number(self, rel, call, found):
        """[`number_of_constants`] of a call in `rel` whose name resolves to
        `found`; None also when the module, or the function around the
        call, binds `float` or `int` to something else."""
        if not found or found[0] != "builtin":
            return None
        number = number_of_constants(found[2], call)
        if number is None or self.module_bindings(rel).get(found[2]) or not self.global_at(rel, call, found[2]):
            return None
        return number

    def field_names(self):
        """The names of the fields of the project's classes."""
        if "_field_names" not in self.__dict__:
            self._field_names = {field["name"] for item in self.classes.values() for field in item.get("fields", [])}
        return self._field_names

    def module_bindings(self, rel):
        """How many places bind each module global of `rel`, counted once
        per module: assignments, `for`/`with` targets, `except ... as`,
        `match` captures, imports and definitions in module-level code
        (also inside if/try/with/for/while/match), and each function or
        class that declares the name `global` and binds it (symtable)."""
        cache = self.__dict__.setdefault("_module_bindings", {})
        if rel in cache:
            return cache[rel]
        counts = {}

        def bind(name):
            if name:
                counts[name] = counts.get(name, 0) + 1

        # Module-level code only: the bodies of functions, lambdas and
        # classes are their own scopes (their `global` bindings are counted
        # below).
        def scan(node):
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                bind(node.name)
                return
            if isinstance(node, ast.Lambda):
                return
            if isinstance(node, (ast.Import, ast.ImportFrom)):
                for a in node.names:
                    bind(a.asname or a.name.split(".")[0])
                return
            if isinstance(node, ast.Name) and isinstance(node.ctx, (ast.Store, ast.Del)):
                bind(node.id)
            elif isinstance(node, (ast.ExceptHandler, ast.MatchAs, ast.MatchStar)):
                bind(node.name)
            elif isinstance(node, ast.MatchMapping):
                bind(node.rest)
            for child in ast.iter_child_nodes(node):
                scan(child)
        scan(self.trees[rel])
        stack = list(self.tables[rel].get_children())
        while stack:
            table = stack.pop()
            for symbol in table.get_symbols():
                if symbol.is_declared_global() and symbol.is_assigned():
                    bind(symbol.get_name())
            stack.extend(table.get_children())
        cache[rel] = counts
        return counts

    def static_flags(self, node, scope):
        """The value of `re` flags fixed in the source (`re.M | re.I`,
        `0`), or None."""
        if isinstance(node, ast.Constant) and type(node.value) is int:
            return node.value
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.BitOr):
            left, right = self.static_flags(node.left, scope), self.static_flags(node.right, scope)
            return None if left is None or right is None else left | right
        found = scope.dotted(node)
        if found and found[0] == "std" and found[1] in ("re", "re.RegexFlag"):
            flag = getattr(re, found[2], None)
            if isinstance(flag, re.RegexFlag):
                return int(flag)
        return None

    def gives_with_star(self, rel, name):
        """Whether `from rel import *` may give `name`: what a literal
        `__all__` lists, else each name without an underscore in front."""
        cache = self.__dict__.setdefault("_star_lists", {})
        if rel not in cache:
            found = [
                stmt.value for stmt in self.trees[rel].body
                if isinstance(stmt, ast.Assign) and any(isinstance(t, ast.Name) and t.id == "__all__" for t in stmt.targets)
            ]
            listed = found[0].elts if len(found) == 1 and isinstance(found[0], (ast.List, ast.Tuple)) else [None]
            values = [getattr(e, "value", None) for e in listed]
            sure = self.module_bindings(rel).get("__all__") == 1 and all(isinstance(v, str) for v in values)
            cache[rel] = set(values) if sure else None
        return not name.startswith("_") if cache[rel] is None else name in cache[rel]

    def top_names(self, rel):
        """Names module `rel` binds in its own top-level code (definitions,
        assignments, imports, also inside top-level if/try/with): what
        `from pkg import name` finds in `pkg/__init__.py` before Python
        looks for a submodule `pkg/name.py`."""
        cache = self.__dict__.setdefault("_top_names", {})
        if rel not in cache:
            found = set()

            def bind(target):
                found.update(n.id for n in ast.walk(target) if isinstance(n, ast.Name))

            def scan(stmts):
                for stmt in stmts:
                    if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                        found.add(stmt.name)
                    elif isinstance(stmt, ast.Assign):
                        for target in stmt.targets:
                            bind(target)
                    elif isinstance(stmt, (ast.AnnAssign, ast.AugAssign, ast.For)):
                        bind(stmt.target)
                    elif isinstance(stmt, ast.TypeAlias):
                        found.add(stmt.name.id)
                    elif isinstance(stmt, ast.Import):
                        found.update(a.asname or a.name.split(".")[0] for a in stmt.names)
                    elif isinstance(stmt, ast.ImportFrom):
                        found.update(a.asname or a.name for a in stmt.names if a.name != "*")
                    for field in ("body", "orelse", "finalbody"):
                        if not isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                            scan(getattr(stmt, field, []) or [])
                    for handler in getattr(stmt, "handlers", []) or []:
                        scan(handler.body)

            scan(self.trees[rel].body)
            cache[rel] = found
        return cache[rel]

    def resolve_module(self, name, rel, level):
        """The project file an import names, or None for a standard module."""
        return self.by_module.get(self.dotted_module(name, rel, level))

    def module_called(self, dotted):
        """What `dotted`, a module or a folder of modules, is as a value:
        ("project", file, None), ("package", dotted, None) for a folder
        without an `__init__.py`, or None."""
        if dotted in self.by_module:
            return ("project", self.by_module[dotted], None)
        return ("package", dotted, None) if dotted in self.packages else None

    def own_names(self, rel):
        """The names that statements at the top of module `rel` define:
        functions, classes, values."""
        cache = self.__dict__.setdefault("_own_names", {})
        if rel not in cache:
            names = cache[rel] = set()
            for node in self.trees[rel].body:
                if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                    names.add(node.name)
                elif isinstance(node, ast.TypeAlias):
                    names.add(node.name.id)
                elif isinstance(node, ast.Assign) or isinstance(node, ast.AnnAssign) and node.value is not None:
                    for target in node.targets if isinstance(node, ast.Assign) else [node.target]:
                        names.update(n.id for n in ast.walk(target) if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store))
        return cache[rel]

    def handed(self, rel, name):
        """Where module `rel` has `name` from when it does not define it: what
        an import of its own code says (`from .animal import Dog` in the
        `__init__.py` of a package), as `Scope.lookup` gives it, the module
        that a `from .animal import *` takes it from, or a module of the
        package. One step; None when `rel` defines the name or has none."""
        scope = self.scopes[rel]
        if name in self.own_names(rel):
            return None
        if name in scope.handed:
            return scope.handed[name]
        if self.module_bindings(rel).get(name):
            return None  # a statement or a function sets it
        return self.starred(rel, name) or (
            self.module_called(f"{module_name_of(rel)}.{name}") if rel.endswith("__init__.py") and module_name_of(rel) else None)

    def starred(self, rel, name):
        """The module that gives `rel` the name `name` by a `from .. import
        *`, as ("project", file, name): the last one that has it. Only what
        is asked for is kept: a table of every name for each of n modules
        in a chain grew with n² (issue #372)."""
        if not self.scopes[rel].stars or name not in self.names_anywhere():
            return None
        if (rel, name) not in self.star_sources:
            way, seen, source = [(rel, reversed(self.scopes[rel].stars))], {rel}, None
            while way and source is None:
                star = next((each for each in way[-1][1] if self.gives_with_star(each, name)), None)
                if star is None:
                    way.pop()
                elif self.module_bindings(star).get(name):
                    source = star
                elif star not in seen:
                    seen.add(star)
                    way.append((star, reversed(self.scopes[star].stars)))
            for each in seen if source is None else (each for each, _ in way):
                self.star_sources[(each, name)] = source
        source = self.star_sources[(rel, name)]
        return source and ("project", source, name)

    def names_anywhere(self):
        """Every name that a module of the project binds or imports, also in
        a function, and each part of the names of the modules."""
        if self.known_names is None:
            self.known_names = {part for dotted in self.packages for part in dotted.split(".")}
            for rel, tree in self.trees.items():
                self.known_names.update(self.module_bindings(rel))
                for n in ast.walk(tree):
                    if isinstance(n, (ast.Import, ast.ImportFrom)):
                        self.known_names.update(a.asname or a.name.split(".")[0] for a in n.names)
        return self.known_names

    def origin(self, rel, name):
        """What `name` of module `rel` is, as `Scope.lookup` gives it, where
        it is defined: through every module that only hands it on. A name in
        a circle of imports, or that no module has, stays what it is. Each
        name is followed once."""
        at, way = ("project", rel, name), []
        while at not in self.origins:
            self.origins[at] = at
            way.append(at)
            found = self.handed(at[1], at[2])
            if found is None:
                break
            at = found
            if at[0] != "project" or at[2] is None:
                break
        end = self.origins.get(at, at)
        for each in way:
            self.origins[each] = end
        return end

    def parent(self, cls):
        """The project class (file, name) that a project class comes from."""
        extends = (self.classes.get(cls) or {}).get("extends") or {}
        return (extends["file"], extends["name"]) if extends.get("kind") == "named" else None

    def inherited(self, cls, name):
        """The unit of the method `name` of a class, its own or a parent's."""
        for _ in range(64):
            if cls is None:
                break
            if (cls[0], f"{cls[1]}.{name}") in self.units:
                return cls[0], f"{cls[1]}.{name}"
            cls = self.parent(cls)
        return None

    def owners(self, found):
        """Who the owners of `Analyzer.value` are, with what a call gave
        followed to what it is known to be a part of: each with how many new
        containers the call put around it."""
        owners = {}
        for who, depth in found:
            if not is_result(who):
                owners[who] = 0
            elif who[1] < len(self.result_parts):
                for end, inside, known in sorted(self.result_parts[who[1]], key=str):
                    if known:
                        around = min(max(inside - who[2], 0) + depth, DEEPEST)
                        owners[end] = min(owners.get(end, around), around)
        return owners

    def join_overriding(self):
        """Makes a unit for the methods that classes below its own have in
        place of a method (`below`): an object of a type may be of one. A
        call names that unit, not each of them."""
        found = {}
        for keys in self.methods_by_name().values():
            for key in keys:
                over = self.inherited(self.parent(self.units[key].cls), key[1].rsplit(".", 1)[-1])
                if over is not None and over != key:
                    found.setdefault(over, []).append(key)
        for over, keys in found.items():
            fn = self.units[over].fn
            fn = {"params": [{**p, "mutated": False} for p in fn["params"]], "returns": fn["returns"], "throws": False}
            unit = self.units[self.below(over)] = Unit("", over[1], None, fn, method={"is_static": False, "mutates_this": False})
            for key in keys + [self.below(key) for key in keys if key in found]:
                unit.sites.append((key, "calls a method of a class below (line 0)", []))
                unit.self_calls.add(key)
                unit.arg_uses += [(p["name"], key, i) for i, p in enumerate(fn["params"])]

    @staticmethod
    def below(key):
        return ("<below>", f"{key[0]}:{key[1]}")

    def methods_by_name(self):
        """name -> the unit keys of the methods of that name on an object."""
        if self.named_methods is None:
            self.named_methods = {}
            for key in sorted(key for key, unit in self.units.items() if unit.method is not None and not unit.method["is_static"]):
                self.named_methods.setdefault(key[1].rsplit(".", 1)[-1], []).append(key)
        return self.named_methods

    def changes_argument(self, scope, call):
        """Whether `call` is seen to be one of a standard function that
        changes its first argument: `heapq.heappush(h, x)`, also through a
        module of the project (`util.heapq.heappush(h, x)`), but not
        `*args`."""
        bound = self.bound_call(scope, call)
        if bound is not None:
            return bound.func.attr in MUTATING_METHODS or bound.func.attr in ("__setitem__", "__delitem__")
        found = scope.dotted(call.func)
        if not found or found[0] != "std" or found[2] not in CHANGING_FUNCTIONS.get(found[1], ()):
            return False
        root = root_of(call.func)
        return bool(call.args) and not isinstance(call.args[0], ast.Starred) and not self.bound_here_at(scope.rel, root, root.id)

    def bound_call(self, scope, call):
        """`rows.append(1)` for `list.append(rows, 1)`, a method of a
        container called by the name of the type; None for another call."""
        func = call.func
        if not isinstance(func, ast.Attribute) or not isinstance(func.value, (ast.Name, ast.Attribute)) or not call.args or (
                isinstance(call.args[0], ast.Starred) or scope.dotted(func.value) not in CONTAINER_TYPES):
            return None
        root = root_of(func)
        if self.bound_here_at(scope.rel, root, root.id):
            return None
        on = ast.copy_location(ast.Attribute(value=call.args[0], attr=func.attr, ctx=ast.Load()), func)
        return ast.copy_location(ast.Call(func=on, args=call.args[1:], keywords=call.keywords), call)

    def dotted_module(self, name, rel, level):
        """The dotted name an import in `rel` means, whether or not the
        project has a file of it."""
        if level:
            base = rel.split("/")[:-1]
            if level > 1:
                base = base[: len(base) - (level - 1)]
            return ".".join(base + ([name] if name else []))
        return name or ""


# ---------------------------------------------------------------- snippets


def snippet(rel, source_lines, node):
    first = min([node.lineno] + [d.lineno for d in getattr(node, "decorator_list", [])])
    last = node.end_lineno
    text = "\n".join(source_lines[first - 1:last])
    col = node.col_offset + 1 if first == node.lineno else 1
    return {"span": {"line": first, "column": col, "end_line": last}, "source": text}


def literal_of(node):
    """The value of a literal string, number or boolean (negative numbers
    too), else None."""
    if isinstance(node, ast.Constant) and isinstance(node.value, (str, bool, int, float)) and not isinstance(node.value, complex):
        return node.value
    if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.USub) and isinstance(node.operand, ast.Constant):
        value = node.operand.value
        if isinstance(value, (int, float)) and not isinstance(value, bool):
            return -value
    return None


def number_of_constants(name, call):
    """The number a call of the builtin `float` or `int` with constant
    arguments gives (`float("-inf")`, `int("ff", 16)`), else None: such a
    call either always fails or never does, and Python itself says which."""
    if name not in ("float", "int") or call.keywords or len(call.args) > 2:
        return None
    values = [literal_of(a) for a in call.args]
    if any(v is None for v in values):
        return None
    try:
        return {"float": float, "int": int}[name](*values)
    except (ValueError, TypeError, OverflowError):
        return None


def json_literal(value):
    """`value` when JSON (and Rust) holds it, else None: not NaN, not an
    infinity, not a text with a surrogate (issue #135)."""
    if isinstance(value, float) and (value != value or value in (float("inf"), float("-inf"))):
        return None
    if isinstance(value, str) and SURROGATE.search(value):
        return None
    return value


def module_code_of(tree):
    """The nodes of a module's own code, also inside its `if` and `try`: not
    those of functions, lambdas and classes."""
    todo = list(tree.body)
    while todo:
        node = todo.pop()
        yield node
        if not isinstance(node, SCOPE_KINDS):
            todo.extend(ast.iter_child_nodes(node))


def type_vars_of(tree):
    """The type variables a module makes at its top level: name to its
    `TypeVar(...)` call. Read from the module's own imports, before any
    module's names are bound: another module may import them. A call with a
    call in it (`TypeVar(say("T"))`) may do something when it runs, so it
    stays a value."""
    direct, modules = set(), set()
    for node in tree.body:
        if isinstance(node, ast.ImportFrom) and node.module == "typing" and not node.level:
            direct.update(a.asname or a.name for a in node.names if a.name == "TypeVar")
        elif isinstance(node, ast.Import):
            modules.update(a.asname or a.name for a in node.names if a.name == "typing")
    out = {}
    for node in tree.body:
        name = Extractor.const_target(node) if isinstance(node, (ast.Assign, ast.AnnAssign)) else None
        call = node.value if name else None
        if not isinstance(call, ast.Call) or not call.args:
            continue
        inside = [n for a in [*call.args, *(k.value for k in call.keywords)] for n in ast.walk(a)]
        if any(isinstance(n, (ast.Call, ast.NamedExpr)) for n in inside):
            continue
        func = call.func
        if isinstance(func, ast.Name) and func.id in direct or (
            isinstance(func, ast.Attribute) and func.attr == "TypeVar"
            and isinstance(func.value, ast.Name) and func.value.id in modules
        ):
            out[name] = call
    return out


def unbounded(bound):
    """Whether a type variable's bound asks for nothing the rules leave
    out: none at all, `object` or `Hashable`."""
    if isinstance(bound, ast.Constant) and isinstance(bound.value, str):
        return bound.value.split(".")[-1] in ("Hashable", "object")
    return bound is None or ast.unparse(bound).split(".")[-1] in ("Hashable", "object")


def decorator_name(node):
    target = node.func if isinstance(node, ast.Call) else node
    if isinstance(target, ast.Name):
        return target.id
    if isinstance(target, ast.Attribute):
        return target.attr
    return ast.unparse(node)


# ---------------------------------------------------------------- modules


class Scope:
    """Names a module binds: imports, classes, functions, constants."""

    def __init__(self, program, rel):
        self.program = program
        self.rel = rel
        # local name -> (module, name or None) for standard modules
        self.std = {}
        # local name -> (file, name) for project names, as the import says;
        # (file, None) for a module
        self.project = {}
        # local name -> `shop` for the `shop` that `import shop.cart` binds
        self.packages = {}
        # What the imports in the module's own code bind, which other modules
        # can take from here: name -> what `lookup` gives, one step on.
        self.handed = {}
        # The files that `from x import *` takes every name of, each once, in
        # order of the last import.
        self.stars = {}
        self.local_types = set()

    def lookup(self, local):
        """What a name of the module is where it is defined, however many
        modules hand it on: (kind, a, b), ("std", module, name), ("project",
        file, name), ("local", rel, name) or None. A module of the project is
        ("project", file, None), and ("package", dotted name, None) without a
        file."""
        if local in self.packages:
            return self.program.module_called(self.packages[local])
        if local in self.project:
            file, name = self.project[local]
            return ("project", file, None) if name is None else self.program.origin(file, name)
        if local in self.std:
            module, name = self.std[local]
            return ("std", module, name)
        if local in self.local_types:
            return ("local", self.rel, local)
        if self.stars and not self.program.module_bindings(self.rel).get(local):
            found = self.program.starred(self.rel, local)
            return found and self.program.origin(*found[1:])
        return None

    def dotted(self, node):
        """For `a.b.c`: the resolved (kind, module or file, name)."""
        if isinstance(node, ast.Name):
            return self.lookup(node.id) or ("builtin", None, node.id)
        taken = self.taken(node)
        return self.defined(taken) if taken else None

    def dotted_by(self, root, names):
        """`dotted` for `root.b.c`, with `names` for what follows the root."""
        if not names:
            return self.dotted(root)
        taken = self.taken_by(root, names)
        return self.defined(taken) if taken else None

    def defined(self, found):
        """A name of a project module, where it is defined."""
        return self.program.origin(*found[1:]) if found[0] == "project" and found[2] is not None else found

    def taken(self, node):
        """The same for an attribute, a name of a project module as that
        module has it: ("project", "util.py", "os") for `util.os`. A loop: a
        chain is as long as the program makes it."""
        root, names = steps_of(node)
        return self.taken_by(root, names) if names and isinstance(root, ast.Name) else None

    def taken_by(self, root, names):
        found = self.dotted(root)
        for i, attr in enumerate(names):
            kind, where, name = self.defined(found) if i else found
            if kind == "std":
                found = ("std", where if name is None else f"{where}.{name}", attr)
            elif name is None and kind == "project":
                found = ("project", where, attr)
            else:
                found = self.program.module_called(f"{where}.{attr}") if kind == "package" else None
            if found is None:
                return None
        return found


class TypeReader:
    """Annotations to IR types, in the scope of one module."""

    def __init__(self, program, scope):
        self.program = program
        self.scope = scope
        # The outermost string annotation being read: what it is parsed
        # into has positions of its own, which no mark may use.
        self.quoted = None

    def read(self, node, params=()):
        if node is None:
            return dict(UNKNOWN)
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            try:
                inner = ast.parse(node.value, mode="eval").body
            except (SyntaxError, ValueError):  # ValueError: a surrogate
                return {"kind": "other", "text": node.value}
            outer = self.quoted
            self.quoted = outer or node
            try:
                return self.read(inner, params)
            finally:
                self.quoted = outer
        if isinstance(node, ast.Constant) and node.value is None:
            return {"kind": "null"}
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.BitOr):
            return self.union([self.read(node.left, params), self.read(node.right, params)])
        if isinstance(node, ast.Subscript):
            return self.generic(node, params)
        if isinstance(node, ast.Name) and node.id in params:
            return {"kind": "type_param", "name": node.id}
        variable = self.type_var(node)
        if variable is not None:
            # Outside the class or function it belongs to, or one whose
            # bound the rules do not carry over: the reason names it.
            return {"kind": "other", "text": ast.unparse(variable)}
        return self.simple(node)

    def type_var(self, node):
        """The `TypeVar(...)` call a name in an annotation stands for, of
        this module or imported from another, else None."""
        if not isinstance(node, ast.Name):
            return None
        found = self.scope.lookup(node.id)
        if found is None:
            return self.program.type_vars.get((self.scope.rel, node.id))
        return self.program.type_vars.get((found[1], found[2])) if found[0] == "project" else None

    def type_vars_in(self, annotations):
        """The type variables some annotations name, in the order written,
        also inside quoted ones (`"Stack[T]"`); a `Literal["T"]` names
        none."""
        out = []
        if not self.program.type_vars:
            return out

        def visit(node):
            if isinstance(node, ast.Constant) and isinstance(node.value, str):
                try:
                    node = ast.parse(node.value, mode="eval").body
                except (SyntaxError, ValueError):
                    return
                if isinstance(node, ast.Constant):
                    return
            if isinstance(node, ast.Subscript) and ast.unparse(node.value).split(".")[-1] == "Literal":
                return
            if self.type_var(node) is not None and node.id not in out:
                out.append(node.id)
            for child in ast.iter_child_nodes(node):
                visit(child)

        for annotation in annotations:
            if annotation is not None:
                visit(annotation)
        return out

    def union(self, types):
        flat = []
        for t in types:
            for part in t["types"] if t.get("kind") == "union" else [t]:
                if part not in flat:
                    flat.append(part)
        return flat[0] if len(flat) == 1 else {"kind": "union", "types": flat}

    def simple(self, node):
        found = self.scope.dotted(node)
        text = ast.unparse(node)
        if found is None:
            return {"kind": "other", "text": text}
        kind, where, name = found
        if kind == "builtin":
            return {
                "int": {"kind": "int"},
                "float": {"kind": "float"},
                "str": {"kind": "string"},
                "bool": {"kind": "boolean"},
                "None": {"kind": "null"},
                "object": {"kind": "any"},
                "list": {"kind": "array", "element": dict(UNKNOWN)},
                "dict": {"kind": "map", "key": dict(UNKNOWN), "value": dict(UNKNOWN)},
                "set": {"kind": "set", "element": dict(UNKNOWN)},
                "frozenset": {"kind": "set", "element": dict(UNKNOWN)},
                "tuple": {"kind": "array", "element": dict(UNKNOWN)},
            }.get(name, {"kind": "other", "text": text})
        if kind == "std":
            if (where, name) in RUNTIME_TYPES:
                return {"kind": "runtime", "name": RUNTIME_TYPES[(where, name)], "args": []}
            if (where, name) in (("typing", "Any"),):
                return {"kind": "any"}
            if (where, name) in (("re", "Pattern"), ("typing", "Pattern")):
                return {"kind": "regexp"}
            # A bare `Counter` leaves the counts open: the run shows them
            # (`self.items[item] += 1.5` counts floats).
            if (where, name) in (("collections", "Counter"), ("typing", "Counter")):
                return {"kind": "counter", "key": dict(UNKNOWN), "value": dict(UNKNOWN)}
            if (where, name) in (("collections", "defaultdict"), ("typing", "DefaultDict")):
                return {"kind": "default_dict", "key": dict(UNKNOWN), "value": dict(UNKNOWN)}
            if (where, name) in SEQUENCE_GENERICS:
                return {"kind": "array", "element": dict(UNKNOWN)}
            if (where, name) in MAPPING_GENERICS:
                return {"kind": "map", "key": dict(UNKNOWN), "value": dict(UNKNOWN)}
            return {"kind": "other", "text": text}
        # A project or local class, enum or alias.
        if (where, name) in self.program.declared:
            return {"kind": "named", "name": name, "file": where, "args": []}
        return {"kind": "other", "text": text}

    def generic(self, node, params):
        base = self.scope.dotted(node.value)
        args = node.slice.elts if isinstance(node.slice, ast.Tuple) else [node.slice]
        key = (base[1], base[2]) if base and base[0] == "std" else (None, base[2]) if base and base[0] == "builtin" else None
        read = lambda n: self.read(n, params)  # noqa: E731
        if key is None:
            if base and base[0] in ("project", "local") and (base[1], base[2]) in self.program.declared:
                return {"kind": "named", "name": base[2], "file": base[1], "args": [read(a) for a in args]}
            return {"kind": "other", "text": ast.unparse(node)}
        if key in ((None, "list"),) or key in SEQUENCE_GENERICS:
            return {"kind": "array", "element": read(args[0])}
        if key in ITERATOR_GENERICS:
            return {"kind": "generator", "element": read(args[0])}
        if key in ((None, "dict"),) or key in MAPPING_GENERICS:
            return {"kind": "map", "key": read(args[0]), "value": read(args[1]) if len(args) > 1 else dict(UNKNOWN)}
        if key in ((None, "set"), (None, "frozenset")) or key in SET_GENERICS:
            return {"kind": "set", "element": read(args[0])}
        if key in ((None, "tuple"), ("typing", "Tuple")):
            if len(args) == 2 and isinstance(args[1], ast.Constant) and args[1].value is Ellipsis:
                return {"kind": "array", "element": read(args[0])}
            return {"kind": "tuple", "elements": [read(a) for a in args]}
        if key == ("typing", "Optional"):
            return self.union([read(args[0]), {"kind": "null"}])
        if key == ("typing", "Union"):
            return self.union([read(a) for a in args])
        if key == ("typing", "Literal"):
            if any(surrogate_in(a) for a in args):
                if self.quoted is not None:
                    self.program.mark_unsupported(self.scope.rel, self.quoted, UNPAIRED_SURROGATE_IN_TEXT)
                return {"kind": "other", "text": ast.unparse(node)}
            values = [literal_of(a) for a in args]
            return self.union([{"kind": "literal", "value": json_literal(v)} if v is not None else {"kind": "null"} for v in values])
        if key in (("typing", "Callable"), ("collections.abc", "Callable")):
            if len(args) == 2 and isinstance(args[0], ast.List):
                fn_params = [param_entry(f"arg{i}", read(a)) for i, a in enumerate(args[0].elts)]
                return {"kind": "function", "params": fn_params, "returns": read(args[1])}
            # `Callable[..., int]`: a function of any arguments.
            return {"kind": "other", "text": ast.unparse(node)}
        if key in (("collections", "Counter"), ("typing", "Counter")):
            return {"kind": "counter", "key": read(args[0]), "value": {"kind": "int"}}
        if key in (("collections", "defaultdict"), ("typing", "DefaultDict")):
            return {"kind": "default_dict", "key": read(args[0]), "value": read(args[1]) if len(args) > 1 else dict(UNKNOWN)}
        if key in (("typing", "Final"), ("typing", "ClassVar"), ("typing", "Annotated")):
            return read(args[0])
        if key == ("argparse", "_SubParsersAction"):
            # `_SubParsersAction[ArgumentParser]` (typeshed): the parser.
            return {"kind": "runtime", "name": RUNTIME_TYPES[key], "args": []}
        if key in RUNTIME_TYPES:
            return {"kind": "runtime", "name": RUNTIME_TYPES[key], "args": [read(a) for a in args]}
        return {"kind": "other", "text": ast.unparse(node)}


def param_entry(name, ty, *, optional=False, rest=False, default=None, keywords=False):
    entry = {
        "name": name,
        "ty": ty,
        "optional": optional,
        "rest": rest,
        "default": default,
        "pattern": None,
        "mutated": False,
    }
    if keywords:
        entry["keywords"] = True
    return entry


# ---------------------------------------------------------------- units


class Unit:
    """A function, method or constructor, for the throw and mutation
    passes."""

    def __init__(self, rel, qualname, node, fn, cls=None, method=None):
        self.rel = rel
        self.qualname = qualname
        self.node = node
        self.fn = fn
        self.cls = cls
        self.method = method
        self.sites = []  # (names or callee key, reason, handler stack)
        self.mutates_self = False
        self.self_calls = set()
        self.mutated_params = set()
        self.param_calls = {}
        self.const_calls = {}
        self.consts_mutated = set()
        self.arg_uses = []
        # `xs += ys` on a name whose value something else may hold too.
        self.in_place = []
        self.raises = {}
        # Of the code that runs with the unit, and of the lambdas and
        # functions inside it, which may run later or never.
        self.timing = Timing()
        self.later = Timing()
        # Of a module value: the project function whose result it is.
        self.gives = None
        # What the function gives back may be part of (`Analyzer.value`).
        self.returned = {}

    def changes(self, who):
        """`who` (`Analyzer.value`) gets another content here."""
        if who == "self":
            self.mutates_self = True
        elif isinstance(who, str):
            self.mutated_params.add(who)
        else:
            self.consts_mutated.add(who)

    def runs(self, who, callee):
        """The method `callee` runs on `who`."""
        if who == "self":
            self.self_calls.add(callee)
        elif isinstance(who, str):
            self.param_calls.setdefault(who, set()).add(callee)
        else:
            self.const_calls.setdefault(who, set()).add(callee)


class Extractor:
    def __init__(self, program):
        self.program = program

    # ------------------------------------------------------------ pass 1

    def bind_names(self, rel):
        """Imports and the names of declared types, before any annotation
        is read."""
        program = self.program
        scope = Scope(program, rel)
        tree = program.trees[rel]
        # Not when `typing` is a file of the project, nor for a name bound
        # to something else too.
        if program.resolve_module("typing", rel, 0) is None:
            bound = program.module_bindings(rel)
            program.type_vars.update(
                ((rel, name), call) for name, call in type_vars_of(tree).items() if bound.get(name) == 1
            )
        for node in tree.body:
            if isinstance(node, ast.ClassDef):
                scope.local_types.add(node.name)
                program.declared[(rel, node.name)] = node
            elif isinstance(node, ast.TypeAlias):
                scope.local_types.add(node.name.id)
                program.declared[(rel, node.name.id)] = node
            elif isinstance(node, (ast.Assign, ast.AnnAssign)) and self.alias_target(node, scope):
                name = self.alias_target(node, scope)
                scope.local_types.add(name)
                program.declared[(rel, name)] = node
        return scope

    def alias_target(self, node, scope):
        """The name when a top-level assignment defines a type alias:
        `X: TypeAlias = ...`, or `X = list[str]`-like subscripts and unions of
        types."""
        if isinstance(node, ast.AnnAssign):
            if isinstance(node.target, ast.Name) and ast.unparse(node.annotation).split(".")[-1] == "TypeAlias":
                return node.target.id
            return None
        if len(node.targets) != 1 or not isinstance(node.targets[0], ast.Name):
            return None
        value = node.value
        if isinstance(value, ast.Subscript):
            base = ast.unparse(value.value).split(".")[-1]
            if base in {"list", "dict", "set", "tuple", "frozenset", "Optional", "Union", "Literal", "Callable", "List", "Dict", "Set", "Tuple", "OrderedDict"}:
                return node.targets[0].id
        if isinstance(value, ast.BinOp) and isinstance(value.op, ast.BitOr):
            names = [n for n in ast.walk(value) if isinstance(n, ast.Name)]
            if names and all(n.id in {"int", "float", "str", "bool", "None"} or n.id[:1].isupper() for n in names):
                return node.targets[0].id
        return None

    def bind_imports(self, rel, scope):
        """What each import of a module, also one inside a function, gives the
        name it binds. Every module's are read before the first one is
        followed (`Program.origin`)."""
        program = self.program
        in_module = {id(node) for node in module_code_of(program.trees[rel])}
        for node in ast.walk(program.trees[rel]):
            if not isinstance(node, (ast.Import, ast.ImportFrom)):
                continue
            for alias in node.names:
                local = alias.asname or alias.name.split(".")[0]
                package = None
                if isinstance(node, ast.Import):
                    target = program.resolve_module(alias.name, rel, 0)
                    named = alias.name if alias.asname else local
                    if target:
                        found = program.module_called(named)
                        scope.project[local] = (target, None)
                        package = None if alias.asname else local
                    else:
                        found = ("std", named, None)
                        scope.std[local] = (named, None)
                elif alias.name == "*":
                    target = program.resolve_module(node.module, rel, node.level)
                    if target:
                        scope.stars.pop(target, None)
                        scope.stars[target] = None
                    continue
                else:
                    target, sub = self.import_of(rel, node, alias)
                    if sub:
                        found = ("project", sub, None)
                        scope.project[local] = (sub, None)
                    elif target:
                        found = ("project", target, alias.name)
                        scope.project[local] = (target, alias.name)
                    else:
                        found = None if node.level else ("std", node.module, alias.name)
                        scope.std[local] = (node.module, alias.name)
                scope.packages.pop(local, None)
                if package:
                    scope.packages[local] = package
                if id(node) in in_module and found:
                    scope.handed[local] = found

    def import_of(self, rel, node, alias):
        """The file `from pkg import name` reads, and the one of the submodule
        pkg/name.py when that is what the name is: unless pkg/__init__.py
        binds it itself, which Python finds first (issue #53). Its own `from
        . import name` is the submodule."""
        program = self.program
        target = program.resolve_module(node.module, rel, node.level)
        sub = program.resolve_module(f"{node.module}.{alias.name}" if node.module else alias.name, rel, node.level)
        bound = () if target is None else program.own_names(rel) if target == rel else program.top_names(target)
        return target, sub if alias.name not in bound else None

    def read_imports(self, rel, scope, module):
        """The imports at the top of a module for the IR: each name from the
        file that defines it, after the file that the statement names, which
        it loads (`from zoo import Dog` with `from .animal import Dog` in
        zoo/__init__.py)."""
        program = self.program
        # The project module each top-level module import binds to a name:
        # two of them binding one name (`import app` and `import app.klass`
        # both bind `app`) would be two `use .. as app;` lines, which do
        # not compile (issue #83), so that is outside the supported range.
        module_names = {}
        top_nodes = {id(node) for node in program.trees[rel].body}
        last_star = next((
            node for node in reversed(program.trees[rel].body)
            if isinstance(node, ast.ImportFrom) and node.names[0].name == "*" and program.resolve_module(node.module, rel, node.level)
        ), None)

        def bind_module(node, local, target):
            if module_names.setdefault(local, target) != target:
                program.mark_unsupported(rel, node, f"two module imports bind the name {local}")

        def whole(spec, target, local):
            return {"from": spec, "file": target, "names": [{"name": "*", "alias": local, "type_only": False}]}

        def add(entries, spec, file, name, local):
            """One name of `file`, but for one that only annotations use
            (the converted module has no `T = TypeVar("T")`) and one of
            this module that comes back to it."""
            if (file, name) not in program.type_vars and (file, name) != (rel, local):
                entry = entries.setdefault(file, {"from": spec, "file": file, "names": []})
                entry["names"].append({"name": name, "alias": local, "type_only": False})

        for node in ast.walk(program.trees[rel]):
            top = id(node) in top_nodes
            if isinstance(node, ast.Import):
                for alias in node.names:
                    target = program.resolve_module(alias.name, rel, 0)
                    local = alias.asname or alias.name.split(".")[0]
                    if not target:
                        self.check_module(rel, node, alias.name)
                    if top:
                        if target:
                            bind_module(node, local, target)
                        module["imports"].append(whole(alias.name, target, local))
            elif isinstance(node, ast.ImportFrom):
                target = program.resolve_module(node.module, rel, node.level)
                spec = "." * node.level + (node.module or "")
                entries = {target: {"from": spec, "file": target, "names": []}}
                modules = []
                submodules = 0
                for alias in node.names:
                    if alias.name == "*":
                        program.mark_unsupported(rel, node, "star import")
                        if node is last_star:
                            for local, file, name in self.star_names(rel, scope):
                                add(entries, spec, file, name, local)
                        continue
                    local = alias.asname or alias.name
                    dotted = f"{spec}.{alias.name}" if node.module else f"{spec}{alias.name}"
                    _, sub = self.import_of(rel, node, alias)
                    if sub:
                        if top:
                            bind_module(node, local, sub)
                            module["imports"].append(whole(dotted, sub, local))
                        submodules += 1
                        continue
                    if not target:
                        entries[None]["names"].append({"name": alias.name, "alias": local, "type_only": False})
                        continue
                    kind, file, name = program.origin(target, alias.name)
                    if kind == "project" and name is None:
                        if top:
                            bind_module(node, local, file)
                            modules.append(whole(dotted, file, local))
                    elif kind == "project":
                        add(entries, spec, file, name, local)
                    elif kind == "std":
                        modules.append({"from": file, "file": None, "names": [{"name": name or "*", "alias": local, "type_only": False}]})
                if target is None and not node.level:
                    self.check_module(rel, node, node.module or "")
                # Only submodules: their own entries above say it all.
                if top and not (submodules and submodules == len(node.names)):
                    module["imports"] += [*entries.values(), *modules]
        # `from zoo import Dog` and `from zoo.animal import Dog` give one name
        # twice: Python keeps the last, and two `use` lines do not compile.
        given = set()
        for entry in reversed(module["imports"]):
            kept = []
            for name in reversed(entry["names"]):
                key = (name["alias"], entry["file"]) if name["name"] == "*" else name["alias"]
                if entry["file"] is None or key not in given:
                    given.add(key)
                    kept.insert(0, name)
            entry["names"] = kept

    def star_names(self, rel, scope):
        """The names of the project that a module uses and a `from .. import
        *` of it brings: (name, file that defines it, its name there)."""
        program = self.program
        bound = program.module_bindings(rel)
        found, out = {}, set()
        for node in ast.walk(program.trees[rel]):
            if not isinstance(node, ast.Name) or bound.get(node.id) or node.id in scope.project or node.id in scope.std:
                continue
            if node.id not in found:
                found[node.id] = scope.lookup(node.id)
            kind, file, name = found[node.id] or (None, None, None)
            if kind == "project" and name in program.own_names(file) and not program.bound_here_at(rel, node, node.id):
                out.add((node.id, file, name))
        return sorted(out)

    def note_ordered_compares(self, rel, scope):
        """A note for `a == b` of two `OrderedDict`s: Python looks at the
        order too, the `IndexMap` they become does not. A side is known by
        the hint or the `OrderedDict(...)` its name has in the innermost
        function that binds it, an attribute by one anywhere in the module."""
        if not any(v[1] == "OrderedDict" or v[0] in ("collections", "typing") and v[1] is None for v in scope.std.values()):
            return
        scopes = (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef)
        attributes, compares, lines = set(), [], []

        def ordered(e):
            return scope.dotted(e) in (("std", "collections", "OrderedDict"), ("std", "typing", "OrderedDict"))

        def bind(target, is_ordered, names, in_class):
            if isinstance(target, ast.Name):
                names[target.id] = names.get(target.id, False) or is_ordered
            if is_ordered and (in_class or isinstance(target, ast.Attribute)):
                attributes.add(target.id if isinstance(target, ast.Name) else getattr(target, "attr", None))

        def known(e, chain):
            if isinstance(e, ast.Name):
                return next((names[e.id] for names in chain if e.id in names), False)
            return isinstance(e, ast.Call) and ordered(e.func) or isinstance(e, ast.Attribute) and e.attr in attributes

        todo = [(self.program.trees[rel], ())]
        while todo:
            owner, outer = todo.pop()
            in_class = isinstance(owner, ast.ClassDef)
            names, inner, nodes = {}, [], list(ast.iter_child_nodes(owner))
            while nodes:
                n = nodes.pop()
                if isinstance(n, scopes):
                    inner.append(n)
                    continue
                nodes.extend(ast.iter_child_nodes(n))
                hint = getattr(n, "annotation", None) if isinstance(n, (ast.arg, ast.AnnAssign)) else None
                is_ordered = hint is not None and ordered(hint.value if isinstance(hint, ast.Subscript) else hint)
                if isinstance(n, ast.arg):
                    names[n.arg] = is_ordered
                elif isinstance(n, ast.AnnAssign):
                    bind(n.target, is_ordered, names, in_class)
                elif isinstance(n, ast.Assign):
                    for target in n.targets:
                        bind(target, isinstance(n.value, ast.Call) and ordered(n.value.func), names, in_class)
                elif isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store):
                    names.setdefault(n.id, False)
                elif isinstance(n, ast.Compare):
                    compares.append((n, (names, *outer)))
            # The names of a class body are not seen by its methods.
            todo.extend((n, outer if in_class else (names, *outer)) for n in inner)
        for n, chain in compares:
            sides = [known(e, chain) for e in [n.left, *n.comparators]]
            if any(isinstance(op, (ast.Eq, ast.NotEq)) and a and b for op, a, b in zip(n.ops, sides, sides[1:])):
                lines.append(n.lineno)
        if lines:
            shown = ", ".join(str(line) for line in sorted(lines)[:5]) + (f" 외 {len(lines) - 5}곳" if len(lines) > 5 else "")
            self.program.notes.append(
                f"{rel}: OrderedDict끼리의 비교(줄 {shown})는 순서까지 보지만 옮긴 IndexMap의 ==는 순서를 보지 않습니다. "
                "순서도 같아야 하면 a.iter().eq(b.iter())로 비교해야 합니다"
            )

    def check_module(self, rel, node, name):
        top = name.split(".")[0]
        if name in SUPPORTED_MODULES or top in SUPPORTED_MODULES and name.startswith("collections"):
            return
        if top in SUPPORTED_MODULES and name == top:
            return
        if name in SYSTEM_MODULES:
            # Some of it is in the runtime: `SystemCalls` looks at the uses.
            return
        if name in sys.stdlib_module_names or top in sys.stdlib_module_names:
            self.program.mark_unsupported(rel, node, f"import of a standard module outside the v1 range ({name})")
        else:
            self.program.mark_unsupported(rel, node, f"import from a package ({name})")

    # ------------------------------------------------------------ pass 2

    def module(self, rel, scope):
        program = self.program
        tree = program.trees[rel]
        lines = program.sources[rel].splitlines()
        types = TypeReader(program, scope)
        module = {"file": rel, "imports": [], "items": [], "statements": []}
        self.read_imports(rel, scope, module)
        self.note_ordered_compares(rel, scope)
        program.mark_surrogates(rel)
        body = list(tree.body)
        if body and isinstance(body[0], ast.Expr) and isinstance(body[0].value, ast.Constant) and isinstance(body[0].value.value, str):
            body = body[1:]
        assigned = {}
        # The code that loading the module runs, in order: each statement,
        # and each value with its constant.
        code = []
        for node in body:
            if isinstance(node, (ast.Import, ast.ImportFrom)):
                continue
            if isinstance(node, (ast.Assign, ast.AnnAssign)) and isinstance(node.value, ast.Call):
                variable = program.type_vars.get((rel, self.const_target(node)))
                if variable is not None and ast.dump(variable.func) == ast.dump(node.value.func):
                    # `T = TypeVar("T")` is for annotations, not a value.
                    continue
            if isinstance(node, ast.ClassDef):
                module["items"].append(self.class_item(rel, node, scope, types, lines))
            elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                module["items"].append(self.function_item(rel, node, node.name, scope, types, lines))
            elif isinstance(node, ast.TypeAlias):
                module["items"].append(self.alias_item(rel, node, node.name.id, node.value, types, lines, [p.name for p in node.type_params]))
            elif isinstance(node, (ast.Assign, ast.AnnAssign)) and self.alias_target(node, scope):
                name = self.alias_target(node, scope)
                module["items"].append(self.alias_item(rel, node, name, node.value, types, lines, []))
            elif self.is_main_guard(node):
                module["main_guard"] = snippet(rel, lines, node)
                code.append((node, None))
                if node.orelse:
                    program.mark_unsupported(rel, node.orelse[0], "else of the main guard")
            elif isinstance(node, (ast.Assign, ast.AnnAssign)) and self.const_target(node) and self.const_target(node) not in assigned:
                name = self.const_target(node)
                item = self.const_item(rel, node, name, scope, types, lines)
                assigned[name] = item
                module["items"].append(item)
                if item["item"] == "const":
                    code.append((node, item))
            else:
                if isinstance(node, (ast.Assign, ast.AugAssign, ast.AnnAssign)):
                    targets = node.targets if isinstance(node, ast.Assign) else [node.target]
                    for t in targets:
                        if isinstance(t, ast.Name) and t.id in assigned:
                            assigned[t.id]["mutated"] = True
                        elif isinstance(t, ast.Tuple):
                            program.mark_unsupported(rel, node, "top-level destructuring")
                module["statements"].append(snippet(rel, lines, node))
                code.append((node, None))
        self.mark_defined_twice(rel, module, body)
        program.module_code[rel] = code
        self.top_level_file_operations(rel, body, scope)
        program.check_regex_outside_units(rel, scope)
        # Issue #71: for the rules' cap on `rt_mkdir`, the whole module's
        # calls (the answer check reads Python's writes from the source).
        modes = folder_modes(tree, program.rebound_outside.get(rel, frozenset()))
        if modes:
            module["file_modes"] = modes
        return module

    def mark_defined_twice(self, rel, module, body):
        """Two items of one name (`def f` twice, `class A` and `A =
        Optional[A]`): which one a use reads depends on when it runs, and a
        Rust module has one. Marks the second and keeps the last (issue
        #315). An `@overload` only says types: the function is the one with
        the body."""
        last = {item["name"]: item for item in module["items"]}
        if len(last) == len(module["items"]):
            return
        twice = {item["name"] for item in module["items"] if last[item["name"]] is not item}
        seen = set()
        for node in body:
            if any(decorator_name(d) == "overload" for d in getattr(node, "decorator_list", ())):
                continue
            name = node.name if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)) else (
                node.name.id if isinstance(node, ast.TypeAlias)
                else self.const_target(node) if isinstance(node, (ast.Assign, ast.AnnAssign)) else None)
            if name in twice and name in seen:
                self.program.mark_unsupported(rel, node, f"module name defined twice ({name})")
                twice.remove(name)
            seen.add(name)
        module["items"] = [item for item in module["items"] if last[item["name"]] is item]

    def outside_rebinds(self):
        """Review of PR #74: `consts.DIR_MODE = 0o775` (also `+=`, a loop
        or `with` target, `del`) in one module rebinds a name of the
        project module `consts`. Keeps the names per file in
        `program.rebound_outside` (never constants for a bound) and
        returns the stores as (file, name) for mark_outside_rebinds.

        It runs before the modules are read (a module's bounds are made
        with it) and reads the import statements itself, in any scope of the
        file (issue #79); what a module hands on is `Program.origin`:
        `import consts`, `import consts as c`, `import app.dotted` (binds
        `app`), `from app import consts` and `from .pkg import consts` (a
        submodule, at any level). A store through an attribute chain
        (`app.dotted.X = ..`) counts for every project module along the
        chain: the name after it is rebound there. A parameter or local
        that has a project module's name counts too: that only costs a
        constant, never makes a bound too small.

        A module object used as a value (`m = consts`, `f(app.consts)`,
        `return consts`) could have its constants changed where this
        cannot follow it, so that use is outside the supported range.

        Issue #83: a module that binds another project module under a
        name (`from . import consts as settings` in app/__init__.py, or
        any module's top-level `from x import mod as y` and `import x.mod
        as y`) makes `app.settings` that module, for chains and for
        `from app import settings`. A store to an attribute of a project
        class outside its class body (`Config.MODE = ..` after `from
        app.klass import Config`, `app.klass.Config.MODE = ..`, `cls.MODE
        = ..` in a classmethod) is outside the supported range: the rules
        make class attributes constants.

        Issue #89: so is a store through a name given an object's class
        (`cls = type(self)` then `cls.count += 1`, `k = self.__class__`,
        a name assigned such a name), in any file. Names are classes by
        where they are assigned one, not by flow.

        Issue #120: `setattr(Config, "MODE", 5)` and `delattr` count as the
        store they are, and `globals()["MODE"] = 5` as one to a module
        constant.

        Issue #182: the stores to class attributes are only collected here
        (`class_sets`); `class_states` keeps the attributes whose every
        store it knows as state and marks the others."""
        program = self.program
        self.class_sets = []
        self.set_outside = []
        by_module = program.by_module
        packages = set()
        for name in by_module:
            parts = name.split(".")
            packages.update(".".join(parts[:i]) for i in range(1, len(parts)))

        def real(dotted):
            """The module a dotted name is: `app.settings` is app/consts.py
            when app/__init__.py has it from there (`Program.origin`)."""
            module, _, name = dotted.rpartition(".")
            if dotted not in by_module and module in by_module:
                kind, file, name = program.origin(by_module[module], name)
                if kind == "project" and name is None:
                    return module_name_of(file)
            return dotted

        def dotted_of(name, rel, level):
            """`resolve_module`'s dotted name, for a name it finds no file of."""
            if level:
                base = rel.split("/")[:-1]
                if level > 1:
                    base = base[: len(base) - (level - 1)]
                return ".".join(base + ([name] if name else []))
            return name or ""

        # The modules `pkg.run` a reader of that name never gets: the
        # package's __init__ binds it, and only so, to what the submodule
        # itself defines (`from .run import run`), a function or a value
        # (review of PR #140). Each __init__ is read once.
        covered = set()

        def gives_module(module, name):
            """Whether top-level `name` of `module` may be a module."""
            dotted = real(f"{module}.{name}")
            return dotted in by_module or dotted in packages or any(
                isinstance(node, ast.Import) and name in [a.asname or a.name.split(".")[0] for a in node.names]
                for node in ast.walk(program.trees[by_module[module]]))

        for rel in program.files:
            owner = module_name_of(rel)
            if not owner or not rel.endswith("/__init__.py"):
                continue
            tree = program.trees[rel]
            top = {id(node) for node in tree.body}
            binds = {}
            for node in ast.walk(tree):
                if isinstance(node, ast.ImportFrom):
                    source = program.resolve_module(node.module, rel, node.level)
                    base = module_name_of(source) if source and id(node) in top else None
                    for a in node.names:
                        binds.setdefault(a.asname or a.name, set()).add(base and (base, a.name))
                elif isinstance(node, ast.Import):
                    for a in node.names:
                        binds.setdefault(a.asname or a.name.split(".")[0], set()).add(None)
                elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                    binds.setdefault(node.name, set()).add(None)
                elif isinstance(node, ast.Name) and not isinstance(node.ctx, ast.Load):
                    binds.setdefault(node.id, set()).add(None)
            for name, given in binds.items():
                key = f"{owner}.{name}"
                if key in by_module and all(each and each[0] == key and not gives_module(*each) for each in given):
                    covered.add(key)

        # The top-level names, (file, name), that are a class where they are
        # defined: a project class's own and, since issue #120, one that a
        # module assigns a class or an object's class (`kind = Config`,
        # `kind = type(shop)`). Each statement is read once and each name
        # followed once, so n names cost n (scanning a module per name
        # looked up cost n², issue #86).
        classes = {rel: set() for rel in program.files}
        pending, given = [], {}
        for rel in program.files:
            for node in program.trees[rel].body:
                if isinstance(node, ast.ClassDef):
                    classes[rel].add(node.name)
                    pending.append((rel, node.name))
                elif isinstance(node, (ast.Assign, ast.AnnAssign)) and node.value is not None:
                    for target in node.targets if isinstance(node, ast.Assign) else [node.target]:
                        if isinstance(target, ast.Name) and objects_class(node.value):
                            pending.append((rel, target.id))
                        elif isinstance(target, ast.Name) and isinstance(node.value, ast.Name):
                            given.setdefault(program.origin(rel, node.value.id)[1:], []).append((rel, target.id))
        class_names = set()
        while pending:
            key = pending.pop()
            if key not in class_names:
                class_names.add(key)
                pending.extend(given.get(key, ()))

        found = []
        for rel in program.files:
            tree = program.trees[rel]
            bound = {}
            # Names of project classes in this file: its own, and imported.
            class_bound = set(classes[rel])
            for node in ast.walk(tree):
                if isinstance(node, ast.Import):
                    for a in node.names:
                        if a.asname:
                            if a.name in by_module:
                                bound[a.asname] = a.name
                        else:
                            top = a.name.split(".")[0]
                            if top in by_module or top in packages:
                                bound[top] = top
                elif isinstance(node, ast.ImportFrom):
                    source = program.resolve_module(node.module, rel, node.level)
                    for a in node.names:
                        if a.name == "*":
                            continue
                        spec = f"{node.module}.{a.name}" if node.module else a.name
                        sub = program.resolve_module(spec, rel, node.level)
                        # A submodule even when the package's __init__
                        # binds the same name: for a store, counting it
                        # only costs a constant. A read asks `covered`.
                        if sub:
                            bound[a.asname or a.name] = module_name_of(sub)
                        elif real(dotted_of(spec, rel, node.level)) in by_module:
                            bound[a.asname or a.name] = real(dotted_of(spec, rel, node.level))
                        elif source and program.origin(source, a.name)[1:] in class_names:
                            class_bound.add(a.asname or a.name)
                elif isinstance(node, ast.Name) and program.scopes[rel].stars and node.id not in bound:
                    kind, file, name = program.scopes[rel].lookup(node.id) or (None, None, None)
                    if kind == "project" and name is None:
                        bound[node.id] = module_name_of(file)
                    elif (file, name) in class_names:
                        class_bound.add(node.id)
            # A store to an object's class, whichever it is (issue #86):
            # `type(self).count += 1`, `obj.__class__.MODE = 3`. In any
            # file, also one that names no project class. A name given an
            # object's class (`cls = type(self)`, issue #89) is followed
            # below, so a file with one is read on.
            through = "class attribute set through type(..) or __class__ (the rules make class attributes constants)"
            outside = "class attribute set outside its class body (the rules make class attributes constants)"
            gives_objects_class = False

            def mark_class_set(node, why):
                """Marks `node`, an attribute store or a `setattr` call on a
                class: with `why`, which stops the conversion, or, when it
                only sets a description nothing reads, with a note
                (review of PR #140: `BadInput.__module__ = "app"`)."""
                if isinstance(node, ast.Attribute):
                    name = node.attr
                else:
                    given = node.args[1] if len(node.args) > 1 else None
                    name = given.value if isinstance(given, ast.Constant) else None
                if name in CLASS_DESCRIPTIONS and not program.reads_description(name):
                    why = f"class {name} set (nothing in the project reads it)"
                self.class_sets.append((rel, node, why))

            for node in ast.walk(tree):
                if sets_globals(node):
                    program.mark_unsupported(rel, node, "module global set through globals() (the rules make module constants constants)")
                elif objects_class(attribute_set_of(node)):
                    mark_class_set(node, through)
                elif (isinstance(node, ast.Attribute) and isinstance(node.ctx, (ast.Store, ast.Del))
                        and objects_class(node.value)):
                    mark_class_set(node, through)
                elif (isinstance(node, (ast.Assign, ast.AnnAssign)) and node.value is not None
                        and objects_class(node.value)):
                    gives_objects_class = True
            # Whether the file names a project module or class: only then
            # can a store name one (`names_class`, the module chains).
            named = bool(bound or class_bound)
            if not named and not gives_objects_class:
                continue

            def chain(node):
                """(base module name, attribute parts) of a name or
                attribute chain that starts at a name bound to a module."""
                parts = []
                while isinstance(node, ast.Attribute):
                    parts.append(node.attr)
                    node = node.value
                if not isinstance(node, ast.Name) or node.id not in bound:
                    return None
                parts.reverse()
                return bound[node.id], parts

            bases = set()
            # The expressions only asked something no answer to which can
            # change or keep the object (review of PR #140): whether it is
            # None or another object, true, or has an attribute. And those
            # `getattr` reads a name written out of, with that name.
            asked, got = set(), {}
            builtin = program.module_bindings(rel)
            for node in ast.walk(tree):
                asking = []
                if isinstance(node, ast.Attribute):
                    bases.add(id(node.value))
                elif isinstance(node, (ast.If, ast.While, ast.IfExp, ast.Assert)):
                    asking = [node.test]
                elif isinstance(node, ast.comprehension):
                    asking = list(node.ifs)
                elif isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.Not):
                    asking = [node.operand]
                elif isinstance(node, ast.Compare) and all(isinstance(op, (ast.Is, ast.IsNot)) for op in node.ops):
                    asking = [node.left] + node.comparators
                elif (isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and len(node.args) > 1
                        and node.func.id in ("hasattr", "getattr") and not builtin.get(node.func.id)):
                    if node.func.id == "hasattr":
                        asking = [node.args[0]]
                    elif isinstance(node.args[1], ast.Constant) and isinstance(node.args[1].value, str):
                        got[id(node.args[0])] = node.args[1].value
                while asking:
                    each = asking.pop()
                    if isinstance(each, ast.BoolOp):
                        asking.extend(each.values)
                    else:
                        asked.add(id(each))

            def name_key(node):
                """(the function, lambda or class whose binding name node
                `node` is, or None for the module's, its name). An
                assignment target binds in the block around it unless the
                name is global there, or `nonlocal`: then in the enclosing
                function that has it (issue #120). A read is the block's
                binding when `bound_here_at` says so."""
                blocks = [each for each, _, _ in program.around(rel, node)
                          if isinstance(each, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef))]
                if not blocks:
                    return None, node.id
                inner = blocks[-1]
                if isinstance(node.ctx, ast.Store):
                    here = not program.global_at(rel, node, node.id)
                    if program.free_in(rel, inner, node.id):
                        # A class body's names are not seen from inside.
                        inner = next((each for each in reversed(blocks[:-1]) if not isinstance(each, ast.ClassDef)
                                      and not program.free_in(rel, each, node.id)), inner)
                else:
                    here = program.bound_here_at(rel, node, node.id)
                return (id(inner) if here else None), node.id

            def read_keys(node):
                """The bindings a read of name node `node` may be: its
                block's, or else the module's or an enclosing function's
                (a closure; `bound_here_at` follows those no further)."""
                key = name_key(node)
                if key[0] is not None:
                    return [key]
                return [key] + [(id(each), node.id) for each, _, _ in program.around(rel, node)
                                if isinstance(each, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda))]

            # Names an assignment gives a project class (`alias = Config`,
            # also through another alias), by where they are bound (issue
            # #86).
            class_aliases = set()

            def names_class(target):
                """Whether `target`, the object of an attribute store, is a
                project class: a name bound to one here (not a local of
                the function around it), an alias assigned one, the `cls`
                of a classmethod or of a method Python hands the class to
                without the decorator (`IMPLICIT_CLASS_METHODS`), or a
                chain through modules ending at one
                (`app.klass.Config`)."""
                if isinstance(target, ast.Name):
                    if target.id in class_bound and not program.bound_here_at(rel, target, target.id):
                        return True
                    if class_aliases and any(key in class_aliases for key in read_keys(target)):
                        return True
                    functions = [each for each, _, _ in program.around(rel, target)
                                 if isinstance(each, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda))]
                    inner = functions[-1] if functions else None
                    return (isinstance(inner, (ast.FunctionDef, ast.AsyncFunctionDef))
                            and (inner.name in IMPLICIT_CLASS_METHODS
                                 or any(decorator_name(d) == "classmethod" for d in inner.decorator_list))
                            and [a.arg for a in inner.args.posonlyargs + inner.args.args][:1] == [target.id])
                if not isinstance(target, ast.Attribute):
                    return False
                found_chain = chain(target.value)
                if found_chain is None:
                    return False
                name, parts = found_chain
                name = real(name)
                for part in parts:
                    name = real(f"{name}.{part}")
                file = by_module.get(name)
                return bool(file) and program.origin(file, target.attr)[1:] in class_names

            # The aliases: names assigned a class directly, then the names
            # assigned one of those (`b = a`), followed once each in any
            # order of the source, so a chain of n costs n. The same for
            # names given an object's class (`cls = type(self)`,
            # `k = self.__class__`, issue #89), kept apart: those stop
            # whichever class it is, with the reason of the direct store.
            # Both go by where a name is assigned, not by which assignment
            # reaches a store: a name also assigned something else
            # (`made = Config; made = made(); made.MODE = 8`) still counts
            # as the class in its whole function, which only stops a
            # conversion that would have been right.
            seeds = []
            object_seeds = []
            object_aliases = set()
            assigned_from = {}
            for node in ast.walk(tree):
                if isinstance(node, (ast.Assign, ast.AnnAssign)) and node.value is not None:
                    targets = node.targets if isinstance(node, ast.Assign) else [node.target]
                    for target in targets:
                        if not isinstance(target, ast.Name):
                            continue
                        if names_class(node.value):
                            seeds.append(name_key(target))
                        elif objects_class(node.value):
                            object_seeds.append(name_key(target))
                        elif isinstance(node.value, ast.Name):
                            for key in read_keys(node.value):
                                assigned_from.setdefault(key, []).append(name_key(target))
            for pending, reached in ((seeds, class_aliases), (object_seeds, object_aliases)):
                while pending:
                    key = pending.pop()
                    if key not in reached:
                        reached.add(key)
                        pending.extend(assigned_from.get(key, ()))

            for node in ast.walk(tree):
                # `setattr(Config, "MODE", 5)` is `Config.MODE = 5` (issue
                # #120).
                changed = attribute_set_of(node)
                if changed is not None:
                    if named and names_class(changed):
                        mark_class_set(node, outside)
                    elif isinstance(changed, ast.Name) and any(key in object_aliases for key in read_keys(changed)):
                        mark_class_set(node, through)
                    continue
                if isinstance(node, ast.Attribute) and isinstance(node.ctx, (ast.Store, ast.Del)):
                    if named and names_class(node.value):
                        mark_class_set(node, outside)
                        continue
                    # Marked and read on: a name that is also a module's
                    # still counts as its rebind below, as before.
                    if (object_aliases and isinstance(node.value, ast.Name)
                            and any(key in object_aliases for key in read_keys(node.value))):
                        mark_class_set(node, through)
                    found_chain = chain(node.value)
                    if found_chain is None:
                        continue
                    name, parts = found_chain
                    name = real(name)
                    parts = parts + [node.attr]
                    for i, part in enumerate(parts):
                        if i:
                            name = real(f"{name}.{parts[i - 1]}")
                        file = by_module.get(name)
                        if file:
                            program.rebound_outside.setdefault(file, set()).add(part)
                            found.append((file, part))
                            # `app.settings.X = 1` sets the last name only.
                            if i == len(parts) - 1:
                                self.set_outside.append((file, part))
                elif (isinstance(node, (ast.Name, ast.Attribute)) and isinstance(node.ctx, ast.Load)
                        and id(node) not in bases):
                    found_chain = chain(node)
                    if found_chain is None:
                        continue
                    root = node
                    while isinstance(root, ast.Attribute):
                        root = root.value
                    # A parameter or local of the function around it that
                    # only shares the module's name (issue #83).
                    # Also one of a function around that one (review of PR
                    # #140).
                    if isinstance(root, ast.Name) and (program.bound_here_at(rel, root, root.id)
                                                       or program.of_enclosing_function(rel, root, root.id)):
                        continue
                    name, parts = found_chain
                    full = real(name)
                    reached = [full]
                    for part in parts:
                        full = real(f"{full}.{part}")
                        reached.append(full)
                    if full not in by_module and full not in packages or not covered.isdisjoint(reached):
                        continue
                    # `getattr(consts, "MODE")` reads as `consts.MODE` does,
                    # unless that is a module or a class: nothing follows
                    # a store through the call's value.
                    name = got.get(id(node))
                    item = real(f"{full}.{name}")
                    read = name is not None and item not in by_module and item not in packages and (
                        full not in by_module or program.origin(by_module[full], name)[1:] not in class_names)
                    if id(node) in asked or read:
                        program.mark_unsupported(rel, node, "project module only tested or read by name (nothing changes it here)")
                    else:
                        program.mark_unsupported(rel, node, "project module used as a value (its constants could change where the rules cannot see)")
        return found

    def class_states(self, scopes):
        """Issue #182: the attributes of project classes that the rules
        keep as state of the class's module: marks their fields `mutated`
        and lists the other stores to a class attribute (`class_sets`) as
        unsupported. Runs after the modules are read (hints need their
        imports).

        A class attribute is one value that `C.count += 1` changes for
        every reader (`C.count`, `self.count`, `cls.count`, a subclass's
        `count`) as long as nothing gives a subclass or an object a `count`
        of its own. So `count` of class C is kept only when every store to
        an attribute of that name in the project is known: `C.count` where
        the name is the class itself (its own module's, or imported), or
        `cls.count` in a classmethod, `self.__class__.count` and
        `type(self).count` in a method, of C when no project class derives
        from C; or `self.count` in a class that shares no base or subclass
        with C, which is that object's own. And only when no class above or
        below C binds the name, nothing reaches attributes by a name chosen
        at run time, C has no decorator or keyword that may change it, and
        the rules can write the first value: a number, text or bool, whose
        type every store keeps, or an empty list, dict or set whose hint
        says what is in it (also when nothing stores it anew: it is there
        to be filled). Any other store stops the conversion as before."""
        program = self.program
        states, stores = self.kept_states(scopes)
        for key, names in states.items():
            for field in program.classes[key]["fields"]:
                if field["name"] in names:
                    field["ty"], field["initializer"] = names[field["name"]]
                    field["is_static"] = field["mutated"] = True
        for rel, node, why in self.class_sets:
            if id(node) not in stores:
                program.mark_unsupported(rel, node, why)

    def kept_states(self, scopes):
        """The attributes `class_states` keeps, as {(file, class): {name:
        (type, first value as written)}}, and the ids of the nodes of the
        stores that change one."""
        program = self.program
        if any(program.attribute_index(rel)[2] for rel in program.files):
            return {}, set()
        # The names `setattr(x, "count", ..)` and `delattr` give.
        texts = set()
        for rel in program.files:
            for node in ast.walk(program.trees[rel]):
                if attribute_set_of(node) is not None:
                    texts.update(a.value for a in node.args[1:2] if isinstance(a, ast.Constant))
        classes, bases, below, by_node = {}, {}, {}, {}
        for rel in program.files:
            for node in ast.walk(program.trees[rel]):
                if isinstance(node, ast.ClassDef):
                    top = program.parents(rel).get(id(node)) is program.trees[rel]
                    key = (rel, node.name) if top and program.module_bindings(rel).get(node.name) == 1 else (rel, node)
                    classes[key] = (rel, node)
                    by_node[id(node)] = key
                    bases[key] = [self.class_at(rel, base) for base in node.bases]
        for key, above in bases.items():
            for base in above:
                if base is None or isinstance(base, tuple):
                    below.setdefault(base, []).append(key)

        def reached(start, edges):
            seen, pending = set(), [start]
            while pending:
                for each in edges.get(pending.pop(), ()):
                    if not isinstance(each, str) and each not in seen:
                        seen.add(each)
                        pending.append(each)
            return seen

        # A base the rules do not know (None) may be any project class.
        unknown = below.get(None, [])
        related, derived = {}, {}
        for key in classes:
            derived[key] = reached(key, below).union(*({each} | reached(each, below) for each in unknown))
            related[key] = derived[key] | reached(key, bases) | {key}  # with None for a base not known

        def names_bound(node):
            return [name for stmt in node.body for name in (
                [stmt.name] if isinstance(stmt, SCOPE_KINDS) else [bound_name(n) for n in ast.walk(stmt)]) if name]

        found = {}
        for key, (rel, node) in classes.items():
            if (not isinstance(key[1], str) or node.keywords or None in related[key]
                    or any(decorator_name(d) not in ("dataclass", "total_ordering") for d in node.decorator_list)
                    or any(base == "library class" for base in bases[key])):
                continue
            bound = names_bound(node)
            for stmt in node.body:
                target = (stmt.targets[0] if isinstance(stmt, ast.Assign) and len(stmt.targets) == 1
                          else stmt.target if isinstance(stmt, ast.AnnAssign) and stmt.value is not None else None)
                if not isinstance(target, ast.Name) or bound.count(target.id) != 1 or target.id in texts:
                    continue
                if target.id.startswith("__") and target.id.endswith("__"):
                    continue
                if isinstance(stmt, ast.AnnAssign) and "ClassVar" not in ast.unparse(stmt.annotation) and node.decorator_list:
                    continue  # a dataclass's field
                kind = self.state_type(stmt, scopes[rel])  # (type, first value)
                if kind is not None:
                    found.setdefault(target.id, {})[key] = kind
        bound_in = {}
        for key, (_, node) in classes.items():
            for name in found.keys() & set(names_bound(node)):
                bound_in.setdefault(name, set()).add(key)

        states, stores = {}, set()
        for name, owners in found.items():
            changed, kept = {}, True
            for rel in program.files:
                for node in program.attribute_index(rel)[0].get(name, []):
                    if name.startswith("__") and not any(
                            isinstance(key[1], str) and key[0] == rel and spans(classes[key][1], node) for key in owners):
                        kept = False  # its real name goes by the class around it
                    if isinstance(node.ctx, ast.Load):
                        continue
                    owner = self.state_owner(rel, node, by_node, derived)
                    if owner in owners and self.keeps_type(rel, node, owners[owner][0]):
                        changed.setdefault(owner, []).append(node)
                    elif not (isinstance(owner, tuple) and owner[0] == "object"
                              and not any(owner[1] in related[key] for key in owners)):
                        kept = False
            for key, kind in owners.items():
                if (kept and not bound_in[name] & (related[key] - {key})
                        and (key in changed or kind[0]["kind"] in ("array", "map", "set"))):
                    states.setdefault(key, {})[name] = kind
                    stores.update(id(node) for node in changed.get(key, ()))
        return states, stores

    def class_at(self, rel, node):
        """The project class (file, name) expression `node` names, "other"
        for `object`, `ABC`, `Generic` and `Protocol`, "library class" for
        another class of Python's, or None when this does not know."""
        program = self.program
        if isinstance(node, ast.Subscript):
            node = node.value
        root = node
        while isinstance(root, ast.Attribute):
            root = root.value
        if not isinstance(root, ast.Name) or not program.global_at(rel, root, root.id):
            return None
        if root is node:
            return self.class_of_name(rel, node.id)
        if program.module_bindings(rel).get(root.id, 0) > 1:
            return None
        kind, where, name = program.scopes[rel].taken(node) or (None, None, None)
        if kind == "std":  # `abc.ABC` after `import abc`
            return "other" if name in PLAIN_BASES else "library class"
        return self.class_of_name(where, name) if kind == "project" and name is not None else None

    def class_of_name(self, rel, name):
        """`class_at` for global `name` of module `rel`. A name that a
        module on the way binds twice may be another class."""
        program = self.program
        if not program.module_bindings(rel).get(name) and not program.starred(rel, name):
            return "other" if name == "object" else "library class" if name in BUILTIN_EXCEPTIONS or name in LIBRARY_BASES else None
        kind, seen = "project", set()
        while kind == "project" and name is not None and (rel, name) not in seen:
            seen.add((rel, name))
            if program.module_bindings(rel).get(name, 0) > 1:
                return None
            found = program.handed(rel, name)
            if found is None:
                defined = any(isinstance(stmt, ast.ClassDef) and stmt.name == name for stmt in program.trees[rel].body)
                return (rel, name) if defined else None
            kind, rel, name = found
        if kind == "std" and name is not None:
            return "other" if name in PLAIN_BASES else "library class"
        return None

    def state_owner(self, rel, node, by_node, derived):
        """Whose attribute the store to attribute `node` changes: a project
        class's key, ("object", the key of the class) for a `self.x`, or
        None when this does not know."""
        program = self.program
        parent = program.parents(rel).get(id(node))
        if not (isinstance(parent, ast.Assign) and any(t is node for t in parent.targets)
                or isinstance(parent, (ast.AugAssign, ast.AnnAssign)) and parent.target is node and parent.value is not None):
            return None
        target = node.value
        around = [each for each, _, _ in program.around(rel, node)]
        method = around[1] if len(around) == 2 else None
        inside = None
        if isinstance(method, ast.FunctionDef) and isinstance(around[0], ast.ClassDef):
            key = by_node[id(around[0])]
            first = [a.arg for a in method.args.posonlyargs + method.args.args][:1]
            if first and not program.names_in(rel, method)[0].get(first[0], 0):
                inside = first[0]
        decorators = [decorator_name(d) for d in method.decorator_list] if inside else []
        by_class = inside is not None and (decorators == ["classmethod"] or not decorators and method.name in IMPLICIT_CLASS_METHODS)
        by_object = inside is not None and not by_class and all(d in ("property", "setter", "cache") for d in decorators)
        if isinstance(target, ast.Name):
            if target.id == inside and by_class:
                return key if not derived[key] else None
            if target.id == inside and by_object:
                return "object", key
            found = self.class_at(rel, target)
            return found if isinstance(found, tuple) else None
        if by_object and objects_class(target):
            of = target.args[0] if isinstance(target, ast.Call) else target.value
            if isinstance(of, ast.Name) and of.id == inside and not derived[key] and not program.module_bindings(rel).get("type"):
                return key
        return None

    def state_type(self, stmt, scope):
        """The type of the class attribute statement `stmt` binds and its
        first value as written, when the rules can write that value and
        every value it holds: a number, text (as JSON) or bool, or an empty
        list, dict or set of those by its hint. Else None."""
        value = json_literal(literal_of(stmt.value))
        kind = {bool: "boolean", int: "int", float: "float", str: "string"}.get(type(value))
        if kind == "int" and not -(2 ** 63) <= value < 2 ** 63:
            return None
        hint = TypeReader(self.program, scope).read(stmt.annotation) if isinstance(stmt, ast.AnnAssign) else None
        if kind is not None:
            written = json.dumps(value, ensure_ascii=False) if kind == "string" else ast.unparse(stmt.value)
            return ({"kind": kind}, written) if hint is None or hint == {"kind": kind} or is_unknown(hint) else None
        empty = {"[]": "array", "list()": "array", "{}": "map", "dict()": "map", "set()": "set"}.get(ast.unparse(stmt.value))

        def held(ty):
            return (ty.get("kind") in ("int", "float", "string", "boolean") or ty.get("kind") == "array" and held(ty["element"])
                    or ty.get("kind") == "map" and ty["key"].get("kind") in ("int", "string") and held(ty["value"]))

        if empty is None or hint is None or hint.get("kind") != empty:
            return None
        holds = hint["element"].get("kind") in ("int", "string") if empty == "set" else held(hint)
        return (hint, ast.unparse(stmt.value)) if holds else None

    def keeps_type(self, rel, node, kind):
        """Whether the store to attribute `node` leaves a value of type
        `kind` there."""
        stmt = self.program.parents(rel)[id(node)]
        if kind["kind"] in ("array", "map", "set"):
            return isinstance(stmt, ast.Assign) and ast.unparse(stmt.value) in {
                "array": ("[]", "list()"), "map": ("{}", "dict()"), "set": ("set()",)}[kind["kind"]]
        given = self.simple_kind(rel, stmt.value, lambda e: isinstance(e, ast.Attribute) and e.attr == node.attr, kind["kind"])
        if isinstance(stmt, ast.AugAssign):
            given = binary_kind(stmt.op, kind["kind"], given)
        return given == kind["kind"]

    def simple_kind(self, rel, value, reads_own, own):
        """The kind of expression `value` when it is plain that it is a
        number, text or bool: a literal, a call to `len`, `int`, `float` or
        `str`, a parameter with such a hint, what `reads_own` says is the
        value stored to (whose kind is `own`), or `+ - * // % /` of those;
        "null" for `None`. Else None."""
        program = self.program
        if reads_own(value):
            return own
        if isinstance(value, ast.Constant) and value.value is None:
            return "null"
        literal = literal_of(value)
        if literal is not None:
            return {bool: "boolean", int: "int", float: "float", str: "string"}.get(type(literal))
        if isinstance(value, ast.JoinedStr):
            return "string"
        if isinstance(value, ast.UnaryOp) and isinstance(value.op, ast.Not):
            return "boolean"
        if isinstance(value, ast.BinOp):
            sides = [self.simple_kind(rel, side, reads_own, own) for side in (value.left, value.right)]
            return binary_kind(value.op, *sides)
        if isinstance(value, ast.Call) and isinstance(value.func, ast.Name):
            named = value.func.id
            if program.module_bindings(rel).get(named) or program.bound_here_at(rel, value.func, named):
                return None
            return {"len": "int", "int": "int", "float": "float", "str": "string", "input": "string"}.get(named)
        if isinstance(value, ast.Call) and isinstance(value.func, ast.Attribute) and value.func.attr in TEXT_FROM_TEXT:
            return "string" if self.simple_kind(rel, value.func.value, reads_own, own) == "string" else None
        if isinstance(value, ast.Name):
            inner = [each for each, _, _ in program.around(rel, value)][-1:]
            if inner and isinstance(inner[0], (ast.FunctionDef, ast.AsyncFunctionDef)) and not program.names_in(rel, inner[0])[0].get(value.id):
                args = inner[0].args
                for a in args.posonlyargs + args.args + args.kwonlyargs:
                    if a.arg == value.id and isinstance(a.annotation, ast.Name):
                        return {"int": "int", "float": "float", "str": "string", "bool": "boolean"}.get(a.annotation.id)
        return None

    def loosen_globals(self, typed=()):
        """Issue #182: a module variable's first value gives its type
        (`total = 0` is an int), and the rules write its state with it. One
        that code plainly gives another type (`global total; total +=
        price` with `price: float`, `name = None` after `name = ""`) has no
        type of its own: the model then writes the function that gives the
        first value, and the state takes the type of that. An int without a
        hint has none either when what it gets is not plain (`total += x`
        in `for x in prices`): that may be a float, which the state of an
        int cannot hold (issue #294). `typed`: the units of the values
        whose type comes from what they read (`fee = balance * 2`,
        `type_in_order`), which have it only as long as that does."""
        program = self.program
        readers = {}
        for unit in typed:
            for name in {n.id for n in ast.walk(unit.node.value) if isinstance(n, ast.Name)}:
                readers.setdefault((unit.rel, name), []).append(unit)
        for rel in program.files:
            changed = {}
            # An int to those that are ints only as long as it is one.
            follows = {}
            loose = []
            for node in ast.walk(program.trees[rel]):
                if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store) and program.module_bindings(rel).get(node.id, 0) > 1:
                    changed.setdefault(node.id, []).append(node)
            for name, nodes in changed.items():
                item = program.consts.get((rel, name))
                if (item is None or item["literal"] is None and not item.get("in_order")
                        or item["ty"].get("kind") not in ("int", "float", "string", "boolean")):
                    continue
                own = item["ty"]["kind"]
                parents = program.parents(rel)
                hinted = any(isinstance(parents.get(id(node)), ast.AnnAssign) for node in nodes)
                first = item["snippet"]["span"]
                read = set()

                def reads_own(e):
                    if not isinstance(e, ast.Name) or not program.global_at(rel, e, e.id):
                        return False
                    if e.id != name and own == "int" and program.consts.get((rel, e.id), {}).get("ty", {}).get("kind") == "int":
                        read.add(e.id)
                        return True
                    return e.id == name

                for node in nodes:
                    stmt = parents.get(id(node))
                    # `with .. as name`: the item has no line of its own.
                    place = node if isinstance(stmt, ast.withitem) else stmt
                    if not program.global_at(rel, node, name) or (place.lineno, place.col_offset + 1) == (first["line"], first["column"]):
                        continue
                    if isinstance(stmt, (ast.Assign, ast.AugAssign)):
                        given = self.simple_kind(rel, stmt.value, reads_own, own)
                        if isinstance(stmt, ast.AugAssign):
                            given = binary_kind(stmt.op, own, given)
                    else:
                        given = None
                    if given != own and (given is not None or own == "int" and not hinted):
                        loose.append(name)
                        break
                else:
                    for other in read:
                        follows.setdefault(other, []).append(name)
            while loose:
                name = loose.pop()
                program.consts[(rel, name)]["ty"] = dict(UNKNOWN)
                loose.extend(follows.pop(name, []))
                for unit in readers.pop((rel, name), []):
                    ty = program.consts[(rel, unit.qualname)]["ty"]
                    if not is_unknown(ty) and self.type_in_order(unit) != ty:
                        loose.append(unit.qualname)

    def mark_copied_globals(self):
        """Issue #182: `from state import total` at the top of a module
        copies the value `total` has when the import runs. A function of
        state.py that sets it later (`global total`), or another module
        that does (`state.total = 5`, `set_outside`), does not change the copy,
        while the rules keep one value for both: such an import stops the
        conversion. A name only changed in place (`total.append(1)`) is one
        object on both sides and passes."""
        program = self.program
        later = {}
        for rel, name in self.set_outside:
            later.setdefault(rel, set()).add(name)
        for rel in program.files:
            stack = list(program.tables[rel].get_children())
            while stack:
                table = stack.pop()
                if table.get_type() == "function":
                    later.setdefault(rel, set()).update(
                        each.get_name() for each in table.get_symbols() if each.is_declared_global() and each.is_assigned())
                stack.extend(table.get_children())
        for rel in program.files:
            for node in ast.walk(program.trees[rel]):
                if not isinstance(node, ast.ImportFrom):
                    continue
                source = program.resolve_module(node.module, rel, node.level)
                names = later.get(source, set())
                if any(a.name == "*" for a in node.names):
                    copied = sorted(name for name in names if not name.startswith("_"))
                else:
                    copied = [a.name for a in node.names if a.name in names]
                if copied and not any(isinstance(each, (ast.FunctionDef, ast.AsyncFunctionDef)) for each, _, _ in program.around(rel, node)):
                    program.mark_unsupported(rel, node, f"module variable imported by name and set later ({', '.join(copied)})")

    def mark_outside_rebinds(self, found):
        """A constant another module rebinds is not a `const` (the rules
        keep it in its module's shared state, which every module reaches):
        written as one, the converted program would keep the first value
        where the original reads the new one."""
        for key in found:
            const = self.program.consts.get(key)
            if const is not None:
                const["mutated"] = True

    def top_level_file_operations(self, rel, body, scope):
        """Marks file operations outside v1 in the module's own code: its
        constants, top-level statements (`module_init`) and main guard,
        which the model fills like functions but no Analyzer unit walks.
        Statements are read in order. A receiver is a Path when it is
        `Path(...)`, `path / "x"`, a path's `iterdir()`/`glob()` item, or a
        name bound to one before; binding the name to anything else (an
        assignment, a `for` or `with` target, a tuple, an `except` name)
        forgets it. Names the module only ever binds to a path are its path
        constants (`program.path_constants`), which functions see too."""
        paths = set()
        other = set()

        def keep(name):
            paths.add(name)

        def drop(name):
            paths.discard(name)
            other.add(name)

        def is_path(e):
            if isinstance(e, ast.Call):
                found = scope.dotted(e.func)
                return bool(found) and found[0] == "std" and found[1] == "pathlib"
            if isinstance(e, ast.BinOp) and isinstance(e.op, ast.Div):
                return is_path(e.left)
            return isinstance(e, ast.Name) and e.id in paths

        def path_annotation(a):
            found = scope.dotted(a)
            return bool(found) and found[0] == "std" and found[1] == "pathlib"

        def calls(node):
            # A lambda's parameters and a comprehension's targets are names
            # of their own scope (issue #29): while inside, they are not
            # the module's paths; after, the module's names are back.
            if isinstance(node, ast.Lambda):
                for default in node.args.defaults + [d for d in node.args.kw_defaults if d is not None]:
                    calls(default)
                saved = set(paths)
                paths.difference_update(parameter_names(node.args))
                calls(node.body)
                paths.clear()
                paths.update(saved)
                return
            if isinstance(node, COMPREHENSIONS):
                saved = set(paths)
                for gen in node.generators:
                    calls(gen.iter)
                    # Before the target is forgotten: `for d in d.iterdir()`
                    # asks about the `d` it iterates (issue #35).
                    found = path_targets(gen.target, gen.iter, lambda e: iterates_paths(e, is_path))
                    paths.difference_update(n.id for n in ast.walk(gen.target) if isinstance(n, ast.Name))
                    paths.update(found)
                    for condition in gen.ifs:
                        calls(condition)
                for part in (node.key, node.value) if isinstance(node, ast.DictComp) else (node.elt,):
                    calls(part)
                paths.clear()
                paths.update(saved)
                return
            if isinstance(node, ast.Call):
                what = file_operation_outside_v1(node, scope, is_path)
                if what is not None:
                    self.program.mark_unsupported(rel, node, f"{FILE_OPERATION_OUTSIDE_V1} ({what})")
                self.program.check_regex(rel, node, scope)
            for child in ast.iter_child_nodes(node):
                calls(child)

        def forget(target):
            for n in ast.walk(target):
                if isinstance(n, ast.Name):
                    drop(n.id)
                elif isinstance(n, (ast.MatchAs, ast.MatchStar)) and n.name:
                    drop(n.name)
                elif isinstance(n, ast.MatchMapping) and n.rest:
                    drop(n.rest)

        def run(stmts):
            for stmt in stmts:
                if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                    # Their bodies are units the Analyzer walks.
                    drop(stmt.name)
                elif isinstance(stmt, (ast.Import, ast.ImportFrom)):
                    for a in stmt.names:
                        drop((a.asname or a.name).split(".")[0])
                elif isinstance(stmt, ast.TypeAlias):
                    forget(stmt.name)
                elif isinstance(stmt, ast.Delete):
                    for t in stmt.targets:
                        forget(t)
                elif isinstance(stmt, ast.Assign):
                    calls(stmt.value)
                    for t in stmt.targets:
                        calls(t)
                        if isinstance(t, ast.Name) and is_path(stmt.value):
                            keep(t.id)
                        else:
                            forget(t)
                elif isinstance(stmt, ast.AnnAssign):
                    if stmt.value is not None:
                        calls(stmt.value)
                    if isinstance(stmt.target, ast.Name):
                        if path_annotation(stmt.annotation) or (stmt.value is not None and is_path(stmt.value)):
                            keep(stmt.target.id)
                        else:
                            drop(stmt.target.id)
                    else:
                        calls(stmt.target)
                elif isinstance(stmt, ast.AugAssign):
                    # `p /= "x"` keeps a path a path; anything else is not one.
                    calls(stmt.value)
                    calls(stmt.target)
                    if not (isinstance(stmt.op, ast.Div) and isinstance(stmt.target, ast.Name) and stmt.target.id in paths):
                        forget(stmt.target)
                elif isinstance(stmt, (ast.For, ast.AsyncFor)):
                    calls(stmt.iter)
                    found = path_targets(stmt.target, stmt.iter, lambda e: iterates_paths(e, is_path))
                    forget(stmt.target)
                    for name in found:
                        keep(name)
                    run(stmt.body)
                    run(stmt.orelse)
                elif isinstance(stmt, (ast.With, ast.AsyncWith)):
                    for item in stmt.items:
                        calls(item.context_expr)
                        if item.optional_vars is not None:
                            forget(item.optional_vars)
                    run(stmt.body)
                elif isinstance(stmt, (ast.If, ast.While)):
                    calls(stmt.test)
                    run(stmt.body)
                    run(stmt.orelse)
                elif isinstance(stmt, (ast.Try, ast.TryStar)):
                    run(stmt.body)
                    for handler in stmt.handlers:
                        if handler.type is not None:
                            calls(handler.type)
                        if handler.name:
                            drop(handler.name)
                        run(handler.body)
                    run(stmt.orelse)
                    run(stmt.finalbody)
                elif isinstance(stmt, ast.Match):
                    calls(stmt.subject)
                    for case in stmt.cases:
                        forget(case.pattern)
                        if case.guard is not None:
                            calls(case.guard)
                        run(case.body)
                else:
                    calls(stmt)

        run(body)
        self.program.path_constants[rel] = paths - other

    @staticmethod
    def is_main_guard(node):
        if not isinstance(node, ast.If):
            return False
        test = node.test
        return (
            isinstance(test, ast.Compare) and isinstance(test.left, ast.Name) and test.left.id == "__name__"
            and len(test.ops) == 1 and isinstance(test.ops[0], ast.Eq)
            and isinstance(test.comparators[0], ast.Constant) and test.comparators[0].value == "__main__"
        )

    @staticmethod
    def const_target(node):
        if isinstance(node, ast.AnnAssign):
            return node.target.id if isinstance(node.target, ast.Name) and node.value is not None else None
        if len(node.targets) == 1 and isinstance(node.targets[0], ast.Name):
            return node.targets[0].id
        return None

    def alias_item(self, rel, node, name, value, types, lines, params):
        return {
            "item": "type_alias",
            "name": name,
            "exported": not name.startswith("_"),
            "type_params": params,
            "ty": types.read(value, params),
            "snippet": snippet(rel, lines, node),
        }

    def const_item(self, rel, node, name, scope, types, lines):
        value = node.value
        literal = literal_of(value)
        if isinstance(node, ast.AnnAssign):
            ty = types.read(node.annotation)
        else:
            ty = self.infer(value, scope, types)
        if isinstance(value, ast.Lambda):
            return self.lambda_item(rel, node, name, value, lines)
        item = {
            "item": "const",
            "name": name,
            "exported": not name.startswith("_"),
            "ty": ty,
            "literal": json_literal(literal) if literal is not None else None,
            "mutated": False,
            "snippet": snippet(rel, lines, node),
        }
        self.program.consts[(rel, name)] = item
        if not isinstance(node, ast.AnnAssign):
            self.program.inferred.append((item, value, scope, types))
        return item

    def lambda_item(self, rel, node, name, value, lines):
        params = [param_entry(a.arg, dict(UNKNOWN)) for a in value.args.args]
        fn = self.function_shell(name, params, dict(UNKNOWN), snippet(rel, lines, node))
        fn["arrow"] = True
        fn["item"] = "function"
        self.program.units[(rel, name)] = Unit(rel, name, value, fn)
        return fn

    def infer(self, value, scope, types):
        """A type from a constant's value when there is no annotation."""
        literal = literal_of(value)
        if isinstance(literal, bool):
            return {"kind": "boolean"}
        if isinstance(literal, int):
            return {"kind": "int"}
        if isinstance(literal, float):
            return {"kind": "float"}
        if isinstance(literal, str):
            return {"kind": "string"}
        if isinstance(value, ast.JoinedStr):
            return {"kind": "string"}
        if isinstance(value, ast.Name):
            return self.function_type(value, scope)
        if isinstance(value, (ast.List, ast.Set, ast.Tuple)):
            elements = [self.infer(e, scope, types) for e in value.elts]
            if isinstance(value, ast.Tuple) and elements and len(set(json.dumps(e, sort_keys=True) for e in elements)) > 1:
                return {"kind": "tuple", "elements": elements}
            element = self.one_type(elements, types)
            return {"kind": "set" if isinstance(value, ast.Set) else "array", "element": element}
        if isinstance(value, ast.Dict) and None not in value.keys:
            keys = [self.infer(k, scope, types) for k in value.keys]
            values = [self.infer(v, scope, types) for v in value.values]
            return {
                "kind": "map",
                "key": self.one_type(keys, types),
                "value": self.one_type(values, types),
            }
        if isinstance(value, ast.Call):
            found = scope.dotted(value.func)
            if found and found[0] == "builtin" and found[2] == "range":
                return {"kind": "runtime", "name": "range", "args": []}
            if found and found[0] in ("project", "local") and (found[1], found[2]) in self.program.declared:
                return {"kind": "named", "name": found[2], "file": found[1], "args": []}
            if found and found[0] == "std" and (found[1], found[2]) == ("re", "compile"):
                return {"kind": "regexp"}
            if found and found[0] == "std" and found[2] == "Counter":
                return {"kind": "counter", "key": dict(UNKNOWN), "value": dict(UNKNOWN)}
            if found and found[0] == "std" and found[2] == "defaultdict":
                return {"kind": "default_dict", "key": dict(UNKNOWN), "value": dict(UNKNOWN)}
            if found and found[0] == "std" and found[2] == "OrderedDict":
                return {"kind": "map", "key": dict(UNKNOWN), "value": dict(UNKNOWN)}
            if found and found[0] == "builtin" and found[2] in ("frozenset", "set"):
                return {"kind": "set", "element": dict(UNKNOWN)}
            number = self.program.constant_number(scope.rel, value, found)
            # Past an `i64` it is not the `int` of the rules, and the
            # report says that its type is not known.
            if isinstance(number, float) or number is not None and -(1 << 63) <= number < 1 << 63:
                return {"kind": found[2]}
        return dict(UNKNOWN)

    @staticmethod
    def one_type(found, types):
        """The type of a container's elements, unknown for functions of
        different types."""
        ty = types.union(found) if found else dict(UNKNOWN)
        mixed = ty.get("kind") == "union" and any(t.get("kind") == "function" for t in ty["types"])
        return dict(UNKNOWN) if mixed else ty

    def function_type(self, name, scope):
        """The type of a project function a table names (`{"add": add}`),
        when its hints say what it takes and gives back; else unknown."""
        found = scope.lookup(name.id)
        key = found[1:3] if found and found[0] == "project" else (scope.rel, name.id)
        unit = self.program.units.get(key)
        fn = unit.fn if unit is not None else {}
        if fn.get("item") != "function" or fn["type_params"] or any(p["optional"] or p["rest"] or p.get("keywords") for p in fn["params"]):
            return dict(UNKNOWN)
        params = [param_entry(f"arg{i}", p["ty"]) for i, p in enumerate(fn["params"])]
        ty = {"kind": "function", "params": params, "returns": fn["returns"]}
        return dict(UNKNOWN) if any(is_unknown(t) for t in [fn["returns"], *(p["ty"] for p in params)]) else ty

    # ------------------------------------------------------------ functions

    def function_shell(self, name, params, returns, snip):
        return {
            "name": name,
            "exported": not name.startswith("_"),
            "type_params": [],
            "params": params,
            "returns": returns,
            "generator": False,
            "is_async": False,
            "arrow": False,
            "throws": False,
            "snippet": snip,
        }

    def params_of(self, args, types, skip_first, type_params=()):
        params = []
        positional = list(args.posonlyargs) + list(args.args)
        defaults = [None] * (len(positional) - len(args.defaults)) + list(args.defaults)
        for i, (arg, default) in enumerate(zip(positional, defaults)):
            if skip_first and i == 0:
                continue
            params.append(param_entry(
                arg.arg, types.read(arg.annotation, type_params) if arg.annotation else dict(UNKNOWN),
                optional=default is not None, default=ast.unparse(default) if default is not None else None,
            ))
        if args.vararg:
            element = types.read(args.vararg.annotation, type_params) if args.vararg.annotation else dict(UNKNOWN)
            params.append(param_entry(args.vararg.arg, {"kind": "array", "element": element}, rest=True))
        for arg, default in zip(args.kwonlyargs, args.kw_defaults):
            params.append(param_entry(
                arg.arg, types.read(arg.annotation, type_params) if arg.annotation else dict(UNKNOWN),
                optional=default is not None, default=ast.unparse(default) if default is not None else None,
            ))
        if args.kwarg:
            value = types.read(args.kwarg.annotation, type_params) if args.kwarg.annotation else dict(UNKNOWN)
            params.append(param_entry(args.kwarg.arg, {"kind": "map", "key": {"kind": "string"}, "value": value}, keywords=True))
        return params

    def function_item(self, rel, node, qualname, scope, types, lines, cls=None, is_method=False, class_params=(), carried=()):
        """`class_params` are the type parameters of the method's class;
        `carried` are those of them a signature may name."""
        program = self.program
        if isinstance(node, ast.AsyncFunctionDef):
            program.mark_unsupported(rel, node, "async function")
        type_params = [p.name for p in getattr(node, "type_params", [])]
        decorators = []
        static = False
        for d in node.decorator_list:
            name = decorator_name(d)
            decorators.append(name)
            if name == "staticmethod":
                static = True
            if name not in KNOWN_DECORATORS:
                program.mark_unsupported(rel, d, f"decorator {name}")
        skip_first = is_method and not static
        arguments = [*node.args.posonlyargs, *node.args.args][1 if skip_first else 0:]
        arguments += [*node.args.kwonlyargs, *filter(None, [node.args.vararg, node.args.kwarg])]
        for name in types.type_vars_in([a.annotation for a in arguments] + [node.returns]):
            if name not in class_params and name not in type_params:
                type_params.append(name)
        named = [p for p in carried if p not in type_params] + type_params
        params = self.params_of(node.args, types, skip_first, named)
        generator = any(isinstance(n, (ast.Yield, ast.YieldFrom)) for n in self.own_nodes(node))
        if node.returns is not None:
            returns = types.read(node.returns, named)
            # `-> None` (or `-> NoReturn`) returns nothing.
            if returns.get("kind") == "null" or ast.unparse(node.returns).split(".")[-1] in ("NoReturn", "Never"):
                returns = {"kind": "void"}
        elif generator:
            returns = {"kind": "generator", "element": dict(UNKNOWN)}
        elif any(isinstance(n, ast.Return) and n.value is not None for n in self.own_nodes(node)):
            returns = dict(UNKNOWN)
        else:
            returns = {"kind": "void"}
        if node.name == "__init__":
            returns = {"kind": "void"}
        fn = self.function_shell(node.name if not is_method else node.name, params, returns, snippet(rel, lines, node))
        fn["type_params"] = type_params
        fn["generator"] = generator
        fn["is_async"] = isinstance(node, ast.AsyncFunctionDef)
        if decorators:
            fn["decorators"] = decorators
        if not is_method:
            fn = {"item": "function", **fn}
        unit = Unit(rel, qualname, node, fn, cls=cls)
        unit.hinted_returns = node.returns is not None
        unit.hinted = {a.arg for a in list(node.args.posonlyargs) + list(node.args.args) + list(node.args.kwonlyargs) if a.annotation is not None}
        program.units[(rel, qualname)] = unit
        self.check_body(rel, node)
        return fn

    @staticmethod
    def own_nodes(fn_node):
        """Nodes of a function's body, not of functions or classes nested
        in it."""
        stack = list(fn_node.body)
        while stack:
            node = stack.pop()
            yield node
            for child in ast.iter_child_nodes(node):
                if not isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef, ast.Lambda)):
                    stack.append(child)

    def check_body(self, rel, fn_node):
        program = self.program
        for node in ast.walk(fn_node):
            if isinstance(node, (ast.Await, ast.AsyncFor, ast.AsyncWith)):
                program.mark_unsupported(rel, node, "async")
            elif isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id in DYNAMIC_CALLS:
                program.mark_unsupported(rel, node, f"{node.func.id}()")
            elif isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "getattr" and node.args[1:2] and not isinstance(node.args[1], ast.Constant):
                program.mark_unsupported(rel, node, "getattr with a computed name")
            elif isinstance(node, ast.TryStar):
                program.mark_unsupported(rel, node, "except*")
            elif isinstance(node, ast.ClassDef) and node is not fn_node:
                program.mark_unsupported(rel, node, "class inside a function")

    # ------------------------------------------------------------ classes

    def class_item(self, rel, node, scope, types, lines):
        program = self.program
        for kw in node.keywords:
            program.mark_unsupported(rel, node, "metaclass" if kw.arg == "metaclass" else f"class keyword {kw.arg}")
        bases = []
        type_params = [p.name for p in getattr(node, "type_params", [])]
        own = len(type_params)
        for b in node.bases:
            if isinstance(b, ast.Subscript) and ast.unparse(b.value).split(".")[-1] == "Generic":
                type_params += [ast.unparse(e) for e in (b.slice.elts if isinstance(b.slice, ast.Tuple) else [b.slice])]
                continue
            bases.append(b)
        # The parameters a method's signature may name. One with a bound or
        # a choice of types (`TypeVar("N", int, float)`) is there for what
        # such values can do, which the `impl` the rules write does not
        # ask for: the model writes those signatures.
        carried = [p.name for p in getattr(node, "type_params", []) if unbounded(getattr(p, "bound", None))]
        for name in type_params[own:]:
            call = types.type_var(ast.Name(name))
            if call is not None and len(call.args) == 1 and all(
                k.arg != "bound" or unbounded(k.value) for k in call.keywords
            ):
                carried.append(name)
        if len(bases) > 1:
            program.mark_unsupported(rel, node, "multiple inheritance")
        base = bases[0] if bases else None
        # `class IntStack(Stack[int])` extends `Stack`.
        found = scope.dotted(base.value if isinstance(base, ast.Subscript) else base) if base is not None else None
        if found and found[0] == "std" and found[1] == "enum" and found[2] in ("Enum", "IntEnum", "StrEnum"):
            return self.enum_item(rel, node, found[2], lines)
        decorators = [decorator_name(d) for d in node.decorator_list]
        for d in node.decorator_list:
            if decorator_name(d) not in KNOWN_DECORATORS:
                program.mark_unsupported(rel, d, f"decorator {decorator_name(d)}")
        # `class Pair(NamedTuple)`: its annotated names are its fields and
        # its generated constructor takes them as a dataclass's does.
        tuple_fields = self.tuple_call_fields(node, base, scope, types)
        named_tuple = found is not None and found[:3] == ("std", "typing", "NamedTuple") or tuple_fields is not None
        dataclass = "dataclass" in decorators or named_tuple
        extends = None
        error_chain = []
        if base is not None and not named_tuple:
            if found is None:
                # A call or a name of three parts (`app.models.Base`): what
                # it is stays not known, but not that there is one.
                extends = {"kind": "other", "text": ast.unparse(base)}
            elif found[0] == "builtin" and EXCEPTION_ALIASES.get(found[2], found[2]) in BUILTIN_EXCEPTIONS:
                error_chain = [node.name, EXCEPTION_ALIASES.get(found[2], found[2])]
            elif found[0] == "std" and (found[1], found[2]) in MODULE_EXCEPTIONS:
                error_chain = [node.name, MODULE_EXCEPTIONS[(found[1], found[2])]]
            elif found[1:] in program.declared:
                extends = {"kind": "named", "name": found[2], "file": found[1], "args": []}
            elif found[0] == "std" and (found[1], found[2]) in RUNTIME_TYPES:
                extends = {"kind": "runtime", "name": RUNTIME_TYPES[(found[1], found[2])], "args": []}
            elif not (found[0] == "builtin" and found[2] == "object"):
                extends = {"kind": "other", "text": ast.unparse(base)}
        fields = tuple_fields or []
        methods = []
        constructor = None
        qual = node.name
        for member in node.body:
            if isinstance(member, ast.Expr) and isinstance(member.value, ast.Constant):
                continue
            if isinstance(member, ast.Pass):
                continue
            if isinstance(member, ast.AnnAssign) and isinstance(member.target, ast.Name):
                is_static = ast.unparse(member.annotation).split("[")[0].split(".")[-1] == "ClassVar"
                fields.append({
                    "name": member.target.id,
                    "ty": types.read(member.annotation, type_params),
                    "optional": False,
                    "readonly": False,
                    "is_static": is_static,
                    "private": member.target.id.startswith("_"),
                    "initializer": ast.unparse(member.value) if member.value is not None else None,
                })
            elif isinstance(member, ast.Assign) and len(member.targets) == 1 and isinstance(member.targets[0], ast.Name):
                if tuple_fields is not None and ast.unparse(member) in ("__slots__ = ()", "__slots__ = []"):
                    # A tuple without a `__dict__`: nothing sets one.
                    continue
                if member.targets[0].id in DYNAMIC_DUNDERS:
                    program.mark_unsupported(rel, member, f"{member.targets[0].id}")
                    continue
                program.unstated_fields.add((rel, node.name, member.targets[0].id))
                fields.append({
                    "name": member.targets[0].id,
                    "ty": self.infer(member.value, scope, types),
                    "optional": False,
                    "readonly": False,
                    "is_static": True,
                    "private": member.targets[0].id.startswith("_"),
                    "initializer": ast.unparse(member.value),
                })
            elif isinstance(member, (ast.FunctionDef, ast.AsyncFunctionDef)):
                if member.name in DYNAMIC_DUNDERS:
                    program.mark_unsupported(rel, member, member.name)
                fn = self.function_item(rel, member, f"{qual}.{member.name}", scope, types, lines, cls=(rel, node.name), is_method=True, class_params=type_params, carried=carried)
                if member.name == "__init__":
                    constructor = fn
                    constructor["name"] = "constructor"
                    program.units[(rel, f"{qual}.__init__")].is_init = True
                    continue
                method_decorators = fn.pop("decorators", [])
                method = {
                    "function": fn,
                    "is_static": "staticmethod" in method_decorators or "classmethod" in method_decorators,
                    "private": member.name.startswith("_") and not member.name.endswith("__"),
                    "mutates_this": False,
                }
                if method_decorators:
                    method["decorators"] = method_decorators
                program.units[(rel, f"{qual}.{member.name}")].method = method
                methods.append(method)
            elif isinstance(member, ast.ClassDef):
                program.mark_unsupported(rel, member, "nested class")
            else:
                program.mark_unsupported(rel, member, "class body statement")
        post_init = next((m for m in node.body if isinstance(m, ast.FunctionDef) and m.name == "__post_init__"), None)
        # The fields the class body declares: a dataclass's generated
        # `__init__` takes these, not what its methods assign to `self`.
        declared = {f["name"] for f in fields}
        if constructor is not None or dataclass and post_init is not None:
            # What `__init__`, `__post_init__` and the other methods assign
            # to `self` besides the declared fields.
            fields += self.init_fields(rel, node, constructor, fields, scope, types, type_params)
        if dataclass and constructor is None:
            # The generated `__init__` (a dataclass's own one is kept, as in
            # CPython): one parameter per field but `field(init=False)`
            # ones, then `__post_init__`, whose raises it shares.
            no_init = {
                m.target.id for m in node.body
                if isinstance(m, ast.AnnAssign) and isinstance(m.target, ast.Name) and isinstance(m.value, ast.Call)
                and ast.unparse(m.value.func).split(".")[-1] == "field"
                and any(k.arg == "init" and isinstance(k.value, ast.Constant) and k.value.value is False for k in m.value.keywords)
            }
            init_params = []
            for f in fields:
                if f["is_static"] or f["name"] in no_init or f["name"] not in declared:
                    continue
                init_params.append(param_entry(
                    f["name"], f["ty"], optional=f["initializer"] is not None, default=f["initializer"],
                ))
            constructor = self.function_shell("constructor", init_params, {"kind": "void"}, snippet(rel, lines, node))
            unit = Unit(rel, f"{qual}.__init__", None, constructor, cls=(rel, node.name))
            if post_init is not None:
                unit.sites.append(((rel, f"{qual}.__post_init__"), f"calls __post_init__ (line {post_init.lineno})", []))
            program.units[(rel, f"{qual}.__init__")] = unit
        item = {
            "item": "class",
            "name": node.name,
            "exported": not node.name.startswith("_"),
            "type_params": type_params,
            "extends": extends,
            "error_chain": error_chain,
            "fields": fields,
            "constructor": constructor,
            "methods": methods,
            "snippet": snippet(rel, lines, node),
        }
        if decorators:
            item["decorators"] = decorators
        if named_tuple:
            item["named_tuple"] = True
        program.classes[(rel, node.name)] = item
        return item

    def tuple_call_fields(self, node, base, scope, types):
        """The fields of `class P(namedtuple("P", ["x", "y"]))` or `class
        P(NamedTuple("P", [("x", int)]))`, which has the constructor and the
        JSON of `class P(NamedTuple)`. None for any other base, for names
        and defaults that are not constants, and for a class that makes its
        tuple itself (`__new__`), hides a field or sets an attribute."""
        if not isinstance(base, ast.Call) or len(node.bases) != 1 or node.decorator_list or len(base.args) != 2:
            return None
        root = base.func
        while isinstance(root, ast.Attribute):
            root = root.value
        # `NamedTuple(made(), ..)` calls `made`, and a name bound twice may
        # be a function of the program's own.
        if not isinstance(base.args[0], ast.Constant) or (
                isinstance(root, ast.Name) and self.program.module_bindings(scope.rel).get(root.id, 0) > 1):
            return None
        found = scope.dotted(base.func)
        hinted = found is not None and found[:3] == ("std", "typing", "NamedTuple")
        if not hinted and (found is None or found[:3] != ("std", "collections", "namedtuple")):
            return None
        given = base.args[1]
        text = literal_of(given)
        if not hinted and isinstance(text, str):
            entries = [(name, None) for name in text.replace(",", " ").split()]
        elif isinstance(given, (ast.List, ast.Tuple)):
            if hinted:
                pairs = [e.elts if isinstance(e, (ast.List, ast.Tuple)) and len(e.elts) == 2 else (None, None) for e in given.elts]
            else:
                pairs = [(e, None) for e in given.elts]
            entries = [(name.value if isinstance(name, ast.Constant) else None, hint) for name, hint in pairs]
        else:
            return None
        names = [name for name, _ in entries]
        if len(set(names)) != len(names) or not all(
            isinstance(n, str) and n.isidentifier() and not keyword.iskeyword(n) and not n.startswith("_") for n in names
        ):
            return None
        defaults = []
        for k in base.keywords:
            if hinted or k.arg != "defaults" or not isinstance(k.value, (ast.List, ast.Tuple)):
                return None
            defaults = k.value.elts
        if len(defaults) > len(names) or not all(
            literal_of(d) is not None or isinstance(d, ast.Constant) and d.value is None for d in defaults
        ):
            return None
        for member in node.body:
            if isinstance(member, ast.AnnAssign):
                return None
            own = [member.name] if isinstance(member, (ast.FunctionDef, ast.AsyncFunctionDef)) else [
                t.id for t in getattr(member, "targets", []) if isinstance(t, ast.Name)
            ]
            if any(n in names or n in ("__new__", "__init__") for n in own):
                return None
            if isinstance(member, (ast.FunctionDef, ast.AsyncFunctionDef)) and any(
                isinstance(n, ast.Attribute) and not isinstance(n.ctx, ast.Load)
                and isinstance(n.value, ast.Name) and n.value.id == first_parameter(member)
                for n in ast.walk(member)
            ):
                return None
        first = len(names) - len(defaults)
        return [
            {
                "name": name,
                "ty": types.read(hint),
                "optional": False,
                "readonly": False,
                "is_static": False,
                "private": False,
                "initializer": ast.unparse(defaults[i - first]) if i >= first else None,
            }
            for i, (name, hint) in enumerate(entries)
        ]

    def init_fields(self, rel, node, constructor, declared, scope, types, type_params):
        """Fields of an ordinary class (or a dataclass with its own
        `__init__` or a `__post_init__`): what its methods assign to
        `self.x`, in the order first seen (`__init__` or `__post_init__`
        first)."""
        seen = {f["name"] for f in declared}
        out = []
        methods = {m.name: m for m in node.body if isinstance(m, ast.FunctionDef)}
        init = methods.get("__init__") or methods.get("__post_init__")
        param_types = {p["name"]: p["ty"] for p in constructor["params"]} if constructor is not None else {}
        members = ([init] if init else []) + [m for m in node.body if isinstance(m, ast.FunctionDef) and m is not init]
        for fn in members:
            self_name = first_parameter(fn) or "self"
            for n in ast.walk(fn):
                target, annotation, value = None, None, None
                if isinstance(n, ast.Assign):
                    for t in n.targets:
                        if isinstance(t, ast.Attribute) and isinstance(t.value, ast.Name) and t.value.id == self_name:
                            target, value = t, n.value
                elif isinstance(n, ast.AnnAssign) and isinstance(n.target, ast.Attribute) and isinstance(n.target.value, ast.Name) and n.target.value.id == self_name:
                    target, annotation, value = n.target, n.annotation, n.value
                if target is None or target.attr in seen:
                    continue
                seen.add(target.attr)
                if annotation is None:
                    self.program.unstated_fields.add((rel, node.name, target.attr))
                if annotation is not None:
                    ty = types.read(annotation, type_params)
                elif isinstance(value, ast.Name) and value.id in param_types:
                    ty = param_types[value.id]
                else:
                    ty = self.infer(value, scope, types) if value is not None else dict(UNKNOWN)
                out.append({
                    "name": target.attr,
                    "ty": ty,
                    "optional": False,
                    "readonly": False,
                    "is_static": False,
                    "private": target.attr.startswith("_"),
                    "initializer": None,
                })
        return out

    def enum_item(self, rel, node, base, lines):
        members = []
        for member in node.body:
            if isinstance(member, ast.Assign) and len(member.targets) == 1 and isinstance(member.targets[0], ast.Name):
                name, behaves = enum_member(node.name, member.targets[0].id)
                if behaves or isinstance(member.value, ast.Lambda):
                    self.program.mark_unsupported(rel, member, "enum member other than NAME = value")
                    continue
                if name is None:
                    continue
                value = literal_of(member.value)
                members.append({
                    "name": name,
                    "value": json_literal(value) if value is not None else None,
                    "source": ast.unparse(member.value),
                })
            elif isinstance(member, ast.Expr) and isinstance(member.value, ast.Constant):
                continue
            elif isinstance(member, ast.Pass):
                continue
            else:
                self.program.mark_unsupported(rel, member, "enum member other than NAME = value")
        return {
            "item": "enum",
            "name": node.name,
            "exported": not node.name.startswith("_"),
            "base": base,
            "members": members,
            "snippet": snippet(rel, lines, node),
        }

    # ------------------------------------------------------------ analysis

    def link_errors(self):
        """Classes derived from a project exception class are exception
        classes too: `NotFound(AppError)` gets the chain `NotFound,
        AppError, Exception`."""
        changed = True
        while changed:
            changed = False
            for (rel, name), item in self.program.classes.items():
                extends = item["extends"]
                if item["error_chain"] or not extends or extends.get("kind") != "named":
                    continue
                parent = self.program.classes.get((extends["file"], extends["name"]))
                if parent and parent["error_chain"]:
                    item["error_chain"] = [name] + parent["error_chain"]
                    changed = True

    def own_values(self, scopes):
        """Issue #398: `status_code = 500` in a class body and
        `self.status_code = status_code` in a method are two values, the
        class's and one of the object's own, which hides it. Such a field is
        one of the object that starts as the value of the class
        (`class_value`), for a number, text, bool or `None`: the rules write
        no other as a constant, and refuse the class as before. An exception
        class may set what a class above it says."""
        program = self.program
        for key, item in sorted(program.classes.items(), key=lambda entry: len(entry[1]["error_chain"])):
            node = program.declared.get(key)
            if not isinstance(node, ast.ClassDef) or item.get("named_tuple"):
                continue
            types = TypeReader(program, scopes[key[0]])
            for name, stores in self.stores_on_self(key[0], node).items():
                of, field = next(((key, f) for f in item["fields"] if f["name"] == name), None) or self.said_above(item, name) or (None, None)
                if field is None or not field["is_static"] or field.get("mutated"):
                    continue
                value = ast.parse(field["initializer"], mode="eval").body
                empty = isinstance(value, ast.Constant) and value.value is None
                if not empty and literal_of(value) is None:
                    continue
                # A bare `ClassVar` says nothing of the type.
                stated = (*of, name) not in program.unstated_fields and not is_unknown(field["ty"]) and field["ty"].get("text") != "ClassVar"
                if of != key:
                    field = dict(field)
                    item["fields"].append(field)
                field["is_static"], field["class_value"] = False, True
                if stated:
                    continue  # `ClassVar[int]`: a hint is taken as written.
                program.unstated_fields.add((*key, name))
                own = {"kind": "null"} if empty else self.infer(value, scopes[key[0]], types)
                given = [self.stored_type(key[0], node, fn, store, own["kind"], scopes[key[0]], types, item["type_params"]) for fn, store in stores]
                field["ty"] = merge_types([ty for ty in given if not is_unknown(ty)] + [own])
                if any(is_unknown(ty) for ty in given):
                    program.class_values[(*key, name)] = field["ty"]
                    field["ty"] = dict(UNKNOWN)

    def said_above(self, item, name, of_object=False):
        """What the nearest class above the exception class `item` says of
        attribute `name`, as (the key of the class, its field), or None.
        With `of_object`, the nearest that gives it to its objects."""
        for _ in item["error_chain"] if not is_private(name) else ():
            extends = item["extends"] or {}
            key = (extends.get("file"), extends.get("name"))
            item = self.program.classes.get(key)
            if item is None:
                return None
            for field in item["fields"]:
                if field["name"] == name and not (of_object and field["is_static"]):
                    return key, field
        return None

    def stores_on_self(self, rel, node):
        """What the methods of class `node` store in attributes of the
        object they are called on: name -> [(method, the target `self.x` or
        the call `setattr(self, "x", v)`)], as the source has them."""
        parents = self.program.parents(rel)
        found = []
        for fn in node.body:
            me = first_parameter(fn) if isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef)) else None
            if me is None or fn.name in IMPLICIT_CLASS_METHODS or any(decorator_name(d) in ("classmethod", "staticmethod") for d in fn.decorator_list):
                continue
            todo = list(fn.body)
            while todo:
                n = todo.pop()
                if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)) and me in parameter_names(n.args):
                    continue  # Its `self` is another object.
                todo.extend(ast.iter_child_nodes(n))
                name, of = None, attribute_set_of(n)
                if isinstance(n, ast.Attribute) and isinstance(n.ctx, ast.Store):
                    # `self.x: int` alone stores nothing.
                    if getattr(parents.get(id(n)), "value", n) is not None:
                        name, of = n.attr, n.value
                elif of is not None and n.func.id == "setattr" and len(n.args) == 3 and isinstance(n.args[1], ast.Constant):
                    name = n.args[1].value
                if name is not None and isinstance(of, ast.Name) and of.id == me:
                    found.append((n.lineno, n.col_offset, name, fn, n))
        stores = {}
        for _, _, name, fn, n in sorted(found, key=lambda each: each[:2]):
            stores.setdefault(name, []).append((fn, n))
        return stores

    def stored_type(self, rel, cls, fn, store, own, scope, types, type_params):
        """The type of what `store` (`stores_on_self`) in method `fn` of
        class `cls` puts in an attribute whose value in the class has the
        kind `own`; unknown when the source does not say."""
        program = self.program
        parents = program.parents(rel)
        me = first_parameter(fn)
        at = parents.get(id(store))
        while isinstance(at, (ast.Tuple, ast.List)):
            at = parents.get(id(at))
        name, value = getattr(store, "attr", None), None
        if isinstance(store, ast.Call):
            name, value = store.args[1].value, store.args[2]
        elif isinstance(at, ast.AnnAssign):
            return types.read(at.annotation, type_params)
        elif isinstance(at, ast.AugAssign):
            value = at.value
        elif isinstance(at, ast.Assign):
            value = next((v for target in at.targets for t, v in paired(target, at.value) if t is store), None)
        if value is None:
            return dict(UNKNOWN)

        def is_own(e):
            return isinstance(e, ast.Attribute) and e.attr == name and isinstance(e.value, ast.Name) and e.value.id == me

        if isinstance(at, ast.AugAssign):
            kind = binary_kind(at.op, own, self.simple_kind(rel, value, is_own, own))
            return {"kind": kind} if kind is not None else dict(UNKNOWN)
        unit = program.units.get((rel, f"{cls.name}.{fn.name}"))
        around = [each for each, _, _ in program.around(rel, value)][-1:]
        if isinstance(value, ast.Name) and unit is not None and unit.node is fn and around == [fn] and not program.names_in(rel, fn)[0].get(value.id):
            for p in unit.fn["params"]:
                if p["name"] == value.id and not is_unknown(p["ty"]):
                    if self.runs_for_a_value(rel, fn, store, value.id):
                        return without_none(p["ty"], {})
                    # `code: int = None` may be None as well.
                    return merge_types([p["ty"], {"kind": "null"}]) if p["default"] == "None" else p["ty"]
        ty = self.infer(value, scope, types)
        kind = self.simple_kind(rel, value, is_own, own) if is_unknown(ty) else None
        return {"kind": kind} if kind is not None else ty

    def runs_for_a_value(self, rel, fn, node, name):
        """Whether `node` in function `fn` runs only where `name` is not
        `None`: inside an `if name is not None:` or an `if name:`."""
        parents = self.program.parents(rel)
        while node is not fn:
            below, node = node, parents[id(node)]
            if not isinstance(node, ast.If) or not any(below is stmt for stmt in node.body):
                continue
            both = isinstance(node.test, ast.BoolOp) and isinstance(node.test.op, ast.And)
            for e in node.test.values if both else [node.test]:
                if isinstance(e, ast.Compare) and len(e.ops) == 1 and isinstance(e.ops[0], ast.IsNot) and ast.unparse(e.comparators[0]) == "None":
                    e = e.left
                if isinstance(e, ast.Name) and e.id == name:
                    return True
        return False

    def settle_own_values(self):
        """The fields of `own_values` once the run has said what it can. One
        that gets something of a type nobody knows has the type of the rest,
        as any field without a hint has that of its first value, and the
        report says so. A class below an exception that says a value again
        (`status_code = None`) has a field of its own only where the one
        above it cannot hold that."""
        program = self.program
        for (rel, name), item in sorted(program.classes.items(), key=lambda entry: len(entry[1]["error_chain"])):
            for field in item["fields"]:
                known = program.class_values.get((rel, name, field["name"]))
                if known is not None and is_unknown(field["ty"]) and known["kind"] != "null":
                    field["ty"] = known
                    program.notes.append(f"{rel}: {name}.{field['name']}: 넣는 값의 타입을 힌트로도 실행 중 관찰로도 다 알 수 없어 클래스 본문의 값({field['initializer']})과 아는 값의 타입으로 둡니다")
                if not field["is_static"] or field.get("mutated"):
                    continue
                above = self.said_above(item, field["name"], of_object=True)
                own = {"kind": "null"} if field["initializer"] == "None" else field["ty"]
                if above is None or not above[1].get("class_value") or is_unknown(above[1]["ty"]) or own["kind"] not in ("null", "int", "float", "string", "boolean"):
                    continue
                if own["kind"] == "null" or not assignable(own, above[1]["ty"]):
                    field.update(is_static=False, class_value=True, ty=merge_types([above[1]["ty"], own]))

    def analyze(self, scopes, modules):
        """Raise sites, mutation facts and calls of every unit."""
        values = self.program.function_values = FunctionValues(self.program, scopes, modules)
        values.analyze(scopes)
        for _, unit in values.named:
            if unit.node is None:
                self.default_factories(scopes[unit.rel], unit)
        for rel, code in self.program.module_code.items():
            ModuleCode(self.program, scopes[rel], rel).run(code)
        self.settle_results()

    def settle_results(self):
        """`find(self.rows, name).finish()` changes `self` when `find` gives
        back an item of its list. Known once every function is read, so a
        fact about such a result is one about what it is a part of now."""
        program = self.program
        results, by_key = program.results, self.every_unit()
        for key, unit in by_key.items():
            if key[0] == "<below>":
                self.gives_as_below(unit)
        given_back = {}
        parts = program.result_parts = [set() for _ in results]
        waiting = {}  # a function or a result -> what is a part of it
        for index, (callee, given) in enumerate(results):
            for of in {callee, *(who[1] for owners in given.values() for who, _ in owners if is_result(who))}:
                waiting.setdefault(of, []).append(index)
        for key, unit in by_key.items():
            for who, _ in unit.returned:
                if is_result(who):
                    waiting.setdefault(who[1], []).append(key)

        def type_of(const):
            return program.consts[const].get("ty") or {}

        def ends(owners):
            """Each owner that is no result, with its depth and whether it is
            known to be one (`Analyzer.perhaps`)."""
            for who, depth in owners:
                if is_result(who):
                    yield from ((end, min(max(inside - who[2], 0) + depth, DEEPEST), sure) for end, inside, sure in parts[who[1]])
                elif isinstance(who, str) or type_of(who).get("kind") not in PLAIN_KINDS:
                    yield who, depth, True

        todo = [*(key for key, unit in by_key.items() if unit.returned), *range(len(results))]
        while todo:
            again = {}
            for each in todo:
                if not isinstance(each, int):
                    before = given_back.setdefault(each, set())
                    now = {(end, depth) for end, depth, _ in ends(by_key[each].returned)}
                else:
                    before = parts[each]
                    callee, given = results[each]
                    if callee is None or callee == HOLDER:
                        now = {(end, depth, False) for end, depth, _ in ends(given[None]) if isinstance(end, str) or not is_plain(type_of(end))}
                    else:
                        now = {
                            (end, depth, sure) for who, depth in given_back.get(callee, ())
                            for end, _, sure in (ends(given.get(who, ())) if isinstance(who, str) else ((who, depth, True),))
                        }
                if not now <= before:
                    before |= now
                    again.update(dict.fromkeys(waiting.get(each, ())))
            todo = list(again)

        def changed(who):
            return dict.fromkeys(end for end, depth, sure in ends(((who, 0),)) if sure and not depth)

        units = [*by_key.values(), *program.module_units]
        for unit in units:
            for who in [who for who in unit.consts_mutated if is_result(who)]:
                unit.consts_mutated.discard(who)
                for end in changed(who):
                    unit.changes(end)
            for who in [who for who in unit.const_calls if is_result(who)]:
                for callee in unit.const_calls.pop(who):
                    for end in changed(who):
                        unit.runs(end, callee)
            unit.arg_uses = [(end, *use) for who, *use in unit.arg_uses for end in changed(who)]
            unit.in_place = [(end, *use) for who, *use in unit.in_place for end in changed(who)]

    def gives_as_below(self, unit):
        """The unit of the methods below a method (`Program.join_overriding`)
        gives back what they give, by the names of its own parameters."""
        program = self.program
        for key in unit.self_calls:
            fn = program.units[key].fn
            if key[0] == "<below>" or fn["returns"].get("kind") not in PLAIN_KINDS:
                params, given = fn["params"], {"self": (("self", 0),)}
                for i, own in enumerate(unit.fn["params"]):
                    for p in params[i:i + 1] or [p for p in params[-1:] if p["rest"]]:
                        given[p["name"]] = given.get(p["name"], ()) + ((own["name"], 0),)
                program.results.append((key, given))
                unit.returned[(("<result>", len(program.results) - 1, 0), 0)] = None

    def default_factories(self, scope, unit):
        """The generated `__init__` of a dataclass calls the default
        factories of its fields: when, and what they change."""
        code = ModuleCode(self.program, scope, unit.rel)
        code.know_module()
        made = code.unit = Unit(unit.rel, unit.qualname, code.unit.node, {"params": []})
        # An alias of the same name (`A = Optional[A]`) takes its place.
        node = self.program.declared[unit.cls]
        for stmt in node.body if isinstance(node, ast.ClassDef) else ():
            value = stmt.value if isinstance(stmt, ast.AnnAssign) else None
            for k in value.keywords if isinstance(value, ast.Call) else ():
                if k.arg == "default_factory":
                    code.visit(ast.copy_location(ast.Call(func=k.value, args=[], keywords=[]), k.value), [])
        unit.timing, unit.later, unit.consts_mutated = made.timing, made.later, made.consts_mutated

    def mark_in_order(self, scopes):
        """Issue #294: a value of a module that depends on when it is
        computed is computed once, at its place among the statements, as
        TypeScript's are (issue #155): it reads or writes outside the
        program (`input()`, `open(p).read()`, a function that prints), it
        reads a value that the program changes, or one computed so, or it
        can raise. Any other gives the same value at every read."""
        program = self.program
        units = program.units
        states = {field["name"] for item in program.classes.values() for field in item.get("fields", []) if field.get("mutated")}
        firsts = {}
        for unit in program.module_units:
            item = program.consts.get((unit.rel, unit.qualname))
            if item is not None and item["literal"] is None:
                firsts[(unit.rel, unit.qualname)] = unit
        # What makes a function timed, a value computed at its place, or a
        # call of a function in a variable timed: who waits for which.
        waiting = {}
        found = []

        def wait(who, timing):
            if timing.timed or not timing.attrs.isdisjoint(states):
                found.append(who)
                return
            for cause in [("value", key) for key in timing.reads] + [("function", key) for key in timing.calls] + [("given", None)] * timing.given:
                waiting.setdefault(cause, []).append(who)

        for key, unit in units.items():
            wait(("function", key), unit.timing)
        for (rel, name), item in program.classes.items():
            # An object is made by the `__init__` of its class, that of the
            # base (by `super()`, or for want of its own) and `__post_init__`.
            made, base = ("function", (rel, f"{name}.__init__")), item["extends"]
            waiting.setdefault(("function", (rel, f"{name}.__post_init__")), []).append(made)
            if base and base.get("kind") == "named":
                waiting.setdefault(("function", (base["file"], f"{base['name']}.__init__")), []).append(made)
        for key, unit in units.items():
            # `self.ask()` in a class runs the `ask` of one derived from it.
            over = program.inherited(program.parent(unit.cls), key[1].rsplit(".", 1)[-1]) if unit.cls else None
            if over is not None:
                waiting.setdefault(("function", key), []).append(("function", over))
        for key, unit in firsts.items():
            wait(("value", key), unit.timing)
            if self.can_raise(unit):
                found.append(("value", key))
        for unit in [*units.values(), *program.module_units]:
            wait(("given", None), unit.later)
            for key in unit.timing.names | unit.later.names:
                waiting.setdefault(("function", key), []).append(("given", None))
        found.extend(("value", key) for key, item in program.consts.items() if item["mutated"] and key not in firsts)
        # A value that changes is one that others wait for; that alone does
        # not say when its first value is computed.
        for key in firsts:
            if program.consts[key]["mutated"]:
                found.extend(waiting.pop(("value", key), []))
        found.extend(("value", key) for key in self.reach_states(firsts, scopes, states))
        done = set()
        while found:
            cause = found.pop()
            if cause in done:
                continue
            done.add(cause)
            found.extend(waiting.pop(cause, []))
            if cause[0] == "value" and cause[1] in firsts:
                program.consts[cause[1]]["in_order"] = True
        typed = []
        for key, unit in firsts.items():
            item = program.consts[key]
            if item.get("in_order") and is_unknown(item["ty"]):
                item["ty"] = self.type_in_order(unit) or item["ty"]
                typed.append(unit)
        self.loosen_globals(typed)

    def reach_states(self, firsts, scopes, states):
        """The first values that may use a value that changes (`states`: the
        attributes of classes that do, `Task.next_id += 1`), or make an
        `io.StringIO`, also where `callee` does not tell what runs: an
        inherited method, `cls()`, a property (review of PR #342). Made at
        every read, `DOG = Dog.make()` took one more number of `IDS` each
        time. A name of a module is followed to what it stands for, and
        `x.take` to every `take` of the program, so this errs toward more. A
        name that only a string holds (`getattr(self, "take")`) is not seen."""
        program = self.program
        # A place is (file, name) for a name of a module and a name alone for
        # what is read from an object, or from a module as if it were one.
        buffer = ("std", "io", "StringIO")
        waiting = {}
        found = [buffer]

        def wait(rel, places, node):
            nodes = list(ast.walk(node))
            own = {n.arg for n in nodes if isinstance(n, ast.arg)} | {n.id for n in nodes if isinstance(n, ast.Name) and not isinstance(n.ctx, ast.Load)}
            for n in nodes:
                causes = []
                if isinstance(n, ast.Name):
                    kind, module, name = scopes[rel].dotted(n)
                    causes = [buffer] if (kind, module, name) == buffer else [(module if kind == "project" else rel, name)]
                elif isinstance(n, ast.Attribute):
                    read = None if isinstance(n.value, ast.Name) and n.value.id in own else scopes[rel].dotted(n)
                    if read is None:
                        causes = [n.attr]
                    elif read[0] == "project" or read == buffer:
                        causes = [read if read == buffer else read[1:]]
                elif isinstance(n, ast.ImportFrom):
                    # Inside a function, where the names are its own.
                    causes = [alias.name for alias in n.names]
                    found.extend(place for place in places if n.module == "io" and "StringIO" in causes)
                for cause in causes:
                    waiting.setdefault(cause, []).extend(places)

        for (rel, qualname), unit in program.units.items():
            head, *rest = qualname.split(".")
            # Python calls `__init__` and the like of a class that is named.
            places = [rest[0]] if rest and not rest[0].startswith("__") else [(rel, head), head]
            if unit.node is not None:
                wait(rel, places, unit.node)
            if not states.isdisjoint(unit.timing.attrs | unit.later.attrs) or any(
                program.consts.get(key, {}).get("mutated") for key in unit.timing.reads | unit.later.reads | unit.consts_mutated
            ):
                found.extend(places)
        for rel, tree in program.trees.items():
            for node in tree.body:
                if isinstance(node, ast.ClassDef):
                    for part in [*node.bases, *(stmt.value for stmt in node.body if isinstance(stmt, (ast.Assign, ast.AnnAssign)) and stmt.value)]:
                        wait(rel, [(rel, node.name), node.name], part)
            # `x.Hound` after `from .animal import Dog as Hound`.
            for name in scopes[rel].project:
                found_name = scopes[rel].lookup(name)
                if found_name and found_name[0] == "project":
                    waiting.setdefault(found_name[1:], []).append(name)
        for (rel, name), unit in firsts.items():
            wait(rel, [(rel, name), name], unit.node.value)
        done = set()
        while found:
            cause = found.pop()
            if cause not in done:
                done.add(cause)
                found.extend(waiting.pop(cause, []))
        return [key for key in firsts if key in done]

    def keep_together(self, modules):
        """The statements between two values that are computed at their
        place are one Rust function. A name that a statement sets inside
        (`while True: rounds = int(input()) ..`) is a local of that
        function: a value that reads it, or that stands between it and a
        statement that reads it, stays a statement (issue #294). One that
        other functions read cannot, and stops the conversion."""
        program = self.program
        used = set()
        for unit in program.units.values():
            used |= unit.timing.reads | unit.later.reads | unit.consts_mutated
        for unit in program.module_units:
            reads = unit.timing.reads | unit.later.reads | unit.consts_mutated
            used |= reads if self.is_main_guard(unit.node) else {key for key in reads if key[0] != unit.rel}
        for module in modules:
            rel = module["file"]
            code = program.module_code[rel]
            for each in module["imports"]:
                used |= {(each["file"], name["name"]) for name in each["names"]}
            # What a class body or a default value reads.
            for node in program.trees[rel].body:
                if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                    used |= {(rel, n.id) for n in run_at_definition(node) if isinstance(n, ast.Name)}
            stay = set()
            for at, name in sorted(self.cut_off(rel, code).items()):
                node, item = code[at]
                key = (rel, item["name"])
                if key in used:
                    program.mark_unsupported(rel, node, f"module value between a name set inside a statement and its use ({name})")
                    continue
                code[at] = (node, None)
                stay.add(id(item))
                module["statements"].append(item["snippet"])
                del program.consts[key]
            module["items"] = [item for item in module["items"] if id(item) not in stay]
            module["statements"].sort(key=lambda s: (s["span"]["line"], s["span"]["column"]))

    def mark_names_inside(self, modules, scopes):
        """A name that a top-level statement sets inside (`for ..: last =
        i`) is a local of the Rust function of the statements. The code of
        a function, a class, the main guard or another module that uses it
        finds nothing there, which stops the conversion (issue #315). A
        hint is no use (`if TYPE_CHECKING: Rows = list[int]`)."""
        program = self.program

        def parts(rel):
            """The code that loading `rel` runs, each with the Rust function
            it is in: the statements, the main guard, or a value's own."""
            for at, (node, item) in enumerate(program.module_code[rel]):
                if item is not None:
                    yield at, node.value
                elif isinstance(node, ast.AnnAssign) and node.value is None:
                    continue  # `last: int` sets nothing.
                elif not isinstance(node, ast.Assign) or not any(isinstance(t, ast.Tuple) for t in node.targets):
                    # Top-level destructuring is marked where it stands.
                    yield "main" if self.is_main_guard(node) else "statements", node

        # (file, name) to the parts that set it, each with its first node.
        inside = {}
        for module in modules:
            rel = module["file"]
            imports = [node for node in program.trees[rel].body if isinstance(node, (ast.Import, ast.ImportFrom))]
            other = {item["name"] for item in module["items"]} | {name for node in imports for name, _ in names_in_order(node)}
            for part, node in parts(rel):
                for name, stored in names_in_order(node):
                    if stored is None:
                        other.add(name)
                    elif stored and program.module_binds(rel, name):
                        inside.setdefault((rel, name), {}).setdefault(part, node)
            for name in other:
                inside.pop((rel, name), None)
        if not inside:
            return
        used = set()
        attributes = {name for _, name in inside}
        for module in modules:
            rel = module["file"]
            used |= {(each["file"], name["name"]) for each in module["imports"] for name in each["names"]}
            own = set()
            for part, node in parts(rel):
                # A value that reads what a statement sets: `keep_together`.
                here = {part} if isinstance(part, str) else {part, "statements"}
                for name, stored in names_in_order(node):
                    if stored:
                        own.add((part, name))
                    elif (part, name) not in own and inside.get((rel, name), {}).keys() - here:
                        used.add((rel, name))
            ran = {id(node) for node, _ in program.module_code[rel]}
            for top in program.trees[rel].body:
                for node in walk_without_hints(top) if id(top) not in ran else ():
                    if isinstance(node, ast.Name) and (rel, node.id) in inside and program.global_at(rel, node, node.id):
                        used.add((rel, node.id))
            for node in walk_without_hints(program.trees[rel]):
                if isinstance(node, ast.Attribute) and node.attr in attributes or (
                        isinstance(node, ast.Name) and node.id in attributes and scopes[rel].stars and program.global_at(rel, node, node.id)):
                    found = scopes[rel].dotted(node)
                    if found and found[0] == "project" and found[1:] in inside:
                        used.add(found[1:])
        # Each statement is read once for all the names it sets first.
        places = {}
        for key in used & inside.keys():
            node = next(iter(inside[key].values()))
            places.setdefault((key[0], id(node)), (node, set()))[1].add(key[1])
        for (rel, _), (node, names) in places.items():
            for each in ast.walk(node):
                name = bound_name(each)
                if name in names and program.global_at(rel, each, name):
                    names.remove(name)
                    program.mark_unsupported(rel, each, f"module name set inside a statement and used by other code ({name})")

    def cut_off(self, rel, code):
        """The places in a module's `code` of the values that must stay
        statements (`keep_together`), with a name that is the reason."""
        consts = self.program.consts
        # Where each name of a statement is set, and the values computed at
        # their place so far that do not stay statements.
        inside = {}
        between = []
        left = {}
        # `try: import tomllib`: no local.
        imported = set()
        for at, (node, item) in enumerate(code):
            if item is None and self.is_main_guard(node):
                continue
            own = set()
            for name, stored in names_in_order(node.value if item is not None else node):
                if stored is None:
                    imported.add(name)
                elif stored:
                    own.add(name)
                elif name in inside and name not in own:
                    if item is not None:
                        left.setdefault(at, name)
                    while between and between[-1] > inside[name]:
                        place = between.pop()
                        left[place] = name
                        inside[code[place][1]["name"]] = place
            if item is None:
                own = {name for name in own - imported if (rel, name) not in consts}
                # After `if ..: n = 5`, `n` may be what an earlier statement
                # set, which must stay in the same function then.
                again = own & inside.keys()
                always = always_set([node], set(), []) if again else set()
                inside.update((name, at) for name in own if name not in again or always is None or name in always)
            elif at in left:
                inside[item["name"]] = at
            elif item.get("in_order"):
                between.append(at)
        return left

    def type_in_order(self, unit):
        """The type of a value computed at its place that has no hint:
        plain numbers and texts (`int(input())`, `input().strip()`), and
        what a project function returns by its hint. It has a place of its
        own to keep it, so the rules can write that."""
        rel, value = unit.rel, unit.node.value
        callee = self.program.units.get(unit.gives)
        if callee is not None and not callee.fn["generator"] and not callee.fn["is_async"]:
            ty = callee.fn["returns"]
            return ty if not is_unknown(ty) and ty.get("kind") not in ("void", "null", "function") else None
        if isinstance(value, ast.Call) and isinstance(value.func, ast.Attribute) and value.func.attr in ("split", "splitlines"):
            return {"kind": "array", "element": {"kind": "string"}} if self.simple_kind(rel, value.func.value, lambda e: False, None) == "string" else None

        def known(node):
            return isinstance(node, ast.Name) and self.program.consts.get((rel, node.id), {}).get("ty", {}).get("kind") in ("int", "float", "string")

        # The numbers and texts of other values (`width * height`).
        kinds = {self.program.consts[(rel, n.id)]["ty"]["kind"] for n in ast.walk(value) if known(n)}
        kind = self.simple_kind(rel, value, known, *kinds) if len(kinds) == 1 else self.simple_kind(rel, value, lambda e: False, None)
        return {"kind": kind} if kind not in (None, "null") else None

    def can_raise(self, unit):
        """Whether computing a module value can end the program. A look-up
        (`TABLE["a"]`) and a division are not counted."""
        units = self.every_unit()
        return unit.timing.raises or any(units[key].raises for key in unit.timing.calls if key in units)

    def settle_in_place(self, aliases, last=False):
        """Issue #292: decides for each `xs += ys` whether it changes the
        value `xs` holds; True when one more does. The types that the hints
        leave open come from the run, so this is asked before and after
        them; what stays open is noted at the `last` time."""
        settled = False
        for unit in [*self.every_unit().values(), *self.program.module_units]:
            left = []
            for who, node, changes in unit.in_place:
                what = changes(aliases)
                if what:
                    unit.changes(who)
                    self.program.function_values.grown.add(node)
                    settled = True
                elif what is None:
                    left.append((who, node, changes))
            unit.in_place = left
            if last and (unit.rel, unit.qualname) not in self.program.function_values.apart:
                for who, node, _ in left:
                    self.program.notes.append(
                        f"{unit.rel}: {unit.qualname or '최상위'}: {node.target.id}의 타입을 몰라 {node.lineno}줄의 대입 연산자가 "
                        f"{'부른 쪽의' if isinstance(who, str) and who != 'self' else '객체나 모듈의'} 값을 바꾸는지 정하지 못합니다"
                    )
        return settled

    def every_unit(self):
        """The units by key, with those of the function types and unnamed
        functions, which `FunctionValues.finish` sets aside."""
        return {**self.program.units, **self.program.function_values.apart}

    def fixpoints(self):
        program = self.program
        units = self.every_unit()

        # The names of the methods that change their object: ("<name>",
        # "finish") is a call of `finish` on an object of unknown class.
        changing = {key[1].rsplit(".", 1)[-1] for key, unit in units.items() if unit.method and unit.method["mutates_this"]}

        def changes_object(callee):
            if callee[0] == "<name>":
                return callee[1] in changing
            return callee in units and units[callee].method and units[callee].method["mutates_this"]

        def callee_changes(callee, index):
            unit = units.get(callee)
            if unit is None:
                return False
            params = unit.fn["params"]
            if isinstance(index, str):  # `fill(rows=self.rows)`
                return any(p["mutated"] for p in params if p["name"] == index)
            if index < len(params):
                return params[index]["mutated"]
            return bool(params) and params[-1]["rest"] and params[-1]["mutated"]

        changed = True
        while changed:
            changed = False
            for unit in units.values():
                method = unit.method
                if method is not None and not method["is_static"] and not method["mutates_this"]:
                    if unit.mutates_self or any(map(changes_object, unit.self_calls)) or any(
                        use[0] == "self" and callee_changes(use[1], use[2]) for use in unit.arg_uses
                    ):
                        method["mutates_this"] = True
                        changing.add(unit.qualname.rsplit(".", 1)[-1])
                        changed = True
                for p in unit.fn["params"]:
                    if p["mutated"]:
                        continue
                    calls = unit.param_calls.get(p["name"], set())
                    if p["name"] in unit.mutated_params or any(map(changes_object, calls)) or any(
                        use[0] == p["name"] and callee_changes(use[1], use[2]) for use in unit.arg_uses
                    ):
                        p["mutated"] = True
                        changed = True
                raises = {}
                for names, reason, handlers in unit.sites:
                    if isinstance(names, tuple):
                        callee = units.get(names)
                        if callee is None:
                            continue
                        for exc in callee.raises:
                            if not caught(program, exc, handlers):
                                raises.setdefault(exc, reason)
                    else:
                        for exc in names:
                            if not caught(program, exc, handlers):
                                raises.setdefault(exc, reason)
                if raises.keys() != unit.raises.keys():
                    unit.raises = raises
                    changed = True
        for unit in units.values():
            unit.fn["throws"] = bool(unit.raises)
            if unit.raises:
                unit.fn["raises"] = sorted(unit.raises)
                unit.fn["throws_because"] = sorted(set(unit.raises.values()), key=lambda r: (int(r.rsplit("line ", 1)[-1].rstrip(")")), r))
        for unit in [*units.values(), *program.module_units]:
            for const in unit.consts_mutated:
                if const in program.consts:
                    program.consts[const]["mutated"] = True
            for const, callees in unit.const_calls.items():
                if const in program.consts and any(map(changes_object, callees)):
                    program.consts[const]["mutated"] = True
            for who, callee, index in unit.arg_uses:
                if isinstance(who, tuple) and who in program.consts and callee_changes(callee, index):
                    program.consts[who]["mutated"] = True


def exception_parent(program, name):
    if name in BUILTIN_EXCEPTIONS:
        return BUILTIN_EXCEPTIONS[name]
    for (rel, cls_name), item in program.classes.items():
        if cls_name == name and item["error_chain"]:
            chain = item["error_chain"]
            return chain[1] if len(chain) > 1 else "Exception"
        if cls_name == name and item["extends"] and item["extends"].get("kind") == "named":
            return item["extends"]["name"]
    return "Exception"


def is_subclass(program, name, parent):
    seen = set()
    while name is not None and name not in seen:
        if name == parent:
            return True
        seen.add(name)
        name = exception_parent(program, name)
    return False


def caught(program, exc, handlers):
    for level in handlers:
        for h in level:
            if h is None or is_subclass(program, exc, h):
                return True
    return False


def says_in_place(node):
    """Whether `+=` changes a value of the type that a hint, or a type name
    of the run, writes: None when it does not say."""
    if isinstance(node, ast.Constant) and isinstance(node.value, str):
        try:
            node = ast.parse(node.value, mode="eval").body
        except (SyntaxError, ValueError):
            return None
    if isinstance(node, ast.BinOp):
        parts = [node.left, node.right]
    elif isinstance(node, ast.Constant):
        return False if node.value is None else None
    else:
        head = node.value if isinstance(node, ast.Subscript) else node
        name = head.attr if isinstance(head, ast.Attribute) else head.id if isinstance(head, ast.Name) else None
        if name not in ("Optional", "Union", "Annotated", "Final", "ClassVar"):
            return True if name in CHANGED_IN_PLACE else False if name in REPLACED_BY_OPERATORS else None
        inner = node.slice if isinstance(node, ast.Subscript) else None
        parts = inner.elts if isinstance(inner, ast.Tuple) else [inner]
        parts = parts[:1] if name == "Annotated" else parts
    said = [says_in_place(part) for part in parts]
    return True if True in said else None if None in said else False


def kind_in_place(ty):
    """`says_in_place` of an IR type."""
    kind = ty.get("kind") if ty is not None else None
    if kind == "other":
        return says_in_place(ast.Constant(ty["text"]))
    if kind == "union":
        said = [kind_in_place(part) for part in ty["types"]]
        return True if True in said else None if None in said else False
    return True if kind in IN_PLACE_KINDS else False if kind in REPLACED_KINDS else None


# The kind of what a built-in function gives, for the right side of `+=`.
BUILTIN_KINDS = {
    "str": "string", "repr": "string", "input": "string", "format": "string", "chr": "string",
    "int": "int", "len": "int", "ord": "int", "float": "float", "bool": "boolean",
    "set": "set", "dict": "map", "range": "array", "zip": "array", "map": "array", "filter": "array",
    "tuple": "tuple", "frozenset": "tuple",
}


def without_none(ty, aliases):
    """A type without the `None` of `X | None`, through project aliases."""
    if ty is None or is_unknown(ty):
        return None
    ty = unalias(ty, aliases)
    if ty.get("kind") == "union":
        parts = [part for part in ty["types"] if part.get("kind") != "null"]
        return unalias(parts[0], aliases) if len(parts) == 1 else ty
    return ty


def step_type(program, ty, what, name):
    """The type one step from a value of type `ty`: a field, `x[i]`, what a
    loop gives, a part of a tuple, what a method or built-in returns."""
    kind = ty.get("kind") if ty is not None else None
    if what == "call" and name in FRESH_METHODS:
        # `split` and `rsplit` of a text, or of bytes.
        return {"kind": "array" if "split" in name else "string"}
    if kind is None:
        return None
    if what == "field":
        seen = set()
        while ty is not None and ty.get("kind") == "named" and (ty.get("file"), ty.get("name")) not in seen:
            seen.add((ty.get("file"), ty.get("name")))
            item = program.classes.get((ty.get("file"), ty.get("name"))) or {}
            for field in item.get("fields", []):
                if field["name"] == name:
                    return field["ty"]
            ty = item.get("extends")
        return None
    pairs = kind in ("map", "default_dict", "counter")
    each = ty.get("key") if pairs else ty.get("element") if "element" in ty else {"kind": "string"} if kind == "string" else None
    value = ty.get("value") if pairs else each
    if what in ("item", "part") or what == "at":
        if kind == "tuple":
            parts = ty["elements"]
            if what == "part":
                return parts[name] if name < len(parts) else None
            return parts[0] if parts and all(part == parts[0] for part in parts) else None
        return value if what == "at" else each
    if what == "enumerate":
        return {"kind": "array", "element": {"kind": "tuple", "elements": [{"kind": "int"}, each or dict(UNKNOWN)]}}
    if what in ("reversed", "sorted", "list", "iter") or what == "call" and name == "keys":
        return {"kind": "array", "element": each or dict(UNKNOWN)}
    if name in ("get", "setdefault", "pop", "popleft"):
        return value
    if name == "values":
        return {"kind": "array", "element": value or dict(UNKNOWN)}
    if name == "items" and pairs:
        return {"kind": "array", "element": {"kind": "tuple", "elements": [each, value]}}
    return ty if name == "copy" else None


# In place of the function in `Program.results`: what a name of a function has
# been given to hold (`Analyzer.holder`).
HOLDER = "<holder>"


def is_result(who):
    """Whether an owner is what a call gave (`Program.results`)."""
    return isinstance(who, tuple) and who[0] == "<result>"


# How many new containers around a value `Analyzer.value` counts.
DEEPEST = 3


def parts_of(owners, steps=1):
    """`Analyzer.value` for a part of a value, `steps` into it."""
    return tuple(dict.fromkeys(
        (who, depth - steps) if depth >= steps
        else ((*who[:2], min(who[2] + steps - depth, DEEPEST)) if is_result(who) else who, 0)
        for who, depth in owners
    ))


def held_in(owners):
    """`Analyzer.value` for a new container that has a value in it."""
    return tuple(dict.fromkeys((who, min(depth + 1, DEEPEST)) for who, depth in owners))


def copy_of(owners, steps=1):
    """`Analyzer.value` for a new container of the parts of a value."""
    return held_in(parts_of(owners, steps))


def item_for(target, owners, name):
    """What of `owners` a name in the target of a `for` takes (`t` of `k, t`),
    None where the name is not there."""
    if isinstance(target, ast.Name):
        return owners if target.id == name else None
    if isinstance(target, ast.Starred):
        return item_for(target.value, owners, name)
    found = [item_for(t, parts_of(owners), name) for t in target.elts] if isinstance(target, (ast.Tuple, ast.List)) else []
    return next((each for each in found if each is not None), None)


def paired(target, value):
    """The (target, value) of each name of `a, b = self.rows, more`; the two
    themselves for any other assignment."""
    shown = (ast.Tuple, ast.List)
    if not isinstance(target, shown) or not isinstance(value, shown) or len(target.elts) != len(value.elts) or (
            any(isinstance(e, ast.Starred) for e in target.elts + value.elts)):
        return [(target, value)]
    return [pair for t, v in zip(target.elts, value.elts) for pair in paired(t, v)]


# What no one can change through the name it is given to.
PLAIN_KINDS = {"string", "int", "float", "boolean", "null", "void", "regexp"}


def is_plain(ty):
    """Whether no one can change a value of the type, or a part of one."""
    inside = [*ty.get("elements", ()), *(ty[k] for k in ("key", "value", "element") if k in ty)]
    return ty.get("kind") in PLAIN_KINDS or bool(inside) and all(map(is_plain, inside))


class Analyzer:
    """One unit's raise sites and mutation facts."""

    def __init__(self, program, scope, unit):
        self.program = program
        self.scope = scope
        self.unit = unit
        self.aliases = {}
        # What the names bound in the branch being read were before it.
        self.bound_before = {}
        # For each `try` around it: the (name, owners) that its parts bound.
        self.tried = []
        # What the calls and comprehensions give (`value`).
        self.calls_read = {}
        # What each name of the function holds (`holder`), and `whatever`.
        self.holders = {}
        self.anything = None
        # How many functions inside this one the walk is in.
        self.nested = 0
        # Where the value of each name bound here comes from (`source`).
        self.sources = {}
        # Those whose value is a new list of the items of another.
        self.slices = set()
        node = unit.node
        self.self_name = None
        # The name of the class in a classmethod.
        self.class_name = None
        if unit.cls is not None and isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            method = unit.method
            static = method is not None and method["is_static"]
            if not static:
                self.self_name = first_parameter(node)
            elif "classmethod" in method.get("decorators", ()):
                self.class_name = first_parameter(node)
        self.params = {p["name"] for p in unit.fn["params"]}
        self.immutable = {
            a.arg for a in node.args.posonlyargs + node.args.args + node.args.kwonlyargs
            if a.annotation is not None and ast.unparse(a.annotation).split("[")[0] in IMMUTABLE_HINTS
        } if not isinstance(node, ast.Lambda) else set()
        self.hints = {a.arg: a.annotation for a in ast.walk(node.args) if isinstance(a, ast.arg) and a.annotation is not None}
        self.locals = self.local_names(node)
        # Those and the names of the functions inside.
        self.own = set(self.locals)
        # The functions made inside, which have what is around them.
        self.made_here = set()
        self.reader_vars = self.reader_names(node)
        # Locals whose project class is known: `x = Cls(...)`, `x: Cls`,
        # and loop variables over a list of a class.
        self.local_classes = {}
        # Locals whose container kind is known from how the function makes
        # them (`c = Counter()`, `d = {}`, `x: dict[str, int] = ...`), so
        # `c[k] += 1` on a Counter is no lookup that raises.
        self.local_types = {}
        # Locals made from a path (`p = Path(x)`, `q = p / "a"`).
        self.path_locals = set()
        # Names bound here to something of their own (a `for` target, a
        # lambda parameter, a comprehension target): never the module's
        # path constants of the same name.
        self.scoped_out = set()
        # The functions and lambdas inside that `unit.later` describes, and
        # the nodes that a call names or is given.
        self.inside = 0
        self.called = set()
        self.passed = set()

    def local_names(self, node):
        """Names the function binds itself (symtable), so a module constant
        is only one when the function does not shadow it. Its block is
        looked up in the module's index (`scope_index`, the same search
        order), not searched for once per function (review of #57). A name
        that only an import inside binds is what `lookup` says."""
        key = ("function", node.lineno, getattr(node, "name", "lambda"))
        found = self.program.scope_index(self.unit.rel).get(key)
        if not found:
            return set()
        return {
            s.get_name() for s in found[0].get_symbols()
            if s.is_local() and not s.is_global() and (s.is_assigned() or not s.is_imported())
        }

    def reader_names(self, node):
        """Parameters annotated with a runtime reader type that raises when
        iterated."""
        out = {}
        if isinstance(node, ast.Lambda):
            return out
        for p in self.unit.fn["params"]:
            ty = p["ty"]
            if ty.get("kind") == "runtime" and ty["name"] in RAISING_ITERATION:
                out[p["name"]] = ty["name"]
        return out

    # ---- names

    def named(self, node):
        """What `scope.dotted` says a name or an attribute of a module is;
        None where its first name is a parameter or a local here."""
        root = node
        while isinstance(root, ast.Attribute):
            root = root.value
        if not isinstance(root, ast.Name) or root.id == self.self_name or root.id in self.params or root.id in self.locals:
            return None
        return self.scope.dotted(node)

    def unit_of(self, found):
        """The unit that a call of the project name `found` (`named`) goes
        to: a function, or the `__init__` of a class."""
        if not found or found[0] not in ("project", "local") or found[2] is None:
            return None
        for name in (found[2], f"{found[2]}.__init__"):
            if (found[1], name) in self.program.units:
                return found[1], name
        return None

    # ---- what values are part of

    def value(self, e):
        """What the value of `e` may be part of, as (who, depth) for each:
        `who` is "self", a parameter name, a module constant as (file, name)
        or what a call gives (`Program.results`); `depth` counts the new
        containers around it, so 0 is the thing itself. Empty for a value of
        its own."""
        while isinstance(e, (ast.Starred, ast.NamedExpr, ast.Await)):
            e = e.value
        if isinstance(e, ast.Name):
            return self.aliases.get(e.id) or self.unbound_value(e.id)
        if isinstance(e, (ast.Attribute, ast.Subscript)):
            if isinstance(e, ast.Attribute):
                found = self.named(e)
                if found and found[0] == "project" and found[1:] in self.program.consts:
                    return ((found[1:], 0),)
            # `rows[:]` is a new list.
            sliced = isinstance(e, ast.Subscript) and isinstance(e.slice, ast.Slice)
            return (copy_of if sliced else parts_of)(self.value(e.value))
        if isinstance(e, ast.Call):
            # The first of `rows.copy().pop()` first: a chain is as long as
            # the program makes it.
            chain = [e]
            while isinstance(chain[-1], ast.Call) and chain[-1] not in self.calls_read:
                func = chain[-1].func
                chain.append(func.value if isinstance(func, ast.Attribute) else None)
            for call in reversed(chain[:-1]):
                self.calls_read[call] = self.given_back(call)
            return self.calls_read[e]
        if isinstance(e, COMPREHENSIONS):
            if e not in self.calls_read:
                self.calls_read[e] = self.made_of(e)
            return self.calls_read[e]
        if isinstance(e, (ast.List, ast.Tuple, ast.Set)):
            return held_in(self.items(e.elts))
        if isinstance(e, ast.Dict):
            return held_in(self.items(v if k is not None else ast.Starred(v) for k, v in zip(e.keys, e.values)))
        if isinstance(e, ast.BinOp) and isinstance(e.op, IN_PLACE_OPERATORS):
            # `(self.rows + more)[0]`: a new list of what is in both. So is
            # `self.rows | more`, or a number.
            added, others = [], []
            while isinstance(e, ast.BinOp) and isinstance(e.op, IN_PLACE_OPERATORS):
                if others or not isinstance(e.op, ast.Add):
                    others.append(e.right)
                else:
                    added.append(e.right)
                e = e.left
            (others or added).append(e)
            return copy_of(self.values(reversed(added))) + self.perhaps(copy_of(self.values(others)))
        if isinstance(e, ast.IfExp):
            one_of = []
            while isinstance(e, ast.IfExp):
                one_of.append(e.body)
                e = e.orelse
            return self.values((*one_of, e))
        if isinstance(e, ast.BoolOp):
            return self.values(e.values)
        return ()

    def values(self, each):
        """`value` for a value that is one of several, or has them all."""
        return tuple(dict.fromkeys(v for e in each for v in self.value(e)))

    def items(self, each):
        """The same for the items of a display or a call: `*rows` stands for
        the items of `rows`."""
        found = {}
        for e in each:
            owners = self.value(e)
            found.update(dict.fromkeys(parts_of(owners) if isinstance(e, ast.Starred) else owners))
        return tuple(found)

    def made_of(self, e):
        """`value` of a comprehension: `[row for row in self.rows if
        row.done]`."""
        made = e.value if isinstance(e, ast.DictComp) else e.elt
        item, found = None, []

        def read():
            nonlocal item
            for gen in e.generators:
                owners = parts_of(self.value(gen.iter))
                taken = item_for(gen.target, owners, made.id) if isinstance(made, ast.Name) else None
                item = item if taken is None else taken
                self.bind(gen.target, owners)
            if item is None:
                found.extend(self.value(made))

        self.branch(read)
        return self.perhaps(held_in(found)) if item is None else held_in(item)

    def given_back(self, node):
        """`value` of a call."""
        if self.is_super(node):
            return (("self", 0),) if self.self_name else ()
        callee = self.callee(node) or self.program.function_values.callee(self, node)
        unit = self.program.units.get(callee)
        if unit is not None and callee[0] != "<type>" and not callee[1].endswith(".__init__"):
            return self.returned_by(callee, node)
        makes = callee is not None and callee[0] != "<type>"  # an `__init__`
        return self.given_by_unknown(self.program.bound_call(self.scope, node) or node, makes)

    def given_by_unknown(self, node, makes):
        """`value` of a call of no function of the project that says what it
        gives back; `makes` when it is known to make an object."""
        func, args = node.func, node.args
        found = self.named(func)
        kind, where, name = found or (None, None, None)
        if found in COPYING_FUNCTIONS:
            given = copy_of(self.items(args), DEEPEST if found in UNPACKING_FUNCTIONS else 1)
            return held_in(given) if found in PAIRING_FUNCTIONS else given
        if found in ITEM_FUNCTIONS:
            return parts_of(self.items(args))
        if found == ("builtin", None, "getattr") and args:
            return self.perhaps(parts_of(self.value(args[0]), DEEPEST) + self.items(args[2:]))
        if found == ("std", "typing", "cast"):
            return self.perhaps(self.items(args[1:]))
        if found in FRESH_FUNCTIONS or kind == "std" and where.split(".")[0] in FRESH_MODULES or (
                kind == "builtin" and hasattr(builtins, name) and found not in GATHERING_FUNCTIONS):
            return ()
        given = [*args, *(k.value if k.arg else ast.Starred(k.value) for k in node.keywords)]
        if found in GATHERING_FUNCTIONS or kind == "std" and (where == "collections" or (name or "")[:1].isupper()):
            return self.perhaps(copy_of(self.items(given), DEEPEST))
        called = func.attr if isinstance(func, ast.Attribute) else func.id if isinstance(func, ast.Name) else ""
        # An object keeps what it is made from: `View(self.rows)`, also one of
        # a class that only its name tells.
        if makes or self.is_own_class(func) or kind in ("local", "project") and found[1:] in self.program.classes:
            return self.perhaps(held_in(self.items(given)))
        if called == "__new__":
            return self.perhaps(held_in(self.items(given[1:])))
        kept = self.perhaps(held_in(self.items(given))) if called[:1].isupper() else ()
        if isinstance(func, ast.Attribute) and kind not in ("std", "local", "project"):
            if called in FRESH_METHODS:
                return ()
            of = self.value(func.value)
            if called in COPYING_METHODS:
                return held_in(copy_of(of)) if called == "items" else copy_of(of)
            if called in BUILTIN_METHOD_NAMES:
                return parts_of(of) + self.perhaps(self.items(args[PASSING_METHODS.get(called, len(args)):]))
            # Nothing says what a method of a class outside the project
            # gives back: `rule = super().process(rule)` may be `rule`.
            if self.is_super(func.value):
                return self.perhaps(parts_of(of + self.items(given), DEEPEST))
            return parts_of(of, DEEPEST) + kept
        inner = self.whatever() if called in self.made_here else ()
        return kept or self.perhaps(parts_of(self.items(given) + inner, DEEPEST))

    def returned_by(self, callee, node):
        """`value` of a call of a project function, or of what a class below
        has in place of the method."""
        units, given = self.program.units, {}
        params = units[callee].fn["params"]
        for place, arg in self.arguments(callee, node):
            if isinstance(place, int):
                rest = place >= len(params) or params[place]["rest"]
                if rest and not (params and params[-1]["rest"]):
                    continue
                place = params[-1 if rest else place]["name"]
            given[place] = given.get(place, ()) + self.value(arg)
        keys = [callee] if units[callee].fn["returns"].get("kind") not in PLAIN_KINDS else []
        below = self.program.below(callee)
        if below in units and isinstance(node.func, ast.Attribute) and not self.is_super(node.func.value) and not self.by_class_name(callee, node.func):
            keys.append(below)
        return tuple((self.result(key, given), 0) for key in keys)

    def result(self, callee, given):
        self.program.results.append((callee, given))
        return "<result>", len(self.program.results) - 1, 0

    def perhaps(self, owners):
        """`value` where nothing says that it is no part of `owners`. That
        counts once the function gives it back: a caller sees no more than
        the call. Here it is a value of its own."""
        return ((self.result(None, {None: owners}), 0),) if owners else ()

    def is_unsure(self, who):
        return is_result(who) and self.program.results[who[1]][0] in (None, HOLDER)

    def is_holder(self, who):
        return is_result(who) and self.program.results[who[1]][0] == HOLDER

    def whatever(self):
        """`perhaps` for anything that the function is given."""
        if self.anything is None:
            names = [*([self.self_name] if self.self_name else ()), *self.params]
            self.anything = self.perhaps(tuple(dict.fromkeys(v for name in names for v in self.unbound_value(name))))
        return self.anything

    def holder(self, name):
        """What the container that a name here stands for has been given to
        hold: `rows.append(row)`, `rows[name] = row`. A `perhaps`."""
        if name not in self.holders:
            self.holders[name] = self.result(HOLDER, {None: {}})
        return self.holders[name]

    def put(self, e, owners):
        """Notes that `owners` are now in what `e` stands for."""
        if not owners:
            return
        holders = [who for who, depth in self.value(e) if not depth and self.is_holder(who)]
        # `groups.setdefault(key, []).append(row)` puts it deeper.
        while not isinstance(e, ast.Name):
            if isinstance(e, ast.Attribute) or isinstance(e, ast.Subscript) and not isinstance(e.slice, ast.Slice):
                owners = held_in(owners)
                e = e.value
            elif isinstance(e, ast.Call) and isinstance(e.func, ast.Attribute):
                owners = held_in(owners) if e.func.attr in ("get", "setdefault") else owners
                e = e.func.value
            else:
                break
        if not holders and isinstance(e, ast.Name) and e.id != self.self_name and (e.id in self.own or e.id in self.params):
            holders = [self.holder(e.id)]
            self.bind(e, ((holders[0], 0),))
        for who in holders:
            self.program.results[who[1]][1][None].update(dict.fromkeys(owners))

    def placed(self, node):
        """Notes what a call puts into a container."""
        root = root_of(node.func)
        # Not of `list = []`, also where a lambda has `list.append(row)`.
        if not isinstance(root, ast.Name) or root.id not in self.own:
            bound = self.program.bound_call(self.scope, node)
            if bound is None and self.program.changes_argument(self.scope, node):
                self.put(node.args[0], held_in(self.items(node.args[1:])))
            node = bound or node
        func, args = node.func, node.args
        if isinstance(func, ast.Attribute) and func.attr in PLACING_METHODS:
            self.put(func.value, held_in(self.items(args[PLACING_METHODS[func.attr]:])))
        elif isinstance(func, ast.Attribute) and func.attr in SPREADING_METHODS:
            self.put(func.value, copy_of(self.values(args), DEEPEST if func.attr == "update" else 1))
            self.put(func.value, held_in(self.items(k.value if k.arg else ast.Starred(k.value) for k in node.keywords)))

    def arguments(self, callee, node):
        """What a call of `callee` runs on ("self") and is given, each with
        the index or the name of its parameter."""
        args = node.args
        if self.by_class_name(callee, node.func) and args and not isinstance(args[0], ast.Starred):
            yield "self", args[0]
            args = args[1:]
        elif isinstance(node.func, ast.Attribute):
            yield "self", node.func.value
        yield from enumerate(args)
        yield from ((k.arg, k.value) for k in node.keywords if k.arg)

    def unbound_value(self, name):
        """`value` of a name that nothing here has bound to a part of
        something else."""
        if name == self.self_name:
            return (("self", 0),)
        if name in self.params:
            return () if name in self.immutable else ((name, 0),)
        const = self.constant(name) if name not in self.locals else None
        return ((const, 0),) if const else ((self.holder(name), 0),) if name in self.own else ()

    def constant(self, name):
        rel = self.unit.rel
        if (rel, name) in self.program.consts:
            return (rel, name)
        found = self.scope.lookup(name)
        if found and found[0] == "project" and found[2] is not None and (found[1], found[2]) in self.program.consts:
            return (found[1], found[2])
        return None

    def stored_global(self, name):
        const = self.constant(name)
        if const:
            self.unit.consts_mutated.add(const)

    def changed(self, owners):
        for who, depth in owners:
            if not depth and not self.is_unsure(who):
                self.unit.changes(who)

    def changed_in_place(self, node):
        """`xs += ys` on a name (issue #292)."""
        name = node.target.id
        owners = [who for who, depth in self.value(node.target) if not depth and not self.is_unsure(who)]
        if not owners or name in self.slices or not isinstance(node.op, IN_PLACE_OPERATORS):
            return
        param = None
        if owners == [name] and name not in self.sources:
            param = next((p for p in self.unit.fn["params"] if p["name"] == name), None)
        hint = self.hints.get(name) if param is not None else None
        held, given = self.source(node.target), self.source(node.value)

        def changes(aliases):
            what = None
            if hint is not None:
                what = says_in_place(hint)
            elif param is not None and param.get("observed"):
                seen = {says_in_place(ast.Constant(each)) for each in param["observed"]}
                what = True if True in seen else None if None in seen else False
            if what is None:
                what = kind_in_place(self.type_at(held, aliases))
            other = self.type_at(given, aliases)
            if isinstance(node.value, ast.Tuple):
                # The types do not tell `tuple[int, ...]` from a list.
                return what if param is not None or what is False else None
            if what is None and not isinstance(node.op, ast.Mult):
                what = kind_in_place(other)
            return what

        self.unit.in_place += [(who, node, changes) for who in owners]

    def is_slice(self, e):
        """`x[1:]`, or a name for one: a new list of the items of `x`."""
        return isinstance(e, ast.Subscript) and isinstance(e.slice, ast.Slice) or isinstance(e, ast.Name) and e.id in self.slices

    def source(self, e):
        """Where the value of `e` comes from: a type or an expression that
        `type_of` knows, and the steps from there. Read by `type_at` when
        all types are in."""
        steps = []
        root = None
        while root is None:
            if isinstance(e, ast.Name):
                known = self.sources.get(e.id)
                if known is None:
                    root = e
                else:
                    return known[0], known[1] + steps[::-1]
            elif isinstance(e, ast.Attribute):
                if isinstance(e.value, ast.Name) and (e.value.id == self.self_name or self.scope.dotted(e)):
                    root = e
                else:
                    steps.append(("field", e.attr))
                    e = e.value
            elif isinstance(e, ast.Subscript):
                if not isinstance(e.slice, ast.Slice):
                    steps.append(("at", None))
                e = e.value
            elif isinstance(e, ast.BinOp):
                e = e.right if isinstance(e.op, ast.Mult) and isinstance(e.left, ast.Constant) else e.left
            elif isinstance(e, ast.IfExp):
                e = e.body
            elif isinstance(e, ast.BoolOp):
                e = e.values[-1]
            elif isinstance(e, ast.Call):
                func = e.func
                callee = self.callee(e)
                if callee is not None or isinstance(func, ast.Name):
                    found = ("project", *callee) if callee is not None else self.scope.dotted(func)
                    if found[0] == "builtin" and found[2] in ("enumerate", "reversed", "sorted", "list", "iter") and e.args:
                        steps.append((found[2], None))
                        e = e.args[0]
                    else:
                        root = found
                elif isinstance(func, ast.Attribute):
                    steps.append(("call", func.attr))
                    e = func.value
                else:
                    root = UNKNOWN
            else:
                made = self.container_made(e)
                if isinstance(e, (ast.Set, ast.SetComp)):
                    made = {"kind": "set", "element": dict(UNKNOWN)}
                elif isinstance(e, ast.JoinedStr):
                    made = {"kind": "string"}
                elif isinstance(e, ast.Tuple):
                    made = {"kind": "tuple", "elements": []}
                elif isinstance(e, ast.Constant):
                    made = {str: {"kind": "string"}, bytes: {"kind": "string"}, type(None): {"kind": "null"}}.get(type(e.value), {"kind": "int"})
                elif isinstance(e, ast.UnaryOp):
                    made = {"kind": "int"}
                root = made or UNKNOWN
        return root, steps[::-1]

    def type_at(self, source, aliases):
        """The IR type at the end of a `source`, None when not known."""
        root, steps = source
        if isinstance(root, tuple):
            unit = self.program.units.get(root[1:]) if root[0] == "project" else None
            if unit is not None:
                ty = unit.fn["returns"] if not root[2].endswith(".__init__") else {"kind": "named"}
            else:
                name = root[2] if root[0] == "builtin" else None
                ty = {"kind": BUILTIN_KINDS[name]} if name in BUILTIN_KINDS else None
        elif isinstance(root, ast.AST):
            ty = self.type_of(root)
            if ty is None and isinstance(root, ast.Attribute):
                found = self.scope.dotted(root)
                const = self.program.consts.get(found[1:]) if found and found[0] == "project" else None
                ty = const.get("ty") if const else None
        else:
            ty = root
        for what, name in steps:
            ty = step_type(self.program, without_none(ty, aliases), what, name)
        return without_none(ty, aliases)

    def changed_at(self, target):
        if isinstance(target, (ast.Attribute, ast.Subscript)):
            self.changed(self.value(target.value))
        elif isinstance(target, (ast.Tuple, ast.List)):
            for t in target.elts:
                self.changed_at(t)

    def bind_source(self, target, source):
        """Where the values that `target` binds come from."""
        if isinstance(target, ast.Name):
            self.keep(target.id)
            self.sources[target.id] = source
            self.slices.discard(target.id)
        elif isinstance(target, (ast.Tuple, ast.List)):
            for i, t in enumerate(target.elts):
                self.bind_source(t, (source[0], source[1] + [("part", i)]))
        elif isinstance(target, ast.Starred):
            self.bind_source(target.value, ({"kind": "array", "element": dict(UNKNOWN)}, []))

    def bind(self, target, owners):
        if not owners:
            return
        if isinstance(target, ast.Name):
            name = target.id
            sure = [(who, depth) for who, depth in owners if not self.is_unsure(who)]
            # The name stands for what another one does (`last = rows`, `row =
            # rows[0]`). Anything else that is not sure is what it holds, and
            # it may still be what it was.
            same = [(who, depth) for who, depth in owners if not depth and self.is_holder(who)]
            rest = [(who, depth) for who, depth in owners if self.is_unsure(who) and (depth or not self.is_holder(who))]
            if rest:
                holder = self.holder(name)
                same.append((holder, 0))
                self.program.results[holder[1]][1][None].update(dict.fromkeys(rest))
            before = () if sure else self.aliases.get(name) or self.unbound_value(name)
            self.keep(name)
            self.aliases[name] = tuple(dict.fromkeys((*sure, *before, *same)))
            for bound in self.tried:
                bound[name, self.aliases[name]] = None
        elif isinstance(target, (ast.Tuple, ast.List)):
            for t in target.elts:
                self.bind(t, parts_of(owners))
        elif isinstance(target, ast.Starred):
            self.bind(target.value, owners)
        elif isinstance(target, ast.Attribute):
            self.put(target.value, held_in(owners))
        elif isinstance(target, ast.Subscript):
            self.put(target.value, (copy_of if isinstance(target.slice, ast.Slice) else held_in)(owners))

    def bind_value(self, target, value, source=None):
        """`target = value`, `source` when a hint says what it is."""
        read = [(t, self.value(v), source or self.source(v)) for t, v in paired(target, value)]
        for t, owners, source in read:
            self.bind(t, owners)
            self.bind_source(t, source)
        if isinstance(target, ast.Name) and isinstance(value, ast.Lambda):
            self.made_here.add(target.id)

    # ---- branches

    def state(self, name):
        return self.aliases.get(name), name in self.slices

    def set_state(self, name, state):
        owners, sliced = state
        if owners is None:
            self.aliases.pop(name, None)
        else:
            self.aliases[name] = owners
        (self.slices.add if sliced else self.slices.discard)(name)

    def keep(self, name):
        """Called before `name` is bound (`branch`)."""
        if name not in self.bound_before:
            self.bound_before[name] = self.state(name)

    def branch(self, read):
        """Reads code that may not run and takes back what it binds: name ->
        what the code leaves it."""
        outer, self.bound_before = self.bound_before, {}
        read()
        left = {name: self.state(name) for name in self.bound_before}
        for name, state in self.bound_before.items():
            self.set_state(name, state)
        self.bound_before = outer
        return left

    def join(self, branches):
        """Goes on after code of which one of `branches` ran: `if n: rows =
        list(rows)` leaves `rows` the caller's list or a copy of it."""
        found = {}
        for left in branches:
            for name, state in left.items():
                found.setdefault(name, []).append(state)
        for name, states in found.items():
            self.keep(name)
            if len(states) < len(branches):
                states.append(self.state(name))
            owners = dict.fromkeys(v for of, _ in states for v in of or self.unbound_value(name))
            self.set_state(name, (tuple(owners), all(sliced for _, sliced in states)))

    def visit_branches(self, node, handlers, caught_here):
        """A statement with parts that may not run: `if`, a loop, `match`,
        `try`. One that ends in a `return` or `raise` leaves nothing."""
        def read(nodes, inside=handlers, caught=caught_here):
            for each in nodes:
                self.visit(each, inside, caught)

        def leaves(body):
            return bool(body) and isinstance(body[-1], (ast.Return, ast.Raise))

        ends = []

        def part(body, *before):
            left = self.branch(lambda: (read(before), read(body)))
            if not leaves(body):
                ends.append(left)

        if isinstance(node, (ast.Try, ast.TryStar)):
            names = [self.handler_names(h) for h in node.handlers]
            caught_by_try = [name for each in names for name in each]
            bound = {}

            def anywhere():
                """What each name was in some part so far, also in one that
                ended in a `return` or `raise`."""
                return [{name: (owners, True)} for name, owners in bound]

            self.tried.append(bound)
            body = self.branch(lambda: read(node.body, handlers + [caught_by_try]))
            raised = [{}, body, *anywhere()]
            for h, caught_names in zip(node.handlers, names):
                left = self.branch(lambda: (self.join(raised), read(h.body, handlers, caught_names)))
                if not leaves(h.body):
                    ends.append(left)
            if not leaves(node.body):
                ends.append(self.branch(lambda: (self.join([body]), read(node.orelse))))
            self.tried.pop()
            self.join(ends)
            if node.finalbody:
                # What comes after it does not come after a `return`.
                after = []
                self.branch(lambda: (self.join([{}, *anywhere()]), after.append(self.branch(lambda: read(node.finalbody)))))
                self.join(after)
            return
        if isinstance(node, ast.Match):
            read([node.subject])
            # What a pattern binds is a part of the subject.
            matched = self.perhaps(parts_of(self.value(node.subject), DEEPEST))
            for each in [n for case in node.cases for n in ast.walk(case.pattern)]:
                name = getattr(each, "name", None) or getattr(each, "rest", None)
                if name:
                    self.bind(ast.Name(id=name), matched)
            for case in node.cases:
                part(case.body, *filter(None, (case.pattern, case.guard)))
            ends.append({})
        elif isinstance(node, ast.If):
            read([node.test])
            part(node.body)
            # A loop: there are as many `elif` as the program has. The test
            # of one may not run, and may bind a name (`:=`).
            while len(node.orelse) == 1 and isinstance(node.orelse[0], ast.If):
                node = node.orelse[0]
                self.join([{}, self.branch(lambda test=node.test: read([test]))])
                part(node.body)
            part(node.orelse)
        else:
            read([node.test] if isinstance(node, ast.While) else [node.target, node.iter])
            ends.append({})
            part(node.body)
        self.join(ends)
        if not isinstance(node, (ast.If, ast.Match)):
            read(node.orelse)

    # ---- calls

    def is_own_class(self, e):
        """Whether `e` is the class of the object that the method runs on:
        `cls` in a classmethod, `type(self)`, `self.__class__`."""
        if isinstance(e, ast.Name):
            return e.id == self.class_name
        if self.self_name is None or not objects_class(e):
            return False
        of = e.args[0] if isinstance(e, ast.Call) else e.value
        return isinstance(of, ast.Name) and of.id == self.self_name

    def is_super(self, e):
        """`super()`: the object that the method runs on, as its parent."""
        return isinstance(e, ast.Call) and self.unit.cls is not None and self.scope.dotted(e.func) == ("builtin", None, "super")

    def callee(self, call):
        """The unit key a call goes to, when it is a project function,
        class or method this analysis can name."""
        func = call.func
        rel = self.unit.rel
        if self.is_own_class(func):
            return self.program.inherited(self.unit.cls, "__init__")
        if isinstance(func, ast.Name):
            if func.id in self.locals and all(is_result(who) for who, _ in self.aliases.get(func.id) or ()):
                return None
            found = self.scope.lookup(func.id)
            if found and found[0] == "local":
                return (rel, f"{func.id}.__init__")
            if found and found[0] == "project" and found[2] is not None:
                return self.unit_of(found)
            return (rel, func.id) if (rel, func.id) in self.program.units else None
        if isinstance(func, ast.Attribute):
            if isinstance(func.value, ast.Name) and func.value.id == self.self_name and self.unit.cls or self.is_own_class(func.value):
                return self.program.inherited(self.unit.cls, func.attr)
            if self.is_super(func.value):
                return self.program.inherited(self.program.parent(self.unit.cls), func.attr)
            key = self.unit_of(self.named(func))
            if key is None:
                found = self.named(func.value)
                if found and found[0] in ("local", "project") and found[2] is not None:
                    key = self.program.inherited(found[1:], func.attr)
            if key is None:
                cls = self.class_of(func.value)
                key = self.program.inherited(cls, func.attr) if cls else None
            return key
        return None

    def class_of(self, e):
        """The project class of a receiver: a parameter by its hint, a
        local made from a class or annotated with one, or `self.attr` by
        the field's type."""
        return self.class_in(self.type_of(e))

    def class_in(self, ty):
        """The project class of a type, also of one `| None`."""
        if ty is not None and ty.get("kind") == "union":
            named = [t for t in ty["types"] if t.get("kind") == "named"]
            ty = named[0] if len(named) == 1 else ty
        if ty is not None and ty.get("kind") == "named" and (ty.get("file"), ty.get("name")) in self.program.classes:
            return (ty["file"], ty["name"])
        return None

    def type_of(self, e):
        """The IR type of a name or `self.attr` when this analysis knows
        it, else None."""
        if isinstance(e, ast.Name):
            if e.id in self.local_classes:
                file, name = self.local_classes[e.id]
                return {"kind": "named", "name": name, "file": file, "args": []}
            if e.id in self.local_types:
                return self.local_types[e.id]
            for p in self.unit.fn["params"]:
                if p["name"] == e.id:
                    return None if is_unknown(p["ty"]) else p["ty"]
            if e.id not in self.locals:
                const = self.constant(e.id)
                if const:
                    return self.program.consts[const].get("ty")
            return None
        if isinstance(e, ast.Attribute) and isinstance(e.value, ast.Name):
            if e.value.id == self.self_name and self.unit.cls:
                cls = self.program.classes.get(self.unit.cls)
                for f in (cls or {}).get("fields", []):
                    if f["name"] == e.attr:
                        return None if is_unknown(f["ty"]) else f["ty"]
            found = self.scope.dotted(e)
            if found and found[0] == "std" and (found[1], found[2]) == ("sys", "argv"):
                return {"kind": "array", "element": {"kind": "string"}}
        return None

    def is_path(self, e):
        """Whether `e` is known to be a `pathlib.Path`: by its type, a call
        of `Path(...)`, `path / "x"`, or a local made from one. A name a
        lambda, a comprehension or a `for`/`with` target binds again is what it was
        bound to there, whatever its annotation says (issue #31: `out: Path`
        with `[out.replace(...) for out in names]`)."""
        if isinstance(e, ast.Name) and e.id in self.scoped_out:
            return e.id in self.path_locals
        ty = self.type_of(e)
        if ty is not None and not is_unknown(ty):
            return ty.get("kind") == "runtime" and ty.get("name") == "pathlib.Path"
        if isinstance(e, ast.Call):
            found = self.scope.dotted(e.func)
            return bool(found) and found[0] == "std" and found[1] == "pathlib"
        if isinstance(e, ast.BinOp) and isinstance(e.op, ast.Div):
            return self.is_path(e.left)
        if isinstance(e, ast.Name):
            if e.id in self.locals or e.id in self.params or e.id in self.scoped_out:
                return e.id in self.path_locals
            return e.id in self.program.path_constants.get(self.unit.rel, ())
        return False

    def forget_paths(self, target):
        """A `for`, `with` or tuple target binds its names to something
        else: they are no longer known paths."""
        for n in ast.walk(target):
            if isinstance(n, ast.Name):
                self.path_locals.discard(n.id)
                self.scoped_out.add(n.id)

    def visit_scope(self, node, handlers, caught_here):
        """A lambda, a comprehension or a nested function: its parameters
        and targets are its own names (issue #29), not the paths of the
        code around it (`[p.replace("-", "_") for p in names]` with a path
        `p` outside). What it binds is forgotten after it."""
        saved = (set(self.path_locals), set(self.scoped_out))
        if isinstance(node, COMPREHENSIONS):
            for gen in node.generators:
                self.visit(gen, handlers, caught_here)
            for part in (node.key, node.value) if isinstance(node, ast.DictComp) else (node.elt,):
                self.visit(part, handlers, caught_here)
        else:
            names = parameter_names(node.args)
            self.path_locals.difference_update(names)
            self.scoped_out.update(names)
            self.own |= self.local_names(node)
            # What it is given may be anything that this function is given.
            outer = {name: self.state(name) for name in names}
            for name in names:
                self.keep(name)
                self.aliases[name] = (self.aliases.get(name) or self.unbound_value(name)) + self.whatever()
            later = id(node) not in self.called | self.passed
            self.inside += later
            self.nested += 1
            for child in node.body if isinstance(node.body, list) else [node.body]:
                self.visit(child, handlers)
            self.nested -= 1
            self.inside -= later
            for name, state in outer.items():
                self.set_state(name, state)
            if not isinstance(node, ast.Lambda):
                self.made_here.add(node.name)
        self.path_locals, self.scoped_out = saved

    @property
    def timing(self):
        return self.unit.later if self.inside else self.unit.timing

    def names_value(self, node):
        """A name or attribute that is read: what it says about the time
        (`Timing`)."""
        timing = self.timing
        found = self.scope.dotted(node)
        if found == ("std", "sys", "stdin"):
            timing.timed = True
        if isinstance(node, ast.Attribute):
            timing.attrs.add(node.attr)
            const = found[1:] if found and found[0] == "project" else None
        else:
            const = None if node.id in self.locals or node.id in self.params else self.constant(node.id)
        if const in self.program.consts:
            timing.reads.add(const)
        if id(node) in self.called:
            return
        # A function as a value: a call that is given it may run it.
        callee = self.callee(ast.Call(func=node, args=[], keywords=[]))
        if callee is not None:
            (timing.calls if id(node) in self.passed else timing.names).add(callee)
        elif self.is_timed_builtin(node, found):
            (timing if id(node) in self.passed else self.unit.later).timed = True

    def is_timed_builtin(self, node, found):
        return (isinstance(node, ast.Name) and found == ("builtin", None, node.id) and node.id in TIMED_BUILTINS
                and self.program.builtin_at(self.scope.rel, node, node.id))

    def fails_by_argument(self, node, raised):
        """Whether what a standard call is given decides if it raises: not
        in `math.sqrt(2)`. An empty `next(..)` is left out like a look-up."""
        raised = raised or isinstance(node.func, ast.Attribute) and RAISING_METHODS.get(node.func.attr)
        if not raised or raised == ["StopIteration"]:
            return False
        read = [self.scope.dotted(n) for n in ast.walk(node) if isinstance(n, ast.Name) and n is not node.func]
        return any(found[0] != "std" or found[1] in ("sys", "os") for found in read)

    def note_time(self, node):
        """What a call that goes to no project function this analysis can
        name says about the time."""
        timing = self.timing
        func = node.func
        found = self.scope.dotted(func)
        if found and found[0] == "project" and found[1:] in self.program.classes:
            # `module.Class()`, or a class without an `__init__` of its own.
            timing.calls.add((found[1], f"{found[2]}.__init__"))
        if found and found[0] == "std":
            module, name = found[1:]
            if module in UNTIMED_VALUES:
                timing.timed = timing.timed or name in MUTATING_METHODS
            elif found[1:] not in UNTIMED_FUNCTIONS and (
                    name in TIMED_NAMES or module != "os.path" and module.split(".")[0] not in UNTIMED_MODULES):
                timing.timed = True
        elif isinstance(func, ast.Name):
            if self.is_timed_builtin(func, found):
                # The first item of a sequence made in the call itself.
                first = node.args[0] if func.id == "next" and node.args else None
                fresh = isinstance(first, ast.GeneratorExp) or isinstance(first, ast.Call) and (
                    self.scope.dotted(first.func) or ("",))[0] == "builtin"
                timing.timed = timing.timed or not fresh
            elif found[0] != "builtin" or func.id in self.locals or func.id in self.params or not hasattr(builtins, func.id):
                timing.given = timing.given or found[1:] not in self.program.classes
        elif isinstance(func, ast.Attribute):
            if func.attr in TIMED_NAMES and self.class_of(func.value) is None:
                timing.timed = True
            elif func.attr in self.program.field_names():
                timing.given = True
        elif not isinstance(func, ast.Lambda):
            timing.given = True

    def file_operation(self, node, func):
        """Marks a call that changes files in a way no runtime function
        does (`p.unlink()`, `os.remove(p)`, `shutil.rmtree(d)`)."""
        what = file_operation_outside_v1(node, self.scope, self.is_path)
        if what is not None:
            self.program.mark_unsupported(self.unit.rel, node, f"{FILE_OPERATION_OUTSIDE_V1} ({what})")
        self.program.check_regex(self.unit.rel, node, self.scope)

    def note_local(self, target, value, annotation=None):
        """Records the class of a local from `x = Cls(...)` or `x: Cls`,
        and runtime readers made in the function (`r = csv.reader(f)`). A
        tuple or list target forgets the paths it binds."""
        if not isinstance(target, ast.Name):
            self.forget_paths(target)
            return
        self.local_types.pop(target.id, None)
        if value is not None and self.is_path(value):
            self.path_locals.add(target.id)
        else:
            self.path_locals.discard(target.id)
        if annotation is not None:
            ty = TypeReader(self.program, self.scope).read(annotation)
            # `p: Path` is a path whatever its value is (issue #35): a name
            # bound again later answers by `path_locals`.
            if is_path_type(ty):
                self.path_locals.add(target.id)
            if ty.get("kind") == "named" and (ty.get("file"), ty.get("name")) in self.program.classes:
                self.local_classes[target.id] = (ty["file"], ty["name"])
                return
            if not is_unknown(ty):
                self.local_classes.pop(target.id, None)
                self.local_types[target.id] = ty
                return
        made = self.container_made(value)
        if made is not None:
            self.local_classes.pop(target.id, None)
            self.local_types[target.id] = made
            return
        if isinstance(value, ast.Call):
            callee = self.callee(value)
            if callee is not None and callee[1].endswith(".__init__"):
                self.local_classes[target.id] = (callee[0], callee[1].removesuffix(".__init__"))
                return
            returned = self.returned_class(callee)
            if returned is not None:
                self.local_classes[target.id] = returned
                return
            found = self.scope.dotted(value.func)
            if found and found[0] == "std" and found[1] == "csv" and f"csv.{found[2]}" in RAISING_ITERATION:
                self.reader_vars[target.id] = f"csv.{found[2]}"
                return
        self.local_classes.pop(target.id, None)

    def container_made(self, value):
        """The container kind a value makes: `Counter(...)`,
        `defaultdict(...)`, `{}`, `dict(...)` or a dict comprehension, `[]`,
        `list(...)` or a list comprehension; None for anything else."""
        unknown = dict(UNKNOWN)
        if isinstance(value, (ast.Dict, ast.DictComp)):
            return {"kind": "map", "key": unknown, "value": dict(UNKNOWN)}
        if isinstance(value, (ast.List, ast.ListComp)):
            return {"kind": "array", "element": unknown}
        if not isinstance(value, ast.Call):
            return None
        found = self.scope.dotted(value.func)
        if found == ("std", "collections", "Counter"):
            return {"kind": "counter", "key": unknown, "value": {"kind": "int"}}
        if found == ("std", "collections", "defaultdict"):
            return {"kind": "default_dict", "key": unknown, "value": dict(UNKNOWN)}
        if found in (("builtin", None, "dict"), ("std", "collections", "OrderedDict")):
            return {"kind": "map", "key": unknown, "value": dict(UNKNOWN)}
        if found == ("builtin", None, "list"):
            return {"kind": "array", "element": unknown}
        return None

    def returned_class(self, callee):
        """The project class a project function or method returns, by its
        return hint (`-> Store`, `-> "Config"`, `-> Store | None`), for
        `store = open_store(p)` and `cfg = Config.load(p)`."""
        unit = self.program.units.get(callee) if callee is not None else None
        if unit is None or unit.fn is None:
            return None
        return self.class_in(unit.fn.get("returns"))

    def methods_named(self, attr):
        """Project methods called `attr`, for a receiver of unknown class."""
        if attr.startswith("__") or attr in BUILTIN_METHOD_NAMES:
            return []
        return self.program.methods_by_name().get(attr, [])

    def std_call(self, call):
        func = call.func
        found = self.scope.dotted(func)
        if found and found[0] == "builtin":
            raised = RAISING_CALLS.get((None, found[2]))
            if not raised or self.program.constant_number(self.scope.rel, call, found) is not None:
                return None
            # What a parameter holds is not known: `def ask(input=input)` is
            # given the built-in.
            given = any(
                found[2] in parameter_names(each.args)
                for each, _, _ in self.program.around(self.scope.rel, func) if hasattr(each, "args")
            )
            return raised if given or self.program.builtin_at(self.scope.rel, func, found[2]) else None
        if found and found[0] == "std":
            if found[1:] == ("time", "sleep") and self.program.not_negative(self.scope.rel, call):
                return None
            if found[1] in ("datetime", "datetime.date") and found[1:] in RAISING_CALLS and makes_date(call, found[2]):
                return None
            caught = RAISING_IF_CAUGHT.get((found[1], found[2]), set()) & self.program.caught_names()
            return RAISING_CALLS.get((found[1], found[2])) or sorted(caught)
        return None

    def function_given(self, call):
        """The call of the function that `call` is given and calls itself
        (`map(int, words)`, `sorted(rows, key=rank)`, `re.sub(p, shout,
        text)`), whose errors come out of `call`; None when it is given
        none by name. A lambda is read where it stands. It gets arguments
        that nobody knows: `int()` without any is a 0 that never fails."""
        found = self.scope.dotted(call.func)
        if found and found[0] in ("std", "builtin"):
            place = CALLERS.get((found[1], found[2]))
        else:
            place = CALLER_METHODS.get(call.func.attr) if isinstance(call.func, ast.Attribute) else None
        if place is None:
            return None
        position, keyword = place
        given = [k.value for k in call.keywords if k.arg == keyword and keyword]
        if position is not None and position < len(call.args):
            given.append(call.args[position])
        while given and isinstance(given[0], ast.Call) and given[0].args and self.scope.dotted(given[0].func) == ("std", "functools", "partial"):
            given[0] = given[0].args[0]  # `map(partial(rank), words)`
        if not given or not isinstance(given[0], (ast.Name, ast.Attribute)):
            return None
        unknown = ast.Starred(value=given[0], ctx=ast.Load())
        return ast.copy_location(ast.Call(func=given[0], args=[unknown], keywords=[]), given[0])

    def exception_name(self, node):
        """The class a `raise X(...)` or `except X` names."""
        if isinstance(node, ast.Call):
            node = node.func
        found = self.scope.dotted(node)
        if found is None:
            return ast.unparse(node)
        kind, where, name = found
        if kind == "std" and (where, name) in MODULE_EXCEPTIONS:
            return MODULE_EXCEPTIONS[(where, name)]
        if kind == "builtin":
            return EXCEPTION_ALIASES.get(name, name)
        return name

    # ---- the walk

    def run(self):
        node = self.unit.node
        body = node.body if not isinstance(node, ast.Lambda) else [node.body]
        for stmt in body:
            self.visit(stmt, [])

    def visit(self, node, handlers, caught_here=None):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            # A nested function's raises count where it is called; walk it
            # for mutations of what it closes over.
            self.visit_scope(node, handlers, None)
            return
        if isinstance(node, ast.ClassDef):
            for child in node.body:
                self.visit(child, handlers)
            return
        if isinstance(node, COMPREHENSIONS):
            self.visit_scope(node, handlers, caught_here)
            return
        if isinstance(node, (ast.Try, ast.TryStar)):
            self.visit_branches(node, handlers, caught_here)
            return
        line = getattr(node, "lineno", 0)
        if isinstance(node, ast.Call):
            self.called.add(id(node.func))
            self.passed.update(id(a) for a in [*node.args, *(k.value for k in node.keywords)])
        elif isinstance(node, ast.Attribute):
            # The class of `Shop.count` is no function that is handed on.
            self.called.add(id(node.value))
        if isinstance(node, (ast.Name, ast.Attribute)) and isinstance(node.ctx, ast.Load):
            self.names_value(node)
            if isinstance(node, ast.Attribute) and node.attr in (*PLACING_METHODS, *SPREADING_METHODS) and id(node) not in self.called:
                # `self.visit(rows.append)`
                self.put(node.value, held_in(self.whatever()))
            made = node
            while isinstance(made, ast.Subscript) or made is node and isinstance(node, ast.Attribute):
                made = made.value
            if isinstance(made, ast.Call) and id(node) not in self.called:
                self.value(made)  # for `is_bound` of `store.first().finish`
        elif isinstance(node, ast.Attribute):
            self.timing.attrs.add(node.attr)
        if isinstance(node, ast.Raise):
            if node.exc is None:
                for name in caught_here or ["Exception"]:
                    self.unit.sites.append(([name or "Exception"], f"raise {name or 'Exception'} again (line {line})", handlers))
            else:
                name = self.exception_name(node.exc)
                if isinstance(node.exc, ast.Name) and node.exc.id in self.aliases_exc:
                    name = self.aliases_exc[node.exc.id]
                self.unit.sites.append(([name], f"raise {name} (line {line})", handlers))
        if isinstance(node, (ast.Assign, ast.AnnAssign, ast.AugAssign)):
            targets = node.targets if isinstance(node, ast.Assign) else [node.target]
            for t in targets:
                self.changed_at(t)
                if isinstance(node, ast.AugAssign) and isinstance(t, ast.Name):
                    self.changed_in_place(node)
                if isinstance(node, ast.AugAssign) and isinstance(node.op, IN_PLACE_OPERATORS):
                    self.put(t, copy_of(self.value(node.value)))
                if isinstance(node, (ast.Assign, ast.AnnAssign)) and node.value is not None:
                    source = None
                    if isinstance(node, ast.AnnAssign) and says_in_place(node.annotation) is not None:
                        source = ({"kind": "array" if says_in_place(node.annotation) else "tuple"}, [])
                    self.bind_value(t, node.value, source)
                    if isinstance(t, ast.Name) and self.is_slice(node.value):
                        self.slices.add(t.id)
                if isinstance(node, (ast.Assign, ast.AnnAssign)):
                    self.note_local(t, node.value, node.annotation if isinstance(node, ast.AnnAssign) else None)
                if isinstance(t, ast.Name) and t.id not in self.locals:
                    self.stored_global(t.id)
        if isinstance(node, ast.Delete):
            for t in node.targets:
                self.changed_at(t)
        if isinstance(node, (ast.For, ast.comprehension)):
            root, steps = self.source(node.iter)
            self.bind(node.target, parts_of(self.value(node.iter)))
            self.bind_source(node.target, (root, steps + [("item", None)]))
            # Asked before the target is forgotten (`for d in d.iterdir()`),
            # and a list of paths gives paths (`for log in olds` with
            # `olds: list[Path]`, issue #35).
            # Also inside `sorted(...)` and the like, and the item name of
            # `enumerate(...)` (issue #37).
            over = self.type_of(node.iter)

            def over_paths(e):
                inner = self.type_of(unwrap_iterable(e))
                return iterates_paths(e, self.is_path) or (
                    inner is not None and inner.get("kind") in ("array", "set") and is_path_type(inner["element"])
                )

            found = path_targets(node.target, node.iter, over_paths)
            self.forget_paths(node.target)
            self.path_locals.update(found)
            if isinstance(node.target, ast.Name) and over is not None and over.get("kind") == "array":
                element = over["element"]
                if element.get("kind") == "named" and (element.get("file"), element.get("name")) in self.program.classes:
                    self.local_classes[node.target.id] = (element["file"], element["name"])
            if isinstance(node.iter, ast.Name) and node.iter.id in self.reader_vars:
                kind = self.reader_vars[node.iter.id]
                self.unit.sites.append((RAISING_ITERATION[kind], f"reading {kind} raises {', '.join(RAISING_ITERATION[kind])} (line {getattr(node, 'lineno', line)})", handlers))
        if isinstance(node, ast.withitem) and node.optional_vars is not None:
            self.bind(node.optional_vars, parts_of(self.value(node.context_expr)))
            self.bind_source(node.optional_vars, (UNKNOWN, []))
            self.forget_paths(node.optional_vars)
        if isinstance(node, (ast.Return, ast.Yield, ast.YieldFrom)) and node.value is not None and not self.nested:
            owners = self.value(node.value)
            owners = held_in(owners) if isinstance(node, ast.Yield) else copy_of(owners) if isinstance(node, ast.YieldFrom) else owners
            self.unit.returned.update(dict.fromkeys(owners))
        if isinstance(node, ast.NamedExpr):
            self.bind(node.target, self.value(node.value))
            self.bind_source(node.target, self.source(node.value))
            self.note_local(node.target, node.value)
        if isinstance(node, ast.Call):
            self.call(node, handlers, line)
            self.placed(node)
        if isinstance(node, ast.Subscript) and not isinstance(node.ctx, ast.Store) and not isinstance(node.slice, ast.Slice):
            raised = self.lookup_errors(node.value)
            if raised:
                self.unit.sites.append((raised, f"{ast.unparse(node)} raises {', '.join(raised)} (line {line})", handlers))
        # `d[k] += n` reads `d[k]` first.
        if isinstance(node, ast.AugAssign) and isinstance(node.target, ast.Subscript) and not isinstance(node.target.slice, ast.Slice):
            raised = self.lookup_errors(node.target.value)
            if raised:
                self.unit.sites.append((raised, f"{ast.unparse(node)} reads {ast.unparse(node.target)} and raises {', '.join(raised)} (line {line})", handlers))
        division = isinstance(node, ast.BinOp) and isinstance(node.op, (ast.Div, ast.FloorDiv, ast.Mod)) and not self.is_text(node.left) and not nonzero_number(node.right)
        division = division or isinstance(node, ast.AugAssign) and isinstance(node.op, (ast.Div, ast.FloorDiv, ast.Mod)) and not nonzero_number(node.value)
        if division:
            raised = sorted(DIVISION_ERRORS & self.program.caught_names())
            if raised:
                self.unit.sites.append((raised, f"division raises ZeroDivisionError (line {line})", handlers))
        if isinstance(node, ast.Lambda):
            self.visit_scope(node, handlers, None)
            return
        if isinstance(node, ast.AnnAssign):
            # The annotation is a type, not code that runs.
            for child in (node.target, node.value):
                if child is not None:
                    self.visit(child, handlers, caught_here)
            return
        if isinstance(node, (ast.If, ast.For, ast.AsyncFor, ast.While, ast.Match)):
            self.visit_branches(node, handlers, caught_here)
            return
        for child in ast.iter_child_nodes(node):
            self.visit(child, handlers, caught_here)

    def is_text(self, e):
        """`"%d" % n` formats, it does not divide."""
        return isinstance(e, (ast.Constant, ast.JoinedStr)) and isinstance(getattr(e, "value", ""), str)

    def lookup_errors(self, receiver):
        """What `receiver[i]` can raise and some handler in the program
        names: `KeyError` for a dict, `IndexError` for a list, tuple or
        str, either one when the type is unknown; nothing for a Counter
        or a defaultdict."""
        caught = self.program.caught_names() & LOOKUP_ERRORS
        if not caught:
            return []
        ty = self.type_of(receiver)
        kind = ty.get("kind") if ty else None
        if kind in ("counter", "default_dict"):
            return []
        if kind == "map":
            return sorted(caught & {"KeyError"})
        if kind in ("array", "tuple", "string"):
            return sorted(caught & {"IndexError"})
        return sorted(caught)

    def item_errors(self, call):
        """What `xs.remove(x)`, `xs.index(x)` and `xs.pop()` of a list, set,
        dict or str can raise (issue #253). The first two always count: a
        body without a `Result` would leave the missing value out without a
        word. `pop` counts as `receiver[i]` does (`lookup_errors`)."""
        call = self.program.bound_call(self.scope, call) or call
        func = call.func
        if not isinstance(func, ast.Attribute):
            return []
        # A parameter or local hides the module it is named like.
        base = func.value
        own = isinstance(base, ast.Name) and self.program.bound_here_at(self.scope.rel, base, base.id)
        if not own and self.scope.dotted(func):
            return []
        ty = self.type_of(func.value)
        # Any other type is one this cannot read: `list[int] | None`, a deque,
        # an alias, a class that inherits from list.
        known = ("array", "tuple", "string", "set", "map", "counter", "default_dict")
        kind = ty["kind"] if ty and ty["kind"] in known else None
        given = len(call.args) + len(call.keywords)
        if func.attr == "remove" and given == 1:
            return {None: ["KeyError", "ValueError"], "array": ["ValueError"], "set": ["KeyError"]}.get(kind, [])
        if func.attr in ("index", "rindex") and given:
            return ["ValueError"] if kind in (None, "array", "tuple", "string") else []
        if func.attr == "pop" and given < 2:
            caught = self.program.caught_names() & LOOKUP_ERRORS
            if kind == "set" or kind in ("map", "counter", "default_dict") and given:
                return sorted(caught & {"KeyError"})
            if kind == "array":
                return sorted(caught & {"IndexError"})
            return sorted(caught) if kind is None else []
        return []

    @property
    def aliases_exc(self):
        return getattr(self, "_aliases_exc", {})

    def handler_names(self, handler):
        if handler.type is None:
            return [None]
        if handler.name:
            if not hasattr(self, "_aliases_exc"):
                self._aliases_exc = {}
            types = handler.type.elts if isinstance(handler.type, ast.Tuple) else [handler.type]
            self._aliases_exc[handler.name] = self.exception_name(types[0])
        types = handler.type.elts if isinstance(handler.type, ast.Tuple) else [handler.type]
        names = []
        for t in types:
            name = self.exception_name(t)
            names.append(None if name == "BaseException" else name)
        return names

    def call(self, node, handlers, line):
        unit = self.unit
        func = node.func
        values = self.program.function_values
        # The class of an element is what the hints say: `self.rows[0].sell(1)`.
        callee = self.callee(node) or values.called(self, node) or values.callee(self, node)
        if callee is not None:
            name = "a function value" if callee[0] == "<type>" else callee[1].removesuffix(".__init__")
            unit.sites.append((callee, f"calls {name} (line {line})", handlers))
            self.timing.calls.add(callee)
            if callee[0] == "<type>":
                self.timing.given = True
            self.given_to(callee, node)
            if isinstance(func, ast.Attribute) and values.type_of(self, func.value) is not None:
                self.call_below(callee, node, handlers, line)
            return
        if isinstance(func, ast.Attribute):
            methods = values.methods_at(self, node)
            if methods is None:
                # An object of unknown class (`self._items[name].finish()`
                # with `_items = {}`): any method of the name may be the one
                # called, so one that changes its object is enough (issue
                # #347), and what any of them raises may come out. A `Result`
                # too many is safer than one missing, which the model could
                # not add.
                self.run_on(func.value, ("<name>", func.attr))
                methods = self.methods_named(func.attr)
            else:
                for key in methods:  # one for each class of a union
                    self.given_to(key, node)
                    self.call_below(key, node, handlers, line)
            for key in methods:
                unit.sites.append((key, f"may call {key[1]} (line {line})", handlers))
                self.timing.calls.add(key)
        self.outside_call(node, handlers, line)
        given = self.function_given(node)
        if given is not None and self.callee(given) is not None:
            self.call(given, handlers, line)
        elif given is not None:
            self.outside_call(given, handlers, line)
        self.file_operation(node, func)
        if isinstance(func, ast.Attribute):
            if func.attr in MUTATING_METHODS:
                self.changed(self.value(func.value))
        if self.program.changes_argument(self.scope, node) or (
                isinstance(func, ast.Name) and func.id == "next" and node.args and self.program.builtin_at(self.scope.rel, func, "next")):
            self.changed(self.value(node.args[0]))
        if isinstance(func, ast.Attribute):
            found = self.scope.dotted(func)
            if found and found[0] == "std" and (found[1], found[2]) == ("sys", "exit"):
                return
        if isinstance(func, ast.Attribute) and isinstance(func.value, ast.Name) and func.value.id == "Object":
            return
        if isinstance(func, ast.Name) and func.id == "setattr":
            return

    def call_below(self, callee, node, handlers, line):
        """Notes that a call of `callee` on an object of a type runs what a
        class below has in its place, if the object is of one."""
        below = self.program.below(callee)
        if below in self.program.units:
            self.unit.sites.append((below, f"may call {callee[1]} of a class below (line {line})", handlers))
            self.timing.calls.add(below)
            self.given_to(below, node)

    def given_to(self, callee, node):
        """Notes the objects that a call of `callee` runs on or is given,
        which it may change."""
        for place, arg in self.arguments(callee, node):
            if place == "self":
                self.run_on(arg, callee)
            else:
                self.unit.arg_uses += [(who, callee, place) for who, depth in self.value(arg) if not depth and not self.is_unsure(who)]

    def by_class_name(self, callee, func):
        """Whether a method is called by the name of its class, with the
        object as the first argument: `Stack.push(self.done, 1)`."""
        unit = self.program.units.get(callee)
        if not isinstance(func, ast.Attribute) or unit is None or unit.cls is None or (
                unit.method is not None and (unit.method["is_static"] or "classmethod" in unit.method.get("decorators", ()))):
            return False
        found = self.named(func.value)
        return self.is_own_class(func.value) or found is not None and found[0] in ("local", "project") and found[1:] in self.program.classes

    def run_on(self, e, callee):
        """Notes that `callee` runs on the object `e`."""
        for who, depth in self.value(e):
            if not depth and not self.is_unsure(who):
                self.unit.runs(who, callee)

    def outside_call(self, node, handlers, line):
        """Notes what a standard call can raise, or one that this analysis
        cannot name."""
        unit = self.unit
        func = node.func
        self.note_time(node)
        raised = self.item_errors(node)
        self.timing.raises |= bool(raised)
        if raised:
            unit.sites.append((raised, f".{func.attr}() raises {', '.join(raised)} (line {line})", handlers))
        raised = self.std_call(node)
        self.timing.raises |= self.fails_by_argument(node, raised)
        if raised:
            label = ast.unparse(func)
            unit.sites.append((raised, f"{label}() raises {', '.join(raised)} (line {line})", handlers))
        elif isinstance(func, ast.Attribute) and func.attr in RAISING_METHODS:
            unit.sites.append((RAISING_METHODS[func.attr], f".{func.attr}() raises {', '.join(RAISING_METHODS[func.attr])} (line {line})", handlers))


class ModuleCode(Analyzer):
    """What a module's own code changes (issue #294): its statements, the
    body of the main guard and the first values of its constants, whose
    names are all the module's."""

    def __init__(self, program, scope, rel):
        nothing = ast.parse("def nothing(): pass").body[0]
        super().__init__(program, scope, Unit(rel, "", nothing, {"params": []}))

    def local_names(self, node):
        return set()

    def file_operation(self, node, func):
        """`Extractor.top_level_file_operations` reads these."""

    def stored_global(self, name):
        """`stored` finds these: a name imported from another module is
        bound in this one only."""

    def know_module(self):
        """Takes what `FunctionValues` knows of the names of the whole
        module: a statement has only its own."""
        values = self.program.function_values
        whole = values.modules_read[self.unit.rel]
        self.names = values.names(whole)
        self.bindings, self.local_hints, self.globals = whole.bindings, whole.local_hints, whole.globals

    def run(self, code):
        rel = self.unit.rel
        self.know_module()
        for node, item in code:
            self.unit = Unit(rel, item["name"] if item is not None else "", node, {"params": []})
            self.program.module_units.append(self.unit)
            if item is not None:
                self.visit(node.value, [])
                self.unit.gives = self.callee(node.value) if isinstance(node.value, ast.Call) else None
                continue
            self.visit(node, [])
            self.unit.consts_mutated.update((rel, name) for name in self.stored(node))

    def stored(self, node):
        """The names that a statement binds in the module: not those of the
        functions, classes and comprehensions in it."""
        todo = [node]
        while todo:
            node = todo.pop()
            if isinstance(node, ast.Name) and not isinstance(node.ctx, ast.Load):
                yield node.id
            elif not isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef, ast.Lambda, *COMPREHENSIONS)):
                todo.extend(ast.iter_child_nodes(node))


# ---------------------------------------------------------------- function values


# How the frontend marks a function kept past the call it is made in that
# uses what Rust can only copy into it, though the program changes it
# (issue #158).
CALLBACK_OUTSIDE_V1 = "stored callback outside the v1 range"
# Functions of the standard library that call the function they are given and
# are done with it when they return; `rows.sort(key=f)` too.
CALLS_ONLY = {
    ("builtin", None, name) for name in ("sorted", "min", "max", "map", "filter", "callable", "isinstance", "print")
} | {("std", "functools", "reduce"), ("std", "re", "sub"), ("std", "re", "subn")} | {
    ("std", "itertools", name)
    for name in ("groupby", "takewhile", "dropwhile", "filterfalse", "starmap", "accumulate")
} | {("std", "heapq", name) for name in ("nlargest", "nsmallest", "merge")}
# Library types that do not change, what makes a list or table of its own and
# what takes a value out of one.
FIXED_TYPES = {"pathlib.Path", "re.Match", "bytes"}
MAKES_A_COPY = {("builtin", None, name) for name in ("list", "tuple", "set", "frozenset", "dict", "sorted")}
TAKES_OUT = {"copy", "pop", "popitem", "popleft", "most_common", "elements"}
# What a table of functions is made with, and the methods that put a value
# into their object or give one, or a part of it, back.
WRAPS = {("builtin", None, name) for name in ("list", "tuple", "set", "dict", "sorted", "reversed", "enumerate", "zip", "iter")} | {
    ("std", "collections", name) for name in ("deque", "OrderedDict", "ChainMap")
}
PUTS = {"append", "appendleft", "insert", "extend", "update", "setdefault"}
GIVES = {"get", "pop", "popleft", "setdefault", "values", "items", "copy"}
NUMBER_KINDS = {"int", "float", "num"}
UNCHANGEABLE_KINDS = NUMBER_KINDS | {"string", "boolean", "null", "literal", "void", "function", "regexp"}
CONTAINER_KINDS = {"array", "map", "set", "counter", "default_dict"}
# How many different parts of one parameter are followed through calls, and of
# what one local variable holds.
PARTS_FOLLOWED = 8
PARTS_OF_A_NAME = 64
# How many steps of a path are kept: what is further down counts as all of the
# part there.
PATH_STEPS = 8
ALL_OF_IT = ((), False)
FUNCTION_NODES = (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)


def change_at(path, anew):
    """A change at the end of `path` (`touches`)."""
    return tuple(path[:PATH_STEPS]), anew and len(path) <= PATH_STEPS


def covers(change, other):
    """Whether whoever sees the change `other` sees `change` too."""
    (path, anew), (longer, only) = change, other
    for i, step in enumerate(path):
        if step == "*":
            return True
        if i >= len(longer) or longer[i] != step:
            return False
    return not anew or only and len(path) == len(longer)


def touches(change, held, used):
    """Whether a change (its path from an object and whether it only binds
    the end of that path anew) can be seen in the value at the path `held` by
    who reads `used` from there. `*` in a path is any part."""
    path, anew = change
    if anew and len(path) <= len(held) and "*" not in (*path, *held):
        return False  # `cfg.rows = []` leaves the list that was given alone
    for a, b in zip(path, (*held, *used)):
        if a != b or a == "*":
            return "*" in (a, b)
    return True


class Changes:
    """What changes at each of some places: a change at one is a change at
    those `follow(place)` gives, each with the path from there. A change is
    followed once from a place, so a chain of names is walked once, however
    many of its names are changed."""

    def __init__(self, follow, most):
        self.follow = follow
        self.most = most
        self.found = {}
        self.fresh = {}  # by the place, what is still to be followed

    def add(self, place, path, anew=False):
        """`path` None is a part that is not known."""
        change = ALL_OF_IT if path is None else change_at(path, anew)
        known, most = self.found.get(place, ()), self.most(place)
        if any(covers(each, change) for each in known):
            return
        known = [*(each for each in known if not covers(change, each)), change]
        fresh = [*self.fresh.get(place, ()), change]
        if len(known) > most:  # the attributes alone, else all of it
            firsts = dict.fromkeys(path[0] for path, _ in known)
            known = fresh = [((step,), False) for step in firsts] if len(firsts) <= most else [ALL_OF_IT]
        self.found[place], self.fresh[place] = known, fresh

    def spread(self):
        while self.fresh:
            work, self.fresh = self.fresh, {}
            for place, changes in work.items():
                for taker, way in self.follow(place):
                    for path, anew in changes:
                        self.add(taker, None if way is None else (*way, *path), anew)


class Flow:
    """Where a function value goes: `stays`, and `into`, the analyzer and the
    name or node of each that takes it."""

    def __init__(self):
        self.stays = False
        self.into = []


class FunctionValues:
    """What the function values of the program do (issue #158).

    A function type (`Callable[[Store], str]`) is a unit of its own while
    the program is analyzed: a call through it (`entry.run(store)`) is a call
    of that unit, which raises what the functions of the type raise and
    changes the arguments they change. A lambda and a function in a function
    are units for that time too. Which functions are of a type is read from
    their parameters: as many, of the same types where both are written."""

    def __init__(self, program, scopes, modules):
        self.program = program
        self.scopes = scopes
        self.modules = modules
        self.aliases = {
            (module["file"], item["name"]): item["ty"]
            for module in modules for item in module["items"] if item["item"] == "type_alias"
        }
        self.enums = {(module["file"], item["name"]) for module in modules for item in module["items"] if item["item"] == "enum"}
        # Key -> every copy of the type in the IR.
        self.types = {}
        self.analyzers = {}
        self.modules_read = {}
        # The attributes assigned outside an `__init__` and those with an
        # object that is changed in place, as (class, name), the class None
        # where it is not known, and the former alone; the classes with a
        # method that changes its object where no attribute is seen; and the
        # types of what is changed in place. `changed_inside` leaves out what
        # is only assigned anew (`self.rows = []`), which a variable with the
        # old value does not see.
        self.changed_members = set()
        self.assigned_members = set()
        self.changed_inside = {}
        self.changed_anyhow = {}
        self.changed_whole = set()
        self.changing = {}
        self.held = {}  # a class -> what `fields_inside` gives for it
        self.extended = {self.parent(cls) for cls in program.classes}
        # The names of the methods that change their object.
        self.changing_methods = set()
        self.changed_types = set()
        # Where a variable's object is changed: (module or function, name) ->
        # nodes, each with its change (`touches`); and every call of a unit.
        self.changed_places = {}
        self.calls = []
        # The parameters kept functions hold a copy of: (unit key, place, the
        # path they use of it).
        self.holding = []
        self.copied = []
        # The units of the types and the unnamed functions after `finish`.
        self.apart = {}
        self.parents = {}
        self.flows = {}
        # The nodes of a loop, by the loop.
        self.loops = {}
        # What is changed by way of another name, read when it is asked for,
        # and the calls that change what they are given, looked at when it is
        # known which parts of it.
        self.changes_read = []
        self.linked = {}
        self.holders = None
        self.starts = {}
        self.changed_names = {}
        self.ways = {}
        self.given_to_change = []
        # What a library function changes, or gives to one of the program that
        # does, and the `xs += ys` that `settle_in_place` found to do so.
        self.changed_by_library = []
        self.grown = set()
        self.changed_through = {}
        for module in modules:
            self.collect(module["items"])
        # Before the types and the unnamed functions join them.
        self.named = list(program.units.items())
        methods = [(key[1].rsplit(".", 1)[-1], unit.method) for key, unit in self.named if unit.method is not None]
        self.methods = {name for name, _ in methods}
        program.join_overriding()
        self.properties = {name for name, method in methods if any(d.endswith(("property", "setter")) for d in method.get("decorators", []))}
        for types in self.types.values():
            params = [{**p, "name": f"arg{i}"} for i, p in enumerate(types[0]["params"])]
            unit = Unit("", "", None, {"params": params, "returns": types[0]["returns"], "throws": False})
            program.units[self.key(types[0])] = unit

    def collect(self, part):
        """Keeps every function type in a part of the IR."""
        if isinstance(part, list):
            for each in part:
                self.collect(each)
        elif isinstance(part, dict):
            if part.get("kind") == "function":
                self.types.setdefault(self.key(part), []).append(part)
            for name, each in part.items():
                if name != "snippet":
                    self.collect(each)

    @staticmethod
    def key(ty):
        """The unit key of a function type."""
        return ("<type>", json.dumps([[p["ty"] for p in ty["params"]], ty["returns"]], sort_keys=True))

    def open(self, ty):
        """A type past its aliases and `| None`."""
        for _ in range(16):
            if ty is None:
                return None
            if ty.get("kind") == "union":
                rest = [t for t in ty["types"] if t.get("kind") != "null"]
                if len(rest) != 1:
                    return ty
                ty = rest[0]
            elif ty.get("kind") == "named" and (ty["file"], ty["name"]) in self.aliases:
                ty = self.aliases[(ty["file"], ty["name"])]
            else:
                return ty
        return ty

    # ---- what a call calls

    def callee(self, an, call):
        """The key of the project function `call` calls, else None. The
        class of an object that is no name and no field of `self`
        (`self.rows[0].mark()`, `row.next.mark()`) is what the hints say."""
        func = call.func
        key = an.callee(call)
        if key is None and isinstance(func, ast.Attribute):
            key = self.method_of(self.type_of(an, func.value), func.attr)
        return key if key in self.program.units else None

    def method_of(self, ty, name):
        """The unit of the method `name` of an object of a type."""
        ty = self.open(ty)
        return self.inherited((ty["file"], ty["name"]), name) if ty is not None and ty.get("kind") == "named" else None

    def function_of(self, an, e):
        """The key of the project function a value is (`add`, `self.add`)."""
        key = self.callee(an, ast.Call(func=e, args=[], keywords=[]))
        method = self.program.units[key].method if key is not None else None
        # The unit is the last function of the name, a setter perhaps.
        names = method.get("decorators", []) if method else []
        return None if any(name.endswith("property") or name in ("setter", "deleter", "getter") for name in names) else key

    def is_bound(self, an, node):
        """Whether an expression is a method taken off its object
        (`self.add`, `log.append`): a function that holds the object."""
        if not isinstance(node, ast.Attribute) or not self.is_value(node):
            return False
        owners = self.program.owners(an.value(node.value))
        # `named(self.rows).get`: a new table of texts and numbers is its own.
        if not owners or min(owners.values()) and not self.shared_parts(an, node.value):
            return False
        if self.function_of(an, node) is not None:
            return True
        ty = self.open(self.type_of(an, node.value))
        return node.attr in MUTATING_METHODS and ty is not None and ty.get("kind") in CONTAINER_KINDS

    def called(self, an, call):
        """The key of the function type `call` calls a value of, else None."""
        ty = self.open(self.type_of(an, call.func))
        if ty is None or ty.get("kind") != "function":
            return None
        key = self.key(ty)
        return key if key in self.types else None

    def type_of(self, an, e, depth=0):
        """The IR type of an expression as far as the hints say it: a name,
        a field, an item or element of one, a call of a project function."""
        if depth > 8:
            return None
        inner = lambda x: self.open(self.type_of(an, x, depth + 1))  # noqa: E731
        # The hint of a parameter holds for what it is bound to later, too.
        hinted = [p["ty"] for p in an.unit.fn["params"] if isinstance(e, ast.Name) and p["name"] == e.id and not is_unknown(p["ty"])]
        ty = hinted[0] if hinted else an.type_of(e) if isinstance(e, (ast.Name, ast.Attribute)) else None
        if ty is not None:
            return ty
        if isinstance(e, ast.Name):
            return self.names(an).get(e.id)
        if isinstance(e, ast.Attribute):
            cls = inner(e.value)
            item = self.program.classes.get((cls["file"], cls["name"])) if cls and cls.get("kind") == "named" else None
            for field in item["fields"] if item else []:
                if field["name"] == e.attr:
                    return field["ty"]
        elif isinstance(e, ast.Subscript):
            whole = inner(e.value)
            kind = whole.get("kind") if whole else None
            if isinstance(e.slice, ast.Slice):
                return whole if kind in ("array", "string") else None
            if kind in ("map", "default_dict"):
                return whole["value"]
            if kind == "tuple" and isinstance(e.slice, ast.Constant) and type(e.slice.value) is int:
                return whole["elements"][e.slice.value] if -len(whole["elements"]) <= e.slice.value < len(whole["elements"]) else None
            return whole["element"] if kind == "array" else None
        elif isinstance(e, ast.Call):
            # Asked for once: `self.callee` would ask again at every step of
            # `s.add(1).add(2)...`.
            whole = inner(e.func.value) if isinstance(e.func, ast.Attribute) else None
            callee = an.callee(e) or whole and self.method_of(whole, e.func.attr)
            if callee in self.program.units:
                unit = self.program.units[callee]
                if callee[1].endswith(".__init__"):
                    return {"kind": "named", "file": callee[0], "name": callee[1].removesuffix(".__init__"), "args": []}
                return unit.fn["returns"]
            if isinstance(e.func, ast.Attribute):
                if whole and whole.get("kind") in ("map", "default_dict"):
                    if e.func.attr in ("get", "pop", "setdefault"):
                        return whole["value"]
                    if e.func.attr in ("values", "keys"):
                        return {"kind": "array", "element": whole["value" if e.func.attr == "values" else "key"]}
                    if e.func.attr == "items":
                        return {"kind": "array", "element": {"kind": "tuple", "elements": [whole["key"], whole["value"]]}}
                if whole and whole.get("kind") in CONTAINER_KINDS and e.func.attr == "copy":
                    return whole
                return whole["element"] if whole and whole.get("kind") == "array" and e.func.attr == "pop" else None
            found = an.scope.dotted(e.func)
            if found and found[0] == "local":
                return {"kind": "named", "file": found[1], "name": found[2], "args": []}
            if found and found[0] == "project" and (found[1], found[2]) in self.program.classes:
                return {"kind": "named", "file": found[1], "name": found[2], "args": []}
            if found and found[0] == "builtin" and found[2] in ("sorted", "list", "reversed", "iter") and e.args:
                return inner(e.args[0])
            if found and found[0] == "builtin" and found[2] in ("dict", "tuple", "set", "frozenset") and e.args:
                whole = inner(e.args[0])
                if found[2] == "dict":
                    return whole if whole and whole.get("kind") in ("map", "default_dict") else None
                element = self.element_of(whole)
                return element and {"kind": "array" if found[2] == "tuple" else "set", "element": element}
            if found and found[0] == "builtin" and found[2] == "enumerate" and e.args:
                element = self.element_of(inner(e.args[0]))
                return element and {"kind": "array", "element": {"kind": "tuple", "elements": [{"kind": "int"}, element]}}
        elif isinstance(e, ast.IfExp):
            return self.type_of(an, e.body, depth + 1) or self.type_of(an, e.orelse, depth + 1)
        elif isinstance(e, ast.BoolOp):
            return next(filter(None, (self.type_of(an, v, depth + 1) for v in e.values)), None)
        return None

    def names(self, an):
        """The types of a function's local names: by the hint of one, else by
        the first value it is bound to whose type is known. Every name is
        read from the types of the round before, not from its own bindings
        again: 30 lines of `s = s.replace(..)` took a minute."""
        if getattr(an, "names", None) is None:
            an.names = {}
            for _ in range(8):
                found = {name: self.name_type(an, name, bound) for name, bound in self.bindings(an).items()}
                if found == an.names:
                    break
                an.names = found
        return an.names

    def name_type(self, an, name, bound):
        if name in an.local_hints:
            return an.local_hints[name]
        for target, value, element in bound:
            ty = self.open(self.type_of(an, value))
            ty = self.bound(target, self.element_of(ty) if element else ty, name)
            if ty is not None:
                return ty
        return None

    @staticmethod
    def element_of(ty):
        if ty is None:
            return None
        return ty["key"] if ty.get("kind") in ("map", "default_dict") else ty.get("element")

    def bound(self, target, ty, name):
        """What `name` is when `target` is bound to a value of type `ty`."""
        if ty is None or isinstance(target, ast.Name):
            return ty if ty is not None and target.id == name else None
        if not isinstance(target, (ast.Tuple, ast.List)):
            return None
        ty = self.open(ty)
        if ty.get("kind") == "union":  # `tuple[None, None] | tuple[int, bytes]`
            parts = [self.bound(target, each, name) for each in ty["types"]]
            return None if None in parts else parts[0] if parts.count(parts[0]) == len(parts) else {"kind": "union", "types": parts}
        for i, each in enumerate(target.elts):
            if ty.get("kind") == "tuple" and len(ty["elements"]) == len(target.elts):
                part = self.bound(each, ty["elements"][i], name)
            else:
                part = self.bound(each, ty.get("element"), name) if ty.get("kind") == "array" else None
            if part is not None:
                return part
        return None

    def bindings(self, an):
        """The local names of a function: name -> [(target, value, whether
        the target takes the value's elements)]. `s` in `s.n = 1` is read,
        not bound. The hints of the names (`x: T = ..`) are
        `an.local_hints`."""
        if not hasattr(an, "bindings"):
            an.bindings = {}
            an.local_hints = {}
            an.globals = {name for node in ast.walk(an.unit.node) if isinstance(node, ast.Global) for name in node.names}

            def bind(target, value, element):
                for t, v in [(target, value)] if element else paired(target, value):
                    for n in ast.walk(t):
                        if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store):
                            an.bindings.setdefault(n.id, []).append((t, v, element))

            for node in ast.walk(an.unit.node):
                if isinstance(node, ast.Assign):
                    for t in node.targets:
                        bind(t, node.value, False)
                elif isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
                    ty = TypeReader(self.program, self.scopes[an.unit.rel]).read(node.annotation)
                    if not is_unknown(ty):
                        an.local_hints[node.target.id] = ty
                    if node.value is not None:
                        bind(node.target, node.value, False)
                elif isinstance(node, ast.NamedExpr):
                    bind(node.target, node.value, False)
                elif isinstance(node, (ast.For, ast.comprehension)):
                    bind(node.target, node.iter, True)
        return an.bindings

    # ---- the functions of a type

    def analyze(self, scopes):
        """Analyzes every unit, the unnamed functions among them, and gives
        each function type its functions."""
        for key, unit in self.named:
            if unit.node is not None:
                self.read(key, unit, unit.cls)
        for module in self.modules:
            rel = module["file"]
            body = list(self.loose(self.program.trees[rel].body))
            no_args = ast.arguments(posonlyargs=[], args=[], kwonlyargs=[], kw_defaults=[], defaults=[])
            node = ast.FunctionDef(name="<module>", args=no_args, body=body, decorator_list=[], lineno=0, col_offset=0)
            an = self.modules_read[rel] = Analyzer(self.program, scopes[rel], Unit(rel, "<module>", node, {"params": []}))
            self.find(an)

    def loose(self, body):
        """The code outside functions: statements, those of a class body and
        the default values of parameters among them."""
        for node in body:
            if isinstance(node, ast.ClassDef):
                yield from self.loose(node.body)
            elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                # In a list: a statement that is a name alone uses no function.
                values = [v for v in [*node.args.defaults, *node.args.kw_defaults] if v is not None]
                if values:
                    yield ast.copy_location(ast.Expr(value=ast.copy_location(ast.List(elts=values, ctx=ast.Load()), node)), node)
            else:
                yield node

    def read(self, key, unit, cls=None):
        an = self.analyzers[key] = Analyzer(self.program, self.scopes[unit.rel], unit)
        an.run()
        # Read again: the analysis knows the local variables now.
        an.names = None
        self.find(an)

    def find(self, an):
        """Gives each function type the functions of one unit's code that
        may be its values."""
        self.link(an.unit.node)
        for node in self.inside(an.unit.node):
            source = None
            if isinstance(node, ast.Lambda) or isinstance(node, FUNCTION_NODES) and node is not an.unit.node:
                source = self.unnamed(an, node)
            elif self.is_value(node):
                source = self.function_of(an, node)
            if source is None or self.only_called(an, node):
                continue
            given = self.program.units[source].fn
            for key, types in self.types.items():
                if self.fits(given, types[0]):
                    kind = self.program.units[key]
                    kind.sites.append((source, "calls a function of the type (line 0)", []))
                    for i, p in enumerate(kind.fn["params"]):
                        kind.arg_uses.append((p["name"], source, i))

    def unnamed(self, an, node):
        """The unit of a lambda or a function in a function."""
        rel = an.unit.rel
        key = (rel, f"{an.unit.qualname}.<{node.lineno}:{node.col_offset}>")
        if key not in self.program.units:
            types = TypeReader(self.program, self.scopes[rel])
            params = Extractor(self.program).params_of(node.args, types, False)
            returns = getattr(node, "returns", None)
            fn = {"params": params, "returns": types.read(returns) if returns is not None else dict(UNKNOWN), "throws": False}
            unit = self.program.units[key] = Unit(rel, key[1], node, fn)
            Analyzer(self.program, self.scopes[rel], unit).run()
        return key

    def fits(self, fn, ty, sure=False):
        """Whether a function may be a value of a function type, `sure` when
        nothing the two leave open decides it."""
        places = [p for p in fn["params"] if not p["rest"] and not p.get("keywords")]
        rest = any(p["rest"] for p in fn["params"])
        given = ty["params"]
        if len(given) > len(places) and not rest or any(not p["optional"] for p in places[len(given):]):
            return False
        returns = ty["returns"].get("kind") in ("null", "void") or self.alike(fn["returns"], ty["returns"], sure)
        return returns and all(self.alike(p["ty"], g["ty"], sure) for p, g in zip(places, given))

    def alike(self, a, b, sure=False):
        """Whether two types may be the same, one the program leaves open
        being any, or, when `sure`, none."""
        a, b = self.open(a), self.open(b)
        if sure and a.get("kind") in ("unknown", "any", "other", "type_param", "union"):
            return a == b and not is_unknown(a) and a["kind"] != "any"
        kinds = (a.get("kind"), b.get("kind"))
        if any(kind in ("unknown", "any", "other", "type_param", "union") for kind in kinds) or set(kinds) <= NUMBER_KINDS:
            return True
        if kinds[0] != kinds[1]:
            return set(kinds) <= {"null", "void"}
        if kinds[0] == "named":
            return (a["file"], a["name"]) == (b["file"], b["name"])
        return all(self.alike(a[part], b[part], sure) for part in ("element", "key", "value") if part in a and part in b)

    # ---- where a function value goes

    def inside(self, node):
        """The nodes of a function's code: its body, not its hints."""
        body = node.body if isinstance(node.body, list) else [node.body]
        stack = [*reversed(body)]
        while stack:
            at = stack.pop()
            yield at
            stack.extend(child for child in reversed(self.parts(at)))

    @staticmethod
    def parts(node):
        """The parts of a node that run."""
        if isinstance(node, FUNCTION_NODES):
            return [*node.body] if isinstance(node.body, list) else [node.body]
        if isinstance(node, ast.AnnAssign):
            return [part for part in (node.target, node.value) if part is not None]
        return list(ast.iter_child_nodes(node))

    def link(self, node):
        """Remembers the parent of every node of a function's code."""
        if node not in self.parents:
            self.parents[node] = None
            for at in [node, *self.inside(node)]:
                for part in self.parts(at):
                    self.parents[part] = at

    def is_value(self, node):
        """A name, or a member of an object, that is read and not called."""
        parent = self.parents.get(node)
        return (
            isinstance(node, (ast.Name, ast.Attribute)) and isinstance(node.ctx, ast.Load)
            and not isinstance(parent, ast.Attribute) and not (isinstance(parent, ast.Call) and parent.func is node)
        )

    def climb(self, node):
        """The expression whose value `node` gives, and what it is in."""
        parent = self.parents.get(node)
        while (
            isinstance(parent, ast.IfExp) and parent.test is not node
            or isinstance(parent, ast.BoolOp) and (isinstance(parent.op, ast.Or) or parent.values[-1] is node)
        ):
            node, parent = parent, self.parents.get(parent)
        return node, parent

    def only_called(self, an, node):
        """Whether the function `node` gives is only called or asked for
        where it is."""
        node, parent = self.climb(node)
        if isinstance(parent, ast.keyword):
            node, parent = parent, self.parents[parent]
        if isinstance(parent, ast.Call):
            if parent.func is node:
                return True
            return self.callee(an, parent) is None and (
                an.scope.dotted(parent.func) in CALLS_ONLY
                or isinstance(parent.func, ast.Attribute) and (parent.func.attr == "sort" or self.is_pattern_sub(an, parent.func))
            )
        if isinstance(parent, ast.Compare):
            others = [e for e in (parent.left, *parent.comparators) if e is not node]
            return all(isinstance(e, ast.Constant) and e.value is None for e in others)
        return (
            isinstance(parent, (ast.IfExp, ast.BoolOp, ast.If, ast.While, ast.Assert, ast.Expr))
            or isinstance(parent, ast.UnaryOp) and isinstance(parent.op, ast.Not)
        )

    def is_pattern_sub(self, an, func):
        """`PATTERN.sub` of a compiled regular expression."""
        if func.attr not in ("sub", "subn"):
            return False
        ty = self.open(self.type_of(an, func.value))
        return ty is not None and ty.get("kind") == "regexp"

    def places(self, an, name):
        """Where the value of a parameter or local variable is: the names
        that read it, and the functions those are in, which hold it too."""
        out = []
        top = an.unit.node
        if not hasattr(an, "reads"):
            an.reads = {}
            for node in self.inside(top):
                if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load):
                    an.reads.setdefault(node.id, []).append(node)
        for node in an.reads.get(name, []):
            around = []
            at = self.parents[node]
            while at is not None and at is not top:
                if isinstance(at, FUNCTION_NODES):
                    if name in parameter_names(at.args):
                        break
                    around.append(at)
                at = self.parents[at]
            else:
                out += [node, *around]
        return out

    def goes(self, an, places):
        """Whether the value at `places` may be there after the function has
        returned: (kept, [(unit key, parameter name) it is given to])."""
        passed = []
        work = list(places)
        seen = set(work)

        def follow(name):
            for place in self.places(an, name):
                if place not in seen:
                    seen.add(place)
                    work.append(place)

        for place in work:
            if isinstance(place, (ast.FunctionDef, ast.AsyncFunctionDef)):
                follow(place.name)
                continue
            if self.only_called(an, place):
                continue
            node, parent = self.climb(place)
            if isinstance(parent, (ast.Assign, ast.AnnAssign, ast.NamedExpr)):
                targets = parent.targets if isinstance(parent, ast.Assign) else [parent.target]
                if all(isinstance(t, ast.Name) and t.id in an.locals for t in targets):
                    for t in targets:
                        follow(t.id)
                    if not isinstance(parent, ast.NamedExpr) or self.only_called(an, parent):
                        continue
                return True, passed
            keyword = parent if isinstance(parent, ast.keyword) else None
            call = self.parents[parent] if keyword else parent
            callee = self.callee(an, call) if isinstance(call, ast.Call) else None
            if callee is None:
                return True, passed
            params = self.program.units[callee].fn["params"]
            if keyword:
                given = [p for p in params if p["name"] == keyword.arg]
            elif node in call.args:
                given = params[call.args.index(node):][:1] or params[-1:]
            else:
                given = []
            if not given:
                return True, passed
            passed.append(given[0])
        return False, passed

    # ---- functions that are seen to stay

    def flow_of(self, an, holder):
        """Where the values of a function (its node) or of a parameter or
        variable (its name) go, as far as the code shows: whether somewhere
        that is there after the function they are in has returned (a field, a
        table of the caller, the result), and the parameters, variables and
        functions that take them. A call of a function the analysis does not
        know shows nothing."""
        if (an, holder) in self.flows:
            return self.flows[(an, holder)]
        flow = self.flows[(an, holder)] = Flow()
        if isinstance(holder, (ast.FunctionDef, ast.AsyncFunctionDef)):
            flow.into.append((an, holder.name))
        elif isinstance(holder, str):
            for place in self.places(an, holder):
                if isinstance(place, FUNCTION_NODES):
                    flow.into.append((an, place))
                else:
                    self.goes_on(flow, an, place)
        else:
            self.goes_on(flow, an, holder)
        return flow

    def goes_on(self, flow, an, e):
        """Follows the value of an expression to what takes it."""
        while True:
            p = self.parents.get(e)
            around = self.parents.get(p)
            if (
                isinstance(p, ast.IfExp) and p.test is not e
                or isinstance(p, ast.BoolOp) and (isinstance(p.op, ast.Or) or p.values[-1] is e)
                or isinstance(p, (ast.Starred, ast.List, ast.Tuple, ast.Set))
                or isinstance(p, (ast.Dict, ast.DictComp)) and (e in p.values if isinstance(p, ast.Dict) else p.value is e)
                or isinstance(p, (ast.ListComp, ast.SetComp, ast.GeneratorExp)) and p.elt is e
                or isinstance(p, ast.Subscript) and p.value is e
                or isinstance(p, ast.BinOp) and isinstance(p.op, ast.Add)
                or isinstance(p, ast.Attribute) and not (isinstance(around, ast.Call) and around.func is p)
            ):
                e = p
            elif isinstance(p, ast.Attribute) and p.attr in GIVES:
                e = around
            elif isinstance(p, (ast.Call, ast.keyword)):
                call, name = (around, p.arg) if isinstance(p, ast.keyword) else (p, None)
                if call.func is e or not self.given_to(flow, an, call, e, name):
                    return
                e = call
            elif isinstance(p, (ast.For, ast.comprehension)):
                if p.iter is e:
                    self.taken_by(flow, an, p.target)
                return
            elif isinstance(p, (ast.Assign, ast.AnnAssign, ast.NamedExpr)):
                for target in p.targets if isinstance(p, ast.Assign) else [p.target]:
                    self.taken_by(flow, an, target)
                if not isinstance(p, ast.NamedExpr):
                    return
                e = p
            elif isinstance(p, ast.AugAssign) and isinstance(p.op, (ast.Add, ast.BitOr)):
                self.put_into(flow, an, p.target)  # `self.handlers += [f]`
                return
            elif isinstance(p, (ast.Yield, ast.YieldFrom)):
                flow.stays = True
                return
            elif isinstance(p, (ast.Return, ast.Lambda)):
                home = self.home(e)
                e = self.parents.get(home)
                if home is an.unit.node:
                    flow.stays = True
                    return
                named = home.name if not isinstance(home, ast.Lambda) else e.targets[0].id if (
                    isinstance(e, ast.Assign) and isinstance(e.targets[0], ast.Name)) else None
                if named is not None:
                    # A function in the function gives it back to its calls,
                    # and to those who get to call it where it stays.
                    flow.into.append((an, home))
                    for place in self.places(an, named):
                        call = self.parents.get(place)
                        if isinstance(call, ast.Call) and call.func is place:
                            flow.into.append((an, call))
                    return
                # `map(lambda n: lambda: ..., names)`
                if not isinstance(e, ast.Call) or an.scope.dotted(e.func) != ("builtin", None, "map"):
                    return
            else:
                return

    def home(self, node):
        """The function a node is in."""
        at = self.parents.get(node)
        while at is not None and not isinstance(at, FUNCTION_NODES):
            at = self.parents.get(at)
        return at

    def given_to(self, flow, an, call, e, name):
        """The value is an argument of `call`: whether what the call gives
        has it."""
        callees, first = self.callees(an, call)
        for callee in callees:
            unit = self.program.units[callee]
            params = unit.fn["params"]
            place = call.args.index(e) - first if name is None and e in call.args else len(params)
            given = [p for p in params if p["name"] == name] or params[max(place, 0):place + 1] or [p for p in params[-1:] if p["rest"]]
            if given and callee in self.analyzers:
                flow.into.append((self.analyzers[callee], given[0]["name"]))
            elif given and unit.node is None:
                flow.stays = True  # the `__init__` a dataclass gets
        if callees:
            return False
        if isinstance(call.func, ast.Attribute) and self.is_super(call.func.value):
            flow.stays = True  # of a class the program does not have
        found = an.scope.dotted(call.func)
        if found == ("builtin", None, "setattr") and call.args:
            self.put_into(flow, an, call.args[0])
        if found in WRAPS or found == ("std", "functools", "partial"):
            return name != "key"
        if isinstance(call.func, ast.Attribute):
            what = call.func.attr
            whole = self.open(self.type_of(an, call.func.value)) if what == "add" else None
            alone = isinstance(e, (ast.Lambda, ast.Attribute)) and what in ("extend", "update")
            if what in PUTS and not alone or whole is not None and whole.get("kind") == "set":
                self.put_into(flow, an, call.func.value)
        return False

    @staticmethod
    def is_super(e):
        return isinstance(e, ast.Call) and isinstance(e.func, ast.Name) and e.func.id == "super"

    def callees(self, an, call):
        """The units a call may run, and how many of its arguments come
        before the first parameter (`Base.__init__(self, f)`). A method runs
        for the classes that extend its class too, and one without a body of
        its own (a protocol's) for every class with a method of the name."""
        func = call.func
        callee = self.callee(an, call)
        if callee is None and isinstance(func, ast.Attribute) and self.is_super(func.value) and an.unit.cls:
            callee = self.inherited(self.parent(an.unit.cls), func.attr)
        if callee is None:
            return [], 0
        unit = self.program.units[callee]
        name = callee[1].rsplit(".", 1)[-1]
        if unit.cls is None or unit.node is None:
            return [callee], 0
        found = an.scope.lookup(func.value.id) if isinstance(func, ast.Attribute) and isinstance(func.value, ast.Name) else None
        first = int(bool(found) and found[0] in ("local", "project") and found[2] is not None and not (unit.method and unit.method["is_static"]))
        if unit.method is None or first:
            return [callee], first
        body = [node for node in unit.node.body if not (isinstance(node, ast.Expr) and isinstance(node.value, ast.Constant))]
        empty = all(isinstance(node, (ast.Pass, ast.Raise)) for node in body)
        others = [
            key for key, other in self.named
            if other.method is not None and key != callee and key[1].rsplit(".", 1)[-1] == name and (empty or self.is_below(other.cls, unit.cls))
        ]
        return [callee, *others], 0

    def parent(self, cls):
        return self.program.parent(cls)

    def is_below(self, cls, over):
        """Whether a class comes from another."""
        for _ in range(64):
            if cls is None or cls == over:
                break
            cls = self.parent(cls)
        return cls == over

    def inherited(self, cls, name):
        return self.program.inherited(cls, name)

    def is_partial(self, an, node):
        return isinstance(node, ast.Call) and an.scope.dotted(node.func) == ("std", "functools", "partial")

    def taken_by(self, flow, an, target):
        """The value is bound to `target`."""
        if isinstance(target, ast.Name):
            self.bindings(an)
            if target.id in an.globals:
                flow.stays = True
            else:
                flow.into.append((an, target.id))
        elif isinstance(target, (ast.Tuple, ast.List)):
            for each in target.elts:
                self.taken_by(flow, an, each)
        elif isinstance(target, ast.Starred):
            self.taken_by(flow, an, target.value)
        else:
            self.put_into(flow, an, target.value)

    def put_into(self, flow, an, e):
        """The value is put into the object `e`: it stays unless a variable
        made in the same function holds that."""
        names = set()
        work = [e]
        while work:
            e = work.pop()
            while isinstance(e, (ast.Attribute, ast.Subscript, ast.BoolOp)) or isinstance(e, ast.Call) and isinstance(e.func, ast.Attribute):
                e = e.values[0] if isinstance(e, ast.BoolOp) else e.func.value if isinstance(e, ast.Call) else e.value
            made = self.bindings(an).get(e.id) if isinstance(e, ast.Name) and e.id != an.self_name else None
            if made is None and isinstance(e, ast.Name) and any(p["name"] == e.id and p.get("keywords") for p in an.unit.fn["params"]):
                made = []  # `**options` is a new table at every call
            if made is None or e.id in an.globals:
                flow.stays = True
                return
            if e.id in names:
                continue
            names.add(e.id)
            flow.into.append((an, e.id))
            for _, value, _ in made:
                # `rows = self.rows.get(name) or []`: a part of that object.
                part = isinstance(value, (ast.Name, ast.Attribute, ast.Subscript, ast.BoolOp))
                if part or isinstance(value, ast.Call) and isinstance(value.func, ast.Attribute) and value.func.attr in GIVES:
                    work.append(value)

    def staying(self, holders):
        """Those of `holders` whose values stay, over every step."""
        givers = {}
        every = dict.fromkeys(holders)
        work = list(every)
        for holder in work:
            for taker in self.flow_of(*holder).into:
                givers.setdefault(taker, []).append(holder)
                if taker not in every:
                    every[taker] = None
                    work.append(taker)
        stay = {holder for holder in every if self.flow_of(*holder).stays}
        work = list(stay)
        for holder in work:
            for giver in givers.get(holder, []):
                if giver not in stay:
                    stay.add(giver)
                    work.append(giver)
        return stay

    # ---- what was found

    def finish(self):
        """Writes what the functions of each type do into the IR, marks the
        parameters that are kept, and sets the units of types and unnamed
        functions aside."""
        units = self.program.units
        self.write_types()
        # The `__init__` a dataclass gets puts every parameter in a field.
        held = [(p, True, []) for _, unit in self.named if unit.node is None for p in unit.fn["params"] if self.is_function(p["ty"])]
        for an in self.analyzers.values():
            for p in an.unit.fn["params"]:
                if self.is_function(p["ty"]) and not p["rest"]:
                    held.append((p, *self.goes(an, self.places(an, p["name"]))))
        givers = {}
        for p, _, passed in held:
            for given in passed:
                givers.setdefault(id(given), []).append(p)
        work = [p for p, kept, passed in held if self.keeps(kept, passed)]
        for p in work:
            if not p.get("kept"):
                p["kept"] = True
                work += givers.get(id(p), [])
        named = dict(self.named)
        self.apart = {key: units.pop(key) for key in list(units) if key not in named}

    def write_types(self):
        for key, types in self.types.items():
            unit = self.program.units[key]
            for ty in types:
                for p, found in zip(ty["params"], unit.fn["params"]):
                    p["mutated"] = found["mutated"]
                if unit.raises:
                    ty["throws"] = True

    def check(self):
        """Marks the kept functions Rust cannot hold. Asked when every
        assignment operator that changes a value in place is known (issue
        #292): the types of the run and of the values computed at their
        place decide some."""
        units = self.program.units
        units.update(self.apart)
        self.write_types()
        made = {}
        for an in self.analyzers.values():
            for node in self.inside(an.unit.node):
                bound = self.is_bound(an, node)
                if isinstance(node, FUNCTION_NODES) or bound or self.is_partial(an, node):
                    made[(an, node)] = bound
        stay = self.staying(made)
        if not stay.isdisjoint(made):
            self.check_staying({at: bound for at, bound in made.items() if at in stay})
        for key in self.apart:
            del units[key]

    def check_staying(self, made):
        """Marks those of the functions `made` that Rust cannot hold and the
        calls that give one what changes later."""
        self.changing_methods = {name.rsplit(".", 1)[-1] for (_, name), unit in self.named if unit.method and unit.method["mutates_this"]}
        for an in [*self.analyzers.values(), *self.modules_read.values()]:
            self.changes(an)
        self.follow_calls()
        for member, found in self.members_changed(self.goes_through, self.changes_read).items():
            self.changed_members.add(member)
            self.changed_inside.setdefault(member, set()).update(found)
        self.changed_anyhow = self.members_changed(self.comes_from, [*self.changes_read, *self.changed_by_library])
        for (an, node), bound in made.items():
            self.check_kept(an, node, bound)
        self.check_given()
        if self.copied:
            shown = ", ".join(self.copied[:6]) + (f" 외 {len(self.copied) - 6}개" if len(self.copied) > 6 else "")
            self.program.notes.append(f"담아 두는 콜백은 함수가 받은 객체의 사본을 담습니다. 뒤에 바뀐 것은 콜백에 보이지 않습니다: {shown}")

    @staticmethod
    def is_function(ty):
        """A function type itself, not an alias of one or a type with one in
        it: a parameter of it is borrowed unless it is kept."""
        types = ty["types"] if ty.get("kind") == "union" else [ty]
        kinds = {t.get("kind") for t in types}
        return "function" in kinds and kinds <= {"function", "null"}

    def keeps(self, kept, passed):
        return kept or any(p.get("kept") or p["rest"] or not self.is_function(p["ty"]) for p in passed)

    def changes(self, an):
        """What a unit's code changes after it is made."""
        seen = False

        names = set()  # the variables that show no attribute

        def shows(e):
            """Whether `e` is a part of an attribute, or goes through one."""
            work = self.goes_through(an, e)
            for place, _ in work:
                if isinstance(place, tuple):
                    return True
                if place not in names:
                    names.add(place)
                    work += self.links(self.goes_through, an, place)
            return False

        def changed_at(e, node, part=(), anew=False):
            nonlocal seen
            seen = seen or shows(e)
            self.note_change(an, e, node, part, anew)

        def in_place(e, part=(), anew=False):
            changed_at(e, e, part, anew)
            note_types(e)

        def note_types(e):
            while isinstance(e, (ast.Attribute, ast.Subscript, ast.Name, ast.Call)):
                ty = self.open(self.type_of(an, e))
                if ty is not None:
                    self.changed_types.add(json.dumps(ty, sort_keys=True))
                if isinstance(e, ast.Name):
                    return
                e = e.func if isinstance(e, ast.Call) else e.value

        units = self.program.units
        making = lambda node: self.is_making(an, node)  # noqa: E731
        for node in self.inside(an.unit.node):
            if isinstance(node, (ast.Attribute, ast.Subscript)) and isinstance(node.ctx, (ast.Store, ast.Del)):
                more = isinstance(self.parents.get(node), ast.AugAssign)  # `self.rows += more`
                in_place(node.value, (self.step(node),), not more)
                own = isinstance(node.value, ast.Name) and node.value.id == an.self_name
                seen = seen or own
                if isinstance(node, ast.Attribute) and not (own and making(node)):
                    member = self.class_at(an, node.value), node.attr
                    self.changed_members.add(member)
                    self.assigned_members.add(member)
                    if more:
                        self.changed_inside.setdefault(member, set()).add(((), False))
            elif isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute):
                on, name = node.func.value, node.func.attr
                keys = self.methods_at(an, node)
                changing = [key for key in keys or () if units[key].method and units[key].method["mutates_this"]]
                self.given_to_change += [(key, "self", an, on, on) for key in changing]
                if changing:
                    note_types(on)
                elif name in MUTATING_METHODS:
                    in_place(on)
                elif keys is None and name in self.changing_methods:
                    self.note_change(an, on, on, (), False)
                    note_types(on)
            elif isinstance(node, ast.AugAssign) and isinstance(node.target, ast.Name) and self.adds_in_place(an, node):
                in_place(node.target)
            if isinstance(node, ast.Call):
                key = self.callee(an, node) or self.called(an, node)
                keys = [key] if key is not None else self.methods_at(an, node) or []
                for key in keys:
                    self.calls.append((an, node, key))
                    for index, param in enumerate(units[key].fn["params"]):
                        argument = self.argument(node, param, index) if param["mutated"] else None
                        if argument is not None:
                            self.given_to_change.append((key, index, an, argument, node))
                if not keys and self.program.changes_argument(an.scope, node):
                    self.changed_by_library.append((an, node, node.args[0], (), False))
                given = an.function_given(node)
                unit = self.program.units.get(self.callee(an, given)) if given is not None else None
                if unit is not None and any(p["mutated"] for p in unit.fn["params"]):
                    self.changed_by_library.append((an, node, node, ("*",), False))
        if an.unit.mutates_self and not seen:
            self.changed_whole.add(self.family(an.unit.cls))

    def methods_at(self, an, call):
        """The units of the methods that `call`, of an attribute, may run: one
        for each class of a union; None where nothing says the class of the
        object (`min(self.rows, key=age).mark()`), so it may be any."""
        key = self.callee(an, call)
        e = call.func.value if isinstance(call.func, ast.Attribute) else None
        if key is not None or e is None:
            return [key] if key is not None else []
        own = isinstance(e, ast.Name) and (e.id in an.locals or e.id in an.params or e.id in self.bindings(an) or an.scope.lookup(e.id) is None)
        found = None if own else an.scope.dotted(e)
        if found is not None and (found[0] != "project" or found[2] is None or found[1:] in self.program.classes):
            return []  # a function of a module or of a class
        ty = self.open(self.type_of(an, e))
        types = ty["types"] if ty is not None and ty.get("kind") == "union" else [ty]
        if any(each is None or is_unknown(each) or each.get("kind") in ("any", "type_param") for each in types):
            return None
        return [key for key in (self.method_of(each, call.func.attr) for each in types) if key is not None]

    def is_making(self, an, node):
        """Whether code runs while an object is made."""
        return an.unit.qualname.endswith(".__init__") and self.home(node) is an.unit.node

    def note_change(self, an, e, node, part, anew):
        """`node` changes what is at the path `part` of the value of `e`."""
        origin, path = self.root(an, e)
        self.changed_places.setdefault(origin, []).append((an, node, change_at((*path, *part), anew)))
        self.changes_read.append((an, node, e, part, anew))

    def follow_calls(self):
        """Notes what the calls change of what they are given, part by part.
        Which parts a function changes of a parameter, or of its `self`, is
        what its code changes there and what it gives on to one that does. All
        of it where nothing shows that. One that calls itself changes what it
        is seen to change by then."""
        units = self.program.units
        takers = {}

        def follow(place):
            if not isinstance(place[0], Analyzer):
                return takers.get(place, ())
            an, name = place
            out = [((an, source), way) for source, way in self.links(self.comes_from, an, name) if isinstance(source, str)]
            # The parameter, or the `self`, that the variable is a part of.
            origin, way = self.root(an, ast.Name(id=name, ctx=ast.Load()))
            key = (an.unit.rel, an.unit.qualname)
            if origin is not None and key in units:
                if origin[0] == "self":
                    out.append(((key, "self"), way))
                elif origin[:2] == key:
                    out += [((key, i), None if p["rest"] else way) for i, p in enumerate(an.unit.fn["params"]) if p["name"] == origin[-1]]
            return out

        parts = Changes(follow, lambda place: PARTS_OF_A_NAME if isinstance(place[0], Analyzer) else PARTS_FOLLOWED)
        for an, _, e, part, anew in [*self.changes_read, *self.changed_by_library]:
            for name, path in self.comes_from(an, e):
                if isinstance(name, str):
                    parts.add((an, name), (*path, *part), anew)
        for key, who, an, e, _ in self.given_to_change:
            for name, path in self.comes_from(an, e):
                if isinstance(name, str):
                    takers.setdefault((key, who), []).append(((an, name), path))
        # A function type does what its functions do, and a method what those
        # do that classes write over it.
        for key in self.types:
            for index, p in enumerate(units[key].fn["params"]):
                for name, source, place in units[key].arg_uses:
                    if name == p["name"]:
                        last = len(units[source].fn["params"]) - 1
                        takers.setdefault((source, min(place, last)), []).append(((key, index), ()))
        for (rel, name), unit in self.named:
            over = self.inherited(self.parent(unit.cls), name.rsplit(".", 1)[-1]) if unit.method is not None else None
            if over is not None:
                for who in ("self", *range(len(unit.fn["params"]))):
                    takers.setdefault(((rel, name), who), []).append(((over, who), ()))
        parts.spread()
        # What is known to change, though no change is seen, may be any part.
        for key, unit in units.items():
            flagged = ["self"] * bool(unit.method and unit.method["mutates_this"]) + [i for i, p in enumerate(unit.fn["params"]) if p["mutated"]]
            for who in flagged:
                if (key, who) not in parts.found:
                    parts.add((key, who), None)
        parts.spread()
        for key, who, an, e, node in self.given_to_change:
            for part, anew in parts.found.get((key, who), [ALL_OF_IT]):
                self.note_change(an, e, node, part, anew)

    def members_changed(self, walk, changes):
        """The attributes that `changes` are seen in by `walk`, each with the
        changes from there, but for those an object gets while it is made."""
        found = {}

        def note(member, path, anew):
            found.setdefault(member, set()).add(change_at(path, anew))

        names = Changes(lambda at: [((at[0], place), way) for place, way in self.links(walk, *at) if isinstance(place, str)], lambda at: PARTS_OF_A_NAME)
        for an, node, e, part, anew in changes:
            origin, _ = self.root(an, e)
            if self.is_making(an, node) and origin is not None and origin[0] == "self":
                continue
            for place, path in walk(an, e):
                if isinstance(place, str):
                    names.add((an, place), (*path, *part), anew)
                else:
                    note(place, (*path, *part), anew)
        names.spread()
        for at, changes in names.found.items():
            for place, way in self.links(walk, *at):
                for path, anew in changes if isinstance(place, tuple) else ():
                    note(place, (*way, *path), anew)
        return found

    def adds_in_place(self, an, node):
        """Whether `rows += more` changes the value that `rows` holds, not
        the name alone (issue #292), as far as the types say it."""
        if node in self.grown:
            return True
        if not isinstance(node.op, IN_PLACE_OPERATORS) or isinstance(node.value, ast.Tuple):
            return False
        what = kind_in_place(self.open(self.type_of(an, node.target)))
        if what is None and not isinstance(node.op, ast.Mult):
            what = kind_in_place(self.open(self.type_of(an, node.value) or an.container_made(node.value)))
        return what is True

    def family(self, cls):
        """The first class of the program a class comes from."""
        for _ in range(64):
            extends = (self.program.classes.get(cls) or {}).get("extends")
            if not extends or extends.get("kind") != "named" or (extends["file"], extends["name"]) not in self.program.classes:
                return cls
            cls = (extends["file"], extends["name"])
        return cls

    def class_at(self, an, e):
        """The class of the object an expression is, by its `family`."""
        if isinstance(e, ast.Name) and e.id == an.self_name:
            return self.family(an.unit.cls)
        ty = self.open(self.type_of(an, e))
        return self.family((ty["file"], ty["name"])) if ty is not None and ty.get("kind") == "named" else None

    def members_of(self, an, e):
        """The attributes an expression is a part of or goes through (`items`
        and `store` for `self.store.items`), also by way of variables, each
        with the paths from there to the expression."""
        out = {}
        names = {}
        work = self.goes_through(an, e)
        for place, path in work:
            if isinstance(place, tuple):
                out.setdefault(place, set()).add(path)
                continue
            path = self.met(names, place, path)
            if path is not None:
                work += [(at, (*way, *path)[:PATH_STEPS]) for at, way in self.links(self.goes_through, an, place)]
        return out

    def goes_through(self, an, e):
        """The attributes, as (class, name), that an expression names on its
        way and the variable it starts at, each with the path from there."""
        out = []
        work = [(e, ())]
        while work:
            e, path = work.pop()
            if isinstance(e, ast.Attribute):
                out.append(((self.class_at(an, e.value), e.attr), path))
                work.append((e.value, (self.step(e), *path)[:PATH_STEPS]))
            elif isinstance(e, (ast.Subscript, ast.Starred)):
                work.append((e.value, ("*", *path)[:PATH_STEPS]))
            elif isinstance(e, ast.BoolOp):
                work.append((e.values[0], path))
            elif isinstance(e, ast.Call) and isinstance(e.func, ast.Attribute):
                work.append((e.func.value, ("*", *path)[:PATH_STEPS]))
            elif isinstance(e, ast.Call) and e.args and isinstance(e.func, ast.Name) and self.callee(an, e) is None:
                work.append((e.args[0], ("*", *path)[:PATH_STEPS]))  # `next(..)`, `sorted(..)`, `enumerate(..)`
            elif isinstance(e, ast.Name) and e.id != an.self_name:
                out.append((e.id, path))
        return out

    def comes_from(self, an, e):
        """The same of every variable and attribute the value of an expression
        may come from, also by way of calls and of either side of an `or`."""
        out = []
        work = [(e, ())]
        while work:
            e, path = work.pop()
            if isinstance(e, ast.Attribute):
                out.append(((self.class_at(an, e.value), e.attr), path))
                work.append((e.value, (self.step(e), *path)[:PATH_STEPS]))
            elif isinstance(e, ast.Name):
                out.append((e.id, path))
            elif isinstance(e, (ast.IfExp, ast.BoolOp, ast.NamedExpr)):
                work += [(each, path) for each in ast.iter_child_nodes(e) if isinstance(each, ast.expr)]
            else:
                parts = [each.value if isinstance(each, ast.keyword) else each for each in ast.iter_child_nodes(e)]
                if isinstance(e, ast.Call) and isinstance(e.func, ast.Attribute):
                    parts[0] = e.func.value  # any part of `cfg.rows` for `cfg.rows.pop()`
                work += [(each, ("*", *path)[:PATH_STEPS]) for each in parts if isinstance(each, ast.expr)]
        return out

    def links(self, walk, an, name):
        """Where `walk` (`goes_through`, `comes_from`) goes on from a local
        variable: what it finds for each value the variable is bound to."""
        key = (walk.__name__, an, name)
        if key not in self.linked:
            self.linked[key] = list(dict.fromkeys(
                (place, (*path, *more)[:PATH_STEPS])
                for value, more in self.bound_to(an, name) for place, path in walk(an, value)
            ))
        return self.linked[key]

    @staticmethod
    def met(seen, name, path):
        """The path to go on with from a variable on the way: one that is met
        again by another path is any part of it, and then done (None)."""
        if name in seen:
            path = None if seen[name] in (path, ("*",)) else ("*",)
        if path is not None:
            seen[name] = path
        return path

    def bound_to(self, an, name):
        """What a local variable is bound to, with the path from there to
        what the variable holds."""
        return [
            (value, () if isinstance(target, ast.Name) and not element else ("*",))
            for target, value, element in self.bindings(an).get(name, [])
        ]

    def step(self, node):
        """What an attribute or an item adds to a path: the attribute's name,
        or `*`, any part: an item, or a method or property, which may use
        all of the object."""
        named = isinstance(node, ast.Attribute)
        whole = self.methods if named and isinstance(node.ctx, ast.Load) else self.properties
        return node.attr if named and node.attr not in whole and node.attr != "__dict__" else "*"

    def used_of(self, an, node, at):
        """The path a function (`node`) uses of a name in it: `rows` for
        `cfg.rows.append(x)`, nothing for `cfg` alone, `cfg.show()` or a
        function in a field, which may hold all of `cfg`."""
        path = []
        p = self.parents.get(at)
        while isinstance(p, ast.Attribute) and p is not node and self.step(p) != "*":
            around = self.parents.get(p)
            ty = self.open(self.type_of(an, p))
            if isinstance(around, ast.Call) and around.func is p or ty is not None and ty.get("kind") == "function":
                break
            path.append(p.attr)
            p = around
        return tuple(path)

    def given_at_once(self, an, node):
        """The names a function takes the objects of when it is made: those
        of its default values (`lambda s=store: ..`), and those `partial(f,
        store)` is given; and those it takes only the items of, of a type the
        hints do not say. What a call gives is its own, and so is the tuple
        or table `partial(f, *rows, **options)` makes: of texts or numbers,
        that shares nothing."""
        if isinstance(node, FUNCTION_NODES):
            stack = [(e, node) for e in [*node.args.defaults, *node.args.kw_defaults] if e is not None]
            apart = []
        else:
            stack = [(e, node) for e in [*node.args[1:], *(k.value for k in node.keywords)]]
            apart = [*(e.value for e in node.args if isinstance(e, ast.Starred)), *(k.value for k in node.keywords if k.arg is None)]
        found, unsure = [], []
        while stack:
            at, parent = stack.pop()
            self.parents.setdefault(at, parent)
            if any(at is each for each in apart):
                ty = self.open(self.type_of(an, at)) or {}
                items = [self.open(each) for each in ty.get("elements") or [ty.get("element") or ty.get("value")]]
                if not all(map(self.is_fixed, items)):
                    known = all(each is not None and not is_unknown(each) and each.get("kind") != "any" for each in items)
                    (found if known else unsure).extend(n for n in ast.walk(at) if isinstance(n, ast.Name))
                continue
            ty = self.open(self.type_of(an, at))
            if ty is not None and ty.get("kind") in UNCHANGEABLE_KINDS or isinstance(at, ast.Attribute) and self.function_of(an, at):
                continue
            if isinstance(at, ast.Name):
                found.append(at)
            elif isinstance(at, (ast.Attribute, ast.Subscript, ast.Starred)):
                stack.append((at.value, at))
            elif isinstance(at, (ast.List, ast.Tuple, ast.Set, ast.Dict, ast.IfExp, ast.BoolOp)):
                stack += [(e, at) for e in ast.iter_child_nodes(at) if isinstance(e, ast.expr)]
        return found, unsure

    def changes_given(self, an, node):
        """The names of the objects a function takes when it is made and
        changes: its copy would be the one that changes."""
        inner = lambda f: self.program.units.get((an.unit.rel, f"{an.unit.qualname}.<{f.lineno}:{f.col_offset}>"))  # noqa: E731
        if isinstance(node, FUNCTION_NODES):
            unit = inner(node)
            places = [*node.args.posonlyargs, *node.args.args]
            pairs = [*zip(reversed(places), reversed(node.args.defaults)), *zip(node.args.kwonlyargs, node.args.kw_defaults)]
            given = [(place.arg, e) for place, e in pairs]
        else:
            called = node.args[0] if node.args else None
            named = [f for f in self.inside(an.unit.node) if isinstance(called, ast.Name) and getattr(f, "name", None) == called.id and isinstance(f, FUNCTION_NODES)]
            written = [called] if isinstance(called, ast.Lambda) else named
            unit = inner(written[-1]) if written else self.program.units.get(self.function_of(an, called)) if called is not None else None
            params = unit.fn["params"] if unit else []
            given = [*((p["name"], e) for p, e in zip(params, node.args[1:])), *((k.arg, k.value) for k in node.keywords)]
        changed = {p["name"] for p in unit.fn["params"] if p["mutated"]} if unit else set()
        return {n for name, e in given if name in changed and e is not None for n in ast.walk(e) if isinstance(n, ast.Name)}

    def is_changed(self, member):
        return member[0] is not None and member in self.changed_members

    def member_changes(self, member, uses):
        """Whether a change of an attribute can be seen by who uses `uses`
        of its value."""
        return member[0] is not None and (
            member in self.assigned_members or any(touches(change, (), uses) for change in self.changes_of(member))
        )

    def changes_of(self, member):
        """The changes inside an attribute, also by way of a variable that may
        hold something else too (`row = self.rows[0] if self.rows else Row()`)
        and by a library function."""
        return [*self.changed_inside.get(member, ()), *self.changed_anyhow.get(member, ())]

    def may_change(self, members):
        """Whether an attribute of one of the names is assigned on an object
        of unknown type (`other.text = ".."`): no proof that it is this one."""
        return any((None, name) in self.changed_members for _, name in members)

    def fields_of(self, cls):
        fields = self.program.classes[cls]["fields"] if cls in self.program.classes else []
        return [(self.family(cls), f["name"]) for f in fields]

    @staticmethod
    def argument(call, param, index):
        """What a call gives a parameter, None when it does not say."""
        for keyword in call.keywords:
            if keyword.arg == param["name"]:
                return keyword.value
        starred = any(isinstance(a, ast.Starred) for a in call.args[:index + 1])
        return call.args[index] if index < len(call.args) and not starred else None

    def root(self, an, e):
        """What an expression is, or is a part of, and the path from there:
        `self`, a parameter's name, a module's constant as (module, name), a
        local variable as (function, name), also through `items =
        store.items`; else None. A name bound to a part of itself (`path =
        path[1:]`) is that name."""
        seen = set()
        path = ()
        for _ in range(16):
            while isinstance(e, (ast.Attribute, ast.Subscript)):
                path = (self.step(e), *path)
                e = e.value
            if not isinstance(e, ast.Name):
                break
            if e.id == an.self_name:
                return ("self", an.unit.cls), path
            if e.id in an.params and e.id not in self.bindings(an):
                return (an.unit.rel, an.unit.qualname, e.id), path
            bound = [(target, value) for target, value, element in self.bindings(an).get(e.id, []) if not element]
            inner = e.id in self.bindings(an) and e.id not in an.globals  # a function's in the function
            if an.unit.qualname != "<module>" and e.id not in an.locals and not inner:
                return an.constant(e.id) or (an.unit.rel, e.id), path
            if e.id in seen or len(bound) != 1 or not isinstance(bound[0][1], (ast.Name, ast.Attribute, ast.Subscript)):
                return (an.unit.rel, e.id) if an.unit.qualname == "<module>" else (an.unit.rel, an.unit.qualname, e.id), path
            seen.add(e.id)
            target, e = bound[0]
            path = path if isinstance(target, ast.Name) else ("*", *path)
        return None, path

    def ways_from(self, origin):
        """The variables that may hold a part of what the variable `origin`
        (`root`) does, as (analyzer, name), each with the path to that part."""
        if self.holders is None:
            self.read_holders()
        if origin not in self.ways:
            ways = self.ways[origin] = {}
            work = list(self.starts.get(origin, []))
            for place, way in work:
                way = self.met(ways, place, way)
                if way is not None:
                    work += [(at, (*way, *path)[:PATH_STEPS]) for at, path in self.holders.get(place, [])]
        return self.ways[origin]

    def read_holders(self):
        """Which variables take what from which, over every unit, and which
        are what `root` says."""
        self.holders, names = {}, {}
        for an in [*self.analyzers.values(), *self.modules_read.values()]:
            for name in self.bindings(an):
                names[(an, name)] = None
                for source, way in self.links(self.comes_from, an, name):
                    if isinstance(source, str):
                        names[(an, source)] = None
                        self.holders.setdefault((an, source), []).append(((an, name), way))
        given = [each for each in self.changed_by_library if each[2] is each[1]]
        for an, node, e, part, anew in [*self.changes_read, *given]:
            for name, path in self.comes_from(an, e):
                if isinstance(name, str):
                    names[(an, name)] = None
                    self.changed_names.setdefault((an, name), []).append((node, (*path, *part), anew))
        for an, name in names:
            origin, way = self.root(an, ast.Name(id=name, ctx=ast.Load()))
            self.starts.setdefault(origin, []).append(((an, name), way[:PATH_STEPS]))

    def objects_change(self, cls):
        """Whether objects of a class change after they are made."""
        return any(map(self.is_changed, self.fields_of(cls))) or any(
            unit.method and unit.method["mutates_this"] for (rel, name), unit in self.named
            if rel == cls[0] and name.startswith(f"{cls[1]}.")
        )

    def check_kept(self, an, node, bound):
        """A function that stays after its unit has returned holds what it
        uses. In Rust that is a copy: of a parameter the unit borrowed, of
        the object a method runs on. Where the unit changes the parameter
        later, or the class changes what is used, the copy would not show it,
        so the conversion stops. A copy of a parameter whose type the program
        changes elsewhere, or of an object it may change, is noted."""
        rel, unit = an.unit.rel, an.unit
        params = {p["name"]: p for p in unit.fn["params"]}
        refused = None
        copies = {}
        if bound:
            used, given, unsure = ast.walk(node), [], []
        else:
            own = parameter_names(node.args) if isinstance(node, FUNCTION_NODES) else set()
            if isinstance(node, FUNCTION_NODES) and not isinstance(node, ast.Lambda):
                own |= an.local_names(node)  # `row = rows[0]` in it is made when it runs
            used = [at for at in self.inside(node) if getattr(at, "id", None) not in own] if isinstance(node, FUNCTION_NODES) else []
            given, unsure = self.given_at_once(an, node)
        for at in unsure:
            if params[at.id]["mutated"] if at.id in params else at.id == an.self_name and self.objects_change(unit.cls):
                copies[f"{rel}:{node.lineno} {at.id}"] = None
        changed = self.changes_given(an, node) if given else set()
        for at in [*used, *given]:
            if not isinstance(at, ast.Name) or not isinstance(at.ctx, ast.Load):
                continue
            uses = self.used_of(an, node, at)
            owners = self.program.owners(an.value(at))
            who = "self" if "self" in owners else next((who for who in owners if who in params), None)
            if who != "self" and at.id in params:
                who = at.id  # also where it is given a variable of the module
            if at.id != an.self_name and at.id not in params and (who == "self" and unit.cls or who in params):
                stale = at in changed or self.still_changes(an, node, at, who, uses)
                if stale and unit.cls and who == "self":
                    refused = refused or f"it uses {an.self_name}, which changes"
                elif stale:
                    refused = refused or f"it uses the parameter {who}, which {unit.qualname} changes"
                elif stale is None:
                    copies[f"{rel}:{node.lineno} {at.id}"] = None
                elif who in params and self.shared_parts(an, at):
                    self.hold(an, at, list(params).index(who), uses)
                continue
            if who == "self" and unit.cls:
                parent = self.parents.get(at)
                field = parent.attr if isinstance(parent, ast.Attribute) and parent is not node else None
                family = self.family(unit.cls)
                # A field is read for itself, a method is called on the object.
                if at.id == an.self_name and self.is_field(unit.cls, field):
                    ty = self.open(self.type_of(an, parent))
                    fixed = ty is not None and ty.get("kind") in UNCHANGEABLE_KINDS
                    changing = self.member_changes((family, field), self.used_of(an, node, parent)) or not fixed and family in self.changed_whole
                    used_of_it = [(family, field)]
                else:
                    changing = self.objects_change(unit.cls)
                    used_of_it = self.fields_of(unit.cls)
                if changing or at in changed:
                    refused = refused or f"it uses {an.self_name}, which changes"
                elif self.may_change(used_of_it):
                    copies[f"{rel}:{node.lineno} {an.self_name}"] = None
            elif who in params:
                ty = self.open(params[who]["ty"])
                if ty.get("kind") in UNCHANGEABLE_KINDS:
                    continue
                method = self.program.units.get(self.function_of(an, node)) if bound else None
                changing = at in changed or bound and (method is None or method.method and method.method["mutates_this"])
                origin, held = self.root(an, at)
                if changing or self.changes_after(an, node, origin, params[who]["mutated"], held, uses):
                    refused = refused or f"it uses the parameter {who}, which {unit.qualname} changes"
                    continue
                self.hold(an, at, list(params).index(who), uses)
                if json.dumps(ty, sort_keys=True) in self.changed_types:
                    copies[f"{rel}:{node.lineno} {who}"] = None
        if refused:
            self.program.mark_unsupported(rel, node, f"{CALLBACK_OUTSIDE_V1} ({refused})")
        else:
            self.copied += [place for place in copies if place not in self.copied]

    def hold(self, an, at, place, uses):
        """A kept function holds a copy of a parameter and reads `uses` from
        the name `at`, that parameter or a part of it."""
        origin, held = self.root(an, at)
        name = an.unit.fn["params"][place]["name"]
        path = (*held, *uses)[:PATH_STEPS] if origin == (an.unit.rel, an.unit.qualname, name) else ()
        self.holding.append(((an.unit.rel, an.unit.qualname), place, path))

    def still_changes(self, an, node, at, who, uses):
        """Whether what the local variable `at` took out of `self` or of the
        parameter `who` changes after `node`; None where nothing says so and
        nothing rules it out. `rows = self.rows` is the object's own list,
        `rows = list(self.rows)`, `word = words.pop()` and `name =
        self.name` are not."""
        parts = self.shared_parts(an, at)
        if not parts:
            return False
        classes = [(ty["file"], ty["name"]) for ty in parts if ty is not None and ty.get("kind") == "named" and (ty["file"], ty["name"]) in self.program.classes]
        members = self.members_of(an, at)
        own = who == "self" and an.unit.cls is not None  # not a function's parameter of that name
        if own and any(map(self.may_be_changed, classes)):
            return True
        if all(ty is None for ty in parts) and self.is_taken_by_call(an, at):
            return None
        if own:
            inside = not members or self.family(an.unit.cls) in self.changed_whole or not self.changed_inside.keys().isdisjoint(members)
            if len(classes) < len(parts) and inside and self.objects_change(an.unit.cls):
                return True
            unsure = any((None, name) in self.changed_inside for _, name in members)
            return None if unsure or self.may_change([field for cls in classes for field in self.fields_of(cls)]) else False
        given = (an.unit.rel, an.unit.qualname, who)
        mutated = next(p["mutated"] for p in an.unit.fn["params"] if p["name"] == who)
        if self.changes_after(an, node, given, mutated, self.ways_from(given).get((an, at.id), ()), uses):
            return True
        origin, held = self.root(an, at)
        return origin != given and self.changes_after(an, node, origin, False, held, uses)

    def shared_parts(self, an, at):
        """The types of what a local variable, or another expression, shares
        with the object it was taken out of: none for a text or a number, the
        elements alone for a list or table of its own. None is a type the
        hints do not say."""
        name = at.id if isinstance(at, ast.Name) else None
        values = self.bindings(an).get(name, [])
        own = bool(values) and all(not element and isinstance(target, ast.Name) and self.is_own(an, value) for target, value, element in values)
        # `list(self.users)` by what it is made from, elements and all.
        ty = self.names(an).get(name) or self.type_of(an, at)
        # What a function made (`index(self.rows)`) is new as deep as `made`
        # says: a container or an object, which shares what its fields hold.
        made = min(self.program.owners(an.value(at)).values(), default=0)
        work, parts = [(ty, 0, 0)], []
        while work:
            ty, depth, inside = work.pop()
            ty = self.open(ty)
            kind = ty.get("kind") if ty is not None else None
            if self.is_fixed(ty):
                continue
            fields = self.fields_inside(ty) if inside < made and kind == "named" else None
            if fields is not None:
                work += [(each, depth + 1, inside + 1) for each in fields]
                continue
            inner = [*ty.get("types", []), *ty.get("elements", []), *(ty[key] for key in ("element", "key", "value") if ty.get(key))] if ty is not None and depth < 8 else []
            work += [(each, depth + 1, inside + (kind != "union")) for each in inner]
            if kind in ("union", "tuple") or own and depth == 0 and kind != "named" or inside < made and inner and kind != "named":
                continue
            parts.append(None if ty is None or is_unknown(ty) or kind == "any" else ty)
        return parts

    def fields_inside(self, ty):
        """The types of what the fields of an object hold, None where the
        class may not say them all: one of a class below or of a library
        above, or one without fields."""
        cls = start = (ty["file"], ty["name"])
        if start not in self.held:
            found = []
            for _ in range(64):
                item = self.program.classes.get(cls)
                if item is None:
                    found = []
                    break
                found += [f["ty"] for f in item["fields"] if not f["is_static"]]
                if not item["extends"]:
                    break
                cls = self.parent(cls)
            self.held[start] = found if found and start not in self.extended else None
        return self.held[start]

    def is_fixed(self, ty):
        """Whether a value of a type never changes; None is no known type."""
        kind = ty.get("kind") if ty is not None else None
        return (
            kind in UNCHANGEABLE_KINDS or kind == "named" and (ty["file"], ty["name"]) in self.enums
            or kind == "runtime" and ty["name"] in FIXED_TYPES or kind == "other" and ty.get("text") in FIXED_TYPES
        )

    def is_own(self, an, e):
        """Whether an expression gives a list or table no other name has, or
        an element that was taken out of one."""
        if isinstance(e, (ast.IfExp, ast.BoolOp)):
            return all(self.is_own(an, each) for each in ([e.body, e.orelse] if isinstance(e, ast.IfExp) else e.values))
        if isinstance(e, ast.Subscript):
            return isinstance(e.slice, ast.Slice)
        if isinstance(e, ast.Call):
            found = an.scope.dotted(e.func)
            return found in MAKES_A_COPY or isinstance(e.func, ast.Attribute) and e.func.attr in TAKES_OUT and self.callee(an, e) is None
        return isinstance(e, (ast.Constant, ast.List, ast.Dict, ast.Set, ast.Tuple, ast.ListComp, ast.DictComp, ast.SetComp, ast.JoinedStr))

    def is_taken_by_call(self, an, at):
        """`value = options.get("name")`, of whatever type that is, also by
        way of another variable."""
        names = [at.id]
        for name in names:
            values = [value for _, value, _ in self.bindings(an).get(name, [])]
            names += [value.id for value in values if isinstance(value, ast.Name) and value.id not in names]
            if not values or not all(isinstance(value, (ast.Call, ast.Name)) or self.is_own(an, value) for value in values):
                return False
        return True

    def may_be_changed(self, cls):
        """Whether an object the hints call a `cls` may change: one of its
        own, of a class below it or of one with the methods of a protocol."""
        if cls not in self.changing:
            names = lambda c: {name.rsplit(".", 1)[-1] for rel, name in self.program.units if rel == c[0] and name.startswith(f"{c[1]}.")}  # noqa: E731
            asked = names(cls) if not self.fields_of(cls) else set()
            alike = [c for c in self.program.classes if self.is_below(c, cls) or asked and asked <= names(c)]
            self.changing[cls] = any(self.objects_change(c) or self.family(c) in self.changed_whole for c in alike)
        return self.changing[cls]

    def is_field(self, cls, name):
        """Whether `name` is a field of a class or of one it comes from."""
        for _ in range(64):
            item = self.program.classes.get(cls)
            if item is None:
                return False
            if any(f["name"] == name for f in item["fields"]):
                return True
            extends = item.get("extends") or {}
            cls = (extends.get("file"), extends.get("name"))
        return False

    def changes_after(self, an, node, origin, somewhere, held=(), uses=()):
        """Whether the object of a variable changes after `node`, a call or a
        function that takes a copy of what is at the path `held` of it and
        uses `uses` of that. `somewhere` says that it does change, be it at a
        place not seen."""
        known = self.changed_places.get(origin, []) if origin is not None else []
        if not known:
            return somewhere
        late = lambda other, at: at is not node and self.after(an, node, other, at, origin)  # noqa: E731
        seen = lambda places: any(touches(change, held, uses) and late(other, at) for other, at, change in places)  # noqa: E731
        # Where only another part changes: does this one, by another name?
        return seen(known) or any(late(other, at) for other, at, _ in known) and seen(self.through(origin))

    def through(self, origin):
        """The `changed_places` of a variable and of every other a value of
        it may be changed by (`for row in cfg.rows: row.n = 1`), and what a
        library function gives of it to one of the program that changes it
        (`map(mark, cfg.rows)`)."""
        if origin not in self.changed_through:
            self.changed_through[origin] = [
                (an, node, change_at((*way, *path), anew))
                for (an, name), way in self.ways_from(origin).items() for node, path, anew in self.changed_names.get((an, name), ())
            ]
        return self.changed_through[origin]

    def check_given(self):
        """Stops at a call that gives a parameter a kept function holds a
        copy of an object that changes afterwards. A parameter of the caller
        given on is one more of them."""
        seen = {}
        calls = {}
        for an, call, callee in self.calls:
            calls.setdefault(callee, []).append((an, call))
        for key, index, uses in self.holding:
            known = seen.setdefault((key, index), [])
            if any(uses[:len(path)] == path for path in known):
                continue  # looked at, or as a part of what was
            if len(known) == PARTS_FOLLOWED:
                uses = ()
            known.append(uses)
            for kind in self.types:
                unit = self.program.units[kind]
                gives = index < len(unit.fn["params"]) and any(names == key for names, _, _ in unit.sites)
                if gives and self.fits(self.program.units[key].fn, self.types[kind][0], sure=True):
                    self.holding.append((kind, index, uses))
            for an, call in calls.get(key, []):
                argument = self.argument(call, self.program.units[key].fn["params"][index], index)
                origin, held = self.root(an, argument) if argument is not None else (None, ())
                ty = self.open(self.type_of(an, argument)) if origin is not None else None
                if origin is None or ty is not None and ty.get("kind") in UNCHANGEABLE_KINDS:
                    continue
                caller = (an.unit.rel, an.unit.qualname)
                names = [p["name"] for p in an.unit.fn["params"]]
                shown = " ".join(ast.unparse(argument).split())[:EXCERPT_CHARS]
                members = []
                if origin[:2] == caller and origin[-1] in names:
                    place = names.index(origin[-1])
                    stale = self.changes_after(an, call, origin, an.unit.fn["params"][place]["mutated"], held, uses)
                    if not stale:
                        self.holding.append((caller, place, (*held, *uses)[:PATH_STEPS]))
                elif origin[0] == "self" and isinstance(argument, ast.Name) and argument.id == an.self_name:
                    alone = uses and self.is_field(origin[1], uses[0])
                    members = [(self.family(origin[1]), uses[0])] if alone else self.fields_of(origin[1])
                    stale = self.member_changes(members[0], uses[1:]) or members[0][0] in self.changed_whole if alone else self.objects_change(origin[1])
                elif origin[0] == "self":
                    members = self.members_of(an, argument)
                    stale = self.family(origin[1]) in self.changed_whole or any(
                        touches(change, held, uses) for member, paths in members.items() if member[0] is not None
                        for held in paths for change in self.changes_of(member)
                    )
                else:
                    stale = self.changes_after(an, call, origin, False, held, uses)
                if not stale and self.may_change(members):
                    place = f"{an.unit.rel}:{call.lineno} {shown}"
                    self.copied += [place] if place not in self.copied else []
                if stale:
                    self.program.mark_unsupported(an.unit.rel, call, f"{CALLBACK_OUTSIDE_V1} (a function that stays uses {shown}, which changes)")

    def after(self, an, call, other, change, origin):
        """Whether `change` may run after `call`: in another function, further
        down, or in a loop around both that the variable outlives."""
        if other is not an or self.home(change) is not self.home(call) or (change.lineno, change.col_offset) > (call.end_lineno, call.end_col_offset):
            return True
        made = {id(target) for target, _, _ in self.bindings(an).get(origin[-1], [])}
        at = self.parents.get(call)
        while at is not None and at is not an.unit.node:
            if isinstance(at, (ast.For, ast.While)):
                if at not in self.loops:
                    self.loops[at] = {id(n) for n in ast.walk(at)}
                inside = self.loops[at]
                if id(change) in inside and not made & inside:
                    return True
            at = self.parents.get(at)
        return False


# ---------------------------------------------------------------- observations


class Observed:
    """Type names `observe.py` recorded, turned into IR types with the
    module's own names."""

    def __init__(self, program, data):
        self.program = program
        self.functions = data.get("functions", {})
        self.classes = data.get("classes", {})

    def ty(self, names, scope):
        reader = ObservedReader(self.program, scope)
        types = []
        for name in names:
            try:
                node = ast.parse(name, mode="eval").body
            except SyntaxError:
                continue
            types.append(reader.read(node))
        return merge_types(types)


class ObservedReader(TypeReader):
    """Observed names are written in annotation syntax with qualified
    project names (`aggregate.GroupStats`)."""

    def simple(self, node):
        text = ast.unparse(node)
        if isinstance(node, ast.Attribute):
            module = ast.unparse(node.value)
            rel = self.program.by_module.get(module)
            if rel and (rel, node.attr) in self.program.declared:
                return {"kind": "named", "name": node.attr, "file": rel, "args": []}
        if text in ("Counter",):
            return {"kind": "counter", "key": dict(UNKNOWN), "value": dict(UNKNOWN)}
        if text in ("defaultdict",):
            return {"kind": "default_dict", "key": dict(UNKNOWN), "value": dict(UNKNOWN)}
        for (module, name), runtime in RUNTIME_TYPES.items():
            if text == f"{module}.{name}":
                return {"kind": "runtime", "name": runtime, "args": []}
        if text == "range":
            return {"kind": "runtime", "name": "range", "args": []}
        if text == "re.Pattern":
            return {"kind": "regexp"}
        if text in ("Callable", "function"):
            return {"kind": "function", "params": [], "returns": dict(UNKNOWN)}
        return {
            "int": {"kind": "int"},
            "float": {"kind": "float"},
            "str": {"kind": "string"},
            "bool": {"kind": "boolean"},
            "None": {"kind": "null"},
            "list": {"kind": "array", "element": dict(UNKNOWN)},
            "dict": {"kind": "map", "key": dict(UNKNOWN), "value": dict(UNKNOWN)},
            "set": {"kind": "set", "element": dict(UNKNOWN)},
            "tuple": {"kind": "array", "element": dict(UNKNOWN)},
        }.get(text, {"kind": "other", "text": text})

    def generic(self, node, params):
        base = ast.unparse(node.value)
        args = node.slice.elts if isinstance(node.slice, ast.Tuple) else [node.slice]
        read = lambda n: self.read(n, params)  # noqa: E731
        if base == "list":
            return {"kind": "array", "element": read(args[0])}
        if base == "set":
            return {"kind": "set", "element": read(args[0])}
        if base == "dict":
            return {"kind": "map", "key": read(args[0]), "value": read(args[1])}
        if base == "Counter":
            return {"kind": "counter", "key": read(args[0]), "value": read(args[1])}
        if base == "defaultdict":
            return {"kind": "default_dict", "key": read(args[0]), "value": read(args[1])}
        if base == "tuple":
            if len(args) == 2 and isinstance(args[1], ast.Constant) and args[1].value is Ellipsis:
                return {"kind": "array", "element": read(args[0])}
            return {"kind": "tuple", "elements": [read(a) for a in args]}
        return {"kind": "other", "text": ast.unparse(node)}


def binary_kind(op, left, right):
    """The kind of `left op right` for the kinds "int", "float" and
    "string", or None."""
    kinds = {left, right}
    if kinds == {"string"}:
        return "string" if isinstance(op, ast.Add) else None
    if not kinds <= {"int", "float"} or not isinstance(op, (ast.Add, ast.Sub, ast.Mult, ast.Div, ast.FloorDiv, ast.Mod)):
        return None
    return "float" if "float" in kinds or isinstance(op, ast.Div) else "int"


def is_unknown(ty):
    return ty.get("kind") in ("unknown", "any")


def merge_types(types):
    """One type for several observations: the same constructors merge
    their arguments, an empty container takes the element types another
    observation shows, `int` with `float` is `num`, `None` makes an
    optional."""
    out = []
    for t in types:
        for part in t["types"] if t.get("kind") == "union" else [t]:
            out = merge_into(out, part)
    kinds = {t.get("kind") for t in out}
    if kinds >= {"int", "float"}:
        out = [t for t in out if t.get("kind") not in ("int", "float")] + [{"kind": "num"}]
    if not out:
        return dict(UNKNOWN)
    if len(out) == 1:
        return out[0]
    return {"kind": "union", "types": out}


def merge_into(found, t):
    for i, f in enumerate(found):
        if f.get("kind") != t.get("kind"):
            continue
        kind = t["kind"]
        if kind in ("array", "set", "generator"):
            found[i] = {"kind": kind, "element": merge_pair(f["element"], t["element"])}
            return found
        if kind in ("map", "counter", "default_dict"):
            found[i] = {"kind": kind, "key": merge_pair(f["key"], t["key"]), "value": merge_pair(f["value"], t["value"])}
            return found
        if kind == "tuple" and len(f["elements"]) == len(t["elements"]):
            found[i] = {"kind": "tuple", "elements": [merge_pair(a, b) for a, b in zip(f["elements"], t["elements"])]}
            return found
        if f == t:
            return found
    return found + [t]


def merge_pair(a, b):
    if is_unknown(a):
        return b
    if is_unknown(b):
        return a
    return merge_types([a, b])


def unalias(ty, aliases):
    """The type a project type alias names (`Pair = tuple[float, float]`),
    followed through aliases of aliases; other types as they are. Generic
    aliases are left alone."""
    seen = set()
    while aliases and ty.get("kind") == "named" and not ty.get("args"):
        key = (ty.get("file"), ty.get("name"))
        if key not in aliases or key in seen:
            break
        seen.add(key)
        ty = aliases[key]
    return ty


def assignable(observed, hint, classes=None, aliases=None):
    """Whether an observed type fits a hint (loosely: same constructor,
    `int` where `float` is hinted, anything where `any` is, a project class
    where the class it extends is hinted). Every member of an observed
    union has to fit (`None` and `str` fit `str | None`). A project type
    alias in the hint is the type it names (`aliases`: (file, name) -> type)."""
    hint = unalias(hint, aliases)
    observed = unalias(observed, aliases)
    if is_unknown(hint) or is_unknown(observed):
        return True
    if observed.get("kind") == "union":
        return all(assignable(o, hint, classes, aliases) for o in observed["types"])
    if hint.get("kind") == "union":
        return any(assignable(observed, h, classes, aliases) for h in hint["types"])
    kind = observed.get("kind")
    if kind == "int" and hint.get("kind") in ("float", "num"):
        return True
    if kind == "num" and hint.get("kind") == "float":
        return False
    if hint.get("kind") in ("other", "type_param"):
        return True
    if kind == "named" and classes is not None:
        cls = classes.get((observed.get("file"), observed.get("name")))
        base = cls.get("extends") if cls else None
        if base and base != observed and assignable(base, hint, classes, aliases):
            return True
    if kind == "named" and hint.get("kind") == "named":
        return (observed.get("file"), observed.get("name")) == (hint.get("file"), hint.get("name"))
    if kind == "runtime" and hint.get("kind") == "runtime":
        return observed.get("name") == hint.get("name")
    return kind == hint.get("kind") or kind == "array" and hint.get("kind") == "generator"


def type_aliases(modules):
    """Non-generic project type aliases: (file, name) -> type."""
    return {
        (module["file"], item["name"]): item["ty"]
        for module in modules for item in module["items"]
        if item.get("item") == "type_alias" and not item.get("type_params")
    }


def seen_below(program, observed):
    """What the objects of the classes that extend an error class showed of
    its fields: (file, class) -> field -> type names. A program often makes
    only `NotFound(AppError)`, never `AppError`, and `observe.py` records an
    object by its own class, so the type of the `code` that `AppError` sets
    was not known (issue #388). A name that a class sets itself is its own
    and goes no further up, nor does a private one (`self.__x`), which the
    record has under the class that spells it."""
    below = {}
    classes = program.classes.items()
    for (rel, name), item in sorted(classes, key=lambda entry: -len(entry[1]["error_chain"])):
        extends = item["extends"] or {}
        above = (extends.get("file"), extends.get("name"))
        if not item["error_chain"] or above not in program.classes:
            continue
        # What the class body alone says again is not what the object got.
        own = {field["name"] for field in item["fields"] if not field["is_static"]}
        up = below.setdefault(above, {})
        for seen in (observed.classes.get(f"{rel}:{name}", {}), below.get((rel, name), {})):
            for attr in (attr for attr in seen.keys() - own if not is_private(attr)):
                up[attr] = sorted({*up.get(attr, []), *seen[attr]})
    return below


JSON_KINDS = ("int", "float", "num", "string", "boolean", "null", "literal", "array", "map")


def is_mixed(ty):
    """Whether `ty` is or holds a union the rules have no type for: of
    values of several kinds that are not all JSON's."""
    if isinstance(ty, list):
        return any(is_mixed(part) for part in ty)
    if not isinstance(ty, dict):
        return False
    if ty.get("kind") == "union":
        some = [part for part in ty["types"] if part.get("kind") != "null"]
        if len(some) > 1 and any(part.get("kind") not in JSON_KINDS for part in some):
            return True
    return any(is_mixed(part) for part in ty.values())


def apply_observations(program, observed, scopes, modules):
    notes = program.notes
    below = seen_below(program, observed)
    # A hint `Pair` and an observed `tuple[float, float]` are compared as
    # the same type.
    aliases = type_aliases(modules)
    for (rel, qualname), unit in program.units.items():
        key = f"{rel}:{qualname}"
        seen = observed.functions.get(key)
        fn = unit.fn
        if seen is None:
            # A generated constructor is no function of the run: its
            # parameters get what was seen in the fields below.
            fields = {}
            if unit.node is None:
                name = unit.cls[1]
                fields = {**below.get((rel, name), {}), **observed.classes.get(f"{rel}:{name}", {})}
            missing = [p["name"] for p in fn["params"] if is_unknown(p["ty"]) and not fields.get(p["name"])]
            if missing or is_unknown(fn["returns"]):
                notes.append(f"{rel}: {qualname}: 타입 힌트도 실행 중 관찰도 없어 모델이 시그니처를 정합니다")
            continue
        for p in fn["params"]:
            names = seen.get("params", {}).get(p["name"], [])
            if not names:
                continue
            p["observed"] = names
            ty = observed.ty(names, scopes[rel])
            if is_unknown(p["ty"]):
                p["ty"] = ty
            elif needs_detail(p["ty"], aliases):
                filled = fill_detail(p["ty"], ty, aliases)
                if words := alias_words(p["ty"], filled, aliases):
                    notes.append(f"{rel}: {qualname}: 매개변수 {p['name']}의 힌트에 빠진 원소 타입을 실행 중 관찰로 채웁니다{words}")
                p["ty"] = filled
            elif (wide := widened(p["ty"], ty, aliases)) is not None:
                words = alias_words(p["ty"], wide, aliases)
                p["ty"] = wide
                notes.append(f"{rel}: {qualname}: 매개변수 {p['name']}는 float 힌트 자리에 int와 float이 모두 와서 수 타입(num)으로 둡니다{words}")
            elif not assignable(ty, p["ty"], program.classes, aliases):
                notes.append(f"{rel}: {qualname}: 매개변수 {p['name']}의 힌트와 실행 중 관찰({', '.join(names)})이 다릅니다. 힌트를 따릅니다")
        names = seen.get("returns", [])
        if names and qualname.split(".")[-1] != "__init__":
            fn["observed_returns"] = names
            ty = observed.ty(names, scopes[rel])
            if is_unknown(fn["returns"]):
                fn["returns"] = {"kind": "void"} if ty.get("kind") == "null" else ty
            elif needs_detail(fn["returns"], aliases):
                filled = fill_detail(fn["returns"], ty, aliases)
                if words := alias_words(fn["returns"], filled, aliases):
                    notes.append(f"{rel}: {qualname}: 반환 힌트에 빠진 원소 타입을 실행 중 관찰로 채웁니다{words}")
                fn["returns"] = filled
            elif fn["returns"].get("kind") == "void" and ty.get("kind") != "null":
                notes.append(f"{rel}: {qualname}: 반환 힌트와 실행 중 관찰({', '.join(names)})이 다릅니다. 힌트를 따릅니다")
            elif fn["returns"].get("kind") != "void" and (wide := widened(fn["returns"], ty, aliases)) is not None:
                words = alias_words(fn["returns"], wide, aliases)
                fn["returns"] = wide
                notes.append(f"{rel}: {qualname}: 반환값은 float 힌트 자리에 int와 float이 모두 와서 수 타입(num)으로 둡니다{words}")
            elif fn["returns"].get("kind") != "void" and not assignable(ty, fn["returns"], program.classes, aliases):
                notes.append(f"{rel}: {qualname}: 반환 힌트와 실행 중 관찰({', '.join(names)})이 다릅니다. 힌트를 따릅니다")
    for (rel, name), item in program.classes.items():
        seen = observed.classes.get(f"{rel}:{name}", {})
        for field in item["fields"]:
            own = seen.get(field["name"], [])
            up = below.get((rel, name), {}).get(field["name"], [])
            names = sorted({*own, *up}) if up else own
            if not names:
                continue
            if own and len(names) > len(own) and is_mixed(observed.ty(names, scopes[rel])) and not is_mixed(observed.ty(own, scopes[rel])):
                notes.append(f"{rel}: {name}.{field['name']}: 상속한 클래스의 객체에서 본 타입까지 합치면({', '.join(names)}) 옮길 수 없어 이 클래스의 객체에서 본 타입만 씁니다")
                names = own
            if item.get("named_tuple") and field["initializer"] == "None" and is_unknown(field["ty"]) and "None" not in names:
                names = [*names, "None"]  # The default that no run took.
            ty = observed.ty(names, scopes[rel])
            if (rel, name, field["name"]) in program.class_values:
                # The value of the class is in no object's `__dict__`.
                ty = merge_types([ty, program.class_values[(rel, name, field["name"])]])
            if needs_detail(field["ty"], aliases):
                filled = fill_detail(field["ty"], ty, aliases)
                if words := alias_words(field["ty"], filled, aliases):
                    notes.append(f"{rel}: {name}.{field['name']}의 힌트에 빠진 원소 타입을 실행 중 관찰로 채웁니다{words}")
                field["ty"] = filled
            elif field["is_static"] and not field.get("mutated") and field["ty"].get("kind") in ("int", "float"):
                # `rate = 0` in the class body, `self.rate = 0.5` in a method.
                if widened(field["ty"], ty, aliases, ints=True) is not None:
                    notes.append(f"{rel}: {name}.{field['name']}: 실행 중 int와 float이 모두 왔지만 클래스 속성은 상수로 남습니다")
            elif (rel, name, field["name"]) in program.unstated_fields and (wide := widened(field["ty"], ty, aliases, ints=True)) is not None:
                field["ty"] = wide
                notes.append(f"{rel}: {name}.{field['name']}: 힌트가 없고 실행 중 int와 float이 모두 와서 수 타입(num)으로 둡니다")
            elif (wide := widened(field["ty"], ty, aliases)) is not None:
                words = alias_words(field["ty"], wide, aliases)
                field["ty"] = wide
                notes.append(f"{rel}: {name}.{field['name']}는 float 힌트 자리에 int와 float이 모두 와서 수 타입(num)으로 둡니다{words}")
        ctor = item.get("constructor")
        # The generated dataclass (or NamedTuple) `__init__` (it has the
        # class's snippet) takes the fields: the same types, by name.
        generated = "dataclass" in item.get("decorators", []) or item.get("named_tuple")
        if ctor is not None and generated and ctor["snippet"] == item["snippet"]:
            by_name = {f["name"]: f for f in item["fields"] if not f["is_static"]}
            for p in ctor["params"]:
                if p["name"] in by_name:
                    p["ty"] = by_name[p["name"]]["ty"]


def widened(hint, seen, aliases, ints=False):
    """`widen_floats` on `hint` through project type aliases, at the top
    (`Pair = tuple[float, float]`, issue #31) and inside it (`Pair | None`,
    `list[Pair]`, issue #35): the widened type, or None when nothing
    changes. A widened alias gives the type it names."""
    out = widen_floats(hint, seen, aliases, ints)
    return None if out is hint else out


def alias_names(ty, aliases, out=None):
    """The project type aliases a type names, at any depth, in order."""
    out = [] if out is None else out
    if not isinstance(ty, dict):
        return out
    if ty.get("kind") == "named" and aliases and (ty.get("file"), ty.get("name")) in aliases and ty.get("name") not in out:
        out.append(ty.get("name"))
    for value in ty.values():
        for part in value if isinstance(value, list) else [value]:
            alias_names(part, aliases, out)
    return out


def alias_words(hint, wide, aliases):
    """` (타입 별칭 Pair를 펼친 타입으로)` for the project type aliases in
    `hint` that widening expanded (no longer named in `wide`), for the
    notes of `widened`; else nothing."""
    kept = set(alias_names(wide, aliases))
    gone = [name for name in alias_names(hint, aliases) if name not in kept]
    return f" (타입 별칭 {', '.join(gone)}를 펼친 타입으로)" if gone else ""


def widen_floats(hint, seen, aliases=None, ints=False):
    """`hint` with each `float` the run filled with both ints and floats
    (`num`, or a union holding int and float) turned into `num`, following
    lists, sets, dicts, tuples and unions, and project type aliases at
    every step (`aliases`). The very same hint object when nothing
    changes, so an alias nothing in widens stays named. With `ints` an
    `int` the run filled with a float is `num` too: the type of a field
    without a hint is that of the first value put in (`self.total = 0`,
    issue #212)."""
    named = unalias(hint, aliases)
    parts = seen["types"] if seen.get("kind") == "union" else [seen]
    kind = named.get("kind")
    out = named
    if kind == "float":
        kinds = {p.get("kind") for p in parts}
        if "num" in kinds or {"int", "float"} <= kinds:
            out = {"kind": "num"}
    elif kind == "int" and ints:
        if {"num", "float"} & {p.get("kind") for p in parts}:
            out = {"kind": "num"}
    elif kind == "union":
        types = [widen_floats(h, seen, aliases, ints) for h in named["types"]]
        if any(t is not h for t, h in zip(types, named["types"])):
            out = {"kind": "union", "types": types}
    else:
        same = [p for p in parts if p.get("kind") == kind]
        if same:
            s = same[0]
            out = dict(named)
            if kind in ("array", "set", "generator"):
                out["element"] = widen_floats(named["element"], s["element"], aliases, ints)
            elif kind in ("map", "counter", "default_dict"):
                out["key"] = widen_floats(named["key"], s["key"], aliases, ints)
                out["value"] = widen_floats(named["value"], s["value"], aliases, ints)
            elif kind == "tuple" and len(named["elements"]) == len(s["elements"]):
                out["elements"] = [widen_floats(h, x, aliases, ints) for h, x in zip(named["elements"], s["elements"])]
            if all(same_parts(out[k], named[k]) for k in named):
                out = named
    return hint if out is named else out


def same_parts(a, b):
    """Whether a widened part is the very part it came from (a list: the
    same objects in the same places)."""
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(x is y for x, y in zip(a, b))
    return a is b


def needs_detail(ty, aliases=None):
    """A hint without element types (`Counter`, `list`) or none at all,
    also through project type aliases (`Rows = list[Any]`, issue #37)."""
    ty = unalias(ty, aliases)
    kind = ty.get("kind")
    if kind in ("unknown", "any"):
        return True
    if kind in ("array", "set"):
        return is_unknown(unalias(ty["element"], aliases))
    if kind in ("map", "counter", "default_dict"):
        return is_unknown(unalias(ty["key"], aliases)) or is_unknown(unalias(ty["value"], aliases))
    return False


def fill_detail(hint, seen, aliases=None):
    """`hint` with the parts it leaves open taken from what the run saw.
    An alias gives the type it names, filled (issue #37)."""
    named = unalias(hint, aliases)
    if is_unknown(named):
        return seen
    if named.get("kind") != seen.get("kind"):
        return hint
    out = dict(named)
    for part in ("element", "key", "value"):
        if part in named and is_unknown(unalias(named[part], aliases)):
            out[part] = seen[part]
    return out


# ---------------------------------------------------------------- sums


# Operators that make an int of two ints (not `/`, and not `**`, which
# makes a float of a negative exponent).
INT_OPERATORS = (ast.Add, ast.Sub, ast.Mult, ast.FloorDiv, ast.Mod, ast.BitAnd, ast.BitOr, ast.BitXor, ast.LShift, ast.RShift)
INT_BUILTINS = {"len", "int", "ord"}
# Built-ins that give the items of their argument.
SAME_ITEMS = {"sorted", "list", "tuple", "set", "frozenset", "reversed", "iter"}
# Built-ins, and methods of a list, set or dict, that put nothing in it
# and hand on only its items.
READING_BUILTINS = SAME_ITEMS | {"sum", "len", "min", "max", "any", "all", "enumerate", "zip", "print", "str", "repr"}
READING_METHODS = {
    "clear", "copy", "count", "difference", "discard", "get", "index", "intersection", "isdisjoint", "issubset",
    "issuperset", "items", "keys", "pop", "popitem", "remove", "reverse", "sort", "symmetric_difference", "union", "values",
}
# Methods that put one item in, and which argument it is.
PUTTING_METHODS = {"add": 0, "append": 0, "insert": 1}
CONTAINERS = ("array", "set", "generator", "map", "counter", "default_dict", "tuple")
INT = {"kind": "int"}
BOOLEAN = {"kind": "boolean"}


class Names:
    """What a function, a lambda, a comprehension or a module binds: each
    name with one function per binding, which gives the IR type it binds,
    or None when it is not known."""

    def __init__(self, outer=None, sums=None, rel=None, elsewhere=()):
        self.outer = outer
        self.sums = outer.sums if outer is not None else sums
        # The file, and its names that are bound from other places than the
        # code around them.
        self.rel = outer.rel if outer is not None else rel
        self.elsewhere = outer.elsewhere if outer is not None else elsewhere
        self.scope = self.sums.scopes[self.rel]
        self.bindings = {}
        self.known = {}
        # The names a hint gives a type, and where each name is read.
        self.stated = set()
        self.uses = {}

    def bind(self, target, get):
        if isinstance(target, ast.Name):
            self.bindings.setdefault(target.id, []).append(get)
        elif isinstance(target, (ast.Tuple, ast.List)):
            for i, t in enumerate(target.elts):
                self.bind(t, lambda i=i: part_of(get(), i))
        elif isinstance(target, ast.Starred):
            self.bind(target.value, lambda: None)

    def owner(self, name):
        """The scope that binds the name, or None (an import, a built-in)."""
        if name in self.bindings:
            return self
        return self.outer.owner(name) if self.outer is not None else None

    def type_of(self, name):
        """The one type every binding of the name gives, else None."""
        if name not in self.bindings:
            return self.outer.type_of(name) if self.outer is not None else None
        if name not in self.known:
            # A name made from itself is not known while it is looked up.
            self.known[name] = None
            ty = one_type([get() for get in self.bindings[name]])
            if ty is not None and name not in self.stated:
                shared = self.outer is None and self.sums.is_shared(self.rel, name)
                ty = ty if self.sums.keeps(ty, self.uses.get(name, []), shared) else None
            self.known[name] = ty
        return self.known[name]


def one_type(types):
    """The type all of `types` are (a bool counts as an int), else None."""
    if not types or any(t is None or is_unknown(t) for t in types):
        return None
    if all(t.get("kind") in ("int", "boolean") for t in types):
        return types[0] if all(t == types[0] for t in types) else INT
    return types[0] if all(t == types[0] for t in types) else None


def part_of(ty, i):
    """The type of item `i` of a tuple or list that is taken apart."""
    if ty is None:
        return None
    if ty.get("kind") == "tuple":
        return ty["elements"][i] if i < len(ty["elements"]) else None
    return ty["element"] if ty.get("kind") == "array" else None


def text_of(node):
    """The text a string literal writes, None for any other expression."""
    return node.value if isinstance(node, ast.Constant) and isinstance(node.value, str) else None


class FloatSums:
    """The lines of the built-in `sum` calls that may add floats: every one
    whose items and start are not known to be ints. CPython (3.12 and newer)
    adds floats with a correction that a loop does not make (issue #188), so
    a call this cannot settle counts as one that adds floats.

    A hint is taken at its word. Without one, a list, set, dict or field
    has the type of the values it starts with only when nothing else is put
    in later (`totals = [0, 0]`, `totals[i] += price`, issue #212)."""

    # How far a type is followed (`a = b`, `b = c`, ...).
    MAX_DEPTH = 40

    def __init__(self, program, scopes, aliases):
        self.program = program
        self.scopes = scopes
        self.aliases = aliases
        self.units = {id(u.node): u for u in program.units.values() if u.node is not None}
        self.depth = 0
        self.lines = set()
        self.calls = []
        self.parents = {}
        self.comprehensions = {}
        self.fields = {}
        # Where the program reads and writes `x.name`, by the name, and the
        # names its files import.
        self.reads = {}
        self.writes = {}
        self.imported = set()
        self.starred = set()

    def find(self):
        # Every file first: what one puts into a field counts in all.
        for rel, tree in self.program.trees.items():
            nodes = list(ast.walk(tree))
            self.parents.update((child, node) for node in nodes for child in ast.iter_child_nodes(node))
            elsewhere = {n for node in nodes if isinstance(node, (ast.Global, ast.Nonlocal)) for n in node.names}
            names = Names(None, self, rel, elsewhere | set(self.program.rebound_outside.get(rel, ())))
            self.collect(tree.body, names)
            self.walk(tree, names)
        for call, names in self.calls:
            if self.adds(call, names) == "float":
                self.lines.add((names.rel, call.lineno))
        return [{"file": file, "line": line} for file, line in sorted(self.lines)]

    # ---- names

    def collect(self, body, names, into=None):
        """The bindings of the statements in `body`, not of the functions and
        lambdas inside them. A `:=` in a comprehension binds a name of the
        code around it (`into`), to what it is in the comprehension."""
        into = into or names
        imported = set()
        stack = list(body)
        while stack:
            node = stack.pop()
            if isinstance(node, ast.Assign):
                for t in node.targets:
                    names.bind(t, lambda node=node: self.assigned(node, names))
            elif isinstance(node, ast.AnnAssign):
                names.bind(node.target, lambda a=node.annotation: self.hint(a, names))
                if isinstance(node.target, ast.Name):
                    names.stated.add(node.target.id)
            elif isinstance(node, ast.AugAssign):
                names.bind(node.target, lambda t=node.target: self.put(t, names))
            elif isinstance(node, (ast.Import, ast.ImportFrom)):
                imported |= {a.asname or a.name.split(".")[0] for a in node.names}
                self.imported |= {a.name for a in node.names}
                if any(a.name == "*" for a in node.names):
                    self.starred.add(self.program.resolve_module(node.module, names.rel, node.level))
            elif isinstance(node, ast.NamedExpr):
                into.bind(node.target, lambda node=node: self.assigned(node, names))
            elif isinstance(node, (ast.For, ast.AsyncFor)):
                names.bind(node.target, lambda v=node.iter: self.item_of(v, names))
            elif isinstance(node, ast.withitem) and node.optional_vars is not None:
                names.bind(node.optional_vars, lambda: None)
            elif isinstance(node, (ast.ExceptHandler, ast.MatchAs, ast.MatchStar)) and node.name:
                names.bindings.setdefault(node.name, []).append(lambda: None)
            elif isinstance(node, ast.MatchMapping) and node.rest:
                names.bindings.setdefault(node.rest, []).append(lambda: None)
            elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                names.bindings.setdefault(node.name, []).append(lambda: None)
                continue
            elif isinstance(node, COMPREHENSIONS):
                self.collect(ast.iter_child_nodes(node), self.comprehension(node, names), into)
                continue
            elif isinstance(node, ast.Lambda):
                continue
            stack.extend(ast.iter_child_nodes(node))
        # `try: from rates import STEP`, `except ImportError: STEP = 1`: an
        # import binds the name to something this does not follow.
        for name in imported:
            if names.owner(name) is not None:
                names.bindings.setdefault(name, []).append(lambda: None)

    def inside(self, node, names):
        """The names of a function or lambda."""
        inner = Names(names)
        unit = self.units.get(id(node))
        types = {p["name"]: p["ty"] for p in unit.fn["params"]} if unit is not None else {}
        for name in parameter_names(node.args):
            inner.bindings[name] = [lambda ty=types.get(name): ty]
        inner.stated |= {a.arg for a in ast.walk(node.args) if isinstance(a, ast.arg) and a.annotation is not None}
        if isinstance(node, ast.Lambda):
            self.collect([node.body], inner)
            return inner
        args = node.args.posonlyargs + node.args.args
        if unit is not None and unit.cls and args and args[0].arg not in types:
            file, name = unit.cls
            inner.bindings[args[0].arg] = [lambda: {"kind": "named", "file": file, "name": name, "args": []}]
        self.collect(node.body, inner)
        return inner

    def comprehension(self, node, names):
        if node not in self.comprehensions:
            inner = self.comprehensions[node] = Names(names)
            for gen in node.generators:
                inner.bind(gen.target, lambda v=gen.iter: self.item_of(v, inner))
        return self.comprehensions[node]

    def hint(self, node, names):
        ty = TypeReader(self.program, names.scope).read(node)
        return None if is_unknown(ty) else ty

    # ---- values put in later

    def is_shared(self, rel, name):
        """Whether another file may reach the variable `name` of module `rel`."""
        return name in self.imported or name in self.reads or rel in self.starred

    def assigned(self, node, names):
        """The type of what an assignment or `:=` binds. A list, set or dict
        that `a = b = [0]` gives two names, or that `f(a := [0])` hands on,
        may get anything through the other one."""
        ty = self.type_of(node.value, names)
        if ty is None or isinstance(node, ast.Assign) and len(node.targets) == 1:
            return ty
        if isinstance(node, ast.NamedExpr):
            return ty if self.keeps(ty, [(node, names)]) else None
        return ty if ty.get("kind") not in CONTAINERS else None

    def put(self, target, names):
        """The type of the value a statement puts into `target` (for `+=`
        what it adds: an int in all cases when the sum is one)."""
        node = self.parents[target]
        if isinstance(node, ast.AugAssign):
            return self.type_of(ast.BinOp(left=ast.Constant(value=0), op=node.op, right=node.value), names)
        if isinstance(node, ast.Assign):
            return self.assigned(node, names)
        return self.type_of(node.value, names) if isinstance(node, ast.AnnAssign) and node.value is not None else None

    def keeps(self, ty, uses, shared=False):
        """Whether a list, set or dict of the type `ty` still has it after
        every use of the name or field that holds it. A use that hands it on
        (another name, a call, `return`) may lead to anything."""
        ty = unalias(ty, self.aliases)
        kind = ty.get("kind")
        if kind not in CONTAINERS or kind == "counter":  # a Counter's counts are never taken as ints
            return True
        items = ty["elements"] if kind == "tuple" else [ty["value"] if "value" in ty else ty["element"]]
        if any(unalias(i, self.aliases).get("kind") in CONTAINERS for i in items):
            return False
        return kind == "tuple" or not shared and all(self.keeps_in(node, names, ty, items[0]) for node, names in uses)

    def keeps_in(self, node, names, ty, item):
        up = self.parents[node]
        fits = lambda put: one_type([item, put]) is not None  # noqa: E731
        if isinstance(up, ast.Subscript) and up.value is node:
            if not isinstance(up.ctx, ast.Store):
                return True
            return fits(self.put(up, names)) and ("key" not in ty or one_type([ty["key"], self.type_of(up.slice, names)]) is not None)
        if isinstance(up, ast.Attribute):
            call = self.parents[up]
            if not isinstance(call, ast.Call) or call.func is not up:
                return False
            if up.attr in PUTTING_METHODS:
                at = PUTTING_METHODS[up.attr]
                return len(call.args) > at and fits(self.type_of(call.args[at], names))
            if up.attr in ("extend", "update") and "key" not in ty:
                return all(fits(self.item_of(a, names)) for a in call.args)
            return up.attr in READING_METHODS
        if isinstance(up, ast.Call):
            func = up.func
            reads = isinstance(func, ast.Name) and func.id in READING_BUILTINS and names.owner(func.id) is None
            return reads and names.scope.dotted(func)[0] == "builtin"
        if isinstance(up, ast.BoolOp) or isinstance(up, ast.IfExp) and up.test is not node:
            return self.keeps_in(up, names, ty, item)
        return isinstance(up, (
            ast.For, ast.AsyncFor, ast.comprehension, ast.If, ast.IfExp, ast.While, ast.Assert, ast.Expr,
            ast.UnaryOp, ast.BinOp, ast.Compare, ast.FormattedValue, ast.Starred,
        ))

    # ---- types

    def type_of(self, e, names):
        """The IR type of an expression, or None when it is not known."""
        if self.depth > self.MAX_DEPTH:
            return None
        self.depth += 1
        try:
            ty = self.typed(e, names)
            return unalias(ty, self.aliases) if ty is not None else None
        finally:
            self.depth -= 1

    def typed(self, e, names):
        if isinstance(e, ast.Constant):
            return {bool: BOOLEAN, int: INT, float: {"kind": "float"}, str: {"kind": "string"}}.get(type(e.value))
        if isinstance(e, ast.Name):
            return None if e.id in names.elsewhere else names.type_of(e.id)
        if isinstance(e, ast.Attribute):
            return self.field(self.type_of(e.value, names), e.attr)
        if isinstance(e, ast.UnaryOp):
            if isinstance(e.op, ast.Not):
                return BOOLEAN
            return INT if self.is_int(self.type_of(e.operand, names)) else None
        if isinstance(e, ast.BinOp):
            ints = isinstance(e.op, INT_OPERATORS) and all(self.is_int(self.type_of(side, names)) for side in (e.left, e.right))
            return INT if ints else None
        if isinstance(e, ast.Compare):
            return BOOLEAN
        if isinstance(e, ast.BoolOp):
            return one_type([self.type_of(v, names) for v in e.values])
        if isinstance(e, ast.IfExp):
            return one_type([self.type_of(v, names) for v in (e.body, e.orelse)])
        if isinstance(e, (ast.List, ast.Tuple, ast.Set)):
            return {"kind": "array", "element": one_type([self.type_of(v, names) for v in e.elts]) or dict(UNKNOWN)}
        if isinstance(e, (ast.ListComp, ast.SetComp, ast.GeneratorExp)):
            return {"kind": "array", "element": self.type_of(e.elt, self.comprehension(e, names)) or dict(UNKNOWN)}
        if isinstance(e, ast.Subscript) and not isinstance(e.slice, ast.Slice):
            ty = self.type_of(e.value, names)
            kind = ty.get("kind") if ty else None
            if kind == "array":
                return ty["element"]
            return ty["value"] if kind in ("map", "default_dict") else None
        if isinstance(e, ast.Call):
            return self.call(e, names)
        return None

    def call(self, e, names):
        func = e.func
        if isinstance(func, ast.Attribute):
            ty = self.type_of(func.value, names)
            if ty is not None and ty.get("kind") in ("map", "counter", "default_dict") and not e.args:
                # `Counter[str]` does not say what the counts are.
                value = dict(UNKNOWN) if ty["kind"] == "counter" else ty["value"]
                if func.attr == "keys":
                    return {"kind": "array", "element": ty["key"]}
                if func.attr == "values":
                    return {"kind": "array", "element": value}
                if func.attr == "items":
                    return {"kind": "array", "element": {"kind": "tuple", "elements": [ty["key"], value]}}
            if ty is not None and ty.get("kind") == "named":
                return self.returned(ty.get("file"), f"{ty.get('name')}.{func.attr}")
        if not isinstance(func, ast.Name):
            return None
        owner = names.owner(func.id)
        if owner is not None:
            # A function of the module, not a name bound nearer.
            return self.returned(names.rel, func.id) if owner.outer is None else None
        found = names.scope.dotted(func)
        if found[0] == "project" and found[2] is not None:
            return self.returned(found[1], found[2])
        if found[0] != "builtin":
            return None
        if func.id in INT_BUILTINS:
            return INT
        if func.id == "sum":
            return INT if self.adds(e, names) == "int" else None
        if func.id == "range":
            return {"kind": "array", "element": INT}
        if func.id in SAME_ITEMS and len(e.args) == 1:
            return {"kind": "array", "element": self.item_of(e.args[0], names) or dict(UNKNOWN)}
        return None

    def returned(self, file, qualname):
        unit = self.program.units.get((file, qualname))
        return unit.fn["returns"] if unit is not None else None

    def field(self, ty, name):
        """The type of `x.name` for an `x` of a project class."""
        seen = set()
        while ty is not None and ty.get("kind") == "named" and (ty.get("file"), ty.get("name")) not in seen:
            seen.add((ty.get("file"), ty.get("name")))
            item = self.program.classes.get((ty.get("file"), ty.get("name")))
            for f in (item or {}).get("fields", []):
                if f["name"] == name:
                    key = (ty.get("file"), ty.get("name"), name)
                    return self.unstated(name, f["ty"]) if key in self.program.unstated_fields else f["ty"]
            ty = (item or {}).get("extends")
        return None

    def unstated(self, name, ty):
        """The type of a field `name` without a hint: `ty`, when it is that
        of all the program puts into a field of this name, else None."""
        key = (name, json.dumps(ty, sort_keys=True))
        if key not in self.fields:
            self.fields[key] = None
            # None: under a name that is only known when the program runs.
            writes, reads = (places.get(name, []) + places.get(None, []) for places in (self.writes, self.reads))
            puts = all(one_type([ty, self.put(node, names)]) is not None for node, names in writes)
            self.fields[key] = ty if puts and self.keeps(ty, reads) else None
        return self.fields[key]

    def item_of(self, e, names):
        """The type of the items `e` gives when it is gone through."""
        ty = self.type_of(e, names)
        kind = ty.get("kind") if ty else None
        if kind in ("array", "set", "generator"):
            return ty["element"]
        if kind in ("map", "counter", "default_dict"):
            return ty["key"]
        if kind == "tuple":
            return one_type(ty["elements"])
        return INT if kind == "runtime" and ty.get("name") == "range" else None

    def is_int(self, ty):
        ty = unalias(ty, self.aliases) if ty is not None else {}
        if ty.get("kind") == "union":
            return all(self.is_int(t) for t in ty["types"])
        return ty.get("kind") in ("int", "boolean")

    # ---- calls of sum

    def adds(self, call, names):
        """What a call of `sum` adds: "int", "other" (lists: the start is
        one) or "float" (floats, or not known)."""
        given = call.args[1:] + [k.value for k in call.keywords if k.arg == "start"]
        if len(call.args) + len(call.keywords) not in (1, 2) or isinstance(call.args[:1] and call.args[0], ast.Starred) or not call.args:
            return "float"
        start = self.type_of(given[0], names) if given else INT
        if start is not None and start.get("kind") in ("array", "tuple"):
            return "other"
        return "int" if self.is_int(start) and self.is_int(self.item_of(call.args[0], names)) else "float"

    def by_text(self, node, names):
        """`x.__dict__["total"] = v` puts into `x.total`, and
        `x.__dict__.update(..)` into any field."""
        up = self.parents[node]
        if isinstance(up, ast.Subscript) and up.value is node:
            places = self.reads if isinstance(up.ctx, ast.Load) else self.writes
            places.setdefault(text_of(up.slice), []).append((up, names))
        elif isinstance(up, ast.Attribute) and up.attr in ("update", "setdefault"):
            self.writes.setdefault(None, []).append((up, names))

    def is_sum(self, node, names):
        """The built-in by its name, or as `builtins.sum`."""
        root = node.value if isinstance(node, ast.Attribute) else node
        if not isinstance(root, ast.Name) or not isinstance(node.ctx, ast.Load) or names.owner(root.id) is not None:
            return False
        return names.scope.dotted(node) in (("builtin", None, "sum"), ("std", "builtins", "sum"))

    def walk(self, node, names, called=False):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)):
            for outside in (node.args.defaults, [d for d in node.args.kw_defaults if d], getattr(node, "decorator_list", [])):
                for child in outside:
                    self.walk(child, names)
            inner = self.inside(node, names)
            for child in node.body if isinstance(node.body, list) else [node.body]:
                self.walk(child, inner)
            return
        if isinstance(node, ast.ClassDef):
            # Methods do not see the names of the class body.
            inner = Names(names)
            self.collect(node.body, inner)
            for child in ast.iter_child_nodes(node):
                self.walk(child, names if isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef)) else inner)
            return
        if isinstance(node, COMPREHENSIONS):
            names = self.comprehension(node, names)
        if isinstance(node, (ast.Name, ast.Attribute)) and self.is_sum(node, names):
            # `map(sum, rows)`: what it is called with is not seen here.
            if not called:
                self.lines.add((names.rel, node.lineno))
            return
        if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) and (owner := names.owner(node.id)) is not None:
            owner.uses.setdefault(node.id, []).append((node, names))
        if isinstance(node, ast.Attribute):
            places = self.reads if isinstance(node.ctx, ast.Load) else self.writes
            places.setdefault(node.attr, []).append((node, names))
            if node.attr == "__dict__":
                self.by_text(node, names)
        if isinstance(node, ast.Call):
            if isinstance(node.func, ast.Name) and node.func.id == "getattr" and len(node.args) > 1:
                self.reads.setdefault(text_of(node.args[1]), []).append((node, names))
            if self.is_sum(node.func, names):
                self.calls.append((node, names))
            self.walk(node.func, names, called=True)
            for child in node.args + [k.value for k in node.keywords]:
                self.walk(child, names)
            return
        for child in ast.iter_child_nodes(node):
            self.walk(child, names)


# ---------------------------------------------------------------- os and time


# Issue #256: the functions of `os`, `os.path` and `time` the runtime has
# (`py::ospath`, `py::time`), with their parameters by position; None for
# one that may be given by position only. `os.mkdir` and `os.makedirs` have
# their own rules (`folder_modes`).
SYSTEM_MODULES = {"os", "os.path", "time"}
SYSTEM_FUNCTIONS = {
    "os.getcwd": (),
    "os.path.abspath": ("path",),
    "os.path.basename": ("p",),
    "os.path.dirname": ("p",),
    "os.path.exists": ("path",),
    "os.path.getsize": ("filename",),
    "os.path.isdir": ("s",),
    "os.path.isfile": ("path",),
    "os.path.join": None,
    "os.path.normpath": ("path",),
    "os.path.split": ("p",),
    "os.path.splitext": ("p",),
    "time.sleep": (None,),
}


class SystemCalls:
    """The uses of `os`, `os.path` and `time` the runtime serves, for the
    prompt of the code they stand in, and a mark on each import whose other
    uses it does not. Without the runtime's functions such an import was
    marked whatever the program did with it."""

    def __init__(self, program, scopes):
        self.program = program
        self.scopes = scopes
        self.calls = set()
        self.taken = None
        # (file, node, name) of the uses the runtime does not serve.
        self.missing = []

    def find(self):
        for rel, tree in self.program.trees.items():
            imports = self.imports(rel, tree)
            if imports:
                self.module(rel, tree, imports)
        return [{"file": file, "line": line, "call": call} for file, line, call in sorted(self.calls)]

    def imports(self, rel, tree):
        """(statement, name it binds, what that is) of every import of
        these modules."""
        found = []
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                for a in node.names:
                    if a.name in SYSTEM_MODULES and self.program.resolve_module(a.name, rel, 0) is None:
                        top = a.name.split(".")[0]
                        found.append((node, a.asname or top, a.name if a.asname else top))
            elif isinstance(node, ast.ImportFrom) and not node.level and node.module in SYSTEM_MODULES:
                if self.program.resolve_module(node.module, rel, 0) is None:
                    found.extend((node, a.asname or a.name, f"{node.module}.{a.name}") for a in node.names)
        return found

    def module(self, rel, tree, imports):
        meaning = {}
        for _, local, what in imports:
            meaning.setdefault(local, set()).add(what)
        # What each name is used for that the runtime does not serve.
        outside = {local: set() for local in meaning}
        bound = self.program.module_bindings(rel)
        for local, whats in meaning.items():
            statements = sum(1 for node, name, _ in imports if name == local and self.in_module_code(rel, node))
            if len(whats) > 1 or bound.get(local, 0) > statements or local in self.program.rebound_outside.get(rel, ()):
                # Bound to something else too: which one a use reads is not
                # known.
                outside[local] |= whats
            if local in self.read_elsewhere(rel):
                outside[local] |= whats
                self.missing.extend((rel, node, what) for node, name, what in imports if name == local)
        unknown = {local for local, names in outside.items() if names}
        given = self.functions_given(rel, tree)
        for node in ast.walk(tree):
            if isinstance(node, ast.Name) and node.id in meaning and not self.program.bound_here_at(rel, node, node.id):
                for what in sorted(meaning[node.id]):
                    self.use(rel, node, what, given, outside[node.id])
                    if node.id in unknown:
                        self.missing.append((rel, node, what))
        for node, local, what in imports:
            names = set(outside[local])
            if what not in SYSTEM_MODULES and what not in SYSTEM_FUNCTIONS and what not in self.folder_calls():
                names.add(what.removesuffix(".*"))
            if names:
                shown = sorted(names)
                shown = ", ".join(shown[:5]) + (", ..." if len(shown) > 5 else "")
                self.program.mark_unsupported(rel, node, f"import of a standard module outside the v1 range ({shown})")

    def in_module_code(self, rel, node):
        """Whether `node` stands in no function or class: also in an `if`
        or a `try` of the module (`if __name__ == "__main__":`)."""
        parents = self.program.parents(rel)
        while node is not None and not isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef)):
            node = parents.get(id(node))
        return node is None

    def read_elsewhere(self, rel):
        """The names other files of the project take from module `rel`
        (`from util import os`, `util.os`): their uses are not followed."""
        if self.taken is None:
            self.taken = {}
            for file, tree in self.program.trees.items():
                scope = self.scopes[file]
                for node in ast.walk(tree):
                    if isinstance(node, ast.ImportFrom):
                        source = self.program.resolve_module(node.module, file, node.level)
                        if source is not None:
                            self.taken.setdefault(source, set()).update(a.name for a in node.names)
                    elif isinstance(node, ast.Attribute):
                        found = scope.taken(node)
                        if found and found[0] == "project":
                            self.taken.setdefault(found[1], set()).add(found[2])
        return self.taken.get(rel, ())

    def folder_calls(self):
        return {f"os.{name}" for name in OS_FOLDER_CALLS}

    def functions_given(self, rel, tree):
        """The arguments of the calls that call a function given to them
        (`max(files, key=os.path.getsize)`), whose errors are followed."""
        scope = self.scopes[rel]
        return {
            id(value) for call in ast.walk(tree) if isinstance(call, ast.Call)
            and ((scope.dotted(call.func) or (None, None, None))[1:] in CALLERS
                 or isinstance(call.func, ast.Attribute) and call.func.attr in CALLER_METHODS)
            for value in [*call.args, *(k.value for k in call.keywords)]
        }

    def use(self, rel, name, what, given, outside):
        """Reads the use of `what` that `name` starts: `os.path.join(..)`."""
        parents = self.program.parents(rel)
        node = name
        while what in SYSTEM_MODULES:
            above = parents.get(id(node))
            if not (isinstance(above, ast.Attribute) and above.value is node):
                break
            node, what = above, f"{what}.{above.attr}"
        if what in self.folder_calls():
            return
        above = parents.get(id(node))
        called = isinstance(above, ast.Call) and above.func is node
        if (
            what not in SYSTEM_FUNCTIONS or not isinstance(node.ctx, ast.Load) or isinstance(above, ast.Attribute)
            or (called and not self.takes(above, SYSTEM_FUNCTIONS[what]))
            or (not called and tuple(what.rsplit(".", 1)) in RAISING_CALLS and id(node) not in given)
        ):
            outside.add(what)
            self.missing.append((rel, name, what))
            return
        script = self.script_in(self.scopes[rel], above) if called else None
        if script is not None:
            outside.add(f"{what} of {script}")
            self.missing.append((rel, name, f"{what} of {script}"))
            return
        self.calls.add((rel, node.lineno, what))

    def script_in(self, scope, call):
        """`__file__` or `sys.argv[0]` when an argument of `call` is made
        from it: where the program's own file lies, which is not the same
        for the converted one. The name alone of `sys.argv[0]`
        (`os.path.basename`) is."""
        stack = [call]
        while stack:
            n = stack.pop()
            if isinstance(n, ast.Name) and n.id == "__file__":
                return "__file__"
            if isinstance(n, ast.Subscript) and scope.dotted(n.value) == ("std", "sys", "argv") and literal_of(n.slice) == 0:
                return "sys.argv[0]"
            inner = list(ast.iter_child_nodes(n))
            if isinstance(n, ast.Call) and scope.dotted(n.func) == ("std", "os.path", "basename"):
                inner = [i for i in inner if not (isinstance(i, ast.Subscript) and scope.dotted(i.value) == ("std", "sys", "argv"))]
            stack.extend(inner)
        return None

    def takes(self, call, names):
        """Whether the runtime's function takes the arguments of `call`:
        those Python's has (`join` one and any more), and none that is
        no text (bytes, a file descriptor)."""
        given = list(call.args)
        if names is None:
            if not given or isinstance(given[0], ast.Starred) or call.keywords:
                return False
        else:
            keywords = [k.arg for k in call.keywords]
            if any(isinstance(a, ast.Starred) for a in given) or len(given) + len(keywords) != len(names):
                return False
            if any(k is None or k not in names[len(given):] for k in keywords):
                return False
            given.extend(k.value for k in call.keywords)
        kinds = (int, float) if names == SYSTEM_FUNCTIONS["time.sleep"] else str
        return all(isinstance(a.value, kinds) for a in given if isinstance(a, ast.Constant))


# ---------------------------------------------- what the runtime lacks


# Issue #271: names of standard modules outside SUPPORTED_MODULES the
# converted program needs nothing for: fixed texts, and what only marks a
# class or a method. The first two parts of a use's dotted name.
PLAIN_NAMES = {f"string.{name}" for name in (
    "ascii_letters", "ascii_lowercase", "ascii_uppercase", "digits", "hexdigits", "octdigits", "punctuation",
    "printable", "whitespace",
)} | {"abc.ABC", "abc.ABCMeta", "abc.abstractmethod"}
# Those that only compute, which the model can write itself (see
# `OutsideUses.computes`). Any other name of these modules stops, and so does
# `operator.methodcaller`: the method may change what it is given.
COMPUTING_NAMES = {
    "bisect": {"bisect", "bisect_left", "bisect_right"} | CHANGING_FUNCTIONS["bisect"],
    "datetime": {"date", "timedelta"},
    "heapq": {"merge", "nlargest", "nsmallest"} | CHANGING_FUNCTIONS["heapq"],
    "io": {"StringIO"},
    "operator": {
        "abs", "add", "and_", "attrgetter", "concat", "contains", "countOf", "eq", "floordiv", "ge", "getitem", "gt",
        "index", "indexOf", "inv", "invert", "is_", "is_not", "itemgetter", "le", "lshift", "lt", "matmul",
        "mod", "mul", "ne", "neg", "not_", "or_", "pos", "pow", "rshift", "sub", "truediv", "truth", "xor",
    },
}
# What of `datetime.date` reads the clock or the time zone.
CLOCK_NAMES = {"today", "fromtimestamp"}
# Calls whose code is known only while the program runs.
CODE_CALLS = {"eval", "exec", "compile", "__import__"}
# Built-in calls that may run what the code does not name: those, and
# reads of a namespace by names computed while the program runs.
NAMELESS_CALLS = CODE_CALLS | {"globals", "locals", "vars"}
# Decorators that keep the function under its own name only.
QUIET_DECORATORS = KNOWN_DECORATORS | {"abstractmethod", "cached_property", "getter", "deleter"}
# Methods of a class that answer for names it does not define.
DYNAMIC_ATTRIBUTES = DYNAMIC_DUNDERS - {"__slots__"}
FUNCTIONS = (ast.FunctionDef, ast.AsyncFunctionDef)


def all_reached(start, step, known):
    """All that is found from the place `start` on, where `step(place)` gives
    what is found there and the places to look at next. `known` keeps the
    answers: names that one module after another hands on are walked once
    for all of them, not once for each."""
    way, place, found = [], start, set()
    walked = set()
    while place not in known:
        if place in walked:  # a circle
            found = set().union(*(here for _, here in way))
            break
        walked.add(place)
        here, onward = step(place)
        way.append((place, here))
        if len(onward) != 1:
            seen, todo = {place}, list(onward)
            while todo:
                each = todo.pop()
                if each in known:
                    found |= known[each]
                elif each not in seen:
                    seen.add(each)
                    more, further = step(each)
                    found |= more
                    todo.extend(further)
            break
        place = onward[0]
    else:
        found = known[place]
    for place, here in reversed(way):
        found = known[place] = found | here if here else found
    return known[start]


class Reach:
    """The code that can run from the entry point: the top-level code of
    the entry file and of each module such code imports, then each function
    that code names, and each method it names of a class it names. Names,
    not types, are followed, so this errs toward more (`x.close()` reaches
    the `close` of every class named), and code that reads names computed
    while it runs (`getattr(self, "do_" + word)`) reaches all there is."""

    def __init__(self, program, scopes, entry):
        self.program = program
        self.scopes = scopes
        guarded = [rel for rel in program.files if any(Extractor.is_main_guard(n) for n in program.trees[rel].body)]
        if entry not in program.trees:
            entry = guarded[0] if len(guarded) == 1 else None
        # None when the entry is not known: every module may be it.
        self.entry = entry
        self.functions = {}  # (file, name) -> functions of module code
        self.classes = {}  # (file, name) -> classes of module code
        self.methods = {}  # id of a class -> name -> its methods and classes
        self.owners = {}  # name of one of these -> classes that define it
        self.defined = set()  # ids of all these functions
        self.stars = {}  # file -> project files it star-imports, each once
        self.modules = {}  # (file, name) -> dotted names of the modules it is
        self.modules_found = {}  # what `modules_of` gives
        self.classes_found = {}  # (file, name) -> the classes it means
        for rel in program.files:
            self.define(rel, program.trees[rel].body, None)
            self.bind_modules(rel)
        self.loaded = set()
        self.seen = set()  # ids of the functions reached
        self.followed = set()  # the (file, name) that `name` was asked
        self.named = {}  # id of a class reached -> (file, class)
        self.inside = set()  # ids of classes without a base from outside
        self.attributes = set()
        self.everything = False
        self.whole = set()  # files whose every definition is reached
        self.todo = []
        self.nodes = []  # (file, node) of all the code reached
        self.through = {}  # id of `util.random` -> [(file of util, "random")]
        for rel in [entry] if entry else program.files:
            self.load(rel)
        while self.todo:
            rel, node = self.todo.pop()
            for n in self.runs(rel, node):
                self.nodes.append((rel, n))
                self.read(rel, n)
        self.ids = {id(n) for _, n in self.nodes}

    def define(self, rel, body, owner):
        """Indexes the definitions of module code, also inside its `if` and
        `try`, and of the classes there."""
        for n in body:
            if isinstance(n, FUNCTIONS):
                self.defined.add(id(n))
                if owner is None:
                    self.functions.setdefault((rel, n.name), []).append(n)
                else:
                    self.methods[id(owner)].setdefault(n.name, []).append(n)
                    self.owners.setdefault(n.name, []).append(owner)
            elif isinstance(n, ast.ClassDef):
                self.classes.setdefault((rel, n.name), []).append(n)
                if owner is not None:
                    self.methods[id(owner)].setdefault(n.name, []).append(n)
                    self.owners.setdefault(n.name, []).append(owner)
                self.methods[id(n)] = {}
                self.define(rel, n.body, n)
            else:
                if isinstance(n, ast.ImportFrom) and any(a.name == "*" for a in n.names):
                    source = self.program.resolve_module(n.module, rel, n.level)
                    if source is not None:
                        self.stars.setdefault(rel, {})[source] = None
                for field in ("body", "orelse", "finalbody", "handlers", "cases"):
                    inner = getattr(n, field, None)
                    if isinstance(inner, list):
                        for each in inner:
                            self.define(rel, each.body if isinstance(each, (ast.ExceptHandler, ast.match_case)) else [each], owner)

    def bind_modules(self, rel):
        """The names that the imports of `rel` give modules of the project:
        `import pkg.util` binds `pkg`, whether or not that has a file."""
        program = self.program
        for n in ast.walk(program.trees[rel]):
            if isinstance(n, ast.Import):
                given = [(a.asname or a.name.split(".")[0], a.name if a.asname else a.name.split(".")[0]) for a in n.names]
            elif isinstance(n, ast.ImportFrom):
                source = program.resolve_module(n.module, rel, n.level)
                # What the package itself binds comes before its modules;
                # its own `from . import util` is the module.
                bound = program.top_names(source) if source and source != rel else ()
                given = [
                    (a.asname or a.name, program.dotted_module(f"{n.module}.{a.name}" if n.module else a.name, rel, n.level))
                    for a in n.names if a.name not in bound
                ]
            else:
                continue
            for local, dotted in given:
                if dotted in program.packages:
                    self.modules.setdefault((rel, local), set()).add(dotted)

    def modules_of(self, rel, name):
        """The modules of the project that `name` may be in module `rel`,
        also through the module that `rel` has it from."""
        return all_reached((rel, name), self.next_modules, self.modules_found)

    def by_star(self, rel, name, given=lambda star: True, has=lambda star: False):
        """The modules that the star imports of `rel` may have `name` from.
        One that has nothing of that name and one star import itself only
        hands it on, and is passed by: kept for each name, n modules in a
        chain grew with n² (issue #372). `given` says whether a module gives
        the name with a star, `has` whether it has more to it than here."""
        program, found = self.program, {}
        if name not in program.names_anywhere():
            return found
        for star in self.stars.get(rel, ()):
            passed = set()
            while star not in passed and given(star):
                own = program.module_bindings(star).get(name) or name in self.scopes[star].project or (star, name) in self.modules
                if own or has(star) or star.endswith("__init__.py") or len(self.stars.get(star, ())) != 1:
                    found[star] = None
                    break
                passed.add(star)
                star = next(iter(self.stars[star]))
        return found

    def next_modules(self, place):
        rel, name = place
        found = set(self.modules.get(place, ()))
        inner = f"{module_name_of(rel)}.{name}"
        if rel.endswith("/__init__.py") and inner in self.program.packages and name not in self.program.top_names(rel):
            found.add(inner)
        source, other = self.scopes[rel].project.get(name, (None, None))
        return found, [(source, other)] * (other is not None) + [(star, name) for star in self.by_star(rel, name)]

    def modules_at(self, rel, node):
        """The modules of the project that the expression `node` is
        (`util`, `pkg.util`), if the first name is not another value
        there."""
        parts = []
        while isinstance(node, ast.Attribute):
            parts.append(node.attr)
            node = node.value
        if not isinstance(node, ast.Name):
            return set()
        modules = self.modules_of(rel, node.id)
        by_module = self.program.by_module
        for part in reversed(parts):
            if not modules:
                break
            inner = set()
            for module in modules:
                if module in by_module:
                    inner |= self.modules_of(by_module[module], part)
                elif f"{module}.{part}" in self.program.packages:
                    inner.add(f"{module}.{part}")
            modules = inner
        return set() if modules and self.program.bound_here_at(rel, node, node.id) else modules

    def members(self, rel, node):
        """What the attribute `pkg.util.go` names where the project's
        modules lead to it: (file of `pkg.util`, "go"). Nothing for the
        attribute of another value."""
        if not isinstance(node, ast.Attribute):
            return []
        by_module = self.program.by_module
        return [(by_module[module], node.attr) for module in sorted(self.modules_at(rel, node.value)) if module in by_module]

    def runs(self, rel, node):
        """Every node that runs with `node` (a module or a function), but
        no annotation. Of a definition in module code or in a class there,
        only its decorators, defaults and class body run with it."""
        inside = isinstance(node, FUNCTIONS)
        todo = list(node.body)
        while todo:
            n = todo.pop()
            if isinstance(n, ast.If) and self.never(rel, n):
                todo.extend(n.orelse)
                continue
            yield n
            if isinstance(n, FUNCTIONS):
                todo.extend([*n.decorator_list, *n.args.defaults, *(d for d in n.args.kw_defaults if d is not None)])
                if inside:
                    todo.extend(n.body)
                continue
            for field, value in ast.iter_fields(n):
                if field in ("annotation", "type_params") or isinstance(n, ast.TypeAlias):
                    continue
                todo.extend(v for v in (value if isinstance(value, list) else [value]) if isinstance(v, ast.AST))

    def never(self, rel, node):
        """Whether the body of an `if` does not run: the main guard of a
        file that is not the entry, `if TYPE_CHECKING:`."""
        if Extractor.is_main_guard(node):
            return self.entry is not None and rel != self.entry
        return self.scopes[rel].dotted(node.test) == ("std", "typing", "TYPE_CHECKING")

    def load(self, rel):
        if rel is not None and rel not in self.loaded:
            self.loaded.add(rel)
            self.todo.append((rel, self.program.trees[rel]))
            if self.everything:
                self.reach_module(rel)

    def read(self, rel, n):
        program = self.program
        if isinstance(n, (ast.Import, ast.ImportFrom)):
            self.load_imports(rel, n)
        elif isinstance(n, ast.Name) and isinstance(n.ctx, ast.Load):
            self.module_value(rel, n)
            if n.id in NAMELESS_CALLS and self.builtin(rel, n):
                self.reach_all()
            elif (rel, n.id) in self.functions or (rel, n.id) in self.classes or n.id in self.scopes[rel].project or rel in self.stars:
                if not program.bound_here_at(rel, n, n.id):
                    self.name(rel, n.id)
        elif isinstance(n, ast.Attribute):
            self.module_value(rel, n)
            found = self.members(rel, n)
            if found:
                self.through[id(n)] = found
                for file, name in found:
                    self.name(file, name)
            elif n.attr == "__dict__":
                self.reach_all()
            else:
                self.attribute(n.attr)
        elif isinstance(n, ast.Call):
            self.read_by_name(rel, n)
        elif isinstance(n, FUNCTIONS):
            # The decorator may keep the function and call it later.
            if id(n) in self.defined and any(decorator_name(d) not in QUIET_DECORATORS for d in n.decorator_list):
                self.function(rel, n)
        elif isinstance(n, ast.MatchClass):
            for attr in n.kwd_attrs:
                self.attribute(attr)

    def module_value(self, rel, node):
        """A module as a value (`m = util`, `run(util)`): what is taken
        from it is not followed, so all of it counts."""
        if not isinstance(self.program.parents(rel).get(id(node)), ast.Attribute):
            for module in sorted(self.modules_at(rel, node)):
                if module in self.program.by_module:
                    self.reach_module(self.program.by_module[module])

    def read_by_name(self, rel, call):
        """`getattr(x, "name")`, `attrgetter("name")`: the attribute, or
        everything when the name is computed."""
        target = call.func.attr if isinstance(call.func, ast.Attribute) else getattr(call.func, "id", None)
        if target in ("getattr", "hasattr"):
            given = call.args[1:2]
        elif target in ("attrgetter", "methodcaller"):
            given = call.args if target == "attrgetter" else call.args[:1]
        else:
            return
        if not given or any(isinstance(a, ast.Starred) for a in call.args):
            self.reach_all()
        for a in given:
            if isinstance(a, ast.Constant) and isinstance(a.value, str):
                for part in a.value.split("."):
                    self.attribute(part)
            else:
                self.reach_all()

    def builtin(self, rel, n):
        """Whether the name `n` is Python's own there."""
        scope = self.scopes[rel]
        return (
            n.id not in scope.std and n.id not in scope.project and not self.program.module_bindings(rel).get(n.id)
            and not self.program.bound_here_at(rel, n, n.id)
        )

    def load_imports(self, rel, n):
        """Loads the project modules an import runs, the packages above
        them too."""
        program = self.program
        if isinstance(n, ast.Import):
            names = [(a.name, 0) for a in n.names]
        else:
            names = [(n.module, n.level), *(((f"{n.module}." if n.module else "") + a.name, n.level) for a in n.names if a.name != "*")]
        for name, level in names:
            parts = (name or "").split(".")
            for i in range(1, len(parts) + 1):
                self.load(program.resolve_module(".".join(parts[:i]) or None, rel, level))

    def name(self, rel, name):
        """Reaches what module `rel` means by `name`, also through its
        imports. Each name is followed once."""
        todo = [(rel, name)]
        while todo:
            rel, name = todo.pop()
            if (rel, name) in self.followed or name is None:
                continue
            self.followed.add((rel, name))
            for function in self.functions.get((rel, name), ()):
                self.function(rel, function)
            for each in self.classes.get((rel, name), ()):
                self.reach_class(rel, each)
            todo.extend((source, name) for source in self.by_star(rel, name))
            if name in self.scopes[rel].project:
                todo.append(self.scopes[rel].project[name])

    def function(self, rel, node):
        if id(node) not in self.seen:
            self.seen.add(id(node))
            self.todo.append((rel, node))

    def reach_class(self, rel, node):
        if id(node) in self.named:
            return
        self.named[id(node)] = (rel, node)
        called = rel in self.whole or self.called_from_outside(rel, node)
        for name, methods in self.methods[id(node)].items():
            # Python calls `__len__` or an enum's `_missing_` itself.
            if called or name in self.attributes or name.startswith("_") and name.endswith("_"):
                for method in methods:
                    self.member(rel, method)

    def member(self, rel, node):
        """A method, or a class inside a class."""
        if isinstance(node, ast.ClassDef):
            self.reach_class(rel, node)
        else:
            self.function(rel, node)

    def called_from_outside(self, rel, node):
        """Whether a base that is no class of the project may call the
        class's methods (`json.JSONEncoder` its `default`), also the base
        of a base."""
        tried = {id(node)}
        todo = [(rel, node)]
        while todo:
            rel, node = todo.pop()
            if id(node) in self.inside:
                continue
            for b in node.bases:
                b = b.value if isinstance(b, ast.Subscript) else b
                found = self.scopes[rel].dotted(b)
                if found and found[0] == "std":
                    if found[1] not in ("abc", "typing", "enum"):
                        return True
                    continue
                names = [(rel, b.id)] if isinstance(b, ast.Name) else self.members(rel, b)
                own = [each for place in names for each in all_reached(place, self.next_classes, self.classes_found)]
                if not own and found is None:
                    return True
                todo.extend(each for each in own if id(each[1]) not in tried)
                tried.update(id(each) for _, each in own)
        self.inside |= tried
        return False

    def next_classes(self, place):
        """(file, class) for the classes that a module means by a name."""
        rel, name = place
        source, other = self.scopes[rel].project.get(name, (None, None))
        onward = [(source, other)] * (other is not None) + [(star, name) for star in self.by_star(rel, name)]
        return {(rel, each) for each in self.classes.get(place, ())}, onward

    def attribute(self, name):
        if name in self.attributes:
            return
        self.attributes.add(name)
        for owner in self.owners.get(name, ()):
            if id(owner) in self.named:
                for method in self.methods[id(owner)][name]:
                    self.member(self.named[id(owner)][0], method)

    def reach_all(self):
        """Every definition of the modules that are loaded, now or later:
        no computed name finds one of a file nothing imports."""
        if self.everything:
            return
        self.everything = True
        for rel in sorted(self.loaded):
            self.reach_module(rel)

    def reach_module(self, rel):
        """Every definition of the module, and every method."""
        if rel in self.whole:
            return
        self.whole.add(rel)
        for (file, _), functions in self.functions.items():
            for function in functions if file == rel else ():
                self.function(rel, function)
        for (file, _), classes in self.classes.items():
            for each in classes if file == rel else ():
                self.named.pop(id(each), None)
                self.reach_class(rel, each)


def root_of(e):
    """`a` of `a.b.c`."""
    while isinstance(e, ast.Attribute):
        e = e.value
    return e


def steps_of(e):
    """`a` and ["b", "c"] of `a.b.c`."""
    names = []
    while isinstance(e, ast.Attribute):
        names.append(e.attr)
        e = e.value
    return e, names[::-1]


class OutsideUses:
    """What the converted program would not have, in the code the entry
    point reaches (issue #271): names of standard modules and packages the
    runtime lacks, project modules that are not there, code made while the
    program runs, and constructs whose loss no compile error shows.
    `convert` stops for them before any model call. The marks on the
    imports and constructs themselves stay notes."""

    def __init__(self, program, scopes, entry, system):
        self.program = program
        self.scopes = scopes
        self.reach = Reach(program, scopes, entry)
        self.system = system
        self.found = set()
        self.imports = {}  # file -> what `imported` gives for it
        self.names_given = {}  # (file, name, by a star) -> what `given` gives for it
        self.named_values = {}  # file -> (the function around, name) -> the names it is set to
        self.values_read = {}  # a name of the source -> what `values_at` gives for it
        # Every folder and module name of the project: an import of one of
        # these that finds no file is no package.
        self.own = {part for rel in program.files for part in rel[: -len(".py")].split("/")}

    def find(self):
        self.files_changed = {
            (u["file"], u["line"]) for u in self.program.unsupported if u["construct"].startswith(FILE_OPERATION_OUTSIDE_V1)
        }
        for rel, n in self.reach.nodes:
            if isinstance(n, (ast.Import, ast.ImportFrom)):
                self.statement(rel, n)
            elif isinstance(n, ast.Name) and isinstance(n.ctx, ast.Load):
                given = self.given(rel, n.id)
                if given and not self.program.bound_here_at(rel, n, n.id):
                    for what in given:
                        self.use(rel, n, what)
                elif n.id in CODE_CALLS and self.reach.builtin(rel, n):
                    self.add(rel, n, "run_time_code", n.id)
            elif id(n) in self.reach.through:
                # `util.random.randint()`: what `util` imports.
                for what in {what for each in self.reach.through[id(n)] for what in self.given(*each)}:
                    self.use(rel, n, what)
            elif isinstance(n, (*FUNCTIONS, ast.ClassDef)):
                self.own_decorators(rel, n)
            replaced = self.replaced(rel, n)
            if replaced is not None:
                self.add(rel, n, "construct", replaced)
            maker = self.failing_maker(rel, n)
            if maker is not None:
                self.add(rel, n, "construct", f"defaultdict({maker})")
        for rel, n, what in self.system.missing:
            if id(n) in self.reach.ids and self.replaced(rel, n) is None:
                self.add_std(rel, n, what)
        for rel, node in self.reach.named.values():
            if rel in self.reach.loaded:
                self.class_constructs(rel, node)
        return [{"file": f, "line": line, "kind": kind, "name": name} for f, line, kind, name in sorted(self.found)]

    def replaced(self, rel, n):
        """`json.dumps = ..` for a node that puts another value in a name of
        a standard module or takes it away (issue #229): the converted
        program calls the runtime's (`print` writes to the real `sys.stdout`,
        review of PR #332). It is the one reason given for the node."""
        if isinstance(n, ast.Attribute) and not isinstance(n.ctx, ast.Load):
            of, name = n.value, n.attr
        elif attribute_set_of(n) is not None:
            of, name = n.args[0], literal_of(n.args[1]) if len(n.args) > 1 else None
        else:
            return None
        kind, module, inner = self.standard_name(rel, of) or (None, None, None)
        if (kind, inner) == ("builtin", "__builtins__"):
            module, inner = inner, None
        elif kind != "std" or (module or "").split(".")[0] not in sys.stdlib_module_names or (module, inner, name) in SET_WITHOUT_EFFECT:
            return None
        what = ".".join(filter(None, (module, inner, name if isinstance(name, str) else None)))
        taken_away = isinstance(getattr(n, "ctx", None), ast.Del) or isinstance(n, ast.Call) and len(n.args) < 3
        return f"del {what}" if taken_away else f"{what} = .."

    def standard_name(self, rel, of):
        """What `of` is as a name of a standard module or a builtin, also by
        way of a variable set to one: `s.stdout` after `s = sys` (issue
        #315). One value of the variable is enough. Each comes with the names
        that follow it: every step of a chain of variables adds some."""
        work = [(of, ())]
        for of, after in work:
            root, names = steps_of(of)
            if not isinstance(root, ast.Name):
                continue
            names = (*names, *after)
            here, values = self.values_at(rel, root)
            found = None if here else self.scopes[rel].dotted_by(root, names)
            if found and (found[0] == "std" or found == ("builtin", None, "__builtins__")):
                return found
            work += [(value, names) for value in values if len(work) < 64]
        return None

    def values_at(self, rel, root):
        """Whether a function around the name has a variable of it, and the
        names that the variable is set to."""
        if id(root) not in self.values_read:
            here = self.program.bound_here_at(rel, root, root.id)
            around = [id(each) for each, _, _ in self.program.around(rel, root) if isinstance(each, FUNCTION_NODES)]
            found = (self.values_named(rel).get((function, root.id)) for function in (around[-1:] if here else [*around[::-1], None]))
            self.values_read[id(root)] = here, next(filter(None, found), ())
        return self.values_read[id(root)]

    def values_named(self, rel):
        """The assignments of a file that give a variable a name or an
        attribute: (the function around, variable) -> the values."""
        if rel not in self.named_values:
            found = self.named_values[rel] = {}
            for n in ast.walk(self.program.trees[rel]):
                if not isinstance(n, (ast.Assign, ast.AnnAssign, ast.NamedExpr)) or n.value is None:
                    continue
                for target in n.targets if isinstance(n, ast.Assign) else [n.target]:
                    for t, value in paired(target, n.value):
                        if isinstance(t, ast.Name) and isinstance(root_of(value), ast.Name):
                            around = [id(each) for each, _, _ in self.program.around(rel, t) if isinstance(each, FUNCTION_NODES)]
                            found.setdefault((around[-1] if around else None, t.id), []).append(value)
        return self.named_values[rel]

    def failing_maker(self, rel, n):
        """`make` for `defaultdict(make)`, or for `defaultdict(partial(make,
        1))`, with a function of the project that can raise or a class whose
        `__init__` can (issue #237): its error comes out of `d[key]`, where
        the runtime has none to give."""
        if not isinstance(n, ast.Call) or not n.args:
            return None
        scope, maker = self.scopes[rel], n.args[0]
        while isinstance(maker, ast.Call) and maker.args and scope.dotted(maker.func) == ("std", "functools", "partial"):
            maker = maker.args[0]
        if not isinstance(maker, (ast.Name, ast.Attribute)):
            return None
        if scope.dotted(n.func) != ("std", "collections", "defaultdict") or self.program.bound_here_at(rel, n.func, getattr(n.func, "id", "")):
            return None
        found = scope.dotted(maker)
        made = found[1:] if found and found[0] == "project" else (rel, getattr(maker, "id", None))
        unit = self.program.units.get(made) or self.program.units.get(self.program.inherited(made, "__init__"))
        return made[1] if unit is not None and unit.raises else None

    def add(self, rel, node, kind, name):
        # The text of a decorator is as long as the source makes it.
        name = name if len(name) <= EXCERPT_CHARS else f"{name[:EXCERPT_CHARS]}..."
        self.found.add((rel, node.lineno, kind, name))

    def add_std(self, rel, node, name):
        # A change of a file stops under its own reason.
        if (rel, node.lineno) not in self.files_changed or tuple(name.rsplit(".", 1)) not in STD_CHANGES_OUTSIDE_V1:
            self.add(rel, node, "standard", name)

    def given(self, rel, name):
        """What `name` of module `rel` is that comes from no module of the
        project, also where another module of it imports that: `from util
        import random`, `from common import *`."""
        return all_reached((rel, name, False), self.next_given, self.names_given)

    def next_given(self, place):
        rel, name, starred = place
        # `SystemCalls` reads the `os` a file imports itself and marks the
        # one it takes by name; what comes with a star is left to here.
        found = {what for what in self.imports_of(rel).get(name, ()) if starred or what.split(".")[0] not in SYSTEM_MODULES}
        onward = []
        if name in self.scopes[rel].project:
            source, other = self.scopes[rel].project[name]
            onward = [(source, other, starred)] * (other is not None)
        elif not found and not self.program.module_bindings(rel).get(name):
            onward = [
                (source, name, True) for source in self.reach.by_star(
                    rel, name, lambda star: self.program.gives_with_star(star, name), lambda star: name in self.imports_of(star))
            ]
        return found, onward

    def imports_of(self, rel):
        if rel not in self.imports:
            self.imports[rel] = self.imported(rel)
        return self.imports[rel]

    def imported(self, rel):
        """Name -> what it is, for the imports of no project module that
        are outside the v1 range."""
        found = {}
        for n in ast.walk(self.program.trees[rel]):
            if isinstance(n, ast.Import):
                names = [(a.name, a.asname or a.name.split(".")[0], a.name if a.asname else a.name.split(".")[0]) for a in n.names]
            elif isinstance(n, ast.ImportFrom) and not n.level:
                names = [(n.module, a.asname or a.name, f"{n.module}.{a.name}") for a in n.names if a.name != "*"]
            else:
                continue
            for module, local, what in names:
                top = module.split(".")[0]
                if top not in SUPPORTED_MODULES and not self.project(rel, module, what):
                    found.setdefault(local, set()).add(what)
        return found

    def project(self, rel, module, what):
        """Whether an absolute import means the project: a file of it, or
        a name of its own that no file answers (`statement` marks that)."""
        top = module.split(".")[0]
        return (
            any(self.program.resolve_module(name, rel, 0) is not None for name in (module, what))
            or top not in sys.stdlib_module_names and top in self.own
        )

    def statement(self, rel, n):
        """An import that runs: a project module that is not there, and
        `from tkinter import *`, whose names cannot be told. That of a
        module of the v1 range stays a note, as its names do."""
        resolve = self.program.resolve_module
        if isinstance(n, ast.Import):
            for a in n.names:
                top = a.name.split(".")[0]
                if resolve(a.name, rel, 0) is None and top not in sys.stdlib_module_names and top in self.own:
                    self.add(rel, n, "project_module", a.name)
            return
        spec = "." * n.level + (n.module or "")
        top = (n.module or "").split(".")[0]
        own = n.level > 0 or top not in sys.stdlib_module_names and top in self.own
        if resolve(n.module, rel, n.level) is not None:
            return
        if own:
            for a in n.names:
                if a.name == "*" or resolve(f"{n.module}.{a.name}" if n.module else a.name, rel, n.level) is None:
                    self.add(rel, n, "project_module", spec if n.module else spec + a.name)
        elif n.module in SYSTEM_MODULES and any(a.name == "*" for a in n.names):
            self.add(rel, n, "star_import", f"{n.module}.*")
        elif top not in SUPPORTED_MODULES and any(a.name == "*" for a in n.names):
            self.add(rel, n, "standard" if top in sys.stdlib_module_names else "package", f"{n.module}.*")

    def use(self, rel, name, what):
        """The use of `what` that `name` starts: `datetime.date.today`."""
        parents = self.program.parents(rel)
        node = name
        while isinstance(parents.get(id(node)), ast.Attribute):
            node = parents[id(node)]
            what = f"{what}.{node.attr}"
        if ".".join(what.split(".")[:2]) in PLAIN_NAMES or self.computes(rel, node, what) or self.replaced(rel, node) is not None:
            return
        if what in SYSTEM_FUNCTIONS or what in self.system.folder_calls():
            # `given` leaves to `SystemCalls` what no star brought.
            self.add(rel, name, "star_import", what)
        elif what.split(".")[0] in sys.stdlib_module_names:
            self.add_std(rel, name, what)
        else:
            self.add(rel, name, "package", what)

    def computes(self, rel, node, what):
        """Whether the use `node` of `what` only computes. Where the rules
        have to see more than the name, only the form they read counts: a
        call of a function that changes its argument, `attrgetter("name")`,
        and `date(..)`, a check of a type or a type (`list[date]`), since
        another name for `date` may be asked for `today` later. A base class
        is more than that."""
        module, _, name = what.partition(".")
        first, *rest = name.split(".")
        parents = self.program.parents(rel)
        parent = parents.get(id(node))
        if first not in COMPUTING_NAMES.get(module, ()) or isinstance(parent, ast.ClassDef):
            return False
        called = isinstance(parent, ast.Call) and parent.func is node
        if first in CHANGING_FUNCTIONS.get(module, ()):
            return called and self.program.changes_argument(self.scopes[rel], parent)
        if first == "attrgetter":
            return called and first == (node.attr if isinstance(node, ast.Attribute) else node.id)
        if name != "date":
            return first != "date" or not CLOCK_NAMES & set(rest)
        while isinstance(parent, (ast.Tuple, ast.List)):
            node, parent = parent, parents.get(id(parent))
        checked = isinstance(parent, ast.Call) and isinstance(parent.func, ast.Name) and parent.func.id in ("isinstance", "issubclass")
        typed = isinstance(parent, ast.BinOp) or isinstance(parent, ast.Subscript) and parent.slice is node
        return called or checked or typed or isinstance(parent, ast.Compare)

    def own_decorators(self, rel, node):
        """Decorators of the project's own on what module code defines:
        the converted callers would call the function without them."""
        if isinstance(node, FUNCTIONS) and id(node) not in self.reach.defined:
            return
        for d in node.decorator_list:
            target = d.func if isinstance(d, ast.Call) else d
            root = target
            while isinstance(root, ast.Attribute):
                root = root.value
            if decorator_name(d) not in QUIET_DECORATORS and not (isinstance(root, ast.Name) and root.id in self.scopes[rel].std):
                self.add(rel, d, "construct", f"@{ast.unparse(target)}")

    def class_constructs(self, rel, node):
        """What makes a class answer in ways its struct does not."""
        scope = self.scopes[rel]
        for kw in node.keywords:
            if kw.arg == "metaclass" and scope.dotted(kw.value) != ("std", "abc", "ABCMeta"):
                self.add(rel, node, "construct", f"metaclass={ast.unparse(kw.value)}")
        names = [ast.unparse(b.value if isinstance(b, ast.Subscript) else b).split(".")[-1] for b in node.bases]
        enum = any(name in ("Enum", "IntEnum", "StrEnum", "Flag", "IntFlag") for name in names)
        given = [n for n in names if n not in PLAIN_BASES | {"object"} and not (enum and n in ("str", "int", "float"))]
        if len(given) > 1:
            self.add(rel, node, "construct", f"class {node.name}({', '.join(given)})")
        for name, methods in self.reach.methods[id(node)].items():
            if name in DYNAMIC_ATTRIBUTES:
                self.add(rel, methods[0], "construct", f"{node.name}.{name}")
        for member in node.body:
            if isinstance(member, ast.Assign):
                for t in member.targets:
                    if isinstance(t, ast.Name) and t.id in DYNAMIC_ATTRIBUTES:
                        self.add(rel, member, "construct", f"{node.name}.{t.id}")


# ---------------------------------------------------------------- main


def makes_date(call, name):
    """Whether `date(2024, 1, 2)`, or the class method `name` of `date`, is
    given only literals and they are a date: it cannot raise. It is called to
    see, so only for a name in `RAISING_CALLS`, not any that the source has."""
    if call.keywords or not all(isinstance(a, ast.Constant) for a in call.args):
        return False
    make = datetime.date if name == "date" else getattr(datetime.date, name)
    try:
        return isinstance(make(*(a.value for a in call.args)), datetime.date)
    except Exception:
        return False


def nonzero_number(e):
    """A number literal other than zero (`2`, `-2`, `0.5`): dividing by
    it cannot raise ZeroDivisionError."""
    if isinstance(e, ast.UnaryOp) and isinstance(e.op, (ast.USub, ast.UAdd)):
        e = e.operand
    return isinstance(e, ast.Constant) and type(e.value) in (int, float) and e.value != 0


def main(argv):
    args = argv[1:]
    observed_path = None
    if "--observed" in args:
        i = args.index("--observed")
        if i + 1 >= len(args):
            fail("--observed needs a file")
        observed_path = args[i + 1]
        args = args[:i] + args[i + 2:]
    entry = None
    if "--entry" in args:
        i = args.index("--entry")
        if i + 1 >= len(args):
            fail("--entry needs a file of the source folder")
        entry = args[i + 1]
        args = args[:i] + args[i + 2:]
    if len(args) != 1:
        fail("usage: extract.py <src> [--observed <file>] [--entry <file>]")
    if os.path.islink(args[0]):
        fail(f"links are not supported: {args[0]}")
    root = os.path.realpath(args[0])
    if not os.path.isdir(root):
        fail(f"not a folder: {root}")
    program = Program(root)
    extractor = Extractor(program)
    scopes = program.scopes = {rel: extractor.bind_names(rel) for rel in program.files}
    for rel, scope in scopes.items():
        extractor.bind_imports(rel, scope)
    rebinds = extractor.outside_rebinds()
    modules = [extractor.module(rel, scopes[rel]) for rel in program.files]
    extractor.mark_outside_rebinds(rebinds)
    for item, value, scope, types in program.inferred:
        item["ty"] = extractor.infer(value, scope, types)
    extractor.class_states(scopes)
    extractor.mark_copied_globals()
    extractor.loosen_globals()
    # A pattern of a class body is a static of the module (issue #182).
    for pattern in program.patterns.values():
        if "class" in pattern:
            item = program.classes.get((pattern["file"], pattern["class"]))
            if item is not None:
                item["fields"] = [f for f in item["fields"] if f["name"] != pattern["name"]]
    extractor.link_errors()
    extractor.own_values(scopes)
    extractor.analyze(scopes, modules)
    extractor.settle_in_place(type_aliases(modules))
    extractor.fixpoints()
    program.function_values.finish()
    if observed_path is not None:
        try:
            with open(observed_path, encoding="utf-8") as handle:
                data = json.load(handle)
        except (OSError, ValueError) as exc:
            fail(f"cannot read the observed types: {exc}")
        apply_observations(program, Observed(program, data), scopes, modules)
        if extractor.settle_in_place(type_aliases(modules)):
            extractor.fixpoints()
    extractor.settle_own_values()
    extractor.mark_in_order(scopes)
    extractor.keep_together(modules)
    extractor.mark_names_inside(modules, scopes)
    inputs = program.builtin_lines("input")
    # After the observations: they fill the types the hints leave open.
    if extractor.settle_in_place(type_aliases(modules), last=True):
        extractor.fixpoints()
    program.function_values.check()
    float_sums = FloatSums(program, scopes, type_aliases(modules)).find()
    system = SystemCalls(program, scopes)
    system_calls = system.find()
    outside_uses = OutsideUses(program, scopes, entry, system).find()
    program.unsupported.sort(key=lambda u: (u["file"], u["line"], u["column"]))
    out = {
        "schema_version": SCHEMA_VERSION,
        "lang": "python",
        "frontend": f"python {sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}",
        "modules": modules,
        "unsupported": program.unsupported,
    }
    if program.notes:
        out["notes"] = program.notes
    if program.regex_helper_calls:
        out["regex_helper_calls"] = [{"file": f, "line": n} for f, n in sorted(program.regex_helper_calls)]
    if program.patterns:
        out["regex_patterns"] = [program.patterns[at] for at in sorted(program.patterns)]
    if system_calls:
        out["system_calls"] = system_calls
    if outside_uses:
        out["outside_uses"] = outside_uses
    if float_sums:
        out["float_sums"] = float_sums
    if inputs:
        out["inputs"] = inputs
    sys.stdout.write(json_text(out) + "\n")


if __name__ == "__main__":
    main(sys.argv)
