"""Class attributes that a method gives the object as well (issue #398)."""

from dataclasses import dataclass


class ApiError(Exception):
    status_code = 500
    detail = None
    retry = False
    message = "failed"

    def __init__(self, message: str, status_code: int | None = None, detail: str = None) -> None:
        super().__init__(message)
        self.message = message
        if status_code is not None:
            self.status_code = status_code
        self.detail = detail

    def again(self) -> None:
        self.retry = not self.retry


class Bad(ApiError):
    status_code = 400


class Worse(Bad):
    retry = True


class Teapot(ApiError):
    status_code = None


class Named(ApiError):
    status_code = "none"


class Meter:
    count = 0
    rate = 1
    ratio = 0.5
    unit = "m"
    label = None
    kind = "meter"
    fn = 1
    __step = 2

    def tick(self, by: int, rate: float) -> None:
        self.count += by
        self.rate = rate
        self.ratio, self.unit = rate * 2, "km"
        self.fn = -by

    def name(self, label: str) -> None:
        self.label = label
        self.__step = 3

    def step(self) -> int:
        return self.__step


@dataclass
class Point:
    x: int = 0
    y = 5
    z = 6

    def move(self, y: int) -> None:
        self.y = y


def main() -> None:
    error = Bad("b", 422)
    print(error, error.status_code, Bad.status_code, Worse("w").retry)
    print(Teapot("t").status_code, Named("n").status_code)
    meter = Meter()
    meter.tick(2, 0.25)
    meter.name("a")
    print(meter.count, meter.rate, meter.label, meter.step(), Meter.count, Meter.kind)
    point = Point(1)
    point.move(7)
    print(point, point.y, Point.y, Point.z)


main()
