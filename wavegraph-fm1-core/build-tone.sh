#!/bin/sh
set -eu
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
out=${CARGO_TARGET_DIR:-"$root/target"}
WAVEGRAPH_LINK_SCRIPT=wavegraph-app-only.ld "$root/wavegraph-fm1-core/build.sh" \
    --manifest-path "$root/Cargo.toml" -p wavegraph-fm1-core --example tone --target-dir "$out"
exec fm1 package --app-only "$out/pi32v2-none/firmware/examples/tone"
