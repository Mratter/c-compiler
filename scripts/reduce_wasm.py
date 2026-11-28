"""Line-based reduction for wasm32 differences from the x86-64 GCC output, on Windows.

Usage: python reduce_wasm.py <compiler.exe> <input.c> <output.c> <include dir>...
GCC runs in the pinned image for the reference; the candidate runs in Node.
Deleted lines can introduce undefined behaviour, so the result is a debugging aid.
"""
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
IMAGE = (ROOT / "scripts/image.txt").read_text().strip()


def outputs(compiler, includes, text):
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        work = Path(tmp)
        (work / "s.c").write_text(text)
        gcc = subprocess.run(["docker", "run", "--rm", "--pull=never", "--network", "none", "--mount",
                              f"type=bind,source={work},target=/w", "--mount",
                              f"type=bind,source={includes[-1]},target=/inc,readonly", IMAGE, "sh", "-c",
                              "cd /tmp && gcc -w -I/inc /w/s.c -o p 2>/dev/null && timeout 2 ./p"],
                             capture_output=True, timeout=120)
        if gcc.returncode:
            return None
        built = subprocess.run([compiler, "--target=wasm32", "-fpermissive", *("-I" + str(i) for i in includes), "s.c"],
                               cwd=work, capture_output=True, timeout=60)
        if built.returncode:
            return None
        (work / "p.wasm").write_bytes(built.stdout)
        try:
            ran = subprocess.run(["node", "--no-warnings", ROOT / "scripts/wasm_run.mjs", "p.wasm"], cwd=work,
                                 capture_output=True, timeout=10)
        except subprocess.TimeoutExpired:
            return None
        return gcc.stdout, ran.stdout


def main(compiler, source, dest, *includes):
    def interesting(lines):
        r = outputs(compiler, includes, "\n".join(lines))
        return r is not None and r[0] != r[1]

    lines = Path(source).read_text().splitlines()
    assert interesting(lines), "input is not interesting"
    chunk = len(lines) // 2
    while chunk >= 1:
        i, changed = 0, False
        while i < len(lines):
            candidate = lines[:i] + lines[i + chunk:]
            if interesting(candidate):
                lines, changed = candidate, True
                Path(dest).write_text("\n".join(lines) + "\n")
            else:
                i += chunk
        if not changed:
            chunk //= 2
    Path(dest).write_text("\n".join(lines) + "\n")
    print(len(lines), "lines")


if __name__ == "__main__":
    main(*sys.argv[1:])
