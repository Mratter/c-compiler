# C compiler in Rust

Run `./scripts/check.ps1` from PowerShell with Docker Desktop's Linux engine running.
The first run downloads the pinned test inputs, Rust target and test image. Later runs
verify the cached inputs and replace `results/x86-64.json` after both suites finish.

The result file contains every case, its outcome, and a diagnostic for each failure or
unsupported test. c-testsuite requires exit zero and matching stdout plus stderr.
The GCC execute score counts each test program once at the compiler's default settings.
Cases with unsupported DejaGnu directives or sub-suite harnesses stay in the denominator.

[Progress](PROGRESS.md) records the current compiler subset and next work.
[Dependencies](DEPENDENCIES.md) explains which tools participate in each build.
