"""Regenerate the measured tables in README.md and PROGRESS.md from results/.

Each table sits between `<!-- name -->` and `<!-- /name -->` markers, so the
prose around it stays hand-written and every number comes from a result file.
Usage: python scripts/report.py
"""
import json
import re
from collections import Counter
from pathlib import Path

import buckets

ROOT = Path(__file__).resolve().parents[1]
RESULTS = ROOT / "results"


def load(name):
    path = RESULTS / name
    return json.loads(path.read_text(encoding="utf-8")) if path.exists() else None


def suites_table(folder=""):
    rows = ["| Back end | c-testsuite | GCC execute | Project regressions | Report |",
            "| --- | ---: | ---: | ---: | --- |"]
    for label, name in (("x86-64, -O0", "x86-64.json"), ("x86-64, -O2", "x86-64-O2.json"),
                        ("wasm32, -O0", "wasm32.json"), ("wasm32, -O2", "wasm32-O2.json")):
        name = folder + name
        report = load(name)
        if not report:
            continue
        cells = {s["name"]: f"{s['passed']}/{s['total']}" for s in report["suites"]}
        regression = report["regressions"]
        rows.append(f"| {label} | {cells['c-testsuite']} | {cells['gcc-execute']} | "
                    f"{regression['passed']}/{regression['total']} | [{name}](results/{name}) |")
    return "\n".join(rows)


def program_status(name, build):
    if name == "zlib":
        tests = build["tests"]
        return f"{sum(t['status'] == 'passed' for t in tests)}/{len(tests)} workloads"
    if name == "lua":
        return "all.lua " + build["suite"]["status"]
    if name == "sqlite":
        return "6 query groups " + build["workload"]["status"]
    return ""


def programs_table():
    rows = ["| Program | GCC reference | This compiler, -O0 | This compiler, -O2 | Report |",
            "| --- | --- | --- | --- | --- |"]
    for name in ("zlib", "lua", "sqlite"):
        report = load(name + ".json")
        if not report:
            continue
        cells = [program_status(name, b) for b in report["builds"]]
        while len(cells) < 3:
            cells.append("not run")
        rows.append(f"| {name} | {cells[0]} | {cells[1]} | {cells[2]} | [{name}.json](results/{name}.json) |")
    git = load("git.json")
    if git:
        def scripts(build):
            if build["stages"][-1]["status"] != "passed":
                return "build " + build["stages"][-1]["status"]
            return f"{sum(t['status'] == 'passed' for t in build['tests'])}/{len(build['tests'])} test scripts"
        optimized = scripts(git["optimized"]) if "optimized" in git else "not run"
        rows.append(f"| Git | not built with GCC | {scripts(git['build'])} | {optimized} | [git.json](results/git.json) |")
    return "\n".join(rows)


def fuzz_table():
    rows = ["| Campaign | Programs | Matched | Mismatches | No oracle checksum | Oracle disagreement | Other | Raw data |",
            "| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |"]
    diff = load("differential.json")
    if diff:
        c = diff["counts"]
        other = diff["total"] - sum(c.get(k, 0) for k in ("matched", "mismatch", "no oracle checksum", "oracle disagreement"))
        kept = sum(1 for r in diff["cases"] if r.get("kept_regression"))
        rows.append(f"| check: seeds 1-{diff['total'] - kept} and {kept} kept seed(s), both levels, 4 oracles | {diff['total']} | {c.get('matched', 0)} | "
                    f"{c.get('mismatch', 0)} | {c.get('no oracle checksum', 0)} | {c.get('oracle disagreement', 0)} | {other} | "
                    "[differential.json](results/differential.json) |")
    for name, label in (("native", "campaign: x86-64 at -O0 and -O2, oracles GCC -O0, GCC -O2, Clang -O2"), ("wasm", "campaign: wasm32 at -O0 and -O2 against the x86-64 oracle checksum")):
        path = RESULTS / "fuzz" / f"{name}.jsonl"
        if not path.exists():
            continue
        lines = [json.loads(l) for l in path.read_text().splitlines()]
        c = Counter(r["status"] for r in lines)
        seeds = [r["seed"] for r in lines]
        other = len(lines) - sum(c.get(k, 0) for k in ("matched", "mismatch", "no oracle checksum", "oracle disagreement"))
        rows.append(f"| {label}, seeds {min(seeds)}-{max(seeds)} | {len(lines)} | {c.get('matched', 0)} | {c.get('mismatch', 0)} | "
                    f"{c.get('no oracle checksum', 0)} | {c.get('oracle disagreement', 0)} | {other} | "
                    f"[{name}.jsonl](results/fuzz/{name}.jsonl) |")
    ilp32 = load("fuzz/wasm-ilp32.json")
    if ilp32:
        rows.append("")
        rows.append(f"Of the {ilp32['total']} wasm32 differences, {ilp32['explained']} disappear when GCC rebuilds the "
                    "program with Csmith's `L` suffixes removed, which gives each constant its wasm32 type "
                    "([wasm-ilp32.json](results/fuzz/wasm-ilp32.json), `scripts/fuzz_ilp32.py`).")
    return "\n".join(rows)


def gcc_cases(name):
    report = load(name)
    return {r["case"]: r for s in report["suites"] if s["name"] == "gcc-execute" for r in s["cases"]}


def level_table(name, baseline):
    # A case that passes without optimization but not with it is listed apart:
    # it either expects folding or inlining that GCC performs under
    # __OPTIMIZE__, or it is a miscompile.
    passed = {c for c, r in gcc_cases(baseline).items() if r["status"] == "passed"}
    counts = Counter()
    for case, row in gcc_cases(name).items():
        if row["status"] == "passed":
            continue
        counts["passes at -O0, fails at -O2" if case in passed else buckets.bucket(row)] += 1
    return counts


def buckets_table(folder=""):
    names = (("x86-64 -O0", "x86-64.json", None), ("x86-64 -O2", "x86-64-O2.json", "x86-64.json"),
             ("wasm32 -O0", "wasm32.json", None), ("wasm32 -O2", "wasm32-O2.json", "wasm32.json"))
    names = [(label, folder + name, base and folder + base) for label, name, base in names]
    tables = {label: (level_table(name, base) if base else buckets.table(RESULTS / name).get("gcc-execute", Counter()))
              for label, name, base in names if (RESULTS / name).exists()}
    # Ties break by name so the tables do not reorder between runs (set order varies).
    keys = sorted({k for t in tables.values() for k in t}, key=lambda k: (-max(t.get(k, 0) for t in tables.values()), k))
    rows = ["| Cause of a GCC execute case not passing | " + " | ".join(tables) + " |",
            "| --- | " + " | ".join("---:" for _ in tables) + " |"]
    for key in keys:
        rows.append(f"| {key} | " + " | ".join(str(t.get(key, 0)) for t in tables.values()) + " |")
    rows.append("| total | " + " | ".join(str(sum(t.values())) for t in tables.values()) + " |")
    return "\n".join(rows)


def fill(path, tables):
    text = path.read_text(encoding="utf-8")
    for name, body in tables.items():
        pattern = re.compile(rf"(<!-- {name} -->)\r?\n(?:.*?\r?\n)?(<!-- /{name} -->)", re.S)
        if pattern.search(text):
            text = pattern.sub(lambda m: m.group(1) + "\n" + body + "\n" + m.group(2), text)
    path.write_text(text, encoding="utf-8")


if __name__ == "__main__":
    tables = {"suites": suites_table(), "programs": programs_table(), "fuzz": fuzz_table(), "buckets": buckets_table(),
              "baseline-suites": suites_table("baseline/"), "baseline-buckets": buckets_table("baseline/")}
    for doc in ("README.md", "PROGRESS.md"):
        fill(ROOT / doc, tables)
