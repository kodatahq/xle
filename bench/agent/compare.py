"""Compare runs side by side (every arm found in them): correct / clean / time ($ list-price equivalent) per bench and arm,
plus per-task outcomes across repeats.

  python3 compare.py pilot r1-rep1 r1-rep2 > results/r1-compare.md
"""
import glob
import json
import os
import statistics
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def load(run):
    out = {}
    for f in glob.glob(os.path.join(HERE, "results", run, "*", "*.json")):
        if f.endswith("summary.json"):
            continue
        r = json.load(open(f))
        out[(r["bench"], r["task"], r["arm"])] = r
    return out


def right_and_clean(r):
    """Headline: the task is done right AND the file is undamaged (read-only tasks: right)."""
    i = r["score"].get("integrity")
    return bool(r["score"].get("pass")) and (i is None or bool(i.get("clean")))


def stats(rs):
    if not rs:
        return None
    integ = [r["score"].get("integrity") for r in rs if r["score"].get("integrity")]
    wall = [r["agent"].get("wall_s") or 0 for r in rs]
    cost = [r["agent"].get("cost_usd") or 0 for r in rs]
    return {
        "n": len(rs),
        "pass": sum(1 for r in rs if r["score"].get("pass")),
        "right_clean": sum(1 for r in rs if right_and_clean(r)),
        "clean": sum(1 for i in integ if i.get("clean")),
        "outputs": len(integ),
        "wall_mean": statistics.mean(wall),
        "wall_median": statistics.median(wall),
        "wall_max": max(wall),
        "cost_mean": statistics.mean(cost),
        "turns_mean": statistics.mean([r["agent"].get("turns") or 0 for r in rs]),
    }


def main():
    runs = sys.argv[1:]
    data = {r: load(r) for r in runs}
    # Compare on the tasks present in every run, per bench.
    keys = set.intersection(*[{(b, t) for (b, t, _a) in d} for d in data.values()])
    arms = sorted({a for d in data.values() for (_b, _t, a) in d})
    benches = sorted({b for b, _ in keys})
    print(f"Runs: {', '.join(runs)}. Only tasks present in every run are counted.\n")
    print("| Bench (tasks) | Arm | Run | Correct | **Right and undamaged** | Clean (of outputs) | Mean s | Median s | Max s | Turns | $ / task (list-price equiv.) |")
    print("|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    summary = {}
    for b in benches:
        tids = sorted(t for bb, t in keys if bb == b)
        for arm in arms:
            for run in runs:
                rs = [data[run][(b, t, arm)] for t in tids if (b, t, arm) in data[run]]
                s = stats(rs)
                if not s:
                    continue
                summary.setdefault(b, {}).setdefault(arm, {})[run] = s
                print(f"| {b} ({len(tids)}) | {arm} | {run} | {s['pass']}/{s['n']} ({s['pass']/s['n']:.0%}) | "
                      f"{s['right_clean']}/{s['n']} ({s['right_clean']/s['n']:.0%}) | {s['clean']}/{s['outputs']} | {s['wall_mean']:.0f} | {s['wall_median']:.0f} | {s['wall_max']:.0f} | "
                      f"{s['turns_mean']:.1f} | {s['cost_mean']:.3f} |")
    json.dump(summary, open(os.path.join(HERE, "results", f"compare-{'_'.join(runs)}.json"[:200]), "w"), indent=1)
    print("\nPer task (✅ correct, ❌ wrong; ⚠️ file damaged; - no run):\n")
    print("| Bench | Task | " + " | ".join(f"{a} {r}" for a in arms for r in runs) + " |")
    print("|---|---|" + "---|" * (len(arms) * len(runs)))
    for b, t in sorted(keys):
        cells = []
        for arm in arms:
            for run in runs:
                r = data[run].get((b, t, arm))
                if not r:
                    cells.append("-")
                    continue
                i = r["score"].get("integrity")
                c = "✅" if r["score"].get("pass") else "❌"
                if i and not i.get("clean"):
                    c += "⚠️"
                cells.append(c)
        print(f"| {b} | {t} | " + " | ".join(cells) + " |")


if __name__ == "__main__":
    main()
