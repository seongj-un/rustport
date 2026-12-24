"""Names the checks of the crate refuse wherever they stand (issue #169)."""

from dataclasses import dataclass, field


@dataclass
class Config:
    unsafe: bool
    include: list[str] = field(default_factory=list)
    extern: int = 1
    type: str = "t"
    Type: str = "T"
    type2: str = "t2"

    def macro(self, include: str) -> str:
        return f"{self.type}{self.Type}{self.type2} {include}"


def include(config: Config, unsafe: str) -> int:
    include = len(config.include)
    config.include.append(unsafe)
    return include + config.extern
