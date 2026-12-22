#!/usr/bin/env bash
# Builds Anuvox for Windows (64 bit) on Linux and packs it with mpv's library and ffmpeg into a
# zip that needs no installing. Dubbing engines are not in it: none has run on Windows yet.
# usage: package-windows.sh <out folder>      needs: mingw-w64, 7z, zip, unzip, curl and the
# Rust target x86_64-pc-windows-gnu. ANUVOX_WINDOWS_CACHE: where the downloads are kept.
set -eu
mkdir -p "$1"; OUT=$(realpath "$1"); cd "$(dirname "$0")/.."; HERE=$(pwd)
CACHE=${ANUVOX_WINDOWS_CACHE:-$HOME/.cache/anuvox-dev/windows}; mkdir -p "$CACHE"
fetch() { # <file> <sha256> <address>
  [ -e "$CACHE/$1" ] || curl -sSfL -o "$CACHE/$1" "$3"
  echo "$2  $CACHE/$1" | sha256sum -c --quiet
}
# mpv for Windows, built by shinchiro: the builds that mpv.io links to.
MPV=mpv-dev-x86_64-20261210-git-afd386480c.7z
fetch $MPV 9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5 "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/$MPV"
# FFmpeg, built by BtbN, without the parts under the GPL. Builds of a month's last day are kept.
FF=ffmpeg-n8.1.3-1018-g945159fc5b-win64-lgpl-shared-8.1.zip
fetch $FF ee25bbe9f737686b2184ff119cada3f3db3371e73d9a5839c63feaee84537d4e "https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/$FF"
rm -rf "$CACHE/mpv" "$CACHE/ffmpeg"
7z x -y -o"$CACHE/mpv" "$CACHE/$MPV" > /dev/null; unzip -q "$CACHE/$FF" -d "$CACHE/ffmpeg"

T=x86_64-pc-windows-gnu
RUSTFLAGS="-L native=$CACHE/mpv -C target-feature=+crt-static --remap-path-prefix=$HOME=home --remap-path-prefix=$HERE=anuvox" \
  cargo build --release --locked --target $T -p anuvox-app -p anuvox-cli
META=$(cargo metadata --format-version 1 --no-deps)
BIN=$(python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])' <<< "$META")/$T/release
VERSION=$(python3 -I -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "anuvox-app"))' <<< "$META")
for p in anuvox anuvox-app; do
  NEEDS=$(x86_64-w64-mingw32-objdump -p "$BIN/$p.exe" | awk '/DLL Name/{print tolower($3)}' | sort | tr '\n' ' ')
  echo "$p needs: $NEEDS"
  if grep -qE 'libgcc|libwinpthread|libstdc' <<< "$NEEDS"; then echo "needs a DLL that Windows does not have"; exit 1; fi
done
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT; P="$W/Anuvox"; mkdir -p "$P/licences"
cp "$BIN/anuvox.exe" "$BIN/anuvox-app.exe" "$CACHE/mpv/libmpv-2.dll" "$P/"
x86_64-w64-mingw32-strip "$P/anuvox.exe" "$P/anuvox-app.exe"
cp "$CACHE"/ffmpeg/*/bin/{ffmpeg.exe,ffprobe.exe} "$CACHE"/ffmpeg/*/bin/*.dll "$P/"
cp "$CACHE"/ffmpeg/*/LICENSE.txt "$P/licences/FFmpeg.txt"
cp /usr/share/common-licenses/GPL-2 "$P/licences/mpv.txt"   # from Debian and Ubuntu themselves
cp LICENSE "$P/LICENSE.txt"; cp LICENSE "$P/licences/GPL-3.txt"
cp crates/anuvox-app/fonts/OFL-1.1.txt "$P/licences/fonts.txt"
tools/third-party.py $T Cargo.toml anuvox-app anuvox-cli > "$P/licences/Rust libraries.txt"
sed 's/$/\r/' packaging/windows/README.txt > "$P/README.txt"
Z="$OUT/anuvox_${VERSION}_windows_x64.zip"; rm -f "$Z"; (cd "$W" && zip -q -r "$Z" Anuvox)
echo "$Z"
