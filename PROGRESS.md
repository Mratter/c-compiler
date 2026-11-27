# Progress

M0 runs end to end. M1 compiles signed int and char functions, nested calls, expressions,
loops, scoped locals, pointers and single-dimension local arrays. The preprocessor
handles comments, line splicing, object and function-like macros, quoted and angle-bracket includes, and integer #if/#elif conditions.
File-scope objects, extern declarations, void functions and narrow string literals also work.
The latest complete measurements are in `results/x86-64.json` from `scripts/check.ps1`.

| x86-64 Linux, default settings | Passed | Total |
| --- | ---: | ---: |
| c-testsuite single-exec | 63 | 220 |
| GCC torture execute | 73 | 1779 |
| Project execution regressions | 5 | 5 |

The suite exposed no output mismatches in the accepted external cases. A local ABI
test caught an overwritten fourth argument. The prologue used rcx as a scratch register
before saving the incoming rcx. The minimized reproducer is `tests/fourth_argument.c`.

## Resume here

1. Extend macro replacement for stringification, token pasting and variadic arguments.
2. Parse typedef names and the aggregate declarations that appear in libc headers.
3. Extend declarators and initializers for aggregates.

Git is the larger real-program target. Source archives are cached and verified. The large
GCC archive exceeded a short download timeout once. The fetch script allows a longer
transfer. The GitHub API rate limit blocked revision lookup, so use `git ls-remote`.
The Rustup binaries in the Windows user profile are outside this shell's PATH.

The GCC result counts each program once, including unimplemented sub-suite harnesses
and DejaGnu directives. The compiler still lacks the types needed by libc headers.
Real program builds, optimizer, differential campaign, WebAssembly and browser work
are pending.
