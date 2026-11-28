"""Build each binary from the pinned source, then time the verified workloads in rotation."""
from concurrent.futures import ThreadPoolExecutor
import gzip
import os
import shutil
import hashlib
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import time
import zipfile

import differential
import programs

# Timings use the optimized build of this compiler when the check provides one;
# the test suites keep the debug build with its overflow checks.
PROJECT = "/compiler-release" if Path("/compiler-release").exists() else "/compiler"


def inputs(name, archive, root, repo):
    if name == "sqlite":
        with zipfile.ZipFile(archive) as z:
            z.extractall(root)
        src, = root.glob("sqlite-amalgamation-*")
        return [src/"sqlite3.c", repo/"tests/sqlite/workload.c"], ["-I"+str(src)], ["-lm","-ldl","-pthread"], [], b""
    subprocess.run(["tar","-xf",archive],cwd=root,check=True)
    src, = root.iterdir()
    if name == "lua":
        src = src/"src"
        make = (src/"Makefile").read_text()
        keys = ("CORE_O","LIB_O","LUA_O")
        flags = ["-DLUA_USE_LINUX","-DLUA_COMPAT_5_3","-I"+str(src)]
        return [src/s for s in make_sources(make,keys)], flags, ["-lm","-ldl"], [repo/"tests/lua/benchmark.lua"], b""
    make = (src/"Makefile.in").read_text()
    sources = [src/s for s in make_sources(make,("OBJZ","OBJG"))] + [src/"test/minigzip.c"]
    data = (bytes(range(256))*1000 + b"zlib regression\n"*8000)*16
    return sources, ["-DHAVE_UNISTD_H","-DHAVE_STDARG_H","-I"+str(src)], [], [], data


def make_sources(text, keys):
    return [Path(obj).with_suffix(".c") for key in keys
            for obj in re.search(rf"^{key}\s*=\s*(.+)$",text,re.M)[1].split()]


def benchmark(name, archive, repo, includes, env):
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        sources, flags, libs, args, data = inputs(name,archive,root,repo)
        rows=[]
        binaries=[]
        # Each project build with one SSA pass disabled measures that pass.
        configurations=[(d,l,None) for d in ("gcc","clang-14","/compiler") for l in ("-O0","-O2")]
        configurations+=[("/compiler","-O2",p) for p in ("constants","copies","numbering","dead","registers")]
        for driver,level,disabled in configurations:
            row = dict(driver=driver,optimization=level,times_ns=[])
            extra=[]
            if disabled:
                row["disabled_pass"]=disabled
                extra=["--disable-ssa="+disabled]
            rows.append(row)
            work=root/(Path(driver).name+level+(disabled or ""))
            work.mkdir()
            def build(source):
                start=time.perf_counter_ns()
                actual=PROJECT if driver=="/compiler" else driver
                built=programs.build_object(actual,source,work/(source.stem+".o"),work,extra+flags,
                                            includes,source.name,level,env)
                built["compile_ns"]=time.perf_counter_ns()-start
                return built
            with ThreadPoolExecutor(max_workers=4) as pool:
                objects=list(pool.map(build,sources))
            # The sum over objects does not depend on how builds overlap.
            row["compile_ns"]=sum(o.pop("compile_ns") for o in objects)
            failed=[o for o in objects if o["status"]!="passed"]
            if failed:
                row.update(status="build failed", failures=failed)
                continue
            binary=work/"program"
            linked=programs.invoke(["gcc","-o",binary,*(s.stem+".o" for s in sources),*libs],work)
            if linked.returncode:
                row.update(programs.failure("link",linked,work))
                continue
            size=subprocess.check_output(["size","-A",binary],text=True)
            row["text_bytes"]=int(re.search(r"^\.text\s+(\d+)",size,re.M)[1])
            binaries.append((row,binary))

        return time_programs(name,root,rows,binaries,args,data)


def time_programs(name,root,rows,binaries,args,data):
    reference=None
    for trial in range(8):
        for i in range(len(binaries)):
            row,binary=binaries[(i+trial)%len(binaries)]
            if row.get("status","passed")!="passed":
                continue
            with tempfile.TemporaryDirectory(dir=root) as cwd:
                start=time.perf_counter_ns()
                ran=programs.invoke([binary,*args],cwd,data)
                elapsed=time.perf_counter_ns()-start
            if ran.returncode:
                row.update(programs.failure("execution",ran,root))
                continue
            output=ran.stdout
            if name=="zlib":
                try:
                    if gzip.decompress(output)!=data: raise ValueError("round trip")
                except (ValueError,OSError,EOFError):
                    row["status"]="gzip mismatch"
                    continue
            digest=hashlib.sha256(output).hexdigest()
            if reference is None and row["driver"]=="gcc" and row["optimization"]=="-O0":
                reference=digest
            if digest!=reference:
                row.update(status="output mismatch",output_sha256=digest)
                continue
            row.update(status="passed",output_sha256=digest)
            if trial:
                row["times_ns"].append(elapsed)
    for row in rows:
        if row.get("status")=="passed":
            row["median_ns"]=int(statistics.median(row["times_ns"]))
    return rows


def git_benchmark(archive, includes, env):
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        fixture=root/"fixture"
        subprocess.run(["git","init","--quiet","--bare",fixture],check=True)
        stream=bytearray()
        for i in range(384):
            body=(f"file revision {i}\n"+"unchanged line of text\n"*(128+i%32)).encode()
            stream.extend(f"commit refs/heads/main\ncommitter Tester <tester@example.invalid> {1000000000+i} +0000\ndata 1\nx\nM 100644 inline file-{i%32}\ndata {len(body)}\n".encode())
            stream.extend(body+b"\n")
        subprocess.run(["git","-C",fixture,"fast-import","--quiet"],input=stream,check=True)
        rows=[];binaries=[]
        for driver in ("gcc","clang-14","/compiler"):
            for level in ("-O0","-O2"):
                row=dict(driver=driver,optimization=level,times_ns=[])
                rows.append(row)
                with tempfile.TemporaryDirectory(dir=root) as tmp_src:
                    subprocess.run(["tar","-xf",archive],cwd=tmp_src,check=True)
                    source,=Path(tmp_src).iterdir()
                    cc="python3 /repo/scripts/git_cc.py" if driver=="/compiler" else driver
                    options=["COMPUTE_HEADER_DEPENDENCIES=no","NO_GETTEXT=YesPlease","NO_TCLTK=YesPlease",
                             "CC="+cc,"CFLAGS="+level]
                    start=time.perf_counter_ns()
                    build=subprocess.run(["make","-j4",*options,"git"],cwd=source,
                                         env=dict(env,PROJECT_CC=PROJECT if driver=="/compiler" else driver,
                                                  PROJECT_C_INCLUDE=os.pathsep.join(p[2:] for p in includes)),
                                         capture_output=True,timeout=2400)
                    # Git builds with four parallel jobs, so this is wall-clock time.
                    row["build_wall_ns"]=time.perf_counter_ns()-start
                    if build.returncode:
                        row.update(programs.failure("build",build,source))
                        continue
                    binary=root/(Path(driver).name+level)
                    shutil.copy2(source/"git",binary)
                    size=subprocess.check_output(["size","-A",binary],text=True)
                    row["text_bytes"]=int(re.search(r"^\.text\s+(\d+)",size,re.M)[1])
                    binaries.append((row,binary))
        return time_programs("git",root,rows,binaries,["-C",fixture,"-c","pack.threads=1","pack-objects",
                             "--all","--stdout","--no-reuse-object","--no-reuse-delta"],b"")


def run(repo, archives, pins, includes):
    out={}
    with differential.oracle_tools(archives,[p for p in pins if p.get("tool")=="differential"]) as (_,env):
        for name,prefix in (("zlib","zlib-"),("lua","lua-5"),("sqlite","sqlite-amalgamation")):
            pin=next(p for p in pins if p["file"].startswith(prefix) and "-tests" not in p["file"])
            out[name]=dict(source=pin,runs=benchmark(name,archives/pin["file"],repo,includes,env))
        pin=next(p for p in pins if p["file"].startswith("git-"))
        out["git"]=dict(source=pin,runs=git_benchmark(archives/pin["file"],includes,env))
    return out
