from dataclasses import dataclass


class AppError(Exception):
    def __init__(self, message: str, code: int) -> None:
        super().__init__(message)
        self.code = code


class NotFound(AppError):
    pass


class NoPage(NotFound):
    pass


class Calls(AppError):
    def __init__(self, path: str) -> None:
        super().__init__(f"no {path}", 404)
        self.path = path


class Leaves(AppError):
    """Its `__init__` does not call the one above: there is no `code`."""

    def __init__(self, path: str) -> None:
        self.path = path


class Plain(Exception):
    level: int = 1


class Loud(Plain):
    level: int = 2


class Status(Exception):
    status = 500

    def __init__(self, message: str) -> None:
        super().__init__(message)
        self.text = f"{self.status}: {message}"


class Missing(Status):
    """`self.status` in the `__init__` it inherits is this one."""

    status = 404


@dataclass
class Data(Exception):
    code: int


class Same(Data):
    pass


def show(e: Exception) -> str:
    if isinstance(e, Leaves):
        return f"{type(e).__name__} {e.path} {hasattr(e, 'code')} {e}"
    if isinstance(e, AppError):
        return f"{type(e).__name__} {e.code} {e}"
    if isinstance(e, Plain):
        return f"{type(e).__name__} {e.level} {e}"
    if isinstance(e, Status):
        return f"{type(e).__name__} {e.text} {e}"
    if isinstance(e, Data):
        return f"{type(e).__name__} {e.code} {e}"
    return "?"


def main() -> None:
    found = [NotFound("a", 404), NoPage("b", 405), Calls("c"), Leaves("d"), Plain("e"), Loud("f"), Missing("g"), Same(8)]
    for e in found:
        print(show(e))


if __name__ == "__main__":
    main()
