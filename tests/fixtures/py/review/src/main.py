import csv
import sys
from typing import TextIO

from store import AppError, Line, Pair, Service, Store

VERBOSE = False
COUNT = 0
LIMIT = 3
PRICES = {"a": 1, "b": 2}


def log(msg: str) -> None:
    if VERBOSE:
        print(msg, file=sys.stderr)


def run(path: str) -> int:
    store = Store(path)
    store.load()
    return len(store.items)


def refresh_all(services: list[Service]) -> None:
    for s in services:
        s.refresh()


def poke(thing) -> None:
    thing.load()


def count_rows(source: TextIO) -> int:
    reader = csv.DictReader(source)
    n = 0
    for _row in reader:
        n += 1
    return n


def price(name: str) -> int:
    return PRICES[name]


def share(total: int, people: int) -> int:
    return total // people


def lookup(name: str) -> int:
    try:
        return price(name)
    except KeyError:
        return -1


def split(total: int, people: int) -> int:
    try:
        return share(total, people)
    except ZeroDivisionError:
        return 0


def read_or_empty(path: str) -> str:
    try:
        with open(path, encoding="utf-8") as f:
            return f.read()
    except IOError:
        return ""


def main() -> int:
    global VERBOSE
    VERBOSE = "-v" in sys.argv
    log(f"limit {LIMIT}")
    line = Line(2, 1.5)
    pair = Pair("a,b")
    print(line.total, pair.left, lookup("c"), split(1, 0), read_or_empty("x"))
    try:
        return run(sys.argv[1] if len(sys.argv) > 1 else "")
    except AppError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1


COUNT += 1

if __name__ == "__main__":
    sys.exit(main())
