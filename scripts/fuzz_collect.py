"""Copy a finished fuzzing campaign from target/fuzz into results/fuzz.

Usage: python scripts/fuzz_collect.py [campaign dir]
The per-seed JSON lines are copied unchanged. campaign.json records which
compiler ran them, so a later change to the compiler does not silently take
credit for the campaign.
"""
import hashlib
import json
import shutil
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def main(source):
    source = Path(source)
    out = ROOT / "results/fuzz"
    out.mkdir(parents=True, exist_ok=True)
    summary = {"image": (ROOT / "scripts/image.txt").read_text().strip(),
               "compiler_commit": (source / "compiler.commit").read_text().strip(),
               "linux_compiler_sha256": hashlib.sha256((source / "compiler").read_bytes()).hexdigest(),
               "build": "release", "campaigns": {}}
    if (source / "compiler.exe").exists():
        summary["windows_compiler_sha256"] = hashlib.sha256((source / "compiler.exe").read_bytes()).hexdigest()
    for name in ("native", "wasm"):
        log = source / f"{name}.jsonl"
        if not log.exists():
            continue
        shutil.copy(log, out / f"{name}.jsonl")
        rows = [json.loads(l) for l in log.read_text().splitlines()]
        summary["campaigns"][name] = {"programs": len(rows), "seeds": [min(r["seed"] for r in rows), max(r["seed"] for r in rows)],
                                      "counts": dict(sorted(Counter(r["status"] for r in rows).items()))}
    (out / "campaign.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary["campaigns"]))


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/fuzz")
