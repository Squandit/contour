#!/usr/bin/env bash
# Plays the game through headless (no window, no GPU) and fails on any
# panic: menus, loading a map, a run, pause, settings, results, the
# course setter and the import screen. clippy can't catch Bevy's runtime
# panics (duplicate components in a bundle and the like); this does.
#
# Needs the full Bevy build in release, so the first run is slow (ages on a
# small machine) and later ones take about a minute. Run it before merging
# game changes when you can. CI runs it too. Not part of scripts/check.sh,
# which stays fast.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --release -p contour-game --test smoke -- --nocapture "$@"
echo "smoke test passed"
