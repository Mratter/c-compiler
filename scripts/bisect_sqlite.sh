#!/bin/sh
# Inside the test image: bisect which SSA function breaks the SQLite workload.
# Usage: sh bisect_sqlite.sh lo hi
set -e
work=$(mktemp -d); cd "$work"
unzip -q /repo/vendor/downloads/sqlite-amalgamation-*.zip
src=$(ls -d "$work"/sqlite-amalgamation-*)
inc="-I$(gcc -print-file-name=include) -I/usr/include/x86_64-linux-gnu -I/usr/include"
/compiler -O0 $inc /repo/tests/sqlite/workload.c > w.s && gcc -c -x assembler w.s -o w.o
try() {
  CCOMPILER_SSA=$1-$2 /compiler -O2 -I"$src" $inc "$src/sqlite3.c" > s.s && gcc -c -x assembler s.s -o s.o \
    && gcc -o q s.o w.o -lm -ldl -pthread && rm -rf run && mkdir run && (cd run && timeout 60 ../q > ../out.txt 2>&1)
}
lo=$1; hi=$2
while [ "$lo" -lt "$hi" ]; do
  mid=$(( (lo + hi) / 2 ))
  if try "$lo" "$mid"; then lo=$((mid + 1)); echo "ok up to $mid"; else hi=$mid; echo "fails in $lo-$mid"; fi
done
CCOMPILER_SSA=$lo-$lo CCOMPILER_SSA_TRACE=1 /compiler -O2 -I"$src" $inc "$src/sqlite3.c" 2>&1 >/dev/null | grep "^ssa"
