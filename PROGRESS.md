# Progress

M0 is complete. M1 has a working x86-64 Linux back end. Run `./scripts/check.ps1`
from PowerShell with the Docker Desktop Linux engine running.

| x86-64 Linux, optimizations off | Passed | Total | Other outcomes |
| --- | ---: | ---: | --- |
| c-testsuite single-exec | 110 | 220 | 110 rejected during translation |
| GCC torture execute | 251 | 1779 | 1072 rejected during translation, 456 require unsupported harness features |
| Project execution regressions | 12 | 12 | All passed |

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

1. Implement include_next in the preprocessor. Each of the zlib translation units
   reaches this directive in the pinned limits.h.
2. Add floating types and code generation. The stdio.h declarations reach glibc's
   floating type aliases. The compiler already supports qualified integer types, function
   pointers, scalar stack arguments and integer/pointer variadic access.
3. Inspect the remaining suite failures and drive the full zlib build. The check
   now builds the upstream library and three test drivers from its unmodified archive.
   The GCC reference builds all 18 objects and passes example, infcover and the
   minigzip interoperability workload. This compiler builds 0/18 and runs 0/3.
   The per-file diagnostics and reference results are in `results/zlib.json`.

## Decisions and failures

- Git is the larger real-program target. Its release archive and the zlib, Lua,
  Lua test and SQLite archives are pinned. Their builds and workloads are pending.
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
