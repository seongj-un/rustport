"""Accounts numbered and listed by class attributes, codes by a module variable."""

from typing import ClassVar

next_code = 100


def new_code() -> int:
    global next_code
    next_code += 1
    return next_code


class Account:
    _count: ClassVar[int] = 1000
    owners: ClassVar[list[str]] = []
    label = "acct \"x\""

    def __init__(self, owner: str, balance: int) -> None:
        Account._count += 1
        self.number: int = Account._count
        self.owner = owner
        self.balance = balance
        self.owners.append(owner)

    @classmethod
    def rename(cls, label: str) -> None:
        cls.label = label

    def show(self) -> str:
        return f"{self.label} {self.number} {self.owner} {self.balance}"
