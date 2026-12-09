import sys

from process import Job, run_all
from store import Config, Order, StoreError, open_store


def add(stock: dict[str, int], name: str, n: int) -> None:
    stock[name] += n


def restock(stock: dict[str, int], name: str) -> int:
    try:
        add(stock, name, 1)
    except KeyError:
        return 1
    return 0


def half(n: int) -> float:
    return n / 2


def halve(n: float) -> float:
    n /= -2
    return n


def per(total: int, people: int) -> float:
    return total / people


def safe_per(total: int, people: int) -> float:
    try:
        return per(total, people)
    except ZeroDivisionError:
        return 0.0


def first_item(path: str) -> str:
    store = open_store(path)
    return store.get(0)


def setting(path: str, key: str) -> str:
    cfg = Config.load(path)
    return cfg.get(key)


def main() -> int:
    jobs = [Job("a", "build")]
    print(run_all(jobs), Order(2, 1.5).total, half(3), halve(3.0), safe_per(1, 0))
    print(restock({"a": 1}, "b"))
    try:
        print(first_item("x"), setting("x", "k"))
    except StoreError:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
