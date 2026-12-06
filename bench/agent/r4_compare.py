"""Round 4 vs round 3, Sonnet, dev splits: arm A baseline (unchanged since round 1), arm B in round 3, arm B in
round 4, and the gap (B minus A) for each. Headline metric: right and undamaged (gap.right_ok).

  python3 r4_compare.py            # markdown table + results/r4-compare.json
"""
import glob
import json
import os
import statistics

from gap import right_ok

HERE = os.path.dirname(os.path.abspath(__file__))

# bench: (A runs, B round-3 runs, B round-4 runs). Arm A never changed; its most recent Sonnet runs are used.
SPEC = {
    "tickmark": (["r1-rep1", "r1-rep2"], ["r3-sonnet-rep1", "r3-sonnet-rep2"], ["r4-sonnet-rep1", "r4-sonnet-rep2"]),
    "ssb2": (["r3-sonnet-rep1", "r3-sonnet-rep2"], ["r3-sonnet-rep1", "r3-sonnet-rep2"], ["r4-sonnet-rep1", "r4-sonnet-rep2"]),
    "ssbv": (["r1-rep1", "r1-rep2"], ["r2-rep1", "r2-rep2"], ["r4-sonnet-rep1", "r4-sonnet-rep2"]),
}


def load(runs, bench, arm):
    out = []
    for run in runs:
        for f in glob.glob(os.path.join(HERE, "results", run, bench, f"*.{arm}.json")):
            r = json.load(open(f))
            if (r.get("model") or "sonnet") == "sonnet":
                out.append(r)
    return out


def stats(rs, tasks):
    rs = [r for r in rs if r["task"] in tasks]
    if not rs:
        return None
    part = [(r["score"].get("ssb2") or {}).get("modification_accuracy") for r in rs]
    part = [p for p in part if p is not None]
    return {
        "n": len(rs),
        "right": sum(bool(r["score"].get("pass")) for r in rs) / len(rs),
        "right_ok": sum(right_ok(r) for r in rs) / len(rs),
        "partial": statistics.mean(part) if part else None,
        "median_s": statistics.median([r["agent"].get("wall_s") or 0 for r in rs]),
        "cost": statistics.mean([r["agent"].get("cost_usd") or 0 for r in rs]),
        "per_task": {t: [right_ok(r) for r in rs if r["task"] == t] for t in sorted(tasks)},
    }


def main():
    pct = lambda x: "-" if x is None else f"{x:.0%}"  # noqa: E731
    print("| Bench (dev, Sonnet) | Tasks | Runs A / B r3 / B r4 | Right+undamaged A | B r3 | **B r4** | Gap r3 | **Gap r4** | SSB2 partial A / r3 / r4 | Median s B r3 → r4 | $/task B r3 → r4 |")
    print("|---|---:|---|---:|---:|---:|---:|---:|---|---|---|")
    out = {}
    for bench, (ra, rb3, rb4) in SPEC.items():
        A, B3, B4 = load(ra, bench, "A"), load(rb3, bench, "B"), load(rb4, bench, "B")
        tasks = {r["task"] for r in A} & {r["task"] for r in B3} & {r["task"] for r in B4}
        if not tasks:
            print(f"| {bench} | 0 | (no common tasks yet) |||||||||")
            continue
        a, b3, b4 = stats(A, tasks), stats(B3, tasks), stats(B4, tasks)
        g3, g4 = (b3["right_ok"] - a["right_ok"]) * 100, (b4["right_ok"] - a["right_ok"]) * 100
        print(f"| {bench} | {len(tasks)} | {a['n']} / {b3['n']} / {b4['n']} | {pct(a['right_ok'])} | {pct(b3['right_ok'])} | "
              f"**{pct(b4['right_ok'])}** | {g3:+.0f} pts | **{g4:+.0f} pts** | {pct(a['partial'])} / {pct(b3['partial'])} / {pct(b4['partial'])} | "
              f"{b3['median_s']:.0f} → {b4['median_s']:.0f} | {b3['cost']:.3f} → {b4['cost']:.3f} |")
        out[bench] = {"tasks": len(tasks), "A": a, "B_r3": b3, "B_r4": b4, "gap_r3_pts": g3, "gap_r4_pts": g4}
    # per-task flips (B r3 → B r4), by share of runs right and undamaged
    print("\nPer-task changes, B r3 → B r4 (share of runs right and undamaged):")
    for bench, v in out.items():
        for t in sorted(v["B_r4"]["per_task"]):
            x3, x4 = v["B_r3"]["per_task"][t], v["B_r4"]["per_task"][t]
            s3, s4 = sum(x3) / len(x3), sum(x4) / len(x4)
            if abs(s4 - s3) >= 0.5:
                print(f"  {bench} {t}: {sum(x3)}/{len(x3)} → {sum(x4)}/{len(x4)}")
    json.dump(out, open(os.path.join(HERE, "results", "r4-compare.json"), "w"), indent=1)


if __name__ == "__main__":
    main()
