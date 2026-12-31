"""rustport's type observer (docs/convert-python.md).

    python3 [options] observe.py <src> <record> <script> [args...]

Runs <script> as `__main__` the way `python3 [options] <script> [args...]`
would: `sys.argv` is `[<script>, args...]`, `sys.path[0]` is the script's
folder, and the working folder stays as it is. Meanwhile it records, for
every function defined in a file under <src>, the type NAMES of its
arguments, return values and yielded values, and the attribute types of
instances of classes defined under <src>. Values are never recorded:
neither strings nor numbers nor dictionary keys, and an attribute name only
when the file of the class, or of a class under <src> that it extends,
spells it as an identifier. `self.__x` is `__x` in the record of the class
that spells it. At exit the record is written as JSON to <record>, a file
name in the starting working folder.
"""

import atexit
import json
import os
import re
import runpy
import sys
import types
import weakref

# Elements of a container looked at, and how deep, for its type name.
SAMPLED_ELEMENTS = 16
MAX_DEPTH = 4
# Distinct type names kept per parameter, return or attribute.
MAX_NAMES = 16
# Instances of one class whose attributes are recorded.
MAX_INSTANCES = 200

RUNTIME_NAMES = {
    ("_io", "TextIOWrapper"): "typing.TextIO",
    ("_io", "StringIO"): "typing.TextIO",
    ("csv", "DictReader"): "csv.DictReader",
    ("csv", "DictWriter"): "csv.DictWriter",
    ("_csv", "reader"): "csv.reader",
    ("_csv", "writer"): "csv.writer",
    ("argparse", "Namespace"): "argparse.Namespace",
    ("argparse", "ArgumentParser"): "argparse.ArgumentParser",
    ("re", "Pattern"): "re.Pattern",
    ("re", "Match"): "re.Match",
    ("builtins", "range"): "range",
}
SKIPPED_QUALNAMES = ("<module>", "__annotate__", "<genexpr>", "<listcomp>", "<dictcomp>", "<setcomp>")
CALLABLE_TYPES = (
    types.FunctionType, types.BuiltinFunctionType, types.MethodType,
    types.BuiltinMethodType, types.LambdaType,
)
# The identifiers in the text of a file: one may have any letter past ASCII.
IDENTIFIER = re.compile("[0-9A-Za-z_\x80-\U0010ffff]+")
# What `type` itself says of a class. `cls.__mro__` would run a property or
# a `__getattribute__` that a metaclass of the program has.
MRO = type.__dict__["__mro__"].__get__
CLASS_DICT = type.__dict__["__dict__"].__get__
QUALNAME = type.__dict__["__qualname__"].__get__


class Recorder:
    def __init__(self, src, entry_module):
        self.src = src
        self.entry_module = entry_module
        self.functions = {}
        self.classes = {}
        self.instances = {}
        self.identifiers = {}
        self.spellings = {}
        self.keys = {}

    # ---- which code is the project's

    def key(self, code):
        """`aggregate.py:GroupStats.add` for project code, else None."""
        found = self.keys.get(code)
        if found is not None or code in self.keys:
            return found
        path = os.path.realpath(code.co_filename) if code.co_filename else ""
        # Module and class bodies, comprehensions and generated annotation
        # functions are not functions the frontend lists.
        skipped = any(part in code.co_qualname for part in SKIPPED_QUALNAMES)
        if path.startswith(self.src + os.sep) and path.endswith(".py") and not skipped:
            rel = os.path.relpath(path, self.src).replace(os.sep, "/")
            found = f"{rel}:{code.co_qualname}"
        else:
            found = None
        self.keys[code] = found
        return found

    def project_file(self, cls):
        return self.module_file(cls.__module__)

    def module_file(self, name):
        path = getattr(sys.modules.get(name), "__file__", None)
        if not path:
            return None
        path = os.path.realpath(path)
        if path.startswith(self.src + os.sep):
            return os.path.relpath(path, self.src).replace(os.sep, "/")
        return None

    # ---- type names

    def module_name(self, cls):
        if cls.__module__ == "__main__":
            return self.entry_module
        return cls.__module__

    def name(self, value, depth=0):
        cls = type(value)
        if value is None:
            return "None"
        if cls in (bool, int, float, str, bytes):
            return cls.__name__
        if depth >= MAX_DEPTH:
            return "object"
        rel = self.project_file(cls)
        if rel is not None:
            self.instance(value, cls, rel, depth)
            return f"{self.module_name(cls)}.{cls.__qualname__}"
        if isinstance(value, dict):
            items = list(value.items())[:SAMPLED_ELEMENTS]
            keys = self.union([k for k, _ in items], depth)
            values = self.union([v for _, v in items], depth)
            base = cls.__name__ if cls.__name__ in ("Counter", "defaultdict", "OrderedDict") else "dict"
            if base == "OrderedDict":
                base = "dict"
            return f"{base}[{keys}, {values}]" if items else base
        if isinstance(value, (list, set, frozenset)):
            elements = list(value)[:SAMPLED_ELEMENTS] if not isinstance(value, list) else value[:SAMPLED_ELEMENTS]
            base = "list" if isinstance(value, list) else "set"
            return f"{base}[{self.union(elements, depth)}]" if elements else base
        if isinstance(value, tuple):
            if 0 < len(value) <= 8:
                return "tuple[" + ", ".join(self.name(v, depth + 1) for v in value) + "]"
            return f"tuple[{self.union(list(value[:SAMPLED_ELEMENTS]), depth)}, ...]" if value else "tuple"
        for klass in cls.__mro__:
            runtime = RUNTIME_NAMES.get((klass.__module__, klass.__qualname__))
            if runtime:
                return runtime
            if klass.__module__ in ("pathlib", "pathlib._local") and klass.__qualname__ in ("Path", "PurePath"):
                return "pathlib.Path"
        if isinstance(value, CALLABLE_TYPES) or cls.__name__ in ("function", "builtin_function_or_method"):
            return "Callable"
        if isinstance(value, BaseException):
            return cls.__qualname__
        return f"{cls.__module__}.{cls.__qualname__}"

    def union(self, values, depth):
        names = sorted({self.name(v, depth + 1) for v in values})
        return " | ".join(names) if names else "object"

    def instance(self, value, cls, rel, depth):
        key = f"{rel}:{cls.__qualname__}"
        seen = self.instances.get(key, 0)
        if seen >= MAX_INSTANCES:
            return
        self.instances[key] = seen + 1
        attrs = getattr(value, "__dict__", None)
        names = getattr(cls, "_fields", None)
        if isinstance(value, tuple) and isinstance(names, tuple) and len(names) == len(value):
            # A named tuple: its fields are its elements.
            attrs = dict(zip(names, tuple.__iter__(value)))
        if not isinstance(attrs, dict):
            return
        spelled, private = self.spelled(cls, rel)
        self.classes.setdefault(key, {})
        for attr, item in list(attrs.items()):
            if not isinstance(attr, str) or not attr.isidentifier():
                continue
            # Only names the project spells for this class: an attribute
            # whose name came from data would put that data in the record.
            places = [(key, attr)] if any(attr in names for names in spelled) else []
            for prefix, owner, names in private:
                # `__x__` is no private name, and has no prefix.
                own = attr[len(prefix) - 2:]
                if attr.startswith(prefix) and not own.endswith("__") and own in names:
                    places.append((owner, own))
            shown = self.name(item, depth + 1) if places else None
            for owner, name in places:
                add(self.classes.setdefault(owner, {}).setdefault(name, []), shown)

    def spelled(self, cls, rel):
        """The identifiers of the file `rel` of `cls` and of those of the
        project's classes it extends, a set for each file: the `self.code =
        code` of a parent may be in another file (issue #402). And what
        Python writes before the private names of each of these classes
        (`_Shop__` for `self.__x` in class `Shop` or `_Shop`), with the key
        of the class and the identifiers of its file: an object has a `__x`
        of each class that sets one (issue #409). Looked up once for a
        class."""
        # By its id, checked: a metaclass may have a `__hash__` of its own,
        # and a class that is kept here would live longer than it does.
        known = self.spellings.get(id(cls))
        if known is not None and known[0]() is cls:
            return known[1]
        files, private = {rel: None}, []
        for above in MRO(cls) or ():
            module = CLASS_DICT(above).get("__module__")
            # A class can be made without a module name, or with another value.
            file = self.module_file(module) if type(module) is str else None
            if file is None:
                continue
            files[file] = None
            qualname = QUALNAME(above)
            if name := qualname.split(".")[-1].lstrip("_"):
                private.append((f"_{name}__", f"{file}:{qualname}", self.identifiers_of(file)))
        found = [self.identifiers_of(file) for file in files], private
        self.spellings[id(cls)] = (weakref.ref(cls), found)
        return found

    def identifiers_of(self, rel):
        if rel not in self.identifiers:
            try:
                with open(os.path.join(self.src, rel), encoding="utf-8") as handle:
                    text = handle.read()
            except (OSError, UnicodeDecodeError):
                text = ""
            self.identifiers[rel] = set(IDENTIFIER.findall(text))
        return self.identifiers[rel]

    # ---- events

    def start(self, code, frame):
        key = self.key(code)
        if key is None:
            return False
        record = self.functions.setdefault(key, {"params": {}, "returns": []})
        count = code.co_argcount + code.co_kwonlyargcount
        flags = code.co_flags
        if flags & 0x04:  # CO_VARARGS
            count += 1
        if flags & 0x08:  # CO_VARKEYWORDS
            count += 1
        local = frame.f_locals
        for name in code.co_varnames[:count]:
            if name in local:
                add(record["params"].setdefault(name, []), self.name(local[name]))
        return True

    def returned(self, code, value, frame):
        key = self.key(code)
        if key is None:
            return False
        record = self.functions.setdefault(key, {"params": {}, "returns": []})
        add(record["returns"], self.name(value))
        # A method's object after the call: its attributes as changed.
        if code.co_argcount and frame is not None:
            first = frame.f_locals.get(code.co_varnames[0])
            if first is not None and self.project_file(type(first)) is not None:
                self.name(first)
        return True

    def yielded(self, code, value):
        key = self.key(code)
        if key is None:
            return False
        record = self.functions.setdefault(key, {"params": {}, "returns": []})
        add(record.setdefault("yields", []), self.name(value))
        return True

    def write(self, path):
        data = {
            "python": ".".join(str(p) for p in sys.version_info[:3]),
            "functions": self.functions,
            "classes": self.classes,
        }
        # A surrogate (the name of a file that is not UTF-8) is written out
        # as the text `\\udcff`: Rust refuses its escape, and the whole
        # record with it (issue #135).
        text = json.dumps(data, sort_keys=True, ensure_ascii=False)
        with open(path, "w", encoding="utf-8") as handle:
            handle.write(re.sub("[\ud800-\udfff]", lambda m: f"\\\\u{ord(m[0]):04x}", text))


def add(names, name):
    if name not in names and len(names) < MAX_NAMES:
        names.append(name)
        names.sort()


def main(argv):
    if sys.version_info < (3, 12):
        print("observe.py: Python 3.12 or newer is needed (sys.monitoring)", file=sys.stderr)
        sys.exit(2)
    if len(argv) < 4:
        print("usage: observe.py <src> <record> <script> [args...]", file=sys.stderr)
        sys.exit(2)
    src = os.path.realpath(argv[1])
    record_path = os.path.join(os.getcwd(), argv[2])
    script = argv[3]
    entry = os.path.relpath(os.path.realpath(script), src).replace(os.sep, "/")
    entry_module = entry[:-3].replace("/", ".") if entry.endswith(".py") else "__main__"
    recorder = Recorder(src, entry_module)
    atexit.register(recorder.write, record_path)

    monitoring = sys.monitoring
    tool = monitoring.PROFILER_ID
    monitoring.use_tool_id(tool, "rustport-observe")
    events = monitoring.events

    def on_start(code, offset):
        if not recorder.start(code, sys._getframe(1)):
            return monitoring.DISABLE
        return None

    def on_return(code, offset, value):
        if not recorder.returned(code, value, sys._getframe(1)):
            return monitoring.DISABLE
        return None

    def on_yield(code, offset, value):
        if not recorder.yielded(code, value):
            return monitoring.DISABLE
        return None

    monitoring.register_callback(tool, events.PY_START, on_start)
    monitoring.register_callback(tool, events.PY_RETURN, on_return)
    monitoring.register_callback(tool, events.PY_YIELD, on_yield)
    monitoring.set_events(tool, events.PY_START | events.PY_RETURN | events.PY_YIELD)

    sys.argv = [script] + argv[4:]
    sys.path[0] = os.path.dirname(os.path.realpath(script))
    runpy.run_path(script, run_name="__main__")


if __name__ == "__main__":
    main(sys.argv)
