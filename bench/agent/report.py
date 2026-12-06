"""Aggregate results/<run-id>/ into markdown tables (stdout) and summary.json.

  python3 report.py pilot
"""
import glob
import json
import os
import statistics
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ARMS = ("A", "B", "C", "D", "E")


def load(run):
    rows = []
    for f in sorted(glob.glob(os.path.join(HERE, "results", run, "*", "*.json"))):
        if f.endswith("summary.json"):
            continue
        rows.append(json.load(open(f)))
    return rows


def agg(rs):
    n = len(rs)
    if not n:
        return None
    integ = [r["score"].get("integrity") for r in rs if r["score"].get("integrity")]
    cost = [r["agent"].get("cost_usd") or 0 for r in rs]
    wall = [r["agent"].get("wall_s") or 0 for r in rs]
    turns = [r["agent"].get("turns") or 0 for r in rs]
    toks = [(r["agent"].get("input_tokens") or 0) + (r["agent"].get("output_tokens") or 0) for r in rs]
    return {
        "n": n,
        "pass": sum(1 for r in rs if r["score"].get("pass")),
        "outputs": len(integ),
        "clean": sum(1 for i in integ if i.get("clean")),
        "featureLoss": sum(1 for i in integ if i.get("featuresLost") or i.get("lostParts")),
        "collateral": sum(1 for i in integ if i.get("collateralCells")),
        "styleChanged": sum(1 for i in integ if i.get("stylesChanged")),
        "noOpen": sum(1 for r in rs if r["score"].get("opensInLibreOffice") is False),
        "noOutput": sum(1 for r in rs if r["score"].get("why") in ("no output file", "no output")),
        "cost": sum(cost),
        "cost_mean": statistics.mean(cost),
        "wall_median": statistics.median(wall),
        "turns_mean": statistics.mean(turns),
        "tokens_mean": statistics.mean(toks),
        "denials": sum(r["agent"].get("denials") or 0 for r in rs),
    }


def main():
    run = sys.argv[1]
    rows = load(run)
    out = {}
    for bench in sorted({r["bench"] for r in rows}):
        out[bench] = {}
        for arm in ARMS:
            out[bench][arm] = agg([r for r in rows if r["bench"] == bench and r["arm"] == arm])
    json.dump(out, open(os.path.join(HERE, "results", run, "summary.json"), "w"), indent=1)
    print("| Bench | Arm | Tasks | Pass | Clean file (of outputs) | Lost features/parts | Collateral cell damage | Style changes | $ total | $ / task | median s | turns | tokens / task |")
    print("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    for bench, arms in out.items():
        for arm, a in arms.items():
            if not a:
                continue
            print(f"| {bench} | {arm} | {a['n']} | {a['pass']} ({a['pass']/a['n']:.0%}) | {a['clean']}/{a['outputs']} | "
                  f"{a['featureLoss']} | {a['collateral']} | {a['styleChanged']} | {a['cost']:.2f} | {a['cost_mean']:.3f} | "
                  f"{a['wall_median']:.0f} | {a['turns_mean']:.1f} | {a['tokens_mean']/1000:.0f}k |")
    print()
    # per-task table
    tasks = {}
    for r in rows:
        tasks.setdefault((r["bench"], r["task"]), {})[r["arm"]] = r
    arms = [a for a in ARMS if any(r["arm"] == a for r in rows)]
    print("| Bench | Task | " + " | ".join(f"{a} pass | {a} clean" for a in arms) + " | notes |")
    print("|---|---|" + "---|---|" * len(arms) + "---|")
    for (bench, tid), d in sorted(tasks.items()):
        cells = []
        for arm in arms:
            r = d.get(arm)
            if not r:
                cells += ["-", "-"]
                continue
            i = r["score"].get("integrity")
            cells += ["✅" if r["score"].get("pass") else "❌", "-" if not i else ("✅" if i.get("clean") else "⚠️")]
        note = []
        for arm in arms:
            r = d.get(arm)
            if r and r["score"].get("integrity") and not r["score"]["integrity"].get("clean"):
                i = r["score"]["integrity"]
                bits = []
                if i.get("featuresLost"):
                    bits.append("lost " + ",".join(f"{k}:{v}" for k, v in i["featuresLost"].items()))
                if i.get("lostParts"):
                    bits.append(f"{len(i['lostParts'])} parts")
                if i.get("collateralCells"):
                    bits.append(f"{i['collateralCells']} cells")
                if i.get("stylesChanged"):
                    bits.append(f"{i['stylesChanged']} styles")
                note.append(f"{arm}: " + "; ".join(bits))
        print(f"| {bench} | {tid} | {' | '.join(cells)} | {' / '.join(note)} |")


if __name__ == "__main__":
    main()
