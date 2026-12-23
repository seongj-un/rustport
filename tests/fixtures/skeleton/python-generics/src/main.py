"""Type variables, `OrderedDict` and `float("-inf")` (issue #161)."""

import sys
from collections import OrderedDict
from typing import Generic, TypeVar

from kinds import K, V, Pair, Total

T = TypeVar("T")

FARTHEST = float("inf")


class Stack(Generic[T]):
    def __init__(self) -> None:
        self.items: list[T] = []

    def push(self, item: T) -> None:
        self.items.append(item)

    def pop(self) -> T | None:
        return self.items.pop() if self.items else None


class Cache(Generic[K, V]):
    """Forgets the key used longest ago."""

    def __init__(self, capacity: int) -> None:
        self.capacity = capacity
        self.data: OrderedDict[K, V] = OrderedDict()

    def get(self, key: K) -> V | None:
        if key not in self.data:
            return None
        self.data.move_to_end(key)
        return self.data[key]

    def put(self, key: K, value: V) -> None:
        self.data[key] = value
        self.data.move_to_end(key)
        if len(self.data) > self.capacity:
            self.data.popitem(last=False)

    def keys(self) -> list[K]:
        return list(self.data)


class Shelf(Generic[K]):
    """A key only through the class it holds."""

    def __init__(self, cache: Cache[K, int]) -> None:
        self.cache = cache


class Stats:
    def __init__(self) -> None:
        self.best: float = float("-inf")
        self.worst = float("inf")

    def add(self, value: float) -> None:
        self.best = max(self.best, value)
        self.worst = min(self.worst, value)


def oldest(order: OrderedDict[str, int]) -> str:
    key, _ = order.popitem(last=False)
    return key


def first(items: list[T]) -> T:
    return items[0]


def size(stack: Stack) -> int:
    return len(stack.items)


def main() -> None:
    words = sys.argv[1:] or ["b", "a", "b", "c", "d", "a"]
    stack: Stack[str] = Stack()
    cache: Cache[str, int] = Cache(3)
    stats = Stats()
    order: OrderedDict[str, int] = OrderedDict()
    for i, word in enumerate(words):
        stack.push(word)
        found = cache.get(word)
        cache.put(word, (found or 0) + 1)
        stats.add(i / 2)
        order[word] = i
    print(cache.keys(), Shelf(cache).cache.get(words[-1]))
    print(stack.pop(), size(stack), first(words))
    print(stats.best, stats.worst, FARTHEST > stats.best)
    print(oldest(order), list(order.items()))
    pair = Pair("x", 1).swap(2)
    print(pair.key, pair.value)
    total: Total[int] = Total()
    total.add(3)
    print(total.seen)


if __name__ == "__main__":
    main()
