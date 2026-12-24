"""A small ledger: reads lines through compiled patterns with a `$`."""

import re

from accounts import Account, new_code

LINE = re.compile(r"^(\w+)\s+(?P<amount>-?\d+)\s*(.*)$")


class Notes:
    NOTE = re.compile(r"#\s*(.*)$")

    def __init__(self) -> None:
        self.kept: list[str] = []

    def keep(self, line: str) -> str:
        found = self.NOTE.search(line)
        if found:
            self.kept.append(found.group(1))
        return self.NOTE.sub("", line)


def tags(text: str) -> list[str]:
    rx = re.compile(r"\s*,\s*|\s*$")
    return [tag for tag in rx.split(text) if tag]


def read(lines: list[str]) -> list[Account]:
    notes = Notes()
    out: list[Account] = []
    for line in lines:
        m = LINE.match(notes.keep(line))
        if not m:
            print("skipped", re.sub(r"\s*$", "", line))
            continue
        out.append(Account(m.group(1), int(m.group("amount"))))
        print(new_code(), tags(m.group(3)))
    print(notes.kept)
    return out


def main() -> None:
    accounts = read(["kim 10 a, b\n", "lee -3 # late\n", "\n", "bad line\n", "한 7 x ,y \n"])
    Account.rename("no.")
    for account in accounts:
        print(account.show())
    print(Account._count, Account.owners)


if __name__ == "__main__":
    main()
