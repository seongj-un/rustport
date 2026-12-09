"""Keep notes in a file: notes add TEXT, notes list, notes clear."""

import argparse
import sys
from pathlib import Path

from notes_cli import parse


def read_notes(path: Path) -> list[str]:
    if not path.exists():
        return []
    return [line for line in path.read_text(encoding="utf-8").splitlines() if line]


def show(notes: list[str], limit: int, verbose: bool) -> None:
    for i, note in enumerate(notes[:limit], start=1):
        print(f"{i}. {note}" if verbose else note)


def run(args: argparse.Namespace) -> int:
    notes = read_notes(Path(args.file))
    if args.handler == "add":
        tags = " ".join(f"#{t}" for t in args.tag or [])
        print(f"would add: {args.text} {tags}".rstrip())
    elif args.handler == "list":
        show(notes, args.n, args.verbose)
    else:
        print(f"would clear {len(notes)} notes")
    return 0


def main(argv: list[str] | None = None) -> int:
    return run(parse(argv))


if __name__ == "__main__":
    sys.exit(main())
