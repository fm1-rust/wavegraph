#!/bin/sh
# Wrap a Cargo-built executable in a signed Finder-launchable app.
set -eu
if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    echo "Usage: $0 <wg338 executable> <output.app> [native wg338 executable for credits]" >&2
    exit 2
fi
crate=$(CDPATH='' cd "$(dirname "$0")/.." && pwd)
package=$(cargo pkgid --locked --manifest-path "$crate/Cargo.toml" -p wg338)
version=${package##*[#@]}
contents=$2/Contents
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
iconset=$work/WG-338.iconset
mkdir -p "$iconset" "$contents/MacOS" "$contents/Resources"

source_png=$crate/assets/icon/wg338-1024.png
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z "$size" "$size" "$source_png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$double" "$double" "$source_png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$contents/Resources/WG-338.icns"
cp "$1" "$contents/MacOS/wg338"
cp "$crate/LICENSE-APACHE" "$crate/LICENSE-MIT" "$contents/Resources/"
# Use the native executable to read the embedded notices when cross-packaging.
native=${3:-$contents/MacOS/wg338}
"$native" --pattern-credits > "$contents/Resources/Pattern-NOTICE.txt"
"$native" --font-licenses > "$contents/Resources/Font-LICENSES.txt"
sed "s/@VERSION@/${version%%[-+]*}/g" "$crate/release/Info.plist" > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"
codesign --force --sign - --timestamp=none "$2"
