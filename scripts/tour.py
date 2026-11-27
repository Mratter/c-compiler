"""Capture the worked example without transcribing a compiler dump."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def capture(compiler):
    source=ROOT/"tests/tour/score.c"
    def emit(*opts):
        return subprocess.check_output([compiler,*opts,source])
    path=ROOT/"target/tour.wasm"
    module=emit("--target=wasm32","-O2")
    path.write_bytes(module)
    js="""const fs=require('node:fs'),m=new WebAssembly.Module(fs.readFileSync(process.argv[1]));
    const {score}=new WebAssembly.Instance(m).exports;
    console.log(JSON.stringify([0,1,2,3,0xffffffff].map(x=>[x,score(x)>>>0])));"""
    values=json.loads(subprocess.check_output(["node","-e",js,path],text=True))
    assert all(y==(((x+1)*(3 if x&1 else 1)+4)&0xffffffff) for x,y in values)
    report=dict(source=source.relative_to(ROOT).as_posix(),compiler_sha256=hashlib.sha256(compiler.read_bytes()).hexdigest(),
                preprocessed=emit("-E").decode().strip(),ast=emit("--dump-ast").decode(),ssa=emit("-O2","--dump-ssa").decode(),
                assembly=emit("-O2").decode(),wasm_bytes=len(module),wasm_sha256=hashlib.sha256(module).hexdigest(),
                wasm_hex=module.hex(),wasm_calls=values)
    (ROOT/"results/tour.json").write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8")


if __name__=="__main__":
    capture(Path(sys.argv[1]).resolve())
