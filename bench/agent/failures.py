"""Classify the wrong answer cells of saved SSB2 / Tickmark outputs (dev only, no agent calls).

  python3 failures.py r3-sonnet-rep1 r3-sonnet-rep2 r3-haiku-rep1 ... [--bench ssb2|tickmark] [--json out.json]

For every task that failed, each wrong answer cell is compared with the golden cell and put in one class:

  blank        the output cell is empty
  hardcoded    golden has a formula, the output a typed number
  sign         output value = -golden value
  scale        output / golden is a power of 10, 12, 4, 365 or 100 (unit or period factor)
  period       output formula = golden formula with every reference moved by the same column/row offset
  same-formula output formula = golden formula; the value differs because an input cell differs (cascade)
  refs         same functions and operators as golden, different references
  logic        anything else

Debugging tasks are classed by bug type (the input file name) and by whether the agent touched the bug cell.
"""
import argparse
import collections
import json
import math
import os
import re
import sys

import openpyxl
from openpyxl.utils import get_column_letter, column_index_from_string

import lib

HERE = lib.HERE
REF = re.compile(r"(\$?)([A-Z]{1,3})(\$?)(\d+)")


def norm_f(f):
    if not isinstance(f, str) or not f.startswith("="):
        return None
    return f.replace("_xlfn.", "").replace(" ", "").upper()


def shift_refs(f, dc, dr):
    def sub(m):
        c = column_index_from_string(m.group(2)) + (0 if m.group(1) else dc)
        r = int(m.group(4)) + (0 if m.group(3) else dr)
        if c < 1 or r < 1:
            return m.group(0)
        return f"{m.group(1)}{get_column_letter(c)}{m.group(3)}{r}"
    return REF.sub(sub, f)


def skeleton(f):
    return REF.sub("R", f)


def num(v):
    if isinstance(v, bool):
        return None
    if isinstance(v, (int, float)):
        return float(v)
    return None


def classify(gf, gv, of, ov):
    gfn, ofn = norm_f(gf), norm_f(of)
    if ov in (None, "") and of in (None, ""):
        return "blank"
    g, o = num(gv), num(ov)
    if gfn and not ofn and o is not None:
        return "hardcoded"
    if g is not None and o is not None and g != 0 and abs(o + g) <= 0.01 * abs(g):
        return "sign"
    if g is not None and o is not None and g != 0 and o != 0:
        r = abs(o / g)
        for base in (10, 12, 4, 365, 100, 1000, 1e6):
            for k in (1, -1):
                if abs(r - base ** k) <= 0.01 * base ** k:
                    return "scale"
    if gfn and ofn:
        if gfn == ofn:
            return "same-formula"
        for dc in range(-6, 7):
            for dr in range(-6, 7):
                if (dc or dr) and shift_refs(gfn, dc, dr) == ofn:
                    return "period"
        if skeleton(gfn) == skeleton(ofn):
            return "refs"
    return "logic"


def wb_pair(path):
    return openpyxl.load_workbook(path, data_only=False), openpyxl.load_workbook(path, data_only=True)


def recalced_output(rec):
    ws = rec["workspace"]
    out = rec.get("output")
    if not out:
        return None
    p = os.path.join(ws, "recalc", os.path.splitext(os.path.basename(out))[0] + ".xlsx")
    return p if os.path.exists(p) else (out if os.path.exists(out) else None)


def sheet(wb, name):
    for s in wb.sheetnames:
        if s.lower() == name.lower():
            return wb[s]
    return None


def diff_cells(golden, output, cells, raw_output=None):
    """cells: [(sheet, (r, c))]. Returns [(ref, class, golden formula, golden value, out formula, out value)]."""
    gf, gv = wb_pair(golden)
    of_, ov_ = wb_pair(output)
    if raw_output:  # formulas from the agent's own file (LibreOffice rewrites some)
        of_ = openpyxl.load_workbook(raw_output, data_only=False)
    out = []
    for sh, (r, c) in cells:
        a, b, x, y = sheet(gf, sh), sheet(gv, sh), sheet(of_, sh), sheet(ov_, sh)
        if None in (a, b):
            continue
        g_f, g_v = a.cell(r, c).value, b.cell(r, c).value
        o_f = x.cell(r, c).value if x is not None else None
        o_v = y.cell(r, c).value if y is not None else None
        if _match(g_v, o_v):
            continue
        out.append((f"{sh}!{get_column_letter(c)}{r}", classify(g_f, g_v, o_f, o_v), g_f, g_v, o_f, o_v))
    return out


def _match(g, o):
    import ssb2
    return ssb2.same_value(g, o)


def tickmark_cells(tid):
    case = json.load(open(os.path.join(HERE, ".cache/tickmark/data/cases", tid, "case.json")))
    cells = []
    for ref in case["target_cells"]:
        sh, rng = ref.rsplit("!", 1)
        cells += [(sh.strip("'"), rc) for rc in sorted(lib.expand(rng if ":" in rng else f"{rng}:{rng}"))]
    return cells, os.path.join(HERE, ".cache/tickmark/data/cases", tid, "golden.xlsx")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("runs", nargs="+")
    ap.add_argument("--bench", default="ssb2,tickmark")
    ap.add_argument("--json")
    ap.add_argument("--show", type=int, default=3, help="example cells per task and class")
    args = ap.parse_args()
    import ssb2
    tasks = ssb2.load_tasks()
    totals = collections.Counter()
    per_arm = collections.defaultdict(collections.Counter)
    per_task = {}
    for run in args.runs:
        for bench in args.bench.split(","):
            d = os.path.join(HERE, "results", run, bench)
            if not os.path.isdir(d):
                continue
            for fn in sorted(os.listdir(d)):
                rec = json.load(open(os.path.join(d, fn)))
                if rec["score"].get("pass"):
                    continue
                tid, arm = rec["task"], rec["arm"]
                out = recalced_output(rec)
                key = f"{bench}:{tid}"
                if out is None:
                    per_arm[arm]["no-output"] += 1
                    continue
                if bench == "ssb2":
                    t = tasks[tid]
                    if t["category"] == "Debugging":
                        per_task.setdefault(key, []).append((run, arm, "debugging:" + ssb2.bug_type(t), []))
                        per_arm[arm]["debugging"] += 1
                        continue
                    cells = sorted(ssb2.modification_cells(t))
                    golden = ssb2.recalced(ssb2.golden_path(t))
                else:
                    cells, golden = tickmark_cells(tid)
                    g_re = os.path.join(HERE, ".cache/tickmark-golden-recalc", tid)
                    if not os.path.exists(os.path.join(g_re, "golden.xlsx")):
                        lib.recalc(golden, g_re)
                    golden = os.path.join(g_re, "golden.xlsx") if os.path.exists(os.path.join(g_re, "golden.xlsx")) else golden
                try:
                    rows = diff_cells(golden, out, cells, raw_output=rec.get("output"))
                except Exception as e:  # noqa: BLE001
                    print(f"  {key} {run} {arm}: {e}", file=sys.stderr)
                    continue
                cls = collections.Counter(r[1] for r in rows)
                for k, v in cls.items():
                    totals[k] += v
                # one vote per failed run: the dominant class
                dom = cls.most_common(1)[0][0] if cls else "regression-only"
                per_arm[arm][dom] += 1
                per_task.setdefault(key, []).append((run, arm, dom, rows))
    for key, runs in sorted(per_task.items()):
        print(f"\n## {key}")
        for run, arm, dom, rows in runs:
            cls = collections.Counter(r[1] for r in rows)
            print(f"  {run:16} {arm}  {dom:16} {dict(cls)}")
        seen = set()
        for run, arm, dom, rows in runs:
            for r in rows:
                if (r[0], r[1]) in seen or len([s for s in seen if s[1] == r[1]]) >= args.show:
                    continue
                seen.add((r[0], r[1]))
                print(f"     {r[1]:12} {r[0]:22} golden {str(r[2])[:60]!s:60} = {str(r[3])[:14]:14} | {arm}: {str(r[4])[:60]} = {str(r[5])[:14]}")
    print("\n## dominant class per failed run, by arm")
    for arm, c in sorted(per_arm.items()):
        print(f"  {arm}: {dict(c.most_common())}")
    print(f"## wrong cells by class: {dict(totals.most_common())}")
    if args.json:
        json.dump({"per_arm": per_arm, "cells": totals,
                   "tasks": {k: [(r, a, d, [list(map(str, x)) for x in rows]) for r, a, d, rows in v] for k, v in per_task.items()}},
                  open(args.json, "w"), indent=1, default=str)


if __name__ == "__main__":
    main()
