"""Zero-cost check of `xle audit` on SpreadsheetBench 2 Debugging dev tasks (no agent).

For each dev task: the cells where the input differs from the golden file (the injected bugs) and
whether `xle audit` flags them (recall), plus how many findings `xle audit` reports on the clean
golden file (noise). Dev split only.

  .cache/harness/bin/python audit_check.py [--split dev|heldout]
"""
import argparse
import collections
import json
import os
import subprocess

import openpyxl

import lib
import ssb2

XLE = os.path.join(lib.REPO, "target/release/xle")


def audit(path):
    p = subprocess.run([XLE, "audit", path, "--json", "--max-cells", "100000"], capture_output=True, text=True, timeout=600)
    v = json.loads(p.stdout)
    cells = collections.defaultdict(set)
    for f in v["findings"]:
        sh, rng = f["cells"].rsplit("!", 1)
        sh = sh.strip("'").replace("''", "'")
        for rc in lib.expand(rng if ":" in rng else f"{rng}:{rng}"):
            cells[(sh, rc)].add(f["rule"])
    return v, cells


def bug_cells(t):
    wi, wg = openpyxl.load_workbook(ssb2.input_path(t)), openpyxl.load_workbook(ssb2.golden_path(t))
    out = set()
    colour = "Color" in t["spreadsheet_path"]
    for sh, rng in ssb2.ranges(t, wg.sheetnames[0]):
        si, sg = ssb2.find_sheet(wi, sh), ssb2.find_sheet(wg, sh)
        if si is None or sg is None:
            continue
        for rc in lib.expand(rng):
            a, b = si.cell(*rc), sg.cell(*rc)
            av, bv = getattr(a.value, "text", a.value), getattr(b.value, "text", b.value)
            diff = av != bv
            if colour:
                diff = diff or ssb2._rgb(a.font.color)[-6:] != ssb2._rgb(b.font.color)[-6:]
            if diff:
                out.add((si.title, rc))
    return out


ap = argparse.ArgumentParser()
ap.add_argument("--split", default="dev")
args = ap.parse_args()
split = json.load(open(os.path.join(lib.HERE, "splits.json")))["ssb2"]
tasks = ssb2.load_tasks()
keys = [k for k in split[args.split] if k.startswith("Debugging/")]
goldens = {}
tot = collections.Counter()
for k in keys:
    t = tasks[k]
    g = ssb2.golden_path(t)
    if g not in goldens:
        goldens[g] = audit(g)
        v = goldens[g][0]
        print(f"golden {os.path.relpath(g, ssb2.ROOT)}: {v['count']} findings {v['by_rule']}")
    gcells = goldens[g][1]
    vi, icells = audit(ssb2.input_path(t))
    bugs = bug_cells(t)
    hit = {c for c in bugs if c in icells}
    new = {c: r for c, r in icells.items() if c not in gcells}  # findings the bug introduced
    rules = collections.Counter(r for c in hit for r in icells[c])
    tot["bugs"] += len(bugs)
    tot["hit"] += len(hit)
    tot["tasks_any"] += bool(hit)
    print(f"{k:18} {ssb2.bug_type(t):12} bug cells {len(bugs):4}  flagged {len(hit):4} ({len(hit)/max(1,len(bugs)):.0%})  "
          f"new findings {len(new):4}  rules {dict(rules)}")
print(f"\nflagged {tot['hit']}/{tot['bugs']} bug cells; {tot['tasks_any']}/{len(keys)} tasks have at least one bug cell flagged")
