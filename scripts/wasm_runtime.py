"""Package the pinned, precompiled C library for the WebAssembly host."""
import io
import json
from pathlib import Path
import re
import subprocess
import tarfile

ROOT=Path(__file__).resolve().parents[1]
DIST=ROOT/"web/dist"


def members(archive):
    """Read the GNU ar name table used by the pinned Debian archives."""
    with archive.open("rb") as f:
        if f.read(8)!=b"!<arch>\n":raise ValueError("invalid runtime archive")
        names=b""
        while h:=f.read(60):
            size=int(h[48:58])
            data=f.read(size)
            padding=f.read(size%2)
            name=h[:16].decode().strip()
            if name=="//":names=data
            elif name.startswith("/") and name[1:].isdigit():
                name=names[int(name[1:]):].split(b"/\n",1)[0].decode()
            else:name=name.removesuffix("/")
            yield name,h+data+padding


def extended_libc(libdir):
    # The print/scan variant replaces the six libc objects as a group, including
    # every caller of its private __floatscan function with a different ABI.
    variant=libdir/"libc-printscan-long-double.a"
    replace={name.replace(".long-double.o",".o") for name,_ in members(variant) if name.endswith(".long-double.o")}
    filtered=ROOT/"target/libc-default-objects.a"
    found=set()
    with filtered.open("wb") as out:
        out.write(b"!<arch>\n")
        for name,raw in members(libdir/"libc.a"):
            if name in replace:found.add(name)
            elif name:out.write(raw)  # whole-archive linking needs no symbol index
    if found!=replace:raise ValueError("unmatched long double archive member")
    return variant,filtered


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
                                 if m.name.startswith("./usr/include/wasm32-wasi/") or m.name.endswith(("/libc.a","/libc-printscan-long-double.a"))],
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
        *extended_libc(out/"usr/lib/wasm32-wasi"),"--no-whole-archive",*("--export="+n for n in ("__floatditf","__floatunditf","__fixunstfdi")),builtins,"-z","stack-size=524288",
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
