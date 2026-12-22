#!/usr/bin/env bash
# Clicks through every screen of Anuvox's window on a silent virtual sink, with a copy of the
# real data, and leaves a picture of each screen. Fails when a button does not do its work.
# usage: window-tour.sh <out folder> <film>...
set -eu
OUT=$(realpath "$1"); shift; mkdir -p "$OUT"; SINK=anuvox_window_tour; W=$(mktemp -d); mkdir "$W/films"
# Copies, because the tour also saves a dubbed film beside the original.
for f in "$@"; do cp -L "$f" "${f%.*}".*.srt "$W/films/" 2>/dev/null || cp -L "$f" "$W/films/"; set -- "$@" "$W/films/$(basename "$f")"; shift; done
cd "$(dirname "$0")/.."; cargo build -q --release -p anuvox-app; cargo build -q --release -p anuvox-llm --example api_stand_in
BIN=$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release/anuvox-app
DATA=${XDG_DATA_HOME:-$HOME/.local/share}/anuvox; mkdir -p "$W/data/anuvox"; cp -r "$DATA/anuvox.db" "$DATA/clips" "$W/data/anuvox/"
MOD=$(pactl load-module module-null-sink sink_name=$SINK)
# The services with a key, answered on this computer.
"${BIN%/anuvox-app}/examples/api_stand_in" > "$W/stand-in" & SP=$!
trap 'kill $SP 2>/dev/null; pactl unload-module "$MOD"; rm -rf "$W"' EXIT
for _ in $(seq 50); do [ -s "$W/stand-in" ] && break; sleep 0.1; done
export STAND_IN=$(head -1 "$W/stand-in")
rm -f "$OUT"/*.ppm "$OUT"/*.png
mkdir -p "$W/config/anuvox"; echo "XDG_PICTURES_DIR=\"$W\"" > "$W/config/user-dirs.dirs"   # screenshots go there too
tools/stand-ins/settings.sh "$W/stand-ins" > "$W/config/anuvox/config.toml"; echo 13 2 | tee "$W/stand-ins/profile/behave" > "$W/stand-ins/other/behave"   # dubs cost nothing here
run() { XDG_DATA_HOME="$W/data" XDG_CONFIG_HOME="$W/config" XDG_CACHE_HOME="$W/cache" "$BIN" --audio-device "pulse/$SINK" "$@"; }
for film in "$@"; do run "$film" --check /dev/null & P=$!; sleep 14; kill $P; wait $P 2>/dev/null || true; done   # a history to show
# Only on the hidden screen: elsewhere it would replace what the user has copied.
if [[ ${WAYLAND_DISPLAY:-} == anuvox-hidden-* ]] && command -v wl-copy >/dev/null; then printf "%s" "$(realpath "$1")" | wl-copy; export ANUVOX_COPIED=1; else echo "(pasting is not tried here)"; fi
echo ";FFMETADATA1" > "$W/chapters"
for i in $(seq 12); do printf '[CHAPTER]\nTIMEBASE=1/1\nSTART=%d\nEND=%d\ntitle=Part %d\n' $((i * 50 - 50)) $((i * 50)) "$i" >> "$W/chapters"; done
run "$@" --mpv "chapters-file=$W/chapters" --tour "$OUT" | tee "$W/said"
for f in "$OUT"/*.ppm; do ffmpeg -nostdin -v error -y -i "$f" "${f%.ppm}.png"; rm "$f"; done
grep -q '^0 of' "$W/said"
