#!/usr/bin/env bash
# S-1 embedding measurements. usage: run_embed.sh <out_dir> [seconds]
set -u
OUT=$1; SECS=${2:-30}
HERE=$(cd "$(dirname "$0")" && pwd)
T=$HOME/.cache/anuvox-dev/target
FILM=$HOME/.cache/anuvox-dev/clips/video_film_ja/src.mkv
UHD=$HOME/.cache/anuvox-dev/clips/synthetic/uhd-hevc.mkv
M=$HOME/.local/share/anuvox/models/whisper
mkdir -p "$OUT"; R="$OUT/results.jsonl"
asr_loop(){ while true; do whisper-cli -m $M/ggml-large-v3-turbo-q5_0.bin -f $HOME/.cache/anuvox-dev/clips/talk_ja/clip16k.wav -l ja -t 4 -np >/dev/null 2>&1; done; }
mpv_baseline(){ # label media
  local sock=/tmp/anuvox-s1-mpv.sock; rm -f $sock
  mpv --no-config --really-quiet --ao=null --hwdec=auto-safe --loop-file=inf --geometry=1280x720 --title=anuvox-s1-mpv-baseline --input-ipc-server=$sock "$2" & local pid=$!
  sleep "$SECS"
  python3 -I - "$sock" "$1" <<'PY' >> "$R"
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw")
out = {"toolkit": "mpv-baseline", "label": sys.argv[2]}
for i, k in enumerate(["frame-drop-count", "decoder-frame-drop-count", "vo-delayed-frame-count", "estimated-vf-fps", "hwdec-current", "display-fps"]):
    f.write(json.dumps({"command": ["get_property", k], "request_id": i}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if r.get("request_id") == i: out[k.replace("-", "_")] = r.get("data"); break
print(json.dumps(out))
PY
  kill $pid; wait $pid 2>/dev/null
}
run_tk(){ # toolkit label media
  local shot="${SHOT:-$OUT/$1-$2.png}"
  case $1 in
    egui) $T/release/embed-egui "$3" "$SECS" "$shot" "$2" >> "$R" 2>"$OUT/$1-$2.samples";;
    slint) $T/release/embed-slint "$3" "$SECS" "$shot" "$2" >> "$R" 2>"$OUT/$1-$2.samples";;
    qt) $T/qt/embed-qt "$HERE/embed-qt/main.qml" "$3" "$SECS" "$shot" "$2" >> "$R" 2>"$OUT/$1-$2.samples";;
    mpv) mpv_baseline "$2" "$3";;
  esac
  sleep 2
}
for rep in $(seq ${REPS:-1}); do
for tk in ${TOOLKITS:-mpv egui qt slint}; do
  run_tk $tk film720-r$rep "$FILM"
  run_tk $tk uhd-hevc-r$rep "$UHD"
  [ "${SKIP_ASR:-}" = 1 ] && continue
  asr_loop & AP=$!; sleep 3
  run_tk $tk film720+asr-r$rep "$FILM"
  kill $AP; wait $AP 2>/dev/null; pkill -x whisper-cli
  sleep 2
done
done
echo done
