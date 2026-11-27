"""Run the pinned execution suites in the Linux test image."""
import json
import re
import subprocess
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path("/repo")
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


def execute(path, suite):
    if suite == "gcc-execute":
        if path.parent.name != "execute":
            return "unsupported harness", f"{path.parent.name} sub-suite"
        if path.suffix != ".c" or path.with_suffix(".x").exists():
            return "unsupported harness", "assembly input or target-specific harness"
        directive = re.search(rb"\{\s*(dg-[\w-]+)", path.read_bytes())
        if directive:
            return "unsupported harness", directive[1].decode()
    expected = Path(str(path) + ".expected").read_bytes() if suite == "c-testsuite" else None
    with tempfile.TemporaryDirectory() as work:
        result = command(["/compiler", path], work)
        if result.returncode:
            reason = result.stderr.decode(errors="replace").strip()
            status = "translation rejected" if result.returncode == 1 else "compiler failed"
            return status, reason[:300] or f"exit {result.returncode}"
        asm = Path(work, "program.s")
        asm.write_bytes(result.stdout)
        linked = command(["gcc", "-x", "assembler", "program.s", "-o", "program"], work)
        if linked.returncode:
            return "link failed", linked.stderr.decode(errors="replace").strip()[:300]
        ran = subprocess.run(["./program"], cwd=work, timeout=5, stdin=subprocess.DEVNULL,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        return verdict(ran.returncode, ran.stdout, expected)


def run_suite(name, root, paths):
    def check(path):
        try:
            status, reason = execute(path, name)
        except subprocess.TimeoutExpired as error:
            status, reason = "timeout", Path(error.cmd[0]).name
        row = dict(case=path.relative_to(root).as_posix(), status=status)
        if reason:
            row["reason"] = reason
        return row

    with ThreadPoolExecutor(max_workers=4) as pool:
        rows = list(pool.map(check, sorted(paths)))
    if not rows:
        raise RuntimeError(f"No cases found in {root}")
    counts = Counter(row["status"] for row in rows)
    return dict(name=name, passed=counts["passed"], total=len(rows),
                counts=dict(sorted(counts.items())), cases=rows)


def main():
    assert verdict(0, b"x", b"x") == ("passed", "")
    assert verdict(0, b"x", b"y")[0] == "wrong output"
    assert verdict(1, b"x", b"x")[0] == "execution failed"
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
        regression = run_suite("regressions", local, local.glob("*.c"))
        if regression["passed"] != regression["total"]:
            raise RuntimeError(regression)
        suites = [run_suite("c-testsuite", croot, croot.glob("*.c")),
                  run_suite("gcc-execute", groot, gcc_cases)]
    report = dict(backend="x86-64-linux", optimization="off",
                  image=(REPO / "scripts/image.txt").read_text().strip(),
                  sources=[p for p in pins if "suite_path" in p], regressions=regression, suites=suites)
    out = Path("/results/x86-64.json")
    with tempfile.NamedTemporaryFile("w", dir=out.parent, delete=False) as f:
        json.dump(report, f, indent=2)
        f.write("\n")
    Path(f.name).replace(out)
    print("suite            backend       passed / total")
    for suite in suites:
        print(f"{suite['name']:16} x86-64-linux  {suite['passed']:5} / {suite['total']}")


if __name__ == "__main__":
    main()
