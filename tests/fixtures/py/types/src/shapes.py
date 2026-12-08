"""Type hints of every kind the frontend reads."""

from collections import Counter, defaultdict
from collections.abc import Callable, Iterator
from enum import Enum, IntEnum
from typing import Literal, Optional, TypeAlias

Color = Literal["red", "green"]
Point: TypeAlias = tuple[float, float]
Table = dict[str, list[int]]

LIMIT = 3
RATE = 0.5
NAME = "shapes"
DEBUG = False
SIZES = [1, 2, 3]
UNITS = {"cm": 1.0, "m": 100.0}


class Kind(Enum):
    ROUND = "round"
    SQUARE = "square"


class Level(IntEnum):
    LOW = 1
    HIGH = 2


def area(width: float, height: float = 1.0) -> float:
    return width * height


def label(name: str, color: Color = "red", *, upper: bool = False) -> str:
    return name.upper() if upper else name


def pick(xs: list[int], default: Optional[int] = None) -> int | None:
    return xs[0] if xs else default


def scale(points: list[Point], by: float) -> list[Point]:
    return [(x * by, y * by) for x, y in points]


def total(*values: int, **weights: float) -> float:
    return sum(values) + sum(weights.values())


def count_words(words: list[str]) -> Counter[str]:
    return Counter(words)


def group(rows: list[tuple[str, int]]) -> defaultdict[str, list[int]]:
    out: defaultdict[str, list[int]] = defaultdict(list)
    for key, value in rows:
        out[key].append(value)
    return out


def apply(f: Callable[[int], str], x: int) -> str:
    return f(x)


def countdown(n: int) -> Iterator[int]:
    while n > 0:
        yield n
        n -= 1


def unique(xs: list[str]) -> set[str]:
    return set(xs)


def table() -> Table:
    return {}


def kind_of(k: Kind, level: Level) -> str:
    return f"{k.value}:{level.value}"


def nothing() -> None:
    pass
