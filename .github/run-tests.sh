#!/usr/bin/env bash
# run-tests.sh <slow-1|slow-2|rest>: runs one part of the tests for CI.
#
# The two lists name the slowest files of `tests/`, split so that the parts
# take about as long. `rest` is everything they do not name, so a new test
# file always runs.
set -euo pipefail
cd "$(dirname "$0")/.."

slow_1=(partial_py partial_fill go_registry frontend_py mode_caps)
slow_2=(partial_ts convert partial_c frontend_real fill_go)

# Every test program runs even when one fails, so one run shows all failures.
run() {
  echo "cargo test $*"
  cargo test --locked --no-fail-fast "$@"
}

files=()
case "${1:-}" in
  slow-1) for name in "${slow_1[@]}"; do files+=(--test "$name"); done; run "${files[@]}" ;;
  slow-2) for name in "${slow_2[@]}"; do files+=(--test "$name"); done; run "${files[@]}" ;;
  rest)
    shopt -s nullglob
    for path in tests/*.rs tests/*/main.rs; do
      name=${path#tests/}; name=${name%/main.rs}; name=${name%.rs}
      case " ${slow_1[*]} ${slow_2[*]} " in
        *" $name "*) ;;
        *) files+=(--test "$name") ;;
      esac
    done
    failed=0
    run --lib --bins "${files[@]}" || failed=1
    run --doc || failed=1
    exit "$failed"
    ;;
  *) echo "usage: $0 slow-1|slow-2|rest" >&2; exit 2 ;;
esac
