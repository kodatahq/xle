"""Add the input-perturbation score (perturb.py) to saved results, without agent runs.

  .cache/harness/bin/python add_perturb.py RUN [RUN...] [--bench ssbv|ssb2] [--jobs 3]
"""
import argparse
import glob
import json
import os
import sys
from concurrent.futures import ThreadPoolExecutor

sys.argv, _argv = sys.argv[:1], sys.argv
import run  # noqa: E402

sys.argv = _argv
ap = argparse.ArgumentParser()
ap.add_argument("runs", nargs="+")
ap.add_argument("--bench", default="ssbv")
ap.add_argument("--jobs", type=int, default=3)
ap.add_argument("--force", action="store_true")
args = ap.parse_args()
b = run.BENCHES[args.bench]()
files = [f for r in args.runs for f in glob.glob(os.path.join(run.HERE, "results", r, args.bench, "*.json"))]


def one(f):
    rec = json.load(open(f))
    if "perturb" in rec["score"] and not args.force:
        return f, rec["score"]["perturb"], "kept"
    out, tid = rec.get("output"), rec["task"]
    if not out or not os.path.exists(out):
        return f, None, "no output on disk"
    if args.bench == "ssb2":
        t = b.tasks[tid]
        if t["category"] == "Debugging":
            return f, None, "debugging: not scored"
        p = run.perturb_score(b, tid, out, rec["workspace"], b.mod.ranges(t, None), b.mod.same_value, targets=b.targets(tid))
    else:
        p = run.perturb_score(b, tid, out, rec["workspace"], run.ssb_ranges(b.tasks[tid]), run._same)
    rec["score"]["perturb"] = p
    json.dump(rec, open(f, "w"), indent=1, default=str)
    return f, p, "scored"


with ThreadPoolExecutor(args.jobs) as ex:
    for f, p, st in ex.map(one, files):
        print(os.path.relpath(f, run.HERE), st, None if p is None else (p.get("applicable"), p.get("pass")), flush=True)
