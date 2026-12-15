#!/usr/bin/env bash
# Measures dub sync and ducking of the real player on a silent, temporary virtual sink.
# Needs PipeWire or PulseAudio tools, ffmpeg, mpv, and a python3 with numpy (PYTHON=...).
set -eu
cd "$(dirname "$0")/.."
PYTHON=${PYTHON:-python3}; W=$(mktemp -d); SINK=anuvox_sync_check
cargo build -q --release -p anuvox-player --example sync_check
BIN=$(cargo metadata --format-version 1 --no-deps | "$PYTHON" -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release/examples/sync_check
ffmpeg -nostdin -v error -f lavfi -i "color=s=320x180:r=25:d=60" -f lavfi -i "aevalsrc='0.1*sin(2*PI*500*t)+0.4*sin(2*PI*1000*t)*lt(mod(t\,1)\,0.02)':s=48000:d=60" -c:v libx264 -preset ultrafast -c:a flac "$W/test.mkv"
cat > "$W/script.lua" <<'LUA'
mp.add_timeout(12, function() mp.commandv("seek", "31.4", "absolute", "exact") end)
mp.add_timeout(20, function() mp.set_property_bool("pause", true) end)
mp.add_timeout(22, function() mp.set_property_bool("pause", false) end)
mp.add_timeout(30, function() mp.command("quit") end)
LUA
MOD=$(pactl load-module module-null-sink sink_name=$SINK)
trap 'kill ${REC:-} 2>/dev/null || true; pactl unload-module "$MOD"; rm -rf "$W"' EXIT
parecord -d $SINK.monitor --rate=48000 --channels=1 --file-format=wav "$W/rec.wav" & REC=$!
"$BIN" "$W/test.mkv" "$W" $SINK --no-config --vo=null --force-window=no --really-quiet --script="$W/script.lua"
sleep 0.3; kill $REC; wait $REC 2>/dev/null || true
"$PYTHON" - "$W/rec.wav" <<'PY'
import sys, numpy as np
raw = open(sys.argv[1], "rb").read(); x = np.frombuffer(raw[raw.index(b"data") + 8:], "<i2", count=(len(raw) - raw.index(b"data") - 8) // 2).astype(float) / 32768
SR = 48000; X = np.fft.rfft(x); f = np.fft.rfftfreq(len(x), 1 / SR)
def env(f0, bw):
    Y = np.zeros_like(X); m = (f > f0 - bw) & (f < f0 + bw); Y[m] = 2 * X[m]
    full = np.zeros(len(x), complex); full[:len(Y)] = Y; e = np.abs(np.fft.ifft(full)); return e[: len(e) // 48 * 48].reshape(-1, 48).mean(1)
def onsets(e, gap, level):
    t = np.flatnonzero(e > level * np.percentile(e, 99.7)) / 1000; return [a for i, a in enumerate(t) if i == 0 or a - t[i - 1] > gap]
# Beeps under a dubbed line are ducked to 15 %, so they need a low threshold.
o, d, tone = onsets(env(1000, 250), .3, .07), onsets(env(3000, 250), .3, .4), env(500, 60); ref = np.median(tone[tone > 0.3 * tone.max()])
off = [1000 * (t - min(o, key=lambda b: abs(b - t))) for t in d]
print(f"dub lines heard: {len(d)}; offset ms per line:", " ".join(f"{t:.1f}s:{v:+.0f}" for t, v in zip(d, off)))
for name, at in (("line start", 0), ("+100 ms", .1), ("+300 ms", .3)):
    print(f"original level at {name:10s}:", " ".join(f"{tone[min(len(tone)-1, int((t + at) * 1000))] / ref:.2f}" for t in d))
# A seek or pause in the middle of a line legitimately cuts it; those are not line starts.
bad = [v for v in off if abs(v) > 40]; sys.exit(f"{len(bad)} lines off by more than 40 ms" if len(bad) > 2 or len(d) < 6 else 0)
PY
