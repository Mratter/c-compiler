"""Line-based test case reduction for -O2 miscompiles, inside the test image.

Usage: python3 reduce.py <input.c> <output.c> [include dir] [any]
Keeps a candidate when GCC -O0 and this compiler at -O0 agree and this
compiler at -O2 disagrees with them; with `any`, when this compiler at -O0
disagrees with GCC. Deleting lines can introduce undefined
behaviour, so the reduced program is a debugging aid, not a regression test.
"""
import subprocess
import sys
import tempfile
from pathlib import Path

INCLUDES = []
MODE = "levels"


def output(cmd, cwd):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, timeout=20)
    return r.returncode, r.stdout


def interesting(text):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        (work / "s.c").write_text(text)
        if subprocess.run(["gcc", "-O0", "-w", *INCLUDES, "s.c", "-lm", "-o", "ref"], cwd=work,
                          capture_output=True).returncode:
            return False
        try:
            ref = output(["timeout", "2", "./ref"], work)
            if ref[0]:
                return False
            # A candidate with undefined behaviour proves nothing about the compiler.
            if subprocess.run(["gcc", "-O0", "-w", "-fsanitize=undefined", "-fno-sanitize-recover", *INCLUDES,
                               "s.c", "-lm", "-o", "ub"], cwd=work, capture_output=True).returncode:
                return False
            if output(["timeout", "2", "./ub"], work)[0]:
                return False
            runs = []
            for level in ("-O0", "-O2"):
                t = subprocess.run(["/compiler", level, "-fpermissive", *INCLUDES, "s.c"], cwd=work,
                                   capture_output=True, timeout=60)
                if t.returncode:
                    return False
                (work / "s.s").write_bytes(t.stdout)
                if subprocess.run(["gcc", "-x", "assembler", "s.s", "-lm", "-o", "p"], cwd=work,
                                  capture_output=True).returncode:
                    return False
                runs.append(output(["timeout", "2", "./p"], work))
        except subprocess.TimeoutExpired:
            return False
        if MODE == "any":
            return runs[0] != ref
        return runs[0] == ref and runs[1] != ref


def main(src, dst, include=None, mode="levels"):
    global INCLUDES, MODE
    MODE = mode
    gcc_headers = subprocess.check_output(["gcc", "-print-file-name=include"], text=True).strip()
    INCLUDES = [f"-I{d}" for d in ([include] if include else []) + [gcc_headers, "/usr/include/x86_64-linux-gnu", "/usr/include"]]
    lines = Path(src).read_text().splitlines()
    assert interesting("\n".join(lines)), "input is not interesting"
    chunk = len(lines) // 2
    while chunk >= 1:
        i = 0
        changed = False
        while i < len(lines):
            candidate = lines[:i] + lines[i + chunk:]
            if interesting("\n".join(candidate)):
                lines = candidate
                changed = True
                Path(dst).write_text("\n".join(lines) + "\n")
            else:
                i += chunk
        if not changed:
            chunk //= 2
    Path(dst).write_text("\n".join(lines) + "\n")
    print(len(lines), "lines")


if __name__ == "__main__":
    main(*sys.argv[1:])
