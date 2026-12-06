#!/bin/sh
# Include the exact linked ELF alongside the packaged CI firmware.
set -eu
wavegraph-fm1/build.sh "$@"
image=${CARGO_TARGET_DIR:-target}/pi32v2-none/firmware/wavegraph-fm1
cp "$image" "$image.elf"
