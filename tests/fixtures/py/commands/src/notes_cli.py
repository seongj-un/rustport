"""The command line of notes: commands made with add_subparsers."""

import argparse


def add_common(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--file", default="notes.txt", help="the notes file (default: %(default)s)")
    parser.add_argument("-v", "--verbose", action="store_true", help="say more")


def add_commands(sub: argparse._SubParsersAction) -> None:
    add = sub.add_parser("add", help="add a note", description="Add one note.")
    add.add_argument("text", help="the note")
    add.add_argument("--tag", action="append", help="a tag; may repeat")
    add.set_defaults(handler="add")
    show = sub.add_parser("list", aliases=["ls"], help="list notes")
    show.add_argument("-n", type=int, default=10, help="how many")
    show.set_defaults(handler="list")
    add_clear(sub)


def add_clear(sub: "argparse._SubParsersAction[argparse.ArgumentParser]") -> None:
    sub.add_parser("clear", help="remove every note").set_defaults(handler="clear")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="notes", description="Keep notes in a file.")
    add_common(parser)
    sub = parser.add_subparsers(dest="command", required=True, metavar="COMMAND", help="what to do")
    add_commands(sub)
    return parser


def parse(argv: list[str] | None) -> argparse.Namespace:
    return build_parser().parse_args(argv)
