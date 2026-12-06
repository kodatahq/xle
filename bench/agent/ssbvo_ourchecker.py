"""Score an official-style run's outputs with the repo's own SpreadsheetBench checker (run.ssb_compare: forced
LibreOffice recalc of both files, answer_sheet for ranges without a sheet), to separate checker effects from
agent effects in docs/ssb-v1-official.md.   .cache/harness/bin/python ssbvo_ourchecker.py ssbvo-sonnet"""
import glob
import json
import os
import sys

import lib
import run

b = run.SSBV()
out = {}
for f in sorted(glob.glob(os.path.join(lib.HERE, "results", sys.argv[1], "ssbvo", "*.json"))):
    r = json.load(open(f))
    t = r["task"]
    if not r.get("output"):
        out[t] = False
        continue
    rc, _ = lib.recalc(r["output"], os.path.join(r["workspace"], "forced"))
    try:
        out[t] = run.ssb_compare(b.golden_recalc(t), rc or r["output"], b.tasks[t])[0]
    except Exception:  # noqa: BLE001
        out[t] = False
json.dump(out, open(os.path.join(lib.HERE, "results", sys.argv[1], "ssbvo-ourchecker.json"), "w"), indent=1)
sp = run.SPLITS["ssbv"]
print("our checker:", sum(out.values()), "/", len(out), "dev", sum(out[t] for t in sp["dev"] if t in out), "held-out", sum(out[t] for t in sp["heldout"] if t in out))
