"""Interpret the subset of GCC execution directives whose target and flags we implement."""
import re
import shlex


def setup(path,target="x86-64"):
    flags=[]
    inputs=[path]
    if path.suffix!=".c" or path.with_suffix(".x").exists():
        return None, None, "assembly input or target-specific harness"
    if path.parent.name=="ieee":
        flags.append("-fno-inline")
        if target=="wasm32":flags.append("-DSIGNAL_SUPPRESS")
    if path.parent.name=="builtins":
        inputs.extend([path.with_name(path.stem+"-lib.c"),path.parent/"lib/main.c"])
        flags.extend(["-fno-tree-dse","-fno-tree-loop-distribute-patterns","-fno-tracer",
                      "-fno-ipa-ra","-fno-inline-functions"])
    # A directive can contain nested target selectors. Never consume only the
    # prefix: an unrecognized selector must leave the entire test ungraded.
    for src in inputs:
        if not src.is_file():
            return None,None,"missing companion "+src.name
        source=src.read_text(errors="replace")
        for match in re.finditer(r"\{\s*dg-",source):
            start=match.start()
            depth=1
            pos=match.end()
            while pos<len(source) and depth:
                depth+=(source[pos]=="{")-(source[pos]=="}")
                pos+=1
            body=source[start+1:pos-1].strip()
            name,_,args=body.partition(" ")
            args=args.strip()
            if name=="dg-require-effective-target" and args in ("lp64","mmap") and target=="wasm32":
                return None,None,body
            if name=="dg-require-effective-target" and args in {
                    "int32plus","int32","lp64","double64plus","fileio","c99_runtime","alloca",
                    "mmap","stdint_types","indirect_calls"}:
                continue
            if name=="dg-do" and args=="run":
                continue
            if name in ("dg-options","dg-additional-options") and re.fullmatch(r'"[^"]+"',args):
                options=shlex.split(args[1:-1])
                if all(f in ("-fpermissive","-fno-inline","-fwrapv","-std=c99","-Wno-psabi") or f.startswith("-D") for f in options):
                    flags.extend(options)
                    continue
            if name=="dg-skip-if" and re.fullmatch(r'"[^"]*"\s+\{\s*freestanding\s*\}',args):
                continue
            return None,None,body
    return inputs,flags,None
