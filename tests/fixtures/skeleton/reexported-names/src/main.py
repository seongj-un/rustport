"""Feeds the animals named on the command line."""

import sys

from zoo import Animal, Herd, MissingError, ZooError, oldest
from zoo.animal import Animal


def feed_all(herd: Herd, names: list[str]) -> int:
    fed = 0
    for name in names:
        try:
            herd.feed(name)
            fed += 1
        except MissingError as e:
            print(f"no {e}")
    return fed


def birthday(animal: Animal) -> None:
    animal.grow()


def checked(herd: Herd, name: str) -> str:
    if not name:
        raise ZooError("no name")
    return herd.show(name)


def main() -> None:
    herd = Herd()
    herd.add(Animal("Rex", 3))
    cat = Animal("Mia", 3)
    birthday(cat)
    herd.add(cat)
    print(feed_all(herd, sys.argv[1:]), oldest(herd))
    try:
        print(checked(herd, "Rex"), checked(herd, ""))
    except ZooError as e:
        print(f"stopped: {e}")


if __name__ == "__main__":
    main()
