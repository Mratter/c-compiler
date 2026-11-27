# Progress

M0 is complete. M1 has a working x86-64 Linux back end. Run `./scripts/check.ps1`
from PowerShell with the Docker Desktop Linux engine running.

| x86-64 Linux, optimizations off | Passed | Total | Other outcomes |
| --- | ---: | ---: | --- |
| c-testsuite single-exec | 69 | 220 | 151 rejected during translation |
| GCC torture execute | 75 | 1779 | 1248 rejected during translation, 456 require unsupported harness features |
| Project execution regressions | 8 | 8 | All passed |

The check builds the compiler, runs its Rust tests and executes the generated programs.
`results/x86-64.json` identifies the compiler binary by SHA-256, records the input and
image pins, and lists every case. GCC execute is a baseline at the default settings.
Its denominator includes the IEEE and builtins sub-suites. The runner counts helper
translation units as part of their parent test.

## What works

The preprocessor reads headers, expands object and function macros, handles
stringification and token pasting, and evaluates integer conditional directives.
The parser resolves typedefs in scope and checks assignments, returns and calls
for the supported types. The emitter handles signed int and char, pointers,
fixed-size arrays, file-scope objects, recursion, loops and narrow string literals.
The system assembler and linker turn its output into Linux executables.

## Resume here

1. Implement short, long and unsigned integer types, literal suffixes, promotions and
   conversions. Exercise the boundaries using GCC reference cases. The compiler reaches
   the declarations from glibc's stdio header and rejects a long integer type.
2. Add struct and union layout, member access and aggregate initializers. Struct
   declarations are the most common first translation error in GCC execute.
3. Extend declarators for qualified types, function pointers and variadic function
   prototypes. Rerun both suites and inspect the per-case changes before starting M2.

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
