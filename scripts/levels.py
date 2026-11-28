"""List cases that pass at one level and fail at the other in two quick reports."""
import json
import sys

def load(path):
    return {(s["name"], r["case"]): r for s in json.load(open(path)) for r in s["cases"]}

a, b = load(sys.argv[1]), load(sys.argv[2])
for k in sorted(a):
    if k in b and a[k]["status"] == "passed" and b[k]["status"] != "passed":
        print(k[0], k[1], b[k]["status"], b[k].get("reason", "")[:150].replace("\n", " "))
