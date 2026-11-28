# C compiler in Rust

A C compiler written from scratch: its own preprocessor, parser and type checker, an SSA
optimizer with a linear-scan register allocator, an x86-64 back end that emits GNU assembly
for Linux, and a WebAssembly back end that writes binary modules. The compiler itself also
builds to WebAssembly and runs in a browser playground. GCC and Clang are used only as
reference compilers in the tests, and the system assembler and linker finish native programs.

Every number below is regenerated from the files under `results/` by `scripts/report.py`
when `./scripts/check.ps1` runs. Nothing in these tables is typed by hand.

## Outside test suites

c-testsuite and the GCC torture `execute` directory are pinned in `scripts/sources.json`.
A case passes only when it compiles, links, runs and (for c-testsuite) prints the expected
output. Every case stays in the denominator: a test whose DejaGnu directives cannot be
honoured for the target, or that needs a feature this compiler lacks, counts as not passed
and is listed with its reason in the report.

<!-- suites -->
| Back end | c-testsuite | GCC execute | Project regressions | Report |
| --- | ---: | ---: | ---: | --- |
| x86-64, -O0 | 219/220 | 1593/1779 | 29/29 | [x86-64.json](results/x86-64.json) |
| x86-64, -O2 | 219/220 | 1553/1779 | 29/29 | [x86-64-O2.json](results/x86-64-O2.json) |
| wasm32, -O0 | 219/220 | 1586/1779 | 29/29 | [wasm32.json](results/wasm32.json) |
| wasm32, -O2 | 219/220 | 1548/1779 | 29/29 | [wasm32-O2.json](results/wasm32-O2.json) |
<!-- /suites -->

At -O2 the compiler defines `__OPTIMIZE__`, and some torture tests then expect GCC's
folding of string builtins, dead-code elimination of a call to an undefined `link_error`,
or inlining. Those cases pass at -O0 and fail at -O2; the table of causes below lists them
apart from other failures.

<!-- buckets -->
| Cause of a GCC execute case not passing | x86-64 -O0 | x86-64 -O2 | wasm32 -O0 | wasm32 -O2 |
| --- | ---: | ---: | ---: | ---: |
| assembly input or .x target script | 43 | 43 | 43 | 43 |
| passes at -O0, fails at -O2 | 0 | 41 | 0 | 39 |
| other translation rejected | 41 | 41 | 39 | 39 |
| nested functions or trampolines | 25 | 25 | 26 | 26 |
| GCC features not implemented (__builtin_apply, return address, decimal float) | 19 | 19 | 19 | 19 |
| directive or option this harness does not accept | 5 | 5 | 11 | 11 |
| variably modified types beyond block-scope arrays | 9 | 9 | 9 | 9 |
| runtime failure (execution failed) | 5 | 5 | 9 | 8 |
| constant expressions | 8 | 8 | 8 | 8 |
| attributes | 8 | 8 | 7 | 7 |
| complex numbers | 8 | 8 | 8 | 8 |
| __builtin functions | 8 | 8 | 8 | 8 |
| int128 | 3 | 3 | 3 | 3 |
| records by value / va_arg records | 2 | 2 | 2 | 2 |
| needs optimizer (link_error / folded builtins) | 1 | 0 | 0 | 0 |
| WebAssembly lowering gaps | 0 | 0 | 1 | 1 |
| GNU inline assembly | 1 | 1 | 0 | 0 |
| total | 186 | 226 | 193 | 231 |
<!-- /buckets -->

## Real programs

Each program is built from its pinned upstream source with GCC as a reference and with this
compiler at -O0 and -O2, then run through its own tests: zlib's example, coverage and gzip
interoperability tests, Lua 5.4's official suite with its internal test module, a SQLite
query workload whose results must match the GCC build, and Git's Makefile build with 17 of
its upstream test scripts.

<!-- programs -->
| Program | GCC reference | This compiler, -O0 | This compiler, -O2 | Report |
| --- | --- | --- | --- | --- |
| zlib | 3/3 workloads | 3/3 workloads | 3/3 workloads | [zlib.json](results/zlib.json) |
| lua | all.lua passed | all.lua passed | all.lua passed | [lua.json](results/lua.json) |
| sqlite | 6 query groups passed | 6 query groups passed | 6 query groups passed | [sqlite.json](results/sqlite.json) |
| Git | not built with GCC | 17/17 test scripts | 17/17 test scripts | [git.json](results/git.json) |
<!-- /programs -->

## Differential fuzzing

Csmith generates programs with fixed-width integer types and a checksum of their final
state. A program counts only when the GCC and Clang builds agree on its checksum. A mismatch
from this compiler at either level is a miscompile; each one found is minimized and kept as
a regression test (see [PROGRESS.md](PROGRESS.md)). The WebAssembly campaign compares the same
programs against the x86-64 oracle checksum.

<!-- fuzz -->
| Campaign | Programs | Matched | Mismatches | No oracle checksum | Oracle disagreement | Other | Raw data |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| check: seeds 1-1024 and 1 kept seed(s), both levels, 4 oracles | 1025 | 908 | 0 | 110 | 7 | 0 | [differential.json](results/differential.json) |
| campaign: x86-64 at -O0 and -O2, oracles GCC -O0, GCC -O2, Clang -O2, seeds 100001-106000 | 6000 | 5298 | 0 | 698 | 0 | 4 | [native.jsonl](results/fuzz/native.jsonl) |
| campaign: wasm32 at -O0 and -O2 against the x86-64 oracle checksum, seeds 100001-104399 | 3879 | 3859 | 16 | 0 | 0 | 4 | [wasm.jsonl](results/fuzz/wasm.jsonl) |

Of the 16 wasm32 differences, 15 disappear when GCC rebuilds the program with Csmith's `L` suffixes removed, which gives each constant its wasm32 type ([wasm-ilp32.json](results/fuzz/wasm-ilp32.json), `scripts/fuzz_ilp32.py`).
<!-- /fuzz -->

## Performance

[BENCHMARKS.md](BENCHMARKS.md) is generated from `results/benchmarks.json`. It gives compile
time, code size and run time for zlib, Lua, SQLite and Git next to GCC and Clang at -O0 and
-O2, and the effect of disabling each SSA pass on each program. This compiler's -O2 code is
smaller and faster than its -O0 code on all four programs. Against GCC -O0 it is close on zlib, somewhat slower on SQLite and Git, and several times slower on the Lua interpreter loop; GCC -O2 is faster on every program.

## Limits

- Not supported: complex integer types, `__builtin_shuffle` and vector conditions, nested functions,
  `__int128`, `scalar_storage_order`, inline assembly with instructions (empty templates
  with operands are accepted), `__builtin_apply` and `__builtin_return_address`, decimal
  floating point, aligned typedefs and alignments above 16 for automatic objects,
  variably modified types other than block-scope arrays, and records by value on wasm32
  in some positions. Complex division uses the textbook formula rather than the IEEE
  special-value rules of Annex G. GNU vectors are records of lanes: they pass by value
  like records, not in vector registers, so they only interoperate with code compiled
  the same way.
- The optimizer does not inline, does not move code out of loops, and has no alias
  analysis: loads are never reused across stores or calls. Floating values are kept as
  bits in general registers, so each floating operation moves through an SSE register.
- On wasm32, calls, `long double` and record values run through the direct code generator
  inside optimized functions, and C control flow uses a dispatch loop rather than
  structured blocks.
- Functions that are variadic, call `setjmp`, use `alloca` or variable length arrays,
  contain statement expressions or take label addresses are not optimized.
- A variable length array declared in a loop is freed when its declaration runs again,
  not at the end of its scope.
- The compiler uses the system assembler and linker for native output.
- The fuzzing oracles are GCC and Clang on x86-64. There is no wasm32 oracle, so a wasm32
  difference from the x86-64 checksum needs a manual check before it counts as a bug.

## Running it

Run `./scripts/check.ps1` from PowerShell with Docker Desktop's Linux engine running. It
builds the compiler, runs the suites in the pinned GCC image with networking disabled,
runs the WebAssembly suites with Node, builds the playground, runs the browser test,
regenerates every file under `results/`, BENCHMARKS.md and the tables above.

To see the compiler's output for one file: `cargo run --locked -- -O2 tests/pointers.c`
(add `--target=wasm32` for a module, `--dump-ssa` for the optimizer's view, `-E` for
preprocessed tokens). [docs/TOUR.md](docs/TOUR.md) walks one function through every stage
and answers 25 questions about the design. [DEPENDENCIES.md](DEPENDENCIES.md) lists every
tool and what it is used for. [PROGRESS.md](PROGRESS.md) records the state and next steps.

To use the playground after a check, run
`python -m http.server 8000 --bind 127.0.0.1 --directory web` and open
`http://127.0.0.1:8000`. The C tab compiles in a worker with the compiler built to
WebAssembly; the Lua and SQLite tabs run programs this compiler built.
