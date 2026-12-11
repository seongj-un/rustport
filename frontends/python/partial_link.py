"""rustport's linking code for a partial conversion (docs/partial.md).

    python3 -I -B partial_link.py <copy> <plan.json>

<copy> is a copy of the project's source folder; this rewrites, in place,
every module the plan names. Each selected function keeps its decorators,
signature and docstring; its body becomes one call into the Rust extension
module next to the file (`_rustport_<module>.abi3.so`), and the original
function stays beside it as `_rustport_orig_<name>`, which the call goes
back to when a value cannot cross (an `int` beyond i64, another type) and
which the function comparison measures. Nothing else in the file changes.

The plan: {"modules": [{"file": "textcore.py", "extension":
"_rustport_textcore", "functions": [{"id": "textcore.py:near_pairs",
"name": "near_pairs", "params": ["names", "max_distance"],
"keyword_only": []}]}]}. The extension takes every parameter by position;
the original gets the keyword-only ones (the last of `params`) by name.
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

if __package__:
    from . import {extension} as _rustport_ext
else:
    import {extension} as _rustport_ext


def _rustport_call(_key, _rust, _original, _keywords, *_args):
    _status, _value = _rust(*_args)
    if _status == 0:
        return _value
    if _status == 1:
        raise _rustport_exception(_original, _value[0], _value[1]) from None
    if _status == 2:
        _counts = getattr(_rustport_sys, "_rustport_fallbacks", None)
        if _counts is not None:
            _why = _counts.setdefault(_key, {{}})
            _why[_value] = _why.get(_value, 0) + 1
        if not _keywords:
            return _original(*_args)
        _n = len(_args) - len(_keywords)
        return _original(*_args[:_n], **dict(zip(_keywords, _args[_n:])))
    raise SystemError("rustport: the Rust code of " + _key + " stopped: " + _value)


def _rustport_exception(_original, _class, _message):
    _module, _, _name = _class.rpartition(".")
    if _module:
        _found = getattr(__import__(_module), _name, None)
    else:
        _found = _original.__globals__.get(_name, getattr(_rustport_builtins, _name, None))
    if not (isinstance(_found, type) and issubclass(_found, BaseException)):
        return SystemError("rustport: unknown exception class " + _class + ": " + _message)
    _exc = _found.__new__(_found)
    BaseException.__init__(_exc, _message)
    return _exc
# ---- end of the linking code ----


'''


def fail(message):
    print(f"partial_link.py: {message}", file=sys.stderr)
    sys.exit(1)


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
        args = ", ".join(function["params"])
        keywords = tuple(function.get("keyword_only", []))
        if list(keywords) != function["params"][len(function["params"]) - len(keywords):]:
            fail(f"{module['file']}: the keyword-only parameters of {function['name']} are not the last")
        stub = (f"{indent}return _rustport_call({function['id']!r}, _rustport_ext.{function['name']}, "
                f"_rustport_orig_{function['name']}, {keywords!r}{', ' + args if args else ''})\n")
        keep_until = first.end_lineno if docstring else first.lineno - 1
        renamed, count = re.subn(rf"^(\s*)def\s+{re.escape(function['name'])}\s*\(",
                                 rf"\1def _rustport_orig_{function['name']}(", lines[node.lineno - 1],
                                 count=1)
        if count != 1:
            fail(f"{module['file']}:{node.lineno}: the def line of {function['name']} did not read")
        out.extend(lines[cursor:keep_until])
        out.extend([stub, "\n", "\n", renamed])
        out.extend(lines[node.lineno: node.end_lineno])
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
