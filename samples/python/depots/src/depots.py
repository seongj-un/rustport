"""The computing core of depots: stops and depots on a plane as records (a
frozen dataclass with slots, NamedTuples, a dataclass of them), and the
methods that assign every stop to its nearest depot and move each depot to
the weighted centre of its stops."""

from dataclasses import dataclass, field
from typing import NamedTuple


@dataclass(frozen=True, slots=True)
class Point:
    x: float
    y: float

    def dist2(self, other: "Point") -> float:
        dx = self.x - other.x
        dy = self.y - other.y
        return dx * dx + dy * dy

    @property
    def manhattan(self) -> float:
        return abs(self.x) + abs(self.y)

    @staticmethod
    def parse(text: str) -> "Point":
        parts = text.split(",")
        if len(parts) != 2:
            raise ValueError(f"좌표는 x,y 꼴이어야 합니다: {text}")
        return Point(float(parts[0]), float(parts[1]))

    @classmethod
    def origin(cls) -> "Point":
        return cls(0.0, 0.0)


class Stop(NamedTuple):
    name: str
    at: Point
    weight: int


class Assignment(NamedTuple):
    stop: int
    depot: int
    d2: float


@dataclass
class Plan:
    depots: list[Point]
    stops: list[Stop] = field(default_factory=list)

    def assign(self) -> list[Assignment]:
        """Each stop's nearest depot (the first one on a tie)."""
        out = []
        for i, stop in enumerate(self.stops):
            best = 0
            best_d2 = stop.at.dist2(self.depots[0])
            for j in range(1, len(self.depots)):
                d2 = stop.at.dist2(self.depots[j])
                if d2 < best_d2:
                    best = j
                    best_d2 = d2
            out.append(Assignment(i, best, best_d2))
        return out

    def cost(self) -> float:
        """The weighted sum of squared distances to the assigned depots."""
        total = 0.0
        for a in self.assign():
            total += a.d2 * self.stops[a.stop].weight
        return total

    def refine(self, rounds: int) -> "Plan":
        """At most `rounds` moves of every depot to the weighted centre of
        its stops (a depot without stops stays), stopping when none moves."""
        if rounds < 0:
            raise ValueError("rounds는 0 이상이어야 합니다")
        depots = list(self.depots)
        for _ in range(rounds):
            plan = Plan(depots, self.stops)
            sx = [0.0] * len(depots)
            sy = [0.0] * len(depots)
            sw = [0] * len(depots)
            for a in plan.assign():
                stop = self.stops[a.stop]
                sx[a.depot] += stop.at.x * stop.weight
                sy[a.depot] += stop.at.y * stop.weight
                sw[a.depot] += stop.weight
            moved = []
            for j in range(len(depots)):
                if sw[j] == 0:
                    moved.append(depots[j])
                else:
                    moved.append(Point(sx[j] / sw[j], sy[j] / sw[j]))
            if moved == depots:
                break
            depots = moved
        return Plan(depots, list(self.stops))

    def add_stop(self, stop: Stop) -> None:
        self.stops.append(stop)

    def heaviest_first(self) -> list[str]:
        """The stop names, heaviest first (by name on a tie). It sorts the
        plan's own list through another name: only a run sees that."""
        stops = self.stops
        stops.sort(key=lambda s: (-s.weight, s.name))
        return [s.name for s in stops]


class Ledger:
    """What the run did, for the last line (not a record: its own
    `__init__`)."""

    def __init__(self) -> None:
        self.events: list[str] = []

    def note(self, text: str) -> None:
        self.events.append(text)

    def summary(self) -> str:
        return " / ".join(self.events)
