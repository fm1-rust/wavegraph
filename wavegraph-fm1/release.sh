#!/usr/bin/env bash
# Run inside fm1-build's tagged checkout, before it hashes and attests the files.
set -euo pipefail
prefix=${1:?missing FM-1 product prefix}
export RUSTUP_TOOLCHAIN=1.100.0
tools=$(mktemp -d)
trap 'rm -rf -- "$tools"' EXIT

# Same patched compiler and LLVM archives as fm1-rust's tagged BSP workflow.
install_tools() {
    local repo=$1 tag=$2 hash=$3 dest=$4
    local file="pi32v2-${repo#pi32v2-}-${tag#pi32v2-}-linux-x64.tar.xz"
    curl -fsSL --retry 3 -o "$tools/$file" "https://github.com/jvitkauskas/$repo/releases/download/$tag/$file"
    echo "$hash  $tools/$file" | sha256sum --check
    mkdir "$dest"
    tar -xf "$tools/$file" --strip-components=1 -C "$dest"
}
install_tools pi32v2-rust pi32v2-1.100.0-1 efc89e3cd13b38a22d6698b3d965c0a754bda31c0299afc9b4d73f0a73595690 "$tools/rust"
install_tools pi32v2-llvm pi32v2-23.1.5-5 a20e257b840eb6b212761bfa93a7f3804502940d0035d62790da3d42fefa31e3 "$tools/llvm"

rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --no-self-update
git init -q "$tools/bsp"
git -C "$tools/bsp" fetch -q --depth=1 https://github.com/fm1-rust/fm1-rust.git c7ca320a36bb0e4c50cc504a0248ad83213f1cbc
git -C "$tools/bsp" checkout -q --detach FETCH_HEAD
cargo install --locked --no-default-features --version '=0.2.3' --root "$tools/host" fm1-cli

export RUSTC="$tools/rust/bin/rustc"
export PI32V2_BIN="$tools/llvm/bin"
export PI32V2_TARGET="$tools/bsp/fm1/targets/pi32v2-none.json"
export PATH="$tools/host/bin:$PI32V2_BIN:$PATH"
./wavegraph-fm1/build.sh --firmware-hub "$prefix"

version=${GITHUB_REF_NAME#wavegraph-fm1/v}
image=target/pi32v2-none/firmware/wavegraph-fm1
dist=target/hub-release
mkdir "$dist"
for ext in fwsc bin; do
    cp "$image.$ext" "$dist/wavegraph-fm1-$version.$ext"
done
cp "$tools/bsp/fm1-cli/src/package/hub/"{NOTICE,LICENSE-APACHE,LICENSE-MPL} "$dist/"
cp wavegraph-fm1/INSTALL.md "$dist/"
