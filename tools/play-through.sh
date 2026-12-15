#!/usr/bin/env bash
# Plays a whole dubbed film through `anuvox play` into a silent virtual sink, records it, and
# finds every dubbed line in the recording. Takes as long as the film.
# usage: PYTHON=python-with-numpy play-through.sh <film> <language>
set -eu
FILM=$(realpath "$1"); LANG_=$2; PYTHON=${PYTHON:-python3}; SINK=anuvox_play_through; W=$(mktemp -d)
cd "$(dirname "$0")/.."; cargo build -q --release
BIN=$(cargo metadata --format-version 1 --no-deps | "$PYTHON" -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release/anuvox
# A copy of the data, so that the test leaves no trace in the history.
DATA=${XDG_DATA_HOME:-$HOME/.local/share}/anuvox; mkdir -p "$W/data/anuvox"; cp -r "$DATA/anuvox.db" "$DATA/clips" "$W/data/anuvox/"
MOD=$(pactl load-module module-null-sink sink_name=$SINK)
trap 'kill ${REC:-} 2>/dev/null || true; pactl unload-module "$MOD"; rm -rf "$W"' EXIT
parecord -d $SINK.monitor --rate=8000 --channels=1 --file-format=wav "$W/rec.wav" & REC=$!
XDG_DATA_HOME="$W/data" "$BIN" play "$FILM" --to "$LANG_" --audio-device pulse/$SINK --mpv=--vo=null --mpv=--force-window=no
sleep 0.3; kill $REC; wait $REC 2>/dev/null || true
"$PYTHON" - "$W/rec.wav" "$FILM" "$W/data/anuvox" "$LANG_" <<'PY'
import json, os, sqlite3, subprocess, sys, numpy as np
rec, film, data, lang = sys.argv[1:]; SR = 8000
pcm = lambda p: np.frombuffer(subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-i", p, "-ac", "1", "-ar", str(SR), "-f", "f32le", "-"], capture_output=True, check=True).stdout, "<f4")
rec, film = pcm(rec), pcm(film)
dubs = [json.loads(d) for (d,) in sqlite3.connect(data + "/anuvox.db").execute("SELECT data FROM dub WHERE target = ? ORDER BY made DESC", (lang,))]
def find(piece, at, reach):
    a = max(0, int((at - reach) * SR)); w = rec[a : int((at + reach) * SR) + len(piece)]
    if len(w) < len(piece) or (piece ** 2).sum() < 1e-6: return None, 0
    n = len(w) + len(piece); c = np.fft.irfft(np.fft.rfft(w, n) * np.conj(np.fft.rfft(piece, n)), n)[: len(w) - len(piece) + 1]
    cs = np.concatenate([[0], np.cumsum(w.astype(float) ** 2)]); e = np.sqrt((cs[len(piece):] - cs[: -len(piece)]) * (piece ** 2).sum()) + 1e-9
    k = int(np.argmax(c[: len(e)] / e)); return (a + k) / SR - at, float((c[: len(e)] / e)[k])
d = max(dubs, key=lambda d: -abs(d["lines"][-1]["start"] - len(film) / SR))["lines"]; d = [l for l in d if l["clip"]]
gaps = [a["start"] + a["seconds"] + 1 for a, b in zip(d, d[1:]) if b["start"] - a["start"] - a["seconds"] > 5]
orig = [find(film[int(g * SR) : int((g + 2) * SR)], g, 3) for g in gaps]; orig = [l for l, c in orig if c > .9]; base = float(np.median(orig))
print(f"recorded {len(rec) / SR:.1f} s of {len(film) / SR:.1f} s; the film in {len(orig)} pauses, drifting {1000 * (max(orig) - min(orig)):.0f} ms")
found = [find(pcm(os.path.join(data, "clips", l["clip"]))[: SR // 2], l["start"] + base, .6) for l in d]; v = [1000 * o for o, c in found if c > .5]
print(f"dubbed lines found: {len(v)} of {len(d)}; against the film: median {np.median(v):+.0f} ms, from {min(v):+.0f} to {max(v):+.0f}; first 20 {np.median(v[:20]):+.0f}, last 20 {np.median(v[-20:]):+.0f}")
PY
