#!/bin/sh
# Development loop from Git Bash: build the Linux compiler and rerun native suites.
# Usage: scripts/quick.sh -O0|-O2 [case-substring ...]
# Works from a git worktree: vendor/ and results/ come from the main checkout.
set -e
root=$(cd "$(dirname "$0")/.." && pwd -W 2>/dev/null || pwd)
main=$(cd "$root" && cd "$(git rev-parse --git-common-dir)/.." && pwd -W 2>/dev/null || pwd)
cd "$root"
export CARGO_HOME="$main/target/cargo-home"
export CARGO_TARGET_DIR="$main/target/dev"
cargo=${CARGO:-$USERPROFILE/.cargo/bin/cargo.exe}
"$cargo" build --locked --quiet --target x86_64-unknown-linux-musl
mkdir -p "$main/target/quick"
MSYS_NO_PATHCONV=1 docker run --rm --pull=never --platform linux/amd64 --cpus 4 --memory 4g --memory-swap 4g --network none -e "JOBS=${JOBS:-4}" \
  --mount "type=bind,source=$root,target=/repo,readonly" \
  --mount "type=bind,source=$main/vendor,target=/repo/vendor,readonly" \
  --mount "type=bind,source=$main/results,target=/repo/results,readonly" \
  --mount "type=bind,source=$main/target/dev/x86_64-unknown-linux-musl/debug/ccompiler,target=/compiler,readonly" \
  --mount "type=bind,source=$main/target/quick,target=/out" \
  "$(cat scripts/image.txt | tr -d '\r\n')" python3 -u -B /repo/scripts/quick.py "$@"
