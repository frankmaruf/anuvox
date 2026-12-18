#!/usr/bin/env bash
# Tries the commands of the dub menu with the real engines and the stand-in translator (see
# with-real-engines.sh): a voice for each speaker or one for all, the spoken language corrected
# and found again, another version chosen, one deleted. Silent. Takes a few minutes.
# usage: dub-commands-check.sh <film>
set -eu
FILM=$(realpath "$1"); SINK=anuvox_dub_commands; W=$(mktemp -d)
HERE=$(cd "$(dirname "$0")" && pwd); cd "$HERE/.."
cargo build -q --release -p anuvox-app --example dub_commands
BIN=$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release/examples/dub_commands
# A copy of the film alone, without what lies beside it (a link would be followed there).
cp "$FILM" "$W/"
MOD=$(pactl load-module module-null-sink sink_name=$SINK)
trap 'pactl unload-module "$MOD"; rm -rf "$W"' EXIT
RUST_LOG=${RUST_LOG:-warn} "$HERE/with-real-engines.sh" sh -c '"$0" "$1" "$2" "$STANDIN_LOG"' "$BIN" "$W/$(basename "$FILM")" "$SINK"
