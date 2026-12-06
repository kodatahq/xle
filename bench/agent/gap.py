"""The tool gap: same model, arm B (xle + skill) minus arm A (Python/openpyxl), per bench and model.

  python3 gap.py r3-sonnet-rep1 r3-haiku-rep1 r1-rep1 ...   (runs may mix models; each record names its model)

Metrics per (bench, model, arm), on the tasks both arms ran in the given runs:
  right      the benchmark's own checker passed
  right+ok   right AND the file is undamaged (our integrity check; read-only tasks count as right) - the headline
  live       right, and still right after the inputs are perturbed and the file recalculated (formula variant;
             only where `perturb` was scored)
  partial    SSB2 mean share of answer cells right (modification accuracy)
"""
import collections
import glob
import json
import os
import statistics
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def right_ok(r):
    i = r["score"].get("integrity")
    return bool(r["score"].get("pass")) and (i is None or bool(i.get("clean")))


def live(r):
    p = r["score"].get("perturb")
    if not p or not p.get("applicable"):
        return None
    return bool(r["score"].get("pass_static", r["score"].get("pass"))) and bool(p.get("pass"))


def main():
    rows = []
    for run in sys.argv[1:]:
        for f in glob.glob(os.path.join(HERE, "results", run, "*", "*.json")):
            if not f.endswith("summary.json"):
                r = json.load(open(f))
                r["_run"] = run
                rows.append(r)
    by = collections.defaultdict(list)
    for r in rows:
        by[(r["bench"], r.get("model") or "sonnet", r["arm"])].append(r)
    print("| Bench | Model | Tasks×runs | Right A → B | **Right and undamaged A → B (gap)** | Live formulas A → B | SSB2 partial A → B | median s A → B |")
    print("|---|---|---:|---|---|---|---|---|")
    out = {}
    for bench, model in sorted({(b, m) for b, m, _ in by}):
        a = {(r["task"], r["_run"]): r for r in by.get((bench, model, "A"), [])}
        b = {(r["task"], r["_run"]): r for r in by.get((bench, model, "B"), [])}
        # pair on task (any run): use every run of each arm, but only tasks both arms have
        tasks = {t for t, _ in a} & {t for t, _ in b}
        if not tasks:
            continue
        A = [r for (t, _), r in a.items() if t in tasks]
        B = [r for (t, _), r in b.items() if t in tasks]
        def pct(rs, fn):
            v = [fn(r) for r in rs]
            v = [x for x in v if x is not None]
            return (sum(v) / len(v)) if v else None
        def fmt(x):
            return "-" if x is None else f"{x:.0%}"
        m = {}
        for name, fn in [("right", lambda r: bool(r["score"].get("pass"))), ("right_ok", right_ok), ("live", live),
                         ("partial", lambda r: (r["score"].get("ssb2") or {}).get("modification_accuracy"))]:
            m[name] = (pct(A, fn), pct(B, fn))
        wall = (statistics.median([r["agent"].get("wall_s") or 0 for r in A]), statistics.median([r["agent"].get("wall_s") or 0 for r in B]))
        ga, gb = m["right_ok"]
        gap = "" if ga is None or gb is None else f" (**{(gb - ga) * 100:+.0f} pts**)"
        print(f"| {bench} | {model} | {len(tasks)}×{len(A)//max(1,len(tasks))}/{len(B)//max(1,len(tasks))} | {fmt(m['right'][0])} → {fmt(m['right'][1])} | "
              f"{fmt(ga)} → {fmt(gb)}{gap} | {fmt(m['live'][0])} → {fmt(m['live'][1])} | {fmt(m['partial'][0])} → {fmt(m['partial'][1])} | "
              f"{wall[0]:.0f} → {wall[1]:.0f} |")
        out[f"{bench}/{model}"] = {k: v for k, v in m.items()} | {"tasks": len(tasks), "n_a": len(A), "n_b": len(B)}
    json.dump(out, open(os.path.join(HERE, "results", "gap.json"), "w"), indent=1)


if __name__ == "__main__":
    main()
