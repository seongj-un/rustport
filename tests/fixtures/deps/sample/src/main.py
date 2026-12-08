"""Reads {"items": [{"name": str, "qty": int}, ...]} on stdin, or from the
file named by the first argument, and prints {"names": [...sorted names],
"total": sum of qty} as compact JSON. Invalid input prints one error line on
stderr and exits 1."""

import json
import sys


def main() -> int:
    try:
        if len(sys.argv) > 1:
            with open(sys.argv[1], encoding="utf-8") as source:
                order = json.load(source)
        else:
            order = json.load(sys.stdin)
        items = order["items"]
        names = sorted(item["name"] for item in items)
        total = sum(int(item["qty"]) for item in items)
    except (OSError, ValueError, KeyError, TypeError):
        sys.stderr.write("error: invalid order\n")
        return 1
    print(json.dumps({"names": names, "total": total}, separators=(",", ":")))
    return 0


sys.exit(main())
