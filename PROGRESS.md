# Progress

M3 has native execution evidence for all four real programs. M7 runs in Edge
from a static directory. Run `./scripts/check.ps1` from PowerShell with Docker
Desktop running. The current suite reports were produced by `scripts/suites.py`
and `scripts/wasm_suites.py`.

| Back end | c-testsuite | GCC execute | Project regressions |
| --- | ---: | ---: | ---: |
| x86-64, -O0 | 215/220 | 1091/1779 | 19/19 |
| x86-64, -O2 | 215/220 | 1072/1779 | 19/19 |
| wasm32, -O0 | 211/220 | 1067/1779 | 14/19 |

The raw reports in `results/` identify the compiler and image by digest. Both zlib
builds pass its example, coverage and gzip interoperability checks. Both Lua builds
finish the official suite with its internal T module, dynamic libraries and locales
enabled. SQLite matches GCC on all six query groups including reopen and integrity.
Git builds with its own Makefile. All 17 selected upstream scripts pass,
with 1534 passing cases and 13 prerequisite skips. The TAP records identify each skip.

## Resume here

1. Extend SSA beyond pure integer expressions. The current within-expression passes
   fold constants, reuse expressions and allocate registers from live intervals.
   Check optimized output for all native workloads and add per-pass measurements.
2. Work through remaining ABI, VLA, declaration and GNU extension failures.
   Both native reports include the IEEE and builtins sub-suites. See the individual
   failure reasons before choosing a compiler or harness change.
3. Expand differential coverage, update benchmarks and finish the guided pipeline tour.
   The first Csmith run generated 128 programs. For 115, both project levels and
   all four reference builds agreed. The other 13 produced no oracle checksum.

`scripts/browser.py` passed seven cases in Edge. These cover C execution, an
invalid declaration use, nested longjmp, Lua arithmetic and protected errors,
and two SQLite workloads. The HTTP server serves static files on loopback.
`scripts/build_web.py` records the exact demo sources and hashes. Lua and SQLite
are compiled with the project compiler. The browser SQLite VFS uses memory.
The WASI runtime cannot run shell commands or open host files in the browser.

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
- WebAssembly uses one module for project-generated functions and a second for the pinned libc. The linker only packages the prebuilt library. Node runs the suite modules and Edge runs the playground.
