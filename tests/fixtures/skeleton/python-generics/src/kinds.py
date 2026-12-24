"""Type variables other modules import, and a generic class of its own."""

from typing import Generic, Hashable, TypeVar

K = TypeVar("K", bound=Hashable)
V = TypeVar("V")
N = TypeVar("N", int, float)


class Pair(Generic[K, V]):
    def __init__(self, key: K, value: V) -> None:
        self.key = key
        self.value = value

    def swap(self, value: V) -> "Pair[K, V]":
        return Pair(self.key, value)


class Total(Generic[N]):
    def __init__(self) -> None:
        self.seen: list[N] = []

    def add(self, n: N) -> None:
        self.seen.append(n)
