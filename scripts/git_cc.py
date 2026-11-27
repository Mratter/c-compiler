"""Compiler driver for Git's Makefile. Only assembly and linking go through GCC."""
import os
import subprocess
import sys
import tempfile
from pathlib import Path


def main(args):
    if args == ["-v"]:
        print("project C compiler, x86-64 Linux", file=sys.stderr)
        return 0
    if "-c" not in args:
        # Git's link recipes use named object files and archives.
        inputs = [a for i, a in enumerate(args) if not a.startswith("-")
                  and (i == 0 or args[i-1] != "-o")]
        if not inputs or any(Path(a).suffix not in (".o", ".a", ".so") for a in inputs):
            raise ValueError(f"unsupported link input: {inputs}")
        return subprocess.run(["gcc", *args]).returncode

    source = output = None
    flags = ["-fpermissive"]
    inputs = iter(args)
    for arg in inputs:
        if arg == "-o":
            output = next(inputs)
        elif arg in ("-O0","-O2"):
            flags.append(arg)
        elif arg == "-c" or arg in ( "-fPIC", "-g", "-pthread"):
            continue
        elif arg in ("-I", "-D"):
            flags.extend([arg, next(inputs)])
        elif arg.startswith(("-D", "-I")):
            flags.append(arg)
        elif arg.endswith(".c") and source is None:
            source = arg
        else:
            raise ValueError(f"unsupported compilation argument: {arg}")
    if not source or not output:
        raise ValueError("missing source or object filename")
    flags.extend("-I"+p for p in os.environ["PROJECT_C_INCLUDE"].split(os.pathsep))
    with tempfile.TemporaryDirectory() as tmp:
        asm = Path(tmp, "source.s")
        with asm.open("wb") as stream:
            rc = subprocess.run([os.environ["PROJECT_CC"], *flags, source], stdout=stream).returncode
        if rc == 0:
            rc = subprocess.run(["gcc", "-c", "-x", "assembler", asm, "-o", output]).returncode
        if rc:
            print(f"failed to build {source}", file=sys.stderr)
        return rc


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
