"""Issue #250: a small program that asks for its values with `input()`, a
prompt or none, next to `sys.stdin`, and stops where the input ends."""

import sys


def ask_count(label: str) -> int:
    while True:
        text = input(f"{label}의 개수: ")
        try:
            return int(text)
        except ValueError as e:
            print(f"다시: {e}")


def ask_pair() -> tuple[int, int]:
    a, b = map(int, input().split())
    return (a, b)


def ask_price() -> float:
    return float(input("가격 → "))


def read_rest() -> list[str]:
    lines = []
    while True:
        try:
            line = input()
        except EOFError:
            break
        lines.append(line)
    return lines


def main() -> None:
    title = sys.stdin.readline().rstrip("\n")
    print(f"== {title}")
    count = ask_count(title)
    a, b = ask_pair()
    price = ask_price()
    print(f"{title}: {count * (a + b) * price:.2f}")
    for line in read_rest():
        print(repr(line))


if __name__ == "__main__":
    main()
