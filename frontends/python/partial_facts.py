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
import json
import os
import sys

MAX_FILE_BYTES = 1 << 20
MAX_FILES = 5000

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
        for root, dirs, files in os.walk(self.src, followlinks=False):
            dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d != "__pycache__"
                             and not os.path.islink(os.path.join(root, d)))
            for name in sorted(files):
                if not name.endswith(".py"):
                    continue
                path = os.path.join(root, name)
                rel = os.path.relpath(path, self.src).replace(os.sep, "/")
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
        self.bindings = {}    # local -> ("module", dotted) | ("from", dotted, name) | ("external", root)
        # local -> (dotted module, None) for `import x [as y]`, (module, name)
        # for `from x import name [as y]` of outside modules.
        self.imported = {}
        for node in tree.body:
            self.top(project, node)

    def top(self, project, node):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            self.functions[node.name] = node
        elif isinstance(node, ast.ClassDef):
            self.classes[node.name] = node
        elif isinstance(node, ast.Import):
            for alias in node.names:
                if alias.asname:
                    self.bind_module(project, alias.asname, alias.name)
                    self.imported[alias.asname] = (alias.name, None)
                else:
                    top = alias.name.split(".")[0]
                    self.bind_module(project, top, top)
                    self.imported[top] = (top, None)
        elif isinstance(node, ast.ImportFrom):
            dotted = project.resolve(self.rel, node.module, node.level)
            for alias in node.names:
                if alias.name == "*":
                    continue
                local = alias.asname or alias.name
                if dotted is not None and (node.level > 0 or dotted in project.packages):
                    self.bindings[local] = ("from", dotted, alias.name)
                else:
                    self.bindings[local] = ("external", (node.module or "").split(".")[0])
                    self.imported[local] = (node.module or "", alias.name)
        elif isinstance(node, (ast.Assign, ast.AnnAssign, ast.AugAssign)):
            targets = node.targets if isinstance(node, ast.Assign) else [node.target]
            for target in targets:
                for name in stored_names(target):
                    self.state[name] = self.state.get(name, 0) + (2 if isinstance(node, ast.AugAssign) else 1)
        elif isinstance(node, (ast.If, ast.Try, ast.With, ast.For, ast.While)):
            # Names bound under a top-level `if` or `try` (fallback imports,
            # `if TYPE_CHECKING:`) are module names too.
            for child in ast.iter_child_nodes(node):
                if isinstance(child, ast.stmt):
                    self.top(project, child)
            for handler in getattr(node, "handlers", []):
                for child in handler.body:
                    self.top(project, child)

    def bind_module(self, project, local, dotted):
        if dotted in project.packages:
            self.bindings[local] = ("module", dotted)
        else:
            self.bindings[local] = ("external", dotted.split(".")[0])


def stored_names(target):
    if isinstance(target, ast.Name):
        yield target.id
    elif isinstance(target, (ast.Tuple, ast.List)):
        for element in target.elts:
            yield from stored_names(element)
    elif isinstance(target, ast.Starred):
        yield from stored_names(target.value)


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


QUIET_STATEMENTS = (ast.Import, ast.ImportFrom, ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef,
                    ast.Pass, ast.Global, ast.Nonlocal, ast.Delete) \
    + ((ast.TypeAlias,) if hasattr(ast, "TypeAlias") else ())
RUNNING_STATEMENTS = (ast.For, ast.AsyncFor, ast.While, ast.With, ast.AsyncWith, ast.Raise)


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

    def resolve_chain(self, module, root, attrs):
        """What `root.attrs...` names in `module`: ("function", rel, name),
        ("class", rel, name), ("state", rel, name), ("module", dotted),
        ("external", root) or None, and how many attributes that took."""
        binding = module.bindings.get(root)
        if binding is None:
            if root in module.functions:
                return ("function", module.rel, root), 0
            if root in module.classes:
                return ("class", module.rel, root), 0
            if root in module.state:
                return ("state", module.rel, root), 0
            return None, 0
        if binding[0] == "external":
            return ("external", binding[1]), 0
        if binding[0] == "module":
            dotted = binding[1]
        else:
            _, base, name = binding
            if f"{base}.{name}" in self.project.packages:
                dotted = f"{base}.{name}"
            else:
                rel = self.project.by_module.get(base)
                return (self.member(rel, name, 0) if rel else None), 0
        for i, attr in enumerate(attrs):
            if f"{dotted}.{attr}" in self.project.packages:
                dotted = f"{dotted}.{attr}"
                continue
            rel = self.project.by_module.get(dotted)
            return (self.member(rel, attr, 0) if rel else None), i + 1
        return ("module", dotted), len(attrs)

    def member(self, rel, name, depth):
        target = self.modules.get(rel)
        if target is None:
            return None
        if name in target.functions:
            return ("function", rel, name)
        if name in target.classes:
            return ("class", rel, name)
        if name in target.state:
            return ("state", rel, name)
        if name in target.bindings and depth < 8:
            # A name the module imported (a re-export): follow it.
            binding = target.bindings[name]
            if binding[0] == "from":
                base_rel = self.project.by_module.get(binding[1])
                if f"{binding[1]}.{binding[2]}" in self.project.packages:
                    return ("module", f"{binding[1]}.{binding[2]}")
                return self.member(base_rel, binding[2], depth + 1) if base_rel else None
            if binding[0] == "module":
                return ("module", binding[1])
            return ("external", binding[1])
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
        `from bisect import insort; insort(xs, x)`), as a receiver."""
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
        if found and found[1] in MUTATING_FUNCTIONS.get(found[0], ()):
            out = out + [(node.args[0], True)]
        return out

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
            if isinstance(stmt, RUNNING_STATEMENTS):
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
            return stmt.lineno
        return None

    # ---- the first pass: module state some code changes

    def collect_changes(self):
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
                    out.append(self.function(module, node, node.name, False))
                elif isinstance(node, ast.ClassDef):
                    for child in node.body:
                        if isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef)):
                            out.append(self.function(module, child, f"{node.name}.{child.name}", True))
        return out

    def function(self, module, func, qualname, method):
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
        nested = generator = False
        calls, classes, external, builtins_used = set(), set(), set(), set()
        reads_state, writes_state, mutated = set(), set(), set()
        for name in declared:
            writes_state.add(f"{module.rel}:{name}")
        seen = set()
        for stmt in func.body:
            for node in ast.walk(stmt):
                if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda, ast.ClassDef)):
                    nested = True
                elif isinstance(node, (ast.Yield, ast.YieldFrom)):
                    generator = True
                if isinstance(node, ast.AugAssign) and isinstance(node.target, ast.Name) \
                        and node.target.id in param_names and node.target.id not in immutable:
                    mutated.add(node.target.id)
                for target, receiver in self.changes(module, node, local):
                    root = target
                    while isinstance(root, (ast.Attribute, ast.Subscript)):
                        root = root.value
                    if isinstance(root, ast.Name) and root.id in param_names \
                            and (receiver or not isinstance(target, ast.Name)):
                        mutated.add(root.id)
                    found = self.changed_through(module, target, receiver, local)
                    if found:
                        writes_state.add(f"{found[0]}:{found[1]}")
                if isinstance(node, ast.Call):
                    chain = dotted_chain(node.func, seen)
                    if isinstance(node.func, ast.Attribute):
                        seen.add(id(node.func))
                    if chain is None or chain[0] in local:
                        continue
                    found, used = self.resolve_chain(module, chain[0], chain[1])
                    if found is None:
                        if not chain[1] and chain[0] in BUILTIN_NAMES:
                            builtins_used.add(chain[0])
                    elif found[0] == "function" and used == len(chain[1]):
                        calls.add(f"{found[1]}:{found[2]}")
                    elif found[0] == "class":
                        classes.add(f"{found[1]}:{found[2]}")
                    elif found[0] == "external":
                        external.add(found[1])
                    elif found[0] == "state":
                        reads_state.add(f"{found[1]}:{found[2]}")
                elif isinstance(node, ast.Attribute) and isinstance(node.ctx, ast.Load):
                    if id(node) in seen:
                        continue
                    chain = dotted_chain(node, seen)
                    if chain is None or chain[0] in local:
                        continue
                    found, _ = self.resolve_chain(module, chain[0], chain[1])
                    if found and found[0] == "state":
                        reads_state.add(f"{found[1]}:{found[2]}")
                    elif found and found[0] == "external":
                        external.add(found[1])
                    elif found and found[0] == "class":
                        classes.add(f"{found[1]}:{found[2]}")
                elif isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load) and node.id not in local:
                    found, _ = self.resolve_chain(module, node.id, [])
                    if found is None:
                        if node.id in BUILTIN_NAMES:
                            builtins_used.add(node.id)
                    elif found[0] == "state":
                        reads_state.add(f"{found[1]}:{found[2]}")
                    elif found[0] == "external":
                        external.add(found[1])
                    elif found[0] == "class":
                        classes.add(f"{found[1]}:{found[2]}")
        return {
            "id": f"{module.rel}:{qualname}",
            "file": module.rel,
            "name": func.name,
            "qualname": qualname,
            "line": func.lineno,
            "code_line": code_line,
            "end_line": func.end_lineno,
            "lines": func.end_lineno - code_line + 1,
            "decorators": [ast.unparse(d) for d in func.decorator_list],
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
            "writes_state": sorted(writes_state),
            "mutated_params": sorted(mutated),
            "return_shapes": return_shapes(func),
        }


def scope_names(func):
    """The names `func` declares `global`/`nonlocal`, and every other name
    bound inside it (parameters, assignments, imports, nested definitions,
    comprehension and handler names): local, so never module state."""
    declared = set()
    local = {a.arg for a in all_args(func.args)}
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
            elif isinstance(node, (ast.Import, ast.ImportFrom)):
                for alias in node.names:
                    local.add((alias.asname or alias.name).split(".")[0])
            elif isinstance(node, ast.arg):
                local.add(node.arg)
            elif isinstance(node, ast.ExceptHandler) and node.name:
                local.add(node.name)
    return declared, local


def main(argv):
    if len(argv) != 2:
        print("usage: partial_facts.py <src>", file=sys.stderr)
        return 2
    project = Project(os.path.realpath(argv[1]))
    project.read()
    facts = Facts(project)
    facts.collect_changes()
    functions = facts.functions()
    changed = {f"{rel}:{name}" for rel, name in facts.changed_state}
    for function in functions:
        function["reads_changing_state"] = sorted(s for s in function["reads_state"] if s in changed)
    out = {
        "python": ".".join(str(p) for p in sys.version_info[:3]),
        "modules": sorted(project.files),
        # Per module, the first line that runs code at import (suggest
        # leaves out the functions of an entry script with one: the
        # function comparison imports the script).
        "runs_at_import": {rel: line for rel, tree in sorted(project.files.items())
                           if (line := facts.runs_at_import(facts.modules[rel], tree.body)) is not None},
        "functions": functions,
        "errors": project.errors,
    }
    json.dump(out, sys.stdout, sort_keys=True)
    sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
