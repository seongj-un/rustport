"""dupfind: near-duplicate product names, answered like a web route.

    python3 main.py <names file | -> [--route /dupes|/fingerprint]
                    [--max N] [--modulus M] [--save FILE]
"""

import argparse
import sys

import handlers  # noqa: F401  (registers the routes)
from minifw import Request, app


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="dupfind", description="Find near-duplicate names.")
    parser.add_argument("file", help="names file, one per line (- for stdin)")
    parser.add_argument("--route", default="/dupes", help="route to call")
    parser.add_argument("--max", default="2", help="largest edit distance")
    parser.add_argument("--modulus", default="1000000007", help="fingerprint modulus")
    parser.add_argument("--save", help="write the answer to this file instead of stdout")
    parser.add_argument("--safe", action="store_true", help="names come as the framework's safe text")
    return parser


def main() -> int:
    args = build_parser().parse_args()
    try:
        if args.file == "-":
            body = sys.stdin.read()
        else:
            with open(args.file, encoding="utf-8") as handle:
                body = handle.read()
    except OSError as e:
        print(f"dupfind: cannot read {args.file}: {e.strerror}", file=sys.stderr)
        return 1
    params = {"max": args.max, "modulus": args.modulus, "safe": "1" if args.safe else "0"}
    request = Request(args.route, params, body)
    response = app.handle(request)
    if args.save:
        with open(args.save, "w", encoding="utf-8") as handle:
            handle.write(response.text() + "\n")
        print(f"saved {response.status} to {args.save}")
    else:
        print(response.text())
    return 0 if response.status == 200 else 2


if __name__ == "__main__":
    sys.exit(main())
