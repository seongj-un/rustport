STEP = 1
STEPS = [1, 2]


class Cart:
    def __init__(self) -> None:
        self.total = 0
        self.count = 0
        self.parts = [0]
        self.sizes = [0, 0]

    def put(self, price: float) -> None:
        self.total += price
        self.count += 1
        self.parts.append(price)
        self.sizes[0] += len(self.parts)


class Tally:
    def __init__(self, limit: int) -> None:
        self.seen = 0
        self.limit = limit
