#!/usr/bin/env bash
# Opens Anuvox's window for 30 s per film on a silent virtual sink and measures it: time to the
# first picture, pictures lost, seek time, evenness of the window's frames, use of the processor.
# With MENU=1 a menu stays open, so that the glass is drawn all the time.
# usage: window-check.sh <film>...
set -eu
SINK=anuvox_window_check; W=$(mktemp -d)
cd "$(dirname "$0")/.."; cargo build -q --release -p anuvox-app
BIN=$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release/anuvox-app
MOD=$(pactl load-module module-null-sink sink_name=$SINK)
trap 'pactl unload-module "$MOD"; rm -rf "$W"' EXIT
for film in "$@"; do
  rm -rf "$W/data" "$W/config"; T=$(date +%s%3N)
  XDG_DATA_HOME="$W/data" XDG_CONFIG_HOME="$W/config" bash -c 'time "$0" "$@"' "$BIN" "$film" --audio-device "pulse/$SINK" --check "$W/report" ${MENU:+--check-menu} 2> "$W/time" || { cat "$W/time"; exit 1; }
  grep -v -E '^(real|user|sys|$)' "$W/time" || true
  python3 -I - "$W/report" "$T" "$W/time" "$(basename "$film")" <<'PY'
import json, re, sys
r, t = json.load(open(sys.argv[1])), int(sys.argv[2])
time = dict(re.findall(r"(real|user|sys)\s+\d+m([\d.]+)s", open(sys.argv[3]).read().replace(",", ".")))
print(f"{sys.argv[4]}: {r['size']} {r['decoder'] or 'processor'}; first picture {r['first_picture_at_ms'] - t} ms; lost at start {r['lost_start']}, at the seek {r['lost_seek']}, otherwise {r['lost_steady']}; seek {r['seek_ms']} ms")
print(f"  {r['pictures']} pictures in {r['window_frames']} window frames; between frames median {r['frame_ms_median']}, p95 {r['frame_ms_p95']}, longest {r['frame_ms_max']} ms; processor {float(time['user']) + float(time['sys']):.1f} s")
PY
done
