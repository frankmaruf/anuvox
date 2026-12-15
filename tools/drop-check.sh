#!/usr/bin/env bash
# Drags files onto Anuvox's window with a simulated mouse and looks at what it made of them.
# Run it through hidden-screen.sh. usage: drop-check.sh <film> <another film>
set -u
A=$(realpath "$1"); B=$(realpath "$2"); SINK=anuvox_drop; W=$(mktemp -d); BAD=0
cd "$(dirname "$0")/.."; cargo build -q --release -p anuvox-app --example drag; cargo build -q --release -p anuvox-app
BIN=$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/release
MOD=$(pactl load-module module-null-sink sink_name=$SINK)
export XDG_DATA_HOME=$W/data XDG_CONFIG_HOME=$W/config XDG_CACHE_HOME=$W/cache
"$BIN/anuvox-app" --audio-device pulse/$SINK & APP=$!
trap 'kill $APP 2>/dev/null; wait $APP 2>/dev/null; pactl unload-module "$MOD"; rm -rf "$W"' EXIT
sleep 3
ask() { python3 -I -c 'import sqlite3,sys; print(sqlite3.connect("file:"+sys.argv[1]+"?mode=ro", uri=True).execute(sys.argv[2]).fetchall())' "$W/data/anuvox/anuvox.db" "$1"; }
address() { python3 -I -c 'import pathlib,sys; print(pathlib.Path(sys.argv[1]).as_uri())' "$1"; }
expect() { if grep -q -F -- "$2" <<< "$3"; then echo "ok     $1"; else echo "FAILED $1: $3"; BAD=1; fi; }
drag() { "$BIN/examples/drag" 350 "$@" | tail -1; }
last="select title from item order by seen desc limit 1"
cp "$A" "$W/এক film.mkv"; printf '1\n00:00:01,000 --> 00:00:30,000\nhello\n' > "$W/words.srt"
expect "a film on the start screen" "dropped and finished" "$(drag text/uri-list "$(address "$W/এক film.mkv")")"; sleep 7
expect "  it plays" "এক film" "$(ask "$last")"
expect "subtitles on the film" "dropped and finished" "$(drag text/uri-list "$(address "$W/words.srt")")"; sleep 7
expect "  they belong to it now" "words.srt" "$(ask "select added from item")"
expect "something that is no file" "refused" "$(drag application/x-nothing "nothing")"; sleep 1
expect "two films" "dropped and finished" "$(drag text/uri-list "# a remark" "$(address "$B")" "$(address "$W/এক film.mkv")")"; sleep 7
expect "  the first one plays" "$(basename "${B%.*}")" "$(ask "$last")"
expect "  both are in the queue" "এক film" "$(ask "select data from player_session")"
expect "a name as plain text" "dropped and finished" "$(drag "text/plain;charset=utf-8" "$W/এক film.mkv")"; sleep 7
expect "  it plays" "এক film" "$(ask "$last")"
printf '1\n00:00:01,000 --> 00:00:30,000\nhello\n' > "$W/together.srt"
expect "a film with its subtitles" "dropped and finished" "$(drag text/uri-list "$(address "$W/together.srt")" "$(address "$B")")"; sleep 7
expect "  one film, no subtitle in the queue" "('$(basename "${B%.*}")', 1)" "$(ask "select i.title, i.added like '%together.srt%' from item i order by seen desc limit 1")"
kill -0 $APP 2>/dev/null || { echo "FAILED the window is gone"; BAD=1; }
exit $BAD
