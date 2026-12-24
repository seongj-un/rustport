"""Type parameters no field uses: rustc refuses such a struct (E0392)."""

from dataclasses import dataclass
from typing import Generic, TypeVar

T = TypeVar("T")
K = TypeVar("K")


@dataclass
class Event(Generic[T]):
    name: str
    size: int = 1


@dataclass
class Tag(Generic[K, T]):
    label: str


def describe(event: Event[int], tag: Tag[str, int]) -> str:
    return f"{event.name}/{event.size} {tag.label}"


if __name__ == "__main__":
    print(describe(Event("open"), Tag("a")))
    print(describe(Event("shut", 3), Tag("b")))
