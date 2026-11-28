#!/bin/sh
# Development loop for wasm32 from Git Bash. Usage: scripts/quick_wasm.sh -O0|-O2 [case-substring ...]
set -e
root=$(cd "$(dirname "$0")/.." && pwd)
main=$(cd "$root" && cd "$(git rev-parse --git-common-dir)/.." && pwd)
export CARGO_HOME="$main/target/cargo-home"
export CARGO_TARGET_DIR="$main/target/dev"
cargo=${CARGO:-$USERPROFILE/.cargo/bin/cargo.exe}
(cd "$root" && "$cargo" build --locked --quiet)
sysroot=$("$(dirname "$cargo")/rustc.exe" --print sysroot)
python -B "$root/scripts/quick_wasm.py" "$main/target/dev/debug/ccompiler.exe" "$sysroot" "$@"
