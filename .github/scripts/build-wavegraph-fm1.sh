#!/bin/sh
set -eu

# The BSP supplies the linker and packager. The SIMD kernels also need
# pi32v2 inline assembly support in the Rust frontend.
version=1.100.0-1
archive="pi32v2-rust-$version-linux-x64.tar.xz"
sha256=efc89e3cd13b38a22d6698b3d965c0a754bda31c0299afc9b4d73f0a73595690
toolchain=$(mktemp -d "$RUNNER_TEMP/wavegraph-rustc.XXXXXX")
curl -fsSL --retry 3 -o "$toolchain/$archive" \
    "https://github.com/jvitkauskas/pi32v2-rust/releases/download/pi32v2-$version/$archive"
printf '%s  %s\n' "$sha256" "$toolchain/$archive" | sha256sum --check
tar -xf "$toolchain/$archive" --strip-components=1 -C "$toolchain"

export RUSTC="$toolchain/bin/rustc"
"$RUSTC" -vV
exec ./wavegraph-fm1/build.sh "$@"
