# Dependencies

The compiler uses the Rust standard library. Its Cargo manifest holds the working name.
Rustup supplies the toolchain and Linux target in `rust-toolchain.toml`. The Windows
build uses the installed Visual Studio linker. Rust's bundled linker builds the static
Linux compiler executable from Windows. These tools build the compiler itself.

The x86-64 back end emits GNU assembly for Linux. The test runner invokes the system
assembler and linker through `gcc -x assembler`. The linker supplies the normal C
startup objects and glibc. The suite runner queries GCC for its installed header path
and passes the include directories to the project preprocessor. The real-program runners also build
the same inputs with GCC as a reference. Python’s gzip module checks zlib streams.
Lua links the image’s readline library and loads the test suite’s shared objects.
The pinned Debian locales-all package matches the image’s glibc. The runner extracts
it privately for each Lua run and sets LOCPATH for the test process. SQLite links libm,
libdl and pthreads for the Linux workload.
The calling convention follows the [AMD64 psABI](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex).

## Test inputs and tools

PowerShell and curl fetch the official archives. Each archive has a URL and checksum
in `scripts/sources.json`. The default check verifies the cached bytes before use.
Downloads live in `vendor/downloads/`.

| Input | Role |
| --- | --- |
| c-testsuite | Its single-exec cases specify the exit status and expected combined output. |
| GCC release archive | Only the gcc.c-torture/execute directory is unpacked for the suite. |
| zlib | First library build and upstream test target. |
| Lua and its matching tests | Interpreter build and official language tests. |
| SQLite amalgamation | Database build and reference query workload. |
| Csmith and libcsmith-dev | Generate seeded C programs and supply their checksum runtime headers. |
| Debian Clang 14 | Independent Linux oracle. libclang-cpp14, libclang-common-14-dev, libllvm14 and libz3-4 supply its runtime libraries and headers. |
| Git release tarball | Larger multi-file program with a shell test suite. |

Docker Desktop runs the Linux/amd64 manifest of the official GCC Bookworm image
in `scripts/image.txt`. Python's standard library, tar, GNU binutils and glibc in
that image run the execution suites. The check disables container networking and
limits the container to four CPUs and four GB of RAM. Rust and the suite runner
also limit parallel work to four jobs. Rustfmt formats the Rust source. Clippy checks it
for common mistakes during development.
