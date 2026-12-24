"""Functions as values (issue #158): kept in a table, a dict, a field, a list
and another function, or only called."""

from dataclasses import dataclass, field
from typing import Callable, Optional


@dataclass
class Store:
    items: list[str] = field(default_factory=list)
    done: int = 0


def add(store: Store, args: list[str]) -> str:
    if not args:
        raise ValueError("nothing to add")
    store.items.append(args[0])
    return f"added {args[0]}"


def show(store: Store, args: list[str]) -> str:
    return ",".join(store.items)


# Typed by the hints of its functions.
COMMANDS = {"add": add, "list": show}
extra: dict[str, Callable[[Store, list[str]], str]] = {}


def register(name: str, run: Callable[[Store, list[str]], str]) -> None:
    extra[name] = run


def finish(store: Store, args: list[str]) -> str:
    store.done += 1
    return f"done {store.done}"


def dispatch(store: Store, line: str) -> str:
    name, *args = line.split(" ")
    run = COMMANDS.get(name) or extra.get(name)
    if run is None:
        return f"unknown: {name}"
    return run(store, args)


class Emitter:
    def __init__(self) -> None:
        self.handlers: dict[str, list[Callable[[int], None]]] = {}
        self.any: Optional[Callable[[str], None]] = None

    def on(self, name: str, handler: Callable[[int], None]) -> None:
        self.handlers.setdefault(name, []).append(handler)

    def off(self, name: str, handler: Callable[[int], None]) -> None:
        self.handlers[name].remove(handler)

    def on_any(self, handler: Callable[[str], None]) -> None:
        self.any = handler

    def emit(self, name: str, value: int) -> None:
        if self.any is not None:
            self.any(name)
        for handler in self.handlers.get(name, []):
            handler(value)


class Retry:
    def __init__(self, times: int, work: Callable[[int], bool], on_fail: Optional[Callable[[int], None]] = None) -> None:
        self.times = times
        self._work = work
        self.on_fail = on_fail

    def run(self) -> int:
        for i in range(self.times):
            if self._work(i):
                return i
            if self.on_fail:
                self.on_fail(i)
        return -1


@dataclass
class Rule:
    name: str
    test: Callable[[str], bool]


def compose(f: Callable[[int], int], g: Callable[[int], int]) -> Callable[[int], int]:
    return lambda n: g(f(n))


def thrice(f: Callable[[int], int]) -> Callable[[int], int]:
    """Kept because `compose` keeps what it is given."""
    return compose(f, compose(f, f))


def count(items: list[int], keep: Callable[[int], bool]) -> int:
    """Only called: borrowed."""
    return len([n for n in items if keep(n)])


def ordered(items: list[int], key: Callable[[int], int]) -> list[int]:
    return sorted(items, key=key)


def main() -> None:
    store = Store()
    register("count", lambda s, a: str(len(s.items)))
    register("finish", finish)
    for line in ["add milk", "add eggs", "list", "count", "finish", "finish", "x"]:
        print(dispatch(store, line))
    try:
        dispatch(store, "add")
    except ValueError as e:
        print(e)

    log: list[str] = []

    def second(n: int) -> None:
        log.append(f"second {n}")

    emitter = Emitter()
    emitter.on("tick", lambda n: log.append(f"tick {n}"))
    emitter.on("tick", second)
    emitter.on_any(lambda name: log.append(f"any {name}"))
    emitter.emit("tick", 1)
    emitter.off("tick", second)
    emitter.emit("tick", 2)
    print("; ".join(log))

    failed: list[int] = []
    print(Retry(5, lambda i: i == 2, failed.append).run(), failed, Retry(1, lambda i: False).run())
    for rule in [Rule("long", lambda s: len(s) > 3), Rule("a", lambda s: s.startswith("a"))]:
        print(rule.name, rule.test("apple"))
    print(compose(lambda n: n + 1, lambda n: n * 10)(4), thrice(lambda n: n * 2)(1))
    print(count([1, 2, 3], lambda n: n > 1), ordered([1, 3, 2], lambda n: -n))


if __name__ == "__main__":
    main()
