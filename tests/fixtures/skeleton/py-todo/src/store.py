"""Where the todo list is kept: a JSON file next to where it is run."""

import json
import os.path

FILE = "todo.json"


def load(path: str) -> list[dict[str, str]]:
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def backup_name(path: str) -> str:
    root, ext = os.path.splitext(path)
    return os.path.join(os.path.dirname(path), "backup", os.path.basename(root) + ".old" + ext)


def size(path: str) -> int:
    return os.path.getsize(path)
