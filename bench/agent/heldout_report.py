"""Held-out scores across repeats: median and range per bench and arm, plus per-task stability.

  python3 heldout_report.py ho-rep1 ho-rep2 ho-rep3 > results/heldout-summary.md
"""
import glob
import json
import os
import statistics
import sys
from collections import Counter

HERE = os.path.dirname(os.path.abspath(__file__))


def load(run):
    out = {}
    for f in glob.glob(os.path.join(HERE, "results", run, "*", "*.json")):
        if f.endswith("summary.json"):
            continue
        r = json.load(open(f))
        out[(r["bench"], r["task"], r["arm"])] = r
    return out


def per_rep(rs):
    integ = [r["score"].get("integrity") for r in rs if r["score"].get("integrity")]
    wall = [r["agent"].get("wall_s") or 0 for r in rs]
    return {
        "n": len(rs),
        "pass": sum(1 for r in rs if r["score"].get("pass")),
        "outputs": len(integ),
        "clean": sum(1 for i in integ if i.get("clean")),
        "wall_median": statistics.median(wall) if wall else 0,
        "wall_mean": statistics.mean(wall) if wall else 0,
        "wall_max": max(wall) if wall else 0,
        "cost_mean": statistics.mean([r["agent"].get("cost_usd") or 0 for r in rs]) if rs else 0,
        "denials": sum(r["agent"].get("denials") or 0 for r in rs),
        "no_output": sum(1 for r in rs if r["score"].get("why") == "no output file"),
        "builds": sorted({str(r.get("xle_build")) for r in rs}),
    }


def mr(xs, fmt="{:.0f}"):
    return f"{fmt.format(statistics.median(xs))} ({fmt.format(min(xs))}–{fmt.format(max(xs))})"


def main():
    runs = sys.argv[1:]
    data = [load(r) for r in runs]
    keys = set().union(*[set(d) for d in data])
    benches = sorted({k[0] for k in keys})
    summary = {}
    print(f"Runs: {', '.join(runs)}\n")
    print("| Bench | Arm | Tasks | Correct: median (range) | Correct per rep | Clean files per rep (of outputs) | "
          "Median s per task: median (range) | Mean s | Max s | $ / task (list-price equiv.) | denied cmds | no output |")
    print("|---|---|---:|---|---|---|---|---:|---:|---:|---:|---:|")
    for b in benches:
        summary[b] = {}
        for arm in ("A", "B"):
            reps = [per_rep([r for k, r in d.items() if k[0] == b and k[2] == arm]) for d in data]
            reps = [x for x in reps if x["n"]]
            if not reps:
                continue
            summary[b][arm] = reps
            def j(key, fmt="{}"):
                return " / ".join(fmt.format(x[key]) for x in reps)
            clean = " / ".join(f"{x['clean']}/{x['outputs']}" for x in reps)
            print(f"| {b} | {arm} | {j('n')} | "
                  f"{mr([x['pass'] for x in reps])} = {mr([100 * x['pass'] / x['n'] for x in reps], '{:.1f}')}% | "
                  f"{j('pass')} | {clean} | {mr([x['wall_median'] for x in reps], '{:.1f}')} | "
                  f"{j('wall_mean', '{:.0f}')} | {j('wall_max', '{:.0f}')} | "
                  f"{statistics.mean([x['cost_mean'] for x in reps]):.3f} | {j('denials')} | {j('no_output')} |")
    print()
    builds = sorted({b for bb in summary.values() for reps in bb.values() for x in reps for b in x["builds"]} - {"None"})
    print(f"Arm B xle builds seen: {', '.join(builds)}\n")

    # Per-task stability: how many of the repeats passed, per arm.
    for b in benches:
        tasks = sorted({k[1] for k in keys if k[0] == b})
        dist = {arm: Counter() for arm in ("A", "B")}
        rows = []
        for t in tasks:
            cells = []
            for arm in ("A", "B"):
                rs = [d.get((b, t, arm)) for d in data]
                rs = [r for r in rs if r]
                p = sum(1 for r in rs if r["score"].get("pass"))
                c = sum(1 for r in rs if (r["score"].get("integrity") or {}).get("clean") is False)
                dist[arm][f"{p}/{len(rs)}"] += 1
                cells.append((p, len(rs), c))
            rows.append((t, cells))
        print(f"**{b}: tasks by number of repeats passed**\n")
        print("| Arm | " + " | ".join(sorted(set(dist["A"]) | set(dist["B"]))) + " |")
        cols = sorted(set(dist["A"]) | set(dist["B"]))
        print("|---|" + "---:|" * len(cols))
        for arm in ("A", "B"):
            print(f"| {arm} | " + " | ".join(str(dist[arm][c]) for c in cols) + " |")
        print()
        diff = [(t, c) for t, c in rows if c[0][0] != c[1][0] or c[0][2] or c[1][2]]
        print(f"<details><summary>{b}: tasks where the arms differ or a file was damaged ({len(diff)})</summary>\n")
        print("| Task | A passed | A damaged | B passed | B damaged |\n|---|---:|---:|---:|---:|")
        for t, ((pa, na, ca), (pb, nb, cb)) in diff:
            print(f"| {t} | {pa}/{na} | {ca} | {pb}/{nb} | {cb} |")
        print("\n</details>\n")
    json.dump(summary, open(os.path.join(HERE, "results", "heldout-summary.json"), "w"), indent=1)


if __name__ == "__main__":
    main()
