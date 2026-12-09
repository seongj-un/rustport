"""Calls a classmethod open and a module function open; no file is touched."""

import sys

import fs
import storage
from ledger import File, Ledger


def load(path: str) -> int:
    book = Ledger.open(path)
    other = storage.open(path)
    return len(book.entries) + len(other.reopen().entries)


def main() -> int:
    print(load(sys.argv[1] if len(sys.argv) > 1 else "x"), storage.label(File("a")), fs.fs("b"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
