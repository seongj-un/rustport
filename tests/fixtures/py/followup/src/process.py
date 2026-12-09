"""A module named `process`, and a field named `process`: the safety checks
read a bare `process` as `std::process`."""

from dataclasses import dataclass


@dataclass
class Job:
    name: str
    process: str


def run_all(jobs: list[Job]) -> list[str]:
    return [f"{j.name}:{j.process}" for j in jobs]


def describe(process: str) -> str:
    return f"process {process}"
