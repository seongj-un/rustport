"""Shapes from the PR #7 review: classes holding runtime values, a
dataclass with __post_init__ and one with its own __init__, methods that
raise reached through locals and attributes."""

import csv
from collections import defaultdict
from dataclasses import dataclass, field
from pathlib import Path
from typing import TextIO


class AppError(Exception):
    pass


class InputError(AppError):
    """An exception class with a field that is not plain (a path)."""

    def __init__(self, path: Path, msg: str) -> None:
        super().__init__(msg)
        self.path = path


class Report:
    """A class holding CSV readers and writers and a defaultdict."""

    def __init__(self, source: TextIO, out: TextIO) -> None:
        self.rows: csv.DictReader = csv.DictReader(source)
        self.writer: csv.DictWriter = csv.DictWriter(out, fieldnames=["name", "total"])
        self.groups: defaultdict[str, list[str]] = defaultdict(list)

    def write(self, name: str, total: int) -> None:
        self.writer.writerow({"name": name, "total": str(total)})


class Store:
    def __init__(self, path: str) -> None:
        self.path = path
        self.items: list[str] = []

    def load(self) -> None:
        if not self.path:
            raise AppError("no path")
        self.items.append(self.path)


class Service:
    def __init__(self, store: Store) -> None:
        self.store = store

    def refresh(self) -> None:
        self.store.load()


@dataclass
class Line:
    qty: int
    price: float
    total: float = field(init=False)

    def __post_init__(self) -> None:
        if self.qty < 0:
            raise ValueError("negative quantity")
        self.total = self.qty * self.price


@dataclass
class Qty:
    """__post_init__ that only checks: the parameters are still the
    fields, but the constructor must run it."""

    n: int

    def __post_init__(self) -> None:
        if self.n < 0:
            raise ValueError("negative")


@dataclass
class Pair:
    left: str
    right: str

    def __init__(self, both: str) -> None:
        self.left, self.right = both.split(",", 1)
