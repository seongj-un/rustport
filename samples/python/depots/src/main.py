"""depots: assigns delivery stops to their nearest depot and moves each
depot to the weighted centre of its stops, then prints a JSON report.

    python3 main.py <stops file | - | --generate N> --depot x,y [--depot x,y ...]
                    [--hub x,y] [--rounds N] [--save FILE]

A stops file has one `name,x,y,weight` per line (`#` starts a comment).
"""

import json
import sys
from dataclasses import dataclass

from depots import Ledger, Plan, Point, Stop

USAGE = "사용법: main.py <정류장 파일|-|--generate N> --depot x,y ... [--hub x,y] [--rounds N] [--save 파일]"


@dataclass(frozen=True, slots=True)
class Hub(Point):
    """A depot the operator pinned: the same coordinates, its own class."""


def usage(message):
    print(f"사용법 오류: {message}", file=sys.stderr)
    print(USAGE, file=sys.stderr)
    return 2


def parse_depot(text):
    # "3,4" keeps ints, as a hand-written config might; "3.0,4.5" reads
    # floats through Point.parse.
    if "." in text:
        return Point.parse(text)
    a, b = text.split(",")
    return Point(int(a), int(b))


def read_stops(text):
    stops = []
    for number, line in enumerate(text.splitlines(), 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        parts = [p.strip() for p in line.split(",")]
        if len(parts) != 4:
            raise ValueError(f"{number}번째 줄이 이름,x,y,무게 꼴이 아닙니다")
        weight = int(parts[3])
        if weight < 1:
            raise ValueError(f"{number}번째 줄: 무게는 1 이상이어야 합니다")
        stops.append(Stop(parts[0], Point(float(parts[1]), float(parts[2])), weight))
    return stops


def generated(count):
    """`count` stops from a fixed linear congruential sequence."""
    stops = []
    seed = 20261211
    for i in range(count):
        seed = (seed * 1103515245 + 12345) % 2147483648
        x = seed % 10000 / 100
        seed = (seed * 1103515245 + 12345) % 2147483648
        y = seed % 10000 / 100
        stops.append(Stop(f"정류장{i + 1}", Point(x, y), 1 + i % 5))
    return stops


def main(argv):
    source, depots, rounds, save = None, [], 10, None
    i = 0
    while i < len(argv):
        arg = argv[i]
        if arg in ("--depot", "--hub", "--rounds", "--save", "--generate"):
            if i + 1 >= len(argv):
                return usage(f"{arg}에 값이 없습니다")
            value = argv[i + 1]
            i += 2
            try:
                if arg == "--depot":
                    depots.append(parse_depot(value))
                elif arg == "--hub":
                    point = Point.parse(value)
                    depots.append(Hub(point.x, point.y))
                elif arg == "--rounds":
                    rounds = int(value)
                elif arg == "--save":
                    save = value
                else:
                    source = ("generate", int(value))
            except ValueError as e:
                return usage(f"{arg} {value}: {e}")
        elif arg.startswith("--"):
            return usage(f"알 수 없는 옵션입니다: {arg}")
        elif source is None:
            source = ("file", arg)
            i += 1
        else:
            return usage("정류장은 한 곳에서만 읽습니다")
    if source is None:
        return usage("정류장 파일이 없습니다")
    if not depots:
        return usage("--depot이 하나도 없습니다")
    ledger = Ledger()
    try:
        if source[0] == "generate":
            stops = generated(source[1])
        elif source[1] == "-":
            stops = read_stops(sys.stdin.read())
        else:
            with open(source[1], encoding="utf-8") as handle:
                stops = read_stops(handle.read())
        if not stops:
            raise ValueError("정류장이 하나도 없습니다")
        plan = Plan(depots, stops)
        before = plan.cost()
        final = plan.refine(rounds)
    except (OSError, ValueError) as e:
        print(f"오류: {e}", file=sys.stderr)
        return 1
    ledger.note(f"정류장 {len(stops)}곳")
    ledger.note(f"거점 {len(depots)}곳")
    counts = [0] * len(final.depots)
    for a in final.assign():
        counts[a.depot] += 1
    report = {
        "depots": [[d.x, d.y] for d in final.depots],
        "stops_per_depot": counts,
        "cost_before": before,
        "cost_after": final.cost(),
        "origin_d2": [d.dist2(Point.origin()) for d in final.depots],
        "spread": [d.manhattan for d in final.depots],
        "heaviest": final.heaviest_first()[:3],
        "log": ledger.summary(),
    }
    text = json.dumps(report, ensure_ascii=False, indent=2)
    if save is None:
        print(text)
    else:
        with open(save, "w", encoding="utf-8") as handle:
            handle.write(text + "\n")
        print(f"보고서를 저장했습니다: {save}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
