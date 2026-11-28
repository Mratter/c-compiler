"""Development loop for wasm32: python quick_wasm.py <compiler.exe> <rust sysroot> <level> [case-substring ...]

Uses the main checkout's vendor/, target/ and web/dist when run from a git worktree.
The committed reports still come from wasm_suites.py.
"""
import json
import subprocess
import sys
from pathlib import Path

import wasm_runtime
import wasm_suites

HERE = Path(__file__).resolve().parents[1]
MAIN = Path(subprocess.check_output(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
                                    cwd=HERE, text=True).strip()).parent
for module in (wasm_runtime, wasm_suites):
    module.ROOT = MAIN
wasm_runtime.DIST = MAIN / "web/dist"


def main(compiler, sysroot, level, only):
    pins = json.loads((HERE / "scripts/sources.json").read_text())
    includes = ["-I" + str(HERE / "include"), "-I" + str(wasm_runtime.prepare(sysroot))]
    cp, gp = [p for p in pins if "suite_path" in p]
    c, g = wasm_suites.unpack(cp), wasm_suites.unpack(gp)
    gcases = [p for p in g.rglob("*") if p.suffix in (".c", ".S") and "lib" not in p.relative_to(g).parts
              and not p.name.endswith("-lib.c")]
    old = json.loads((MAIN / ("results/wasm32-O2.json" if level == "-O2" else "results/wasm32.json")).read_text())
    before = {(s["name"], r["case"]): r["status"] for s in old["suites"] for r in s["cases"]}
    before.update({("regressions", r["case"]): r["status"] for r in old["regressions"]["cases"]})
    report = []
    for name, root, cases in [("regressions", HERE / "tests", list((HERE / "tests").glob("*.c"))),
                              ("c-testsuite", c, list(c.glob("*.c"))), ("gcc-execute", g, gcases)]:
        if only:
            cases = [p for p in cases if any(o in str(p) for o in only)]
        if not cases:
            continue
        s = wasm_suites.measure(compiler, includes, name, root, cases, level)
        report.append(s)
        print(s["counts"])
        for r in s["cases"]:
            was = before.get((name, r["case"]))
            if was != r["status"]:
                print(f"  {r['case']}: {was} -> {r['status']} {r.get('reason', '')[:200]}")
    (MAIN / f"target/quick/wasm{level}.json").write_text(json.dumps(report, indent=1))


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]), sys.argv[3], sys.argv[4:])
