#!/usr/bin/env bash
# Runs every light TTS engine+voice once per language, one process each.
PY=$HOME/.cache/anuvox-dev/venv-tts/bin/python
B=/mnt/data/Project/Rust/anuvox/spikes/s0-engines/tts_bench.py
S=$HOME/.cache/anuvox-dev/out/tts_sentences.json
O=$HOME/anuvox-m0-review/tts
M=$HOME/.local/share/anuvox/models
rm -f "$O/tts_results.jsonl"
while read -r eng voice lang; do
  "$PY" -W ignore "$B" "$eng" "$voice" "$lang" "$S" "$O" "$M" 2>&1 | grep -v -i -E 'deprecat|warn' | tail -1
done <<'LIST'
espeak bn bn
espeak hi hi
espeak en en
piper bn_BD-google-medium bn
piper hi_IN-pratham-medium hi
piper hi_IN-priyamvada-medium hi
piper hi_IN-rohan-medium hi
piper en_US-lessac-high en
mms facebook/mms-tts-ben bn
mms facebook/mms-tts-hin hi
mms facebook/mms-tts-eng en
kokoro hf_alpha hi
kokoro hm_omega hi
kokoro af_heart en
kokoro am_michael en
LIST
