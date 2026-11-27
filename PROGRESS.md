# Progress

Started M0 from the project brief. The source manifest pins both suites, Lua and its
matching tests, zlib, SQLite, and Git. Git is the larger program target because its
own tests exercise a multi-file C application. The Windows toolchain has produced
a static Linux compiler driver. Its current entry point rejects every translation unit.

The first full suite run is pending the GCC archive and official test image downloads.
The GitHub API rate limit blocked revision lookup, so the c-testsuite pin came from
`git ls-remote`. Rustup is installed under the Windows user profile outside this
shell's PATH. The check script finds it there.

Next: validate the full denominator, compile signed integer expressions, then run
function calls and control flow through Linux execution tests.
