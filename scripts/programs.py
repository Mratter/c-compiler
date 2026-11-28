"""Build pinned C programs and run their upstream workloads in the Linux test image."""
import gzip
import hashlib
import os
import re
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def invoke(args, cwd, data=None, env=None):
    return subprocess.run(args, cwd=cwd, input=data or b"", capture_output=True, timeout=180, env=env)


def failure(stage, result, work):
    message = result.stderr.decode(errors="replace").replace(str(work), "<build>")
    return {"status": stage + " failed", "reason": message.strip()[:800] or f"exit {result.returncode}"}


def build_object(driver, source, obj, work, flags, includes, label, level=None, env=None):
    if driver in ("gcc", "clang-14"):
        command = [driver, level or "-O2", "-fPIC", *flags, "-c", source, "-o", obj]
    else:
        translated = invoke([driver, level or "-O0", *flags, *includes, source], work, env=env)
        if translated.returncode:
            return dict(source=label, **failure("translation", translated, work))
        asm = obj.with_suffix(".s")
        asm.write_bytes(translated.stdout)
        command = ["gcc", "-x", "assembler", "-c", asm, "-o", obj]
    result = invoke(command, work, env=env)
    status = failure("object build", result, work) if result.returncode else {"status": "passed"}
    return dict(source=label, **status)


def record_abi(root, includes):
    rows = []
    for caller, provider in (("gcc", "/compiler"), ("/compiler", "gcc")):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            row = dict(caller=caller, provider=provider)
            rows.append(row)
            for name, driver in (("caller", caller), ("provider", provider)):
                obj = build_object(driver, root/(name+".c"), work/(name+".o"), work,
                                   [], includes, name)
                if obj["status"] != "passed":
                    row.update(obj)
                    break
            else:
                linked = invoke(["gcc", "-o", "test", "caller.o", "provider.o"], work)
                if linked.returncode:
                    row.update(failure("link", linked, work))
                else:
                    ran = invoke(["./test"], work)
                    row.update(status="passed" if ran.returncode == 0 else "execution failed",
                               exit=ran.returncode)
    return rows


def zlib(archive, includes, driver, level=None):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        subprocess.run(["tar", "-xf", archive], cwd=work, check=True)
        root, = work.iterdir()
        makefile = (root / "Makefile.in").read_text()
        objects = [obj for group in ("OBJZ", "OBJG")
                   for obj in re.search(rf"^{group} = (.+)$", makefile, re.M)[1].split()]
        drivers = ["example", "minigzip", "infcover"]
        sources = [Path(obj).with_suffix(".c") for obj in objects]
        sources.extend(Path("test", name + ".c") for name in drivers)
        flags = ["-DHAVE_UNISTD_H", "-DHAVE_STDARG_H", "-I" + str(root)]
        def build(source):
            return build_object(driver, root/source, work/source.with_suffix(".o").name,
                                work, flags, includes, str(source), level)

        with ThreadPoolExecutor(max_workers=4) as pool:
            rows = list(pool.map(build, sources))
        ready = all(r["status"] == "passed" for r in rows[:len(objects)])
        tests = []
        payload = bytes(range(256)) * 1000 + b"zlib regression\n" * 8000
        for name, row in zip(drivers, rows[len(objects):]):
            stage = {"name": name, "status": "blocked on object build"}
            tests.append(stage)
            if not ready or row["status"] != "passed":
                continue
            linked = invoke(["gcc", "-o", name, name + ".o", *objects], work)
            if linked.returncode:
                stage.update(failure("link", linked, work))
                continue
            if name == "minigzip":
                compressed = invoke(["./minigzip"], work, payload)
                decompressed = invoke(["./minigzip", "-d"], work, gzip.compress(payload, mtime=0))
                try:
                    matches = (not compressed.returncode and not decompressed.returncode
                               and gzip.decompress(compressed.stdout) == payload
                               and decompressed.stdout == payload)
                except (OSError, EOFError):
                    matches = False
                stage.update(status="passed" if matches else "gzip interoperability failed",
                             input_sha256=hashlib.sha256(payload).hexdigest())
            else:
                result = invoke(["./" + name], work)
                stage.update(failure("execution", result, work) if result.returncode else {"status": "passed"})
        return dict(driver=driver, optimization=level or "default", defines=flags[:2], objects=rows, tests=tests)

def lua(source_archive, test_archive, includes, driver, locales=None, level=None):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        for archive in (source_archive, test_archive):
            subprocess.run(["tar", "-xf", archive], cwd=work, check=True)
        src, = work.glob("*/src")
        suite, = work.glob("*-tests")
        internal = suite / "ltests"
        makefile = (src / "Makefile").read_text()
        sources = [src / Path(obj).with_suffix(".c")
                   for key in ("CORE_O", "LIB_O", "LUA_O")
                   for obj in re.search(rf"^{key}=\s*(.+)$", makefile, re.M)[1].split()]
        sources.append(internal / "ltests.c")
        libraries = sorted((suite / "libs").glob("*.c"))
        defines = ["-DLUA_USE_LINUX", "-DLUA_USE_READLINE", "-DLUA_COMPAT_5_3", '-DLUA_USER_H="ltests.h"']
        flags = [*defines, "-I" + str(src), "-I" + str(internal)]

        def build(source):
            return build_object(driver, source, work / (source.stem + ".o"), work, flags,
                                includes, str(source.relative_to(work)), level)

        with ThreadPoolExecutor(max_workers=4) as pool:
            rows = list(pool.map(build, sources + libraries))
        result = dict(driver=driver, optimization=level or "default", defines=defines, objects=rows,
                      suite={"name": "all.lua", "status": "blocked on object build"})
        if not all(row["status"] == "passed" for row in rows):
            return result

        binary = work / "lua"
        linked = invoke(["gcc", "-Wl,-E", "-o", binary, *(s.stem + ".o" for s in sources),
                         "-lm", "-ldl", "-lreadline"], work)
        if linked.returncode:
            result["suite"].update(failure("link", linked, work))
            return result
        for lib in libraries:
            # The suite's makefile gives the alternate version of lib2 this filename.
            name = "lib2-v2.so" if lib.stem == "lib22" else lib.stem + ".so"
            linked = invoke(["gcc", "-shared", "-o", suite/"libs"/name, lib.stem + ".o"], work)
            if linked.returncode:
                result["suite"].update(failure("link", linked, work))
                return result
        (suite / "libs/all").touch()
        env = os.environ.copy()
        if locales:
            locale_root = work / "locales"
            subprocess.run(["dpkg-deb", "-x", locales, locale_root], check=True)
            env["LOCPATH"] = str(locale_root/"usr/lib/locale")
        try:
            ran = subprocess.run([str(binary), "all.lua"], cwd=suite, timeout=900, env=env,
                                 input=b"", stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT)
        except subprocess.TimeoutExpired:
            result["suite"].update(status="timeout")
            return result
        output = ran.stdout.decode(errors="replace").replace(str(work), "<build>")
        result["suite"].update(status="passed" if ran.returncode == 0 and "final OK !!!" in output
                               else "execution failed", exit=ran.returncode,
                               omissions=[line.strip() for line in output.splitlines() if "locale not" in line or line.startswith(("+ +", ">>>")) and "skip" in line.lower()])
        if result["suite"]["status"] != "passed":
            result["suite"]["diagnostic"] = output[-2000:]
        return result

def sqlite(archive, client, includes, driver, level=None):
    import zipfile
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        with zipfile.ZipFile(archive) as z:
            z.extractall(work)
        src, = work.glob("sqlite-amalgamation-*")
        sources = [src/"sqlite3.c", client]
        rows = [build_object(driver, s, work/(s.stem+".o"), work,
                             ["-I"+str(src)], includes, s.name, level) for s in sources]
        result = dict(driver=driver, optimization=level or "default", objects=rows,
                      workload={"status": "blocked on object build"})
        if any(r["status"] != "passed" for r in rows):
            return result
        linked = invoke(["gcc", "-o", "queries", "sqlite3.o", "workload.o",
                         "-lm", "-ldl", "-pthread"], work)
        if linked.returncode:
            result["workload"] = failure("link", linked, work)
            return result
        ran = invoke(["./queries"], work)
        if ran.returncode:
            result["workload"] = failure("execution", ran, work)
            return result
        groups = re.split(rb"^\[([a-z]+)\]\n", ran.stdout, flags=re.M)
        expected = ["join", "window", "blob", "index", "reopen", "integrity"]
        names = [name.decode() for name in groups[1::2]]
        if groups[0] or names != expected or any(not data for data in groups[2::2]):
            result["workload"] = {"status": "missing or invalid query output"}
            return result
        result["workload"] = dict(status="passed", groups=[
            dict(query=name, rows=len(data.splitlines()), sha256=hashlib.sha256(data).hexdigest())
            for name, data in zip(names, groups[2::2])])
        return result

def git(archive, includes, driver, level="-O0"):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        subprocess.run(["tar", "-xf", archive], cwd=work, check=True)
        root, = work.iterdir()
        env = dict(os.environ, PROJECT_CC=driver,
                   PROJECT_C_INCLUDE=os.pathsep.join(flag[2:] for flag in includes))
        options = ["COMPUTE_HEADER_DEPENDENCIES=no", "NO_GETTEXT=YesPlease",
                   "NO_TCLTK=YesPlease", "CFLAGS=" + level, "CC=python3 /repo/scripts/git_cc.py"]
        tests = ["t0000-basic.sh", "t0001-init.sh", "t1500-rev-parse.sh",
                 "t2200-add-update.sh", "t3501-revert-cherry-pick.sh",
                 "t5300-pack-object.sh", "t7600-merge.sh", "t1000-read-tree-m-3way.sh",
                 "t1300-config.sh", "t1400-update-ref.sh", "t3100-ls-tree-restrict.sh",
                 "t4000-diff-format.sh", "t4200-rerere.sh", "t5000-tar-tree.sh", "t5100-mailinfo.sh",
                 "t6100-rev-list-in-order.sh", "t7500-commit-template-squash-signoff.sh"]
        result = dict(make_options=options, stages=[],
                      tests=[dict(script=t, status="blocked on build") for t in tests])
        for target in ("git.o", "all"):
            run = subprocess.run(["make", "-j4", *options, target], cwd=root, env=env,
                                 stdin=subprocess.DEVNULL, capture_output=True, timeout=2400)
            stage = dict(target=target, status="passed")
            result["stages"].append(stage)
            if run.returncode:
                stage.update(failure("build", run, work))
                messages = run.stderr.decode(errors="replace").replace(str(work), "<build>").splitlines()
                stage["reason"] = "\n".join(line for line in messages if not line.startswith("warning:"))[-1800:]
                stage["objects_built"] = sum(1 for obj in root.rglob("*.o"))
                return result
        for row in result["tests"]:
            ran = subprocess.run(["sh", row["script"]], cwd=root/"t", env=env,
                                 input=b"", capture_output=True, timeout=900)
            output = ran.stdout.decode(errors="replace")
            cases = []
            for status,number,prefix,desc in re.findall(r"^(not ok|ok) (\d+) (- |# skip )(.*)$", output,re.M):
                outcome = "skipped" if prefix=="# skip " else "known breakage" if "# TODO" in desc else status
                cases.append(dict(case=int(number),outcome=outcome,description=desc))
            plan = re.findall(r"^1\.\.(\d+)\s*$", output, re.M)
            complete = bool(plan) and [c["case"] for c in cases]==list(range(1,int(plan[-1])+1))
            row.update(status="passed" if ran.returncode==0 and complete else "failed", cases=cases)
            if row["status"] != "passed":
                row["diagnostic"] = (output + ran.stderr.decode(errors="replace"))[-1200:]
        return result
