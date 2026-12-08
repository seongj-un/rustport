"""Reading CSV rows and accumulating per-group statistics."""

import csv
import math
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from typing import TextIO

BLANK_KEY = "(blank)"


class CsvSumError(Exception):
    """A problem with the input or output; reported as one line with exit code 1."""


@dataclass
class GroupStats:
    count: int = 0
    total: float = 0.0
    minimum: float | None = None
    maximum: float | None = None
    items: Counter = field(default_factory=Counter)

    def add(self, value: float, item: str | None = None) -> None:
        self.count += 1
        self.total += value
        self.minimum = value if self.minimum is None else min(self.minimum, value)
        self.maximum = value if self.maximum is None else max(self.maximum, value)
        if item is not None:
            self.items[item] += value

    @property
    def average(self) -> float | None:
        return self.total / self.count if self.count else None

    @property
    def top_item(self) -> str | None:
        ranked = self.items.most_common(1)
        return ranked[0][0] if ranked else None


@dataclass
class Summary:
    columns: list[str]
    groups: dict[str, GroupStats]
    overall: GroupStats
    skipped: int = 0


def parse_value(raw: str, column: str, line: int) -> float:
    try:
        value = float(raw)
    except ValueError:
        raise CsvSumError(f"line {line}: invalid {column} value {raw!r}") from None
    if not math.isfinite(value):
        raise CsvSumError(f"line {line}: {column} value must be finite, got {raw!r}")
    return value


def summarize(handle: TextIO, group_by: str, value_col: str,
              item_col: str | None = None) -> Summary:
    reader = csv.DictReader(handle)
    try:
        return collect(reader, group_by, value_col, item_col)
    except csv.Error as exc:
        raise CsvSumError(f"line {reader.line_num}: {exc}") from None


def collect(reader: csv.DictReader, group_by: str, value_col: str,
            item_col: str | None) -> Summary:
    if reader.fieldnames is None:
        raise CsvSumError("input is empty (no header row)")
    wanted = [group_by, value_col] + ([item_col] if item_col else [])
    missing = [name for name in wanted if name not in reader.fieldnames]
    if missing:
        available = ", ".join(reader.fieldnames)
        raise CsvSumError(f"unknown column {missing[0]!r}; available: {available}")

    groups: defaultdict[str, GroupStats] = defaultdict(GroupStats)
    overall = GroupStats()
    skipped = 0
    for row in reader:
        if None in row or None in row.values():
            raise CsvSumError(
                f"line {reader.line_num}: expected {len(reader.fieldnames)} fields"
            )
        raw = row[value_col].strip()
        if not raw:
            skipped += 1
            continue
        value = parse_value(raw, value_col, reader.line_num)
        key = row[group_by].strip() or BLANK_KEY
        item = row[item_col].strip() if item_col else None
        groups[key].add(value, item)
        overall.add(value, item)
    return Summary(list(reader.fieldnames), dict(groups), overall, skipped)
