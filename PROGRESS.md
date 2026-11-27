# Progress

M0 is complete. M1 has a working x86-64 Linux back end. Run `./scripts/check.ps1`
from PowerShell with the Docker Desktop Linux engine running.

| x86-64 Linux, optimizations off | Passed | Total | Other outcomes |
| --- | ---: | ---: | --- |
| c-testsuite single-exec | 190 | 220 | 30 translation rejected |
| GCC torture execute | 516 | 1779 | 1 execution failed, 1 link failed, 805 translation rejected, 456 unsupported harness |
| Project execution regressions | 14 | 14 | All passed |

The check builds the compiler, runs its Rust tests and executes the generated programs.
`results/x86-64.json` identifies the compiler binary by SHA-256, records the input and
image pins, and lists every case. GCC execute is a baseline at the default settings.
Its denominator includes the IEEE and builtins sub-suites. The runner counts helper
translation units as part of their parent test.

## What works

The preprocessor reads headers, expands object and function macros, handles
stringification and token pasting, and evaluates integer conditional directives.
The parser resolves typedefs in scope and checks assignments, returns and calls
for the supported types. The emitter handles LP64 integer types and scalar casts, pointers,
fixed-size arrays, file-scope objects, recursion, loops and narrow string literals.
The system assembler and linker turn its output into Linux executables.

## Resume here

1. Build Lua with its matching official suite, including the internal test module
   and dynamically loaded test libraries. The full check builds all 18 zlib objects
   and passes upstream example, infcover, and the two-way minigzip interoperability
   workload with both the project compiler and GCC. See `results/zlib.json`.
2. Implement bit-field layout and operations. Defining the target integer limits lets
   several GCC tests exercise branches they previously skipped.
3. Extend the initializer and declaration rules using the remaining c-testsuite cases.
   The x86-64 back end now handles float and double arithmetic, register and stack
   calls, variadic arguments, switch, goto and compound assignments. Long double
   declarations have the target layout. Evaluating long double values is unsupported.

## Decisions and failures

- GCC execute 20031003-1 aborts. It expects a particular result for converting
  2147483648.0f to signed int. This is outside the representable range. The case
  counts as an execution failure. The floating regression covers both adjacent
  representable limits. medce-1 needs an optimizer to eliminate a call to link_error.
- Git is the larger real-program target. Its release archive and the zlib, Lua,
  Lua test and SQLite archives are pinned. Lua, SQLite and Git builds and workloads are pending.
- A fourth argument went missing because the prologue reused rcx while saving the
  preceding parameters. `tests/fourth_argument.c` reproduces the wrong result.
  A C function named rax exposed an assembler syntax error in the function size
  directive. `tests/register_name.c` covers it.
- The suite runner reads the pinned archives for every measurement. The GCC archive
  exceeded a short download timeout during setup. The fetch script allows a longer
  transfer and verifies the published SHA-512. GitHub's API rate limit blocked
  revision lookup, so the c-testsuite revision came from `git ls-remote`.
- The Windows Rustup installation is outside this shell's PATH. The check script
  finds Cargo under the user profile and uses the bundled Rust linker to build a
  static Linux compiler from Windows. A rerun waited on the machine-wide package
  cache. The script now keeps its Cargo cache in `target/cargo-home/`.
- Execution has been checked only on x86-64 Linux. The SSA optimizer, GCC/Clang
  differential campaign, WebAssembly back end, browser playground, benchmarks and
  pipeline tour remain open.
