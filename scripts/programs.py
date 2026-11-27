"""Build the upstream static zlib library and its test executables on Linux."""
import gzip
import hashlib
import re
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def invoke(args, cwd, data=None):
    return subprocess.run(args, cwd=cwd, input=data or b"", capture_output=True, timeout=60)


def failure(stage, result, work):
    message = result.stderr.decode(errors="replace").replace(str(work), "<build>")
    return {"status": stage + " failed", "reason": message.strip()[:800] or f"exit {result.returncode}"}


def zlib(archive, includes, driver):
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
            obj = work / source.with_suffix(".o").name
            if driver == "gcc":
                command = ["gcc", "-O2", *flags, "-c", root/source, "-o", obj]
            else:
                translated = invoke([driver, *flags, *includes, root/source], work)
                if translated.returncode:
                    return dict(source=str(source), **failure("translation", translated, work))
                asm = obj.with_suffix(".s")
                asm.write_bytes(translated.stdout)
                command = ["gcc", "-x", "assembler", "-c", asm, "-o", obj]
            result = invoke(command, work)
            status = failure("object build", result, work) if result.returncode else {"status": "passed"}
            return dict(source=str(source), **status)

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
        return dict(driver=driver, defines=flags[:2], objects=rows, tests=tests)
