"""rustport's linking code for a partial conversion (docs/partial.md).

    python3 -I -B partial_link.py <copy> <plan.json>

<copy> is a copy of the project's source folder; this rewrites, in place,
every module the plan names. Each selected function keeps its decorators,
signature and docstring; its body becomes one call into the Rust extension
module next to the file (`_rustport_<module>.abi3.so`), and the original
function stays beside it as `_rustport_orig_<name>`, which the call goes
back to when a value cannot cross (an `int` beyond i64, another type) or
the Rust code ends in an exception or a panic, and which the function
comparison measures. Nothing else in the file changes.

The plan: {"modules": [{"file": "textcore.py", "extension":
"_rustport_textcore", "functions": [{"id": "textcore.py:near_pairs",
"name": "near_pairs", "params": ["names", "max_distance"],
"keyword_only": []}]}]}. The extension takes every parameter by position;
the original gets the keyword-only ones (the last of `params`) by name.

A call that goes back costs one frame more than the original (the stub
and the original), so a recursion that goes back at every level reaches
Python's recursion limit at about half the depth (docs/partial.md).
"""

import ast
import json
import os
import re
import sys

PREAMBLE = '''\
# ---- rustport partial conversion: linking code (docs/partial.md) ----
import builtins as _rustport_builtins
import sys as _rustport_sys

# The module may define its own `type`, `set` or `len` (a lexer's token
# kind, a settings store), above this point or below it; the linking code
# looks up only these names, taken from the builtins module itself.
_rustport_type = _rustport_builtins.type
_rustport_int = _rustport_builtins.int
_rustport_list = _rustport_builtins.list
_rustport_tuple = _rustport_builtins.tuple
_rustport_set = _rustport_builtins.set
_rustport_frozenset = _rustport_builtins.frozenset
_rustport_dict = _rustport_builtins.dict
_rustport_len = _rustport_builtins.len
_rustport_getattr = _rustport_builtins.getattr
_rustport_range = _rustport_builtins.range
_rustport_BaseException = _rustport_builtins.BaseException

if __package__:
    from . import {extension} as _rustport_ext
else:
    import {extension} as _rustport_ext


def _rustport_back(_key, _status, _value, _args, _error, _result):
    # Any answer but a value ran the original Python function (the stub
    # calls it itself, so a recursion that goes back at every level costs
    # two frames per level): a value that did not cross (2), an exception
    # (1) or a panic (3) of the Rust code. The chosen functions change
    # nothing outside, so the original's own result or exception (its
    # class, args and attributes) came out; of the Rust answer only the
    # status, the reason and an exception's class name are read, and no
    # name in it is looked up or imported.
    #
    # When rustport watches (a case of `compare --partial`, the function
    # comparison), this counts why and judges the core on this very call,
    # every call, not a sample: an exception or a panic where the original
    # returned, an exception of another class than the original's, or an
    # int leaving i64 where the arguments and the original's value are all
    # inside i64 is the core's failure. A value of another type (2,
    # "type") never reached the core; a panic where the original raised
    # stands for the exception the core could not name. No call from here
    # into Python code: this runs at the original's depth.
    _counts = _rustport_getattr(_rustport_sys, "_rustport_fallbacks", None)
    if _counts is None:
        return
    _why = _value if _status == 2 else "exception" if _status == 1 else "panic"
    _per = _counts.setdefault(_key, {{}})
    _per[_why] = _per.get(_why, 0) + 1
    _failed = None
    if _error is None and _status != 2:
        _failed = _why
    elif _error is not None and _status == 1 and _value[0] != _rustport_type(_error).__name__:
        _failed = "exception-class"
    elif _error is None and _value == "int-range":
        # Every int in the arguments and the value inside i64; a walk past
        # 100000 items is not judged.
        _failed = "int-range"
        _stack = [_result, _args]
        _left = 100000
        while _stack:
            _item = _stack.pop()
            _kind = _rustport_type(_item)
            if _kind is _rustport_int:
                if not -9223372036854775808 <= _item <= 9223372036854775807:
                    _failed = None
                    break
            elif _kind is _rustport_list or _kind is _rustport_tuple or _kind is _rustport_set \\
                    or _kind is _rustport_frozenset or _kind is _rustport_dict:
                _left -= _rustport_len(_item)
                if _left < 0:
                    _failed = None
                    break
                _stack.extend(_item.items() if _kind is _rustport_dict else _item)
    if _failed is not None:
        _bad = _rustport_getattr(_rustport_sys, "_rustport_core_failed", None)
        if _bad is not None:
            _per = _bad.setdefault(_key, {{}})
            _per[_failed] = _per.get(_failed, 0) + 1


def _rustport_same_defaults(_linked, _original):
    # The original's copy is written with every default as None, so the
    # default expressions run once (for the linked function); the copy
    # takes the linked function's values, through decorators that keep
    # `__wrapped__`.
    _name = _original.__name__[_rustport_len("_rustport_orig_"):]
    for _ in _rustport_range(16):
        _code = _rustport_getattr(_linked, "__code__", None)
        if _code is not None and _code.co_name == _name:
            _original.__defaults__ = _linked.__defaults__
            _original.__kwdefaults__ = _linked.__kwdefaults__
            return
        _linked = _rustport_getattr(_linked, "__wrapped__", None)
        if _linked is None:
            return
# ---- end of the linking code ----


'''


def fail(message):
    print(f"partial_link.py: {message}", file=sys.stderr)
    sys.exit(1)


def without_defaults(lines, node):
    """The lines of `node` (its `def` line to its end) with every default
    value written as `None`: the default expressions then run once, for
    the linked function, whose values the copy takes at import
    (`_rustport_same_defaults`). Offsets are UTF-8 bytes, as `ast` gives
    them."""
    first = node.lineno - 1
    chunk = [line.encode("utf-8") for line in lines[first: node.end_lineno]]
    starts = [0]
    for line in chunk:
        starts.append(starts[-1] + len(line))
    defaults = node.args.defaults + [d for d in node.args.kw_defaults if d is not None]
    spans = sorted(((starts[d.lineno - 1 - first] + d.col_offset,
                     starts[d.end_lineno - 1 - first] + d.end_col_offset) for d in defaults),
                   reverse=True)
    data = b"".join(chunk)
    for start, end in spans:
        data = data[:start] + b"None" + data[end:]
    return data.decode("utf-8").splitlines(keepends=True)


def link(path, module):
    with open(path, encoding="utf-8") as handle:
        text = handle.read()
    tree = ast.parse(text, filename=module["file"])
    for node in ast.walk(tree):
        name = getattr(node, "name", None) or getattr(node, "id", None)
        if isinstance(name, str) and name.startswith("_rustport_"):
            fail(f"{module['file']}: the name {name} is rustport's")
    lines = text.splitlines(keepends=True)
    if lines and not lines[-1].endswith("\n"):
        lines[-1] += "\n"
    nodes = {n.name: n for n in tree.body if isinstance(n, ast.FunctionDef)}
    selected = []
    for function in module["functions"]:
        node = nodes.get(function["name"])
        if node is None:
            fail(f"{module['file']}: no top-level function {function['name']}")
        if node.body[0].lineno == node.lineno:
            fail(f"{module['file']}:{node.lineno}: a one-line def cannot be linked")
        selected.append((node, function))
    # Top to bottom in one pass over the lines (linear in the file): the
    # linking code goes above the first chosen function (its decorators
    # included), then each chosen function keeps its decorators, def lines
    # and docstring, gets the call as its body, and is followed by the
    # original under its new name.
    selected.sort(key=lambda pair: pair[0].lineno)
    first_line = min([selected[0][0].lineno] + [d.lineno for d in selected[0][0].decorator_list])
    out = lines[: first_line - 1]
    out.append(PREAMBLE.format(extension=module["extension"]))
    cursor = first_line - 1
    for node, function in selected:
        first = node.body[0]
        docstring = isinstance(first, ast.Expr) and isinstance(first.value, ast.Constant) \
            and isinstance(first.value.value, str)
        line = lines[first.lineno - 1]
        indent = line[: len(line) - len(line.lstrip(" \t"))]
        params = function["params"]
        keywords = list(function.get("keyword_only", []))
        if keywords != params[len(params) - len(keywords):]:
            fail(f"{module['file']}: the keyword-only parameters of {function['name']} are not the last")
        positional = params[: len(params) - len(keywords)]
        name = function["name"]
        # The extension takes every parameter by position; the original
        # gets the keyword-only ones by name.
        original_args = ", ".join(positional + [f"{k}={k}" for k in keywords])
        given = f"({params[0]},)" if len(params) == 1 else f"({', '.join(params)})"
        key = repr(function["id"])
        # The original runs in the stub's own frame (no helper between), and
        # the judgment comes after it returns or raises.
        stub = (f"{indent}_rustport_status, _rustport_value = _rustport_ext.{name}({', '.join(params)})\n"
                f"{indent}if _rustport_status == 0:\n"
                f"{indent}    return _rustport_value\n"
                f"{indent}try:\n"
                f"{indent}    _rustport_result = _rustport_orig_{name}({original_args})\n"
                f"{indent}except _rustport_BaseException as _rustport_error:\n"
                f"{indent}    _rustport_back({key}, _rustport_status, _rustport_value, (), _rustport_error, None)\n"
                f"{indent}    raise\n"
                f"{indent}_rustport_back({key}, _rustport_status, _rustport_value, {given}, None, _rustport_result)\n"
                f"{indent}return _rustport_result\n")
        keep_until = first.end_lineno if docstring else first.lineno - 1
        original = without_defaults(lines, node)
        renamed, count = re.subn(rf"^(\s*)def\s+{re.escape(function['name'])}\s*\(",
                                 rf"\1def _rustport_orig_{function['name']}(", original[0], count=1)
        if count != 1:
            fail(f"{module['file']}:{node.lineno}: the def line of {function['name']} did not read")
        out.extend(lines[cursor:keep_until])
        out.extend([stub, "\n", "\n", renamed])
        out.extend(original[1:])
        if node.args.defaults or any(d is not None for d in node.args.kw_defaults):
            out.append(f"_rustport_same_defaults({function['name']}, _rustport_orig_{function['name']})\n")
        cursor = node.end_lineno
    out.extend(lines[cursor:])
    with open(path, "w", encoding="utf-8") as handle:
        handle.write("".join(out))


def main(argv):
    if len(argv) != 3:
        print("usage: partial_link.py <copy> <plan.json>", file=sys.stderr)
        return 2
    copy = os.path.realpath(argv[1])
    with open(argv[2], encoding="utf-8") as handle:
        plan = json.load(handle)
    for module in plan["modules"]:
        path = os.path.realpath(os.path.join(copy, module["file"]))
        if not path.startswith(copy + os.sep) or os.path.islink(os.path.join(copy, module["file"])):
            fail(f"{module['file']}: not a file of the copy")
        link(path, module)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
