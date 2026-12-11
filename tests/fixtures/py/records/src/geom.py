"""Record classes: a NamedTuple, a frozen dataclass with slots, and a plain
dataclass, with ordinary, static and class methods and a property."""

from dataclasses import dataclass, field
from typing import NamedTuple


class Pair(NamedTuple):
    i: int
    j: int
    d2: float = 0.0

    def key(self) -> tuple[int, int]:
        return (self.i, self.j)


@dataclass(frozen=True, slots=True)
class Point:
    x: float
    y: float

    def dist2(self, other: "Point") -> float:
        dx = self.x - other.x
        dy = self.y - other.y
        return dx * dx + dy * dy

    @property
    def norm2(self) -> float:
        return self.x * self.x + self.y * self.y

    @staticmethod
    def parse(text: str) -> "Point":
        a, b = text.split(",")
        return Point(float(a), float(b))

    @classmethod
    def origin(cls) -> "Point":
        return cls(0.0, 0.0)


@dataclass
class Cloud:
    label: str
    points: list[Point] = field(default_factory=list)

    def add(self, p: Point) -> None:
        self.points.append(p)

    def closest(self, k: int) -> list[Pair]:
        out = []
        for i in range(len(self.points)):
            for j in range(i + 1, len(self.points)):
                out.append(Pair(i, j, self.points[i].dist2(self.points[j])))
        out.sort(key=lambda p: (p.d2, p.i, p.j))
        return out[:k]


def total(points: list[Point]) -> float:
    return sum(p.norm2 for p in points)
