#!/usr/bin/env bash
# Linux x86-64 counterpart of build-windows.ps1. Builds the PC OpenVR driver,
# the receiver and the launcher that embeds them with the headset archive.
# Usage: scripts/build-linux.sh [FrameFingerTuning-ARM64.tar.gz] [--skip-tests]
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
dist=$root/build/linux
package=
skip_tests=0
for arg in "$@"; do
    case $arg in
        --skip-tests) skip_tests=1 ;;
        *) package=$arg ;;
    esac
done
package=${package:-$(dirname "$root")/FrameFingerTuning-ARM64.tar.gz}
[[ -f $package ]] || { echo "Missing headset archive: $package" >&2; exit 1; }
package=$(realpath "$package")

cd "$root"
mkdir -p "$dist"
export CARGO_TARGET_DIR=$dist/target
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=builder"$'\x1f'"--remap-path-prefix=$root=Source"
unset RUSTFLAGS
export FRAME_BUNDLE=$package
export FRAME_SHA=$(sha256sum "$package" | cut -d' ' -f1)
# Same rule as build-windows.ps1: hash the single-line manifest without its line ending.
export FRAME_RELEASE=$(tar -xOzf "$package" payload.json | python3 -c '
import hashlib, sys
lines = sys.stdin.buffer.read().decode().splitlines()
if len(lines) != 1 or not lines[0]:
    sys.exit("Invalid headset release manifest")
print(hashlib.sha256(lines[0].encode()).hexdigest())')
export FRAME_PC_DRIVER=$dist/driver_framecurl_link.so
export FRAME_AUTO=$CARGO_TARGET_DIR/release/FrameCurlAuto

rustc --edition 2021 --crate-type cdylib -C opt-level=2 -C panic=abort -C strip=symbols \
    src/curl/pc.rs -o "$FRAME_PC_DRIVER"
cargo build --offline --locked --release --bin FrameCurlAuto
cargo build --offline --locked --release --bin FrameFingerTuning
if (( ! skip_tests )); then
    cargo test --offline --locked --release
    rustc --edition 2021 --test src/curl/lib.rs -o "$dist/curl-tests"
    "$dist/curl-tests"
    rustc --edition 2021 --test src/curl/pc.rs -o "$dist/pc-driver-tests"
    "$dist/pc-driver-tests"
fi
launcher=$dist/FrameFingerTuning
cp "$CARGO_TARGET_DIR/release/FrameFingerTuning" "$launcher"
check=$("$launcher" --check)
expected="$(stat -c %s "$package") bytes   SHA256 $FRAME_SHA"
[[ $check == "$expected" ]] || { echo "Embedded archive metadata mismatch: $check" >&2; exit 1; }
echo "Verified $check"
echo "Built $launcher"
