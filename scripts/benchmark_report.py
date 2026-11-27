"""Write the benchmark tables directly from the raw timing samples."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def write(report, path):
    lines = ["# Native benchmarks", "",
             "The check builds each program from the same pinned source with each compiler. "
             "It runs one warm-up and seven timed executions per binary, rotating the order. "
             "The wall-clock measurement includes process startup and output capture. Each SQLite "
             "run creates a fresh database. The machine is shared, so reruns can give different timings.",
             "", "The table reports median elapsed time and the executable’s ELF .text section. "
             "Every timed run must reproduce the GCC -O0 output. The zlib runner also decompresses "
             "the output and checks every input byte. Raw samples, output hashes, compiler versions "
             "and source pins are in [results/benchmarks.json](results/benchmarks.json).", ""]
    descriptions = {"zlib":"minigzip compresses a repeated binary and text payload.",
                    "lua":"The interpreter fills and sorts integer tables, then computes a checksum.",
                    "sqlite":"The database workload inserts rows, runs the six query groups, and reopens the database."}
    for name,group in report["programs"].items():
        lines.extend(["## "+name, "", descriptions[name], "",
                      "| Compiler | Flags | Median (ms) | .text (bytes) | Time / GCC -O2 |",
                      "| --- | --- | ---: | ---: | ---: |"])
        reference=next((r.get("median_ns") for r in group["runs"] if (r["driver"],r["optimization"])==("gcc","-O2")),None)
        for row in group["runs"]:
            driver = "project" if row["driver"]=="/compiler" else row["driver"]
            if row["status"]=="passed":
                ns=row["median_ns"]
                ratio=f"{ns/reference:.2f}" if reference else "unavailable"
                cells=(driver,row["optimization"],f"{ns/1e6:.2f}",str(row["text_bytes"]),ratio)
            else:
                cells=(driver,row["optimization"],row["status"],"—","—")
            lines.append("| "+" | ".join(cells)+" |")
        lines.append("")
    path.write_text("\n".join(lines),encoding="utf-8")


if __name__=="__main__":
    write(json.loads((ROOT/"results/benchmarks.json").read_text()),ROOT/"BENCHMARKS.md")
