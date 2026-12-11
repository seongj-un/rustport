"""Route handlers: read the request, call the core, shape the answer."""

import time

from minifw import Request, Response, app
from textcore import fingerprint, group_pairs, near_pairs


def read_names(body: str) -> list[str]:
    return [line for line in body.splitlines() if line.strip()]


@app.route("/dupes")
def dupes(request: Request) -> Response:
    if request.param("safe", "0") == "1":
        names = request.safe_lines()
    else:
        names = read_names(request.body)
    max_distance = int(request.param("max", "2"))
    pairs = near_pairs(names, max_distance)
    groups = group_pairs(len(names), pairs)
    return Response(200, {
        "names": len(names),
        "pairs": [{"a": names[i], "b": names[j], "distance": d} for i, j, d in pairs],
        "groups": [[names[i] for i in group] for group in groups],
    })


@app.route("/fingerprint")
def digest(request: Request) -> Response:
    names = read_names(request.body)
    modulus = int(request.param("modulus", "1000000007"))
    return Response(200, {"names": len(names), "fingerprint": fingerprint(names, modulus)})


def stamp() -> float:
    """Seconds since the epoch, for a log line (not used in answers)."""
    return time.time()
