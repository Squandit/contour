#!/usr/bin/env bash
# Fast pre-push checks: formatting, clippy and tests for every crate except
# the Bevy game (which CI and the owner build). Takes seconds once warm.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target-lite}"
crates=(-p contour-map -p contour-formats -p contour-render -p contour-terrain -p contour-rules -p contour-world -p contour-sound -p contour-cli)
cargo fmt --all --check
cargo clippy -q "${crates[@]}" --all-targets -- -D warnings
# Judge tests by cargo's own exit code. Piping into `grep -q` can hide a
# failure under pipefail, which is how a red test once printed "passed".
log=$(mktemp)
trap 'rm -f "$log"' EXIT
if ! cargo test -q "${crates[@]}" >"$log" 2>&1; then
    cat "$log"
    echo "tests failed" >&2
    exit 1
fi
grep -E "test result" "$log" | grep -v " 0 passed" || true
echo "checks passed"
