# Progress

Milestones M0 to M8 are reached in form; the numbers below say how far each one goes.
`./scripts/check.ps1` (PowerShell, Docker Desktop running) rebuilds everything and
regenerates every file under `results/`, BENCHMARKS.md and the tables below
(`scripts/report.py`). Do not edit the tables by hand.

## Current results

<!-- suites -->
| Back end | c-testsuite | GCC execute | Project regressions | Report |
| --- | ---: | ---: | ---: | --- |
| x86-64, -O0 | 217/220 | 1169/1779 | 21/21 | [x86-64.json](results/x86-64.json) |
| x86-64, -O2 | 217/220 | 1146/1779 | 21/21 | [x86-64-O2.json](results/x86-64-O2.json) |
| wasm32, -O0 | 214/220 | 1158/1779 | 17/21 | [wasm32.json](results/wasm32.json) |
| wasm32, -O2 | 214/220 | 1136/1779 | 17/21 | [wasm32-O2.json](results/wasm32-O2.json) |
<!-- /suites -->

<!-- programs -->
| Program | GCC reference | This compiler, -O0 | This compiler, -O2 | Report |
| --- | --- | --- | --- | --- |
| zlib | 3/3 workloads | 3/3 workloads | not run | [zlib.json](results/zlib.json) |
| lua | all.lua passed | all.lua passed | not run | [lua.json](results/lua.json) |
| sqlite | 6 query groups passed | 6 query groups passed | not run | [sqlite.json](results/sqlite.json) |
| Git | not built with GCC | 17/17 test scripts | not run | [git.json](results/git.json) |
<!-- /programs -->

<!-- fuzz -->
| Campaign | Programs | Matched | Mismatches | No oracle checksum | Oracle disagreement | Other | Raw data |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| check: seeds 1-1024, both levels, 4 oracles | 1024 | 907 | 0 | 110 | 7 | 0 | [differential.json](results/differential.json) |
<!-- /fuzz -->

Causes of GCC execute cases not passing (`scripts/buckets.py` assigns each failure reason
to one cause; a case passing at -O0 but not at -O2 is listed on its own line):

<!-- buckets -->
| Cause of a GCC execute case not passing | x86-64 -O0 | x86-64 -O2 | wasm32 -O0 | wasm32 -O2 |
| --- | ---: | ---: | ---: | ---: |
| directive or option this harness does not accept | 93 | 93 | 93 | 93 |
| __builtin functions | 81 | 81 | 86 | 86 |
| gnu89 dialect / implicit declarations | 74 | 74 | 74 | 74 |
| other translation rejected | 69 | 69 | 66 | 66 |
| attributes | 58 | 58 | 61 | 61 |
| GNU inline assembly | 61 | 61 | 60 | 60 |
| assembly input or .x target script | 43 | 43 | 43 | 43 |
| GNU vector types | 27 | 27 | 28 | 28 |
| computed goto (label values) | 26 | 26 | 26 | 26 |
| complex numbers | 24 | 24 | 24 | 24 |
| passes at -O0, fails at -O2 | 0 | 23 | 0 | 22 |
| nested functions or trampolines | 16 | 16 | 16 | 16 |
| constant expressions | 16 | 16 | 16 | 16 |
| flexible or empty records | 11 | 11 | 11 | 11 |
| statement expressions | 0 | 0 | 6 | 6 |
| runtime failure (execution failed) | 3 | 3 | 5 | 5 |
| predefined type macros | 3 | 3 | 1 | 1 |
| int128 | 3 | 3 | 3 | 3 |
| WebAssembly lowering gaps | 0 | 0 | 1 | 1 |
| other unsupported harness | 1 | 1 | 1 | 1 |
| needs optimizer (link_error / folded builtins) | 1 | 1 | 0 | 0 |
| total | 610 | 633 | 621 | 643 |
<!-- /buckets -->

## At the start of this session (27 November 2026)

Measured by the check at commit 3a1480b, kept in `results/baseline/`:

<!-- baseline-suites -->
| Back end | c-testsuite | GCC execute | Project regressions | Report |
| --- | ---: | ---: | ---: | --- |
| x86-64, -O0 | 217/220 | 1169/1779 | 21/21 | [baseline/x86-64.json](results/baseline/x86-64.json) |
| x86-64, -O2 | 217/220 | 1146/1779 | 21/21 | [baseline/x86-64-O2.json](results/baseline/x86-64-O2.json) |
| wasm32, -O0 | 214/220 | 1158/1779 | 17/21 | [baseline/wasm32.json](results/baseline/wasm32.json) |
| wasm32, -O2 | 214/220 | 1136/1779 | 17/21 | [baseline/wasm32-O2.json](results/baseline/wasm32-O2.json) |
<!-- /baseline-suites -->

<!-- baseline-buckets -->
| Cause of a GCC execute case not passing | x86-64 -O0 | x86-64 -O2 | wasm32 -O0 | wasm32 -O2 |
| --- | ---: | ---: | ---: | ---: |
| directive or option this harness does not accept | 93 | 93 | 93 | 93 |
| __builtin functions | 81 | 81 | 86 | 86 |
| gnu89 dialect / implicit declarations | 74 | 74 | 74 | 74 |
| other translation rejected | 69 | 69 | 66 | 66 |
| attributes | 58 | 58 | 61 | 61 |
| GNU inline assembly | 61 | 61 | 60 | 60 |
| assembly input or .x target script | 43 | 43 | 43 | 43 |
| GNU vector types | 27 | 27 | 28 | 28 |
| computed goto (label values) | 26 | 26 | 26 | 26 |
| complex numbers | 24 | 24 | 24 | 24 |
| passes at -O0, fails at -O2 | 0 | 23 | 0 | 22 |
| nested functions or trampolines | 16 | 16 | 16 | 16 |
| constant expressions | 16 | 16 | 16 | 16 |
| flexible or empty records | 11 | 11 | 11 | 11 |
| statement expressions | 0 | 0 | 6 | 6 |
| runtime failure (execution failed) | 3 | 3 | 5 | 5 |
| predefined type macros | 3 | 3 | 1 | 1 |
| int128 | 3 | 3 | 3 | 3 |
| WebAssembly lowering gaps | 0 | 0 | 1 | 1 |
| other unsupported harness | 1 | 1 | 1 | 1 |
| needs optimizer (link_error / folded builtins) | 1 | 1 | 0 | 0 |
| total | 610 | 633 | 621 | 643 |
<!-- /baseline-buckets -->

## Resume here

1. The -O2 failures that pass at -O0 are the GCC builtins tests and `link_error` tests:
   with `__OPTIMIZE__` defined they expect string builtins on constant arguments to be
   folded, calls guarded by provably false conditions to disappear, or inlining
   (990208-1, bcp-1, builtin-constant). Each was checked by hand; none is a miscompile.
   Folding them needs symbolic address facts in the constant propagator and an inliner.
2. Performance: this compiler's -O2 code is several times slower than GCC -O0
   (BENCHMARKS.md). Next steps by measured cost: keep floating values in SSE registers
   instead of moving bits through general registers, native calls on wasm32, loop-invariant
   code motion, and a smarter block layout for loops.
3. Remaining front-end buckets: nested functions (needs a static chain), complex integer
   types, `__builtin_shuffle`, variably modified struct members, `scalar_storage_order`,
   and four torture tests that include files from `gcc.dg`, which the harness does not
   unpack.

## Long jobs

The large fuzzing campaign is not part of the check because it runs for hours. To rerun
or extend it (it resumes from the JSON lines already written):

```sh
cargo build --locked --release --target x86_64-unknown-linux-musl
cp target/x86_64-unknown-linux-musl/release/ccompiler target/fuzz/compiler   # record git rev-parse HEAD in target/fuzz/compiler.commit
docker run -d --name ccompiler-fuzz --pull=never --cpus 3 --memory 3g --network none \
  --mount type=bind,source=$PWD,target=/repo,readonly \
  --mount type=bind,source=$PWD/target/fuzz/compiler,target=/compiler,readonly \
  --mount type=bind,source=$PWD/target/fuzz,target=/out \
  $(cat scripts/image.txt) python3 -B /repo/scripts/fuzz.py <first seed> <last seed> /out 3
python -B scripts/fuzz_wasm.py target/fuzz/compiler.exe "$(rustc --print sysroot)" target/fuzz 2
python scripts/fuzz_collect.py        # copies the JSON lines into results/fuzz/
```

On Git Bash set `MSYS_NO_PATHCONV=1` for the docker command. `scripts/quick.sh -O0|-O2
[filter]`, `scripts/quick.sh programs -O2 zlib lua sqlite`, `scripts/quick.sh bench lua` and
`scripts/quick_wasm.sh` are the development loops; they write only under `target/quick`.

## Decisions and dead ends

- A miscompile is bisected with `CCOMPILER_SSA=lo-hi` (which functions use SSA) and
  `CCOMPILER_FUEL_COPIES=n` or `CCOMPILER_FUEL_CSE=n` (how many rewrites fire), then
  reduced with `scripts/reduce.py`. That is how fuzz seed 20176 and the SQLite -O2 crash
  were traced to stack-slot reuse after eviction in the allocator.
- The SQLite bisection first gave a wrong answer because the workload leaves a database
  file in its working directory; each trial now runs in a fresh directory.
- Expression-region spill slots and SSA spill slots were once shared; opaque code that
  ran a region could overwrite an SSA value. They now have separate slots.
- The torture harness evaluates target selectors and option sets per target instead of
  rejecting every directive. Options that only tune GCC's optimizer are accepted as
  no-ops; `-ffast-math`, `-mpc64` and `-std=c89` are not, and leave a test ungraded.
- Four project regressions assumed 64-bit `long`; they now state their expectations in
  terms of `sizeof(long)`, so wasm32 runs them as written.
- The WASI runner now preopens the working directory as `/` and runs libc constructors,
  which c-testsuite 00187 needs to open files.
- The debug Windows compiler overflowed its 1 MB main-thread stack while compiling Lua
  for the playground; the compiler now runs on a 256 MB thread.
- Downloads this session: none.
- Earlier sessions: Lua's standalone tests require readline to echo the input prompt and
  a nonseekable stdin; the pinned Debian locales-all package supplies the Portuguese
  locale. libllvm14 (21,840,232 bytes) is the largest download, a Clang runtime
  dependency. GCC execute 20031003-1 expects one particular result for an out-of-range
  float conversion and counts as a failure.
