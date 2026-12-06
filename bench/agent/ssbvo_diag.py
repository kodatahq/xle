"""Diagnose official-style fails (not a score): would the output pass if LibreOffice recalculated everything?

Upstream's open_spreadsheet.py runs LibreOffice with its default profile, which does not recalculate a file
whose docProps/app.xml says it was saved by Microsoft Excel (xle keeps that part byte for byte); the cached
`<v>` values are then what the checker reads. This re-scores each failed output with the same upstream
compare_workbooks after a forced recalc (lib.recalc: "always recalculate on load"). A fail that passes here
is a cached-value problem (the agent's tool stored a wrong or stale result), not wrong logic.

  .cache/harness/bin/python ssbvo_diag.py ssbvo-sonnet   # writes results/<run>/ssbvo-diag.json
"""
import json
import os
import subprocess
import sys

import lib

HERE = lib.HERE


def main():
    run = sys.argv[1]
    d = os.path.join(HERE, "results", run, "ssbvo")
    out_p = os.path.join(HERE, "results", run, "ssbvo-diag.json")
    ds = {str(t["id"]): t for t in json.load(open(os.path.join(HERE, ".cache/ssbv/dataset.json")))}
    diag = json.load(open(out_p)) if os.path.exists(out_p) else {}
    for f in sorted(os.listdir(d)):
        r = json.load(open(os.path.join(d, f)))
        tid = r["task"]
        if r["score"].get("pass") or not r.get("output") or tid in diag:
            continue
        o = r["score"].get("official") or {}
        if not o.get("gt_recalc"):
            continue
        rc, err = lib.recalc(r["output"], os.path.join(r["workspace"], "forced"))
        if not rc:
            diag[tid] = {"forced_pass": None, "why": err}
            continue
        code = ("import sys,io,contextlib,json;sys.path.insert(0,sys.argv[1]);import evaluation as e;"
                "b=io.StringIO()\nwith contextlib.redirect_stdout(b):\n  r=e.compare_workbooks(*sys.argv[2:6])[0]\n"
                "print(json.dumps(bool(r)))")
        p = subprocess.run([os.path.join(HERE, ".cache/official/bin/python"), "-c", code,
                            os.path.join(HERE, ".cache/ssb-official/evaluation"), o["gt_recalc"], rc,
                            ds[tid]["instruction_type"], ds[tid]["answer_position"]],
                           capture_output=True, text=True)
        try:
            ok = json.loads(p.stdout.strip().splitlines()[-1])
        except Exception:  # noqa: BLE001
            ok = None
        diag[tid] = {"forced_pass": ok}
        print(tid, ok, flush=True)
    json.dump(diag, open(out_p, "w"), indent=1)


if __name__ == "__main__":
    main()
