#!/usr/bin/env bash
# Runs a command with the real recognizer, voices and speaker program of the owner's settings,
# the stand-in translator, and settings, data, cache and history of its own, which are deleted
# afterwards (the models are only read). STANDIN_LOG in the command's environment is the
# translator's log, a line for each answer; STANDIN_BEHAVE="5 5" makes it take that long.
# usage: with-real-engines.sh <command> [arguments...]
set -eu
HERE=$(cd "$(dirname "$0")" && pwd); W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
CONFIG=${XDG_CONFIG_HOME:-$HOME/.config}/anuvox/config.toml; DATA=${XDG_DATA_HOME:-$HOME/.local/share}/anuvox
mkdir -p "$W/config/anuvox" "$W/data/anuvox/models" "$W/profile"
for m in "$DATA"/models/*; do ln -s "$m" "$W/data/anuvox/models/"; done
[ -d "$DATA/bin" ] && ln -s "$DATA/bin" "$W/data/anuvox/bin"
[ -n "${STANDIN_BEHAVE:-}" ] && echo "$STANDIN_BEHAVE" > "$W/profile/behave"
python3 -I - "$CONFIG" "$HERE/stand-ins/claude" "$W/profile" > "$W/config/anuvox/config.toml" <<'PY'
import re, sys
skip = False
for line in open(sys.argv[1]).read().splitlines():
    m = re.match(r"\s*\[\[?([^\]]+)\]\]?\s*$", line)
    if m:
        skip = m.group(1).strip() in ("translation", "claude_profiles", "assistant", "providers")
    if not skip:
        print(line)
print(f'\n[translation]\nprofile = "stand-in"\n\n[[claude_profiles]]\nname = "stand-in"\nconfig_dir = "{sys.argv[3]}"\nbinary = "{sys.argv[2]}"')
PY
STANDIN_LOG="$W/profile/log" XDG_CONFIG_HOME="$W/config" XDG_DATA_HOME="$W/data" XDG_CACHE_HOME="$W/cache" XDG_STATE_HOME="$W/state" "$@"
