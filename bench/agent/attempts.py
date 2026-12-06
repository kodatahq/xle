"""Count arm-B commands the sandbox denied (a command counts once per tool it mentions), by tool, per run: what agents still reach for
outside xle (unzip to look inside the file, python as a calculator, soffice to recalc).

  python3 attempts.py r1-rep1 r1-rep2 r2-rep1 r2-rep2
"""
import glob
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
TOOLS = ["unzip", "python", "soffice"]

print("| Run | B runs | denied commands | with unzip | with python | with soffice | runs with a denial |")
print("|---|---:|---:|---:|---:|---:|---:|")
for run in sys.argv[1:]:
    n = den = runs_with = 0
    by = {t: 0 for t in TOOLS}
    for f in glob.glob(os.path.join(HERE, "results", run, "*", "*.B.json")):
        r = json.load(open(f))
        n += 1
        d = r["agent"].get("denied") or []
        den += len(d)
        runs_with += bool(d)
        for cmd in d:
            s = json.dumps(cmd)
            for t in TOOLS:
                if t in s:
                    by[t] += 1
    print(f"| {run} | {n} | {den} | {by['unzip']} | {by['python']} | {by['soffice']} | {runs_with} |")
