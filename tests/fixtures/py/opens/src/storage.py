"""A module function named open, which writes no file."""

from ledger import File, Ledger


def open(path: str) -> Ledger:
    return Ledger.open(path)


def label(f: File) -> str:
    return f.name
