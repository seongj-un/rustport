"""Dataclasses, ordinary classes and exception classes."""

from dataclasses import dataclass, field


class AppError(Exception):
    """Base error of the shop."""


class NotFound(AppError):
    pass


class BadPrice(ValueError):
    def __init__(self, price: float):
        super().__init__(f"bad price {price}")
        self.price = price


@dataclass
class Item:
    name: str
    price: float
    tags: list[str] = field(default_factory=list)
    stock: int = 0
    note: str | None = None


class Shop:
    currency = "EUR"

    def __init__(self, name: str):
        self.name = name
        self.items: dict[str, Item] = {}
        self.sold = 0

    def add(self, item: Item) -> None:
        if item.price < 0:
            raise BadPrice(item.price)
        self.items[item.name] = item

    def get(self, name: str) -> Item:
        if name not in self.items:
            raise NotFound(name)
        return self.items[name]

    def sell(self, name: str) -> float:
        item = self.get(name)
        item.stock -= 1
        self.sold += 1
        return item.price

    def tag(self, name: str, tag: str) -> None:
        self.get(name).tags.append(tag)

    @property
    def size(self) -> int:
        return len(self.items)

    @staticmethod
    def parse_price(text: str) -> float:
        return float(text)

    @classmethod
    def empty(cls) -> "Shop":
        return cls("empty")


def safe_get(shop: Shop, name: str) -> Item | None:
    try:
        return shop.get(name)
    except AppError:
        return None
