#!/usr/bin/env bash
# Checks the Debian package without installing it: unpacks it into a folder of its own, lets
# the desktop find it there as if installed, and opens films the way a file manager does (KDE's
# kde-open, then GLib's gio open). Run on the hidden screen. Settings, data and the choice of
# the default player are of their own and deleted afterwards; the user's are not touched.
# usage: hidden-screen.sh package-check.sh <anuvox_….deb> <film> <another film>
set -eu
DEB=$(realpath "$1"); FILM=$(realpath "$2"); OTHER=$(realpath "$3"); W=$(mktemp -d); SINK=anuvox_package_check
MOD=$(pactl load-module module-null-sink sink_name=$SINK)
cleanup() { [ -n "${APP:-}" ] && kill "$APP" 2>/dev/null; pactl unload-module "$MOD"; rm -rf "$W"; }
trap cleanup EXIT
dpkg-deb -x "$DEB" "$W/root"
mkdir -p "$W/config/anuvox" "$W/data" "$W/cache" "$W/films"
cp -L "$FILM" "$OTHER" "$W/films/"; FILM="$W/films/$(basename "$FILM")"; OTHER="$W/films/$(basename "$OTHER")"
printf 'schema = 1\n[player.mpv]\nao = "null"\n' > "$W/config/anuvox/config.toml"
export XDG_DATA_DIRS="$W/root/usr/share:/usr/share" XDG_DATA_HOME="$W/data" XDG_CONFIG_HOME="$W/config" XDG_CACHE_HOME="$W/cache"
export PATH="$W/root/usr/bin:$PATH"
fail() { echo "FAILED: $*"; exit 1; }
desktop-file-validate "$W/root/usr/share/applications/anuvox.desktop" || fail "the desktop entry is not valid"
TYPE=$(xdg-mime query filetype "$FILM")
grep -q "MimeType=.*$TYPE;" "$W/root/usr/share/applications/anuvox.desktop" || fail "the desktop entry does not name $TYPE"
# What the user does once: "Open with Anuvox", always. Here in settings of their own.
xdg-mime default anuvox.desktop "$TYPE"
[ "$(xdg-mime query default "$TYPE")" = anuvox.desktop ] || fail "the desktop does not see Anuvox as the player for $TYPE"
kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
app() { pgrep -u "$(id -u)" -f "^$W/root/usr/bin/anuvox-app|^anuvox-app .*$W" || true; }
played() { python3 -I - "$W/data/anuvox/anuvox.db" "$1" <<'PY'
import sqlite3, sys
try: rows = sqlite3.connect(sys.argv[1]).execute("SELECT source FROM item").fetchall()
except Exception: rows = []
sys.exit(0 if any(sys.argv[2] in (r[0] or "") for r in rows) else 1)
PY
}
# The programs that come with it are found beside it, and the voice finds its own libraries.
"$W/root/usr/bin/anuvox" needs --to bn > "$W/needs" 2>&1 || true
grep -q "omnivoice.program\|anuvox-speakers" "$W/needs" && fail "a program that comes with Anuvox is not found: $(cat "$W/needs")"
if [ -x "$W/root/usr/lib/anuvox/omnivoice-tts" ]; then
  LD_DEBUG=libs LD_DEBUG_OUTPUT="$W/loaded" "$W/root/usr/lib/anuvox/omnivoice-tts" --help > "$W/voice" 2>&1 || true
  grep -q "error while loading shared libraries\|not found" "$W/voice" && fail "the voice does not start: $(head -3 "$W/voice")"
  # Its ggml from the package, not from where it was built nor from the system.
  for l in libggml.so.1 libggml-base.so.1; do
    grep -h "calling init: .*/$l" "$W"/loaded.* | grep -q "$W/root/usr/lib/anuvox/omnivoice/$l" || fail "the voice takes $l from elsewhere: $(grep -h "calling init: .*/$l" "$W"/loaded.* | head -1)"
  done
  echo "The voice that comes with Anuvox starts, with its own libraries: $(head -1 "$W/voice")"
fi
echo "== kde-open $TYPE"
kde-open "$FILM" >/dev/null 2>&1 &
for _ in $(seq 100); do APP=$(app | head -1); [ -n "$APP" ] && played "$(basename "$FILM")" && break; sleep 0.2; done
[ -n "${APP:-}" ] || fail "kde-open started no Anuvox"
played "$(basename "$FILM")" || fail "Anuvox started but did not play the film"
echo "Anuvox $(tr '\0' ' ' < /proc/$APP/cmdline) plays it"
echo "== gio open, while a film plays"
gio open "$OTHER"
for _ in $(seq 50); do played "$(basename "$OTHER")" && break; sleep 0.2; done
played "$(basename "$OTHER")" || fail "the second film does not play"
[ "$(app | wc -l)" = 2 ] || fail "not two windows: $(app | tr '\n' ' ')"
sleep 1; has() { find "/proc/$1/fd" -lname "$2" 2>/dev/null | grep -q .; }
SECOND=$(app | grep -vx "$APP"); has "$APP" "$FILM" || fail "the first window lost its film"; has "$SECOND" "$OTHER" || fail "the second film is not in the new window"
echo "It plays in a window of its own; the first film goes on."
kill "$SECOND"; for _ in $(seq 50); do kill -0 "$SECOND" 2>/dev/null || break; sleep 0.1; done
echo "== the same, with \"replace the one that plays\" chosen"
printf 'schema = 1\n[player]\none_window = true\n[player.mpv]\nao = "null"\n' > "$W/config/anuvox/config.toml"
gio open "$OTHER"
for _ in $(seq 50); do has "$APP" "$OTHER" && break; sleep 0.2; done
has "$APP" "$OTHER" || fail "the open window did not take the film"
[ "$(app | wc -l)" = 1 ] || fail "a second window opened: $(app | tr '\n' ' ')"
echo "The open window plays it; no second window."
kill "$APP"; for _ in $(seq 50); do kill -0 "$APP" 2>/dev/null || break; sleep 0.1; done
kill -0 "$APP" 2>/dev/null && fail "Anuvox did not end"
APP=
echo "The package opens films from the file manager."
