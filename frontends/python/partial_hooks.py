"""rustport's runtime hooks for `suggest` and `compare --partial`
(docs/partial.md).

    python3 [options] partial_hooks.py <mode> <src> <record> <ids> <script> [args...]

Runs <script> as `__main__` the way `python3 [options] <script> [args...]`
would (`sys.argv` is `[<script>, args...]`, `sys.path[0]` is the script's
folder, the working folder stays) and, at exit, writes a JSON record to
<record>, a file name in the starting working folder:

- `profile`: cProfile's numbers for every function defined under <src>
  (calls, own seconds, seconds with what it calls), keyed by file and first
  line, and the run's wall time.
- `ints`: the functions under <src> that were given or returned an `int`
  outside i64 (inside lists, tuples, dicts and sets too), the
  parameters whose argument a call changed in place (`mutated`, on each
  function's first MAX_CALLS calls), and the distinct combinations of
  argument types (`types`: one shape per parameter, `"int"`,
  `["list", ["float"]]`, ...) with how many calls the function had and
  how many of them were written (all, unless one could not be), the same
  for what the calls returned (`returns`, one shape per call), the
  functions that returned an object their arguments reach and the caller
  could change (`aliased`: a list, dict, set or record that is not
  frozen, on each function's first MAX_CALLS calls), and the calls
  between project functions the run made (`edges`: [caller, callee] keys;
  a nested function or lambda counts as the function around it).
- `capture`: for the functions <ids> names (`file.py:qualname`, comma
  separated), the arguments of each call and its result or exception, as
  typed values (`["int", "12"]`, `["str", "a"]`, `["list", [...]]`; a
  record, a dataclass or NamedTuple instance whose state is its fields,
  as `["object", "geom.Point", [["x", ...], ...]]` and a record class as
  `["class", "geom.Point"]`; an exception as its class, `str()` and
  `args`), and the parameters whose argument the call changed (`mutated`;
  a method's `self` too), at most MAX_CALLS calls per function.
- `run`: the program as it is, with places the linking code of a partial
  conversion counts the calls that went back to the original Python
  function, by reason (`sys._rustport_fallbacks`), and the calls it
  judged a failure of the Rust core, by kind (`sys._rustport_core_failed`).

A call changed an argument when the argument object, written again when
the call ends, differs from what it was when the call began.

The record stays in the case's work folder; rustport reads it and leaves it
out of what the case is compared on.
"""

import atexit
import json
import os
import re
import runpy
import sys
import time
import types
# Already loaded at startup (the import system uses it): no cost of its own.
from _thread import get_ident

MAX_CALLS = 64
MAX_ITEMS = 100_000
# `ints` walks every call's values (wide ints) and checks the arguments of
# each function's first MAX_CALLS calls: a run passing one list of n items
# to n functions is n * n values. Past this many values in one run it
# stops and says so (`stopped`); compare's capture still checks the chosen
# functions.
MAX_CHECKED_VALUES = 4_000_000
# `ints` keeps at most this many distinct calls between project functions
# (`edges`); past it the run says it stopped.
MAX_EDGES = 200_000
# Call sites of project code an `ints` run writes, at most (then it is
# `stopped`, and sites past it count as not reached).
MAX_SITES = 200_000
MAX_DEPTH = 32
I64_MIN = -(1 << 63)
I64_MAX = (1 << 63) - 1
# A call's argument shapes written longer than this are "unknown" (taken
# as crossing: suggest leaves a function out only on what it saw).
MAX_SHAPE_CHARS = 4000
SCALAR_SHAPES = {bool: "bool", int: "int", float: "float", str: "str", bytes: "bytes"}
# The containers `reaches` walks (records too).
WALKED_KINDS = frozenset({list, tuple, set, frozenset, dict})
NONE_TYPE = type(None)
MANY_SHAPES = {list: "list", tuple: "tuple*", set: "set", frozenset: "frozenset"}


# A surrogate code point (`"\ud800"`): a Python str may hold one, no Rust
# `String` and no JSON text does (issue #135, as in extract.py).
SURROGATE = re.compile("[\ud800-\udfff]")


class Unencodable(Exception):
    pass


# The entry script's module name as the function comparison imports it
# (`main` for `main.py`): the script runs as `__main__` here, so a class
# it defines is named after it, not `__main__` (Momus's second review of
# PR #84).
MAIN_MODULE = None


def module_of(rel):
    """`a/b.py` is `a.b`, `a/__init__.py` is `a`."""
    parts = rel[:-3].split("/")
    if parts[-1] == "__init__":
        parts = parts[:-1]
    return ".".join(parts)


def type_name(kind):
    """`module.Qualname` of a class, the entry script's module by its name."""
    module = kind.__module__
    if module == "__main__" and MAIN_MODULE:
        module = MAIN_MODULE
    return f"{module}.{kind.__qualname__}"


# The field names of each record class seen, by the class's id (the class
# is kept beside them, so the id is not reused): no hash of a class, which
# a metaclass could define.
RECORD_FIELDS = {}
# The types encode writes as themselves, by id (`in` on classes would call
# a metaclass's `__eq__`).
BUILTIN_KINDS = frozenset(id(k) for k in (bool, int, float, str, bytes, list, tuple, set,
                                          frozenset, dict))
MEMBER_DESCRIPTOR = types.MemberDescriptorType
METHOD_TYPE = types.MethodType
FUNCTION_TYPE = types.FunctionType


def record_fields(kind):
    """The field names of a class whose instances can be their fields
    alone: a dataclass with no base but `object` or a NamedTuple (a tuple
    class with its own `_fields`), of the plain metaclass; else None. Read
    without running the program's code."""
    found = RECORD_FIELDS.get(id(kind))
    if found is not None:
        return found[1]
    fields = None
    if type(kind) is type:
        own = kind.__dict__
        if type(own.get("__dataclass_fields__")) is dict and kind.__mro__ == (kind, object):
            fields = dataclass_fields(own["__dataclass_fields__"])
        elif kind.__bases__ == (tuple,) and type(own.get("_fields")) is tuple \
                and all(type(name) is str for name in own["_fields"]):
            fields = own["_fields"]
    RECORD_FIELDS[id(kind)] = (kind, fields)
    return fields


def dataclass_fields(table):
    """The names of a dataclass's fields, as `dataclasses.fields` gives
    them, from its `__dataclass_fields__` (the class's own `Field`s; a
    `ClassVar` or `InitVar` is not a field); None when one is not a
    `dataclasses.Field`. Read without importing `dataclasses`, which the
    program may not (issue #92: importing it here cost every run about
    13 ms)."""
    names = []
    for name, field in table.items():
        kind = type(field)
        if kind.__name__ != "Field" or kind.__module__ != "dataclasses" or type(name) is not str:
            return None
        try:
            marker = object.__getattribute__(field, "_field_type")
            if object.__getattribute__(field, "name") != name:
                return None
            if type(marker).__name__ != "_FIELD_BASE":
                return None
            if object.__getattribute__(marker, "name") == "_FIELD":
                names.append(name)
        except AttributeError:
            return None
    return tuple(names)


def scalars_only(value):
    """Whether `value` is a tuple, a NamedTuple or a frozen dataclass whose
    items or fields are all scalars (`SCALAR_SHAPES`) or None, and so
    holds no object anyone could change: at most MAX_ITEMS items, one
    level."""
    kind = type(value)
    if kind is tuple:
        if tuple.__len__(value) > MAX_ITEMS:
            return False
        items = tuple.__iter__(value)
    else:
        if record_fields(kind) is None or not frozen_record(kind):
            return False
        pairs = record_items(value, kind)
        if pairs is None or len(pairs) > MAX_ITEMS:
            return False
        items = (item for _, item in pairs)
    return all(item is None or type(item) in SCALAR_SHAPES for item in items)


def record_items(value, kind):
    """A record's fields and values, in order, when the instance's state is
    exactly its fields (nothing more in its `__dict__`, no field unset);
    else None. Read through C code only (`tuple.__getitem__`, the slot
    descriptors, the instance dict)."""
    fields = record_fields(kind)
    if fields is None:
        return None
    if kind.__bases__ == (tuple,):
        if tuple.__len__(value) != len(fields):
            return None
        return [(name, tuple.__getitem__(value, i)) for i, name in enumerate(fields)]
    state = {}
    slots = kind.__dict__.get("__slots__", ())
    for name in (slots,) if type(slots) is str else slots:
        slot = kind.__dict__.get(name)
        if type(slot) is not MEMBER_DESCRIPTOR:
            continue
        try:
            state[name] = slot.__get__(value, kind)
        except AttributeError:
            pass
    try:
        own = object.__getattribute__(value, "__dict__")
    except AttributeError:
        own = {}
    if type(own) is not dict:
        return None
    for name, item in own.items():
        if name in state:
            return None
        state[name] = item
    if len(state) != len(fields) or any(name not in state for name in fields):
        return None
    return [(name, state[name]) for name in fields]


def encode(value, budget, depth=0, lenient=False):
    """`value` as a typed JSON value: a record instance (a dataclass or
    NamedTuple whose state is its fields) as `["object", "module.Class",
    [[field, value], ...]]`, a record class itself as `["class",
    "module.Class"]`; raises Unencodable for any other type (`lenient`:
    writes `["other", "module.Class"]` for it, as partial_calls.py does), a
    deeper nesting or more items than `budget` allows."""
    budget[0] -= 1
    if budget[0] < 0 or depth > MAX_DEPTH:
        raise Unencodable("too large")
    kind = type(value)
    if value is not None and id(kind) not in BUILTIN_KINDS:
        items = record_items(value, kind)
        if items is not None:
            return ["object", type_name(kind),
                    [[name, encode(item, budget, depth + 1, lenient)] for name, item in items]]
        if kind is type and record_fields(value) is not None:
            return ["class", type_name(value)]
        if lenient:
            return ["other", type_name(kind)]
    if value is None:
        return ["none"]
    if kind is bool:
        return ["bool", value]
    if kind is int:
        return ["int", str(value)]
    if kind is float:
        return ["float", repr(value)]
    if kind is str:
        return ["str", value]
    if kind is bytes:
        return ["bytes", value.hex()]
    if kind in (list, tuple, set, frozenset):
        return [kind.__name__, [encode(v, budget, depth + 1, lenient) for v in value]]
    if kind is dict:
        return ["dict", [[encode(k, budget, depth + 1, lenient), encode(v, budget, depth + 1, lenient)]
                         for k, v in value.items()]]
    raise Unencodable(f"{kind.__module__}.{kind.__qualname__}")


def recorded(value, lenient=False):
    """`value` encoded for the record, which Rust reads. Raises Unencodable
    also for a string with a surrogate anywhere in it (issue #135): written
    as it is, it made the whole record of the case unreadable, and the core
    cannot take the value anyway."""
    encoded = encode(value, [MAX_ITEMS], lenient=lenient)
    if SURROGATE.search(json.dumps(encoded, ensure_ascii=False)):
        raise Unencodable("string with an unpaired surrogate")
    return encoded


def raised(exception):
    """An exception as the function comparison compares it: its class
    (module and qualified name), `str()` and `args` (None when they cannot
    be written). Raises Unencodable for a `str()` with a surrogate."""
    kind = type(exception)
    try:
        args = recorded(exception.args, lenient=True)
    except Unencodable:
        args = None
    message = str(exception)
    if SURROGATE.search(message):
        raise Unencodable("exception text with an unpaired surrogate")
    return [type_name(kind), message, args]


def canonical(value):
    """An encoded value with its sets in a fixed order (their order is not
    part of the value)."""
    kind = value[0]
    if kind in ("list", "tuple"):
        return [kind, [canonical(v) for v in value[1]]]
    if kind in ("set", "frozenset"):
        return [kind, sorted((canonical(v) for v in value[1]), key=json.dumps)]
    if kind == "dict":
        return ["dict", [[canonical(k), canonical(v)] for k, v in value[1]]]
    if kind == "object":
        return ["object", value[1], [[name, canonical(v)] for name, v in value[2]]]
    return value


def snapshot(value, budget=None):
    """`value` as it is now, to compare with when the call ends; None when
    it cannot be written or `budget` (a one-item list of values left) runs
    out (it is then not checked)."""
    try:
        return canonical(encode(value, budget if budget is not None else [MAX_ITEMS]))
    except Unencodable:
        return None


def changed(names, values, before):
    """The parameters whose argument object is not what it was when the
    call began (`before`: their snapshots): the function changed the
    caller's object in place (Hermes-Jun's review round 2 of PR #84; the
    arguments are the objects passed in, not the locals, which the body
    may rebind)."""
    out = []
    for name, value, was in zip(names, values, before):
        if was is not None and snapshot(value) != was:
            out.append(name)
    return out


def shape(value, budget, depth=0):
    """The type of `value` as the bind crate converts it (exact types; a
    container by the distinct shapes of its items, a tuple of up to six
    items by each); `src/partial/bind_py.rs` `accepts` reads it. Raises
    Unencodable past `budget` or MAX_DEPTH."""
    budget[0] -= 1
    if budget[0] < 0 or depth > MAX_DEPTH:
        raise Unencodable("too large")
    if value is None:
        return "none"
    kind = type(value)
    name = SCALAR_SHAPES.get(kind)
    if name is not None:
        return name
    if kind is tuple and len(value) <= 6:
        return ["tuple", [shape(v, budget, depth + 1) for v in value]]
    name = MANY_SHAPES.get(kind)
    if name is not None:
        return [name, distinct(shape(v, budget, depth + 1) for v in value)]
    if kind is dict:
        return ["dict", distinct(shape(k, budget, depth + 1) for k in value),
                distinct(shape(v, budget, depth + 1) for v in value.values())]
    # A record instance by each field's shape; a record class itself.
    items = record_items(value, kind)
    if items is not None:
        return ["object", type_name(kind), [[name, shape(item, budget, depth + 1)]
                                            for name, item in items]]
    if kind is type and record_fields(value) is not None:
        return ["class", type_name(value)]
    return ["other", type_name(kind)]


def distinct(shapes):
    """The distinct shapes, in a fixed order."""
    found = {}
    for s in shapes:
        found.setdefault(json.dumps(s), s)
    return [found[text] for text in sorted(found)]


def has_wide_int(value, budget, depth=0):
    """Whether `value` holds an `int` (not a bool) outside i64."""
    budget[0] -= 1
    if budget[0] < 0 or depth > MAX_DEPTH:
        return False
    kind = type(value)
    if kind is int:
        return value < I64_MIN or value > I64_MAX
    if kind in (list, tuple, set, frozenset):
        return any(has_wide_int(v, budget, depth + 1) for v in value)
    if kind is dict:
        return any(has_wide_int(k, budget, depth + 1) or has_wide_int(v, budget, depth + 1)
                   for k, v in value.items())
    if value is not None and id(kind) not in BUILTIN_KINDS:
        items = record_items(value, kind)
        if items is not None:
            return any(has_wide_int(item, budget, depth + 1) for _, item in items)
    return False


def frozen_record(kind):
    """Whether instances of a record class cannot change: a NamedTuple, or
    a dataclass made with `frozen=True`."""
    if kind.__bases__ == (tuple,):
        return True
    params = kind.__dict__.get("__dataclass_params__")
    try:
        return object.__getattribute__(params, "frozen") is True
    except AttributeError:
        return False


def reaches(value, found, budget, depth=0):
    """Whether `value` is or holds (in lists, tuples, sets, dicts and
    records) one of the objects of `found` (id -> object, compared by
    identity). Raises Unencodable past `budget` or MAX_DEPTH."""
    budget[0] -= 1
    if budget[0] < 0 or depth > MAX_DEPTH:
        raise Unencodable("too large")
    if found.get(id(value)) is value:
        return True
    kind = type(value)
    if value is None or kind in SCALAR_SHAPES:
        return False
    if kind in (list, tuple, set, frozenset):
        for item in value:
            if reaches(item, found, budget, depth + 1):
                return True
        return False
    if kind is dict:
        for k, v in value.items():
            if reaches(k, found, budget, depth + 1) or reaches(v, found, budget, depth + 1):
                return True
        return False
    items = record_items(value, kind)
    if items is not None:
        for _, item in items:
            if reaches(item, found, budget, depth + 1):
                return True
    return False


def mutable_parts(value, budget, found, depth=0):
    """Adds the objects reachable from `value` that the caller could
    change and the bind crate would hand back as new ones (lists, dicts,
    sets, records that are not frozen) to `found`, by id. Raises
    Unencodable past `budget` or MAX_DEPTH."""
    budget[0] -= 1
    if budget[0] < 0 or depth > MAX_DEPTH:
        raise Unencodable("too large")
    kind = type(value)
    if value is None or kind in SCALAR_SHAPES:
        return
    if kind in (list, set, dict):
        found[id(value)] = value
    if kind in (list, tuple, set, frozenset):
        for item in value:
            mutable_parts(item, budget, found, depth + 1)
        return
    if kind is dict:
        for k, v in value.items():
            mutable_parts(k, budget, found, depth + 1)
            mutable_parts(v, budget, found, depth + 1)
        return
    items = record_items(value, kind)
    if items is not None:
        if not frozen_record(kind):
            found[id(value)] = value
        for _, item in items:
            mutable_parts(item, budget, found, depth + 1)


class Project:
    def __init__(self, src):
        self.src = src
        self.rels = {}

    def rel(self, code):
        """The file of project code relative to <src>, else None."""
        found = self.rels.get(code.co_filename, False)
        if found is not False:
            return found
        path = os.path.realpath(code.co_filename) if code.co_filename else ""
        if path.startswith(self.src + os.sep) and path.endswith(".py"):
            found = os.path.relpath(path, self.src).replace(os.sep, "/")
        else:
            found = None
        self.rels[code.co_filename] = found
        return found


def parameter_names(code):
    return code.co_varnames[: code.co_argcount + code.co_kwonlyargcount]


def arguments(code, frame):
    local = frame.f_locals
    return [local.get(name) for name in parameter_names(code)]


def write(path, data):
    """`data` as JSON, any surrogate left in it (the name of a file that is
    not UTF-8) written out as the text `\\ud800`."""
    text = json.dumps(data, sort_keys=True, ensure_ascii=False)
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(SURROGATE.sub(lambda m: f"\\\\u{ord(m[0]):04x}", text))


def profile_mode(project, record_path, run):
    import cProfile

    profiler = cProfile.Profile()
    started = time.perf_counter()

    def finish():
        profiler.disable()
        wall = time.perf_counter() - started
        profiler.create_stats()
        functions = []
        for (filename, line, name), (_, calls, own, total, _) in profiler.stats.items():
            path = os.path.realpath(filename) if filename and not filename.startswith("<") else ""
            if not (path.startswith(project.src + os.sep) and path.endswith(".py")):
                continue
            rel = os.path.relpath(path, project.src).replace(os.sep, "/")
            functions.append({"file": rel, "line": line, "name": name,
                              "calls": calls, "own": own, "total": total})
        functions.sort(key=lambda f: (f["file"], f["line"], f["name"]))
        write(record_path, {"python": python_version(), "wall": wall, "functions": functions})

    atexit.register(finish)
    profiler.enable()
    run()


def monitored(project, record_path, selected, mode):
    monitoring = sys.monitoring
    tool = monitoring.PROFILER_ID
    monitoring.use_tool_id(tool, "rustport-partial")
    events = monitoring.events
    keys = {}
    wide = set()
    calls = {}
    pending = {}
    # `ints`: per function, the parameters whose argument some call changed
    # in place, checked on its first MAX_CALLS calls; the open checks by
    # frame (a generator's frame stays open across other calls).
    mutated = {}
    checked = {}
    open_checks = {}
    # `ints`: per function, [calls, calls whose argument types were
    # written, distinct combinations by text, top-level types of the
    # all-scalar calls written], see `write_types`; the types have their own
    # MAX_CHECKED_VALUES.
    types = {}
    types_left = [MAX_CHECKED_VALUES]
    left = [MAX_CHECKED_VALUES]
    stopped = [False]
    # `ints`: the calls between project functions the run made, (caller,
    # callee) by key (Momus's review of PR #90, issue #92: a method called
    # through a field's field, a local record or an unannotated argument is
    # in no static fact). `actives` holds per thread the open project
    # functions, innermost last, as (key, frame id): threads take turns,
    # and one list made calls across them and dropped another thread's
    # open functions (Momus's review of PR #95, issue #96). A nested
    # function or lambda is not one (what it calls counts for the function
    # around it, as the static facts count it), and a module's code is a
    # barrier (None): its calls at import are no function's.
    edges = set()
    actives = {}
    # `ints`: the functions that returned an object their arguments reach
    # and the caller could change (`aliased`, checked on each function's
    # first MAX_CALLS calls; Argus's review of PR #90, issue #92: the core
    # hands back a new one, so `bag.view().append(3)` no longer changes
    # `bag`), and those a check could not finish for (`alias_unchecked`:
    # too large, past the run's limit; issue #96); the open checks by
    # frame, with the argument objects (kept: a parameter rebound in the
    # call still has its argument checked); and the shapes of what each
    # call returned (`returns`, as `types` writes the arguments').
    aliased = set()
    alias_unchecked = set()
    alias_checked = {}
    open_alias = {}
    returns = {}
    returns_left = [MAX_CHECKED_VALUES]
    # `ints`: the call sites of project code the run reached, per code
    # object by instruction offset, with what the first call there called
    # (`project`: a project function or method, else `other`): suggest
    # judges a method name a builtin value has, on an object no static
    # fact settles, at each call by this (PR #97 review); a site the cases
    # never reached is not known. The CALL event of a site is disabled
    # after its first call, and of code outside the project at once: one
    # callback per call site.
    sites = {}
    site_count = [0]

    def callee_kind(target):
        kind = type(target)
        if kind is METHOD_TYPE:
            target = target.__func__
            kind = type(target)
        if kind is FUNCTION_TYPE and project.rel(target.__code__) is not None:
            return "project"
        return "other"

    def on_call(code, offset, target, arg0):
        if key_of(code) is None:
            return monitoring.DISABLE
        if site_count[0] < MAX_SITES:
            site_count[0] += 1
            offsets = sites.get(code)
            if offsets is None:
                offsets = sites[code] = {}
            offsets[offset] = callee_kind(target)
        else:
            stopped[0] = True
        return monitoring.DISABLE

    def written_sites():
        """{file: [[end line, end column, kind], ...]} of the sites
        reached: where the call instruction's expression ends, as the
        static facts name a call."""
        out = {}
        for code, offsets in sites.items():
            positions = list(code.co_positions())
            rows = out.setdefault(project.rel(code), [])
            for offset, kind in offsets.items():
                at = offset // 2
                if at < len(positions):
                    _, end_line, _, end_col = positions[at]
                    if end_line is not None and end_col is not None:
                        rows.append([end_line, end_col, kind])
        for rows in out.values():
            rows.sort()
        return out

    def walk_budget():
        """A budget for one walk out of what the run has left, or None."""
        if left[0] <= 0:
            stopped[0] = True
            return None
        return [min(MAX_ITEMS, left[0])]

    def spend(budget, given):
        left[0] -= given - max(budget[0], 0)
        if budget[0] < 0 and given < MAX_ITEMS:
            stopped[0] = True

    def wide_walk(key, value):
        if key in wide:
            return
        budget = walk_budget()
        if budget is None:
            return
        given = budget[0]
        if has_wide_int(value, budget):
            wide.add(key)
        spend(budget, given)

    def check_end(key, frame):
        item = open_checks.pop(id(frame), None)
        if item is None or item[0] != key:
            return
        names = changed(item[1], item[2], item[3])
        left[0] -= item[4]  # about what writing them again took
        if names:
            mutated[key] = sorted(set(mutated.get(key, ())) | set(names))

    def check_alias(key, frame, value):
        """Whether the call of `frame` returned an object its arguments
        reach that the caller could change (`mutable_parts`): the returned
        value's such objects first (a returned value is mostly small), then
        a walk of the arguments that stops at the first of them. A call
        either walk could not finish (past MAX_ITEMS, MAX_DEPTH or the
        run's limit) leaves the function unchecked: before, a large
        argument skipped the check without a word (Momus's review of PR
        #95, issue #96: `first_row` of 120,000 rows stayed first)."""
        item = open_alias.pop(id(frame), None)
        if item is None or item[0] != key or key in aliased:
            return
        # A scalar or None is no argument's object: checked, before asking
        # the run's limit (Momus's review of PR #97: past the limit an
        # `int` result left the function unchecked).
        if value is None or type(value) in SCALAR_SHAPES:
            return
        # Nor is a tuple, NamedTuple or frozen dataclass of scalars and
        # None: nothing in it can change (Momus's second review of PR #97:
        # past the limit `tuple[int, int]` and a frozen `Point` stayed
        # unchecked). One level, so as many reads as items.
        if scalars_only(value):
            return
        found = {}
        for walk in (0, 1):
            budget = walk_budget()
            if budget is None:
                alias_unchecked.add(key)
                return
            given = budget[0]
            try:
                if walk == 0:
                    mutable_parts(value, budget, found)
                    hit = False
                else:
                    hit = reaches(item[1], found, budget)
            except Unencodable:
                hit = None
            spend(budget, given)
            if hit is None:
                alias_unchecked.add(key)
                return
            if hit:
                aliased.add(key)
                return
            if not found:
                return

    def write_types(key, values, store=types, store_left=types_left):
        """Writes the argument types of one call of `key`, on every call,
        not only the first MAX_CALLS: suggest leaves a function out when no
        call's types fit the core, which only every call can say (issue
        #87: ints on the first 64 calls, a float after them). A call whose
        arguments are all scalars or None costs a lookup of their types
        once those types were written. The first call that cannot be
        written (too large, past the types' own limit, a new combination
        past MAX_CALLS distinct) ends the writing for that function, which
        suggest then does not judge. With `returns` and its own limit, the
        same for what the calls returned (issue #92)."""
        seen = store.get(key)
        if seen is None:
            seen = store[key] = [0, 0, {}, set()]
        seen[0] += 1
        if seen[1] + 1 != seen[0]:
            return
        kinds = tuple(map(type, values))
        if kinds in seen[3]:
            seen[1] += 1
            return
        budget = [min(MAX_ITEMS, store_left[0])]
        given = budget[0]
        try:
            combo = [shape(v, budget) for v in values]
        except Unencodable:
            combo = None
        store_left[0] -= given - max(budget[0], 0)
        if combo is None:
            return
        text = json.dumps(combo)
        if len(text) > MAX_SHAPE_CHARS:
            combo = ["unknown"] * len(combo)
            text = json.dumps(combo)
        if text not in seen[2]:
            if len(seen[2]) >= MAX_CALLS:
                return
            seen[2][text] = combo
        seen[1] += 1
        if all(kind in SCALAR_SHAPES or kind is NONE_TYPE for kind in kinds):
            seen[3].add(kinds)

    def enter(key, code, frame):
        """A project function starts or resumes in `frame`: the call is an
        edge from the innermost open function of its thread."""
        if "<" in code.co_qualname and code.co_name != "<module>":
            return
        thread = get_ident()
        active = actives.get(thread)
        if active is None:
            active = actives[thread] = []
        if code.co_name == "<module>":
            active.append((None, id(frame)))
            return
        if active and active[-1][0] is not None and len(edges) < MAX_EDGES:
            edges.add((active[-1][0], key))
        active.append((key, id(frame)))

    def leave(code, frame):
        """The function of `frame` returned, raised or yielded: it is the
        innermost open one of its thread, unless a frame above it ended
        unseen (then those go too)."""
        if "<" in code.co_qualname and code.co_name != "<module>":
            return
        active = actives.get(get_ident())
        if not active:
            return
        fid = id(frame)
        if active and active[-1][1] == fid:
            active.pop()
            return
        for i in range(len(active) - 1, -1, -1):
            if active[i][1] == fid:
                del active[i:]
                return

    def key_of(code):
        found = keys.get(code, False)
        if found is not False:
            return found
        rel = project.rel(code)
        found = None
        if rel is not None:
            if mode == "ints":
                found = f"{rel}:{code.co_firstlineno}"
            else:
                name = f"{rel}:{code.co_qualname}"
                found = name if name in selected else None
        keys[code] = found
        return found

    def on_start(code, offset):
        key = key_of(code)
        if key is None:
            return monitoring.DISABLE
        frame = sys._getframe(1)
        values = arguments(code, frame)
        if mode == "ints":
            enter(key, code, frame)
            wide_walk(key, values)
            if key not in mutated and checked.get(key, 0) < MAX_CALLS:
                budget = walk_budget()
                if budget is not None:
                    given = budget[0]
                    before = [snapshot(v, budget) for v in values]
                    spend(budget, given)
                    checked[key] = checked.get(key, 0) + 1
                    open_checks[id(frame)] = (key, parameter_names(code), values, before,
                                              given - max(budget[0], 0))
            # A module's own code starts on line 1 too, like a function
            # defined there; it has no arguments to write.
            if code.co_name != "<module>":
                write_types(key, values)
                if key not in aliased and alias_checked.get(key, 0) < MAX_CALLS:
                    # Only arguments `reaches` walks can hold an object to
                    # hand back, and only they are kept until the return
                    # (Momus's and Argus's reviews of PR #97: scalar
                    # arguments with a large result were unchecked, and a
                    # class instance was held past where the program
                    # dropped it).
                    held = [v for v in values if type(v) in WALKED_KINDS or record_fields(type(v)) is not None]
                    if held:
                        alias_checked[key] = alias_checked.get(key, 0) + 1
                        open_alias[id(frame)] = (key, held)
            return None
        entries = calls.setdefault(key, [])
        stack = pending.setdefault(code, [])
        if len(entries) + len(stack) >= MAX_CALLS:
            stack.append(None)
            return None
        try:
            entry = {"args": [recorded(v) for v in values]}
        except Unencodable as e:
            stack.append({"unencodable": str(e)})
            return None
        # Checked against the argument objects when the call ends.
        entry["_check"] = (parameter_names(code), values, [canonical(a) for a in entry["args"]])
        stack.append(entry)
        return None

    def ended(entry):
        """A recorded call, with the parameters whose argument it changed."""
        check = entry.pop("_check", None)
        if check is not None:
            names = changed(*check)
            if names:
                entry["mutated"] = names
        return entry

    def on_return(code, offset, value):
        key = key_of(code)
        if key is None:
            return monitoring.DISABLE
        if mode == "ints":
            frame = sys._getframe(1)
            leave(code, frame)
            wide_walk(key, value)
            check_end(key, frame)
            check_alias(key, frame, value)
            if code.co_name != "<module>":
                write_types(key, [value], returns, returns_left)
            return None
        stack = pending.get(code)
        entry = stack.pop() if stack else None
        if entry is not None:
            try:
                entry["result"] = recorded(value)
            except Unencodable as e:
                entry["unencodable"] = str(e)
            calls[key].append(ended(entry))
        return None

    def on_unwind(code, offset, exception):
        key = keys.get(code)
        if not key:
            return None
        if mode == "ints":
            frame = sys._getframe(1)
            leave(code, frame)
            check_end(key, frame)
            open_alias.pop(id(frame), None)
            return None
        stack = pending.get(code)
        entry = stack.pop() if stack else None
        if entry is not None:
            try:
                entry["raised"] = raised(exception)
            except Unencodable as e:
                entry["unencodable"] = str(e)
            calls[key].append(ended(entry))
        return None

    # `ints`: a generator leaves the open functions when it yields and
    # comes back when it resumes (also by `throw()`), under whoever
    # resumed it.
    def on_yield(code, offset, value):
        if key_of(code) is None:
            return monitoring.DISABLE
        leave(code, sys._getframe(1))
        return None

    def on_resume(code, offset):
        key = key_of(code)
        if key is None:
            return monitoring.DISABLE
        enter(key, code, sys._getframe(1))
        return None

    # PY_THROW cannot be disabled (returning DISABLE raises ValueError in
    # the program and drops the callback): it only reads, like on_unwind.
    def on_throw(code, offset, exception):
        key = keys.get(code)
        if key:
            enter(key, code, sys._getframe(1))
        return None

    def finish():
        monitoring.set_events(tool, 0)
        if mode == "ints":
            def written(store):
                return {key: {"calls": n, "written": w, "combos": [combos[text] for text in sorted(combos)]}
                        for key, (n, w, combos, _) in store.items() if n}
            write(record_path, {"python": python_version(), "wide": sorted(wide),
                                "mutated": mutated, "stopped": stopped[0] or len(edges) >= MAX_EDGES,
                                "types": written(types), "returns": written(returns),
                                "aliased": sorted(aliased),
                                "alias_unchecked": sorted(alias_unchecked - aliased),
                                "edges": sorted([a, b] for a, b in edges),
                                "sites": written_sites()})
        else:
            write(record_path, {"python": python_version(), "calls": calls})

    atexit.register(finish)
    monitoring.register_callback(tool, events.PY_START, on_start)
    monitoring.register_callback(tool, events.PY_RETURN, on_return)
    monitoring.register_callback(tool, events.PY_UNWIND, on_unwind)
    wanted = events.PY_START | events.PY_RETURN | events.PY_UNWIND
    if mode == "ints":
        monitoring.register_callback(tool, events.PY_YIELD, on_yield)
        monitoring.register_callback(tool, events.PY_RESUME, on_resume)
        monitoring.register_callback(tool, events.PY_THROW, on_throw)
        monitoring.register_callback(tool, events.CALL, on_call)
        wanted |= events.PY_YIELD | events.PY_RESUME | events.PY_THROW | events.CALL
    monitoring.set_events(tool, wanted)


def python_version():
    return ".".join(str(p) for p in sys.version_info[:3])


def main(argv):
    if sys.version_info < (3, 12):
        print("partial_hooks.py: Python 3.12 or newer is needed (sys.monitoring)", file=sys.stderr)
        sys.exit(2)
    if len(argv) < 6 or argv[1] not in ("profile", "ints", "capture", "run"):
        print("usage: partial_hooks.py profile|ints|capture|run <src> <record> <ids> <script> [args...]",
              file=sys.stderr)
        sys.exit(2)
    mode = argv[1]
    project = Project(os.path.realpath(argv[2]))
    record_path = os.path.join(os.getcwd(), argv[3])
    selected = frozenset(i for i in argv[4].split(",") if i and i != "-")
    script = argv[5]
    sys.argv = [script] + argv[6:]
    sys.path[0] = os.path.dirname(os.path.realpath(script))
    global MAIN_MODULE
    path = os.path.realpath(script)
    if path.startswith(project.src + os.sep) and path.endswith(".py"):
        MAIN_MODULE = module_of(os.path.relpath(path, project.src).replace(os.sep, "/"))

    def run():
        runpy.run_path(script, run_name="__main__")

    if mode == "profile":
        profile_mode(project, record_path, run)
        return
    if mode == "run":
        fallbacks, core_failed = {}, {}
        setattr(sys, "_rustport_fallbacks", fallbacks)
        setattr(sys, "_rustport_core_failed", core_failed)
        atexit.register(lambda: write(record_path, {"python": python_version(), "fallbacks": fallbacks,
                                                    "core_failed": core_failed}))
        run()
        return
    monitored(project, record_path, selected, mode)
    run()


if __name__ == "__main__":
    main(sys.argv)
