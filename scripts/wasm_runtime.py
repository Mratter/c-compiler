"""Package the pinned, precompiled C library for the WebAssembly host."""
import io
import json
from pathlib import Path
import re
import subprocess
import tarfile

ROOT=Path(__file__).resolve().parents[1]
DIST=ROOT/"web/dist"


def prepare(sysroot):
    pin=next(p for p in json.loads((ROOT/"scripts/sources.json").read_text()) if p.get("tool")=="wasm")
    archive=ROOT/"vendor/downloads"/pin["file"]
    out=ROOT/"vendor/wasi-libc"
    with archive.open("rb") as ar:
        if ar.read(8)!=b"!<arch>\n":raise ValueError("invalid Debian archive")
        while h:=ar.read(60):
            n=int(h[48:58]); data=ar.read(n);ar.read(n%2)
            if h[:16].strip().startswith(b"data.tar"):
                with tarfile.open(fileobj=io.BytesIO(data)) as t:
                    t.extractall(out,members=[m for m in t.getmembers()
                                 if m.name.startswith("./usr/include/wasm32-wasi/") or m.name.endswith("/libc.a")],
                                 filter="data")
                break
    layout=(ROOT/"src/wasm/layout.rs").read_text()
    def constant(name):return re.search(rf"{name}: usize = (\d+);",layout)[1]
    DIST.mkdir(parents=True,exist_ok=True)
    ld,=sysroot.glob("lib/rustlib/*/bin/rust-lld.exe")
    builtins,=(sysroot/"lib/rustlib/wasm32-unknown-unknown/lib").glob("libcompiler_builtins*.rlib")
    subprocess.run([ld,"-flavor","wasm","--no-entry","--strip-all","--no-stack-first","--growable-table",
        "--global-base="+constant("LIBC_BASE"),"--table-base="+constant("LIBC_TABLE_BASE"),"--import-table",
        "--import-memory","--export-memory","--export-all","--allow-undefined","--whole-archive",
        out/"usr/lib/wasm32-wasi/libc.a","--no-whole-archive",*("--export="+n for n in ("__floatditf","__floatunditf","__fixunstfdi")),builtins,"-z","stack-size=524288",
        "-o",DIST/"libc.wasm"],check=True)
    headers={}
    for base,prefix in ((ROOT/"include","/compiler/"),(out/"usr/include/wasm32-wasi","/wasi/")):
        for f in sorted(base.rglob("*")):
            if f.is_file(): headers[prefix+f.relative_to(base).as_posix()]=f.read_text(encoding="utf-8")
    (DIST/"headers.json").write_text(json.dumps(headers,ensure_ascii=False,separators=(",",":")),encoding="utf-8")
    return out/"usr/include/wasm32-wasi"


if __name__=="__main__":
    import sys
    prepare(Path(sys.argv[1]))
