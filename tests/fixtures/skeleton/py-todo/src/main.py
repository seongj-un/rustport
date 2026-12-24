"""A small todo list: `list`, `find WORD`, `where`."""

import sys
import time
from os import path

import store

STEP = 0.01


def wait(ticks: int) -> None:
    for i in range(ticks):
        print("\r" + "." * (i + 1), end="", flush=True)
        time.sleep(STEP)
    print()


def pause(seconds: float) -> None:
    time.sleep(seconds)


def show(items: list[dict[str, str]]) -> None:
    if not items:
        print("할 일이 없습니다")
    for n, item in enumerate(items, 1):
        print(f"{n}. {item['title']}")


def main(argv: list[str]) -> int:
    file = argv[1] if len(argv) > 1 else store.FILE
    command = argv[0] if argv else "list"
    items = store.load(file)
    if command == "list":
        show(items)
    elif command == "find":
        word = argv[2]
        show([item for item in items if word in item["title"]])
    elif command == "where":
        print(store.backup_name(file), path.normpath(file), path.isfile(file), path.isdir(path.dirname(file)))
        try:
            print(store.size(file))
        except OSError as e:
            print(f"error: {e}", file=sys.stderr)
            return 1
    elif command == "wait":
        wait(3)
        try:
            pause(float(argv[2]))
        except ValueError as e:
            print(f"error: {e}", file=sys.stderr)
            return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
