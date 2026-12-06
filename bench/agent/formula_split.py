"""Freeze the formulas-required variant of SpreadsheetBench Verified (ssbvf): the tasks whose golden answer
moves when its inputs change (perturb.py, golden scored against itself). Golden files only, no agent.

  .cache/harness/bin/python formula_split.py [--split dev|heldout] [--jobs 4]
"""
import argparse
import json
import os
import sys
from concurrent.futures import ThreadPoolExecutor

sys.argv, _argv = sys.argv[:1], sys.argv
import run  # noqa: E402

sys.argv = _argv
ap = argparse.ArgumentParser()
ap.add_argument("--split", default="dev")
ap.add_argument("--jobs", type=int, default=4)
args = ap.parse_args()
b = run.SSBV()
ids = run.SPLITS["ssbv"][args.split]


def one(tid):
    g = run.ssb_file(tid, "golden")
    r = run.perturb_score(b, tid, g, os.path.join(run.HERE, ".cache/perturb/selfcheck", tid), run.ssb_ranges(b.tasks[tid]), run._same)
    return tid, r


keep = []
with ThreadPoolExecutor(args.jobs) as ex:
    for tid, r in ex.map(one, ids):
        ok = bool(r.get("applicable") and r.get("pass"))
        print(f"{tid:10} applicable={r.get('applicable')} self-pass={r.get('pass')} sensitive={r.get('sensitive')} {r.get('why', '')}", flush=True)
        if ok:
            keep.append(tid)
p = os.path.join(run.HERE, "splits.json")
s = json.load(open(p))
s.setdefault("ssbv_formula", {})[args.split] = sorted(keep)
json.dump(s, open(p, "w"), indent=1)
print(f"{len(keep)}/{len(ids)} {args.split} tasks have live golden answers")
