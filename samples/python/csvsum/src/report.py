"""Ordering the groups and rendering the summary as a text table or JSON."""

import json
from argparse import Namespace

from aggregate import GroupStats, Summary

# Every order breaks ties by the group name, so the output never depends on input order.
SORT_KEYS = {
    "total": lambda pair: (-pair[1].total, pair[0]),
    "count": lambda pair: (-pair[1].count, pair[0]),
    "avg": lambda pair: (-pair[1].average, pair[0]),
    "name": lambda pair: pair[0],
}
NUMERIC_COLUMNS = range(1, 6)


def sort_groups(groups: dict[str, GroupStats], order: str) -> list[tuple[str, GroupStats]]:
    return sorted(groups.items(), key=SORT_KEYS[order])


def money(value: float | None) -> str:
    return "-" if value is None else f"{value:,.2f}"


def rounded(value: float | None) -> float | None:
    return None if value is None else round(value, 2)


def stats_cells(label: str, stats: GroupStats, item_col: str | None) -> list[str]:
    cells = [label, str(stats.count), money(stats.total), money(stats.average),
             money(stats.minimum), money(stats.maximum)]
    if item_col:
        cells.append(stats.top_item or "-")
    return cells


def render_text(summary: Summary, groups: list[tuple[str, GroupStats]],
                args: Namespace) -> str:
    header = [args.group_by, "count", "total", "average", "min", "max"]
    if args.item:
        header.append(f"top {args.item}")
    body = [stats_cells(key, stats, args.item) for key, stats in groups]
    footer = stats_cells("TOTAL", summary.overall, args.item)

    widths = [max(map(len, column)) for column in zip(header, *body, footer)]

    def line(cells: list[str]) -> str:
        parts = [f"{cell:>{width}}" if i in NUMERIC_COLUMNS else f"{cell:<{width}}"
                 for i, (cell, width) in enumerate(zip(cells, widths))]
        return "  ".join(parts).rstrip()

    rule = "  ".join("-" * width for width in widths)
    lines = [line(header), rule, *map(line, body), rule, line(footer)]
    if summary.skipped:
        plural = "row" if summary.skipped == 1 else "rows"
        lines.append(f"skipped {summary.skipped} {plural} with an empty {args.value}")
    return "\n".join(lines) + "\n"


def stats_json(stats: GroupStats, item_col: str | None) -> dict:
    data = {
        "count": stats.count,
        "total": round(stats.total, 2),
        "average": rounded(stats.average),
        "min": rounded(stats.minimum),
        "max": rounded(stats.maximum),
    }
    if item_col:
        data["top"] = stats.top_item
    return data


def render_json(summary: Summary, groups: list[tuple[str, GroupStats]],
                args: Namespace) -> str:
    payload = {
        "group_by": args.group_by,
        "value": args.value,
        "sort": args.sort,
        "rows": summary.overall.count,
        "skipped": summary.skipped,
        "groups": [{"key": key, **stats_json(stats, args.item)} for key, stats in groups],
        "overall": stats_json(summary.overall, args.item),
    }
    return json.dumps(payload, ensure_ascii=False, indent=2) + "\n"
