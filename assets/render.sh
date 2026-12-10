#!/bin/sh
# Render the project artwork with Inkscape and ImageMagick. Cargo ships the exports.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

inkscape wavegraph-icon.svg --export-width=512 --export-filename="$work/wavegraph-icon.png"
inkscape wavegraph-wordmark.svg --export-filename="$work/wordmark.png"
# Downsample the original lettering to the LCD. Index 0 is transparent. The
# other three levels retain the dark fill and bright rim, four pixels per byte.
magick "$work/wordmark.png" -filter Lanczos -resize '208x36!' -depth 8 \
    -fx 'ink=floor(a*255*(128+g*255)/383); ((ink>=32)+(ink>=92)+(ink>=140))/3' \
    -alpha off -depth 2 "gray:$work/wordmark.2bpp"

for width in 414 828; do
    inkscape wavegraph-wordmark.svg --export-width="$width" --export-filename="$work/$width.png"
    magick "$work/$width.png" -depth 8 "rgba:$work/wordmark-$width.rgba"
done

mkdir -p ../wavegraph-ui/assets/splash
cp "$work/wavegraph-icon.png" .
cp "$work/wordmark.2bpp" ../wavegraph-fm1/assets/
cp "$work"/wordmark-*.rgba ../wavegraph-ui/assets/splash/
