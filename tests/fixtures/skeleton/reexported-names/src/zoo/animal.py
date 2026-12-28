"""The animals."""

from .errors import MissingError


class Animal:
    def __init__(self, name: str, age: int) -> None:
        self.name = name
        self.age = age

    def grow(self) -> None:
        self.age += 1

    def label(self) -> str:
        return f"{self.name} ({self.age})"


class Herd:
    def __init__(self) -> None:
        self.animals: dict[str, Animal] = {}

    def add(self, animal: Animal) -> None:
        self.animals[animal.name] = animal

    def find(self, name: str) -> Animal:
        if name not in self.animals:
            raise MissingError(name)
        return self.animals[name]

    def feed(self, name: str) -> None:
        self.find(name).grow()

    def show(self, name: str) -> str:
        return self.find(name).label()


def oldest(herd: Herd) -> str:
    return max(herd.animals.values(), key=lambda a: a.age).name
