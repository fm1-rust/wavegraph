#!/bin/sh
# Regenerate the embedded assets after editing wg338.svg. Cargo uses the checked-in files.
# Requires Inkscape, ImageMagick and GNU windres (binutils-mingw-w64).
set -eu
cd "$(dirname "$0")"
artwork=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

for size in 16 24 32 48 64 128 256 880; do
    inkscape "$artwork/wg338.svg" --export-width="$size" --export-filename="$size.png"
done
magick 128.png -depth 8 "rgba:$artwork/wg338-128.rgba"
# Leave room around the faceplate in the Dock.
magick 880.png -background none -gravity center -extent 1024x1024 -strip "PNG32:$artwork/wg338-1024.png"
magick 16.png 24.png 32.png 48.png 64.png 128.png 256.png -units Undefined -density 0x0 -strip wg338.ico
printf '1 ICON "wg338.ico"\n' > wg338.rc
"${WINDRES:-x86_64-w64-mingw32-windres}" --preprocessor=cpp -J rc -O res \
    -i wg338.rc -o "$artwork/wg338.res"
