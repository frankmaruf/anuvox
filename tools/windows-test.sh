#!/usr/bin/env bash
# Builds the Windows test (spikes/s4-windows) and packs it with mpv's library and two clips.
# usage: windows-test.sh <film clip> <4K clip> <out folder>      needs: mingw-w64, 7z, zip
set -eu
FILM=$(realpath "$1"); UHD=$(realpath "$2"); mkdir -p "$3"; OUT=$(realpath "$3")
cd "$(dirname "$0")/../spikes/s4-windows"
CACHE=${ANUVOX_WINDOWS_CACHE:-$HOME/.cache/anuvox-dev/windows}; mkdir -p "$CACHE/mpv-dl" "$CACHE/mpv"
# mpv for Windows, built by shinchiro: the builds that mpv.io links to.
NAME=mpv-dev-x86_64-20261210-git-afd386480c.7z
SUM=9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5
[ -e "$CACHE/mpv-dl/$NAME" ] || curl -sSfL -o "$CACHE/mpv-dl/$NAME" "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/$NAME"
echo "$SUM  $CACHE/mpv-dl/$NAME" | sha256sum -c --quiet
[ -e "$CACHE/mpv/libmpv-2.dll" ] || 7z x -y -o"$CACHE/mpv" "$CACHE/mpv-dl/$NAME" >/dev/null
T=x86_64-pc-windows-gnu
RUSTFLAGS="-L native=$CACHE/mpv -C target-feature=+crt-static" cargo build --release --target $T
BIN=$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/$T/release/anuvox-windows-test.exe
echo "needs: $(x86_64-w64-mingw32-objdump -p "$BIN" | awk '/DLL Name/{print tolower($3)}' | sort | tr '\n' ' ')"
! x86_64-w64-mingw32-objdump -p "$BIN" | grep -i -E 'libgcc|libwinpthread|libstdc' || { echo "needs a DLL that Windows does not have"; exit 1; }
P="$OUT/anuvox-windows-test"; rm -rf "$P" "$P.zip"; mkdir "$P"
cp "$BIN" "$CACHE/mpv/libmpv-2.dll" "$P/"; cp README.txt "$P/"
cp "$FILM" "$P/film.mkv"; cp "$UHD" "$P/uhd.mkv"
(cd "$OUT" && zip -q -r anuvox-windows-test.zip anuvox-windows-test && sha256sum anuvox-windows-test.zip && du -h anuvox-windows-test.zip)
