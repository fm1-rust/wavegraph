#!/bin/sh
# Rebuild the native icons from the SVG with Inkscape and ImageMagick.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

for size in 16 24 32 48 64 128 256 1024; do
    source=wavegraph-dj.svg
    case $size in 16|24) source=wavegraph-dj-small.svg ;; esac
    inkscape "$source" --export-width="$size" --export-filename="$work/$size.png"
done
magick "$work/1024.png" -strip PNG32:wavegraph-dj.png
magick "$work/128.png" -strip PNG32:wavegraph-dj-128.png
magick "$work/16.png" "$work/24.png" "$work/32.png" "$work/48.png" \
    "$work/64.png" "$work/128.png" "$work/256.png" -strip wavegraph-dj.ico
