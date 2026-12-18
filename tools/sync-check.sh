#!/usr/bin/env bash
# Measures dub sync and ducking of the real player on a silent, temporary virtual sink.
# Needs PipeWire or PulseAudio tools, ffmpeg, mpv, and a python3 with numpy (PYTHON=...).
# SYNC_SOUND="clear 250" measures with clear speech and the sound booster on.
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
mp.add_timeout(26.3, function() mp.set_property_number("volume", 50) end)
mp.add_timeout(30, function() mp.command("quit") end)
LUA
MOD=$(pactl load-module module-null-sink sink_name=$SINK)
trap 'kill ${REC:-} 2>/dev/null || true; pactl unload-module "$MOD"; rm -rf "$W"' EXIT
parecord -d $SINK.monitor --rate=48000 --channels=1 --file-format=wav "$W/rec.wav" & REC=$!
"$BIN" "$W/test.mkv" "$W" $SINK --vo=null --force-window=no --really-quiet --script="$W/script.lua"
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
o, d, tone = onsets(env(1000, 250), .3, .07), onsets(env(3000, 250), .3, .05), env(500, 60); voice = env(3000, 250); ref = np.median(tone[(tone > 0.5 * tone.max())])
off = [1000 * (t - min(o, key=lambda b: abs(b - t))) for t in d]
print(f"dub lines heard: {len(d)}; offset ms per line:", " ".join(f"{t:.1f}s:{v:+.0f}" for t, v in zip(d, off)))
for name, at in (("line start", 0), ("+100 ms", .1), ("+300 ms", .3)):
    print(f"original level at {name:10s}:", " ".join(f"{tone[min(len(tone)-1, int((t + at) * 1000))] / ref:.2f}" for t in d))
# The script seeks at 12 s, pauses from 20 to 22 s in the middle of a line, and halves the volume at 26.3 s.
mid = lambda t: voice[int((t + .15) * 1000)]
late = [t for t in d if t > 26.4]; before = [t for t in d if 13 < t < 19]
resumed = [t for t in d if 21.5 < t < 22.6]
ratio = mid(late[0]) / mid(before[0]) if late and before else 0
print(f"dub at volume 50: {ratio:.3f} of full (mpv's own curve: 0.125)")
after = max(tone[int(resumed[0] * 1000) : int(resumed[0] * 1000) + 100]) / ref if resumed else 0
print(f"original in the first 100 ms after the pause: {after:.2f}")
# At volume 50 the beeps under a line are too quiet to find, so the last line has no partner.
starts = [v for t, v in zip(d, off) if t < 26.4 and not 11.9 < t < 12.6 and not 21.5 < t < 22.6]
problems = [f"{len(bad)} lines off by more than 40 ms" for bad in [[v for v in starts if abs(v) > 40]] if bad]
# With the booster, the original is as loud after the seek at 12 s as before it.
import os
loud = lambda a, b: np.percentile(tone[int(a * 1000):int(b * 1000)], 90)
kept = 20 * np.log10(loud(13, 19.5) / loud(5, 11.5))
boosted = any(w.replace(".", "").isdigit() for w in os.environ.get("SYNC_SOUND", "").split())
if boosted:
    print(f"original after the seek against before: {kept:+.1f} dB")
    problems += ["the booster was lost at the seek"] * bool(abs(kept) > 1)
# Boosted, the loud lines at full volume are held under full scale, so the ratio is not mpv's curve.
problems += ["the dub does not follow the volume"] * bool(abs(ratio - .125) > .02 and not boosted) + ["the original is loud after the pause"] * bool(after > .3) + ["too few lines"] * bool(len(starts) < 7)
sys.exit("; ".join(problems) or 0)
PY
