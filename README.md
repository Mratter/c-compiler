# C compiler in Rust

The compiler emits x86-64 Linux assembly. It builds zlib and the Lua interpreter,
including Lua's internal test module. The check runs Lua's official suite, exercises
zlib in both directions against another gzip implementation, and compares SQLite
queries against the same amalgamation built with GCC. The checked-in JSON records
each workload and the outcome of every external compiler test.

The front end handles integer and floating-point arithmetic, aggregates, bit-fields,
function pointers and variadic calls. Designated initializers, several GNU extensions,
the SSA optimizer and the WebAssembly back end still need work.

Run `./scripts/check.ps1` from PowerShell with Docker Desktop's Linux engine running.
The first run downloads the pinned test inputs, Rust target and test image. Later runs
verify the cached inputs and write the execution-suite and zlib results under `results/`.

The result file contains every case, its outcome, and a diagnostic for each failure or
unsupported test. c-testsuite requires exit zero and matching stdout plus stderr.
The GCC execute score counts each test program once at the compiler's default settings.
Cases with unsupported DejaGnu directives or sub-suite harnesses stay in the denominator.

To inspect the compiler's assembly for a small program, run
`cargo run --locked -- tests/pointers.c`. Pass `-I directory` to add a header search
path. The check script supplies Linux headers from the pinned image.

[Progress](PROGRESS.md) records the current compiler subset and next work.
[Dependencies](DEPENDENCIES.md) explains which tools participate in each build.
