"""Summarise official-style SpreadsheetBench Verified runs (bench `ssbvo`).

  python3 ssbvo_report.py ssbvo-sonnet [ssbvo-opus-fail ...]   # first run is the base; later runs override per task
  python3 ssbvo_report.py ssbvo-sonnet --fails                  # also list every failed task with the checker's message

Prints the score (all 400, dev 100, held-out 300, by instruction type) and writes results/<base>/ssbvo-summary.json.
"""
import json
import os
import sys
from collections import Counter

HERE = os.path.dirname(os.path.abspath(__file__))
SPLITS = json.load(open(os.path.join(HERE, "splits.json")))["ssbv"]
DEV, HELD = set(SPLITS["dev"]), set(SPLITS["heldout"])


def load(run):
    d = os.path.join(HERE, "results", run, "ssbvo")
    out = {}
    for f in sorted(os.listdir(d)) if os.path.isdir(d) else []:
        if f.endswith(".B.json"):
            r = json.load(open(os.path.join(d, f)))
            out[r["task"]] = r
    return out


def main():
    runs = [a for a in sys.argv[1:] if not a.startswith("--")]
    recs = {}
    for run in runs:
        recs.update(load(run))
    ds = {str(t["id"]): t for t in json.load(open(os.path.join(HERE, ".cache/ssbv/dataset.json")))}
    passed = {t for t, r in recs.items() if r["score"].get("pass")}
    def line(name, ids):
        ids = set(ids)
        done = ids & set(recs)
        return f"| {name} | {len(passed & ids)} / {len(done)} | {100 * len(passed & ids) / max(1, len(done)):.2f}% | {len(ids)} |"
    print("| Set | Pass | % of run | Tasks in set |\n|---|---|---|---|")
    print(line("All 400", ds))
    print(line("Dev 100", DEV))
    print(line("Held-out 300", HELD))
    for ty in ("Cell-Level Manipulation", "Sheet-Level Manipulation"):
        print(line(ty, [t for t in ds if ds[t]["instruction_type"] == ty]))
    walls = [r["agent"].get("wall_s") or 0 for r in recs.values()]
    to = sum(1 for r in recs.values() if r["agent"].get("rc") == -1)
    noout = sum(1 for r in recs.values() if not r.get("output"))
    clean = sum(1 for r in recs.values() if (r["score"].get("integrity") or {}).get("clean"))
    print(f"\nmean wall {sum(walls) / max(1, len(walls)):.1f}s, timeouts {to}, no output {noout}, files clean {clean}/{len(recs)}")
    print("models:", dict(Counter(r["model"] for r in recs.values())))
    fails = sorted(t for t in recs if t not in passed)
    if "--fails" in sys.argv:
        for t in fails:
            r = recs[t]
            sp = "dev" if t in DEV else "ho"
            print(f"{t:>8} {sp:3} {ds[t]['instruction_type'][:4]} {r['model']:6} {r['score'].get('why', '')[:220]}")
    json.dump({"runs": runs, "pass": sorted(passed), "fail": fails, "n": len(recs)},
              open(os.path.join(HERE, "results", runs[0], "ssbvo-summary.json"), "w"), indent=1)


if __name__ == "__main__":
    main()
