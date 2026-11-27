"""Remove one SSA transformation at a time and execute the resulting binary."""
import hashlib
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import time


def measure(repo, compiler, includes):
    source = repo / "tests/optimizer/passes.c"
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)
        ref = path / "reference"
        subprocess.run(["gcc", "-O2", source, "-o", ref], check=True)
        expected = subprocess.check_output([ref])
        for variant in ("all", "constants", "copies", "numbering", "dead", "registers"):
            flags = ["-O2"] + ([] if variant == "all" else ["--disable-ssa=" + variant])
            asm = subprocess.check_output([compiler, *flags, *includes, source])
            obj, binary = path / "kernel.o", path / variant
            subprocess.run(["gcc", "-x", "assembler", "-c", "-", "-o", obj], input=asm, check=True)
            subprocess.run(["gcc", obj, "-o", binary], check=True)
            text = subprocess.check_output(["size", "-A", obj], text=True)
            rows.append(dict(disabled=variant if variant != "all" else None, flags=flags,
                             text_bytes=int(re.search(r"^\.text\s+(\d+)",text,re.M)[1]), ns=[]))
        for trial in range(8):
            for i in range(len(rows)):
                row=rows[(i+trial)%len(rows)]
                binary=path/(row["disabled"] or "all")
                start=time.perf_counter_ns()
                output=subprocess.check_output([binary],timeout=30)
                elapsed=time.perf_counter_ns()-start
                if output!=expected:raise ValueError(f"{binary.name} optimizer result differs from GCC")
                if trial:row["ns"].append(elapsed)
        for row in rows:row["median_ns"]=int(statistics.median(row["ns"]))
    return dict(source="tests/optimizer/passes.c",source_sha256=hashlib.sha256(source.read_bytes()).hexdigest(),
                expected=expected.decode(),reference="gcc -O2", variants=rows)
