"""Regenerate the same Csmith inputs and compare their complete checksum lines."""
from collections import Counter
from contextlib import contextmanager
from concurrent.futures import ThreadPoolExecutor
import hashlib
import os
from pathlib import Path
import re
import subprocess
import shutil
import tempfile


@contextmanager
def oracle_tools(archives, pins):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for pin in pins:
            subprocess.run(["dpkg-deb", "-x", archives / pin["file"], root], check=True)
        env = dict(os.environ, PATH=f"{root}/usr/bin:" + os.environ["PATH"],
                   LD_LIBRARY_PATH=f"{root}/usr/lib/x86_64-linux-gnu:{root}/usr/lib/llvm-14/lib")
        yield root, env


# Seeds whose programs once exposed a miscompile. Csmith is pinned, so the seed
# regenerates the same program, and each one is checked on every run.
KEPT = {20176: "stack slot shared after register eviction (fixed in the linear-scan allocator)"}


def campaign(archives, pins, includes, compiler="/compiler", seeds=(*range(1, 1025), *KEPT)):
    with oracle_tools(archives,pins) as (root,env):
        header = "-I" + str(root / "usr/include/csmith")
        versions = {d: subprocess.check_output([d, "--version"], env=env, text=True).splitlines()[0]
                    for d in ("csmith", "gcc", "clang-14")}

        def check(seed):
            work = root / str(seed)
            work.mkdir()
            source = work / "sample.c"
            row = {"seed": seed, "runs": {}}
            def run(args, timeout=30):
                return subprocess.run(args, cwd=work, env=env, stdin=subprocess.DEVNULL,
                                      capture_output=True, timeout=timeout)
            def result(driver, flags):
                try:
                    if driver == compiler:
                        translated = run([driver, *flags, "-fpermissive", header, *includes, "sample.c"])
                        if translated.returncode:
                            return diagnostic("translation", translated)
                        (work / "sample.s").write_bytes(translated.stdout)
                        build = run(["gcc", "-x", "assembler", "sample.s", "-lm", "-o", "sample"])
                    else:
                        build = run([driver, *flags, header, "sample.c", "-lm", "-o", "sample"])
                    if build.returncode:
                        return diagnostic("build", build)
                    ran = run(["./sample"], timeout=5)
                except subprocess.TimeoutExpired as exc:
                    return {"stage": "timeout", "command": Path(exc.cmd[0]).name}
                return {"stage": "executed", "exit": ran.returncode,
                        "stdout": ran.stdout.decode(errors="replace"), "stderr": ran.stderr.decode(errors="replace")}
            def diagnostic(stage, proc):
                return {"stage": stage, "exit": proc.returncode,
                        "diagnostic": proc.stderr.decode(errors="replace").replace(str(root), "<tools>")[:600]}
            flags = [] if seed <= 128 else ["--max-funcs", "5", "--max-block-depth", "3", "--max-expr-complexity", "5"]
            row["generator_flags"] = flags
            generated = run(["csmith", "--seed", str(seed), *flags])
            generated.check_returncode()
            source.write_bytes(generated.stdout)
            row["source_sha256"] = hashlib.sha256(generated.stdout).hexdigest()
            oracles = []
            for driver in ("gcc", "clang-14"):
                for level in ("-O0", "-O2"):
                    r = row["runs"][driver + " " + level] = result(driver, [level])
                    oracles.append(r)
            candidates = []
            for level in ("-O0", "-O2"):
                r = row["runs"]["project " + level] = result(compiler, [level])
                candidates.append(r)
            ref = oracles[0]
            if any(r != ref for r in oracles):
                status = "oracle disagreement"
            elif ref.get("stage") != "executed" or ref["exit"] or not re.fullmatch(r"checksum = [0-9A-Fa-f]+\n", ref["stdout"]):
                status = "no oracle checksum"
            elif any(c.get("stage") == "executed" and c != ref for c in candidates):
                status = "mismatch"
                row["source"] = source.read_text()
            elif any(c["stage"] != "executed" for c in candidates):
                status = next(c["stage"] + " failed" for c in candidates if c["stage"] != "executed")
            else:
                status = "matched"
            shutil.rmtree(work)
            if seed in KEPT:
                row["kept_regression"] = KEPT[seed]
            return dict(row, status=status)

        with ThreadPoolExecutor(max_workers=4) as pool:
            rows = list(pool.map(check, seeds))
    return dict(project_options=["-fpermissive"], generator_options=["--seed", "<seed>"], versions=versions, sources=pins,
                total=len(rows), counts=dict(sorted(Counter(r["status"] for r in rows).items())), cases=rows)
