#!/usr/bin/env bash
# Runs a command on an invisible screen of its own: its windows neither disturb the user nor
# feel the user's mouse. Drawing still uses the real graphics chip. Needs KDE's kwin_wayland.
# usage: hidden-screen.sh <command> [arguments]
set -u
NAME=anuvox-hidden-$$; LOG=$(mktemp); BUS=$(mktemp)
# The simulated mouse of examples/drag.rs needs the permission; this screen shows nothing else.
env -u WAYLAND_DISPLAY -u DISPLAY KWIN_WAYLAND_NO_PERMISSION_CHECKS=1 dbus-run-session -- sh -c 'printf %s "$DBUS_SESSION_BUS_ADDRESS" > "$0"; exec "$@"' "$BUS" kwin_wayland --virtual --width 2560 --height 1600 --scale 1.5 --no-lockscreen --no-global-shortcuts --socket "$NAME" > "$LOG" 2>&1 & K=$!
quit() { pkill -P $K 2>/dev/null; kill $K 2>/dev/null; wait $K 2>/dev/null; rm -f "$LOG" "$BUS"; }
trap quit EXIT
for _ in $(seq 50); do [ -S "$XDG_RUNTIME_DIR/$NAME" ] && break; sleep .1; done
[ -S "$XDG_RUNTIME_DIR/$NAME" ] || { echo "no hidden screen:"; tail -5 "$LOG"; exit 1; }
sleep 1
# The desktop's bus is still the user's: a window here must not take their media keys. This
# screen's own window manager is on another, for keeping a window on top.
env -u DISPLAY WAYLAND_DISPLAY="$NAME" ANUVOX_NO_MEDIA_KEYS=1 ANUVOX_KWIN_BUS="$(cat "$BUS")" "$@"
