#!/usr/bin/env bash
# S-2 runner: method A (own cpal output scheduled on mpv clock) or B (dub mixed inside mpv).
# usage: run_s2.sh <A|B> <workdir with orig.mkv, dub.wav> <s2-sync binary> [script]
set -u
MODE=$1; W=$2; BIN=$3
SCRIPT=${4:-"0.3:resume,12:seek=30,20:pause,22:resume,28:speed=1.5"}
SINK=anuvox_s2
MOD=$(pactl load-module module-null-sink sink_name=$SINK sink_properties=device.description=Anuvox-S2)
cleanup(){ kill ${MPV:-} ${REC:-} 2>/dev/null; wait 2>/dev/null; pactl unload-module "$MOD"; }
trap cleanup EXIT
SOCK=$W/mpv-$MODE.sock; rm -f "$SOCK"
parecord -d $SINK.monitor --rate=48000 --channels=2 --file-format=wav "$W/rec_$MODE.wav" & REC=$!
EXTRA=()
[ "$MODE" = B ] && EXTRA=(--audio-file="$W/dub.wav" "--lavfi-complex=[aid1][aid2]amix=inputs=2:normalize=0[ao]")
mpv --no-config --really-quiet --vo=null --pause --audio-device=pipewire/$SINK --input-ipc-server="$SOCK" "${EXTRA[@]}" "$W/orig.mkv" & MPV=$!
for i in $(seq 50); do [ -S "$SOCK" ] && break; sleep 0.1; done
BEEPS=$(seq -s, 2 58); [ "$MODE" = B ] && BEEPS=9999
PULSE_SINK=$SINK "$BIN" "$SOCK" "$BEEPS" 36 "$SCRIPT"
sleep 0.5
