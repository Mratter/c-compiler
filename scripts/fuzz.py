"""Differential fuzzing at scale against GCC and Clang, resumable.

Usage inside the test image:
  python3 fuzz.py <first seed> <last seed> <out dir> [jobs]

Each seed's Csmith program is compiled by GCC at -O0 and -O2, by Clang at -O2
and by this compiler at -O0 and -O2. A program without a GCC -O0 checksum (most
often one that runs past the time limit) is not built by the other compilers. One JSON line per seed is appended to
<out dir>/native.jsonl, so an interrupted run continues where it stopped. The
generated source and the oracle checksum are kept in <out dir>/programs/ so the
WebAssembly back end can be checked against the same programs outside the
container. Mismatching sources are also copied to <out dir>/mismatches/.
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import differential

REPO = Path("/repo")
ARCHIVES = REPO / "vendor/downloads"
FLAGS = ["--max-funcs", "5", "--max-block-depth", "3", "--max-expr-complexity", "5"]


def main(first, last, out, jobs=4):
    out = Path(out)
    (out / "programs").mkdir(parents=True, exist_ok=True)
    (out / "mismatches").mkdir(exist_ok=True)
    log = out / "native.jsonl"
    done = set()
    if log.exists():
        for line in log.read_text().splitlines():
            done.add(json.loads(line)["seed"])
    pins = [p for p in json.loads((REPO / "scripts/sources.json").read_text()) if p.get("tool") == "differential"]
    gcc_headers = subprocess.check_output(["gcc", "-print-file-name=include"], text=True).strip()
    includes = ["-I" + p for p in (gcc_headers, "/usr/include/x86_64-linux-gnu", "/usr/include")]
    lock = threading.Lock()
    with differential.oracle_tools(ARCHIVES, pins) as (root, env):
        header = "-I" + str(root / "usr/include/csmith")
        (out / "csmith.h.path").write_text(str(root / "usr/include/csmith"))
        shutil.copytree(root / "usr/include/csmith", out / "csmith-include", dirs_exist_ok=True)

        def check(seed):
            with tempfile.TemporaryDirectory() as tmp:
                work = Path(tmp)

                def run(args, timeout=30):
                    return subprocess.run(args, cwd=work, env=env, stdin=subprocess.DEVNULL,
                                          capture_output=True, timeout=timeout)

                def result(driver, level):
                    try:
                        if driver == "project":
                            t = run(["/compiler", level, "-fpermissive", header, *includes, "sample.c"])
                            if t.returncode:
                                return {"stage": "translation", "diagnostic": t.stderr.decode(errors="replace")[:300]}
                            (work / "sample.s").write_bytes(t.stdout)
                            build = run(["gcc", "-x", "assembler", "sample.s", "-lm", "-o", "sample"])
                        else:
                            build = run([driver, level, header, "sample.c", "-lm", "-o", "sample"])
                        if build.returncode:
                            return {"stage": "build"}
                        ran = run(["./sample"], timeout=5)
                    except subprocess.TimeoutExpired:
                        return {"stage": "timeout"}
                    return {"stage": "executed", "exit": ran.returncode, "stdout": ran.stdout.decode(errors="replace")}

                generated = run(["csmith", "--seed", str(seed), *FLAGS])
                generated.check_returncode()
                (work / "sample.c").write_bytes(generated.stdout)
                runs = {"gcc -O0": result("gcc", "-O0")}
                first = runs["gcc -O0"]
                checksum = first["stage"] == "executed" and not first["exit"] and re.fullmatch(
                    r"checksum = [0-9A-Fa-f]+\n", first["stdout"])
                names = [("gcc", "-O2"), ("clang-14", "-O2"), ("project", "-O0"), ("project", "-O2")]
                for d, l in names if checksum else []:
                    runs[f"{d} {l}"] = result(d, l)
                oracles = [runs[k] for k in ("gcc -O0", "gcc -O2", "clang-14 -O2") if k in runs]
                ref = oracles[0]
                if any(r != ref for r in oracles):
                    status = "oracle disagreement"
                elif ref["stage"] != "executed" or ref["exit"] or not re.fullmatch(r"checksum = [0-9A-Fa-f]+\n", ref["stdout"]):
                    status = "no oracle checksum"
                else:
                    bad = [k for k in ("project -O0", "project -O2") if runs[k]["stage"] == "executed" and runs[k] != ref]
                    failed = [k for k in ("project -O0", "project -O2") if runs[k]["stage"] != "executed"]
                    status = "mismatch" if bad else (runs[failed[0]]["stage"] + " failed" if failed else "matched")
                    if status != "no oracle checksum":
                        shutil.copy(work / "sample.c", out / "programs" / f"{seed}.c")
                        (out / "programs" / f"{seed}.expected").write_text(ref["stdout"])
                    if bad:
                        shutil.copy(work / "sample.c", out / "mismatches" / f"{seed}.c")
                row = dict(seed=seed, status=status, generator_flags=FLAGS,
                           source_sha256=hashlib.sha256(generated.stdout).hexdigest(),
                           oracles=[k for k in runs if not k.startswith("project")],
                           project={k[8:]: {"stage": runs[k]["stage"], "matches": runs[k] == ref}
                                    for k in ("project -O0", "project -O2") if k in runs})
                with lock:
                    with log.open("a") as f:
                        f.write(json.dumps(row) + "\n")
                if status == "mismatch":
                    print("mismatch", seed, flush=True)
                return status

        seeds = [s for s in range(first, last + 1) if s not in done]
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            for _ in pool.map(check, seeds):
                pass
    print("done", first, last, flush=True)


if __name__ == "__main__":
    main(int(sys.argv[1]), int(sys.argv[2]), sys.argv[3], int(sys.argv[4]) if len(sys.argv) > 4 else 4)
