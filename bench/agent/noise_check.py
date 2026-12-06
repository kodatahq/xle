"""New-rule noise and recall (no agent): `xle audit` rules empty-reference / sign-convention / label-sign on
golden files (every finding is noise) and on saved round-3 outputs (findings on passing vs failing outputs).

  .cache/harness/bin/python noise_check.py [XLE] [--runs r3-sonnet-rep1,...]
"""
import argparse, collections, glob, json, os, subprocess, sys
import lib, ssb2

NEW = ("empty-reference", "sign-convention", "label-sign")


def audit(xle, path, since=None):
    cmd = [xle, "audit", path, "--json", "--max-cells", "500"] + (["--since", since] if since else [])
    p = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    try:
        v = json.loads(p.stdout)
    except Exception:
        return {}
    return {k: n for k, n in v.get("by_rule", {}).items() if k in NEW}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("xle", nargs="?", default=os.path.join(lib.REPO, "target/release/xle"))
    ap.add_argument("--runs", default="")
    a = ap.parse_args()
    sp = json.load(open(os.path.join(lib.HERE, "splits.json")))
    tot = collections.Counter()
    for tid in sp["tickmark"]["dev"]:
        r = audit(a.xle, os.path.join(lib.HERE, ".cache/tickmark/data/cases", tid, "golden.xlsx"))
        tot.update(r)
        if r:
            print("golden tickmark", tid, r)
    tasks = ssb2.load_tasks()
    for key in sp["ssb2"]["dev"]:
        t = tasks[key]
        r = audit(a.xle, ssb2.recalced(ssb2.golden_path(t)))
        tot.update(r)
        if r:
            print("golden ssb2", key, r)
    print("GOLDEN noise (cells):", dict(tot))
    if not a.runs:
        return
    flag = collections.Counter()
    for run in a.runs.split(","):
        for f in sorted(glob.glob(os.path.join(lib.HERE, "results", run, "*", "*.json"))):
            rec = json.load(open(f))
            if rec["bench"] not in ("tickmark", "ssb2") or not rec.get("output") or not os.path.exists(rec["output"]):
                continue
            if rec["bench"] == "tickmark":
                src = os.path.join(lib.HERE, ".cache/tickmark/data/cases", rec["task"], "input.xlsx")
            else:
                src = ssb2.input_path(tasks[rec["task"]])
            r = audit(a.xle, rec["output"], since=src)
            ok = "pass" if rec["score"].get("pass") else "fail"
            flag[(rec["bench"], ok, bool(r))] += 1
            if r:
                print(f"{run} {rec['bench']} {rec['task']} {rec['arm']} {ok} {r}")
    for k, v in sorted(flag.items()):
        print("outputs", k, v)


if __name__ == "__main__":
    main()
