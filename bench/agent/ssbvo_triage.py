"""Automatic first-pass triage of official-style fails (feeds the manual analysis in docs/ssb-v1-official.md).

  .cache/official/bin/python ssbvo_triage.py ssbvo-sonnet   -> results/<run>/ssbvo-triage.json

Per failed task: is it unpassable under the upstream checker (golden vs itself fails), does it pass after a
forced recalc (ssbvo_diag.py), and does it pass against the golden file as shipped (not recalculated by
LibreOffice; upstream's recalc step turns some Excel-365 results in the golden into #VALUE!/#NAME?).
"""
import contextlib
import io
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".cache/ssb-official/evaluation"))
import evaluation  # noqa: E402

run = sys.argv[1]
ds = {str(t["id"]): t for t in json.load(open(os.path.join(HERE, ".cache/ssbv/dataset.json")))}
gg = {r["id"]: r["pass_"] for r in json.load(open(os.path.join(HERE, ".cache/ssbo-sanity-gg.out.json")))}
diag_p = os.path.join(HERE, "results", run, "ssbvo-diag.json")
diag = json.load(open(diag_p)) if os.path.exists(diag_p) else {}
out = {}
d = os.path.join(HERE, "results", run, "ssbvo")
for f in sorted(os.listdir(d)):
    r = json.load(open(os.path.join(d, f)))
    t = r["task"]
    if r["score"].get("pass"):
        continue
    o = r["score"].get("official") or {}
    raw = None
    if o.get("proc_recalc"):
        golden = [x for x in os.listdir(os.path.join(HERE, ".cache/ssbv/spreadsheet", t)) if "golden" in x][0]
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                raw = bool(evaluation.compare_workbooks(os.path.join(HERE, ".cache/ssbv/spreadsheet", t, golden),
                                                        o["proc_recalc"], ds[t]["instruction_type"], ds[t]["answer_position"])[0])
        except Exception:  # noqa: BLE001
            raw = False
    out[t] = {"checker_unpassable": not gg.get(t, True), "forced_recalc_pass": (diag.get(t) or {}).get("forced_pass"),
              "pass_vs_unrecalculated_golden": raw, "no_output": not r.get("output"), "why": r["score"].get("why", "")[:200],
              "agent_said": (r["agent"].get("result") or "")[:1500], "turns": r["agent"].get("turns"),
              "wall_s": r["agent"].get("wall_s"), "rc": r["agent"].get("rc")}
json.dump(out, open(os.path.join(HERE, "results", run, "ssbvo-triage.json"), "w"), indent=1)
for t, v in out.items():
    print(f"{t:>8} unpass={v['checker_unpassable']!s:5} forced={v['forced_recalc_pass']!s:5} rawgold={v['pass_vs_unrecalculated_golden']!s:5} {v['why'][:70]}")
