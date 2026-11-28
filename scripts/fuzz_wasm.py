"""Run the Csmith programs kept by fuzz.py through the wasm32 back end.

Usage on Windows: python fuzz_wasm.py <compiler.exe> <rust sysroot> <fuzz dir> [jobs]

Each program in <fuzz dir>/programs has the checksum GCC and Clang agreed on
for x86-64. Csmith uses fixed-width integer types, so the checksum normally
does not depend on the target, but a difference here is a difference from an
x86-64 oracle, not from a wasm32 one. Results are appended to
<fuzz dir>/wasm.jsonl, so an interrupted run resumes.
"""
import json
import subprocess
import sys
import tempfile
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import wasm_runtime

ROOT = Path(__file__).resolve().parents[1]


def main(compiler, sysroot, fuzz, jobs=2):
    fuzz = Path(fuzz).resolve()
    compiler = Path(compiler).resolve()
    includes = ["-I" + str(ROOT / "include"), "-I" + str(wasm_runtime.prepare(Path(sysroot))),
                "-I" + str(fuzz / "csmith-include")]
    log = fuzz / "wasm.jsonl"
    done = {json.loads(l)["seed"] for l in log.read_text().splitlines()} if log.exists() else set()
    programs = sorted((p for p in (fuzz / "programs").glob("*.c") if int(p.stem) not in done), key=lambda p: int(p.stem))
    lock = threading.Lock()

    def check(source):
        expected = source.with_suffix(".expected").read_text()
        row = {"seed": int(source.stem), "runs": {}}
        for level in ("-O0", "-O2"):
            with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
                try:
                    built = subprocess.run([compiler, "--target=wasm32", level, "-fpermissive", *includes, source],
                                           cwd=tmp, capture_output=True, timeout=120)
                    if built.returncode:
                        row["runs"][level] = {"stage": "translation", "diagnostic": built.stderr.decode(errors="replace")[:300]}
                        continue
                    Path(tmp, "program.wasm").write_bytes(built.stdout)
                    ran = subprocess.run(["node", "--no-warnings", ROOT / "scripts/wasm_run.mjs", "program.wasm"],
                                         cwd=tmp, capture_output=True, timeout=20)
                    output = ran.stdout.decode(errors="replace")
                    row["runs"][level] = {"stage": "executed", "exit": ran.returncode, "matches": output == expected}
                except subprocess.TimeoutExpired:
                    row["runs"][level] = {"stage": "timeout"}
        runs = row["runs"].values()
        if any(r.get("matches") is False or r.get("exit") for r in runs if r["stage"] == "executed"):
            row["status"] = "mismatch"
        elif any(r["stage"] != "executed" for r in runs):
            row["status"] = next(r["stage"] for r in runs if r["stage"] != "executed") + " failed"
        else:
            row["status"] = "matched"
        with lock:
            with log.open("a") as f:
                f.write(json.dumps(row) + "\n")
        if row["status"] == "mismatch":
            print("mismatch", source.stem, flush=True)

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        list(pool.map(check, programs))
    print("checked", len(programs), flush=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]), sys.argv[2], sys.argv[3], int(sys.argv[4]) if len(sys.argv) > 4 else 2)
