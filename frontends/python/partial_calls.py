"""rustport's function comparison and timing for a partial conversion
(docs/partial.md).

    python3 -I -B partial_calls.py <linked copy> <calls.json> <seconds>

<calls.json> holds the calls `partial_hooks.py capture` recorded while the
cases ran the original (`calls`: per function, `file.py:name` or
`file.py:Class.method`, the arguments of each call, a method's `self` or
`cls` first, and its result or exception), the keyword-only parameters
of each function (`keyword_only`) and how to reach it (`functions`: its
name, its extension name, the module global of the original, a method's
class and kind). For every call this gives
the same arguments to the linked function (through the linking code, as
the program calls it) and compares what comes back with the recorded
result, an exception by its class, `str()` and `args`; the linking code
judges the core on that call when it goes back to the original. Then it
calls the Rust function alone (`_rustport_ext.<name>`) and judges what it
answers against the recorded outcome: another value, a value where the
original raised, an exception or a panic where it returned, an exception
of another class, an `int` leaving i64 where the arguments and the value
are inside i64. A call either judgment fails counts once in `core_failed`
(by kind in `core_failed_kinds`); the linking code hides it by going back
to the original, but the core is wrong. Calls going back for an `int`
beyond i64 are shown apart (`core_int_range`), as are values of another
type (`fallbacks`, `type`: they never reach the core). A recorded call
that changed its arguments counts in `args_changed`. `compared` counts the
calls that say something of the core: the linked function differed, the
core alone returned a value (judged against the original's), or the core
failed. A call that only went back to the original (its type, an `int`
beyond i64 already, an exception or panic where the original raised) is
not one, and rustport fails a chosen function with none.
Last it times the original
function (`_rustport_orig_<name>`, the same code as before) and the linked
function on the recorded calls, each for about <seconds>. The answer is one
JSON object in `calls-report.json` in the working folder, which must not
exist yet; rustport reads that file and never stdout (issue #99): the core
runs in this process and could print a report of its own, but the partial
core check leaves it no way to make a file. <calls.json> holds the
original's answers, so it is removed as soon as it is read, before any
project module or the core loads. What the project prints goes to stderr.
"""

import dataclasses
import importlib
import json
import math
import os
import re
import sys
import time
import types

SHOWN = 3
I64_MIN = -(1 << 63)
I64_MAX = (1 << 63) - 1

# The report's file and what writes it, taken before any project code runs.
REPORT = "calls-report.json"
_OPEN, _WRITE, _CLOSE = os.open, os.write, os.close
_REPORT_FLAGS = os.O_WRONLY | os.O_CREAT | os.O_EXCL
_DUMPS = json.dumps
# A surrogate code point (`"\ud800"`), which no JSON text holds.
_SURROGATES = re.compile("[\ud800-\udfff]").sub


def write_report(out):
    """`out` as JSON in REPORT. O_EXCL: a file already there (made by
    anything that ran before) fails the comparison instead of being taken
    as the report. A surrogate in a shown value or message is written out
    as the text `\\ud800`: Rust refuses its escape, and the whole report
    with it (issue #135)."""
    text = _SURROGATES(lambda m: f"\\\\u{ord(m[0]):04x}", _DUMPS(out, sort_keys=True, ensure_ascii=False))
    data = memoryview((text + "\n").encode("utf-8"))
    fd = _OPEN(REPORT, _REPORT_FLAGS, 0o644)
    try:
        while data:
            data = data[_WRITE(fd, data):]
    finally:
        _CLOSE(fd)


BUILTIN_KINDS = frozenset(id(k) for k in (bool, int, float, str, bytes, list, tuple, set,
                                          frozenset, dict))
RECORD_FIELDS = {}


def record_fields(kind):
    """As `partial_hooks.py` reads it: the field names of a dataclass with
    no base but `object` or a NamedTuple, of the plain metaclass; else
    None."""
    found = RECORD_FIELDS.get(id(kind))
    if found is not None:
        return found[1]
    fields = None
    if type(kind) is type:
        own = kind.__dict__
        if type(own.get("__dataclass_fields__")) is dict and kind.__mro__ == (kind, object):
            fields = tuple(f.name for f in dataclasses.fields(kind))
        elif kind.__bases__ == (tuple,) and type(own.get("_fields")) is tuple \
                and all(type(name) is str for name in own["_fields"]):
            fields = own["_fields"]
    RECORD_FIELDS[id(kind)] = (kind, fields)
    return fields


def record_items(value, kind):
    """As `partial_hooks.py` reads it: a record's fields and values when
    the instance's state is exactly its fields, else None."""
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
        if type(slot) is not types.MemberDescriptorType:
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


def class_named(name):
    """The class a recorded `module.Class` names, from the module the
    linked copy imported (or imports now)."""
    parts = name.split(".")
    for i in range(len(parts) - 1, 0, -1):
        module = sys.modules.get(".".join(parts[:i]))
        if module is None:
            continue
        found = module
        for part in parts[i:]:
            found = getattr(found, part)
        return found
    module = importlib.import_module(".".join(parts[:-1]))
    return getattr(module, parts[-1])


def make_record(name, fields):
    """An instance of the record class `name` with these fields, made as
    the bind crate makes one: a NamedTuple called with them in order, a
    dataclass by `object.__new__` and `object.__setattr__` per field."""
    kind = class_named(name)
    names = [field for field, _ in fields]
    if record_fields(kind) != tuple(names):
        raise ValueError(f"{name} is no record of the fields {names}")
    values = [decode(v) for _, v in fields]
    if kind.__bases__ == (tuple,):
        return kind(*values)
    made = object.__new__(kind)
    for field, value in zip(names, values):
        object.__setattr__(made, field, value)
    return made


def wide_in(value):
    """Whether a recorded value holds an `int` outside i64."""
    kind = value[0]
    if kind == "int":
        number = int(value[1])
        return number < I64_MIN or number > I64_MAX
    if kind in ("list", "tuple", "set", "frozenset"):
        return any(wide_in(v) for v in value[1])
    if kind == "dict":
        return any(wide_in(k) or wide_in(v) for k, v in value[1])
    if kind == "object":
        return any(wide_in(v) for _, v in value[2])
    return False


def decode(value):
    kind = value[0]
    if kind == "none":
        return None
    if kind == "bool":
        return value[1]
    if kind == "int":
        return int(value[1])
    if kind == "float":
        return float(value[1])
    if kind == "str":
        return value[1]
    if kind == "bytes":
        return bytes.fromhex(value[1])
    if kind == "list":
        return [decode(v) for v in value[1]]
    if kind == "tuple":
        return tuple(decode(v) for v in value[1])
    if kind == "set":
        return {decode(v) for v in value[1]}
    if kind == "frozenset":
        return frozenset(decode(v) for v in value[1])
    if kind == "dict":
        return {decode(k): decode(v) for k, v in value[1]}
    if kind == "object":
        return make_record(value[1], value[2])
    if kind == "class":
        found = class_named(value[1])
        if record_fields(found) is None:
            raise ValueError(f"{value[1]} is no record class")
        return found
    raise ValueError(f"unknown kind {kind}")


def encode(value):
    kind = type(value)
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
    if kind in (list, tuple):
        return [kind.__name__, [encode(v) for v in value]]
    if kind in (set, frozenset):
        # A set's order is not part of its value.
        return [kind.__name__, sorted((encode(v) for v in value), key=json.dumps)]
    if kind is dict:
        return ["dict", [[encode(k), encode(v)] for k, v in value.items()]]
    if id(kind) not in BUILTIN_KINDS:
        # A record by its class and fields, as partial_hooks.py writes it:
        # the value of the original's class, its fields in order.
        items = record_items(value, kind)
        if items is not None:
            return ["object", f"{kind.__module__}.{kind.__qualname__}",
                    [[name, encode(item)] for name, item in items]]
        if kind is type and record_fields(value) is not None:
            return ["class", f"{value.__module__}.{value.__qualname__}"]
    return ["other", f"{kind.__module__}.{kind.__qualname__}"]


def canonical(value):
    """A recorded value with its sets in the order `encode` gives."""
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


def call_with(function, args, keywords):
    """`function` on recorded `args` (every parameter in order), the last
    `len(keywords)` of them by name, as the original takes them."""
    if not keywords:
        return function(*args)
    n = len(args) - len(keywords)
    return function(*args[:n], **dict(zip(keywords, args[n:])))


def raised(exception):
    """As `partial_hooks.py` records it: class, `str()`, `args`."""
    kind = type(exception)
    return [f"{kind.__module__}.{kind.__qualname__}", str(exception), encode(exception.args)]


def outcome_of(function, args, keywords):
    try:
        return {"result": encode(call_with(function, args, keywords))}
    except Exception as e:  # noqa: BLE001 - the function's own exception
        return {"raised": raised(e)}


def same(got, expected):
    """Whether two outcomes match: the same value, or an exception of the
    same class with the same `str()` and `args` (`args` only when both
    were written; the recording leaves out very large ones)."""
    if "result" in expected or "result" in got:
        return got == expected
    a, b = got["raised"], expected["raised"]
    if a[:2] != b[:2]:
        return False
    return a[2] is None or b[2] is None or canonical(a[2]) == canonical(b[2])


def rust_outcome(rust, args):
    """The extension called directly (not through the linking code)."""
    status, value = rust(*args)
    if status == 0:
        return {"result": encode(value)}
    if status == 1:
        return {"rust_raised": [value[0], value[1]]}
    if status == 2:
        return {"fallback": value}
    return {"panic": value}


def core_failure(core, expected, entry):
    """Why the core's own answer to a recorded call is wrong, or None: the
    kind `core_failed_kinds` counts. A value of another type (`type`)
    never reached it; a panic where the original raised stands for the
    exception the core could not name."""
    if "result" in core:
        if "raised" in expected:
            return "value"
        return None if canonical(core["result"]) == expected["result"] else "value"
    if "rust_raised" in core:
        if "result" in expected:
            return "exception"
        # The core names a class as `type(exc).__name__` does.
        return None if core["rust_raised"][0] == expected["raised"][0].rsplit(".", 1)[-1] \
            else "exception-class"
    if "panic" in core:
        return "panic" if "result" in expected else None
    # A record's class not registered, or an instance not made: rustport's
    # own failure, whatever the original did.
    if core.get("fallback") == "record":
        return "record"
    if core.get("fallback") == "int-range" and "result" in expected \
            and not wide_in(entry["result"]) and not any(wide_in(a) for a in entry["args"]):
        return "int-range"
    return None


def short(value, limit=300):
    text = json.dumps(value, ensure_ascii=False)
    return text if len(text) <= limit else text[:limit] + "..."


def keep(shown, call):
    """Adds `call` to the calls a report shows of one kind: the first
    SHOWN, each once. A program that makes one call again and again would
    fill every place with it, and a later call that goes wrong another
    way would not be shown."""
    if len(shown) < SHOWN and call not in shown:
        shown.append(call)


def timed(function, calls, keywords, seconds):
    """Seconds per call of `function` over `calls`, repeated for about
    `seconds` (at least once)."""
    rounds = 0
    started = time.perf_counter()
    while True:
        for args in calls:
            try:
                call_with(function, args, keywords)
            except Exception:  # noqa: BLE001 - timed as it ran
                pass
        rounds += 1
        elapsed = time.perf_counter() - started
        if elapsed >= seconds:
            return elapsed / (rounds * len(calls)), rounds


def linked_of(module, info):
    """The linked function as the program reaches it, taking every recorded
    parameter in order: a module-level function; a method's stub (`self`
    first), a static method's, a class method's (`cls` first) or a
    property getter's, read from the class's own namespace (no descriptor
    of the program runs)."""
    if info.get("class") is None:
        return getattr(module, info["name"])
    found = vars(getattr(module, info["class"]))[info["name"]]
    kind = info.get("kind")
    if kind in ("static", "class"):
        return found.__func__
    if kind == "property":
        return found.fget
    return found


def main(argv):
    if len(argv) != 4:
        print("usage: partial_calls.py <linked copy> <calls.json> <seconds>", file=sys.stderr)
        return 2
    copy = os.path.realpath(argv[1])
    with open(argv[2], encoding="utf-8") as handle:
        given = json.load(handle)
    # It holds the original's answers: gone before any project module or
    # the core loads (issue #99, Argus on PR #100). A failure ends the
    # comparison with no report.
    os.unlink(argv[2])
    recorded = given["calls"]
    seconds = float(argv[3])
    # What the project prints while it loads or runs goes to stderr; the
    # answer goes to REPORT.
    sys.stdout = sys.stderr
    sys.path.insert(0, copy)
    out = {"python": ".".join(str(p) for p in sys.version_info[:3]), "functions": {}}
    reach = given.get("functions", {})
    for key in sorted(recorded):
        rel, _, name = key.partition(":")
        dotted = rel[:-3].replace("/", ".")
        if dotted.endswith(".__init__"):
            dotted = dotted[: -len(".__init__")]
        info = reach.get(key) or {"name": name, "ext_name": name, "original": f"_rustport_orig_{name}",
                                  "class": None, "kind": "function"}
        try:
            module = importlib.import_module(dotted)
            rust = getattr(module._rustport_ext, info["ext_name"])
            original = getattr(module, info["original"])
            linked = linked_of(module, info)
        except BaseException as e:  # noqa: BLE001 - SystemExit of a script that runs at import too
            # suggest leaves out the functions of an entry script that runs
            # code at import; anything else that stops the import is shown
            # and counted as a failure (no call was compared).
            out["functions"][key] = {"error": short(f"{dotted} import: {type(e).__name__}: {e}")}
            continue
        keywords = tuple(given.get("keyword_only", {}).get(key, []))
        report = {"calls": 0, "compared": 0, "same": 0, "different": 0, "shown": [], "fallbacks": {},
                  "unusable": 0, "original_differs": 0, "core_failed": 0, "core_failed_kinds": {},
                  "core_failed_shown": [], "args_changed": 0, "args_changed_shown": [],
                  "core_int_range": 0, "core_int_range_shown": []}
        usable = []
        for entry in recorded[key]:
            if "unencodable" in entry or "args" not in entry:
                report["unusable"] += 1
                continue
            report["calls"] += 1
            # The original changed an argument in place: the core gets a
            # copy across the boundary, so the caller's object would stay
            # as it was (compare counts it as a failure).
            if entry.get("mutated"):
                report["args_changed"] += 1
                keep(report["args_changed_shown"], {"args": short(entry["args"]),
                                                    "changed": entry["mutated"]})
            expected = ({"result": canonical(entry["result"])} if "result" in entry
                        else {"raised": entry["raised"]})
            args = [decode(a) for a in entry["args"]]
            if not same(outcome_of(original, args, keywords), expected):
                report["original_differs"] += 1
            # The linked function, as the program calls it (the linking
            # code counts where it went back to the original, and why, and
            # judges the core there; a recursion's inner calls count too).
            counts, judged = {}, {}
            setattr(sys, "_rustport_fallbacks", counts)
            setattr(sys, "_rustport_core_failed", judged)
            got = outcome_of(linked, [decode(a) for a in entry["args"]], keywords)
            delattr(sys, "_rustport_fallbacks")
            delattr(sys, "_rustport_core_failed")
            for why, n in counts.get(key, {}).items():
                report["fallbacks"][why] = report["fallbacks"].get(why, 0) + n
            usable.append(args)
            if same(got, expected):
                report["same"] += 1
            else:
                report["different"] += 1
                report["compared"] += 1
                keep(report["shown"], {"args": short(entry["args"]), "expected": short(expected),
                                       "linked": short(got)})
                continue
            # The core alone, judged against the recorded outcome (a value
            # too: a core that answers otherwise on a second call is caught
            # here, the first call's panic by the linking code above). What
            # the linking code hides by going back to the original is still
            # the core's failure (what a model fixes in 5B).
            core = rust_outcome(rust, [decode(a) for a in entry["args"]])
            if core.get("fallback") == "int-range":
                report["core_int_range"] += 1
                keep(report["core_int_range_shown"], {"args": short(entry["args"]),
                                                      "expected": short(expected)})
            kinds = sorted(set(judged.get(key, {})) | {k for k in [core_failure(core, expected, entry)] if k})
            # The call says something of the core: it returned a value
            # (the one just judged) or it failed. One that only went back
            # to the original says nothing: a core that is still `todo!()`
            # gives the same.
            if "result" in core or kinds:
                report["compared"] += 1
            if kinds:
                report["core_failed"] += 1
                for kind in kinds:
                    report["core_failed_kinds"][kind] = report["core_failed_kinds"].get(kind, 0) + 1
                keep(report["core_failed_shown"], {"args": short(entry["args"]), "expected": short(expected),
                                                   "rust": short(core), "kinds": kinds})
        if usable and seconds > 0:
            original_s, original_rounds = timed(original, usable, keywords, seconds)
            linked_s, linked_rounds = timed(linked, usable, keywords, seconds)
            report["bench"] = {
                "original_us": original_s * 1e6,
                "rust_us": linked_s * 1e6,
                "speedup": original_s / linked_s if linked_s > 0 else math.inf,
                "rounds": [original_rounds, linked_rounds],
            }
        out["functions"][key] = report
    write_report(out)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
