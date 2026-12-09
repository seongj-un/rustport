"""Shapes from the PR #10 and #11 reviews: objects a project function or
a classmethod returns, and a dataclass whose __post_init__ and methods set
attributes the class body does not declare."""

from dataclasses import dataclass


class StoreError(Exception):
    pass


class Store:
    def __init__(self, path: str) -> None:
        self.path = path
        self.items: list[str] = []

    def get(self, i: int) -> str:
        if i >= len(self.items):
            raise StoreError(f"no item {i}")
        return self.items[i]


def open_store(path: str) -> Store:
    return Store(path)


class Config:
    def __init__(self, values: dict[str, str]) -> None:
        self.values = values

    @classmethod
    def load(cls, path: str) -> "Config":
        return Config({"path": path})

    def get(self, key: str) -> str:
        if key not in self.values:
            raise StoreError(f"no setting {key}")
        return self.values[key]


@dataclass
class Order:
    qty: int
    price: float

    def __post_init__(self) -> None:
        self.total: float = self.qty * self.price

    def remember(self) -> None:
        self.cache: list[float] = [self.total]
