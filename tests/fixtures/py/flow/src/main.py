import sys

from util import fill, remember, strict

started = False


def run(argv: list[str]) -> int:
    values: list[int] = []
    fill(values)
    for arg in argv:
        remember(arg)
    return strict(argv[0]) if argv else len(values)


print("loading")

if __name__ == "__main__":
    sys.exit(run(sys.argv[1:]))
