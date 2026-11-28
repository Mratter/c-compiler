"""Development loop: rerun the native suites at one level and compare with results/.

Usage inside the test image: python3 quick.py <level> [case-substring ...]
Writes /repo-out/quick<level>.json. The committed reports still come from suites.py.
"""
import json
import subprocess
import sys
import tempfile
from pathlib import Path

import suites

REPO = suites.REPO


def programs(level, names):
    import programs as p
    gcc_headers = subprocess.check_output(["gcc", "-print-file-name=include"], text=True).strip()
    flags = ["-I" + d for d in (gcc_headers, "/usr/include/x86_64-linux-gnu", "/usr/include")]
    pins = json.loads((REPO / "scripts/sources.json").read_text())
    archive = lambda prefix: suites.ARCHIVES / next(x for x in pins if x["file"].startswith(prefix))["file"]
    if "zlib" in names:
        r = p.zlib(archive("zlib-"), flags, "/compiler", level)
        print("zlib", [o["source"] for o in r["objects"] if o["status"] != "passed"], [t["status"] for t in r["tests"]], flush=True)
    if "lua" in names:
        lua = sorted((x for x in pins if x["file"].startswith("lua-")), key=lambda x: "-tests" in x["file"])
        r = p.lua(suites.ARCHIVES / lua[0]["file"], suites.ARCHIVES / lua[1]["file"], flags, "/compiler",
                  archive("locales-all"), level)
        print("lua", [o for o in r["objects"] if o["status"] != "passed"][:3], r["suite"]["status"],
              r["suite"].get("diagnostic", "")[-1500:], flush=True)
    if "sqlite" in names:
        r = p.sqlite(archive("sqlite-amalgamation"), REPO / "tests/sqlite/workload.c", flags, "/compiler", level)
        print("sqlite", [o for o in r["objects"] if o["status"] != "passed"][:3], r["workload"], flush=True)
    if "git" in names:
        r = p.git(archive("git-"), flags, "/compiler", level)
        print("git", r["stages"], [(t["script"], t["status"]) for t in r["tests"]], flush=True)


def bench(names):
    import benchmarks
    import differential
    gcc_headers = subprocess.check_output(["gcc", "-print-file-name=include"], text=True).strip()
    flags = ["-I" + d for d in (gcc_headers, "/usr/include/x86_64-linux-gnu", "/usr/include")]
    pins = json.loads((REPO / "scripts/sources.json").read_text())
    prefixes = {"zlib": "zlib-", "lua": "lua-5", "sqlite": "sqlite-amalgamation"}
    with differential.oracle_tools(suites.ARCHIVES, [p for p in pins if p.get("tool") == "differential"]) as (_, env):
        for name in names:
            pin = next(p for p in pins if p["file"].startswith(prefixes[name]) and "-tests" not in p["file"])
            for r in benchmarks.benchmark(name, suites.ARCHIVES / pin["file"], REPO, flags, env):
                print(name, r["driver"], r["optimization"], r.get("disabled_pass", ""), r.get("status"),
                      round(r.get("median_ns", 0) / 1e6, 2), r.get("text_bytes"), round(r.get("compile_ns", 0) / 1e9, 2),
                      flush=True)


def main():
    if sys.argv[1] == "bench":
        return bench(sys.argv[2:])
    if sys.argv[1] == "programs":
        return programs(sys.argv[2], sys.argv[3:])
    level = sys.argv[1]
    only = sys.argv[2:]
    gcc_headers = subprocess.check_output(["gcc", "-print-file-name=include"], text=True).strip()
    flags = ["-I" + p for p in (gcc_headers, "/usr/include/x86_64-linux-gnu", "/usr/include")]
    pins = json.loads((REPO / "scripts/sources.json").read_text())
    old = json.loads((REPO / ("results/x86-64-O2.json" if level == "-O2" else "results/x86-64.json")).read_text())
    before = {(s["name"], r["case"]): r["status"] for s in old["suites"] for r in s["cases"]}
    before.update({("regressions", r["case"]): r["status"] for r in old["regressions"]["cases"]})
    with tempfile.TemporaryDirectory() as work:
        for pin in pins:
            if "suite_path" in pin:
                subprocess.run(["tar", "-xf", suites.ARCHIVES / pin["file"], pin["suite_path"]], cwd=work, check=True)
        croot, groot = (Path(work, p["suite_path"]) for p in pins if "suite_path" in p)
        gcases = [p for p in groot.rglob("*") if p.suffix in (".c", ".S")
                  and "lib" not in p.relative_to(groot).parts and not p.name.endswith("-lib.c")]
        sets = [("regressions", REPO / "tests", list((REPO / "tests").glob("*.c"))),
                ("c-testsuite", croot, list(croot.glob("*.c"))), ("gcc-execute", groot, gcases)]
        report = []
        for name, root, paths in sets:
            if only:
                paths = [p for p in paths if any(o in str(p) for o in only)]
            if not paths:
                continue
            s = suites.run_suite(name, root, paths, flags, level)
            report.append(s)
            print(f"{name:14} {level} {s['passed']}/{s['total']} {s['counts']}", flush=True)
            for r in s["cases"]:
                was = before.get((name, r["case"]))
                if was and was != r["status"]:
                    print(f"  {r['case']}: {was} -> {r['status']} {r.get('reason', '')[:200]}")
    Path("/out/quick" + level + ".json").write_text(json.dumps(report, indent=1))


if __name__ == "__main__":
    main()
