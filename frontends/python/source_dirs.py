"""The folders of a project's `src` that extract.py and partial_facts.py
read, and how both name one in a message. The two read the same modules:
a folder only one of them passed over made `suggest` stop at a `venv` that
`convert` never opened, or name functions of the packages in it (issue
#187)."""

import os

# Folders with code or files that are not the project's own.
SKIPPED_DIRS = frozenset({"__pycache__", "venv", ".venv", "node_modules", "target"})


def is_source_dir(name):
    """Whether the folder `name`, below `src`, may hold the project's code."""
    return not name.startswith(".") and name not in SKIPPED_DIRS


def shown_dir(path, src):
    """The folder `path` of the source folder `src`: `src`, `src/pkg`."""
    rel = os.path.relpath(path, src).replace(os.sep, "/")
    return "src" if rel == "." else f"src/{rel}"
