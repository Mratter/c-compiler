"""Group non-passing suite cases by cause from a results/*.json report."""
import json
import re
import sys
from collections import Counter

RULES = [
    ("assembly input or .x target script", r"assembly input or target-specific harness"),
    ("GNU inline assembly", r"'asm'|__asm|asm statement|inline assembly"),
    ("GNU vector types", r"vector_size|__vector"),
    ("complex numbers", r"_Complex|__complex|__real|__imag|conj"),
    ("nested functions or trampolines", r"trampolines|nested function|expected ';', found '\{'"),
    ("variably modified types beyond block-scope arrays", r"variably modified"),
    ("GCC features not implemented (__builtin_apply, return address, decimal float)",
     r"requires (untyped_assembly|return_address|unwrapped|dfp)|__builtin_longjmp|__builtin_setjmp"),
    ("computed goto (label values)", r"label_values|indirect_jumps|'&&'"),
    ("gnu89 dialect / implicit declarations", r"gnu89|implicit"),
    ("__builtin functions", r"__builtin_|builtin"),
    ("attributes", r"attribute|__attribute__"),
    ("predefined type macros", r"__U?INT\w*_TYPE__|__SIZE_TYPE__|__PTRDIFF_TYPE__"),
    ("int128", r"int128"),
    ("records by value / va_arg records", r"record parameter|va_arg requires|record return|argument ABI"),
    ("statement expressions", r"statement expression"),
    ("flexible or empty records", r"flexible|empty record"),
    ("constant expressions", r"constant expression"),
    ("WebAssembly lowering gaps", r"wasm|WebAssembly"),
    ("needs optimizer (link_error / folded builtins)", r"link_error|link_failure|undefined reference"),
    ("directive or option this harness does not accept", r"dg-skip-if|dg-xfail-if|dg-require|dg-add-options|dg-options|dg-additional-options|dg-prune|skipped:|expected to fail:|requires "),
]


def bucket(row):
    text = row["status"] + " " + row.get("reason", "")
    if row["status"] in ("execution failed", "wrong output", "timeout"):
        return "runtime failure (" + row["status"] + ")"
    for name, pattern in RULES:
        if re.search(pattern, text):
            return name
    return "other " + row["status"]


def table(path):
    report = json.load(open(path))
    out = {}
    for suite in report["suites"]:
        out[suite["name"]] = Counter(bucket(r) for r in suite["cases"] if r["status"] != "passed")
    return out


if __name__ == "__main__":
    for path in sys.argv[1:]:
        for suite, counts in table(path).items():
            print(f"{path} {suite}: {sum(counts.values())} not passed")
            for name, n in counts.most_common():
                print(f"  {n:4} {name}")
