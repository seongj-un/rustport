"""Sums of values that start as ints: the comment says what the call adds."""
import builtins
from builtins import sum as add
from collections import Counter

from rates import STEPS, Cart, Tally

try:
    from fast import WEIGHT
except ImportError:
    WEIGHT = 1

SEATS = [1, 2, 3]
HELD = [0, 0]
GRID = [[0, 0], [0, 0]]


def by_place(prices: list[float]) -> float:
    totals = [0, 0, 0]
    for i, p in enumerate(prices):
        totals[i % 3] += p
    return sum(totals)  # floats


def by_place_counted(words: list[str]) -> int:
    totals = [0, 0, 0]
    for w in words:
        totals[len(w) % 3] += 1
    totals[0] = len(words)
    return sum(totals)  # ints


def replaced(prices: list[float]) -> float:
    xs = [1, 2]
    xs[0] = prices[0]
    return sum(xs)  # floats


def divided() -> float:
    xs = [1, 2]
    xs[0] /= 2
    return sum(xs)  # floats


def appended(prices: list[float]) -> float:
    xs = [0]
    for p in prices:
        xs.append(p)
    return sum(xs)  # floats


def appended_ints(words: list[str]) -> int:
    xs = [0]
    for w in words:
        xs.append(len(w))
    xs.insert(0, 1)
    xs.extend([len(w) for w in words])
    xs.sort()
    print(xs, len(xs), max(xs), 3 in xs, f"{xs}", xs[0], xs[1:])
    return sum(xs)  # ints


def inserted(prices: list[float]) -> float:
    xs = [0]
    xs.insert(0, prices[0])
    return sum(xs)  # floats


def extended(prices: list[float]) -> float:
    xs = [0]
    xs.extend(prices)
    return sum(xs)  # floats


def in_a_set(prices: list[float]) -> float:
    seen = {1, 2}
    seen.add(prices[0])
    return sum(seen)  # floats


def fill(xs, prices: list[float]) -> None:
    xs[0] = prices[0]


def handed_on(prices: list[float]) -> float:
    xs = [0, 0]
    fill(xs, prices)
    return sum(xs)  # not known: `fill` may put anything in


def other_name(prices: list[float]) -> float:
    xs = [0, 0]
    ys = xs
    ys[0] += prices[0]
    return sum(xs)  # not known: `ys` is the same list


def in_rows(prices: list[float]) -> float:
    GRID[0][1] += prices[0]
    return sum(GRID[0])  # not known: a list in a list


def of_module(prices: list[float]) -> float:
    HELD[1] += prices[0]
    return sum(HELD)  # floats


def of_module_unchanged() -> int:
    return sum(SEATS)  # ints


def of_module_imported() -> int:
    return sum(s for s in STEPS)  # not known: from another file


def carts_total(carts: list[Cart]) -> float:
    return sum(c.total for c in carts)  # floats


def carts_count(carts: list[Cart]) -> int:
    return sum(c.count for c in carts)  # ints


def carts_parts(cart: Cart) -> float:
    return sum(cart.parts) + sum(cart.sizes)  # floats


def carts_sizes(cart: Cart) -> int:
    return sum(cart.sizes)  # ints


def tally(t: Tally) -> int:
    return sum([t.seen, t.limit])  # ints


def counted(prices: list[float]) -> float:
    c: Counter[str] = Counter()
    for p in prices:
        c["all"] += p
    return sum(c.values())  # not known: a Counter may hold floats


def weighed(xs: list[int]) -> float:
    return sum(WEIGHT for _ in xs)  # not known: an import or 1


def weighed_inside(xs: list[int]) -> float:
    from rates import STEP as step

    return sum(step for _ in xs)  # not known: an import


def spelled_out(prices: list[float]) -> float:
    return builtins.sum(prices)  # floats


def spelled_out_ints(sizes: list[int]) -> int:
    return builtins.sum(sizes)  # ints


def renamed(prices: list[float]) -> float:
    return add(prices)  # floats: `add` is sum


def main() -> None:
    prices = [0.1, 0.2, 0.3]
    cart = Cart()
    for p in prices:
        cart.put(p)
    print(by_place(prices), by_place_counted(["a", "bb"]), replaced(prices), divided(), appended(prices), appended_ints(["a", "bb"]))
    print(inserted(prices), extended(prices), in_a_set(prices), handed_on(prices), other_name(prices), in_rows(prices), of_module(prices))
    print(of_module_unchanged(), of_module_imported(), carts_total([cart, cart, cart]), carts_count([cart]), carts_parts(cart), carts_sizes(cart))
    print(tally(Tally(2)), counted(prices), weighed([1, 2]), weighed_inside([1]), spelled_out(prices), spelled_out_ints([1, 2]), renamed(prices))


if __name__ == "__main__":
    main()
