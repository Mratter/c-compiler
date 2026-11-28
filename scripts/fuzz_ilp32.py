"""Re-check wasm32 fuzzing differences against an approximate ILP32 oracle.

Csmith writes constants with L and UL suffixes for the LP64 host. On wasm32,
where long has 32 bits, such a constant above 2^31 has an unsigned type, which
changes later conversions and comparisons. With the single L suffixes removed,
GCC on x86-64 gives each constant the type it has on wasm32. When that build
prints the wasm32 checksum, the difference comes from the program's target
dependence, not from the compiler. This is an approximation: other LP64
assumptions in a program are not removed.

Usage on Windows: python fuzz_ilp32.py <compiler.exe> <rust sysroot> <fuzz dir>
Writes results/fuzz/wasm-ilp32.json.
"""
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import wasm_runtime

ROOT = Path(__file__).resolve().parents[1]
IMAGE = (ROOT / "scripts/image.txt").read_text().strip()
SUFFIX = re.compile(r"\b(0x[0-9A-Fa-f]+|[0-9]+)(U?)L\b")


def main(compiler, sysroot, fuzz):
    fuzz, compiler = Path(fuzz).resolve(), Path(compiler).resolve()
    includes = ["-I" + str(ROOT / "include"), "-I" + str(wasm_runtime.prepare(Path(sysroot))),
                "-I" + str(fuzz / "csmith-include")]
    rows = [json.loads(l) for l in (fuzz / "wasm.jsonl").read_text().splitlines()]
    seeds = [r["seed"] for r in rows if r["status"] == "mismatch"]
    out = []
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        work = Path(tmp)
        for s in seeds:
            source = (fuzz / "programs" / f"{s}.c").read_text()
            (work / f"{s}.c").write_text(SUFFIX.sub(r"\1\2", source))
        script = "cd /tmp; for s in " + " ".join(map(str, seeds)) + \
                 "; do gcc -w -I/inc /w/$s.c -o p && timeout 20 ./p > /w/$s.gcc; done"
        subprocess.run(["docker", "run", "--rm", "--pull=never", "--network", "none",
                        "--mount", f"type=bind,source={work},target=/w",
                        "--mount", f"type=bind,source={fuzz / 'csmith-include'},target=/inc,readonly",
                        IMAGE, "sh", "-c", script], check=True, capture_output=True)
        for s in seeds:
            built = subprocess.run([compiler, "--target=wasm32", "-fpermissive", *includes, fuzz / "programs" / f"{s}.c"],
                                   capture_output=True, check=True)
            (work / "p.wasm").write_bytes(built.stdout)
            ran = subprocess.run(["node", "--no-warnings", ROOT / "scripts/wasm_run.mjs", "p.wasm"], cwd=work,
                                 capture_output=True, timeout=60)
            gcc = (work / f"{s}.gcc").read_text() if (work / f"{s}.gcc").exists() else ""
            wasm = ran.stdout.decode(errors="replace")
            out.append(dict(seed=s, ilp32_typed_gcc=gcc.strip(), wasm32=wasm.strip(),
                            explained=bool(gcc) and gcc == wasm))
    report = dict(description=__doc__.split("\n\n")[1].replace("\n", " "), compiler_sha256=None, cases=out,
                  explained=sum(r["explained"] for r in out), total=len(out))
    import hashlib
    report["compiler_sha256"] = hashlib.sha256(compiler.read_bytes()).hexdigest()
    (ROOT / "results/fuzz/wasm-ilp32.json").write_text(json.dumps(report, indent=2) + "\n")
    print(report["explained"], "of", report["total"], "explained")


if __name__ == "__main__":
    main(*sys.argv[1:])
