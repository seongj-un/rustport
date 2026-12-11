"""The computing core of dupfind: near-duplicate names by edit distance.

Nothing here reads files, prints or keeps state between calls, except the
small cache below, which `cached_normalize` changes.
"""

# Names already normalized, by their raw form (module state some code
# changes: not a candidate to move).
_NORMALIZED = {}


def normalize(name: str) -> str:
    """Lower case, spaces trimmed and runs of spaces made one."""
    return " ".join(name.lower().split())


def cached_normalize(name: str) -> str:
    found = _NORMALIZED.get(name)
    if found is None:
        found = normalize(name)
        _NORMALIZED[name] = found
    return found


def edit_distance(a: str, b: str) -> int:
    """Levenshtein distance by code points."""
    if len(a) < len(b):
        a, b = b, a
    previous = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        current = [i]
        for j, cb in enumerate(b, 1):
            cost = 0 if ca == cb else 1
            current.append(min(previous[j] + 1, current[j - 1] + 1, previous[j - 1] + cost))
        previous = current
    return previous[-1]


def near_pairs(names: list[str], max_distance: int) -> list[tuple[int, int, int]]:
    """Every pair (i, j, distance), i < j, whose normalized names are at
    most `max_distance` edits apart, in order."""
    if max_distance < 0:
        raise ValueError(f"max distance must be 0 or more, not {max_distance}")
    keys = [normalize(name) for name in names]
    pairs = []
    for i in range(len(keys)):
        for j in range(i + 1, len(keys)):
            if abs(len(keys[i]) - len(keys[j])) > max_distance:
                continue
            distance = edit_distance(keys[i], keys[j])
            if distance <= max_distance:
                pairs.append((i, j, distance))
    return pairs


def group_pairs(count: int, pairs: list[tuple[int, int, int]]) -> list[list[int]]:
    """Groups of two or more indexes joined by pairs, each sorted, ordered
    by their first index."""
    parent = list(range(count))

    def find(x: int) -> int:
        while parent[x] != x:
            parent[x] = parent[parent[x]]
            x = parent[x]
        return x

    for i, j, _ in pairs:
        a, b = find(i), find(j)
        if a != b:
            parent[max(a, b)] = min(a, b)
    groups = {}
    for i in range(count):
        groups.setdefault(find(i), []).append(i)
    return [members for _, members in sorted(groups.items()) if len(members) > 1]


def fingerprint(names: list[str], modulus: int) -> int:
    """A polynomial hash of the normalized names, modulo `modulus`."""
    if modulus <= 0:
        raise ValueError("modulus must be positive")
    h = 7
    for name in names:
        for ch in normalize(name):
            h = (h * 131 + ord(ch)) % modulus
        h = (h * 131 + 1) % modulus
    return h


def sort_names(names: list[str]) -> None:
    """Sorts the list it is given, in place."""
    names.sort(key=normalize)
