# Progress

M3 has native execution evidence for all four real programs. M1 and M2 still have
outside-suite failures. Run `./scripts/check.ps1` from PowerShell with the pinned
Docker image available locally.

| x86-64 Linux, optimizations off | Passed | Total | Other outcomes |
| --- | ---: | ---: | --- |
| c-testsuite | 211 | 220 | 9 translation rejected |
| gcc-execute | 986 | 1779 | 5 execution failed, 1 link failed, 331 translation rejected, 456 unsupported harness |
| regressions | 19 | 19 | All passed |

The raw reports in `results/` identify the compiler and image by digest. Both zlib
builds pass its example, coverage and gzip interoperability checks. Both Lua builds
finish the official suite with its internal T module, dynamic libraries and locales
enabled. SQLite matches GCC on all six query groups including reopen and integrity.
Git builds with its own Makefile. All 17 selected upstream scripts pass,
with 1534 passing cases and 13 prerequisite skips. The TAP records identify each skip.

## Resume here

1. Extend the GCC harness to run the IEEE and builtins sub-suites. Continue working
   through the remaining declaration, extended integer and ABI failures.
2. Grow the optimizer beyond straight-line integer expressions. Current -O2 code
   folds constants, merges repeated expressions, discards dead definitions and
   allocates registers or frame slots from live intervals. Control flow, calls and
   floating-point operations still use the direct x86 emitter. Compare every change
   against both native suite reports, the Csmith report and the real-program timings.
3. Implement WebAssembly code generation and run the same outside suites. The
   browser build, Lua and SQLite demos, browser automation and the pipeline tour follow.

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
- Git needs stack allocation, designated initializers, and integer relocations for
  pointer defaults in its option tables. The runner recognizes the upstream TAP skip
  format. An earlier parser missed skips without a dash and reported two script
  failures even though Git had exited successfully.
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
- Execution has been checked on x86-64 Linux. See the resume list for open targets.
