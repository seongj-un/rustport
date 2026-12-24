"""Every way a small program calls sum(): the comment says what it adds."""

import sys
from collections import Counter
from dataclasses import dataclass

RATES = [0.1, 0.2, 0.3]
SIZES = (1, 2, 3)
bonus = 0


@dataclass
class Entry:
    name: str
    qty: int
    price: float

    def cost(self) -> float:
        return self.qty * self.price

    def units(self) -> int:
        return self.qty


def rates() -> float:
    return sum(RATES)  # floats


def sizes() -> int:
    return sum(SIZES)  # ints


def value(entries: list[Entry]) -> float:
    return sum(e.qty * e.price for e in entries)  # floats


def quantity(entries: list[Entry]) -> int:
    return sum(e.qty for e in entries)  # ints


def costs(entries: list[Entry]) -> float:
    return sum([e.cost() for e in entries], 0.5)  # floats


def units(entries: list[Entry]) -> int:
    return sum(e.units() for e in entries) + sum(1 for e in entries if e.price > 1)  # ints


def average(entries: list[Entry]) -> float:
    return sum(e.price for e in entries) / len(entries)  # floats


def words(text: str) -> int:
    counts = Counter(text.split())
    lengths = {w: len(w) for w in counts}
    return sum(counts.values()) + sum(n * len(w) for w, n in counts.items()) + len(lengths)  # not known: a Counter may hold floats


def started(xs: list[int]) -> float:
    return sum(xs, 0.5)  # floats: the start is one


def joined(rows: list[list[int]]) -> list[int]:
    return sum(rows, [])  # lists


def halves(xs: list[int]) -> float:
    return sum(x / 2 for x in xs)  # floats


def changed(xs: list[int]) -> float:
    step = 1
    step = step * 0.5
    return sum(step for _ in xs)  # floats: step is bound twice


def loop(xs: list[int]) -> int:
    n = 0
    for x in xs:
        n += x
    return sum([n, 1])  # ints


def with_bonus(xs: list[int]) -> float:
    return sum(bonus for _ in xs)  # not known: another function changes it


def set_bonus() -> None:
    global bonus
    bonus = 0.25


def each(rows: list[list[float]]) -> list[float]:
    return list(map(sum, rows))  # not known: called by map


def own(xs: list[float]) -> float:
    sum = 0.0
    for x in xs:
        sum += x
    return sum  # a variable, not the built-in


def main() -> None:
    entries = [Entry("a", 3, 0.1), Entry("b", 2, 0.2), Entry("c", 1, 1.3)]
    set_bonus()
    print(rates(), sizes(), value(entries), quantity(entries), costs(entries), units(entries), average(entries))
    print(words("a bb a"), started([1, 2]), joined([[1], [2]]), halves([1, 2]), changed([1, 2, 3]))
    print(loop([1, 2]), with_bonus([1, 2, 3]), each([[0.1, 0.2, 0.3], []]), own([0.1, 0.2, 0.3]))


if __name__ == "__main__":
    sys.exit(main())
