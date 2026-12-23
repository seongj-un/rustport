"""Types that hold themselves: a search tree of dataclasses, a linked list of
plain classes, two dataclasses that hold each other, a class with a callback,
an exception with a cause, and an alias of itself."""

import json
from dataclasses import dataclass
from typing import Callable, TypeAlias

Nest: TypeAlias = "dict[str, Nest]"


@dataclass
class Tree:
    value: int
    left: "Tree | None" = None
    right: "Tree | None" = None


def insert(tree: Tree | None, value: int) -> Tree:
    if tree is None:
        return Tree(value)
    if value < tree.value:
        tree.left = insert(tree.left, value)
    elif value > tree.value:
        tree.right = insert(tree.right, value)
    return tree


def walk(tree: Tree | None, out: list[int]) -> None:
    if tree is None:
        return
    walk(tree.left, out)
    out.append(tree.value)
    walk(tree.right, out)


def remove(tree: Tree | None, value: int) -> Tree | None:
    if tree is None:
        return None
    if value < tree.value:
        tree.left = remove(tree.left, value)
        return tree
    if value > tree.value:
        tree.right = remove(tree.right, value)
        return tree
    if tree.left is None:
        return tree.right
    if tree.right is None:
        return tree.left
    least = tree.right
    while least.left is not None:
        least = least.left
    tree.value = least.value
    tree.right = remove(tree.right, least.value)
    return tree


class ListNode:
    def __init__(self, value: str, next: "ListNode | None" = None) -> None:
        self.value: str = value
        self.next: ListNode | None = next


class LinkedList:
    def __init__(self) -> None:
        self.head: ListNode | None = None
        self.size: int = 0

    def append(self, value: str) -> None:
        self.size += 1
        if self.head is None:
            self.head = ListNode(value)
            return
        at = self.head
        while at.next is not None:
            at = at.next
        at.next = ListNode(value)

    def push_front(self, value: str) -> None:
        self.size += 1
        self.head = ListNode(value, self.head)

    def remove(self, value: str) -> bool:
        before: ListNode | None = None
        at = self.head
        while at is not None:
            if at.value == value:
                if before is None:
                    self.head = at.next
                else:
                    before.next = at.next
                self.size -= 1
                return True
            before = at
            at = at.next
        return False

    def values(self) -> list[str]:
        out: list[str] = []
        at = self.head
        while at is not None:
            out.append(at.value)
            at = at.next
        return out


@dataclass
class Step:
    name: str
    body: "Block | None" = None


@dataclass
class Block:
    first: Step
    rest: "Block | None" = None


def names(block: Block) -> list[str]:
    out = [block.first.name]
    if block.first.body is not None:
        out.extend(names(block.first.body))
    if block.rest is not None:
        out.extend(names(block.rest))
    return out


class Task:
    def __init__(self, run: Callable[[int], int]) -> None:
        self.run: Callable[[int], int] = run
        self.after: Task | None = None


class Failure(Exception):
    def __init__(self, message: str, cause: "Failure | None" = None) -> None:
        super().__init__(message)
        self.cause: Failure | None = cause


def describe(failure: Failure) -> str:
    if failure.cause is None:
        return str(failure)
    return f"{failure} <- {describe(failure.cause)}"


def depth(nest: Nest) -> int:
    most = 0
    for inner in nest.values():
        most = max(most, depth(inner))
    return most + 1


def main() -> None:
    tree: Tree | None = None
    for value in [50, 30, 70, 20, 40, 60, 80, 30]:
        tree = insert(tree, value)
    out: list[int] = []
    walk(tree, out)
    print(out)
    for value in [20, 50, 99]:
        tree = remove(tree, value)
    out = []
    walk(tree, out)
    print(out)

    words = LinkedList()
    for word in ["a", "b", "c"]:
        words.append(word)
    words.push_front("z")
    print(words.remove("b"), words.remove("q"), words.values(), words.size)

    leaf = Block(Step("leaf"))
    print(names(Block(Step("top", leaf), leaf)))
    print(Task(lambda n: n + 1).run(1))
    print(describe(Failure("outer", Failure("inner"))))
    nest: Nest = {"a": {}, "b": {"c": {}}}
    print(depth(nest), json.dumps(nest))


if __name__ == "__main__":
    main()
