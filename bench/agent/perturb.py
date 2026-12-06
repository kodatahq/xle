"""Input-perturbation grading (Tickmark-style), for SpreadsheetBench Verified and SpreadsheetBench 2.

An answer is "live" when it still matches the golden answer after the inputs change. That holds for
formulas that reference the inputs, and fails for typed-in results.

1. Inputs: numeric constant cells that the golden answer formulas read (transitively, via `xle trace`
   on the golden file), outside the answer ranges. Years (whole numbers 1900-2100), zeros and dates
   are left alone (they are usually keys or labels).
2. Both the golden file and the output get the same change (every input ×1.1, written with `xle set`,
   losslessly), are recalculated by LibreOffice, and the answer cells are compared with the benchmark's
   own value rule.
3. Only answer cells whose golden value moved count (`sensitive`). A task where no golden answer moves
   is `applicable: False` (static answers: nothing to test).
"""
import json
import os
import shutil
import subprocess

import openpyxl

import lib

XLE = os.path.join(lib.REPO, "target/release/xle")


def _xle(*args, timeout=600):
    p = subprocess.run([XLE, *args], capture_output=True, text=True, timeout=timeout)
    if p.returncode != 0:
        raise RuntimeError(p.stderr.strip()[:300])
    return p.stdout


def q(sheet):
    return "'" + sheet.replace("'", "''") + "'"


def cells_of(ranges):
    return {(sh, rc) for sh, rng in ranges for rc in lib.expand(rng if ":" in rng else f"{rng}:{rng}")}


def inputs_of(golden, ranges, limit=300, targets=None):
    """Numeric constant precedents of the golden answer cells: {(sheet, (row, col)): value}.
    targets: the cells under test (never perturbed); default every answer cell."""
    wb = openpyxl.load_workbook(golden)  # formulas
    answer = targets if targets is not None else cells_of(ranges)
    reads = set()
    for sh, rng in ranges:
        try:
            v = json.loads(_xle("trace", golden, f"{q(sh)}!{rng}", "--depth", "25", "--json"))
        except Exception:  # noqa: BLE001
            continue
        for lvl in v.get("levels", []):
            for it in lvl.get("items", []):
                if "reads" in it:
                    reads.add(it["reads"])
    out = {}
    for ref in sorted(reads):
        sh, rng = ref.rsplit("!", 1)
        sh = sh.strip("'").replace("''", "'")
        if sh not in wb.sheetnames:
            continue
        ws = wb[sh]
        cells = lib.expand(rng if ":" in rng else f"{rng}:{rng}")
        if len(cells) > 20000:
            continue
        for rc in sorted(cells):
            if (sh, rc) in answer or (sh, rc) in out:
                continue
            c = ws.cell(*rc)
            v = c.value
            if isinstance(v, bool) or not isinstance(v, (int, float)) or c.is_date:
                continue
            if v == 0 or (float(v).is_integer() and 1900 <= v <= 2100):
                continue
            out[(sh, rc)] = v
            if len(out) >= limit:
                return out
    return out


def _apply(src, dst, edits, retries=30):
    """Write the edits with xle; a cell xle refuses (inside an array formula, …) is dropped and the
    rest retried. Returns the edits actually written."""
    import re
    edits = list(edits)
    for _ in range(retries):
        p = dst + ".edits.json"
        json.dump(edits, open(p, "w"))
        try:
            _xle("set", src, "-o", dst, "--edits", f"@{p}", "--no-audit", "--no-recalc")
            return edits
        except RuntimeError as e:
            m = re.match(r"xle: (.+?) \(", str(e))
            bad = m.group(1) if m else None
            keep = [x for x in edits if x["cell"] != bad]
            if not bad or len(keep) == len(edits):
                raise
            edits = keep
    raise RuntimeError("too many refused input cells")


def score(golden, output, ranges, same, workdir, golden_cache=None, targets=None):
    """ranges: [(sheet, A1 range)]; same(golden_value, output_value) -> bool (the benchmark's rule).
    targets: {(sheet, (row, col))} cells to test (default: every answer cell). For SpreadsheetBench 2 the
    answer ranges cover whole models, so only the cells the task fills are tested and the rest may be inputs.
    Returns {applicable, pass, inputs, sensitive, mismatches}."""
    os.makedirs(workdir, exist_ok=True)
    ins = inputs_of(golden, ranges, targets=targets)
    if not ins:
        return {"applicable": False, "why": "no numeric inputs feed the golden answer"}
    edits = [{"cell": f"{q(sh)}!{openpyxl.utils.get_column_letter(c)}{r}", "value": round(v * 1.1, 10)}
             for (sh, (r, c)), v in ins.items()]
    # golden: perturbed + recalculated (cached per task when golden_cache is given)
    gdir = golden_cache or os.path.join(workdir, "golden")
    gp = os.path.join(gdir, "golden_p.xlsx")
    g0 = os.path.join(gdir, "golden_0.xlsx")
    ep = os.path.join(gdir, "edits.json")
    if not os.path.exists(os.path.join(gdir, "golden_p_rc", "golden_p.xlsx")):
        os.makedirs(gdir, exist_ok=True)
        edits = _apply(golden, gp, edits)
        json.dump(edits, open(ep, "w"))
        lib.recalc(gp, os.path.join(gdir, "golden_p_rc"))
        shutil.copy(golden, g0)
        lib.recalc(g0, os.path.join(gdir, "golden_0_rc"))
    gprc = os.path.join(gdir, "golden_p_rc", "golden_p.xlsx")
    g0rc = os.path.join(gdir, "golden_0_rc", "golden_0.xlsx")
    if os.path.exists(ep):
        edits = json.load(open(ep))
    op = os.path.join(workdir, "output_p.xlsx")
    try:
        _apply(output, op, edits)
    except Exception as e:  # noqa: BLE001
        return {"applicable": True, "pass": False, "why": f"could not perturb the output: {e}"[:300]}
    oprc, err = lib.recalc(op, os.path.join(workdir, "output_p_rc"))
    if not oprc or not os.path.exists(gprc) or not os.path.exists(g0rc):
        return {"applicable": True, "pass": False, "why": f"recalc failed: {err}"}
    wg0 = openpyxl.load_workbook(g0rc, data_only=True)
    wgp = openpyxl.load_workbook(gprc, data_only=True)
    wop = openpyxl.load_workbook(oprc, data_only=True)
    sensitive, bad = 0, []
    for sh, rng in ranges:
        if sh not in wgp.sheetnames:
            continue
        if sh not in wop.sheetnames:
            return {"applicable": True, "pass": False, "why": f"sheet {sh} missing"}
        for rc in sorted(lib.expand(rng if ":" in rng else f"{rng}:{rng}")):
            if targets is not None and (sh, rc) not in targets:
                continue
            g0v, gpv = wg0[sh].cell(*rc).value, wgp[sh].cell(*rc).value
            if same(g0v, gpv):
                continue  # golden answer did not move: nothing to test here
            sensitive += 1
            ov = wop[sh].cell(*rc).value
            if not same(gpv, ov):
                if len(bad) < 5:
                    bad.append(f"{sh}!{openpyxl.utils.get_column_letter(rc[1])}{rc[0]}: expected {gpv!r}, got {ov!r}")
    if sensitive == 0:
        return {"applicable": False, "why": "no golden answer cell moves when the inputs change", "inputs": len(ins)}
    return {"applicable": True, "pass": not bad, "inputs": len(ins), "sensitive": sensitive, "mismatches": bad}
