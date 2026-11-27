# Progress

M0 is complete. M1 has a working x86-64 Linux back end. Run `./scripts/check.ps1`
from PowerShell with the Docker Desktop Linux engine running.

| x86-64 Linux, optimizations off | Passed | Total | Other outcomes |
| --- | ---: | ---: | --- |
| c-testsuite single-exec | 196 | 220 | 24 translation rejected |
| GCC torture execute | 950 | 1779 | 8 execution failed, 1 link failed, 364 translation rejected, 456 unsupported harness |
| Project execution regressions | 17 | 17 | All passed |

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

1. Build Git from the pinned archive and run upstream repository and command tests.
   zlib passes all three workloads. Lua builds all 39 objects and finishes its official
   all.lua suite, including the internal T module and the dynamic libraries. The run
   reports no locale omissions. SQLite matches the GCC build in all six query groups.
   See `results/zlib.json`, `results/lua.json` and `results/sqlite.json`.
2. Extend initializer and declaration support and inspect the remaining c-testsuite
   and GCC failures. The current back end handles SysV record arguments and returns,
   named bit-fields, and x87 long double values. The check links mixed-record callers
   and providers in both directions with GCC.
3. Implement the SSA optimizer. The default check now runs seeded Csmith programs
   against GCC and Clang at -O0 and -O2. The initial report records translation and
   link failures separately from oracle timeouts in results/differential.json. The WebAssembly target and browser execution follow.

## Decisions and failures

- Lua's standalone tests require readline to echo the input prompt. Its file tests
  require a nonseekable stdin. Running with a pipe and the upstream linux-readline
  settings makes the GCC reference pass. The pinned Debian locales-all package supplies
  the Portuguese locale used by the decimal, collation and character tests. The differential runner also needs Debian Clang and Csmith.
  Its largest new download was libllvm14 (21,840,232 bytes), a runtime dependency
  of the Clang oracle. The project and shared caches had no copy.
- GCC execute 20031003-1 aborts. It expects a particular result for converting
  2147483648.0f to signed int. This is outside the representable range. The case
  counts as an execution failure. The floating regression covers both adjacent
  representable limits. medce-1 needs an optimizer to eliminate a call to link_error.
- Git is the larger real-program target. Its release archive and the zlib, Lua,
  Lua test and SQLite archives are pinned. The Git build stops in git.o on designated initializers. The runner
  lists seven pending upstream scripts in results/git.json.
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
