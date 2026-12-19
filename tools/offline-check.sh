#!/usr/bin/env bash
# The acceptance check of M6: with no network at all, `anuvox prepare` on a film never seen
# before, and playback of the result, translated by the model on this computer, in each
# language given. Uses the recognizer, voices and speaker prints of the owner's settings, and
# settings, data, cache and history of its own, deleted afterwards (models are only read).
# "No network" is a network namespace of its own with only the loopback in it; the check shows
# first that the internet cannot be reached from there and this computer can.
# usage: PYTHON=python-with-numpy offline-check.sh <film> <seconds of it> <server> <model file> <language>...
#   server: llama.cpp's llama-server, or tools/stand-ins/llama-server to check the way without it
set -eu
FILM=$(realpath "$1"); LENGTH=$2; SERVER=$(realpath "$3"); MODEL=$(realpath "$4"); shift 4
PYTHON=${PYTHON:-python3}; SINK=anuvox_offline_check; W=$(mktemp -d)
cd "$(dirname "$0")/.."; cargo build -q --release -p anuvox-cli
BIN=$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release/anuvox
CONFIG=${XDG_CONFIG_HOME:-$HOME/.config}/anuvox/config.toml; DATA=${XDG_DATA_HOME:-$HOME/.local/share}/anuvox
mkdir -p "$W/config/anuvox" "$W/data/anuvox/models"
for m in "$DATA"/models/*; do ln -s "$m" "$W/data/anuvox/models/"; done
[ -d "$DATA/bin" ] && ln -s "$DATA/bin" "$W/data/anuvox/bin"
python3 -I - "$CONFIG" "$SERVER" "$MODEL" > "$W/config/anuvox/config.toml" <<'PY'
import re, sys
skip = False
for line in open(sys.argv[1]).read().splitlines():
    m = re.match(r"\s*\[\[?([^\]]+)\]\]?\s*$", line)
    if m:
        skip = m.group(1).strip() in ("translation", "claude_profiles", "assistant", "providers", "local_model", "privacy")
    if not skip:
        print(line)
print(f'\n[translation]\nprovider = "This computer"\nprovider_model = "{sys.argv[3]}"\n\n[local_model]\nprogram = "{sys.argv[2]}"\n\n[privacy]\nlocal_only = true')
PY
# A film never seen: a piece of the one given, cut without re-encoding.
ffmpeg -nostdin -v error -t "$LENGTH" -i "$FILM" -map 0 -c copy "$W/film.mkv"
MOD=$(pactl load-module module-null-sink sink_name=$SINK)
trap 'pactl unload-module "$MOD"; rm -rf "$W"' EXIT
export W BIN PYTHON SINK LANGS="$*"
unshare --map-root-user --net bash -eu <<'INSIDE'
ip link set lo up
export XDG_CONFIG_HOME="$W/config" XDG_DATA_HOME="$W/data" XDG_CACHE_HOME="$W/cache" XDG_STATE_HOME="$W/state"
if curl -s --max-time 5 -o /dev/null https://1.1.1.1 || curl -s --max-time 5 -o /dev/null https://huggingface.co; then echo "FAILED: the internet can be reached"; exit 1; fi
python3 -I -m http.server 18766 --bind 127.0.0.1 >/dev/null 2>&1 & WEB=$!; sleep 1
curl -s --max-time 5 -o /dev/null http://127.0.0.1:18766/ || { echo "FAILED: this computer cannot be reached"; exit 1; }
kill $WEB
echo "No network: the internet cannot be reached, this computer can."
for L in $LANGS; do
  echo "== prepare, $L"
  "$BIN" prepare "$W/film.mkv" --to "$L"
done
for L in $LANGS; do
  echo "== playback, $L"
  parecord -d $SINK.monitor --rate=8000 --channels=1 --file-format=wav "$W/rec-$L.wav" & REC=$!
  "$BIN" play "$W/film.mkv" --to "$L" --audio-device pulse/$SINK --mpv=--vo=null --mpv=--force-window=no
  sleep 0.3; kill $REC; wait $REC 2>/dev/null || true
  "$PYTHON" -I - "$W/rec-$L.wav" "$W/data/anuvox" "$L" <<'PY'
import json, os, sqlite3, subprocess, sys, numpy as np
rec, data, lang = sys.argv[1:]; SR = 8000
pcm = lambda p: np.frombuffer(subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-i", p, "-ac", "1", "-ar", str(SR), "-f", "f32le", "-"], capture_output=True, check=True).stdout, "<f4")
rec = pcm(rec)
dub = [json.loads(d) for (d,) in sqlite3.connect(data + "/anuvox.db").execute("SELECT data FROM dub WHERE target = ? ORDER BY made DESC", (lang,))][0]
lines = [l for l in dub["lines"] if l["clip"]]
def found(l):
    piece = pcm(os.path.join(data, "clips", l["clip"]))[: SR // 2]
    a = max(0, int((l["start"] - 1) * SR)); w = rec[a : int((l["start"] + 1) * SR) + len(piece)]
    if len(w) < len(piece) or (piece ** 2).sum() < 1e-6: return False
    n = len(w) + len(piece); c = np.fft.irfft(np.fft.rfft(w, n) * np.conj(np.fft.rfft(piece, n)), n)[: len(w) - len(piece) + 1]
    cs = np.concatenate([[0], np.cumsum(w.astype(float) ** 2)]); e = np.sqrt((cs[len(piece):] - cs[: -len(piece)]) * (piece ** 2).sum()) + 1e-9
    return float((c[: len(e)] / e).max()) > .5
heard = sum(found(l) for l in lines)
said = [l["translation"] for l in lines[:3]]
print(f"{lang}: made with {dub['made_with'].split(' + ')[0]}; {len(lines)} dubbed lines, {heard} heard in the recording; first: {said}")
if not lines or heard < 0.9 * len(lines): sys.exit("FAILED: dubbed lines missing from the playback")
PY
done
echo "All of it with no network."
INSIDE
