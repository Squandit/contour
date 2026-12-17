#!/usr/bin/env bash
# Saves a gallery of views of both test maps, for comparing texture work
# view by view: the start, each kind of ground, the feet, a boulder, a
# trunk and the forest. Needs a window and a GPU. Usage: scripts/shots.sh
# [outdir] (default shots/). Files are <outdir>/<map>-<pose>.png.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-shots}"
cargo build --release -p contour-game
bin="${CARGO_TARGET_DIR:-target}/release/contour-game"
for map in maps/puit-de-laven/map.ocd maps/local-sprint/map.ocd; do
    [ -f "$map" ] || continue
    BEVY_ASSET_ROOT="$PWD/crates/contour-game" CONTOUR_SHOTS="$out" "$bin" "$map"
done
echo "shots saved in $out"
