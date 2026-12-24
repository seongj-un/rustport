"""Generic NamedTuples: `json.dumps` writes each as a list of its fields."""

import json
from typing import Generic, NamedTuple, TypeVar

T = TypeVar("T")


class Entry(NamedTuple, Generic[T]):
    name: str
    value: T


class Mark(NamedTuple, Generic[T]):
    label: str
    size: int = 1


class Plain(NamedTuple):
    label: str
    size: int


def entry_json(entry: Entry[int]) -> str:
    return json.dumps(entry)


def mark_json(mark: Mark[str]) -> str:
    return json.dumps({"mark": mark})


def plain_json(plain: Plain) -> str:
    return json.dumps(plain)


if __name__ == "__main__":
    print(entry_json(Entry("c", 3)))
    print(mark_json(Mark("a")))
    print(plain_json(Plain("b", 2)))
