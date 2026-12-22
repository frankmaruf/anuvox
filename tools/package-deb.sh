#!/usr/bin/env bash
# Builds the Debian package of Anuvox for this computer's kind (amd64): the window and the
# command line, the desktop entry with the file types it opens, its icon and description, and,
# where they are built here, the programs that come with it (the speaker prints and the
# OmniVoice voice). Nothing is installed; the package is written to the folder given.
# usage: package-deb.sh <out folder>
#   SPEAKERS=path of anuvox-speakers, OMNIVOICE=folder of the omnivoice.cpp build (optional)
set -eu
OUT=$(realpath "$1"); mkdir -p "$OUT"
cd "$(dirname "$0")/.."; HERE=$(pwd)
META=$(cargo metadata --format-version 1 --no-deps)
# A build of its own, in which no folder of this computer is named (panic messages name their
# source files): the package says nothing about who built it.
TARGET=$(python3 -I -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])' <<< "$META")/package
CARGO_TARGET_DIR="$TARGET" RUSTFLAGS="--remap-path-prefix=$HOME=home --remap-path-prefix=$HOME/.cargo=cargo --remap-path-prefix=$HERE=anuvox" \
  cargo build -q --release -p anuvox-cli -p anuvox-app
VERSION=$(python3 -I -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "anuvox-cli"))' <<< "$META")
ARCH=$(dpkg --print-architecture)
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
R="$W/anuvox_${VERSION}_$ARCH"; LIB="$R/usr/lib/anuvox"; DOC="$R/usr/share/doc/anuvox"
install -D -m 755 "$TARGET/release/anuvox" "$R/usr/bin/anuvox"
install -D -m 755 "$TARGET/release/anuvox-app" "$R/usr/bin/anuvox-app"
install -D -m 644 packaging/linux/anuvox.desktop "$R/usr/share/applications/anuvox.desktop"
install -D -m 644 packaging/linux/anuvox.svg "$R/usr/share/icons/hicolor/scalable/apps/anuvox.svg"
# Pictures of fixed sizes too, for the places that do not draw SVG.
for size in 16 22 24 32 48 64 128 256; do
  mkdir -p "$R/usr/share/icons/hicolor/${size}x${size}/apps"
  magick -background none -density 384 packaging/linux/anuvox.svg -resize "${size}x${size}" "$R/usr/share/icons/hicolor/${size}x${size}/apps/anuvox.png"
done
install -D -m 644 packaging/linux/anuvox.metainfo.xml "$R/usr/share/metainfo/anuvox.metainfo.xml"
install -D -m 644 packaging/linux/copyright "$DOC/copyright"
install -m 644 LICENSE "$DOC/LICENSE"
install -m 644 crates/anuvox-app/fonts/OFL-1.1.txt "$DOC/fonts.OFL-1.1"
HOST=$(rustc -vV | sed -n 's/^host: //p')
tools/third-party.py "$HOST" Cargo.toml anuvox-app anuvox-cli | gzip -9n > "$DOC/THIRD-PARTY.gz"
ELF=("$R/usr/bin/anuvox" "$R/usr/bin/anuvox-app")
# Programs that come with Anuvox: found in lib/anuvox beside the folder of its own programs.
SPEAKERS=${SPEAKERS:-$HOME/.cache/anuvox-dev/speakers-target/release/anuvox-speakers}
# Else the copy built for this computer earlier (tools/speakers/README.md).
[ -f "$SPEAKERS" ] || SPEAKERS=${XDG_DATA_HOME:-$HOME/.local/share}/anuvox/bin/anuvox-speakers
if [ -f "$SPEAKERS" ]; then install -D -m 755 "$SPEAKERS" "$LIB/anuvox-speakers"; ELF+=("$LIB/anuvox-speakers")
  tools/third-party.py "$HOST" tools/speakers/Cargo.toml anuvox-speakers | gzip -9n > "$DOC/anuvox-speakers.THIRD-PARTY.gz"
  install -m 644 packaging/licences/onnxruntime.LICENSE "$DOC/"
  gzip -9nc packaging/licences/onnxruntime.ThirdPartyNotices.txt > "$DOC/onnxruntime.ThirdPartyNotices.gz"
  echo "with anuvox-speakers"; else echo "without anuvox-speakers (not built: tools/speakers)"; fi
OMNIVOICE=${OMNIVOICE:-$HOME/.cache/anuvox-dev/src/omnivoice.cpp}
if [ -x "$OMNIVOICE/build/omnivoice-tts" ]; then
  install -D -m 755 "$OMNIVOICE/build/omnivoice-tts" "$LIB/omnivoice/omnivoice-tts"
  for l in "$OMNIVOICE"/build/libggml*.so.1; do install -m 644 "$(readlink -f "$l")" "$LIB/omnivoice/$(basename "$l")"; done
  # Its own ggml, which is not the system's: the libraries beside it go first.
  printf '#!/bin/sh\nhere=$(dirname "$(readlink -f "$0")")/omnivoice\nLD_LIBRARY_PATH="$here${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" exec "$here/omnivoice-tts" "$@"\n' > "$LIB/omnivoice-tts"
  chmod 755 "$LIB/omnivoice-tts"
  install -D -m 644 "$OMNIVOICE/LICENSE" "$DOC/omnivoice.cpp.LICENSE"
  install -m 644 "$OMNIVOICE/ggml/LICENSE" "$DOC/ggml.LICENSE"
  sed -n '1,/\*\//p' "$OMNIVOICE/vendor/yyjson/yyjson.h" > "$DOC/yyjson.LICENSE"
  install -m 644 "$OMNIVOICE/vendor/cpp-httplib/LICENSE" "$DOC/cpp-httplib.LICENSE"
  ELF+=("$LIB/omnivoice/omnivoice-tts" "$LIB"/omnivoice/libggml*.so.1)
  echo "with omnivoice-tts"
else
  echo "without omnivoice-tts (not built)"
fi
# The libraries the programs need, as Debian names their packages.
mkdir -p "$W/shlibs/debian"; printf 'Source: anuvox\n\nPackage: anuvox\nArchitecture: any\n' > "$W/shlibs/debian/control"
# OmniVoice's own ggml comes with it, and belongs to no package.
SHLIBS=$(cd "$W/shlibs" && dpkg-shlibdeps -O --ignore-missing-info -l"$LIB/omnivoice" "${ELF[@]}" 2> "$W/shlibs/said" | sed -n 's/^shlibs:Depends=//p')
[ -n "$SHLIBS" ] || { cat "$W/shlibs/said"; echo "the libraries the programs need could not be found"; exit 1; }
strip --strip-unneeded "$R/usr/bin/anuvox" "$R/usr/bin/anuvox-app"
# The programs built outside this script name their source files, and OmniVoice its build folder
# as a place for its libraries, under this computer's home. The packaged copies get another
# beginning of the same length, which leads nowhere (the script beside it finds the libraries).
python3 -I - "$HOME" "${ELF[@]}" <<'PY'
import sys
home, new = sys.argv[1].encode(), b"/usr/src"
if len(home) < len(new): sys.exit(f"{sys.argv[1]} is too short to be replaced")
for f in sys.argv[2:]:
    b = open(f, "rb").read()
    if home in b: open(f, "wb").write(b.replace(home, new + b"/" * (len(home) - len(new))))
PY
HOMES=$(for f in "${ELF[@]}"; do strings "$f" | grep -c "$HOME" | sed "s|^|$(basename "$f"): |"; done | grep -v ": 0$" || true)
[ -z "$HOMES" ] || { echo "naming $HOME: $HOMES"; exit 1; }
SIZE=$(du -sk "$R/usr" | cut -f1)
mkdir -p "$R/DEBIAN"
cat > "$R/DEBIAN/control" <<END
Package: anuvox
Version: $VERSION
Architecture: $ARCH
Maintainer: frankmaruf <nobody@localhost>
Homepage: https://github.com/frankmaruf/anuvox
Installed-Size: $SIZE
Depends: $SHLIBS, ffmpeg
Recommends: mpv, whisper.cpp-tools, libggml1-backend-vulkan, llama.cpp-tools, yt-dlp, espeak-ng
Section: video
Priority: optional
Description: video player that can dub films into your language
 Plays everything mpv plays. A film can be dubbed into English, Hindi or Bengali
 while it is watched: what is said is heard, translated and spoken again, in a
 voice for each speaker, in time with the film. Translating is done by Claude
 Code, by a service with a key, or by a model on this computer with no account
 and no internet (llama.cpp-tools). Models are downloaded in the settings.
END
dpkg-deb --root-owner-group --build "$R" "$OUT" > /dev/null
echo "$OUT/$(basename "$R").deb"
