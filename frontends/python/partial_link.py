"""rustport's linking code for a partial conversion (docs/partial.md).

    python3 -I -B partial_link.py <copy> <plan.json>

<copy> is a copy of the project's source folder; this rewrites, in place,
every module the plan names. Each selected function or method keeps its
decorators, signature and docstring; its body becomes one call into the
Rust extension module next to the file (`_rustport_<module>.abi3.so`), and
the original function stays beside it as `_rustport_orig_<name>` (a
method's: written in its class, then taken out after the class statement
as the module global `_rustport_morig_<n>_<Class>_<name>`), which the call
goes back to when a value cannot cross (an `int` beyond i64, another type)
or the Rust code ends in an exception or a panic, and which the function
comparison measures. After each record class (a dataclass or NamedTuple
whose instances cross) comes one line that registers it for the bind
crate. Nothing else in the file changes.

The plan: {"modules": [{"file": "textcore.py", "extension":
"_rustport_textcore", "functions": [{"id": "textcore.py:near_pairs",
"name": "near_pairs", "params": ["names", "max_distance"],
"keyword_only": [], "class": null, "kind": "function", "ext_name":
"near_pairs", "original": "_rustport_orig_near_pairs"}], "records":
[{"id": "geom.py:Point", "name": "Point", "fields": ["x", "y"]}]}]}. The
extension takes every parameter by position (a method's `self` or `cls`
first); the original gets the keyword-only ones (the last of `params`) by
name.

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
_rustport_delattr = _rustport_builtins.delattr
_rustport_id = _rustport_builtins.id
_rustport_range = _rustport_builtins.range
_rustport_BaseException = _rustport_builtins.BaseException
{ext_import}

def _rustport_register(_key, _class, _fields):
    # A record's class (a dataclass or NamedTuple of boundary fields), by
    # the plan's key: the bind crate makes instances of it and checks an
    # argument is exactly one. Its fields' names, by the class's id, for
    # the int walk below (no lookup that could run the program's code).
    _classes = _rustport_getattr(_rustport_sys, "_rustport_classes", None)
    if _classes is None:
        _classes = _rustport_sys._rustport_classes = {{}}
        _rustport_sys._rustport_record_fields = {{}}
    _classes[_key] = _class
    _rustport_sys._rustport_record_fields[_rustport_id(_class)] = _fields


def _rustport_take(_class, _name):
    # A chosen method's original, out of its class again right after the
    # class statement: the class keeps what the program wrote (the stub in
    # place of the method), and the stub calls the original as a function.
    _original = _class.__dict__[_name]
    _rustport_delattr(_class, _name)
    return _original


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
    if _status == 2 and _value == "record":
        # rustport's own, whatever the original did: a record's class not
        # registered, or an instance of it the bind crate could not make.
        _failed = "record"
    elif _error is None and _status != 2:
        _failed = _why
    elif _error is not None and _status == 1 and _value[0] != _rustport_type(_error).__name__:
        _failed = "exception-class"
    elif _error is None and _value == "int-range":
        # Every int in the arguments and the value inside i64 (a record's
        # fields too); a walk past 100000 items is not judged.
        _failed = "int-range"
        _fields_of = _rustport_getattr(_rustport_sys, "_rustport_record_fields", None) or {{}}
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
            else:
                _fields = _fields_of.get(_rustport_id(_kind))
                if _fields is not None:
                    _left -= _rustport_len(_fields)
                    if _left < 0:
                        _failed = None
                        break
                    for _field in _fields:
                        _stack.append(_rustport_getattr(_item, _field))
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


EXT_IMPORT = '''
if __package__:
    from . import {extension} as _rustport_ext
else:
    import {extension} as _rustport_ext
'''

# The extension module's names are identifiers the plan writes; a key is
# written with repr().
NAME = re.compile(r"^[^\W\d]\w*$")


def named(body):
    """The defs and classes of `body` by name (one pass, so a lookup per
    chosen function stays linear in the file)."""
    found = {}
    for n in body:
        if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            found.setdefault(n.name, []).append(n)
    return found


def only(module, index, name, what):
    """The one def or class named `name` (`index`: `named` of a body): a
    second one (a property's setter, a redefinition) cannot be linked."""
    found = index.get(name, [])
    if len(found) != 1 or not isinstance(found[0], what):
        fail(f"{module['file']}: not one {what.__name__} named {name}")
    return found[0]


def stub_for(lines, node, function, module):
    """The chosen function's stub body (at its body's indentation), and the
    original under its temporary name with the line that gives it the
    linked function's defaults."""
    first = node.body[0]
    if first.lineno == node.lineno:
        fail(f"{module['file']}:{node.lineno}: a one-line def cannot be linked")
    docstring = isinstance(first, ast.Expr) and isinstance(first.value, ast.Constant) \
        and isinstance(first.value.value, str)
    line = lines[first.lineno - 1]
    indent = line[: len(line) - len(line.lstrip(" \t"))]
    def_line = lines[node.lineno - 1]
    def_indent = def_line[: len(def_line) - len(def_line.lstrip(" \t"))]
    params = function["params"]
    keywords = list(function.get("keyword_only", []))
    if keywords != params[len(params) - len(keywords):]:
        fail(f"{module['file']}: the keyword-only parameters of {function['name']} are not the last")
    positional = params[: len(params) - len(keywords)]
    name = function["name"]
    for word in [name, function["ext_name"], function["original"]] + params:
        if not NAME.match(word):
            fail(f"{module['file']}: {word!r} is no name")
    # The extension takes every parameter by position (a method's self or
    # cls first); the original gets the keyword-only ones by name.
    original_args = ", ".join(positional + [f"{k}={k}" for k in keywords])
    given = f"({params[0]},)" if len(params) == 1 else f"({', '.join(params)})"
    key = repr(function["id"])
    # The original runs in the stub's own frame (no helper between), and
    # the judgment comes after it returns or raises.
    stub = (f"{indent}_rustport_status, _rustport_value = _rustport_ext.{function['ext_name']}({', '.join(params)})\n"
            f"{indent}if _rustport_status == 0:\n"
            f"{indent}    return _rustport_value\n"
            f"{indent}try:\n"
            f"{indent}    _rustport_result = {function['original']}({original_args})\n"
            f"{indent}except _rustport_BaseException as _rustport_error:\n"
            f"{indent}    _rustport_back({key}, _rustport_status, _rustport_value, (), _rustport_error, None)\n"
            f"{indent}    raise\n"
            f"{indent}_rustport_back({key}, _rustport_status, _rustport_value, {given}, None, _rustport_result)\n"
            f"{indent}return _rustport_result\n")
    keep_until = first.end_lineno if docstring else first.lineno - 1
    # A method's original is first written in its class (its body reads
    # as in the class: `__class__`, `super()`, mangled names) under a name
    # of the class body, then taken out right after the class statement.
    temporary = f"_rustport_orig_{name}" if function.get("class") else function["original"]
    original = without_defaults(lines, node)
    renamed, count = re.subn(rf"^(\s*)def\s+{re.escape(name)}\s*\(",
                             rf"\1def {temporary}(", original[0], count=1)
    if count != 1:
        fail(f"{module['file']}:{node.lineno}: the def line of {name} did not read")
    tail = [renamed] + original[1:]
    if node.args.defaults or any(d is not None for d in node.args.kw_defaults):
        tail.append(f"{def_indent}_rustport_same_defaults({name}, {temporary})\n")
    return keep_until, stub, tail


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
    # Edits by line: a chosen function or method is replaced (its stub and
    # its original), and after a class statement come the lines that take
    # its chosen methods' originals out and register it as a record.
    replaced = []
    after = {}
    top = named(tree.body)
    members = {}
    for function in module["functions"]:
        function = dict(function)
        # A module-level function's names, when the plan leaves them out.
        function.setdefault("ext_name", function["name"])
        function.setdefault("original", f"_rustport_orig_{function['name']}")
        class_name = function.get("class")
        if class_name is None:
            node = only(module, top, function["name"], ast.FunctionDef)
            replaced.append((node, function))
            continue
        owner = only(module, top, class_name, ast.ClassDef)
        if class_name not in members:
            members[class_name] = named(owner.body)
        node = only(module, members[class_name], function["name"], ast.FunctionDef)
        replaced.append((node, function))
        after.setdefault(owner.name, (owner, []))[1].append(
            f"{function['original']} = _rustport_take({owner.name}, '_rustport_orig_{function['name']}')\n")
    for record in module.get("records", []):
        owner = only(module, top, record["name"], ast.ClassDef)
        fields = tuple(record["fields"])
        after.setdefault(owner.name, (owner, []))[1].append(
            f"_rustport_register({record['id']!r}, {owner.name}, {fields!r})\n")
    if not replaced and not after:
        return
    # Top to bottom in one pass over the lines (linear in the file): the
    # linking code goes above the first chosen function or class (its
    # decorators included), then each chosen function keeps its
    # decorators, def lines and docstring, gets the call as its body, and
    # is followed by the original under its new name.
    edits = [(node.lineno, 0, node, function) for node, function in replaced]
    edits += [(owner.end_lineno, 1, owner, texts) for owner, texts in after.values()]
    edits.sort(key=lambda edit: (edit[0], edit[1]))
    starts = [node for node, function in replaced if function.get("class") is None]
    starts += [owner for owner, _ in after.values()]
    first_line = min(min([n.lineno] + [d.lineno for d in n.decorator_list]) for n in starts)
    ext_import = EXT_IMPORT.format(extension=module["extension"]) if module["functions"] else ""
    out = lines[: first_line - 1]
    out.append(PREAMBLE.format(ext_import=ext_import))
    cursor = first_line - 1
    for line, kind, node, data in edits:
        if kind == 0:
            keep_until, stub, tail = stub_for(lines, node, data, module)
            out.extend(lines[cursor:keep_until])
            out.extend([stub, "\n", "\n"])
            out.extend(tail)
            cursor = node.end_lineno
        else:
            out.extend(lines[cursor:line])
            out.extend(data)
            cursor = line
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
