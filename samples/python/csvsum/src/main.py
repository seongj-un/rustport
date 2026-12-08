"""csvsum: group the rows of a CSV file by one column and summarize another.

    python3 main.py sales.csv
    python3 main.py --group-by product --item region --format json -o report.json sales.csv
    cat sales.csv | python3 main.py --sort count --top 3 -
"""

import argparse
import sys
from pathlib import Path

from aggregate import CsvSumError, Summary, summarize
from report import SORT_KEYS, render_json, render_text, sort_groups

PROG = "csvsum"


class CliParser(argparse.ArgumentParser):
    """ArgumentParser that reports usage errors as one line, without the usage dump."""

    def error(self, message):
        self.exit(2, f"{PROG}: error: {message}\n")


def positive_int(text: str) -> int:
    try:
        value = int(text)
    except ValueError:
        value = 0
    if value < 1:
        raise argparse.ArgumentTypeError(f"expected a positive integer, got {text!r}")
    return value


def build_parser() -> argparse.ArgumentParser:
    parser = CliParser(
        prog=PROG,
        description="Group CSV rows by a column and summarize a numeric column.",
    )
    parser.add_argument("file", help="input CSV file, or '-' to read standard input")
    parser.add_argument("-g", "--group-by", default="region", metavar="COLUMN",
                        help="column to group rows by (default: %(default)s)")
    parser.add_argument("-v", "--value", default="amount", metavar="COLUMN",
                        help="numeric column to summarize (default: %(default)s)")
    parser.add_argument("-i", "--item", metavar="COLUMN",
                        help="also show the top value of this column in each group")
    parser.add_argument("-s", "--sort", choices=sorted(SORT_KEYS), default="total",
                        help="group order (default: %(default)s)")
    parser.add_argument("--top", type=positive_int, metavar="N",
                        help="show only the first N groups")
    parser.add_argument("-f", "--format", choices=("text", "json"), default="text")
    parser.add_argument("-o", "--output", type=Path, metavar="FILE",
                        help="write the report to FILE instead of standard output")
    return parser


def read_summary(args: argparse.Namespace) -> Summary:
    columns = dict(group_by=args.group_by, value_col=args.value, item_col=args.item)
    source = "<stdin>" if args.file == "-" else args.file
    try:
        if args.file == "-":
            return summarize(sys.stdin, **columns)
        with open(args.file, newline="", encoding="utf-8-sig") as handle:
            return summarize(handle, **columns)
    except FileNotFoundError:
        raise CsvSumError(f"input file not found: {args.file}") from None
    except UnicodeDecodeError:
        raise CsvSumError(f"{source}: input is not valid UTF-8") from None
    except OSError as exc:
        raise CsvSumError(f"cannot read {args.file}: {exc.strerror}") from None


def write_report(text: str, output: Path, count: int) -> None:
    try:
        output.write_text(text, encoding="utf-8")
    except OSError as exc:
        raise CsvSumError(f"cannot write {output}: {exc.strerror}") from None
    print(f"wrote {count} group{'' if count == 1 else 's'} to {output}")


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if args.group_by == args.value:
        parser.error("--group-by and --value must name different columns")

    try:
        summary = read_summary(args)
        groups = sort_groups(summary.groups, args.sort)
        if args.top is not None:
            groups = groups[: args.top]
        render = render_json if args.format == "json" else render_text
        text = render(summary, groups, args)
        if args.output is None:
            sys.stdout.write(text)
        else:
            write_report(text, args.output, len(groups))
    except CsvSumError as exc:
        print(f"{PROG}: error: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
