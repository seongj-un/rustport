"""Exceptions, changed arguments and module state, closures, comprehensions."""

import json
from pathlib import Path

SEEN: set[str] = set()
HISTORY: list[str] = []
ORDER = ["b", "a"]


def load(path: str) -> dict:
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def safe_load(path: str) -> dict | None:
    try:
        return load(path)
    except (OSError, ValueError):
        return None


def strict(text: str) -> int:
    try:
        return int(text)
    except ValueError:
        raise


def only_os(path: str) -> dict:
    try:
        return load(path)
    except OSError:
        return {}


def write(path: Path, text: str) -> None:
    path.write_text(text, encoding="utf-8")


def fill(xs: list[int]) -> None:
    xs.append(1)


def rename(rows: list[dict[str, str]]) -> None:
    for row in rows:
        row["name"] = row["name"].upper()


def total(xs: list[int]) -> int:
    copy = sorted(xs)
    copy.append(0)
    return sum(copy)


def first_word(line: str) -> str:
    parts = line.split(" ")
    parts.pop()
    return parts[0]


def remember(name: str) -> None:
    SEEN.add(name)


def log(entry: str) -> None:
    record = HISTORY
    record.append(entry)


def shadow(entry: str) -> list[str]:
    ORDER = [entry]
    ORDER.append(entry)
    return ORDER


def make_counter(start: int):
    count = start

    def step() -> int:
        nonlocal count
        count += 1
        return count

    return step


def squares(n: int) -> dict[int, int]:
    return {i: i * i for i in range(n) if i % 2 == 0}


def by_length(words: list[str]) -> list[str]:
    return sorted(words, key=lambda w: (len(w), w), reverse=True)


def untyped(a, b=2):
    return a + b


class Shop:
    """A method and a field named like the runtime's open, which writes no file."""

    def __init__(self) -> None:
        self.opened = 0

    def open(self) -> None:
        self.opened += 1


def open_twice(shop: Shop) -> int:
    shop.open()
    shop.open()
    return shop.opened
