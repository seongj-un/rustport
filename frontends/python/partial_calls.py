"""rustport's function comparison and timing for a partial conversion
(docs/partial.md).

    python3 -I -B partial_calls.py <linked copy> <calls.json> <seconds>

<calls.json> holds the calls `partial_hooks.py capture` recorded while the
cases ran the original: per function (`file.py:name`) the arguments of each
call and its result or exception. For every call this gives the same
arguments to the Rust function of the linked copy (`_rustport_ext.<name>`)
and compares what comes back with the recorded result; then it times the
original function (`_rustport_orig_<name>`, the same code as before) and the
linked function (through the linking code and the boundary) on the recorded
calls, each for about <seconds>. The answer is one JSON object on stdout;
what the project prints goes to stderr.
"""

import importlib
import json
import math
import os
import sys
import time

SHOWN = 3


def decode(value):
    kind = value[0]
    if kind == "none":
        return None
    if kind == "bool":
        return value[1]
    if kind == "int":
        return int(value[1])
    if kind == "float":
        return float(value[1])
    if kind == "str":
        return value[1]
    if kind == "bytes":
        return bytes.fromhex(value[1])
    if kind == "list":
        return [decode(v) for v in value[1]]
    if kind == "tuple":
        return tuple(decode(v) for v in value[1])
    if kind == "set":
        return {decode(v) for v in value[1]}
    if kind == "frozenset":
        return frozenset(decode(v) for v in value[1])
    if kind == "dict":
        return {decode(k): decode(v) for k, v in value[1]}
    raise ValueError(f"unknown kind {kind}")


def encode(value):
    kind = type(value)
    if value is None:
        return ["none"]
    if kind is bool:
        return ["bool", value]
    if kind is int:
        return ["int", str(value)]
    if kind is float:
        return ["float", repr(value)]
    if kind is str:
        return ["str", value]
    if kind is bytes:
        return ["bytes", value.hex()]
    if kind in (list, tuple):
        return [kind.__name__, [encode(v) for v in value]]
    if kind in (set, frozenset):
        # A set's order is not part of its value.
        return [kind.__name__, sorted((encode(v) for v in value), key=json.dumps)]
    if kind is dict:
        return ["dict", [[encode(k), encode(v)] for k, v in value.items()]]
    return ["other", f"{kind.__module__}.{kind.__qualname__}"]


def canonical(value):
    """A recorded value with its sets in the order `encode` gives."""
    kind = value[0]
    if kind in ("list", "tuple"):
        return [kind, [canonical(v) for v in value[1]]]
    if kind in ("set", "frozenset"):
        return [kind, sorted((canonical(v) for v in value[1]), key=json.dumps)]
    if kind == "dict":
        return ["dict", [[canonical(k), canonical(v)] for k, v in value[1]]]
    return value


def call_with(function, args, keywords):
    """`function` on recorded `args` (every parameter in order), the last
    `len(keywords)` of them by name, as the original takes them."""
    if not keywords:
        return function(*args)
    n = len(args) - len(keywords)
    return function(*args[:n], **dict(zip(keywords, args[n:])))


def outcome_of(function, args, keywords):
    try:
        return {"result": encode(call_with(function, args, keywords))}
    except Exception as e:  # noqa: BLE001 - the function's own exception
        return {"raised": [type(e).__name__, str(e)]}


def rust_outcome(rust, args):
    status, value = rust(*args)
    if status == 0:
        return {"result": encode(value)}
    if status == 1:
        return {"raised": [value[0], value[1]]}
    if status == 2:
        return {"fallback": value}
    return {"panic": value}


def short(value, limit=300):
    text = json.dumps(value, ensure_ascii=False)
    return text if len(text) <= limit else text[:limit] + "..."


def timed(function, calls, keywords, seconds):
    """Seconds per call of `function` over `calls`, repeated for about
    `seconds` (at least once)."""
    rounds = 0
    started = time.perf_counter()
    while True:
        for args in calls:
            try:
                call_with(function, args, keywords)
            except Exception:  # noqa: BLE001 - timed as it ran
                pass
        rounds += 1
        elapsed = time.perf_counter() - started
        if elapsed >= seconds:
            return elapsed / (rounds * len(calls)), rounds


def main(argv):
    if len(argv) != 4:
        print("usage: partial_calls.py <linked copy> <calls.json> <seconds>", file=sys.stderr)
        return 2
    copy = os.path.realpath(argv[1])
    with open(argv[2], encoding="utf-8") as handle:
        given = json.load(handle)
    recorded = given["calls"]
    seconds = float(argv[3])
    # What the project prints while it loads or runs goes to stderr; stdout
    # carries the answer only.
    answer = sys.stdout
    sys.stdout = sys.stderr
    sys.path.insert(0, copy)
    out = {"python": ".".join(str(p) for p in sys.version_info[:3]), "functions": {}}
    for key in sorted(recorded):
        rel, _, name = key.partition(":")
        dotted = rel[:-3].replace("/", ".")
        if dotted.endswith(".__init__"):
            dotted = dotted[: -len(".__init__")]
        module = importlib.import_module(dotted)
        rust = getattr(module._rustport_ext, name)
        original = getattr(module, f"_rustport_orig_{name}")
        linked = getattr(module, name)
        keywords = tuple(given.get("keyword_only", {}).get(key, []))
        report = {"calls": 0, "same": 0, "different": 0, "shown": [], "fallbacks": {},
                  "unusable": 0, "original_differs": 0}
        usable = []
        for call in recorded[key]:
            if "unencodable" in call or "args" not in call:
                report["unusable"] += 1
                continue
            report["calls"] += 1
            expected = ({"result": canonical(call["result"])} if "result" in call
                        else {"raised": call["raised"]})
            again = outcome_of(original, [decode(a) for a in call["args"]], keywords)
            if again != expected:
                report["original_differs"] += 1
            got = rust_outcome(rust, [decode(a) for a in call["args"]])
            # Timed as the program runs them, going back to the original too.
            usable.append([decode(a) for a in call["args"]])
            if "fallback" in got:
                why = got["fallback"]
                report["fallbacks"][why] = report["fallbacks"].get(why, 0) + 1
                continue
            if got == expected:
                report["same"] += 1
            else:
                report["different"] += 1
                if len(report["shown"]) < SHOWN:
                    report["shown"].append({"args": short(call["args"]), "expected": short(expected),
                                            "rust": short(got)})
        if usable and seconds > 0:
            original_s, original_rounds = timed(original, usable, keywords, seconds)
            linked_s, linked_rounds = timed(linked, usable, keywords, seconds)
            report["bench"] = {
                "original_us": original_s * 1e6,
                "rust_us": linked_s * 1e6,
                "speedup": original_s / linked_s if linked_s > 0 else math.inf,
                "rounds": [original_rounds, linked_rounds],
            }
        out["functions"][key] = report
    json.dump(out, answer, sort_keys=True)
    answer.write("\n")
    answer.flush()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
