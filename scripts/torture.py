"""Interpret the GCC execution-test directives for one target.

A directive either applies to the target and is honoured, or provably does not
apply (a selector for another target). Anything this script cannot evaluate
leaves the whole test ungraded, so no test is run under conditions it rejects.
"""
import fnmatch
import re
import shlex

TRIPLETS = {"x86-64": "x86_64-pc-linux-gnu", "wasm32": "wasm32-unknown-wasi"}

# Effective targets as defined by GCC's target-supports.exp for these targets and
# this compiler. A name missing from both sets is unknown and leaves a test ungraded.
TRUE = {
    "x86-64": {"lp64", "int32plus", "int32", "double64plus", "double64", "fileio", "c99_runtime",
               "alloca", "mmap", "stdint_types", "indirect_calls", "label_values",
               "indirect_jumps", "longlong64", "size32plus", "ptr32plus", "fpic", "nonpic",
               "large_double", "inf", "x86", "lto", "stack_size", "trapping", "sync_int_long"},
    "wasm32": {"ilp32", "int32plus", "int32", "double64plus", "double64", "fileio", "c99_runtime",
               "alloca", "stdint_types", "indirect_calls", "label_values", "indirect_jumps",
               "longlong64", "size32plus", "ptr32plus", "nonpic", "inf", "large_double"},
}
FALSE = {
    "x86-64": {"ilp32", "ia32", "int128", "trampolines", "untyped_assembly", "return_address",
               "dfp", "freestanding", "newlib_nano_io", "vxworks_kernel", "int16", "avr",
               "unwrapped", "lp64_or_freestanding"},
    "wasm32": {"lp64", "ia32", "x86", "int128", "trampolines", "untyped_assembly", "return_address",
               "dfp", "freestanding", "newlib_nano_io", "vxworks_kernel", "int16", "avr", "mmap",
               "unwrapped", "fpic"},
}

# Options that this compiler accepts and that cannot change a well-defined program.
ACCEPTED = re.compile(r"-fpermissive|-fno-inline|-fwrapv|-std=(c99|gnu89|gnu90|gnu99|gnu11|c11)|"
                      r"-fgnu89-inline|-Wno-psabi|-w|-W.*|-D.*|-O[0-3s]?|-fno-tree-.*|-ftree-.*|"
                      r"-fno-ipa-.*|-fipa-.*|-fno-common|-fmodulo-sched|-fno-early-inlining|"
                      r"-fno-vect-cost-model|-fno-ira-share-spill-slots|-fno-strict-aliasing|"
                      r"-fno-strict-overflow|-fno-builtin-.*|-fno-builtin|-fexpensive-optimizations|"
                      r"-fno-dce|-finput-charset=utf-8|-fnon-call-exceptions|-fpic|-mno-mmx|-mno-stv")


class Unknown(Exception):
    pass


def braces(text, pos):
    """Return the contents of the {...} group at text[pos] and the index after it."""
    if text[pos] != "{":
        raise Unknown(text)
    depth, i = 0, pos
    while i < len(text):
        depth += (text[i] == "{") - (text[i] == "}")
        i += 1
        if depth == 0:
            return text[pos + 1:i - 1], i
    raise Unknown(text)


def arguments(text):
    """Split directive arguments into words, quoted strings and brace groups."""
    out, i = [], 0
    while i < len(text):
        c = text[i]
        if c.isspace():
            i += 1
        elif c == "{":
            body, i = braces(text, i)
            out.append(("group", body.strip()))
        elif c == '"':
            j = text.index('"', i + 1)
            out.append(("string", text[i + 1:j]))
            i = j + 1
        else:
            j = i
            while j < len(text) and not text[j].isspace():
                j += 1
            out.append(("word", text[i:j]))
            i = j
    return out


def selector(text, target):
    """Evaluate a target selector such as `target { x86_64-*-* && lp64 }`."""
    tokens = re.findall(r"\{|\}|&&|\|\||!|\"[^\"]*\"|[^\s{}!\"]+", text)
    if tokens[:1] == ["target"]:
        tokens = tokens[1:]
    elif tokens[:1] in (["xfail"], ["require"]):
        raise Unknown(text)
    pos = 0

    def atom():
        nonlocal pos
        token = tokens[pos]
        pos += 1
        if token == "!":
            return not atom()
        if token == "{":
            value = disjunction()
            if tokens[pos] != "}":
                raise Unknown(text)
            pos += 1
            return value
        name = token.strip('"')
        if "-" in name and "*" in name or name.count("-") >= 2:
            return fnmatch.fnmatch(TRIPLETS[target], name)
        if name in TRUE[target]:
            return True
        if name in FALSE[target]:
            return False
        raise Unknown(name)

    def conjunction():
        nonlocal pos
        value = atom()
        while pos < len(tokens) and tokens[pos] == "&&":
            pos += 1
            value = atom() and value
        return value

    def disjunction():
        nonlocal pos
        value = conjunction()
        while pos < len(tokens) and tokens[pos] not in ("}",):
            if tokens[pos] == "||":
                pos += 1
            value = conjunction() or value
        return value

    if not tokens:
        return True
    value = disjunction()
    if pos != len(tokens):
        raise Unknown(text)
    return value


def options_match(patterns, current):
    words = shlex.split(patterns)
    return any(w == "*" or any(fnmatch.fnmatch(o, w) for o in current) for w in words)


def directive(name, args, target, level, flags):
    """Apply one directive. Returns None to continue, or a reason to leave the test ungraded."""
    parts = arguments(args)
    kinds = [k for k, _ in parts]
    values = [v for _, v in parts]
    if name == "dg-do":
        if values[:1] != ["run"] or len(values) > 2 or len(values) == 2 and not selector(values[1], target):
            return "dg-do " + args
        return None
    if name == "dg-require-effective-target":
        if len(values) == 2 and kinds[1] == "group" and not selector(values[1], target):
            return None
        return None if selector(values[0], target) else "requires " + values[0]
    if name in ("dg-options", "dg-additional-options"):
        if len(values) == 2 and not selector(values[1], target):
            return None
        if len(values) not in (1, 2):
            raise Unknown(args)
        options = shlex.split(values[0])
        if not all(ACCEPTED.fullmatch(o) for o in options):
            raise Unknown(args)
        flags.extend(options)
        return None
    if name == "dg-add-options":
        # Neither option set adds flags on these targets.
        if values[0] in ("stack_size", "ieee"):
            return None
        raise Unknown(args)
    if name in ("dg-skip-if", "dg-xfail-if", "dg-xfail-run-if"):
        if kinds[:2] != ["string", "group"]:
            raise Unknown(args)
        include = values[2] if len(values) > 2 else "*"
        exclude = values[3] if len(values) > 3 else ""
        applies = selector(values[1], target) and options_match(include, [level, *flags]) \
            and not options_match(exclude, [level, *flags])
        if not applies:
            return None
        return ("skipped: " if name == "dg-skip-if" else "expected to fail: ") + values[0]
    if name == "dg-require-stack-size":
        return None
    if name in ("dg-require-alias", "dg-require-weak"):
        return None if target == "x86-64" else name
    if name in ("dg-prune-output", "dg-message", "dg-warning", "dg-bogus", "dg-timeout-factor"):
        return None
    raise Unknown(name)


def setup(path, target="x86-64", level="-O0"):
    flags = []
    inputs = [path]
    if path.suffix != ".c" or path.with_suffix(".x").exists():
        return None, None, "assembly input or target-specific harness"
    if path.parent.name == "ieee":
        flags.append("-fno-inline")
        if target == "wasm32":
            flags.append("-DSIGNAL_SUPPRESS")
    if path.parent.name == "builtins":
        inputs.extend([path.with_name(path.stem + "-lib.c"), path.parent / "lib/main.c"])
        flags.extend(["-fno-tree-dse", "-fno-tree-loop-distribute-patterns", "-fno-tracer",
                      "-fno-ipa-ra", "-fno-inline-functions"])
    for src in inputs:
        if not src.is_file():
            return None, None, "missing companion " + src.name
        source = src.read_text(errors="replace")
        for match in re.finditer(r"\{\s*dg-", source):
            start = match.start()
            depth = 1
            pos = match.end()
            while pos < len(source) and depth:
                depth += (source[pos] == "{") - (source[pos] == "}")
                pos += 1
            body = source[start + 1:pos - 1].strip()
            name, _, args = body.partition(" ")
            try:
                reason = directive(name, args.strip(), target, level, flags)
            except (Unknown, IndexError, ValueError):
                return None, None, body
            if reason:
                return None, None, reason
    return inputs, flags, None
