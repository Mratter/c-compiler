"""Compile pinned upstream cases to wasm32 modules and execute them with Node's WASI host."""
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import os
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import torture
from wasm_runtime import ROOT, prepare


def unpack(pin):
    archive=ROOT/"vendor/downloads"/pin["file"]
    dest=ROOT/"target/wasm-suites"/pin.get("sha256",pin.get("sha512"))
    root=dest/pin["suite_path"]
    if not (dest/".ready").exists():
        with tarfile.open(archive) as tar:
            tar.extractall(dest,members=(m for m in tar if m.name==pin["suite_path"] or m.name.startswith(pin["suite_path"]+"/")),filter="data")
        (dest/".ready").touch()
    return root


def measure(compiler, includes, suite, root, cases, level):
    def run(path):
        sources,flags,skip=[path],[],None
        if suite=="gcc-execute":
            sources,flags,skip=torture.setup(path,"wasm32",level)
        row=dict(case=path.relative_to(root).as_posix())
        if skip:return dict(row,status="unsupported harness",reason=skip)
        name="translation"
        with tempfile.TemporaryDirectory(dir=ROOT/"target") as tmp:
            try:
                compile_run=subprocess.run([compiler,"--target=wasm32",level,*flags,*includes,*sources],
                                           cwd=tmp,stdin=subprocess.DEVNULL,capture_output=True,timeout=30)
                if compile_run.returncode:
                    msg=compile_run.stderr.decode(errors="replace").replace(str(root),"<suite>")
                    return dict(row,status="translation rejected" if compile_run.returncode==1 else "compiler failed",
                                reason=msg.strip()[:450])
                module=Path(tmp,"program.wasm")
                module.write_bytes(compile_run.stdout)
                name="execution"
                ran=subprocess.run(["node","--no-warnings",ROOT/"scripts/wasm_run.mjs",module],cwd=tmp,
                                   stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=8)
                if ran.returncode:
                    return dict(row,status="execution failed",reason=ran.stdout.decode(errors="replace")[:400] or f"exit {ran.returncode}")
                if suite=="c-testsuite" and ran.stdout!=Path(str(path)+".expected").read_bytes():
                    return dict(row,status="wrong output",reason=repr(ran.stdout[:160]))
                return dict(row,status="passed")
            except subprocess.TimeoutExpired:
                return dict(row,status="timeout",reason=name)
    with ThreadPoolExecutor(max_workers=int(os.environ.get("JOBS", "4"))) as pool:
        rows=list(pool.map(run,sorted(cases)))
    counts=Counter(x["status"] for x in rows)
    print(f"{suite:16} wasm32 {level} {counts['passed']} / {len(rows)}",flush=True)
    return dict(name=suite,passed=counts["passed"],total=len(rows),counts=dict(sorted(counts.items())),cases=rows)


def main(compiler,sysroot):
    pins=json.loads((ROOT/"scripts/sources.json").read_text())
    includes=["-I"+str(ROOT/"include"),"-I"+str(prepare(sysroot))]
    cp,gp=[p for p in pins if "suite_path" in p]
    c,g=unpack(cp),unpack(gp)
    gcases=[p for p in g.rglob("*") if p.suffix in (".c",".S") and "lib" not in p.relative_to(g).parts and not p.name.endswith("-lib.c")]
    for level in ("-O0", "-O2"):
        regression=measure(compiler,includes,"regressions",ROOT/"tests",(ROOT/"tests").glob("*.c"),level)
        suites=[measure(compiler,includes,"c-testsuite",c,c.glob("*.c"),level),measure(compiler,includes,"gcc-execute",g,gcases,level)]
        report=dict(backend="wasm32",optimization=level,compiler_sha256=hashlib.sha256(compiler.read_bytes()).hexdigest(),
                    runtime_sha256=hashlib.sha256((ROOT/"web/dist/libc.wasm").read_bytes()).hexdigest(),
                    engine=subprocess.check_output(["node","--version"],text=True).strip(),
                    sources=[cp,gp,next(p for p in pins if p.get("tool")=="wasm")],regressions=regression,suites=suites)
        output=ROOT/("results/wasm32-O2.json" if level=="-O2" else "results/wasm32.json")
        tmp=output.with_suffix(".tmp");tmp.write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8");tmp.replace(output)


if __name__=="__main__":
    main(*(Path(x).resolve() for x in sys.argv[1:]))
