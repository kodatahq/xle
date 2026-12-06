"""All arms side by side when they come from different runs: correct / files undamaged / time.

  python3 arms_compare.py A=r1-rep1,r1-rep2 B=r2-rep1,r2-rep2 C,D,E=arms-rep1,arms-rep2
  python3 arms_compare.py A,B=ho-rep1 C,D,E=arms-ho

Each ARMS=RUNS spec reads those arms from those runs (under the current --root). Only tasks that
every arm has in every one of its runs are counted, per bench. Counts are summed over repeats.
"""
import glob
import json
import os
import statistics
import sys

from compare import right_and_clean

HERE = os.path.dirname(os.path.abspath(__file__))
NAMES = {"A": "python/openpyxl", "B": "xle + skill", "C": "excel-mcp-server (haris-musa)",
         "D": "excel-mcp-server (negokaz)", "E": "node + exceljs"}


def main():
    root = os.path.join(HERE, "results")
    data = {}  # arm -> [ {(bench, task): rec} per run ]
    args = sys.argv[1:]
    i = 0
    while i < len(args):
        if args[i] == "--root":
            root = os.path.abspath(args[i + 1])
            i += 2
            continue
        arms, runs = args[i].split("=")
        for run in runs.split(","):
            recs = {}
            for f in glob.glob(os.path.join(root, run, "*", "*.json")):
                if f.endswith("summary.json"):
                    continue
                r = json.load(open(f))
                recs.setdefault(r["arm"], {})[(r["bench"], r["task"])] = r
            for arm in arms.split(","):
                data.setdefault(arm, []).append(recs.get(arm, {}))
        i += 1
    keys = set.intersection(*[set(run) for runs in data.values() for run in runs])
    print("| Bench (tasks x repeats) | Arm | Toolbox | Correct | **Right and undamaged** | Files undamaged (of outputs) | Median s | Mean s | Turns |")
    print("|---|---|---|---:|---:|---:|---:|---:|---:|")
    for b in sorted({k[0] for k in keys}):
        tids = sorted(k for k in keys if k[0] == b)
        for arm in sorted(data):
            rs = [run[k] for run in data[arm] for k in tids]
            integ = [r["score"].get("integrity") for r in rs if r["score"].get("integrity")]
            ok = sum(1 for r in rs if r["score"].get("pass"))
            rc = sum(1 for r in rs if right_and_clean(r))
            clean = sum(1 for x in integ if x.get("clean"))
            wall = [r["agent"].get("wall_s") or 0 for r in rs]
            turns = [r["agent"].get("turns") or 0 for r in rs]
            print(f"| {b} ({len(tids)} x {len(data[arm])}) | {arm} | {NAMES[arm]} | {ok}/{len(rs)} ({ok / len(rs):.0%}) | {rc}/{len(rs)} ({rc / len(rs):.0%}) | "
                  f"{clean}/{len(integ)} ({clean / max(1, len(integ)):.0%}) | {statistics.median(wall):.0f} | "
                  f"{statistics.mean(wall):.0f} | {statistics.mean(turns):.1f} |")


if __name__ == "__main__":
    main()
