"""A classmethod named open and a project class named File."""


class File:
    def __init__(self, name: str) -> None:
        self.name = name


class Ledger:
    def __init__(self, path: str, entries: list[str]) -> None:
        self.path = path
        self.entries = entries

    @classmethod
    def open(cls, path: str) -> "Ledger":
        return cls(path, [])

    def reopen(self) -> "Ledger":
        return Ledger.open(self.path)
