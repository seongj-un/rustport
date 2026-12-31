"""Values of a class that an object may have of its own (issue #398)."""


class ApiError(Exception):
    status_code = 500
    detail = None

    def __init__(self, message: str, status_code: int | None = None, detail: str | None = None) -> None:
        super().__init__(message)
        if status_code is not None:
            self.status_code = status_code
        if detail:
            self.detail = detail


class Bad(ApiError):
    status_code = 400


class Counter:
    count = 0
    step = 1
    label = None

    def add(self, step: int | None = None) -> None:
        if step is not None:
            self.step = step
        self.count += self.step

    def name(self, label: str) -> None:
        self.label = label


def check(size: int) -> int:
    if size > 9:
        raise Bad("too big", 422, "at most 9")
    if size < 0:
        raise Bad("negative")
    return size


def main() -> None:
    for size in (3, 12, -1):
        try:
            print("size", check(size))
        except ApiError as error:
            print(error, error.status_code, error.detail)
    plain = ApiError("plain")
    zero = ApiError("zero", 0, "")
    print(plain, plain.status_code, plain.detail)
    print(zero, zero.status_code, zero.detail)
    print("classes", ApiError.status_code, Bad.status_code, ApiError.detail)
    one, two = Counter(), Counter()
    one.add(5)
    one.add()
    two.name("second")
    print("one", one.count, one.step, one.label)
    print("two", two.count, two.step, two.label)
    print("class", Counter.count, Counter.step, Counter.label)


if __name__ == "__main__":
    main()
