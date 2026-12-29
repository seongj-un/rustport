"""rustport's static facts for `suggest` and `convert --partial`
(docs/partial.md).

    python3 -I -B partial_facts.py <src>

Reads every .py file under <src> with `ast` only (no project code runs) and
prints one JSON object: per function its place, size, decorators,
parameters, the project functions it calls (resolved through the file's
imports), the outside modules and builtins it names, the module-level state
it reads or changes, the parameters it changes in place, and its shape
(method, generator, async, variadic, one-line `def`). Rust judges these
(`src/partial/suggest.rs`); this file only reports them.

Every lookup goes through tables built once per module, and a chain of
attributes is read once from its outermost node, so a file of 2000
functions with one name, a chain of 2000 calls or 2000 times the same
pattern reads in linear time (tests/partial_py.rs).
"""

import ast
import builtins
import collections
import gc
import itertools
import json
import os
import re
import sys

# `python3 -I` leaves the folder of the script out.
sys.path.insert(0, os.path.dirname(os.path.realpath(__file__)))
from source_dirs import is_source_dir, shown_dir

MAX_FILE_BYTES = 1 << 20
MAX_FILES = 5000
# A surrogate code point (`"\ud800"`): a Python str may hold one, no Rust
# `String` and no JSON text does (issue #135, as in extract.py).
SURROGATE = re.compile("[\ud800-\udfff]")

# Method names that change the object they are called on.
MUTATING_METHODS = frozenset({
    "append", "extend", "insert", "remove", "pop", "clear", "sort", "reverse",
    "add", "discard", "update", "setdefault", "popitem", "difference_update",
    "intersection_update", "symmetric_difference_update", "appendleft",
    "extendleft", "popleft", "rotate", "__setitem__", "__delitem__",
})

BUILTIN_NAMES = frozenset(dir(builtins))


# Standard functions that change their first argument in place.
MUTATING_FUNCTIONS = {
    "heapq": frozenset({"heappush", "heappop", "heapify", "heapreplace", "heappushpop"}),
    "bisect": frozenset({"insort", "insort_left", "insort_right"}),
    "random": frozenset({"shuffle"}),
}

# Annotations of values `+=` cannot change in place.
IMMUTABLE_HINTS = frozenset({"int", "float", "complex", "bool", "str", "bytes", "tuple", "frozenset", "None"})

# Calls that read, write or end the program when a module's top-level
# value runs them at import (`runs_at_import`). Narrower than suggest's
# I/O reasons on purpose: `logging.getLogger(__name__)`, `re.compile(..)`
# or `argparse.ArgumentParser()` at the top of a script runs nothing of
# the program (Momus's third review of PR #84).
IMPORT_IO_BUILTINS = frozenset({"open", "print", "input", "exit", "quit", "breakpoint", "help"})
IMPORT_IO_MODULES = frozenset({"subprocess", "socket", "shutil", "sqlite3", "urllib", "http", "requests",
                               "httpx", "smtplib", "ftplib", "webbrowser"})
IMPORT_IO_FUNCTIONS = frozenset({("sys", "exit"), ("os", "_exit"), ("os", "system"), ("os", "popen"),
                                 ("os", "kill"), ("os", "fork")})
IMPORT_IO_METHODS = frozenset({"read", "readline", "readlines", "write", "writelines", "read_text",
                               "write_text", "read_bytes", "write_bytes", "parse_args"})

# `@dataclass(...)` options the rules read (constants only).
DATACLASS_OPTIONS = frozenset({"init", "repr", "eq", "order", "unsafe_hash", "frozen", "match_args",
                               "kw_only", "slots", "weakref_slot"})
# Methods that change how an instance is made, stored, read or copied: an
# instance of a class with one is not its fields alone, so it does not
# cross the boundary as them.
INSTANCE_HOOKS = frozenset({"__init__", "__post_init__", "__new__", "__setattr__", "__delattr__",
                            "__getattr__", "__getattribute__", "__init_subclass__", "__set_name__",
                            "__getstate__", "__setstate__", "__reduce__", "__reduce_ex__", "__copy__",
                            "__deepcopy__"})
# Methods Python runs when an object's attribute is read, stored to or
# deleted: a method of a class with one runs it wherever it touches its
# object (`self.base`), which no fact names (issue #108).
ACCESS_HOOKS = frozenset({"__getattribute__", "__getattr__", "__setattr__", "__delattr__"})
# What making an instance runs (`Tally()` runs `Tally.__init__`), as
# `makes` lists them.
CONSTRUCTOR_HOOKS = ("__new__", "__init__", "__post_init__")
# Classes one class's bases are walked through for those; past it `makes`
# holds MAKES_UNKNOWN, which no function is (its effects not known).
MAX_MADE_BASES = 64
MAKES_UNKNOWN = "*"
# The keywords of `json.load`/`loads` and `JSONDecoder` that it calls.
JSON_HOOKS = ("object_hook", "object_pairs_hook", "parse_float", "parse_int", "parse_constant", "cls")
# Builtins and outside functions that call what they are handed, by their
# own name (`called_args` follows the name the code calls them by to it),
# with the argument positions and keywords holding it (`map(f, xs)`,
# `sorted(xs, key=f)`, `functools.reduce(f, xs)`, `operator.call(f, x)`);
# `sort` is any object's (`xs.sort(key=f)`). Argus's fourth review of PR
# #97: `map(self.emit, [k])` called `print` where no fact looked.
CALLING_ARGS = {
    "map": ((0,), ()), "filter": ((0,), ()), "iter": ((0,), ()),
    "sorted": ((), ("key",)), "min": ((), ("key",)), "max": ((), ("key",)),
    "reduce": ((0,), ("function",)), "starmap": ((0,), ()), "filterfalse": ((0,), ()),
    "takewhile": ((0,), ()), "dropwhile": ((0,), ()), "groupby": ((1,), ("key",)),
    "accumulate": ((1,), ("func",)), "defaultdict": ((0,), ()),
    "nsmallest": ((2,), ("key",)), "nlargest": ((2,), ("key",)), "merge": ((), ("key",)),
    "bisect": ((), ("key",)), "bisect_left": ((), ("key",)), "bisect_right": ((), ("key",)),
    "insort": ((), ("key",)), "insort_left": ((), ("key",)), "insort_right": ((), ("key",)),
    "sort": ((), ("key",)),
    "call": ((0,), ()),
    # `re.sub(pattern, repl, s)` calls `repl` for each match; `json` calls
    # its hooks for each value.
    "sub": ((1,), ("repl",)), "subn": ((1,), ("repl",)),
    "dump": ((), ("default", "cls")), "dumps": ((), ("default", "cls")),
    "load": ((), JSON_HOOKS), "loads": ((), JSON_HOOKS),
    "JSONEncoder": ((), ("default",)), "JSONDecoder": ((), JSON_HOOKS),
}
# The same for a method of these names on an object no import names, with
# at least this many positional arguments: a compiled pattern's
# `p.sub(repl, s)` (a project `v.sub(w)` passes one).
CALLING_METHOD_ARGS = {"sub": ((0,), ("repl",), 2), "subn": ((0,), ("repl",), 2)}
# Longest string annotation read as a type (`"Point"`).
MAX_STRING_ANNOTATION = 200
# A class and the classes its fields name, at most (`Facts.near`).
MAX_NEAR_CLASSES = 64
# Method lookups for one function's attribute names (`Facts.method_calls`):
# past them its methods are not known, and suggest leaves it out. 2000
# classes with a method of one name, each called, stay linear.
MAX_METHOD_CHECKS = 256
# Methods of base classes one function's calls list (`self.emit(k)` with
# `emit` only in the bases), at most: 7 is the most in 16968 functions of
# the standard library and pip's packages.
MAX_INHERITED_CALLS = 32
# The attribute names a value of a builtin container or text type has. A
# method name used on an object no static fact settles counts against the
# function only when no such value has it: `counts.get`, `w.strip()`,
# `", ".join` are judged at each call by what the cases called there
# (`deferred`). Counting them made a function unresolved wherever any
# project class defined `get` or `join` (Momus's review of PR #95, issue
# #96: 35% of a real project's functions). Numbers, `range`, `slice` and
# `memoryview` are left out: their `start`, `stop`, `release` are common
# names of project methods with effects (Momus's review of PR #97).
BUILTIN_VALUE_TYPES = (str, bytes, bytearray, list, dict, set, frozenset, tuple)
BUILTIN_ATTRS = frozenset(name for kind in BUILTIN_VALUE_TYPES for name in dir(kind))
# Expressions whose value is a literal or a builtin container the
# expression makes itself (no call of anything but builtin values').
LITERAL_NODES = (ast.Constant, ast.JoinedStr, ast.List, ast.Tuple, ast.Dict, ast.Set, ast.ListComp,
                 ast.SetComp, ast.DictComp, ast.GeneratorExp)
# What a value made of constants alone is built from (`30`, `("a", "b")`,
# `-1`, `60 * 5`): reading it runs no code.
PLAIN_NODES = (ast.Constant, ast.Tuple, ast.List, ast.Set, ast.Dict, ast.UnaryOp, ast.BinOp,
               ast.expr_context, ast.operator, ast.unaryop)
# The values of a class body (`Facts.class_values`) listed by name, the
# rest counted: suggest shows these.
MAX_CLASS_VALUES = 5
# Past this many outside modules, builtins and project functions behind
# one module-level name (`made_by`), what made it is not followed.
MAX_MADE = 64
# Past this many ways a module-level name is bound, what it holds is not
# followed (`Facts.all_ways`).
MAX_WAYS = 8
TOO_MANY_WAYS = ("many", None, None)
# Where a name is looked for first (`Module.answer`): in the module that
# uses it, and in one it is imported from.
OWN_ORDER = ("binding", "function", "class", "state")
MEMBER_ORDER = ("function", "class", "state", "binding")
# Past this many different starts and ends of names put together
# (`Facts.name_source`), any name may be put on a class.
MAX_PARTS = 64
# Nodes of an expression naming an object whose names are listed
# (`dir(self.kind)`) up to which it is told from another's (`object_key`).
MAX_KEY_NODES = 32
# Annotation names whose values are builtin values (a subscript's
# arguments read the same way), and those whose iteration gives values
# of the subscript's first argument.
BUILTIN_HINTS = frozenset({"str", "bytes", "bytearray", "int", "float", "complex", "bool", "list", "dict",
                           "set", "frozenset", "tuple", "None", "List", "Dict", "Set", "FrozenSet", "Tuple",
                           "Optional", "Union"})
ITEM_HINTS = frozenset({"list", "set", "frozenset", "List", "Set", "FrozenSet", "Sequence",
                        "MutableSequence", "Iterable", "Iterator", "Collection", "AbstractSet",
                        "MutableSet", "dict", "Dict", "Mapping", "MutableMapping"})
# Builtins whose call makes a value of a builtin type, whatever they are
# given (`dict(..)`, `sorted(..)`, `len(..)`).
BUILTIN_MAKERS = frozenset({"str", "bytes", "bytearray", "list", "dict", "set", "frozenset", "tuple", "int",
                            "float", "complex", "bool", "sorted", "range", "len", "repr", "ascii", "chr",
                            "ord", "hex", "oct", "bin", "format"})
# Values of these expressions are builtin values.
BUILTIN_VALUE_NODES = (ast.Constant, ast.JoinedStr, ast.List, ast.Tuple, ast.Set, ast.Dict, ast.ListComp,
                       ast.SetComp, ast.DictComp, ast.GeneratorExp)
# Field annotations followed from an own object or annotated parameter
# (`self.mid.leaf.touch()`), at most.
MAX_FIELD_DEPTH = 8
# What binds names in a module's dict (`globals().update(..)`), and the
# builtins that only read one they are handed.
NAMESPACE_WRITES = frozenset({"update", "setdefault", "pop", "popitem", "clear", "__setitem__", "__delitem__",
                              "__ior__"})
NAMESPACE_READERS = frozenset({"__import__", "dict", "list", "sorted", "set", "frozenset", "tuple", "len", "iter",
                               "id", "repr", "str", "print", "eval", "getattr", "hasattr", "isinstance", "type"})
# Attributes every class has whose reading runs none of its code.
CLASS_NAMES = frozenset({"__name__", "__qualname__", "__module__", "__doc__", "__members__", "__slots__"})
# Names every module has without a statement binding them.
MODULE_NAMES = frozenset({"__name__", "__file__", "__doc__", "__package__", "__spec__", "__loader__", "__path__",
                          "__cached__", "__builtins__", "__annotations__", "__dict__", "__class__"})
# Modules whose type names an annotation may use (`typing.List`).
TYPING_MODULES = frozenset({"typing", "collections.abc"})
# What `Facts.hint_kind` and a receiver's kind say for a builtin value.
BUILTIN = "builtin"


def parsed_hint(annotation):
    """A string annotation (`"list[str]"`) parsed, others as they are;
    None for none or one that does not parse."""
    if isinstance(annotation, ast.Constant) and isinstance(annotation.value, str):
        if len(annotation.value) > MAX_STRING_ANNOTATION:
            return None
        try:
            return ast.parse(annotation.value, mode="eval").body
        except (SyntaxError, ValueError):  # ValueError: a surrogate
            return None
    return annotation


def hint_args(subscript):
    """The arguments of a subscript annotation (`dict[str, int]`)."""
    inner = subscript.slice
    return list(inner.elts) if isinstance(inner, ast.Tuple) else [inner]


def is_ellipsis(node):
    return isinstance(node, ast.Constant) and node.value is Ellipsis


# The class of an object no static fact names (`type(t)` of an unhinted
# parameter): some class having the attribute as a class-level name.
UNKNOWN_CLASS = ("*", "*")
# What `Facts.stored_class` says for an object that may be a class.
SOME_CLASS = (None, "?")
# Methods whose first parameter is the class without a decorator.
CLASS_METHODS = frozenset({"__init_subclass__", "__class_getitem__", "__new__"})


def class_of(node):
    """The object whose class `node` is (`type(x)`, `x.__class__`), else
    None."""
    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "type" \
            and len(node.args) == 1 and not node.keywords:
        return node.args[0]
    if isinstance(node, ast.Attribute) and node.attr == "__class__":
        return node.value
    return None


def json_text(value):
    """`value` as JSON, any surrogate left in it (a name `setattr` gives a
    class) written out as the text `\\ud800`."""
    text = json.dumps(value, sort_keys=True, ensure_ascii=False)
    return SURROGATE.sub(lambda m: f"\\\\u{ord(m[0]):04x}", text)


def cut_text(text):
    """`text`, at most 80 characters."""
    return text if len(text) <= 80 else text[:77] + "..."


def source_text(node):
    """`node`'s source; of one nested too deep to write out (a sum of 400
    terms), its kind (`BinOp`), so that one such expression does not stop
    the reading of the whole project."""
    try:
        return ast.unparse(node)
    except RecursionError:
        return type(node).__name__


def short_text(node):
    """`node`'s source (`source_text`), at most 80 characters."""
    return cut_text(source_text(node))


def hook_place(where, name):
    """`where` a hook is put on a class (`Facts.attach_to`), with the
    object's expression written out as `<object>.<name>`; one already
    written out stays."""
    text = where[2]
    return (*where[:2], text if isinstance(text, str) else f"{short_text(text)}.{name}")


def plain_value(node):
    """Whether `node` is made of constants alone (PLAIN_NODES)."""
    return all(isinstance(n, PLAIN_NODES) for n in ast.walk(node))


def object_class(node, me, hinted):
    """The class of object `node` in a function: its own object's (`me`),
    a parameter hinted with a project class (`hinted`), else
    UNKNOWN_CLASS."""
    if isinstance(node, ast.Name):
        if me is not None and me[1] is not None and node.id == me[1]:
            return me[0]
        if node.id in hinted:
            return hinted[node.id]
    return UNKNOWN_CLASS


def method_kind(func):
    """`method`, `static`, `class`, `property` or `setter` (a property's
    setter or deleter) by the method's decorators."""
    kind = "method"
    for d in func.decorator_list:
        if isinstance(d, ast.Name) and d.id in ("staticmethod", "classmethod", "property"):
            kind = {"staticmethod": "static", "classmethod": "class", "property": "property"}[d.id]
        elif isinstance(d, ast.Attribute) and d.attr in ("setter", "deleter", "getter"):
            kind = "setter"
    return kind


def annotation_head(node):
    """The last name of an annotation's outer type: `ClassVar` for
    `typing.ClassVar[int]` or `"ClassVar[int]"`."""
    if isinstance(node, ast.Subscript):
        node = node.value
    if isinstance(node, ast.Name):
        return node.id
    if isinstance(node, ast.Attribute):
        return node.attr
    if isinstance(node, ast.Constant) and isinstance(node.value, str):
        return node.value.split("[")[0].strip().split(".")[-1]
    return None


def module_of(rel):
    """`a/b.py` is `a.b`, `a/__init__.py` is `a`."""
    parts = rel[:-3].split("/")
    if parts[-1] == "__init__":
        parts = parts[:-1]
    return ".".join(parts)


class Project:
    def __init__(self, src):
        self.src = src
        self.files = {}      # rel -> ast.Module
        self.by_module = {}  # dotted name -> rel
        self.packages = set()  # every dotted prefix of a project module
        self.errors = []

    def read(self):
        count = 0

        def unreadable(error):
            # Passed over, its modules would be missing from every fact
            # (issue #145).
            sys.exit(f"partial_facts.py: cannot read the folder {shown_dir(error.filename, self.src)}: {error.strerror}")

        for root, dirs, files in os.walk(self.src, onerror=unreadable, followlinks=False):
            dirs[:] = sorted(d for d in dirs if is_source_dir(d) and not os.path.islink(os.path.join(root, d)))
            for name in sorted(files):
                if not name.endswith(".py"):
                    continue
                path = os.path.join(root, name)
                rel = os.path.relpath(path, self.src).replace(os.sep, "/")
                if SURROGATE.search(rel):
                    # `os.walk` gives the bytes of a name that is not UTF-8
                    # as surrogates; extract.py does not read it either.
                    self.errors.append(f"{rel}: name not UTF-8, not read")
                    continue
                if os.path.islink(path):
                    self.errors.append(f"{rel}: link, not read")
                    continue
                count += 1
                if count > MAX_FILES:
                    self.errors.append(f"more than {MAX_FILES} files; the rest not read")
                    return
                if os.path.getsize(path) > MAX_FILE_BYTES:
                    self.errors.append(f"{rel}: larger than {MAX_FILE_BYTES} bytes, not read")
                    continue
                with open(path, encoding="utf-8") as handle:
                    text = handle.read()
                try:
                    self.files[rel] = ast.parse(text, filename=rel)
                except SyntaxError as e:
                    self.errors.append(f"{rel}:{e.lineno}: syntax error: {e.msg}")
                    continue
                dotted = module_of(rel)
                self.by_module[dotted] = rel
                parts = dotted.split(".")
                for i in range(1, len(parts) + 1):
                    self.packages.add(".".join(parts[:i]))

    def resolve(self, rel, module, level):
        """The dotted module an import names, relative imports resolved;
        None when it climbs above the source folder."""
        if level == 0:
            return module or ""
        base = module_of(rel).split(".") if module_of(rel) else []
        if not rel.endswith("__init__.py"):
            base = base[:-1]
        if level - 1 > len(base):
            return None
        base = base[: len(base) - (level - 1)]
        parts = base + ([module] if module else [])
        return ".".join(p for p in parts if p)


class Module:
    """One file's top-level names: functions, classes, state, imports."""

    def __init__(self, project, rel, tree):
        self.rel = rel
        self.functions = {}   # name -> node
        self.classes = {}     # name -> node
        self.state = {}       # module-level variable -> times bound at top level
        self.values = {}      # module-level variable -> the expressions bound to it
        # local -> ("module", dotted) | ("from", dotted, name) of the
        # project | ("external", root, name, names) of an outside module,
        # the name None for the module itself (`import x as y`), `names`
        # those of CALLING_ARGS its imports give it (`outside_binding`).
        self.bindings = {}
        # local -> each different one an import of the module gives it
        # (`Facts.ways`).
        self.given = {}
        # local -> how many plain `name = value` statements bind it.
        self.plain = {}
        # local -> (dotted module, None) for `import x [as y]`, (module, name)
        # for `from x import name [as y]` of outside modules.
        self.imported = {}
        self.tables = {"binding": self.bindings, "function": self.functions,
                       "class": self.classes, "state": self.state}
        # The names a `def` or `class` of the second reading below binds
        # (what those do is in no record: `Facts.functions`), whether `from
        # x import *` binds others, and the ids of the values a loop goes
        # through or a `with` enters.
        self.hidden, self.stars, self.entered = set(), False, set()
        # First the statements of the module and of its `if`, `try`, `with`,
        # `for` and `while` blocks. Then (`late`) what a loop, a `with`, a
        # `match` or `:=` binds, and the blocks of `match`, `except*` and
        # `async` statements: whether these ran is known least, so where
        # the first reading has an answer for a name they are only more
        # ways (`weak`; `answer`), never in its place. An import they hid
        # took its effects with it (code review of PR #134).
        self.late, self.firm, self.weak = [], None, set()
        for node in tree.body:
            self.top(project, node)
        self.firm = {*self.functions, *self.classes, *self.state, *self.bindings}
        for item in self.late:
            if isinstance(item, tuple):
                self.bind(*item)
            else:
                self.top(project, item)

    def top(self, project, node):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            self.define("function", node)
        elif isinstance(node, ast.ClassDef):
            self.define("class", node)
        elif isinstance(node, ast.Import):
            for alias in node.names:
                if alias.asname:
                    self.bind_module(project, alias.asname, alias.name)
                    self.note_import(alias.asname, (alias.name, None))
                else:
                    top = alias.name.split(".")[0]
                    self.bind_module(project, top, top)
                    self.note_import(top, (top, None))
        elif isinstance(node, ast.ImportFrom):
            dotted = project.resolve(self.rel, node.module, node.level)
            for alias in node.names:
                if alias.name == "*":
                    self.stars = True
                    continue
                local = alias.asname or alias.name
                if dotted is not None and (node.level > 0 or dotted in project.packages):
                    self.give(local, ("from", dotted, alias.name))
                else:
                    self.give(local, outside_binding(self.bindings.get(local), node.module, alias.name))
                    self.note_import(local, (node.module or "", alias.name))
        elif isinstance(node, (ast.Assign, ast.AnnAssign, ast.AugAssign)):
            targets = node.targets if isinstance(node, ast.Assign) else [node.target]
            for target in targets:
                if isinstance(target, ast.Name) and not isinstance(node, ast.AugAssign):
                    self.plain[target.id] = self.plain.get(target.id, 0) + 1
                self.bind(stored_names(target), node.value, 2 if isinstance(node, ast.AugAssign) else 1)
        elif isinstance(node, (ast.For, ast.AsyncFor)):
            self.entered.add(id(node.iter))
            self.late.append((list(stored_names(node.target)), node.iter))
        elif isinstance(node, (ast.With, ast.AsyncWith)):
            for item in node.items:
                if item.optional_vars is not None:
                    self.entered.add(id(item.context_expr))
                    self.late.append((list(stored_names(item.optional_vars)), item.context_expr))
        elif isinstance(node, TYPE_ALIAS):
            # `type Row = list[int]`: reading it runs no code.
            self.bind([node.name.id], ast.Constant(value=None))
        # Names bound under a top-level `if` or `try` (fallback imports,
        # `if TYPE_CHECKING:`) are module names too, and so are those `:=`
        # binds in a statement's own expressions (a comprehension's too; of a
        # lambda, a `def` or a `class` those in `run_outside`) and those a
        # `case` pattern takes from what is matched. The `except` blocks
        # come last, as what a name holds is the `else` block's only where
        # none ran.
        stack = (run_outside(node) if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef))
                 else list(ast.iter_child_nodes(node)))[::-1]
        late = isinstance(node, (ast.Match, ast.TryStar, ast.AsyncFor, ast.AsyncWith))
        handlers = []
        while stack or handlers:
            if not stack:
                stack, handlers = [c for h in handlers[::-1] for c in list(ast.iter_child_nodes(h))[::-1]], []
                continue
            child = stack.pop()
            if isinstance(child, ast.stmt):
                if late:
                    self.late.append(child)
                else:
                    self.top(project, child)
            elif isinstance(child, ast.ExceptHandler):
                handlers.append(child)
            elif isinstance(child, ast.Lambda):
                stack.extend(run_outside(child)[::-1])
            else:
                if isinstance(child, ast.NamedExpr):
                    self.late.append((list(stored_names(child.target)), child.value))
                elif isinstance(child, (ast.MatchAs, ast.MatchStar, ast.MatchMapping)):
                    name = child.rest if isinstance(child, ast.MatchMapping) else child.name
                    if name is not None:
                        self.late.append(([name], node.subject))
                stack.extend(list(ast.iter_child_nodes(child))[::-1])

    def bind(self, names, value, times=1):
        """Notes the `names` a statement at the top level binds to `value`
        (None: to none), or to what iterating or entering it gives (`for
        LOG in [getLogger(..)]`, `with hold() as LOG`)."""
        for name in names:
            self.weaken("state", name)
            self.state[name] = self.state.get(name, 0) + times
            if value is not None:
                self.values.setdefault(name, []).append(value)

    def define(self, kind, node):
        """Enters a `def` or `class`: the last one of a name, but none of
        the second reading in place of another's."""
        table = self.tables[kind]
        if self.firm is not None:
            self.hidden.add(node.name)
            if node.name in table:
                return
        self.weaken(kind, node.name)
        table[node.name] = node

    def weaken(self, kind, name):
        """Before the second reading enters `name` in the table of `kind`:
        whether it is only one more way (`answer`). What it binds alone is
        known by it, unless the name is a builtin's or a star import may
        bind it."""
        if self.firm is not None and name not in self.tables[kind] \
                and (name in self.firm or name in BUILTIN_NAMES or self.stars):
            self.weak.add((kind, name))

    def answer(self, name, order):
        """The first of the kinds `order` that binds `name`, None when only
        `weak` ones or none do."""
        for kind in order:
            if name in self.tables[kind] and (kind, name) not in self.weak:
                return kind
        return None

    def beside_star(self, name):
        """Whether the second reading binds `name` and nothing but a star
        import of this module may bind it too. Calling it is an unknown
        call, as without the second reading; reading it is a use of what
        that found (`unbound_name`)."""
        return self.stars and name not in self.firm and name not in BUILTIN_NAMES \
            and any(name in table for table in self.tables.values())

    def note_import(self, local, found):
        if self.firm is None:
            self.imported[local] = found
        else:
            self.imported.setdefault(local, found)

    def bind_module(self, project, local, dotted):
        if dotted in project.packages:
            self.give(local, ("module", dotted))
        else:
            self.give(local, ("external", dotted.split(".")[0], None, set()))

    def give(self, local, binding):
        if self.firm is None or local not in self.bindings:
            self.weaken("binding", local)
            self.bindings[local] = binding
        given = self.given.setdefault(local, {})
        if len(given) <= MAX_WAYS:
            given.setdefault(binding[:3], binding)


def outside_binding(before, module, name):
    """The binding `from module import name` of an outside module gives a
    local that had `before`: with every name of CALLING_ARGS an import gave
    it (`try: from functools import reduce as fold`, `except ImportError:
    from six import reduce_ as fold`), since which one ran is not known."""
    names = before[3] if before is not None and before[0] == "external" else set()
    if name in CALLING_ARGS:
        names.add(name)
    return ("external", (module or "").split(".")[0], name, names)


class ImportScope:
    """A module as a function that imports names in its body sees it: its
    own imports bound as the module's would be (`import subprocess`, `from
    os import system`), the module's names for the rest. What
    `Facts.resolve_chain` reads of a module."""

    def __init__(self, project, module, nodes, held, loose):
        """`nodes`: the body's import statements, `held`: the names of
        CALLING_ARGS its assignments give a local (`local_definitions`;
        `except ImportError: imap = map`), `loose`: the locals it binds to
        what no fact names."""
        self.rel = module.rel
        self.functions = module.functions
        self.classes = module.classes
        self.state = module.state
        self.module = module
        own = {}
        self.bindings = collections.ChainMap(own, module.bindings)
        self.names = set()
        # The imported names that may hold something else when called: ones
        # in `loose`, ones a project module's import and another bind.
        self.loose = set()
        # What the earlier imports of a name from other outside modules
        # gave it; past MAX_WAYS modules it is in `self.loose`.
        self.others = {}

        def give(local, binding):
            before = own.get(local)
            if before is not None and before[:2] != binding[:2]:
                others = self.others.setdefault(local, {})
                if before[0] == binding[0] == "external" and len(others) < MAX_WAYS - 1:
                    others.setdefault(before[:2], before)
                else:
                    self.loose.add(local)
            own[local] = binding
            self.names.add(local)
        for node in nodes:
            if isinstance(node, ast.Import):
                for alias in node.names:
                    local = alias.asname or alias.name.split(".")[0]
                    dotted = alias.name if alias.asname else local
                    give(local, ("module", dotted) if dotted in project.packages
                         else ("external", dotted.split(".")[0], None, set()))
            else:
                dotted = project.resolve(module.rel, node.module, node.level)
                for alias in node.names:
                    if alias.name == "*":
                        continue
                    local = alias.asname or alias.name
                    if dotted is not None and (node.level > 0 or dotted in project.packages):
                        give(local, ("from", dotted, alias.name))
                    else:
                        give(local, outside_binding(own.get(local), node.module, alias.name))
        self.loose |= self.names & loose
        for local in self.names & held.keys():
            if own[local][0] == "external":
                own[local][3].update(held[local])
            else:
                self.loose.add(local)

    def answer(self, name, order):
        """`Module.answer`, the body's own imports first."""
        return "binding" if name in self.names else self.module.answer(name, order)


def stored_names(target):
    if isinstance(target, ast.Name):
        yield target.id
    elif isinstance(target, (ast.Tuple, ast.List)):
        for element in target.elts:
            yield from stored_names(element)
    elif isinstance(target, ast.Starred):
        yield from stored_names(target.value)


def stored_attrs(target):
    """The attribute targets in a target (`a.b, (c.d, *e.f)`)."""
    if isinstance(target, ast.Attribute):
        yield target
    elif isinstance(target, (ast.Tuple, ast.List)):
        for element in target.elts:
            yield from stored_attrs(element)
    elif isinstance(target, ast.Starred):
        yield from stored_attrs(target.value)


def dotted_chain(node, seen=None):
    """`a.b.c` as (`a`, [`b`, `c`]); None when the root is not a name. The
    inner attribute nodes go into `seen`, so a walk reads a chain once."""
    attrs = []
    while isinstance(node, ast.Attribute):
        attrs.append(node.attr)
        node = node.value
        if seen is not None and isinstance(node, ast.Attribute):
            seen.add(id(node))
    if isinstance(node, ast.Name):
        attrs.reverse()
        return node.id, attrs
    return None


def run_outside(node):
    """The expressions of a `def`, a `class` or a lambda that run where it
    is written, not in its own body: decorators, defaults and bases."""
    if isinstance(node, ast.ClassDef):
        return [*node.decorator_list, *node.bases, *node.keywords]
    defaults = [*node.args.defaults, *(d for d in node.args.kw_defaults if d is not None)]
    return defaults if isinstance(node, ast.Lambda) else [*node.decorator_list, *defaults]


def all_args(args):
    out = list(args.posonlyargs) + list(args.args) + list(args.kwonlyargs)
    if args.vararg:
        out.append(args.vararg)
    if args.kwarg:
        out.append(args.kwarg)
    return out


def is_main_guard(test):
    """`__name__ == "__main__"` (either way round)."""
    if not (isinstance(test, ast.Compare) and len(test.ops) == 1 and isinstance(test.ops[0], ast.Eq)):
        return False
    sides = [test.left, test.comparators[0]]
    names = [s for s in sides if isinstance(s, ast.Name) and s.id == "__name__"]
    texts = [s for s in sides if isinstance(s, ast.Constant) and s.value == "__main__"]
    return len(names) == 1 and len(texts) == 1


# `type X = ..`, which older versions of Python do not have.
TYPE_ALIAS = (ast.TypeAlias,) if hasattr(ast, "TypeAlias") else ()
QUIET_STATEMENTS = (ast.Import, ast.ImportFrom, ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef,
                    ast.Pass, ast.Global, ast.Nonlocal, ast.Delete) + TYPE_ALIAS


def loop_depth(body):
    """The deepest nesting of loops and comprehensions in `body`, without
    recursion."""
    deepest = 0
    stack = [(stmt, 0) for stmt in body]
    while stack:
        node, depth = stack.pop()
        if isinstance(node, (ast.For, ast.AsyncFor, ast.While, ast.comprehension)):
            depth += 1
            deepest = max(deepest, depth)
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            continue
        for child in ast.iter_child_nodes(node):
            stack.append((child, depth))
    return deepest


def change_targets(node):
    """What `node` stores to, deletes or changes by a method, each with
    whether it is a method's receiver (a bare name then names the object
    changed, not a name bound)."""
    if isinstance(node, (ast.Assign, ast.Delete)):
        targets = node.targets
    elif isinstance(node, (ast.AugAssign, ast.AnnAssign)):
        targets = [node.target]
    elif isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) \
            and node.func.attr in MUTATING_METHODS:
        return [(node.func.value, True)]
    else:
        return []
    out = []
    stack = list(targets)
    while stack:
        target = stack.pop()
        if isinstance(target, (ast.Tuple, ast.List)):
            stack.extend(target.elts)
        elif isinstance(target, ast.Starred):
            stack.append(target.value)
        else:
            out.append((target, False))
    return out


def immutable_hint(node):
    """Whether a parameter's annotation names only immutable types (`int`,
    `str | None`, `tuple[int, ...]`): `x += y` on it binds a new value
    instead of changing the caller's object."""
    if node is None:
        return False
    if isinstance(node, ast.Constant):
        return node.value is None
    if isinstance(node, ast.Name):
        return node.id in IMMUTABLE_HINTS
    if isinstance(node, ast.Subscript) and isinstance(node.value, ast.Name):
        if node.value.id in ("tuple", "frozenset"):
            return True
        if node.value.id == "Optional":
            return immutable_hint(node.slice)
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.BitOr):
        return immutable_hint(node.left) and immutable_hint(node.right)
    return False


def return_shapes(func):
    """What a function returns that the boundary would hand back as
    another kind: `tuple[T, ...]` (a Rust `Vec`, so a `list`) and
    `frozenset` (an `IndexSet`, so a `set`), anywhere in the return
    annotation; without one, a `return tuple(..)` or `frozenset(..)`."""
    found = set()
    if func.returns is not None:
        for node in ast.walk(func.returns):
            if isinstance(node, ast.Subscript):
                base = node.value.attr if isinstance(node.value, ast.Attribute) \
                    else getattr(node.value, "id", None)
                if base in ("tuple", "Tuple") and isinstance(node.slice, ast.Tuple) \
                        and node.slice.elts and isinstance(node.slice.elts[-1], ast.Constant) \
                        and node.slice.elts[-1].value is Ellipsis:
                    found.add("tuple[T, ...]")
            name = node.attr if isinstance(node, ast.Attribute) else getattr(node, "id", None)
            if name in ("frozenset", "FrozenSet"):
                found.add("frozenset")
        return sorted(found)
    for stmt in func.body:
        for node in ast.walk(stmt):
            if isinstance(node, ast.Return) and isinstance(node.value, ast.Call) \
                    and isinstance(node.value.func, ast.Name) \
                    and node.value.func.id in ("tuple", "frozenset"):
                found.add("tuple[T, ...]" if node.value.func.id == "tuple" else "frozenset")
    return sorted(found)


class Facts:
    def __init__(self, project):
        self.project = project
        self.modules = {rel: Module(project, rel, tree) for rel, tree in project.files.items()}
        # (rel, name) of module state some code changes.
        self.changed_state = set()
        # (rel, class) -> {method name: kind}, for the module-level classes:
        # one table, so resolving `self.m()` or `Point.m()` is a lookup.
        self.class_methods = {}
        # method name -> the classes defining it, [(rel, class)].
        self.methods_by_name = {}
        # The names of them in classes the first reading of a module finds.
        self.firm_methods = set()
        # (rel, class) -> `constructor_hooks`, `named_bases`, `lineage` (by
        # class and `plain`) and `lineage_methods`, made when first asked.
        self.hook_table = {}
        self.bases_table = {}
        self.lineage_table = {}
        self.lineage_names = {}
        # (rel, class) -> `body_values`, `class_values`, made when first
        # asked.
        self.body_table = {}
        self.values_table = {}
        for rel, module in self.modules.items():
            for name, node in module.classes.items():
                methods = {m.name: method_kind(m) for m in node.body
                           if isinstance(m, (ast.FunctionDef, ast.AsyncFunctionDef))}
                self.class_methods[(rel, name)] = methods
                for method in methods:
                    self.methods_by_name.setdefault(method, []).append((rel, name))
                if name in module.firm and ("class", name) not in module.weak:
                    self.firm_methods.update(methods)
        # (rel, class) -> `near`, made when first asked; the classes with
        # more than MAX_NEAR_CLASSES of them.
        self.near_classes = {}
        self.near_cut = set()
        # (rel, class) -> its annotated class-level names (`field_hints`).
        self.field_hint_table = {}
        # (rel, class) -> its class-level names, made when first asked; the
        # class attributes some code changes (`rel:Class.attr`, also in
        # `changed_state`) and their bare names (a quick test before
        # resolving a read).
        self.class_attr_names = {}
        self.changed_class_attrs = set()
        self.changed_attr_names = set()
        # Names changed on an object of no known class (`type(t).n += 1`),
        # the classes having each class-level name (`class_attr_index`),
        # and per changed name one changed `rel:Class.attr` (what a read
        # through an unknown class names).
        self.changed_any_attrs = set()
        self.attr_index = None
        self.changed_by_attr = {}
        # `class_scope` per function (by id: the trees live until the end).
        self.class_scopes = {}
        # Method names module-level code puts on a project class from
        # outside its body (`attach`) -> those classes; and per class the
        # ACCESS_HOOKS put on it so, as `body_values` lists them.
        self.attached = {}
        self.attached_hooks = {}
        # Names stored on an object that may be a class not known (`cls.run
        # = f` with `cls` a parameter); the classes a computed name may be
        # put on (`setattr(Loud, name, f)`) -> the statement; and the first
        # such store on what may be a class, on some object's class
        # (`settle_attached`).
        self.loose_names = set()
        self.loose_hooks, self.any_hooks = {}, set()
        self.attached_any = {}
        # Names given a literal that holds more than constants
        # (`Holder.LOGS = [LOG]`; None: a computed name) -> those classes,
        # for `plain_attr`.
        self.filled = {}
        self.some_any = self.every_any = None
        # What those names may be (`name_source`), per name whether it may
        # (`may_put`), `spelled_names` and, by function, `listed_objects`.
        self.put_any, self.put_methods, self.put_parts = False, False, set()
        self.put_cases, self.put_words, self.read_names = set(), False, {}
        self.put_table, self.spelled, self.listed = {}, None, {}
        # `all_objects`, by function (its id) or module and name; and
        # `held_values`, by module.
        self.object_names, self.held_table, self.param_table = {}, {}, {}
        # `local_values` per function (by id).
        self.local_table = {}
        # (rel, name) of a module-level name -> what made it (`made_by`).
        self.made = {}
        # (rel, name) of a module-level name -> `holds_function`,
        # `outside_names`.
        self.holds = {}
        self.outside_table = {}
        # (rel, name) -> `ways`.
        self.ways_table = {}
        # rel -> `rebound_names`, and class -> `bound_names`, made when first
        # asked.
        self.rebound_table, self.bound_table = {}, {}
        self.surrogate_names = self.names_with_surrogates()

    def names_with_surrogates(self):
        """The module-level names and classes, as `rel:name`, whose value
        has a string with a surrogate (`BAD = "\\ud800"`, a class attribute,
        a field's default) or is made from one of them (`TWO = BAD + "x"`,
        `tag: str = BAD`), in any file (issue #135). A name several
        statements bind is followed each way (`all_ways`), as a function
        reads it. Methods and docstrings are left out: extract.py marks a
        method's own lines. The names are followed only when some value has
        one. One value may be that of thousands of names (`for a, b, c in
        ROWS`), so each is read once, not once per name."""
        # id of a value -> its module, itself, and the names it is bound to
        values = {}
        for rel, module in self.modules.items():
            for name, bound in module.values.items():
                for value in bound:
                    values.setdefault(id(value), (module, value, []))[2].append((rel, name))
            for name, node in module.classes.items():
                for m in node.body:
                    if not isinstance(m, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Expr)):
                        values.setdefault(id(m), (module, m, []))[2].append((rel, name))
        pending = [i for i, (_, value, _) in values.items()
                   if any(isinstance(n, ast.Constant) and isinstance(n.value, str) and SURROGATE.search(n.value)
                          for n in ast.walk(value))]
        if not pending:
            return frozenset()
        # a name -> the values that read it
        users = {}
        for i, (module, value, _) in values.items():
            seen = set()
            for n in ast.walk(value):
                chain = dotted_chain(n, seen) if isinstance(n, (ast.Name, ast.Attribute)) and id(n) not in seen else None
                for found, _ in self.all_ways(module, *chain) if chain is not None else ():
                    if found is not None and found[0] in ("state", "class"):
                        users.setdefault((found[1], found[2]), []).append(i)
        reached, read = set(), set()
        while pending:
            i = pending.pop()
            if i in read:
                continue
            read.add(i)
            for key in values[i][2]:
                if key not in reached:
                    reached.add(key)
                    pending.extend(users.get(key, ()))
        return frozenset(f"{rel}:{name}" for rel, name in reached)

    def near(self, owner):
        """`owner` and the project classes its fields' annotations name, at
        most MAX_NEAR_CLASSES (one level: a field's own fields are not
        followed); and those of them some annotation names for sure
        (`annotated_classes`)."""
        made = self.near_classes.get(owner)
        if made is not None:
            return made
        found, sure = {owner}, {owner}
        module = self.modules.get(owner[0])
        node = module.classes.get(owner[1]) if module else None
        for member in node.body if node is not None else ():
            if not isinstance(member, ast.AnnAssign):
                continue
            if len(found) >= MAX_NEAR_CLASSES:
                # The rest is not read: what its methods call is not known.
                self.near_cut.add(owner)
                break
            named, known = self.annotation_classes(module, member.annotation)
            found |= named
            sure |= known
        self.near_classes[owner] = found, sure
        return found, sure

    def annotation_classes(self, module, annotation):
        """Every project class an annotation names anywhere in it
        (`list[Point]`, `dict[str, "Pair"]`), and those of them it names
        for sure (`annotated_classes`)."""
        found, sure = set(), set()
        if annotation is None:
            return found, sure
        for part in ast.walk(annotation):
            if isinstance(part, (ast.Name, ast.Attribute, ast.Constant)):
                named, known = self.annotated_classes(module, part)
                found.update(named)
                if known:
                    sure.update(named)
        return found, sure

    def method_calls(self, seeds, sure, attrs, far):
        """The methods a function may call or read (`x.m(..)`, `x.prop`):
        every attribute name it uses that is a method of a class near one
        of `seeds` (its own class, its parameters' and return's annotated
        classes, `near`), as ids; and whether the answer is incomplete. It
        is when looking took more than MAX_METHOD_CHECKS, or when a name in
        `far` (used on an object these classes do not settle: past one
        field of `self` or an annotated parameter, a call's result, a
        local, an unannotated parameter) is also a method of a class
        outside them (`self.mid.leaf.touch()`, `Leaf(n).touch()`,
        `x.touch()`): the function may call that one, which no static fact
        shows (Momus's review of PR #90, issue #92). A class counts as one
        of them only when it is near one of `sure`, the seeds named for
        sure, and named for sure there (`annotated_classes`)."""
        reach, inside = set(), set()
        for seed in seeds:
            found, known = self.near(seed)
            reach |= found
            if seed in sure:
                inside |= known
        cut = any(owner in self.near_cut for owner in seeds)
        out = set()
        # The cheaper way round: each near class's methods by the names
        # used, or each name's classes kept if near. Past MAX_METHOD_CHECKS
        # either way, the methods are not known.
        by_class = len(reach) * len(attrs)
        by_name = 0
        for attr in attrs:
            by_name += len(self.methods_by_name.get(attr, ()))
            if by_name > MAX_METHOD_CHECKS:
                break
        if min(by_class, by_name) > MAX_METHOD_CHECKS:
            return out, True
        if by_class <= by_name:
            for owner in reach:
                methods = self.class_methods.get(owner, {})
                for attr in attrs:
                    if attr in methods:
                        out.add(f"{owner[0]}:{owner[1]}.{attr}")
        else:
            for attr in attrs:
                for owner in self.methods_by_name.get(attr, ()):
                    if owner in reach:
                        out.add(f"{owner[0]}:{owner[1]}.{attr}")
        # A far name some class outside them defines. Each name stops at
        # its first such class, so this costs at most one check per class
        # defining a name used, or per near class and name (both checked
        # against MAX_METHOD_CHECKS above).
        for attr in far:
            if any(owner not in inside for owner in self.methods_by_name.get(attr, ())) \
                    or attr in self.attached or attr in self.loose_names \
                    or self.attached_any and self.may_put(attr):
                cut = True
                break
        # A name put on a class from outside its body (`attach`): no
        # definition says what that method calls. The smaller side is
        # walked: near classes (MAX_NEAR_CLASSES a seed) or the classes
        # having that name.
        if self.attached or self.attached_any:
            wide = {c for owner in reach for c in self.lineage(owner)[0]}
            if any(o in self.attached_any for o in wide) and any(self.may_put(attr) for attr in attrs):
                cut = True
            for attr in attrs:
                owners = self.attached.get(attr)
                if owners and (any(o in wide for o in owners) if len(owners) <= len(wide)
                               else any(o in owners for o in wide)):
                    cut = True
                    break
        return out, cut

    def called_args(self, scope, call, local, imports):
        """The arguments `call` hands to what calls them (CALLING_ARGS): a
        builtin's or an outside module's function of such a name, by
        whatever name the code calls it (`called_names`), any object's
        `sort`, or a method of CALLING_METHOD_ARGS on an object no import
        names (`p.sub(repl, s)`). Past a `*` argument the positions are not
        known, so that argument is one, as it stands (`ast.Starred`), and so
        is a `**` argument (`ast.keyword`) when a keyword is: neither is a
        value, so what it holds is never known, a literal's items included
        (issue #108: `map(*[self.emit, [k]])`)."""
        func = call.func
        if not isinstance(func, (ast.Name, ast.Attribute)):
            return []
        chain = dotted_chain(func)
        if chain is not None and chain[0] in local and chain[0] not in imports.names:
            chain = None
        if chain is None and isinstance(func, ast.Name):
            # A local called by its name is an unknown call itself.
            return []
        ways = self.all_ways(scope, *chain) if chain is not None else [(None, 0)]
        found = ways[0][0]
        spread = any(isinstance(arg, ast.Starred) for arg in call.args)
        rules = []
        for name in {n for way in ways for n in self.called_names(scope, imports, func, chain, *way)}:
            if name in CALLING_ARGS and (name != "iter" or spread or len(call.args) >= 2):
                rules.append(CALLING_ARGS[name])
        if isinstance(func, ast.Attribute):
            if func.attr == "sort":
                rules.append(CALLING_ARGS["sort"])
            elif func.attr in CALLING_METHOD_ARGS and (found is None or found[0] not in ("module", "external")):
                positions, keywords, least = CALLING_METHOD_ARGS[func.attr]
                if spread or len(call.args) >= least:
                    rules.append((positions, keywords))
        if not rules:
            return []
        positions = {p for rule in rules for p in rule[0]}
        keywords = {k for rule in rules for k in rule[1]}
        out = []
        for i, arg in enumerate(call.args):
            if isinstance(arg, ast.Starred):
                if any(p >= i for p in positions):
                    out.append(arg)
                break
            if i in positions:
                out.append(arg)
        for keyword in call.keywords:
            if keyword.arg is None:
                if keywords:
                    out.append(keyword)
            elif keyword.arg in keywords:
                out.append(keyword.value)
        return out

    def called_names(self, scope, imports, func, chain, found, used):
        """The names a called name or attribute (`func`, its `chain`
        resolved to `found`, `used` in `scope`; `resolve_chain`) may go by
        where it is defined, a builtin's or an outside module's function's:
        the name as written (`map`, `itertools.starmap`), those of
        CALLING_ARGS its imports renamed, also in another project module
        (`from functools import reduce as fold`), and the builtins a
        module-level name holds (`APPLY = map`, `made_by`). A name both
        imported and assigned (`try: from itertools import imap`, `except
        ImportError: imap = map`) goes by both. A module-level name holding
        anything else is an unknown call itself (`holds_function`)."""
        if found is None:
            return {func.id} if isinstance(func, ast.Name) and func.id in BUILTIN_NAMES else set()
        whole = used == len(chain[1])
        if found[0] == "external":
            if not isinstance(func, ast.Name):
                return {func.attr} | (found[3] if whole else set())
            if func.id in scope.state and func.id not in imports.names:
                return {func.id} | self.outside_names(scope.rel, func.id)
            return {func.id} | found[3]
        if found[0] == "state" and whole and self.holds_function(found[1], found[2]):
            return self.outside_names(found[1], found[2])
        return set()

    def outside_names(self, rel, name):
        """The builtins and the outside functions of CALLING_ARGS that the
        imports and assignments binding module-level `name` of `rel` give
        it, by name (`map` for `imap = map`, also through another name, and
        for `imap = six.moves.map`)."""
        key = (rel, name)
        found = self.outside_table.get(key)
        if found is None:
            module = self.modules[rel]
            binding = module.bindings.get(name)
            found = set(self.made_by(rel, name)[1])
            if binding is not None and binding[0] == "external":
                found |= binding[3]
            for value in module.values.get(name, ()):
                chain = dotted_chain(value)
                last = (chain[1] or [chain[0]])[-1] if chain is not None else None
                if last in CALLING_ARGS:
                    held = self.resolve_chain(module, *chain)[0]
                    if held is not None and held[0] == "external":
                        found.add(last)
            self.outside_table[key] = found
        return found

    def method_of(self, owner, name):
        """The id of method `name` of class `owner` ((rel, class)), or
        None."""
        methods = self.class_methods.get(owner)
        if methods is None or name not in methods:
            return None
        return f"{owner[0]}:{owner[1]}.{name}"

    def annotated_classes(self, module, annotation):
        """The project classes (rel, name) an annotation may name: `Point`,
        `geom.Point`, `"Point"`, `Point | None`; none for others. More
        than one where two statements bind the name (`try: from fast import
        Box`, `except ImportError: from slow import Box`). And whether it
        stands for nothing else: with `try: from logging import Logger`,
        `except ImportError: class Logger`, an object it annotates may be
        of a class no fact names, so what is called on it is not settled
        (code review of PR #134)."""
        if annotation is None:
            return [], False
        if isinstance(annotation, ast.Constant) and isinstance(annotation.value, str) \
                and len(annotation.value) <= MAX_STRING_ANNOTATION:
            try:
                annotation = ast.parse(annotation.value, mode="eval").body
            except (SyntaxError, ValueError):  # ValueError: a surrogate
                return [], False
        # `A | None` (either way round): the one side that is not None. A
        # longer union names no single class. Read without recursion.
        if isinstance(annotation, ast.BinOp) and isinstance(annotation.op, ast.BitOr):
            sides = [s for s in (annotation.left, annotation.right)
                     if not (isinstance(s, ast.Constant) and s.value is None)]
            if len(sides) != 1 or isinstance(sides[0], ast.BinOp):
                return [], False
            annotation = sides[0]
        chain = dotted_chain(annotation)
        if chain is None:
            return [], False
        found = self.classes_named(module, *chain)
        return found, len(found) == len(self.all_ways(module, *chain))

    def classes_named(self, module, root, attrs):
        """The project classes `root.attrs..` may name (`all_ways`)."""
        return [(found[1], found[2]) for found, used in self.all_ways(module, root, attrs)
                if found is not None and found[0] == "class" and used == len(attrs)]

    # ---- builtin values: what no project class's method can be called on

    def hint_name(self, module, node):
        """The type name an annotation part uses when it is not the
        project's own: `list`, `typing.List`, `List` imported from typing;
        else None."""
        if isinstance(node, ast.Name):
            if node.id in module.classes or node.id in module.functions or node.id in module.state:
                return None
            if node.id not in module.bindings:
                return node.id
            found = module.imported.get(node.id)
            return found[1] if found and found[1] and found[0] in TYPING_MODULES else None
        if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name):
            found = module.imported.get(node.value.id)
            if found and found[1] is None and found[0] in TYPING_MODULES:
                return node.attr
        return None

    def builtin_hint(self, module, annotation, depth=0):
        """Whether a value of `annotation` is a builtin value (`str`,
        `list[str]`, `dict[str, int] | None`, `Optional[List[int]]`)."""
        annotation = parsed_hint(annotation)
        if annotation is None or depth > MAX_FIELD_DEPTH:
            return False
        if isinstance(annotation, ast.Constant):
            return annotation.value is None
        if isinstance(annotation, ast.BinOp) and isinstance(annotation.op, ast.BitOr):
            return self.builtin_hint(module, annotation.left, depth + 1) \
                and self.builtin_hint(module, annotation.right, depth + 1)
        if isinstance(annotation, ast.Subscript):
            return self.hint_name(module, annotation.value) in BUILTIN_HINTS \
                and all(self.builtin_hint(module, part, depth + 1)
                        for part in hint_args(annotation) if not is_ellipsis(part))
        name = self.hint_name(module, annotation)
        return name in BUILTIN_HINTS and name not in ("Optional", "Union")

    def item_hint(self, module, annotation, depth=0):
        """Whether iterating a value of `annotation` gives builtin values:
        `list[str]`, `Iterable[int]`, `tuple[int, ...]`, a dict's keys,
        `str`."""
        annotation = parsed_hint(annotation)
        if annotation is None or depth > MAX_FIELD_DEPTH:
            return False
        if isinstance(annotation, ast.BinOp) and isinstance(annotation.op, ast.BitOr):
            sides = [s for s in (annotation.left, annotation.right)
                     if not (isinstance(s, ast.Constant) and s.value is None)]
            return bool(sides) and all(self.item_hint(module, s, depth + 1) for s in sides)
        if isinstance(annotation, ast.Subscript):
            head = self.hint_name(module, annotation.value)
            args = hint_args(annotation)
            if head in ("tuple", "Tuple"):
                return all(self.builtin_hint(module, a, depth + 1) for a in args if not is_ellipsis(a))
            if head == "Optional":
                return bool(args) and self.item_hint(module, args[0], depth + 1)
            return head in ITEM_HINTS and bool(args) and self.builtin_hint(module, args[0], depth + 1)
        return self.hint_name(module, annotation) in ("str", "bytes", "bytearray")

    def dict_hints(self, module, annotation):
        """The key and value annotations of `dict[K, V]` (`Dict`,
        `Mapping`), else None."""
        annotation = parsed_hint(annotation)
        if isinstance(annotation, ast.Subscript) \
                and self.hint_name(module, annotation.value) in ("dict", "Dict", "Mapping", "MutableMapping"):
            args = hint_args(annotation)
            if len(args) == 2:
                return args
        return None

    def hint_kind(self, module, annotation):
        """The project class (rel, name) `annotation` names, BUILTIN when
        its values are builtin values, else None; the other project classes
        it may name; and whether it names nothing else
        (`annotated_classes`)."""
        found, sure = self.annotated_classes(module, annotation)
        if found:
            return found[0], found[1:], sure
        return BUILTIN if self.builtin_hint(module, annotation) else None, [], True

    def field_hints(self, owner):
        """The annotated class-level names of class `owner` ((rel, name)),
        name -> annotation; made when first asked."""
        found = self.field_hint_table.get(owner)
        if found is None:
            found = {}
            module = self.modules.get(owner[0])
            node = module.classes.get(owner[1]) if module else None
            for member in node.body if node is not None else ():
                if isinstance(member, ast.AnnAssign) and isinstance(member.target, ast.Name):
                    found[member.target.id] = member.annotation
            self.field_hint_table[owner] = found
        return found

    def is_builtin(self, module, name, local):
        """Whether `name` in a function is the builtin of that name."""
        return name in BUILTIN_NAMES and name not in local and name not in module.bindings \
            and name not in module.functions and name not in module.classes and name not in module.state

    def builtin_value(self, module, node, local):
        """Whether `node`'s value is a builtin value: a literal, an
        f-string, a comprehension, a call of a builtin that makes one
        (`dict()`, `sorted(..)`)."""
        if isinstance(node, BUILTIN_VALUE_NODES):
            return True
        return isinstance(node, ast.Call) and isinstance(node.func, ast.Name) \
            and node.func.id in BUILTIN_MAKERS and self.is_builtin(module, node.func.id, local)

    def items_builtin(self, module, node, hints, local):
        """Whether iterating `node` gives builtin values: a name annotated
        `list[str]` (`hints`: the annotated parameters and locals), a
        string or a literal of builtin values, `range(..)`, `sorted(xs)`
        and the like of one, `d.keys()`/`d.values()` of `d: dict[str,
        int]`."""
        if isinstance(node, ast.Name):
            return node.id in hints and self.item_hint(module, hints[node.id])
        if isinstance(node, ast.Constant):
            return isinstance(node.value, (str, bytes))
        if isinstance(node, (ast.List, ast.Tuple, ast.Set)):
            return all(self.builtin_value(module, e, local) for e in node.elts)
        if not isinstance(node, ast.Call):
            return False
        func = node.func
        if isinstance(func, ast.Name) and self.is_builtin(module, func.id, local):
            if func.id == "range":
                return True
            if func.id in ("sorted", "reversed", "list", "set", "tuple", "frozenset") and len(node.args) == 1:
                return self.items_builtin(module, node.args[0], hints, local)
            return False
        if isinstance(func, ast.Attribute) and func.attr in ("keys", "values") and not node.args \
                and isinstance(func.value, ast.Name) and func.value.id in hints:
            pair = self.dict_hints(module, hints[func.value.id])
            return pair is not None and self.builtin_hint(module, pair[0 if func.attr == "keys" else 1])
        return False

    def loop_names(self, module, target, iterable, hints, local):
        """(name, bound to builtin values) for each name a `for` target or
        a comprehension's binds over `iterable`: `w` over `words:
        list[str]`; `i, w` over `enumerate(words)`; `k, v` over `d.items()`
        with `d: dict[str, int]`."""
        if isinstance(target, ast.Name):
            return [(target.id, self.items_builtin(module, iterable, hints, local))]
        names = [part.id for part in ast.walk(target) if isinstance(part, ast.Name)]
        if isinstance(target, ast.Tuple) and len(target.elts) == 2 \
                and all(isinstance(e, ast.Name) for e in target.elts) and isinstance(iterable, ast.Call):
            first, second = target.elts
            func = iterable.func
            if isinstance(func, ast.Name) and func.id == "enumerate" and len(iterable.args) == 1 \
                    and self.is_builtin(module, "enumerate", local):
                return [(first.id, True), (second.id, self.items_builtin(module, iterable.args[0], hints, local))]
            if isinstance(func, ast.Attribute) and func.attr == "items" and not iterable.args \
                    and isinstance(func.value, ast.Name) and func.value.id in hints:
                pair = self.dict_hints(module, hints[func.value.id])
                if pair is not None:
                    return [(first.id, self.builtin_hint(module, pair[0])),
                            (second.id, self.builtin_hint(module, pair[1]))]
        return [(name, False) for name in names]

    def builtin_names(self, module, func, params, every_param, local):
        """The names in `func` that hold builtin values: the local names
        every binding of which gives one (a literal, a comprehension,
        `dict()`, a builtin annotation, a loop over `list[str]`), and per
        name node a comprehension binds, whether it binds it to builtin
        values (`[w.strip() for w in words]`). `params`: the annotated
        parameters' annotations; `every_param`: all parameter names. One
        walk of the body, and one more where it has comprehensions."""
        hints = dict(params)
        stores, good, bad = {}, {}, set()
        comps, comp_targets, bindings = [], set(), []
        for stmt in func.body:
            for node in ast.walk(stmt):
                if isinstance(node, (ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)):
                    comps.append(node)
                    for gen in node.generators:
                        comp_targets.update(id(p) for p in ast.walk(gen.target) if isinstance(p, ast.Name))
                elif isinstance(node, ast.Name):
                    if isinstance(node.ctx, (ast.Store, ast.Del)) and id(node) not in comp_targets:
                        stores[node.id] = stores.get(node.id, 0) + 1
                        if isinstance(node.ctx, ast.Del):
                            bad.add(node.id)
                elif isinstance(node, ast.AnnAssign):
                    if isinstance(node.target, ast.Name):
                        hints.setdefault(node.target.id, node.annotation)
                    bindings.append(node)
                elif isinstance(node, (ast.Assign, ast.AugAssign, ast.NamedExpr, ast.For, ast.AsyncFor)):
                    bindings.append(node)
                elif isinstance(node, (ast.Import, ast.ImportFrom)):
                    bad.update((a.asname or a.name).split(".")[0] for a in node.names)
                elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                    bad.add(node.name)
                elif isinstance(node, ast.arg):
                    bad.add(node.arg)
                elif isinstance(node, ast.ExceptHandler) and node.name:
                    bad.add(node.name)
                elif isinstance(node, (ast.Global, ast.Nonlocal)):
                    bad.update(node.names)
                elif isinstance(node, (ast.MatchAs, ast.MatchStar)) and node.name:
                    bad.add(node.name)
                elif isinstance(node, ast.MatchMapping) and node.rest:
                    bad.add(node.rest)
        for node in bindings:
            if isinstance(node, ast.Assign):
                found = [(t.id, self.builtin_value(module, node.value, local))
                         for t in node.targets if isinstance(t, ast.Name)]
            elif isinstance(node, ast.AnnAssign):
                found = [(node.target.id, self.builtin_hint(module, node.annotation)
                          or (node.value is not None and self.builtin_value(module, node.value, local)))] \
                    if isinstance(node.target, ast.Name) else []
            elif isinstance(node, (ast.AugAssign, ast.NamedExpr)):
                found = [(node.target.id, self.builtin_value(module, node.value, local))] \
                    if isinstance(node.target, ast.Name) else []
            else:
                found = self.loop_names(module, node.target, node.iter, hints, local)
            for name, ok in found:
                if ok:
                    good[name] = good.get(name, 0) + 1
        names = {name for name, count in good.items()
                 if name not in bad and name not in every_param and count == stores.get(name)}
        # A name node in a comprehension takes the binding of the innermost
        # comprehension around it that binds that name. One walk, each
        # comprehension's names joined to those around it on its turn:
        # walking each comprehension whole walked a nested one again inside
        # every one around it (Momus's review of PR #97: 150 deep took
        # 3.2 s for a 128 KiB file).
        per_node = {}
        if comps:
            stack = [(stmt, None) for stmt in func.body]
            while stack:
                node, scope = stack.pop()
                if isinstance(node, (ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)):
                    scope = dict(scope or {})
                    for gen in node.generators:
                        for name, ok in self.loop_names(module, gen.target, gen.iter, hints, local):
                            scope[name] = ok
                elif scope and isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) \
                        and node.id in scope:
                    per_node[id(node)] = scope[node.id]
                stack.extend((child, scope) for child in ast.iter_child_nodes(node))
        return names, per_node

    def outside_name(self, module, node):
        """(module, name) when `node` names what an outside module defines:
        `dataclass` after `from dataclasses import dataclass`,
        `dataclasses.dataclass`, `typing.NamedTuple`; else None."""
        if isinstance(node, ast.Name):
            if node.id in module.functions or node.id in module.classes or node.id in module.state:
                return None
            found = module.imported.get(node.id)
            return found if found and found[1] is not None else None
        if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) \
                and node.value.id not in module.state:
            found = module.imported.get(node.value.id)
            if found and found[1] is None:
                return (found[0], node.attr)
        return None

    def classes(self):
        """One record per module-level class (`class_record`)."""
        out = []
        for rel in sorted(self.modules):
            module = self.modules[rel]
            for node in self.project.files[rel].body:
                if isinstance(node, ast.ClassDef):
                    out.append(self.class_record(module, node))
        return out

    def class_record(self, module, node):
        """Whether the instances of a class are their fields alone, so the
        boundary can make them again from the fields (`kind` `dataclass` or
        `named_tuple` with no `why_not`), and its fields in order. Rust
        checks the fields' types (`src/partial/suggest.rs`)."""
        why = []
        kind = "class"
        options = {}
        decorators = node.decorator_list
        dataclass = [d for d in decorators
                     if self.outside_name(module, d.func if isinstance(d, ast.Call) else d)
                     == ("dataclasses", "dataclass")]
        named = len(node.bases) == 1 \
            and self.outside_name(module, node.bases[0]) == ("typing", "NamedTuple")
        if dataclass and len(decorators) == 1 and not node.bases:
            kind = "dataclass"
            call = dataclass[0]
            if isinstance(call, ast.Call):
                if call.args:
                    why.append("dataclass(...)에 위치 인자가 있습니다")
                for kw in call.keywords:
                    if kw.arg not in DATACLASS_OPTIONS or not isinstance(kw.value, ast.Constant):
                        why.append(f"읽지 못한 dataclass 옵션이 있습니다: {kw.arg or '**'}")
                    else:
                        options[kw.arg] = kw.value.value
            if options.get("eq") is False:
                why.append("eq=False: 인스턴스를 필드가 아니라 정체성으로 비교합니다")
        elif named and not decorators:
            kind = "named_tuple"
        elif dataclass or named:
            why.append("dataclass나 NamedTuple에 상속이나 다른 데코레이터가 함께 있습니다")
        else:
            why.append("dataclass나 NamedTuple이 아닙니다")
        if node.keywords:
            why.append("클래스 키워드 인자(metaclass 등)가 있습니다")
        fields = []
        for member in node.body:
            if isinstance(member, (ast.FunctionDef, ast.AsyncFunctionDef)) and member.name in INSTANCE_HOOKS:
                why.append(f"인스턴스를 만들거나 읽는 방식을 바꾸는 메서드가 있습니다: {member.name}")
            elif isinstance(member, ast.AnnAssign) and isinstance(member.target, ast.Name):
                head = annotation_head(member.annotation)
                if head == "ClassVar":
                    continue
                if head == "InitVar":
                    why.append(f"InitVar 필드가 있습니다: {member.target.id}")
                    continue
                fields.append(member.target.id)
            elif isinstance(member, ast.Assign) and any(isinstance(t, ast.Name) and t.id == "__slots__"
                                                        for t in member.targets):
                why.append("__slots__를 직접 정합니다")
        key = (module.rel, node.name)
        hooks = {name for name in INSTANCE_HOOKS & self.attached.keys() if key in self.attached[name]}
        if hooks:
            why.append(f"인스턴스를 만들거나 읽는 방식을 바꾸는 메서드를 클래스 밖에서 붙입니다: {', '.join(sorted(hooks))}")
        if key in self.attached_any and self.any_hooks - hooks:
            # The name is computed: which of them, or whether any, is not known.
            why.append("계산한 이름의 메서드를 클래스 밖에서 붙여서, 인스턴스를 만들거나 읽는 방식이 바뀔 수 있습니다")
        return {
            "id": f"{module.rel}:{node.name}",
            "file": module.rel,
            "name": node.name,
            "line": node.lineno,
            "kind": kind,
            "options": options,
            "fields": fields,
            "why_not": why,
        }

    def constructor_hooks(self, key):
        """The project functions making an instance of class `key` (rel,
        name) may run: `__new__`, `__init__` and `__post_init__` of the
        class and of the project classes it derives from, all of them (a
        hook may call its base's through `super()`). A base outside the
        project or not resolved adds nothing; past MAX_MADE_BASES classes
        the set holds MAKES_UNKNOWN. Argus's third review of PR #97:
        `Tally()` in a method ran `Tally.__init__`, which no fact named."""
        found = self.hook_table.get(key)
        if found is not None:
            return found
        classes, cut = self.lineage(key)
        out = {f"{rel}:{name}.{hook}" for rel, name in classes
               for hook in CONSTRUCTOR_HOOKS if hook in self.class_methods.get((rel, name), {})}
        if cut:
            out.add(MAKES_UNKNOWN)
        self.hook_table[key] = out
        return out

    def lineage(self, key, plain=False):
        """Class `key` (rel, name) and the project classes it derives from,
        directly or not (also as `Base[int]`, unless `plain`), at most
        MAX_MADE_BASES of them, and whether more were cut."""
        found = self.lineage_table.get((key, plain))
        if found is not None:
            return found
        stack, walked = [key], [key]
        seen, cut = {key}, False
        while stack and not cut:
            for nxt, subscripted in self.named_bases(stack.pop()):
                if nxt in seen or subscripted and plain:
                    continue
                if len(walked) >= MAX_MADE_BASES:
                    cut = True
                    break
                seen.add(nxt)
                walked.append(nxt)
                stack.append(nxt)
        found = (walked, cut)
        self.lineage_table[(key, plain)] = found
        return found

    def named_bases(self, key):
        """The project classes the `class` line of `key` (rel, name) names
        as bases, in order, each with whether it is written `Base[int]`. A
        base outside the project or not resolved is left out."""
        found = self.bases_table.get(key)
        if found is not None:
            return found
        module = self.modules.get(key[0])
        node = module.classes.get(key[1]) if module else None
        named = {}
        for base in node.bases if node is not None else ():
            subscripted = isinstance(base, ast.Subscript)
            while isinstance(base, ast.Subscript):
                base = base.value
            chain = dotted_chain(base)
            if chain is None:
                continue
            base_found, used = self.resolve_chain(module, chain[0], chain[1])
            if base_found is not None and base_found[0] == "class" and used == len(chain[1]):
                named[((base_found[1], base_found[2]), subscripted)] = None
        found = self.bases_table[key] = list(named)
        return found

    def lineage_methods(self, key):
        """The method names class `key` and its project bases define
        (`lineage`), or None when the bases were cut. A name only a base
        written `Base[int]` brings is left out, so a call of it on the own
        object is an unknown call: the class may define again what that
        method calls, which no fact names (security review of PR #130:
        `self.run` of `Base[int]` ran the subclass's own `step`). With a
        plain base the same is missed (issue #108). So is a name of a class
        the second reading found (`hidden`), whose methods have no record."""
        found = self.lineage_names.get(key, False)
        if found is not False:
            return found
        classes, cut = self.lineage(key, plain=True)
        names = None if cut else {m for c in classes if c[1] not in self.modules[c[0]].hidden
                                  for m in self.class_methods.get(c, {})}
        self.lineage_names[key] = names
        return names

    def class_values(self, key):
        """What the bodies of class `key` (rel, name) and of its project
        bases (`lineage`) hold besides fields and methods, and what runs
        when their objects are read or changed (`body_values`): the first
        MAX_CLASS_VALUES by line, [(line, "rel:Class.name")], and how many
        there are, (line, MAKES_UNKNOWN) one of them when the bases were
        cut. Reading or calling one through the object (a descriptor's
        `__get__`, `EMIT = print`) runs code no fact names, so the methods of
        such a class have effects not known (Argus's fourth review of PR
        #97: `self.d` ran `Desc.__get__`). Neither a class's values nor its
        bases' are listed again for each method or subclass (issue #108:
        2000 values and 2000 methods made 113 MB of facts)."""
        found = self.values_table.get(key)
        if found is not None:
            return found
        classes, cut = self.lineage(key)
        first, count = [], 0
        for c in classes:
            listed, held = self.body_values(c)
            first += listed
            count += held
        if cut:
            first.append((self.modules[key[0]].classes[key[1]].lineno, MAKES_UNKNOWN))
            count += 1
        found = (sorted(first)[:MAX_CLASS_VALUES], count)
        self.values_table[key] = found
        return found

    def class_values_table(self):
        """`class_values` of the classes asked for that hold any, by id:
        written once, the methods name the class."""
        return {f"{rel}:{name}": {"first": [list(v) for v in first], "count": count}
                for (rel, name), (first, count) in self.values_table.items() if count}

    def body_values(self, key):
        """The statements of class `key`'s own body that are no method
        (`def`), no field (`x: int`, its default made of constants or a
        `dataclasses.field(..)` of constants and builtins), no class-level
        constant (`LIMIT = 3`), no docstring and no `pass`; its methods of
        ACCESS_HOOKS, those put on it from outside the body too (`attach`:
        `Cls.__getattr__ = f`); and its decorators but
        `dataclasses.dataclass`, which may put anything on the class or
        another object in its place: the first MAX_CLASS_VALUES by line,
        [(line, "rel:Class.name")] ("rel:Class @decorator"), and how many
        there are, the name being what the statement binds (`cut_text`) or
        its kind (`If`)."""
        found = self.body_table.get(key)
        if found is not None:
            return found
        rel, name = key
        module = self.modules.get(rel)
        node = module.classes.get(name) if module is not None else None
        out = set(self.attached_hooks.get(key, ()))
        for d in node.decorator_list if node is not None else ():
            if self.outside_name(module, d.func if isinstance(d, ast.Call) else d) \
                    != ("dataclasses", "dataclass"):
                out.add((d.lineno, f"{rel}:{name} @", source_text(d)))
        for member in node.body if node is not None else ():
            if isinstance(member, ast.Pass):
                continue
            if isinstance(member, (ast.FunctionDef, ast.AsyncFunctionDef)):
                if member.name in ACCESS_HOOKS:
                    out.add((member.lineno, f"{rel}:{name}.", member.name))
                continue
            if isinstance(member, ast.Expr) and isinstance(member.value, ast.Constant):
                continue
            if isinstance(member, ast.AnnAssign) and isinstance(member.target, ast.Name) \
                    and (member.value is None or plain_value(member.value)
                         or self.field_call(module, member.value)):
                continue
            if isinstance(member, ast.Assign) and all(isinstance(t, ast.Name) for t in member.targets) \
                    and plain_value(member.value):
                continue
            if isinstance(member, (ast.Assign, ast.AnnAssign, ast.AugAssign)):
                targets = member.targets if isinstance(member, ast.Assign) else [member.target]
                bound = [n for t in targets for n in stored_names(t)] or [short_text(targets[0])]
            elif isinstance(member, ast.ClassDef):
                bound = [member.name]
            else:
                bound = [type(member).__name__]
            out.add((member.lineno, f"{rel}:{name}.", "/".join(bound)))
        found = ([(line, place + cut_text(bound)) for line, place, bound in sorted(out)[:MAX_CLASS_VALUES]],
                 len(out))
        self.body_table[key] = found
        return found

    def field_call(self, module, value):
        """Whether `value` is `dataclasses.field(..)` (or `field` imported
        from it) whose arguments are constants or builtins
        (`default_factory=list`)."""
        if not isinstance(value, ast.Call):
            return False
        chain = dotted_chain(value.func)
        if chain is None or (chain[1] or [chain[0]])[-1] != "field":
            return False
        found, _ = self.resolve_chain(module, chain[0], chain[1])
        if found is None or found[0] != "external" or found[1] != "dataclasses":
            return False
        for arg in [*value.args, *(k.value for k in value.keywords)]:
            if plain_value(arg):
                continue
            if isinstance(arg, ast.Name) and arg.id in BUILTIN_NAMES \
                    and self.resolve_chain(module, arg.id, [])[0] is None:
                continue
            return False
        return True

    def resolve_chain(self, module, root, attrs):
        """What `root.attrs...` names in `module`: ("function", rel, name),
        ("class", rel, name), ("state", rel, name), ("module", dotted),
        ("external", root, the name imported or None for the module) or
        None, and how many attributes that took."""
        kind = module.answer(root, OWN_ORDER)
        if kind != "binding":
            return (kind, module.rel, root) if kind is not None else None, 0
        binding = module.bindings[root]
        if binding[0] == "external":
            return binding, 0
        if binding[0] == "module":
            dotted = binding[1]
        else:
            _, base, name = binding
            if f"{base}.{name}" in self.project.packages:
                dotted = f"{base}.{name}"
            else:
                rel = self.project.by_module.get(base)
                found = self.member(rel, name, 0) if rel else None
                if found is None or found[0] != "module":
                    return found, 0
                dotted = found[1]
        for i, attr in enumerate(attrs):
            if f"{dotted}.{attr}" in self.project.packages:
                dotted = f"{dotted}.{attr}"
                continue
            rel = self.project.by_module.get(dotted)
            found = self.member(rel, attr, 0) if rel else None
            if found is None or found[0] != "module":
                return found, i + 1
            # A module the module imported (`mod.deep` with `import deep`).
            dotted = found[1]
        return ("module", dotted), len(attrs)

    def all_ways(self, scope, root, attrs):
        """What `root.attrs..` may name: `resolve_chain`'s answer first,
        then the other ways the module, or one it goes through, binds a
        name on the way (`try: from fastlog import log`, `except
        ImportError: log = print`; `def log`, then an import of it; two
        imports), since which statement ran last is not known (issue #106).
        Past MAX_WAYS of them the last is TOO_MANY_WAYS."""
        first = self.resolve_chain(scope, root, attrs)
        out, seen = [first], {self.way_key(first)}
        if root in getattr(scope, "names", ()):
            # A name the function's body imports.
            bindings = [scope.bindings[root], *scope.others.get(root, {}).values()]
            work = [(way, 0) for binding in bindings for way in self.import_ways(binding)]
        else:
            work = [(way, 0) for way in self.ways(scope.rel, root)]
        steps = 0
        while work:
            way, used = work.pop(0)
            while way is not None and way[0] == "module" and used < len(attrs):
                if f"{way[1]}.{attrs[used]}" in self.project.packages:
                    way, used = ("module", f"{way[1]}.{attrs[used]}"), used + 1
                    continue
                rel = self.project.by_module.get(way[1])
                nexts = self.ways(rel, attrs[used]) if rel else ()
                used += 1
                way = nexts[0] if nexts else None
                work.extend((n, used) for n in nexts[1:])
            key = self.way_key((way, used))
            if key not in seen:
                seen.add(key)
                out.append((way, used))
            steps += 1
            if way == TOO_MANY_WAYS or steps > MAX_WAYS:
                return [first, (TOO_MANY_WAYS, 0)]
        return out

    def import_ways(self, binding):
        """`ways` of what one import gives its name."""
        if binding[0] != "from":
            return (binding,)
        if f"{binding[1]}.{binding[2]}" in self.project.packages:
            return (("module", f"{binding[1]}.{binding[2]}"),)
        rel = self.project.by_module.get(binding[1])
        return self.ways(rel, binding[2]) if rel else ()

    @staticmethod
    def way_key(found):
        way, used = found
        return (way[:3] if way is not None else None, used)

    def ways(self, rel, name):
        """What name `name` of module `rel` may hold, through the project
        modules it is imported from: `resolve_chain`'s kinds, one for each
        way it is bound (its `def`, its class, its assignments, each
        import). A name of one way has one. None is among them where one
        of these modules may bind it by what is not read: a star import,
        a builtin's name bound in some branch only, `globals()["log"] = f`
        or another function's `global log` after a `def` or an import
        (`rebound`)."""
        key = (rel, name)
        found = self.ways_table.get(key)
        if found is not None:
            return found
        out, seen, work = {}, {key}, [key]
        while work:
            r, n = work.pop()
            module = self.modules[r]
            for kind, table in (("function", module.functions), ("class", module.classes), ("state", module.state)):
                if n in table:
                    out.setdefault((kind, r, n), (kind, r, n))
            given = module.given.get(n, {})
            if module.answer(n, MEMBER_ORDER) is None and not module.beside_star(n) or self.rebound_def(module, n):
                out.setdefault(None, None)
            for binding in given.values():
                if binding[0] != "from":
                    out.setdefault(binding[:3], binding)
                elif f"{binding[1]}.{binding[2]}" in self.project.packages:
                    way = ("module", f"{binding[1]}.{binding[2]}")
                    out.setdefault(way, way)
                else:
                    nxt = (self.project.by_module.get(binding[1]), binding[2])
                    if nxt[0] in self.modules and nxt not in seen:
                        seen.add(nxt)
                        work.append(nxt)
            if len(out) + len(work) > MAX_WAYS or len(given) > MAX_WAYS or len(seen) > MAX_MADE:
                out = {TOO_MANY_WAYS: TOO_MANY_WAYS}
                break
        found = self.ways_table[key] = tuple(out.values())
        return found

    def unbound_name(self, module, root, attrs, used):
        """`root` (or `root.attrs..`, through a project module), when no
        statement the facts read binds it, as `rel:name`; None for a
        builtin and for what every module has (`__file__`). A star import,
        `globals()` or another module's store may bind it, so what it holds
        is not known (issue #106). None too where every statement binding it
        is known and only `beside_star` leaves it without an answer."""
        others = self.all_ways(module, root, attrs)[1:]
        if others and all(way is not None for way, _ in others):
            return None
        if module.answer(root, ("binding",)) is None:
            return None if root in BUILTIN_NAMES or root in MODULE_NAMES else f"{module.rel}:{root}"
        named = attrs[:used]
        if named and named[-1] in MODULE_NAMES:
            return None
        return f"{module.rel}:{'.'.join([root, *named])}"

    def made_direct(self, rel, name):
        """What makes module-level `name` of `rel` by itself: nothing but
        the values bound to it, each as (rel, its node), or not known
        (`rebound`). Or, for such a node as `name`, `made_value`."""
        module = self.modules.get(rel)
        if isinstance(name, ast.AST):
            return self.made_value(module, name)
        values = module.values.get(name, ()) if module is not None else ()
        return (), (), (), self.rebound(rel, name), [(rel, value) for value in values]

    def made_value(self, module, value):
        """What the expression `value` at the top level of `module` calls
        (`logging.getLogger(..)`): (outside modules, builtins, project
        functions, unknown, the module-level names it uses). A method of
        another call's result or of a literal is that call's or a builtin
        value's; so is one of a name a comprehension in the value binds (an
        item of what the value's own calls made). A callee that is none of
        an outside module's, a builtin, a project function, class or
        module-level name is unknown (a lambda called, a lambda's
        parameter, a name a star import brought). A name is the module's
        unless a comprehension or a lambda around it binds it
        (`inner_names`)."""
        external, builtins_used, calls, deps = set(), set(), set(), set()
        unknown = False
        inner, seen = inner_names(value), set()
        for node in ast.walk(value):
            if isinstance(node, (ast.Name, ast.Attribute)) and isinstance(node.ctx, ast.Load) \
                    and id(node) not in seen:
                # A whole chain at once (`helpers.SINK`,
                # `mod.LOG.getChild`), as in a function's body: its
                # root alone names nothing.
                chain = dotted_chain(node, seen)
                if chain is None:
                    continue
                root, attrs = chain
                first = node
                while isinstance(first, ast.Attribute):
                    first = first.value
                seen.add(id(first))
                if id(first) in inner:
                    continue
                ways = self.all_ways(module, root, attrs)
                for way, _ in ways[1:]:
                    if way is None or way[0] in ("many", "class", "module"):
                        unknown = True
                    elif way[0] == "state":
                        deps.add((way[1], way[2]))
                    elif way[0] == "external":
                        external.add(way[1])
                    elif way[0] == "function":
                        calls.add(f"{way[1]}:{way[2]}")
                found, used = ways[0]
                if found is None:
                    if root in BUILTIN_NAMES and module.answer(root, ("binding",)) is None:
                        # A builtin the name holds (`SINK = print`).
                        builtins_used.add(root)
                    elif self.unbound_name(module, root, attrs, used):
                        unknown = True
                elif found[0] == "state":
                    deps.add((found[1], found[2]))
                elif found[0] == "external":
                    external.add(found[1])
                elif found[0] == "function":
                    # A function held by the name (`SINK = emit`) is
                    # called by whoever calls the name (Argus's third
                    # review of PR #97).
                    calls.add(f"{found[1]}:{found[2]}")
                elif found[0] == "module":
                    unknown = True
                elif used < len(attrs) and not self.plain_attr((found[1], found[2]), attrs[used]):
                    # What a class holds (`Holder.LOG`): a method, or a
                    # value nothing settles.
                    named = self.method_of((found[1], found[2]), attrs[used])
                    if named is not None:
                        calls.add(named)
                    else:
                        unknown = True
            if not isinstance(node, ast.Call):
                continue
            root = node.func
            while isinstance(root, (ast.Attribute, ast.Subscript)):
                root = root.value
            if isinstance(root, (ast.Call,) + LITERAL_NODES):
                continue
            if not isinstance(root, ast.Name):
                unknown = True
                continue
            if id(root) in inner:
                # An item's method; an item or a lambda's own name called.
                unknown = unknown or root is node.func or inner[id(root)] == "param"
                continue
            chain = dotted_chain(node.func)
            attrs = chain[1] if chain is not None else []
            found, used = self.resolve_chain(module, root.id, attrs)
            if found is None:
                if root.id in BUILTIN_NAMES:
                    builtins_used.add(root.id)
                else:
                    unknown = True
            elif found[0] == "function":
                calls.add(f"{found[1]}:{found[2]}")
            elif found[0] == "class":
                if node is value and id(node) in module.entered:
                    # What its `__iter__` or `__enter__` gives.
                    unknown = True
                elif used < len(attrs):
                    named = self.method_of((found[1], found[2]), attrs[used])
                    if named is not None:
                        calls.add(named)
            elif found[0] == "module":
                unknown = True
            # "external" and "state" are counted by the names above.
        return external, builtins_used, calls, unknown, deps

    def plain_attr(self, owner, attr):
        """Whether the body of class `owner` ((rel, name)) or of a project
        base binds `attr` only to values made of constants (`Color.RED`)
        and no code puts another on it from outside (`Color.RED = f()`), or
        `attr` is a name every class has (`Point.__name__`)."""
        if attr in CLASS_NAMES:
            return True
        line = self.lineage(owner)[0]
        filled = self.filled.get(attr, ())
        if None in self.filled or any(key in filled for key in (*line, SOME_CLASS, UNKNOWN_CLASS)):
            return False
        if attr in self.loose_names or any(key in self.attached.get(attr, ()) for key in line) \
                or any(key in self.attached_any for key in line) and self.may_put(attr):
            return False
        for key in line:
            plain = self.bound_names(key).get(attr)
            if plain is not None:
                return plain
        return False

    def bound_names(self, key):
        """The names the body of class `key` binds, each with whether every
        value it gets is made of constants. Read once per class."""
        out = self.bound_table.get(key)
        if out is None:
            out = self.bound_table[key] = {}
            for member in self.modules[key[0]].classes[key[1]].body:
                if isinstance(member, (ast.Assign, ast.AnnAssign)):
                    targets = member.targets if isinstance(member, ast.Assign) else [member.target]
                    names = [n for target in targets for n in stored_names(target)]
                    # Constants, and names of the body holding such.
                    plain = member.value is not None and all(
                        isinstance(n, PLAIN_NODES) or isinstance(n, ast.Name) and out.get(n.id)
                        for n in ast.walk(member.value))
                elif isinstance(member, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                    names, plain = [member.name], False
                else:
                    names = [n.id for n in ast.walk(member) if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store)]
                    plain = False
                for name in names:
                    out[name] = out.get(name, True) and plain
        return out

    def rebound_def(self, module, name):
        """Whether `rebound` or a `def` or `class` of the second reading
        (`hidden`: a `match` block's, whose effects no record holds) may
        give another value to `name`, which a `def`, a class or an import
        binds (for an assigned one `made_direct` asks)."""
        if name not in module.functions and name not in module.classes and name not in module.given:
            return False
        return name in module.hidden or self.rebound(module.rel, name)

    def rebound(self, rel, name):
        """Whether code of `rel` binds module-level `name` through the
        module's own dict or object (`globals()["X"] = f()`,
        `sys.modules[__name__].X = f()`), under a constant name, or in a
        function (`global X`), or binds any name so: a computed name, or
        the dict handed on (`exec(code, globals())`), where what stores to
        it is not read."""
        found = self.rebound_table.get(rel)
        if found is None:
            found = self.rebound_table[rel] = self.rebound_names(self.modules[rel])
        return found is None or None in found or name in found

    def rebound_names(self, module):
        """The names for `rebound`, None among them for any name."""
        names, fine, inner = set(), set(), set()

        def constant(node):
            return node.value if isinstance(node, ast.Constant) and type(node.value) is str else None

        def module_object(node):
            if isinstance(node, ast.Subscript):
                chain = dotted_chain(node.value)
                return isinstance(node.slice, ast.Name) and node.slice.id == "__name__" and chain is not None \
                    and (chain[1] or [chain[0]])[-1] == "modules"
            return isinstance(node, ast.Call) and len(node.args) == 1 and isinstance(node.args[0], ast.Name) \
                and node.args[0].id == "__name__" \
                and (node.func.attr if isinstance(node.func, ast.Attribute) else getattr(node.func, "id", None)) \
                in ("import_module", "__import__")

        def namespace(node):
            if isinstance(node, ast.Attribute):
                return node.attr == "__dict__" and module_object(node.value)
            return isinstance(node, ast.Call) and isinstance(node.func, ast.Name) \
                and (node.func.id == "globals" or node.func.id in ("vars", "locals") and id(node) not in inner) \
                and not node.args and self.resolve_chain(module, node.func.id, [])[0] is None
        for node in ast.walk(self.project.files[module.rel]):
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef)) \
                    and id(node) not in inner:
                inner.update(id(n) for n in ast.walk(node))
            if isinstance(node, ast.Global):
                names.update(node.names)
            elif isinstance(node, ast.Subscript) and namespace(node.value):
                fine.add(id(node.value))
                if not isinstance(node.ctx, ast.Load):
                    names.add(constant(node.slice))
            elif isinstance(node, ast.Attribute) and (namespace(node.value) or module_object(node.value)):
                fine.add(id(node.value))
                if module_object(node.value):
                    if not isinstance(node.ctx, ast.Load):
                        names.add(node.attr)
                elif node.attr in NAMESPACE_WRITES and id(node) not in fine:
                    names.add(None)
            elif isinstance(node, ast.Compare):
                fine.update(id(c) for c in node.comparators)
            elif isinstance(node, (ast.For, ast.comprehension)):
                fine.add(id(node.iter))
            elif isinstance(node, ast.Call):
                func = node.func
                # `"..".format(**globals())` hands on a copy.
                fine.update(id(k.value) for k in node.keywords if k.arg is None)
                if isinstance(func, ast.Attribute) and func.attr in NAMESPACE_WRITES and namespace(func.value):
                    fine.add(id(func))
                    if func.attr == "update":
                        names.update(k.arg for k in node.keywords)
                        if node.args:
                            names.add(None)
                    else:
                        names.add(constant(node.args[0]) if node.args else None)
                elif isinstance(func, ast.Name) and func.id == "exec" and len(node.args) == 1 and id(node) not in inner:
                    # Code run at the module's top level binds its names.
                    names.add(None)
                elif isinstance(func, ast.Name) and func.id in NAMESPACE_READERS:
                    fine.update(id(a) for a in node.args)
                elif isinstance(func, ast.Name) and func.id == "setattr" and len(node.args) == 3 \
                        and module_object(node.args[0]):
                    fine.add(id(node.args[0]))
                    names.add(constant(node.args[1]))
            if id(node) not in fine and (namespace(node) or module_object(node)):
                names.add(None)
        return names

    def made_by(self, rel, name):
        """What made module-level `name` of `rel`, with what made the
        module-level names its value uses (Momus's second review of PR
        #97: `LOG = logging.getLogger(..)` read by a function hid its
        `LOG.warning(..)`): (outside modules, builtins, project functions,
        unknown). A function reading the name uses them. Each name and each
        value, which many names may share (`for a, b in ROWS`), is read
        once, without recursion (a chain of n names is n steps); past
        MAX_MADE of them the answer is unknown. Names on a cycle (`A = [B,
        LOG]`, then `B = A`) have one answer, what made any of them
        (Tarjan's components)."""
        key = (rel, name)
        if key in self.made:
            return self.made[key]
        order, low, direct = {}, {}, {}
        entered, stack = [], []

        def enter(k):
            order[k] = low[k] = len(order)
            direct[k] = self.made_direct(*k)
            entered.append(k)
            stack.append((k, iter(direct[k][4])))
        enter(key)
        while stack:
            k, rest = stack[-1]
            for d in rest:
                if d in self.made:
                    continue
                if d not in order:
                    enter(d)
                    break
                low[k] = min(low[k], order[d])
            else:
                stack.pop()
                if stack:
                    low[stack[-1][0]] = min(low[stack[-1][0]], low[k])
                if low[k] == order[k]:
                    self.close_made(k, entered, direct)
        return self.made[key]

    def close_made(self, key, entered, direct):
        """Sets `made_by` of the names and values entered since `key`, all
        on a cycle with it (or `key` alone), and takes them off `entered`."""
        ring = [entered.pop()]
        while ring[-1] != key:
            ring.append(entered.pop())
        parts, unknown = (set(), set(), set()), False
        for k in ring:
            for d in [None, *direct[k][4]]:
                # What a name of the ring gives is in its own `direct`.
                got = direct[k] if d is None else self.made.get(d)
                if got is not None:
                    unknown = unknown or got[3]
                    for part, more in zip(parts, got):
                        part.update(more)
        if sum(map(len, parts)) > MAX_MADE:
            parts, unknown = ((), (), ()), True
        found = (*map(frozenset, parts), unknown)
        self.made.update((k, found) for k in ring)

    def holds_function(self, rel, name):
        """Whether module-level `name` of `rel` holds a project function or
        a builtin: each value bound to it at the top level is one (`SINK =
        print`, `PICK = rank`) or a module-level name that holds one (`OUT
        = SINK`), as `made_direct` names it. Calling it calls that. A class,
        an object, a lambda, a call's result, a name bound otherwise or
        anything else is not known (Argus's fourth review of PR #97:
        `MakeT = Tally`, `HOOK = Hook()` and `EMIT2 = lambda k: ..` called by
        name ran code no fact named). A chain of n names takes n steps; a
        cycle holds nothing known."""
        key = (rel, name)
        done = self.holds.get(key)
        if done is not None:
            return done
        opened = {}
        stack = [key]
        while stack:
            k = stack[-1]
            if k in self.holds:
                stack.pop()
                continue
            if k not in opened:
                follow = self.held_names(*k)
                opened[k] = follow
                waiting = [d for d in follow or () if d not in self.holds and d not in opened]
                if waiting:
                    stack.extend(waiting)
                    continue
            follow = opened[k]
            # A name still open here is on a cycle: not known.
            self.holds[k] = follow is not None and all(self.holds.get(d, False) for d in follow)
            stack.pop()
        return self.holds[key]

    def held_names(self, rel, name):
        """For `holds_function`: None when a value bound to module-level
        `name` of `rel` is no project function, builtin or module-level
        name (or a binding has no value), else the module-level names
        (rel, name) its values are."""
        module = self.modules.get(rel)
        values = module.values.get(name, []) if module is not None else []
        if not values or module.state.get(name) != len(values):
            return None
        follow = []
        others = len(self.ways(rel, name)) > 1
        for value in values:
            if others and isinstance(value, ast.Constant):
                # Calling it runs no code.
                continue
            chain = dotted_chain(value)
            if chain is None:
                return None
            for found, used in self.all_ways(module, *chain):
                if found is None:
                    if chain[1] or chain[0] not in BUILTIN_NAMES:
                        return None
                elif found[0] == "function" and used == len(chain[1]):
                    continue
                elif found[0] == "state" and used == len(chain[1]):
                    follow.append((found[1], found[2]))
                else:
                    return None
        return follow

    def member(self, rel, name, depth):
        target = self.modules.get(rel)
        if target is None:
            return None
        kind = target.answer(name, MEMBER_ORDER)
        if kind not in ("binding", None):
            return (kind, rel, name)
        if kind == "binding" and depth < 8:
            # A name the module imported (a re-export): follow it.
            binding = target.bindings[name]
            if binding[0] == "from":
                base_rel = self.project.by_module.get(binding[1])
                if f"{binding[1]}.{binding[2]}" in self.project.packages:
                    return ("module", f"{binding[1]}.{binding[2]}")
                return self.member(base_rel, binding[2], depth + 1) if base_rel else None
            if binding[0] == "module":
                return ("module", binding[1])
            return binding
        return None

    def changed_through(self, module, target, receiver, local):
        """The module state `target` reaches, as (rel, name), when storing
        to it changes that state: `STATE[k] = v`, `consts.LIMIT = 3`,
        `CACHE.append(x)`, `CONFIG.items.append(x)`. A local root
        (`self.x = 1`, `rows.append(r)`) changes nothing outside."""
        if isinstance(target, ast.Name) and not receiver:
            return None
        while isinstance(target, ast.Subscript):
            target = target.value
        chain = dotted_chain(target)
        if chain is None:
            return None
        root, attrs = chain
        if root in local:
            return None
        found, _ = self.resolve_chain(module, root, attrs)
        if found and found[0] in ("state", "function", "class"):
            return (found[1], found[2])
        return None

    def changes(self, module, node, local):
        """`change_targets(node)`, plus the first argument of a standard
        function that changes it in place (`heapq.heappush(h, x)`,
        `from bisect import insort; insort(xs, x)`), as a receiver. One
        that comes through a module of the project counts too
        (`util.heapq.heappush(h, x)`)."""
        out = change_targets(node)
        if not (isinstance(node, ast.Call) and node.args):
            return out
        func = node.func
        found = None
        if isinstance(func, ast.Name) and func.id not in local:
            found = module.imported.get(func.id)
        elif isinstance(func, ast.Attribute) and isinstance(func.value, ast.Name) \
                and func.value.id not in local:
            base = module.imported.get(func.value.id)
            if base is not None and base[1] is None:
                found = (base[0], func.attr)
        if found and found[1] in MUTATING_FUNCTIONS.get(found[0], ()) or self.changes_through(module, func, local):
            out = out + [(node.args[0], True)]
        return out

    def changes_through(self, module, func, local):
        """Whether `func` may name one of MUTATING_FUNCTIONS by way of a
        module of the project."""
        chain = dotted_chain(func)
        if chain is None or chain[0] in local:
            return False
        for way, used in self.all_ways(module, *chain):
            if way is not None and way[0] == "external":
                names = [*([way[2]] if way[2] else ()), *chain[1][used:]]
                if len(names) == 1 and names[0] in MUTATING_FUNCTIONS.get(way[1], ()):
                    return True
        return False

    # ---- what a module runs when it is imported

    def calls_program(self, module, node):
        """Whether evaluating `node` at import calls a project function or
        class, or reads, writes or ends the program (the IMPORT_IO_*
        tables)."""
        for inner in ast.walk(node):
            if not isinstance(inner, ast.Call):
                continue
            func = inner.func
            if isinstance(func, ast.Attribute) and func.attr in IMPORT_IO_METHODS:
                return True
            chain = dotted_chain(func)
            if chain is None:
                continue
            root, attrs = chain
            found, _ = self.resolve_chain(module, root, attrs)
            if found is None:
                if not attrs and root in IMPORT_IO_BUILTINS:
                    return True
            elif found[0] in ("function", "class"):
                return True
            elif found[0] == "external":
                imported = module.imported.get(root)
                if found[1] in IMPORT_IO_MODULES or (attrs and (found[1], attrs[0]) in IMPORT_IO_FUNCTIONS):
                    return True
                # `from sys import exit as bye; bye(0)`
                if imported and imported[1] and (imported[0].split(".")[0], imported[1]) in IMPORT_IO_FUNCTIONS:
                    return True
        return False

    def runs_at_import(self, module, body):
        """The line of the first top-level statement of a module that runs
        the program when it is imported, outside `if __name__ ==
        "__main__":` (Hermes-Jun's review round 3): an expression statement
        (`main()`, `sys.exit(..)`), a loop, `with`, `raise`, and an
        assignment, `if` or `assert` whose value calls a project function
        or class or reads, writes or ends the program. Imports, definitions,
        docstrings, plain values and harmless calls (`re.compile(..)`,
        `logging.getLogger(..)`) do not; an `if`, `try` or `match` counts by
        what it holds. None when there is none."""
        stack = list(reversed(body))
        while stack:
            stmt = stack.pop()
            if isinstance(stmt, QUIET_STATEMENTS):
                continue
            if isinstance(stmt, ast.Expr):
                if isinstance(stmt.value, ast.Constant):
                    continue
                return stmt.lineno
            if isinstance(stmt, (ast.Assign, ast.AnnAssign, ast.AugAssign)):
                if stmt.value is not None and self.calls_program(module, stmt.value):
                    return stmt.lineno
                continue
            if isinstance(stmt, ast.Assert):
                if self.calls_program(module, stmt):
                    return stmt.lineno
                continue
            if isinstance(stmt, ast.If):
                if is_main_guard(stmt.test):
                    stack.extend(reversed(stmt.orelse))
                    continue
                if self.calls_program(module, stmt.test):
                    return stmt.lineno
                stack.extend(reversed(stmt.body + stmt.orelse))
                continue
            if isinstance(stmt, ast.Try) or type(stmt).__name__ == "TryStar":
                stack.extend(reversed(stmt.body + [s for h in stmt.handlers for s in h.body]
                                      + stmt.orelse + stmt.finalbody))
                continue
            if isinstance(stmt, ast.Match):
                if self.calls_program(module, stmt.subject):
                    return stmt.lineno
                stack.extend(reversed([s for case in stmt.cases for s in case.body]))
                continue
            # Anything else runs at import: a loop, `with`, `raise`, and a
            # statement this does not know.
            return stmt.lineno
        return None

    # ---- the first pass: module state some code changes

    def class_attrs(self, owner):
        """The class-level names of a project class (`owner`: (rel,
        name)): assigned in its body (`X = 0`) or annotated `ClassVar`;
        not its fields or methods."""
        found = self.class_attr_names.get(owner)
        if found is not None:
            return found
        found = set()
        module = self.modules.get(owner[0])
        node = module.classes.get(owner[1]) if module else None
        for member in node.body if node is not None else ():
            if isinstance(member, ast.Assign):
                found.update(t.id for t in member.targets if isinstance(t, ast.Name))
            elif isinstance(member, ast.AnnAssign) and isinstance(member.target, ast.Name) \
                    and annotation_head(member.annotation) == "ClassVar":
                found.add(member.target.id)
        self.class_attr_names[owner] = found
        return found

    def class_attr_of(self, module, node, me, local, scope=None):
        """The attribute of a project class that `node` (`<x>.attr`)
        names, as (rel, class, attr, through an instance): `Config.MODE`
        (also through modules), and in a method (`me`: its class, its own
        object's name, its kind) `cls.MODE`, `type(self).MODE`,
        `self.__class__.MODE`, and `self.MODE` for a class-level name of
        its class (through the instance: storing to it binds the
        instance's own, changing what it holds changes the class's). With
        `scope` (`scope_getter`), also through a local holding a class and
        `type(x)` of another object."""
        base = node.value
        if me is not None and me[1] is not None:
            owner, own, kind = me
            if isinstance(base, ast.Name) and base.id == own:
                if kind == "class":
                    return owner + (node.attr, False)
                if node.attr in self.class_attrs(owner):
                    return owner + (node.attr, True)
                return None
            of = class_of(base)
            if isinstance(of, ast.Name) and of.id == own:
                return owner + (node.attr, False)
        # A local holding an object's class (`cls = type(self)`) and the
        # class of another object (`type(t)`), through `scope` (Momus's
        # review of PR #95, issue #96): the class when known, else
        # UNKNOWN_CLASS (some class having that class-level name). `scope`
        # gives it when first asked: most functions never ask.
        if scope is not None:
            of = class_of(base)
            if of is not None or isinstance(base, ast.Name):
                aliases, hinted = scope()
                if isinstance(base, ast.Name) and base.id in aliases:
                    return aliases[base.id] + (node.attr, False)
                if of is not None:
                    return object_class(of, me, hinted) + (node.attr, False)
        chain = dotted_chain(base)
        if chain is None or chain[0] in local:
            return None
        found, used = self.resolve_chain(module, chain[0], chain[1])
        if found is not None and found[0] == "class" and used == len(chain[1]):
            return (found[1], found[2], node.attr, False)
        return None

    def class_change(self, module, target, receiver, me, local, scope=None):
        """The project class attribute a change (`changes`) makes, as
        (rel, class, attr, the attribute node): storing to it outside the
        class body, or changing what it holds (`cls.seen.append(x)`,
        `Rates.table[k] = v`, `self.SHARED.add(x)`). The class is
        UNKNOWN_CLASS when the object's class is not known (`type(t).n +=
        1`)."""
        node, inner = target, receiver
        while isinstance(node, (ast.Attribute, ast.Subscript)):
            if isinstance(node, ast.Attribute):
                found = self.class_attr_of(module, node, me, local, scope)
                if found is not None and (inner or not found[3]):
                    return found[:3] + (node,)
            node = node.value
            inner = True
        return None

    def class_scope(self, module, func, me):
        """`scope` for `class_attr_of` in `func`: its local names bound
        only to an object's class (`cls = type(self)`, `k = t.__class__`)
        or to a project class (`k = Ticket`, `for k in (Ticket,):`), name
        -> the class ((rel, name): the own object's, a parameter hinted
        with a project class, the class named) or UNKNOWN_CLASS (another
        object, more than one class, a name also bound otherwise, a
        parameter: before the binding it holds what the caller gave); and
        the parameters hinted with a project class. One walk of the
        body."""
        hinted = {}
        args = func.args
        params = {a.arg for a in args.posonlyargs + args.args + args.kwonlyargs}
        params.update(a.arg for a in (args.vararg, args.kwarg) if a is not None)
        for a in args.posonlyargs + args.args + args.kwonlyargs:
            # One that may be of another class is an object of no known class.
            found, sure = self.annotated_classes(module, a.annotation)
            if sure:
                hinted[a.arg] = found[0]
        bound, stores = {}, {}
        # A name bound to a class named outright (`k = Ticket`), or a loop
        # over a tuple or list of such (`for k in (Ticket, Other):`),
        # resolved once the walk knows the function's own names (Momus's
        # review of PR #97).
        named = []
        for stmt in func.body:
            for node in ast.walk(stmt):
                if isinstance(node, ast.Name) and isinstance(node.ctx, (ast.Store, ast.Del)):
                    stores[node.id] = stores.get(node.id, 0) + 1
                elif isinstance(node, ast.Assign) and len(node.targets) == 1 \
                        and isinstance(node.targets[0], ast.Name):
                    of = class_of(node.value)
                    if of is not None:
                        bound.setdefault(node.targets[0].id, []).append(object_class(of, me, hinted))
                    elif isinstance(node.value, (ast.Name, ast.Attribute)):
                        named.append((node.targets[0].id, [node.value]))
                elif isinstance(node, (ast.For, ast.AsyncFor)) and isinstance(node.target, ast.Name) \
                        and isinstance(node.iter, (ast.Tuple, ast.List)) and node.iter.elts:
                    named.append((node.target.id, node.iter.elts))
        for name, values in named:
            classes = set()
            for value in values:
                chain = dotted_chain(value)
                if chain is None or chain[0] in stores or chain[0] in params:
                    classes = None
                    break
                found, used = self.resolve_chain(module, chain[0], chain[1])
                if found is None or found[0] != "class" or used != len(chain[1]):
                    classes = None
                    break
                classes.add((found[1], found[2]))
            if classes is not None:
                bound.setdefault(name, []).append(classes.pop() if len(classes) == 1 else UNKNOWN_CLASS)
        aliases = {}
        for name, found in bound.items():
            same = all(f == found[0] for f in found) and stores.get(name) == len(found) \
                and name not in params
            aliases[name] = found[0] if same else UNKNOWN_CLASS
        return aliases, hinted

    def scope_getter(self, module, func, me):
        """`scope` for `class_attr_of`: gives `class_scope` of `func`,
        walking the body on the first call only, once per function across
        `collect_class_changes` and `functions` (two more walks of every
        body made the facts of 8000 functions 20% slower)."""
        def get():
            found = self.class_scopes.get(id(func))
            if found is None:
                found = self.class_scopes[id(func)] = self.class_scope(module, func, me)
            return found
        return get

    def class_attr_index(self):
        """Class-level name -> the classes ((rel, name)) having it; made
        when first asked."""
        if self.attr_index is None:
            self.attr_index = {}
            for rel, module in self.modules.items():
                for name in module.classes:
                    for attr in self.class_attrs((rel, name)):
                        self.attr_index.setdefault(attr, []).append((rel, name))
        return self.attr_index

    def method_context(self, owner, func):
        """`me` for `class_attr_of`: a method's class, own object's name
        and kind."""
        kind = "class" if func.name in CLASS_METHODS else method_kind(func)
        first = func.args.posonlyargs + func.args.args
        own = first[0].arg if kind != "static" and first else None
        return (owner, own, kind)

    def collect_class_changes(self, module):
        """The class attributes changed anywhere in `module` (Argus's review
        of PR #90, issue #92: `cls.made += 1` in a class method; a method
        reading `cls.made` then reads changing state)."""
        tree = self.project.files[module.rel]
        scopes = []
        for node in tree.body:
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                scopes.append((node, None))
            elif isinstance(node, ast.ClassDef):
                for child in node.body:
                    if isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef)):
                        scopes.append((child, self.method_context((module.rel, node.name), child)))
                    else:
                        for inner in ast.walk(child):
                            self.attach(module, inner, None, None, set(), None)
            else:
                for inner in ast.walk(node):
                    for target, receiver in self.changes(module, inner, set()):
                        self.class_changed(self.class_change(module, target, receiver, None, set()))
                    self.attach(module, inner, None, None, set(), None)
        for func, me in scopes:
            _, local = scope_names(func)
            scope = self.scope_getter(module, func, me)
            for stmt in func.body:
                for inner in ast.walk(stmt):
                    for target, receiver in self.changes(module, inner, local):
                        self.class_changed(self.class_change(module, target, receiver, me, local, scope))
                    self.attach(module, inner, func, me, local, scope)

    def attach(self, module, node, func, me, local, scope):
        """A name statement `node` puts on a project class from outside its
        body, at the module's top level or in a function (`func`), by any
        of `attr_stores` (Argus's second review of PR #97, issue #106): a
        method of that name whose effects are not known. In `attached` for
        a class and a constant name, else in `loose_names` or for
        `settle_attached`. A literal value (`Cls.LIMIT = 3`) is no method.
        `setattr` changes the class attribute as a store does."""
        where = plain = None
        for target, name, value in self.attr_stores(module, node, local):
            literal = isinstance(value, LITERAL_NODES)
            if literal and plain is None:
                # Every target of one statement gets one value.
                plain = plain_value(value)
            if literal and plain:
                continue
            owner = self.stored_class(module, target, func, me, local, scope)
            chain = dotted_chain(target) if target is not None else None
            if chain is not None and chain[0] not in local:
                # A class of this name another statement binds.
                others = [c for c in self.classes_named(module, *chain) if c != owner]
            else:
                others = []
            if owner is None and not others:
                continue
            if literal:
                # No method, but no constant either (`Holder.LOGS = [LOG]`).
                known = type(name) is str
                for cls in [owner, *others]:
                    if cls is not None:
                        self.filled.setdefault(name if known else None, set()).add(cls if known else SOME_CLASS)
                continue
            # A comprehension has no line of its own.
            line = getattr(node, "lineno", None) or target.lineno
            if type(name) is not str and where is None:
                # The whole statement, written out once for all it binds.
                where = (line, f"{module.rel}:", source_text(node).strip())
            if name is not None and type(name) is not str:
                self.name_source(module, target, name, func)
                name = None
            for cls in [owner, *others]:
                self.attach_to(cls, name, where or (line, f"{module.rel}:", target))
                if cls not in (None, SOME_CLASS, UNKNOWN_CLASS) and name is not None and isinstance(node, ast.Call):
                    self.class_changed(cls + (name,))

    def attach_to(self, owner, name, where):
        """Notes for `attach` that `name` (None: a computed one) is put on
        `owner` (`stored_class`) at `where`, whose last part may be the
        object's expression."""
        if owner is None:
            return
        if name is not None and owner in (SOME_CLASS, UNKNOWN_CLASS):
            self.loose_names.add(name)
            if name in INSTANCE_HOOKS or name in ACCESS_HOOKS:
                self.loose_hooks.setdefault((name, owner == UNKNOWN_CLASS), hook_place(where, name))
        elif owner == SOME_CLASS:
            self.some_any = self.some_any or where
        elif owner == UNKNOWN_CLASS:
            self.every_any = self.every_any or where
        elif name is None:
            self.attached_any.setdefault(owner, where)
        else:
            self.attached.setdefault(name, set()).add(owner)
            if name in ACCESS_HOOKS:
                self.attached_hooks.setdefault(owner, set()).add(hook_place(where, name))

    def attr_stores(self, module, node, local):
        """The attributes `node` binds, as (the object's expression or
        None, the name or None when not known, the value or None):
        targets of an assignment, a loop, a `with` and a comprehension,
        `setattr(x, n, v)`, also by another name of `setattr` (a computed
        `n` as its expression). `setattr` handed on or kept may store
        anything on what goes with it."""
        if isinstance(node, (ast.Assign, ast.AnnAssign)):
            targets = node.targets if isinstance(node, ast.Assign) else [node.target]
            if isinstance(node.value, (ast.Name, ast.Attribute)) and id(node.value) in self.held_values(module):
                # `put = setattr` of the module: read where `put` is.
                self.setattr_called.add(id(node.value))
            for target in targets if node.value is not None else ():
                if isinstance(target, ast.Attribute):
                    yield target.value, target.attr, node.value
                elif isinstance(target, (ast.Tuple, ast.List)):
                    for leaf in stored_attrs(target):
                        yield leaf.value, leaf.attr, None
        elif isinstance(node, (ast.For, ast.AsyncFor, ast.comprehension)):
            for leaf in stored_attrs(node.target):
                yield leaf.value, leaf.attr, None
        elif isinstance(node, (ast.With, ast.AsyncWith)):
            for item in node.items:
                if item.optional_vars is not None:
                    for leaf in stored_attrs(item.optional_vars):
                        yield leaf.value, leaf.attr, None
        elif isinstance(node, ast.Call):
            if self.is_setattr(module, node.func, local):
                self.setattr_called.add(id(node.func))
                args = node.args
                if any(isinstance(a, ast.Starred) for a in args[:3]) or len(args) != 3:
                    yield (args[0] if args and not isinstance(args[0], ast.Starred) else None), None, None
                else:
                    constant = isinstance(args[1], ast.Constant) and type(args[1].value) is str
                    yield args[0], args[1].value if constant else args[1], args[2]
            else:
                # Handed on (`partial(setattr, Loud, "strip")`): it may
                # store on what goes with it.
                args = node.args + [k.value for k in node.keywords]
                given = {id(a) for a in args if self.is_setattr(module, a, local)}
                self.setattr_called |= given
                for a in args if given else ():
                    if isinstance(a, (ast.Name, ast.Attribute)):
                        if id(a) not in given:
                            yield a, None, None
                    elif not isinstance(a, ast.Constant):
                        # `map(setattr, [Loud], ..)`.
                        yield None, None, None
        elif isinstance(node, (ast.Name, ast.Attribute)) and isinstance(node.ctx, ast.Load) \
                and id(node) not in self.setattr_called:
            if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Attribute):
                # A chain is read once, whole.
                self.setattr_called.add(id(node.value))
            if self.is_setattr(module, node, local):
                yield None, None, None

    def held_values(self, module):
        """The ids of the values the module-level names of `module` get."""
        found = self.held_table.get(module.rel)
        if found is None:
            found = self.held_table[module.rel] = {id(v) for values in module.values.values() for v in values}
        return found

    def name_source(self, module, target, name, func):
        """Notes what a computed name `name` put on `target` in `func` (None:
        at the module's top level) may be, beside what the project spells:
        such a name in another case (`put_cases`, `n.lower()`), its
        constant start and end (`put_parts`, `"visit_" + n`), a method's
        name where `target`'s own names are listed (`vars(cls)`), and any
        name (`put_any`) where another object's are (`dir(str)`) or
        another call or a slice makes it (`n.replace("-", "_")`, `n[1:]`)."""
        key = id(func) if func is not None else module.rel
        listed = self.listed.get(key)
        if listed is None:
            code = [func] if func is not None else [
                s for s in self.project.files[module.rel].body
                if not isinstance(s, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef))]
            made = {}
            for bound, value in (pair for s in code for pair in made_names(s)):
                made.setdefault(bound, []).append(value)
            listed = self.listed[key] = {object_key(x) for s in code for x in listed_objects(s)}, made
        listed, made = listed
        own = object_key(target) in listed
        self.put_methods = self.put_methods or own
        self.put_any = self.put_any or len(listed) > int(own)
        # What makes a name is read the first time it is put on something.
        for value in made.pop(name.id, []) if isinstance(name, ast.Name) else [name]:
            if id(value) in self.read_names:
                # `a, b = f(..)`: read with the first of them.
                continue
            # Kept, so that no later one gets its id (`made_names` makes one
            # for `n += "_x"`).
            self.read_names[id(value)] = value
            parts = name_parts(value)
            inner = value.value if isinstance(value, ast.Subscript) else value
            self.put_words = self.put_words or any(split_call(n) for n in ast.walk(value))
            if split_call(inner) and (isinstance(inner.func.value, ast.Constant) or name_parts(inner.func.value) is None):
                continue
            if parts == ("", "") and isinstance(value, ast.Call) and isinstance(value.func, ast.Attribute) \
                    and value.func.attr in ("lower", "upper") and name_parts(value.func.value) is None:
                self.put_cases.add(value.func.attr)
            elif parts is not None:
                self.put_parts.add(parts)
                self.put_any = self.put_any or parts == ("", "") or len(self.put_parts) > MAX_PARTS

    def put_on(self, owner, name):
        """Whether code may put a method `name` on the class `owner` by a
        store whose class or name is not known (`cls.run = f` with `cls` a
        parameter, `setattr(Loud, n, f)`), on it or on a project base.
        `attached` has the rest."""
        return name in self.loose_names or bool(self.attached_any) and self.may_put(name) \
            and any(c in self.attached_any for c in self.lineage(owner)[0])

    def may_put(self, name):
        """Whether a store under a computed name may be of `name`: one the
        project spells (`spelled_names`), a method's (`vars(cls)`), or one
        `name_source` found."""
        found = self.put_table.get(name)
        if found is None:
            if self.spelled is None:
                spelled = self.spelled_names()
                self.spelled = spelled | {getattr(name, case)() for name in spelled for case in self.put_cases}
            found = self.put_table[name] = self.put_any or name in self.spelled \
                or self.put_methods and name in self.methods_by_name \
                or any(name.startswith(a) and name.endswith(b) for a, b in self.put_parts)
        return found

    def spelled_names(self):
        """The names the project's code has a value for: its string
        constants (`"strip"`, `"strip split".split()`; not docstrings), the
        names of its functions and classes (`f.__name__`), of what a class
        body binds (an enum's member) and of keyword arguments. A method's
        is not among them: what a call of that name runs is judged by the
        method already."""
        out, methods = set(), set()
        for tree in self.project.files.values():
            stack = [tree]
            while stack:
                node = stack.pop()
                if isinstance(node, ast.Expr) and isinstance(node.value, ast.Constant):
                    continue
                if isinstance(node, ast.Constant) and type(node.value) is str:
                    if self.put_words:
                        # A string some code cuts into names.
                        out.update("".join(c if c == "_" or c.isalnum() else " " for c in node.value).split())
                    elif node.value.isidentifier():
                        out.add(node.value)
                elif isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) \
                        and node.func.attr == "split" and isinstance(node.func.value, ast.Constant) \
                        and type(node.func.value.value) is str:
                    out.update(node.func.value.value.replace(",", " ").split())
                elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)) \
                        and id(node) not in methods:
                    out.add(node.name)
                elif isinstance(node, ast.keyword) and node.arg is not None:
                    out.add(node.arg)
                if isinstance(node, ast.ClassDef):
                    for child in node.body:
                        if isinstance(child, (ast.Assign, ast.AnnAssign)):
                            for target in child.targets if isinstance(child, ast.Assign) else [child.target]:
                                out.update(stored_names(target))
                        elif isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef)):
                            methods.add(id(child))
                stack.extend(ast.iter_child_nodes(node))
        return out

    def is_setattr(self, module, func, local):
        """Whether expression `func` is `setattr`, by its own or another
        name (`put = setattr`), or `type.__setattr__`."""
        chain = dotted_chain(func) if isinstance(func, (ast.Name, ast.Attribute)) else None
        if chain is None or chain[0] in local:
            return False
        root, attrs = chain
        for found, used in self.all_ways(module, root, attrs):
            if found is None:
                put = root == "setattr" and not attrs or root == "type" and attrs == ["__setattr__"]
            elif found[0] == "state":
                put = used == len(attrs) and self.holds_function(found[1], found[2]) \
                    and "setattr" in self.made_by(found[1], found[2])[1]
            else:
                put = found[0] == "external" and found[1] == "builtins" \
                    and (attrs[-1] if attrs else found[2]) == "setattr"
            if put:
                return True
        return False

    def stored_class(self, module, target, func, me, local, scope):
        """The class ((rel, name)) the object `target` is, UNKNOWN_CLASS
        for the class of an object not known (`type(x)`), SOME_CLASS for
        what may be a class (a parameter, a loop's name, a call's result),
        None for an object that is no class: an instance the code makes or
        a project class hints, the method's own object, a function, a
        module, what an outside module gives."""
        if target is None or isinstance(target, ast.Name) and target.id in self.nested_params(func):
            return SOME_CLASS
        found = self.class_attr_of(module, ast.Attribute(value=target, attr="", ctx=ast.Load()), me, local, scope)
        if found is not None:
            return None if found[3] else found[:2]
        if class_of(target) is not None:
            return UNKNOWN_CLASS
        if self.is_object(module, target, local):
            return None
        chain = dotted_chain(target)
        if chain is None:
            return SOME_CLASS
        root, attrs = chain
        if root in local:
            if attrs:
                return SOME_CLASS
            if me is not None and root == me[1] or root in scope()[1]:
                return None
            values = self.local_values(func).get(root)
            return None if values and self.all_objects((id(func), root), module, values, local) else SOME_CLASS
        found, used = self.resolve_chain(module, root, attrs)
        if found is None or found[0] == "class" or used < len(attrs):
            return SOME_CLASS
        if found[0] != "state":
            return None
        other = self.modules[found[1]]
        values = other.values.get(found[2], ())
        made = values and len(values) == other.state.get(found[2]) == other.plain.get(found[2]) \
            and self.all_objects(found[1:3], other, values, ())
        return None if made else SOME_CLASS

    def all_objects(self, key, module, values, local):
        """Whether each of `values`, those of the name `key`, gives an
        instance (`is_object`)."""
        found = self.object_names.get(key)
        if found is None:
            found = self.object_names[key] = all(self.is_object(module, v, local) for v in values)
        return found

    def is_object(self, module, value, local):
        """Whether expression `value` gives an instance: a literal, a
        display, an instance of a project class made here."""
        if isinstance(value, LITERAL_NODES + (ast.Dict, ast.List, ast.Set, ast.Tuple)):
            return True
        chain = dotted_chain(value.func) if isinstance(value, ast.Call) else None
        if chain is None or chain[0] in local:
            return False
        found, used = self.resolve_chain(module, *chain)
        return found is not None and found[0] == "class" and used == len(chain[1])

    def nested_params(self, func):
        """The names more than one of `func` and the functions in it have
        as a parameter (`self` of a nested `def inner(self)`)."""
        if func is None:
            return ()
        found = self.param_table.get(id(func))
        if found is None:
            times = collections.Counter(a.arg for n in ast.walk(func) if isinstance(n, ast.arguments)
                                        for a in all_args(n))
            found = self.param_table[id(func)] = {name for name, n in times.items() if n > 1}
        return found

    def local_values(self, func):
        """The names `func` (its nested functions included) binds only by
        plain assignments, each with the values. One walk of the body."""
        found = self.local_table.get(id(func))
        if found is None:
            values, stores = {}, {a.arg: 1 for n in ast.walk(func) if isinstance(n, ast.arguments) for a in all_args(n)}
            for node in ast.walk(func):
                if isinstance(node, ast.Assign):
                    for target in node.targets:
                        if isinstance(target, ast.Name):
                            values.setdefault(target.id, []).append(node.value)
                elif isinstance(node, ast.Name) and not isinstance(node.ctx, ast.Load):
                    stores[node.id] = stores.get(node.id, 0) + 1
            found = {n: v for n, v in values.items() if stores.get(n) == len(v)}
            self.local_table[id(func)] = found
        return found

    def settle_attached(self):
        """After every module: the classes a store under a computed name
        may be on when its object is not known."""
        everyone = [(rel, name) for rel, m in self.modules.items() for name in m.classes]
        used = sorted(self.value_classes()) if self.some_any or self.loose_hooks else ()
        where = self.every_any or self.some_any
        for owner in (everyone if self.every_any else used) if where else ():
            self.attached_any.setdefault(owner, where)
        if self.attached_any and any(self.may_put(hook) for hook in ACCESS_HOOKS):
            for owner, found in self.attached_any.items():
                self.attached_hooks.setdefault(owner, set()).add(found)
        # What changes how an instance is made or read (`cls.__init__ = f`)
        # on a class not known: on each class used as a value, or on every
        # one (`type(x).__init__ = f`).
        for (hook, every), where in sorted(self.loose_hooks.items(), key=lambda h: h[0]):
            for owner in everyone if every else used:
                self.attach_to(owner, hook, where)
        if self.attached_any:
            self.any_hooks = {hook for hook in INSTANCE_HOOKS if self.may_put(hook)}
        # `is_setattr` asked before every store was known (`plain_attr`).
        self.made.clear()

    def value_classes(self):
        """The project classes some code uses as values (`install(Loud)`,
        `for C in (Loud, Other)`, `return Loud`, `C = Loud`), hands on as
        its own class (`type(self)`, a class method's `cls`), asks for its
        subclasses, or decorates with what is not an outside module's.
        Naming a class to make an instance, to derive from, annotate,
        compare, catch, raise or match, or for an attribute of it, hands
        it to nothing. A class reached as `type(x)` of an object not known
        is not followed."""
        out = set()
        for rel, module in self.modules.items():
            for stmt in self.project.files[rel].body:
                if isinstance(stmt, ast.ClassDef):
                    if any(self.may_store(module, d) for d in stmt.decorator_list):
                        out.add((rel, stmt.name))
                    for child in stmt.decorator_list + stmt.body:
                        me = self.method_context((rel, stmt.name), child) \
                            if isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef)) else None
                        self.values_in(module, child, me, out)
                else:
                    self.values_in(module, stmt, None, out)
        return out

    def may_store(self, module, decorator):
        """Whether `decorator` may hand its class to code of the project: it
        is not an outside module's, or is given arguments that are no
        literals (`partial(install, ..)`)."""
        args = []
        while isinstance(decorator, ast.Call):
            args += decorator.args + [k.value for k in decorator.keywords]
            decorator = decorator.func
        chain = dotted_chain(decorator)
        found = self.resolve_chain(module, *chain)[0] if chain is not None else None
        return found is None or found[0] != "external" or not all(isinstance(a, LITERAL_NODES) for a in args)

    def values_in(self, module, top, me, out):
        """Adds to `out` the classes statement `top` uses as values."""
        local = scope_names(top)[1] if isinstance(top, (ast.FunctionDef, ast.AsyncFunctionDef)) else ()
        stack = [top]
        while stack:
            node = stack.pop()
            if class_of(node) is not None:
                found = object_class(class_of(node), me, {})
                if found != UNKNOWN_CLASS:
                    out.add(found)
                stack.append(class_of(node))
                continue
            skip = unvalued(node)
            if isinstance(node, (ast.Name, ast.Attribute)):
                chain = dotted_chain(node)
                if chain is None:
                    # To what the chain starts from (`f(x).a.b`) at once.
                    while isinstance(node, ast.Attribute) and class_of(node) is None:
                        node = node.value
                    if class_of(node) is None:
                        stack.append(node)
                    continue
                root, attrs = chain
                if attrs and attrs[-1] == "__subclasses__":
                    attrs = attrs[:-1]
                if root in local:
                    if not attrs and me is not None and me[2] == "class" and root == me[1]:
                        out.add(me[0])
                    continue
                for found, used in self.all_ways(module, root, attrs):
                    if found is not None and found[0] == "class" and used == len(attrs):
                        out.add((found[1], found[2]))
                continue
            stack.extend(c for c in ast.iter_child_nodes(node) if id(c) not in skip)

    def class_changed(self, found):
        """Notes a change `class_change` found: a known class's attribute,
        or the name changed on an object of no known class."""
        if found is None:
            return
        if found[:2] == UNKNOWN_CLASS:
            self.changed_any_attrs.add(found[2])
        else:
            self.changed_class_attrs.add(f"{found[0]}:{found[1]}.{found[2]}")

    def collect_changes(self):
        self.setattr_called = set()
        for module in self.modules.values():
            self.collect_class_changes(module)
        self.settle_attached()
        # A name changed on an object of no known class (`type(t).n += 1`):
        # every class having it as a class-level name (issue #96). Once
        # per name, so n such changes of one name cost n, not n * classes.
        index = self.class_attr_index() if self.changed_any_attrs else {}
        for attr in self.changed_any_attrs:
            for owner in index.get(attr, ()):
                self.changed_class_attrs.add(f"{owner[0]}:{owner[1]}.{attr}")
        for rel_attr in self.changed_class_attrs:
            rel, name = rel_attr.split(":", 1)
            self.changed_state.add((rel, name))
            attr = name.rsplit(".", 1)[1]
            self.changed_attr_names.add(attr)
            known = self.changed_by_attr.get(attr)
            if known is None or rel_attr < known:
                self.changed_by_attr[attr] = rel_attr
        for module in self.modules.values():
            for name, count in module.state.items():
                if count > 1:
                    self.changed_state.add((module.rel, name))
            for node in ast.walk(self.project.files[module.rel]):
                if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                    declared, local = scope_names(node)
                    for name in declared:
                        self.changed_state.add((module.rel, name))
                    for stmt in node.body:
                        for inner in ast.walk(stmt):
                            for target, receiver in self.changes(module, inner, local):
                                found = self.changed_through(module, target, receiver, local)
                                if found:
                                    self.changed_state.add(found)
                elif isinstance(node, ast.Module):
                    # Top-level code changing another module's state.
                    for stmt in node.body:
                        if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                            continue
                        for inner in ast.walk(stmt):
                            for target, receiver in self.changes(module, inner, set()):
                                found = self.changed_through(module, target, receiver, set())
                                if found:
                                    self.changed_state.add(found)

    # ---- the second pass: one record per function

    def functions(self):
        out = []
        for rel in sorted(self.modules):
            module = self.modules[rel]
            for node in self.project.files[rel].body:
                if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                    out.append(self.function(module, node, node.name, None))
                elif isinstance(node, ast.ClassDef):
                    defs = [c for c in node.body if isinstance(c, (ast.FunctionDef, ast.AsyncFunctionDef))]
                    counts = {}
                    for child in defs:
                        counts[child.name] = counts.get(child.name, 0) + 1
                    for child in defs:
                        record = self.function(module, child, f"{node.name}.{child.name}", (rel, node.name))
                        # Two definitions of one name (a property and its
                        # setter): one id, so neither is moved.
                        record["duplicate"] = counts[child.name] > 1
                        out.append(record)
        return out

    def function(self, module, func, qualname, owner):
        """One function's record; `owner` is the (rel, class) of a method,
        None for a module-level function."""
        method = owner is not None
        kind = method_kind(func) if method else None
        code_line = min([func.lineno] + [d.lineno for d in func.decorator_list])
        params = []
        args = func.args
        for arg in args.posonlyargs + args.args:
            params.append({"name": arg.arg, "kind": "positional", "default": False})
        defaults = len(args.defaults)
        if defaults:
            for param in params[-defaults:]:
                param["default"] = True
        if args.vararg:
            params.append({"name": args.vararg.arg, "kind": "var_positional", "default": False})
        for arg, default in zip(args.kwonlyargs, args.kw_defaults):
            params.append({"name": arg.arg, "kind": "keyword_only", "default": default is not None})
        if args.kwarg:
            params.append({"name": args.kwarg.arg, "kind": "var_keyword", "default": False})
        param_names = {p["name"] for p in params}
        # A method changing its own object (`self.x = ..`) is not changing
        # an argument the caller handed over.
        if method and params:
            param_names.discard(params[0]["name"])
        # `xs += [x]` on a parameter changes the caller's list (or, with a
        # mutable default, the default kept between calls), unless the
        # annotation says the value is immutable (`n += 1` on an `int`).
        immutable = {a.arg for a in args.posonlyargs + args.args + args.kwonlyargs
                     if immutable_hint(a.annotation)}
        declared, local = scope_names(func)
        if owner is not None:
            local |= type_params(self.modules[owner[0]].classes[owner[1]])
        # Names the body imports are read as the module's imports would be
        # (`import subprocess` in a function is subprocess's), not as
        # locals no fact settles.
        defined, import_nodes, held, loose = local_definitions(func)
        imports = ImportScope(self.project, module, import_nodes, held, loose)
        scope = imports if imports.names else module
        nested = generator = mutates_self = False
        calls, classes, external, builtins_used = set(), set(), set(), set()
        reads_state, writes_state, mutated = set(), set(), set()
        for name in declared:
            writes_state.add(f"{module.rel}:{name}")
        # The method's own object (`self`; a class method's `cls`), and the
        # classes whose methods it may call: its own, and those its
        # parameters and return are annotated with (`method_calls`).
        own = params[0]["name"] if method and kind != "static" and params \
            and params[0]["kind"] == "positional" else None
        me = (owner, own, kind) if method else None
        # `sure`: those of them named for sure (`annotated_classes`).
        seeds = {owner} if method else set()
        sure = set(seeds)
        for annotation in [*(a.annotation for a in args.posonlyargs + args.args + args.kwonlyargs), func.returns]:
            named, known = self.annotation_classes(module, annotation)
            seeds |= named
            sure |= known
        # The objects whose class these settle: the own object and the
        # annotated parameters, one field down (`self.prev.m()`), and a
        # class or module named outright (`Point.parse`). A method name used
        # on anything else is `far` (`method_calls`).
        rooted = {a.arg for a in args.posonlyargs + args.args + args.kwonlyargs
                  if a.annotation is not None}
        if own is not None:
            rooted.add(own)
        every_param = {p["name"] for p in params}
        # What a receiver holds when the source says (issue #96): BUILTIN
        # for a builtin value (a literal, `dict()`, a local only ever bound
        # to such, a loop or comprehension name over `list[str]`, a
        # parameter or field annotated with builtin types), whose
        # attributes are no project methods; a project class for the own
        # object, an annotated parameter and the fields their annotations
        # lead to (`self.mid.leaf`, at most MAX_FIELD_DEPTH), whose methods
        # it may call; else None.
        hints = {a.arg: a.annotation for a in args.posonlyargs + args.args + args.kwonlyargs
                 if a.annotation is not None}
        builtin_locals, comp_names = self.builtin_names(module, func, hints, every_param, local)
        class_scope = self.scope_getter(module, func, me)
        # `twins`: the other project classes a receiver's annotation may
        # name; `unsure`: the receivers whose annotation may name something
        # else too, and the fields of such.
        kinds, twins, unsure = {}, {}, set()

        def receiver_kind(receiver, depth=0):
            key = id(receiver)
            if key in kinds:
                return kinds[key]
            kind, others, known = None, [], True
            if self.builtin_value(module, receiver, local):
                kind = BUILTIN
            elif isinstance(receiver, ast.Name):
                bound = comp_names.get(key)
                if bound is not None:
                    kind = BUILTIN if bound else None
                elif receiver.id == own:
                    kind = owner
                elif receiver.id in builtin_locals:
                    kind = BUILTIN
                elif receiver.id in hints:
                    kind, others, known = self.hint_kind(module, hints[receiver.id])
            elif isinstance(receiver, ast.Attribute) and depth < MAX_FIELD_DEPTH:
                base = receiver_kind(receiver.value, depth + 1)
                if base == BUILTIN:
                    kind = BUILTIN
                elif base is not None:
                    hint = self.field_hints(base).get(receiver.attr)
                    if hint is not None:
                        kind, others, known = self.hint_kind(self.modules[base[0]], hint)
                    if id(receiver.value) in unsure:
                        kind, known = None if kind == BUILTIN else kind, False
            kinds[key] = kind
            if others:
                twins[key] = others
            if not known:
                unsure.add(key)
            return kind

        def loose_kind(receiver):
            """Whether no annotation says for sure what `receiver` is."""
            return receiver_kind(receiver) is None or id(receiver) in unsure

        def settled(receiver):
            if isinstance(receiver, ast.Attribute):
                return isinstance(receiver.value, ast.Name) and receiver.value.id in rooted
            if not isinstance(receiver, ast.Name):
                return False
            if receiver.id in rooted:
                return True
            if receiver.id in every_param or receiver.id in local:
                return False
            return all(named is not None and named[0] in ("class", "module", "external")
                       for named, _ in self.all_ways(module, receiver.id, []))

        attrs = set()
        far = set()
        seen = set()
        # The calls of a method name a builtin value has on an object
        # nothing settles (`entry.get(k)`), by where the call ends (line,
        # column: what the hooks' CALL event gives back), and such a name
        # taken without a call (`key=entry.get`): suggest judges each by
        # what the cases called there (PR #97 review).
        deferred = set()
        call_of = {}
        # Calls of what no static fact settles (Argus's third review of
        # PR #97): a parameter or other local called by its bare name
        # (`out(k)`, also with a default `print`), a call's result, an item
        # or a lambda (`fs[0](k)`), a name nothing binds. Only a function
        # or class defined in the body (its code is read as this
        # function's) or a lambda bound to a local is known; a class
        # method's own class (`cls(..)`) makes that class. A method calling
        # what its object holds is one too: a name no method of its class
        # or project bases is (`self.sink(k)` with `self.sink = print`) or
        # only a base written `Base[int]` brings (`lineage_methods`),
        # or a method of a field no annotation settles (`self.log.info(..)`
        # with `self.log = logging.getLogger(..)`) whose name no project
        # method and no builtin value has.
        unknown_calls = set()

        def own_rooted(receiver):
            while isinstance(receiver, ast.Attribute):
                receiver = receiver.value
            return isinstance(receiver, ast.Name) and receiver.id == own

        # A value handed to a builtin that calls it (`called_args`) is known
        # only as a project function or builtin (Argus's fourth review of
        # PR #97): a lambda or a constant (read here), a function or class
        # defined in the body, a project function (`rank`, `mod.rank`), a
        # module-level name holding one (`holds_function`), a project
        # class's method (`Point.parse`) or the own object's (`self.rank`;
        # those are calls), a builtin (`str`, `str.lower`). The own object
        # (`map(self, ..)`, its `__call__`), what it holds (`self.emit`),
        # parameters, other locals, classes and outside modules' values are
        # not known, nor is a `*` or `**` argument that may hold it. A value
        # the source says is a builtin value (`repl: str` handed to
        # `re.sub`) is no callable: calling it runs no code.
        def known_callable(value):
            if isinstance(value, (ast.Lambda, ast.Constant)) or receiver_kind(value) == BUILTIN:
                return True
            chain = dotted_chain(value)
            if chain is None:
                return False
            root, names = chain
            if root == own:
                # Counted as a call where the walk reads it as an attribute.
                known = self.lineage_methods(owner)
                return len(names) == 1 and known is not None and names[0] in known
            if root in imports.loose:
                return False
            if root in local and root not in imports.names:
                return not names and root in defined
            return all([known_way(root, names, *way) for way in self.all_ways(scope, root, names)])

        def known_way(root, names, found, used):
            if found is None:
                return root in BUILTIN_NAMES
            if found[0] == "function":
                return used == len(names)
            if found[0] == "state":
                return used == len(names) and self.holds_function(found[1], found[2])
            if found[0] == "class" and used == len(names) - 1:
                named = self.method_of((found[1], found[2]), names[used])
                if named is not None:
                    calls.add(named)
                    return True
            return False
        # Methods used on an object of a known class that its class only
        # inherits: the bases', by id. Past MAX_INHERITED_CALLS of them the
        # name that went over is one unknown call instead (security review
        # of PR #130: 60 names of 63 bases in each of 1150 methods made 72
        # MB of facts).
        inherited, inheriting = set(), set()

        def inherit(cls, node):
            if (cls, node.attr) in inheriting or len(inherited) > MAX_INHERITED_CALLS \
                    or node.attr in self.class_methods.get(cls, {}):
                return
            inheriting.add((cls, node.attr))
            for base in self.lineage(cls)[0]:
                named = self.method_of(base, node.attr)
                if named is not None:
                    inherited.add(named)
            if len(inherited) > MAX_INHERITED_CALLS:
                unknown_calls.add((node.lineno, short_text(node)))
        # Whether it calls a name some code may have put on the class of an
        # object the source settles (`put_on`).
        put, inner_attrs = False, set()
        # What the classes the body makes run (`constructor_hooks`).
        makes = set()
        # The module-level names it reads that a call nothing settles made
        # (`made_by`), or that no statement binds (`unbound_name`).
        made_unknown = set()
        called = set()
        for stmt in func.body:
            for node in ast.walk(stmt):
                if isinstance(node, ast.Call):
                    called.add(id(node.func))
                if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute):
                    call_of[id(node.func)] = node
                if isinstance(node, ast.Call):
                    callee = node.func
                    if isinstance(callee, ast.Name) and callee.id in local and callee.id not in imports.names:
                        if kind == "class" and callee.id == own:
                            classes.add(f"{owner[0]}:{owner[1]}")
                            makes.update(self.constructor_hooks(owner))
                        elif callee.id not in defined:
                            unknown_calls.add((node.lineno, callee.id))
                    elif not isinstance(callee, (ast.Name, ast.Attribute)):
                        unknown_calls.add((node.lineno, short_text(callee)))
                    elif isinstance(callee, ast.Attribute) and own is not None and own_rooted(callee.value):
                        if isinstance(callee.value, ast.Name):
                            known = self.lineage_methods(owner)
                            if known is None or callee.attr not in known:
                                unknown_calls.add((node.lineno, short_text(callee)))
                        elif loose_kind(callee.value) and callee.attr not in BUILTIN_ATTRS \
                                and callee.attr not in self.firm_methods:
                            # A project method's name is judged as a
                            # method name (unresolved, or at each call
                            # site), and so is a builtin value's.
                            unknown_calls.add((node.lineno, short_text(callee)))
                    for value in self.called_args(scope, node, local, imports):
                        if not known_callable(value):
                            unknown_calls.add((node.lineno, short_text(value)))
                # A method name: none on a builtin value; on an object a
                # field chain settles, that class's; on one nothing settles,
                # unresolved when no builtin value has the name, else
                # deferred to the cases' calls at that place.
                if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Attribute):
                    inner_attrs.add(id(node.value))
                if isinstance(node, ast.Attribute) and not put \
                        and (node.attr in self.loose_names or self.attached_any and self.may_put(node.attr)):
                    held = receiver_kind(node.value) if id(node) in call_of else None
                    owners = [held, *twins.get(id(node.value), ())] if held not in (None, BUILTIN) else []
                    chain = dotted_chain(node.value) if held is None and id(node) not in inner_attrs else None
                    if chain is not None and (chain[0] not in local or chain[0] in imports.names):
                        # `Box.strip(b)`, `key=Box.strip`.
                        owners = self.classes_named(scope, *chain)
                    put = any(self.put_on(cls, node.attr) for cls in owners)
                if isinstance(node, ast.Attribute) \
                        and (node.attr in self.methods_by_name or node.attr in self.attached):
                    held = receiver_kind(node.value)
                    if held != BUILTIN:
                        attrs.add(node.attr)
                        if held is not None:
                            for cls in (held, *twins.get(id(node.value), ())):
                                seeds.add(cls)
                                if id(node.value) not in unsure:
                                    sure.add(cls)
                                inherit(cls, node)
                        if loose_kind(node.value) and not settled(node.value):
                            if node.attr in BUILTIN_ATTRS:
                                call = call_of.get(id(node))
                                end = call if call is not None else node
                                deferred.add((end.end_lineno, end.end_col_offset, node.attr, call is not None))
                            else:
                                far.add(node.attr)
                elif isinstance(node, ast.Attribute) and id(node) in call_of \
                        and (node.attr in self.loose_names or self.attached_any and self.may_put(node.attr)) \
                        and loose_kind(node.value) and not settled(node.value):
                    # A name no class defines, called: one put on a class.
                    call = call_of[id(node)]
                    deferred.add((call.end_lineno, call.end_col_offset, node.attr, True))
                if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef)):
                    nested = True
                elif isinstance(node, (ast.Yield, ast.YieldFrom)):
                    generator = True
                if isinstance(node, ast.AugAssign) and isinstance(node.target, ast.Name) \
                        and node.target.id in param_names and node.target.id not in immutable:
                    mutated.add(node.target.id)
                # A class attribute some code changes (`cls.made` where a
                # class method does `cls.made += 1`): changing state.
                if isinstance(node, ast.Attribute) and node.attr in self.changed_attr_names:
                    found = self.class_attr_of(module, node, me, local, class_scope)
                    if found is not None:
                        # Through an object of no known class: one class's
                        # changed attribute of that name stands for them.
                        name = self.changed_by_attr[found[2]] if found[:2] == UNKNOWN_CLASS \
                            else f"{found[0]}:{found[1]}.{found[2]}"
                        if name in self.changed_class_attrs:
                            reads_state.add(name)
                for target, receiver in self.changes(module, node, local):
                    root = target
                    while isinstance(root, (ast.Attribute, ast.Subscript)):
                        root = root.value
                    if isinstance(root, ast.Name) and root.id in param_names \
                            and (receiver or not isinstance(target, ast.Name)):
                        mutated.add(root.id)
                    elif own is not None and kind != "class" and isinstance(root, ast.Name) \
                            and root.id == own and (receiver or not isinstance(target, ast.Name)):
                        # `self.x = ..`, `self.items.append(..)`.
                        mutates_self = True
                    found = self.changed_through(module, target, receiver, local)
                    if found:
                        writes_state.add(f"{found[0]}:{found[1]}")
                    found = self.class_change(module, target, receiver, me, local, class_scope)
                    if found is not None:
                        # `type(t).n += 1`: named as written, the class
                        # not being known.
                        writes_state.add(f"{module.rel}:{short_text(found[3])}" if found[:2] == UNKNOWN_CLASS
                                         else f"{found[0]}:{found[1]}.{found[2]}")
                if isinstance(node, ast.Call):
                    chain = dotted_chain(node.func, seen)
                    if isinstance(node.func, ast.Attribute):
                        seen.add(id(node.func))
                    if chain is None or (chain[0] in local and chain[0] not in imports.names):
                        continue
                    if chain[0] in imports.loose:
                        unknown_calls.add((node.lineno, short_text(node.func)))
                    for found, used in self.all_ways(scope, *chain):
                        if found is not None and found[0] == "many":
                            made_unknown.add(f"{module.rel}:{short_text(node.func)}")
                            continue
                        if found is None:
                            if not chain[1] and chain[0] in BUILTIN_NAMES:
                                builtins_used.add(chain[0])
                            elif not chain[1]:
                                unknown_calls.add((node.lineno, chain[0]))
                            elif scope.answer(chain[0], ("binding",)) is not None:
                                made_unknown.add(self.unbound_name(scope, *chain, used))
                        elif found[0] == "function" and used == len(chain[1]):
                            calls.add(f"{found[1]}:{found[2]}")
                        elif found[0] == "class":
                            classes.add(f"{found[1]}:{found[2]}")
                            # `Point.parse(..)`: a static or class method.
                            if used < len(chain[1]):
                                named = self.method_of((found[1], found[2]), chain[1][used])
                                if named is not None:
                                    calls.add(named)
                            else:
                                makes.update(self.constructor_hooks((found[1], found[2])))
                        elif found[0] == "external":
                            external.add(found[1])
                        elif found[0] == "state":
                            reads_state.add(f"{found[1]}:{found[2]}")
                            # Calling a module-level name calls what it holds
                            # (`HOOK(k)` with `HOOK = Hook()`): known only as a
                            # project function or builtin (Argus's fourth
                            # review of PR #97).
                            if used == len(chain[1]) and not self.holds_function(found[1], found[2]):
                                unknown_calls.add((node.lineno, short_text(node.func)))
                elif isinstance(node, ast.Attribute) and isinstance(node.ctx, ast.Load):
                    if id(node) in seen:
                        continue
                    chain = dotted_chain(node, seen)
                    if chain is None or (chain[0] in local and chain[0] not in imports.names):
                        continue
                    for found, used in self.all_ways(scope, *chain):
                        if found is not None and found[0] == "many":
                            made_unknown.add(f"{module.rel}:{short_text(node)}")
                            continue
                        if found is None and scope.answer(chain[0], ("binding",)) is not None:
                            made_unknown.add(self.unbound_name(scope, *chain, used))
                        elif found and found[0] == "state":
                            reads_state.add(f"{found[1]}:{found[2]}")
                        elif found and found[0] == "external":
                            external.add(found[1])
                        elif found and found[0] == "class":
                            classes.add(f"{found[1]}:{found[2]}")
                        elif found and found[0] == "function" and used == len(chain[1]):
                            # A project function taken as a value (`key=mod.f`)
                            # is called where it goes.
                            calls.add(f"{found[1]}:{found[2]}")
                elif isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) \
                        and (node.id not in local or node.id in imports.names):
                    imported = scope.answer(node.id, ("binding",)) is not None
                    for found, _ in self.all_ways(scope, node.id, []):
                        if found is not None and found[0] == "many":
                            made_unknown.add(f"{module.rel}:{node.id}")
                            continue
                        if found is None:
                            if node.id in BUILTIN_NAMES and not imported:
                                builtins_used.add(node.id)
                            elif id(node) not in called and not imported:
                                # A name nothing binds, called: an unknown call.
                                made_unknown.add(self.unbound_name(scope, node.id, [], 0))
                            elif id(node) not in called and scope.bindings[node.id][0] == "from":
                                made_unknown.add(self.unbound_name(scope, node.id, [], 0))
                        elif found[0] == "state":
                            reads_state.add(f"{found[1]}:{found[2]}")
                        elif found[0] == "external":
                            external.add(found[1])
                        elif found[0] == "class":
                            classes.add(f"{found[1]}:{found[2]}")
                        elif found[0] == "function":
                            # `map(emit, xs)`, `sorted(xs, key=rank)`.
                            calls.add(f"{found[1]}:{found[2]}")
        # A parameter's default is what the function calls or reads when
        # the caller gives nothing (`out=print`, `out=SINK`, `key=rank`),
        # named in the module's scope: what it names counts as used here.
        for default in [*args.defaults, *(d for d in args.kw_defaults if d is not None)]:
            for node in ast.walk(default):
                if not isinstance(node, (ast.Name, ast.Attribute)) or not isinstance(node.ctx, ast.Load) \
                        or id(node) in seen:
                    continue
                chain = dotted_chain(node, seen)
                if chain is None:
                    continue
                plain = self.bound_names(owner).get(chain[0]) if method else None
                if plain is not None and module.answer(chain[0], OWN_ORDER) is None:
                    # A name of the class body (`SCALE = 3`, then `def
                    # grow(self, by=SCALE)`): a constant, one of its
                    # methods, or not known.
                    named = self.method_of(owner, chain[0])
                    if not chain[1] and chain[0] in BUILTIN_NAMES:
                        # The builtin where the member comes after this
                        # `def`, or in a lambda (`out=print`, then `def
                        # print(self)`).
                        builtins_used.add(chain[0])
                    if named is not None:
                        calls.add(named)
                    elif not plain:
                        made_unknown.add(f"{module.rel}:{owner[1]}.{chain[0]}")
                    continue
                for found, used in self.all_ways(module, *chain):
                    if found is not None and found[0] == "many":
                        made_unknown.add(f"{module.rel}:{short_text(node)}")
                        continue
                    if found is None:
                        if not chain[1] and chain[0] in BUILTIN_NAMES:
                            builtins_used.add(chain[0])
                        else:
                            made_unknown.add(self.unbound_name(module, *chain, used))
                    elif found[0] == "state":
                        reads_state.add(f"{found[1]}:{found[2]}")
                    elif found[0] == "external":
                        external.add(found[1])
                    elif found[0] == "class":
                        classes.add(f"{found[1]}:{found[2]}")
                    elif found[0] == "function" and used == len(chain[1]):
                        calls.add(f"{found[1]}:{found[2]}")
        # A module-level name a call made: reading it uses what made it
        # (`LOG.warning(..)` on `LOG = logging.getLogger(..)` is logging's).
        made_unknown.discard(None)
        for state in reads_state:
            rel, name = state.split(":", 1)
            if "." in name:
                continue
            made_external, made_builtins, made_calls, unknown = self.made_by(rel, name)
            external |= made_external
            builtins_used |= made_builtins
            calls |= made_calls
            if unknown:
                made_unknown.add(state)
        found, unresolved = self.method_calls(seeds, sure, attrs, far)
        unresolved = unresolved or put
        calls |= found
        if len(inherited) <= MAX_INHERITED_CALLS:
            calls |= inherited
        # A method of a class that holds more than fields and methods, or
        # code run when its object is touched (`class_values`), names that
        # class.
        class_values = f"{owner[0]}:{owner[1]}" if method and self.class_values(owner)[1] else None
        return {
            "id": f"{module.rel}:{qualname}",
            "file": module.rel,
            "name": func.name,
            "qualname": qualname,
            "line": func.lineno,
            "code_line": code_line,
            "end_line": func.end_lineno,
            "lines": func.end_lineno - code_line + 1,
            "decorators": [source_text(d) for d in func.decorator_list],
            "params": params,
            "method": method,
            "is_async": isinstance(func, ast.AsyncFunctionDef),
            "generator": generator,
            "nested": nested,
            "one_line": bool(func.body) and func.body[0].lineno == func.lineno,
            "loop_depth": loop_depth(func.body),
            "calls": sorted(calls),
            "classes": sorted(classes),
            "external": sorted(external),
            "builtins": sorted(builtins_used),
            "reads_state": sorted(reads_state),
            # Those of `reads_state` and `classes` whose value has a string
            # no Rust `String` holds (`names_with_surrogates`).
            "surrogates": sorted((reads_state | classes) & self.surrogate_names),
            "writes_state": sorted(writes_state),
            "mutated_params": sorted(mutated),
            "return_shapes": return_shapes(func),
            # A method: its class's id, `method`, `static`, `class`,
            # `property` or `setter`, a name Python mangles (`__x`), and
            # whether it changes its own object.
            "owner": f"{owner[0]}:{owner[1]}" if method else None,
            "method_kind": kind,
            "mangled": method and func.name.startswith("__") and not func.name.endswith("__"),
            "mutates_self": mutates_self,
            "methods_unresolved": unresolved,
            # [end line, end column, name, a call]: see `deferred` above.
            "deferred": [list(d) for d in sorted(deferred)],
            # [line, callee text]: calls of what no static fact settles.
            "unknown_calls": [list(c) for c in sorted(unknown_calls)],
            # The hooks making those classes runs (`constructor_hooks`).
            "makes": sorted(makes),
            # The module-level names it reads that a call nothing settles
            # made (`made_by`).
            "made_unknown": sorted(made_unknown),
            # Its class's id when `class_values_table` has it, else None.
            "class_values": class_values,
        }


def inner_names(value):
    """The names in expression `value` that a comprehension or a lambda
    around them binds, by id, as "item" or "param" (a lambda's parameter).
    The rest are the module's: a comprehension's first iterable and a
    lambda's defaults are read outside it, and `:=` binds the module's name
    unless it is in a lambda. Each node is read once: a name's binders are
    kept as a stack while the walk is inside them."""
    out, bound = {}, {}
    stack = [value]
    while stack:
        node = stack.pop()
        if isinstance(node, tuple):
            enter, names, kind = node
            for name in names:
                if enter:
                    bound.setdefault(name, []).append(kind)
                else:
                    bound[name].pop()
        elif isinstance(node, ast.Name):
            if bound.get(node.id):
                out[id(node)] = bound[node.id][-1]
        elif isinstance(node, ast.Lambda):
            params = {a.arg for a in all_args(node.args)}
            own = lambda_stores(node) - params
            stack += [(False, params, "param"), (False, own, "item"), node.body, (True, own, "item"), (True, params, "param")]
            stack += [d for d in node.args.defaults + node.args.kw_defaults if d is not None]
        elif isinstance(node, (ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)):
            names = {n for g in node.generators for n in stored_names(g.target)}
            stack.append((False, names, "item"))
            stack += [n for n in ast.iter_child_nodes(node) if not isinstance(n, ast.comprehension)]
            for i, made in enumerate(node.generators):
                stack += [made.target, *made.ifs] + ([made.iter] if i else [])
            stack += [(True, names, "item"), node.generators[0].iter]
        else:
            stack.extend(ast.iter_child_nodes(node))
    return out


def lambda_stores(node):
    """The names `:=` binds in the body of lambda `node`, but not in a
    lambda inside it."""
    out, stack = set(), [node.body]
    while stack:
        inner = stack.pop()
        if isinstance(inner, ast.NamedExpr):
            out.update(stored_names(inner.target))
        stack.extend(n for n in ast.iter_child_nodes(inner) if not isinstance(n, ast.Lambda))
    return out


def name_parts(node):
    """The constant start and end of the string an expression puts together
    (`f"on_{n}"`, `"visit_" + n`, `n + "_all"`, `"is_%s" % n`), both empty
    for one another call or a slice makes; None for an expression that
    gives a string made elsewhere (`n`, `f.__name__`, `NAMES[0]`)."""
    def text(n):
        return n.value if isinstance(n, ast.Constant) and type(n.value) is str else ""
    if isinstance(node, ast.JoinedStr):
        return (text(node.values[0]), text(node.values[-1])) if node.values else ("", "")
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Mod):
        return text(node.left).split("%")[0], ""
    if isinstance(node, ast.BinOp):
        left = node.left
        while isinstance(left, ast.BinOp):
            left = left.left
        return text(left), text(node.right)
    if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and node.func.attr == "format":
        return text(node.func.value).split("{")[0], ""
    if isinstance(node, ast.Subscript) and isinstance(node.value, ast.Call):
        # An item of what a call made is that call's.
        node = node.value
    if isinstance(node, (ast.Call, ast.IfExp, ast.BoolOp)) or isinstance(node, ast.Subscript) and isinstance(node.slice, ast.Slice):
        return "", ""
    return None


def made_names(code):
    """Each name `code` binds with the expression it gets: an assignment's
    value (`n = n.lower()`, `n += "_all"`), and what a loop takes from a
    comprehension (`for n in [x.lower() for x in names]`) or a `map`, the
    call itself then. A loop over anything else is left out: what it takes
    is made elsewhere."""
    for node in ast.walk(code):
        if isinstance(node, (ast.Assign, ast.AnnAssign, ast.NamedExpr)):
            pairs = [(t, node.value) for t in (node.targets if isinstance(node, ast.Assign) else [node.target])]
        elif isinstance(node, ast.AugAssign):
            pairs = [(node.target, ast.BinOp(node.target, node.op, node.value))]
        elif isinstance(node, (ast.For, ast.AsyncFor, ast.comprehension)):
            made = node.iter
            cut = next((c for c in ast.walk(made) if split_call(c)), None)
            if cut is not None:
                # `for n in sorted(NAMES.split())`.
                yield from ((n, cut) for n in stored_names(node.target))
            if isinstance(made, ast.Call) and isinstance(made.func, ast.Name) and made.func.id == "map":
                yield from ((n, made) for n in stored_names(node.target))
            pairs = [(node.target, getattr(made, "elt", getattr(made, "key", None)))]
        else:
            continue
        for target, value in pairs:
            whole = value if isinstance(value, ast.Call) else None
            yield from ((n.id, v or whole) for n, v in assigned_pairs(target, value) if v or whole)


def split_call(node):
    """Whether `node` cuts a string at spaces or lines, or at constant text
    no name has (`NAMES.split()`, `NAMES.split(":")`)."""
    return isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and not node.keywords \
        and node.func.attr in ("split", "rsplit", "splitlines", "partition", "rpartition") \
        and all(isinstance(a, ast.Constant) and not (type(a.value) is str and any(c == "_" or c.isalnum() for c in a.value))
                for a in node.args)


def object_key(node):
    """What tells the object `node` from another: its shape, up to
    MAX_KEY_NODES nodes. A larger one is like no other."""
    size = sum(1 for _ in itertools.islice(ast.walk(node), MAX_KEY_NODES + 1))
    return ast.dump(node) if size <= MAX_KEY_NODES else id(node)


def listed_objects(code):
    """The objects whose attributes' names `code` lists: `dir(x)`,
    `vars(x)`, `x.__dict__`, `inspect.getmembers(x)`."""
    for node in ast.walk(code):
        if isinstance(node, ast.Attribute) and node.attr == "__dict__":
            yield node.value
        elif isinstance(node, ast.Call) and node.args \
                and (node.func.attr if isinstance(node.func, ast.Attribute) else getattr(node.func, "id", None)) \
                in ("dir", "vars", "getmembers"):
            yield node.args[0]


def unvalued(node):
    """The ids of the children of `node` that name a class without handing
    it on: what a call calls, the bases of a class, annotations, the class
    asked about by `isinstance`, compared, caught, raised or matched."""
    if isinstance(node, ast.Call):
        name = node.func.id if isinstance(node.func, ast.Name) else None
        out = [node.func] if dotted_chain(node.func) is not None \
            and getattr(node.func, "attr", None) != "__subclasses__" else []
        out += node.args[1:] if name in ("isinstance", "issubclass") else node.args if name == "super" else []
    elif isinstance(node, ast.ClassDef):
        out = node.bases
    elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
        out = [node.returns]
    elif isinstance(node, (ast.arg, ast.AnnAssign)):
        out = [node.annotation]
    elif isinstance(node, ast.Compare):
        out = [n for n in [node.left, *node.comparators] if dotted_chain(n) is not None]
    elif isinstance(node, ast.ExceptHandler):
        out = [node.type]
    elif isinstance(node, ast.Raise):
        out = [n for n in (node.exc, node.cause) if n is not None and dotted_chain(n) is not None]
    elif isinstance(node, ast.MatchClass):
        out = [node.cls]
    else:
        out = []
    return {id(n) for n in out}


def local_definitions(func):
    """The names `func`'s body binds to code read as its own: a nested
    `def` or `class`, and a local bound only to lambdas (`f = lambda x:
    ..`). Calling one runs code whose effects are already this function's
    (the body walk reads nested code). Also the body's import statements
    and, by local, the names of CALLING_ARGS its assignments give it (`im =
    map`, `im = six.moves.map`, `im, n = map, 1`), and the locals it binds
    to what is neither a name, a constant nor a lambda (`im = choose()`,
    `for im in ..`), for `ImportScope`: one walk for all."""
    defined = set()
    held, loose, paired = {}, set(), set()

    def bind(target, value):
        for leaf, given in assigned_pairs(target, value):
            paired.add(id(leaf))
            name = getattr(given, "attr", getattr(given, "id", None))
            if name in CALLING_ARGS:
                held.setdefault(leaf.id, set()).add(name)
            elif not isinstance(given, (ast.Name, ast.Attribute, ast.Constant, ast.Lambda)):
                loose.add(leaf.id)
    # The name nodes a lambda assignment binds; any other binding of a
    # name (an assignment of something else, a loop, `with`, `:=`, an
    # import, an `except` name) may hold anything when called.
    lambda_targets = set()
    other = set()
    imports = []
    for stmt in func.body:
        for node in ast.walk(stmt):
            if isinstance(node, ast.Assign):
                for target in node.targets:
                    bind(target, node.value)
            elif isinstance(node, (ast.AnnAssign, ast.NamedExpr)):
                if node.value is not None:
                    bind(node.target, node.value)
                elif isinstance(node.target, ast.Name):
                    paired.add(id(node.target))
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                defined.add(node.name)
            elif isinstance(node, ast.Assign) and isinstance(node.value, ast.Lambda) \
                    and all(isinstance(t, ast.Name) for t in node.targets):
                for target in node.targets:
                    defined.add(target.id)
                    lambda_targets.add(id(target))
            elif isinstance(node, ast.Name) and isinstance(node.ctx, (ast.Store, ast.Del)) \
                    and id(node) not in lambda_targets:
                other.add(node.id)
                if id(node) not in paired and isinstance(node.ctx, ast.Store):
                    loose.add(node.id)
            elif isinstance(node, (ast.Import, ast.ImportFrom)):
                other.update((a.asname or a.name).split(".")[0] for a in node.names)
                imports.append(node)
            elif isinstance(node, ast.ExceptHandler) and node.name:
                other.add(node.name)
    return defined - other, imports, held, loose


def assigned_pairs(target, value):
    """The name nodes an assignment of `value` to `target` binds, each with
    the expression it gets (`a, b = map, zip`); with None where the two
    sides do not pair (`a, b = pair()`)."""
    if isinstance(target, ast.Name):
        yield target, value
    elif isinstance(target, (ast.Tuple, ast.List)):
        sides = value.elts if isinstance(value, (ast.Tuple, ast.List)) else []
        if len(sides) != len(target.elts) or any(isinstance(n, ast.Starred) for n in target.elts + sides):
            sides = [None] * len(target.elts)
        for t, v in zip(target.elts, sides):
            yield from assigned_pairs(t, v)
    elif isinstance(target, ast.Starred):
        yield from assigned_pairs(target.value, None)


def type_params(node):
    """The names `def f[T](..)` or `class C[T]` binds."""
    return {p.name for p in getattr(node, "type_params", ())}


def scope_names(func):
    """The names `func` declares `global`/`nonlocal`, and every other name
    bound inside it (parameters, assignments, imports, nested definitions,
    comprehension and handler names): local, so never module state."""
    declared = set()
    local = {a.arg for a in all_args(func.args)} | type_params(func)
    for stmt in func.body:
        for node in ast.walk(stmt):
            if isinstance(node, (ast.Global, ast.Nonlocal)):
                declared.update(node.names)
    for stmt in func.body:
        for node in ast.walk(stmt):
            if isinstance(node, ast.Name) and isinstance(node.ctx, (ast.Store, ast.Del)):
                if node.id not in declared:
                    local.add(node.id)
            elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                local.add(node.name)
                local |= type_params(node)
            elif isinstance(node, (ast.Import, ast.ImportFrom)):
                for alias in node.names:
                    local.add((alias.asname or alias.name).split(".")[0])
            elif isinstance(node, ast.arg):
                local.add(node.arg)
            elif isinstance(node, ast.ExceptHandler) and node.name:
                local.add(node.name)
            elif isinstance(node, (ast.MatchAs, ast.MatchStar)) and node.name:
                local.add(node.name)
            elif isinstance(node, ast.MatchMapping) and node.rest:
                local.add(node.rest)
    return declared, local


def main(argv):
    if len(argv) != 2:
        print("usage: partial_facts.py <src>", file=sys.stderr)
        return 2
    project = Project(os.path.realpath(argv[1]))
    project.read()
    # The trees live until the end: keep the cyclic collector from scanning
    # them again on every later collection, which grows faster than the
    # program (a third of the time at 8000 functions).
    gc.freeze()
    facts = Facts(project)
    facts.collect_changes()
    functions = facts.functions()
    changed = {f"{rel}:{name}" for rel, name in facts.changed_state}
    for function in functions:
        function["reads_changing_state"] = sorted(s for s in function["reads_state"] if s in changed)
    out = {
        "python": ".".join(str(p) for p in sys.version_info[:3]),
        "modules": sorted(project.files),
        "attached_methods": sorted(set(facts.attached) | facts.loose_names
                                   | ({d[2] for f in functions for d in f["deferred"] if facts.may_put(d[2])}
                                      if facts.attached_any else set())),
        # Per module, the first line that runs code at import (suggest
        # leaves out the functions of an entry script with one: the
        # function comparison imports the script).
        "runs_at_import": {rel: line for rel, tree in sorted(project.files.items())
                           if (line := facts.runs_at_import(facts.modules[rel], tree.body)) is not None},
        "functions": functions,
        "class_values": facts.class_values_table(),
        "classes": facts.classes(),
        "errors": project.errors,
    }
    sys.stdout.write(json_text(out) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
