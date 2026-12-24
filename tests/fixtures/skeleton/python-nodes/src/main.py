"""Classes that hold themselves: a linked stack, a chain of tables whose key
is a type parameter, and a named tuple of a call (PR #172's review, issues
#154, #161)."""

import sys
from typing import Generic, NamedTuple, Optional, TypeVar

T = TypeVar("T")
K = TypeVar("K")
V = TypeVar("V")


class Node(Generic[T]):
    def __init__(self, data: T) -> None:
        self.data = data
        self.next: Node[T] | None = None


class LinkedStack(Generic[T]):
    def __init__(self) -> None:
        self.top: Node[T] | None = None
        self.size = 0

    def push(self, item: T) -> None:
        node = Node(item)
        node.next = self.top
        self.top = node
        self.size += 1

    def pop(self) -> T:
        if self.top is None:
            raise IndexError("pop from empty stack")
        node = self.top
        self.top = node.next
        self.size -= 1
        return node.data


class Scope(Generic[K, V]):
    def __init__(self, outer: "Scope[K, V] | None") -> None:
        self.values: dict[K, V] = {}
        self.outer: Scope[K, V] | None = outer

    def set(self, key: K, value: V) -> None:
        self.values[key] = value

    def find(self, key: K) -> V | None:
        if key in self.values:
            return self.values[key]
        return self.outer.find(key) if self.outer is not None else None


class Link(NamedTuple("Link", [("name", str), ("next", Optional["Link"])])):
    def path(self) -> str:
        return self.name if self.next is None else f"{self.name}/{self.next.path()}"


def main() -> None:
    stack: LinkedStack[str] = LinkedStack()
    for word in sys.argv[1:] or ["a", "b", "c"]:
        stack.push(word)
    print(stack.pop(), stack.pop(), stack.size)
    outer: Scope[str, int] = Scope(None)
    outer.set("x", 1)
    outer.set("y", 2)
    inner: Scope[str, int] = Scope(outer)
    inner.set("y", 3)
    print(inner.find("x"), inner.find("y"), inner.find("z"))
    print(Link("a", Link("b", None)).path())


if __name__ == "__main__":
    main()
