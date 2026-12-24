"""Base classes that are calls: the fields of a named tuple, and a base the
rules cannot know, which the notes have to name."""

from collections import namedtuple
from typing import NamedTuple


def plain_base():
    return object


class Item(NamedTuple("Item", [("name", str), ("price", float), ("count", int)])):
    __slots__ = ()

    def cost(self) -> float:
        return self.price * self.count


class Point(namedtuple("Point", ["x", "y"], defaults=[0])):
    def total(self) -> int:
        return self.x + self.y


class Other(plain_base()):
    pass


def bill(items: list[Item]) -> float:
    return sum(item.cost() for item in items)


if __name__ == "__main__":
    print(f"{bill([Item('pen', 1.5, 4), Item('ink', 7.25, 1)]):.2f}")
    print(Point(3).total(), Point(1, 2).total(), type(Other()).__name__)
