#!/bin/sh
# Compile and run one C file for wasm32 with the dev compiler: scripts/wasm_one.sh file.c [flags]
root=$(cd "$(dirname "$0")/.." && pwd)
src=$1; shift
inc=$(ls -d "$root"/vendor/wasi-libc/usr/include/wasm32-wasi 2>/dev/null)
out=$(mktemp -d "$root/target/one.XXXX")
"$root/target/dev/debug/ccompiler.exe" --target=wasm32 "$@" -I"$root/include" -I"$inc" "$src" > "$out/program.wasm" || exit 3
(cd "$out" && node --no-warnings "$root/scripts/wasm_run.mjs" program.wasm); code=$?
rm -rf "$out"; echo "exit $code"
