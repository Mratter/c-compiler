"""Run the pinned execution suites in the Linux test image."""
import os
import optimizer
import benchmarks
import differential
import programs
import torture
import hashlib
import json
import re
import subprocess
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path("/repo")
# The GCC reference build, then this compiler without and with optimization.
BUILDS = (("gcc", None), ("/compiler", "-O0"), ("/compiler", "-O2"))
ARCHIVES = REPO / "vendor/downloads"


def command(args, cwd, **kwargs):
    return subprocess.run(args, cwd=cwd, timeout=10, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, **kwargs)


def verdict(returncode, output, expected):
    if returncode:
        return "execution failed", f"exit {returncode}"
    if expected is not None and output != expected:
        return "wrong output", f"expected {expected[:120]!r}, got {output[:120]!r}"
    return "passed", ""


def execute(path, suite, include_flags, level):
    sources, flags = [path], []
    if suite == "gcc-execute":
        sources,flags,reason=torture.setup(path,"x86-64",level)
        if reason:
            return "unsupported harness",reason
    expected = Path(str(path) + ".expected").read_bytes() if suite == "c-testsuite" else None
    with tempfile.TemporaryDirectory() as work:
        objects=[]
        for i,source in enumerate(sources):
            result = command(["/compiler", level, *flags, *include_flags, source], work)
            if result.returncode:
                reason = result.stderr.decode(errors="replace").strip().replace(str(path.parent), "<source>")
                status = "translation rejected" if result.returncode == 1 else "compiler failed"
                return status, reason[:300] or f"exit {result.returncode}"
            asm = Path(work, f"unit{i}.s")
            asm.write_bytes(result.stdout)
            obj=f"unit{i}.o"
            assembled = command(["gcc", "-c", "-x", "assembler", asm.name, "-o", obj], work)
            if assembled.returncode:
                return "assembly failed", assembled.stderr.decode(errors="replace").strip()[:300]
            objects.append(obj)
        linked = command(["gcc", *objects, "-lm", "-o", "program"], work)
        if linked.returncode:
            return "link failed", linked.stderr.decode(errors="replace").strip()[:300]
        ran = subprocess.run(["./program"], cwd=work, timeout=5, stdin=subprocess.DEVNULL,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        return verdict(ran.returncode, ran.stdout, expected)


def run_suite(name, root, paths, include_flags, level="-O0"):
    def check(path):
        try:
            status, reason = execute(path, name, include_flags, level)
        except subprocess.TimeoutExpired as error:
            status, reason = "timeout", Path(error.cmd[0]).name
        row = dict(case=path.relative_to(root).as_posix(), status=status)
        if reason:
            row["reason"] = reason
        return row

    with ThreadPoolExecutor(max_workers=int(os.environ.get("JOBS", "4"))) as pool:
        rows = list(pool.map(check, sorted(paths)))
    if not rows:
        raise RuntimeError(f"No cases found in {root}")
    counts = Counter(row["status"] for row in rows)
    return dict(name=name, passed=counts["passed"], total=len(rows),
                counts=dict(sorted(counts.items())), cases=rows)


def write_json(out, report):
    with tempfile.NamedTemporaryFile("w", dir=out.parent, delete=False) as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    Path(f.name).replace(out)


def main():
    assert verdict(0, b"x", b"x") == ("passed", "")
    assert verdict(0, b"x", b"y")[0] == "wrong output"
    assert verdict(1, b"x", b"x")[0] == "execution failed"
    gcc_headers = subprocess.check_output(["gcc", "-print-file-name=include"], text=True).strip()
    include_dirs = [gcc_headers, "/usr/include/x86_64-linux-gnu", "/usr/include"]
    if not all(Path(p).is_dir() for p in include_dirs):
        raise RuntimeError(f"Missing headers in the test image: {include_dirs}")
    include_flags = ["-I" + p for p in include_dirs]
    pins = json.loads((REPO / "scripts/sources.json").read_text())
    with tempfile.TemporaryDirectory() as work:
        for pin in pins:
            if "suite_path" in pin:
                subprocess.run(["tar", "-xf", ARCHIVES / pin["file"], pin["suite_path"]],
                               cwd=work, check=True)
        croot, groot = (Path(work, p["suite_path"]) for p in pins if "suite_path" in p)
        # The nested builtins driver links each test with its -lib.c and lib/main.c.
        gcc_cases = [p for p in groot.rglob("*") if p.suffix in (".c", ".S")
                     and "lib" not in p.relative_to(groot).parts
                     and not p.name.endswith("-lib.c")]
        local = REPO / "tests"
        regression = run_suite("regressions", local, local.glob("*.c"), include_flags)
        if regression["passed"] != regression["total"]:
            raise RuntimeError(regression)
        suites = [run_suite("c-testsuite", croot, croot.glob("*.c"), include_flags),
                  run_suite("gcc-execute", groot, gcc_cases, include_flags)]
        optimized = [run_suite("c-testsuite", croot, croot.glob("*.c"), include_flags, "-O2"),
                     run_suite("gcc-execute", groot, gcc_cases, include_flags, "-O2")]
        optimized_regression = run_suite("regressions",local,local.glob("*.c"),include_flags,"-O2")
        if optimized_regression["passed"] != optimized_regression["total"]:
            raise RuntimeError(optimized_regression)
    report = dict(backend="x86-64-linux", optimization="off", include_dirs=include_dirs,
                  compiler_sha256=hashlib.sha256(Path("/compiler").read_bytes()).hexdigest(),
                  image=(REPO / "scripts/image.txt").read_text().strip(),
                  sources=[p for p in pins if "suite_path" in p], regressions=regression, suites=suites)
    out = Path("/results/x86-64.json")
    report["record_abi"] = programs.record_abi(REPO/"tests/abi", include_flags)
    if any(r["status"] != "passed" for r in report["record_abi"]):
        raise RuntimeError(report["record_abi"])
    write_json(out, report)
    optimized_report = dict(report,optimization="-O2",suites=optimized,regressions=optimized_regression)
    del optimized_report["record_abi"]
    write_json(Path("/results/x86-64-O2.json"),optimized_report)
    zlib_pin = next(p for p in pins if p["file"].startswith("zlib-"))
    zlib = dict(source=zlib_pin, compiler_sha256=report["compiler_sha256"], image=report["image"],
                builds=[programs.zlib(ARCHIVES / zlib_pin["file"], include_flags, driver, level)
                        for driver, level in BUILDS])
    write_json(Path("/results/zlib.json"), zlib)
    for build in zlib["builds"]:
        objects = sum(r["status"] == "passed" for r in build["objects"])
        tests = sum(r["status"] == "passed" for r in build["tests"])
        print(f"zlib {build['driver']} {build['optimization']}: {objects}/{len(build['objects'])} objects, {tests}/{len(build['tests'])} workloads")
    if any(t["status"] != "passed" for t in zlib["builds"][0]["tests"]):
        raise RuntimeError("GCC reference build or upstream zlib workload failed")
    lua_inputs = [p for p in pins if p["file"].startswith("lua-")]
    source, tests = sorted(lua_inputs, key=lambda p: "-tests" in p["file"])
    locale_pin = next(p for p in pins if p["file"].startswith("locales-all"))
    lua = dict(sources=[*lua_inputs, locale_pin], compiler_sha256=report["compiler_sha256"], image=report["image"],
               builds=[programs.lua(ARCHIVES/source["file"], ARCHIVES/tests["file"], include_flags, d, ARCHIVES/locale_pin["file"], level)
                       for d, level in BUILDS])
    write_json(Path("/results/lua.json"), lua)
    for build in lua["builds"]:
        count = sum(r["status"] == "passed" for r in build["objects"])
        print(f"Lua {build['driver']} {build['optimization']}: {count}/{len(build['objects'])} objects, all.lua {build['suite']['status']}")
    if lua["builds"][0]["suite"]["status"] != "passed":
        raise RuntimeError(f"Lua reference failed: {lua['builds'][0]['suite']}")
    sqlite_pin = next(p for p in pins if p["file"].startswith("sqlite-amalgamation"))
    sqlite = dict(source=sqlite_pin, compiler_sha256=report["compiler_sha256"], image=report["image"],
                  builds=[programs.sqlite(ARCHIVES/sqlite_pin["file"], REPO/"tests/sqlite/workload.c",
                                          include_flags, d, level) for d, level in BUILDS])
    reference, *candidates = (b["workload"] for b in sqlite["builds"])
    for candidate in candidates:
        if candidate["status"] == "passed" and candidate["groups"] != reference.get("groups"):
            candidate["status"] = "reference mismatch"
    write_json(Path("/results/sqlite.json"), sqlite)
    if reference["status"] != "passed":
        raise RuntimeError(f"SQLite reference failed: {reference}")
    print(f"SQLite workload: GCC {reference['status']}, project -O0 {candidates[0]['status']}, -O2 {candidates[1]['status']}")
    git_pin = next(p for p in pins if p["file"].startswith("git-"))
    git = dict(source=git_pin, compiler_sha256=report["compiler_sha256"], image=report["image"],
               build=programs.git(ARCHIVES/git_pin["file"], include_flags, "/compiler"),
               optimized=programs.git(ARCHIVES/git_pin["file"], include_flags, "/compiler", "-O2"))
    write_json(Path("/results/git.json"), git)
    for key in ("build", "optimized"):
        print("Git", key, git[key]["stages"][-1]["status"],
              sum(t["status"] == "passed" for t in git[key]["tests"]), "/", len(git[key]["tests"]), "test scripts")
    fuzz = differential.campaign(ARCHIVES, [p for p in pins if p.get("tool") == "differential"], include_flags)
    fuzz.update(compiler_sha256=report["compiler_sha256"], image=report["image"])
    write_json(Path("/results/differential.json"), fuzz)
    print("Csmith:", fuzz["counts"], "out of", fuzz["total"])
    passes = optimizer.measure(REPO,"/compiler",include_flags)
    write_json(Path("/results/optimizer.json"),dict(passes,compiler_sha256=report["compiler_sha256"],image=report["image"]))
    timings = benchmarks.run(REPO,ARCHIVES,pins,include_flags)
    write_json(Path("/results/benchmarks.json"),dict(compiler_sha256=report["compiler_sha256"],
               image=report["image"],versions=fuzz["versions"],programs=timings))
    print("Benchmark workloads:",{k:[r["status"] for r in v["runs"]] for k,v in timings.items()})
    print("suite            backend       passed / total")
    for suite in optimized:
        print(f"{suite['name']:16} x86-64 -O2    {suite['passed']:5} / {suite['total']}")
    for suite in [*suites, regression]:
        print(f"{suite['name']:16} x86-64-linux  {suite['passed']:5} / {suite['total']}")


if __name__ == "__main__":
    main()
