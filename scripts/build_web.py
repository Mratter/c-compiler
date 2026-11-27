"""Build both browser demos from the same pinned sources as the native workloads."""
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

from wasm_runtime import ROOT, DIST, prepare


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build(compiler, browser_compiler, sysroot):
    includes = [ROOT / "include", prepare(sysroot), ROOT / "tests/wasm"]
    pins = json.loads((ROOT / "scripts/sources.json").read_text())
    report = {"compiler_sha256": digest(compiler), "browser_compiler_sha256": digest(browser_compiler), "demos": {}}
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as temp:
        work = Path(temp)
        for name in ("lua", "sqlite"):
            pin = next(p for p in pins if p["file"].startswith(name + "-") and "-tests" not in p["file"])
            archive = ROOT / "vendor/downloads" / pin["file"]
            if digest(archive) != pin["sha256"]:
                raise ValueError(f"Source checksum mismatch for {name}")
            if name == "lua":
                with tarfile.open(archive) as tar:
                    tar.extractall(work, filter="data")
                src, = work.glob("lua-*/src")
                makefile = (src / "Makefile").read_text()
                units = [src / Path(obj).with_suffix(".c") for var in ("CORE_O", "LIB_O")
                         for obj in re.search(rf"^{var}=\s*(.+)$", makefile, re.M)[1].split()]
                flags = ["-D_WASI_EMULATED_SIGNAL", '-DLUA_USER_H="lua_port.h"']
            else:
                with zipfile.ZipFile(archive) as zipped:
                    zipped.extractall(work)
                amalgamation, = work.glob("sqlite-amalgamation-*/sqlite3.c")
                src, units = amalgamation.parent, [amalgamation]
                flags = ["-DSQLITE_OS_OTHER=1", "-DSQLITE_THREADSAFE=0",
                         "-DSQLITE_OMIT_LOAD_EXTENSION", "-DSQLITE_TEMP_STORE=3"]
            units.append(ROOT / "tests/wasm" / (name + ".c"))
            output = work / (name + ".wasm")
            with output.open("wb") as wasm:
                subprocess.run([compiler, "--target=wasm32", *flags,
                                *("-I" + str(p) for p in [*includes, src]), *units],
                               stdout=wasm, check=True)
            report["demos"][name] = dict(source=pin, flags=flags, units=[p.name for p in units],
                                         sha256=digest(output), bytes=output.stat().st_size)
        for name in report["demos"]:
            shutil.copyfile(work / (name + ".wasm"), DIST / (name + ".wasm"))
    shutil.copyfile(browser_compiler, DIST / "compiler.wasm")
    (ROOT / "results/playground-build.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    build(*(Path(p).resolve() for p in sys.argv[1:]))
