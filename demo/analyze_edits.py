"""Compare an original workbook with an edited copy, for several edits at once.

Reuses bench/analyze.py (same feature counts, cell/style/formula comparison and
integrity checks as the benchmark); only the "which cells were edited" part differs.

Usage: python -I analyze_edits.py <original> <edited> <edits.json>
edits.json: [{"sheet": "Sheet1", "cell": "B2", "kind": "n"|"s"|"f", "value": ...}, ...]
Prints one JSON object (same shape as analyze.py, plus "edits": [{..., "ok": bool}]).
"""

import json
import os
import re
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "bench"))
import analyze as A  # noqa: E402


def key_of(cell):
    m = re.match(r"([A-Za-z]+)(\d+)$", cell)
    return (int(m.group(2)), A.col_num(m.group(1).upper()))


def main():
    orig_path, out_path, edits_path = sys.argv[1:4]
    with open(edits_path, encoding="utf-8") as fh:
        edits = json.load(fh)
    o = A.Pkg(orig_path)
    try:
        n = A.Pkg(out_path)
    except Exception as e:  # noqa: BLE001
        print(json.dumps({"validZip": False, "error": str(e)[:200]}))
        return
    osheets, nsheets = A.sheets(o), A.sheets(n)
    res = {"validZip": True}
    op_l = {p.lower(): p for p in o.parts()}
    np_l = {p.lower() for p in n.parts()}
    res["partsOrig"] = len(op_l)
    res["partsOut"] = len(np_l)
    res["lostParts"] = sorted(p for l, p in op_l.items() if l not in np_l and not l.endswith("calcchain.xml"))
    res["identicalParts"] = sum(1 for l, p in op_l.items() if l in np_l and o.read(p) == n.read(p))
    res["featuresOrig"] = A.features(o, osheets)
    res["featuresOut"] = A.features(n, nsheets)
    res["integrityOrig"] = {k: len(v) for k, v in A.integrity(o).items()}
    res["integrity"] = {k: len(v) for k, v in A.integrity(n).items()}

    skip = {}
    for e in edits:
        skip.setdefault(e["sheet"], set()).add(key_of(e["cell"]))

    osst, nsst = A.shared_strings(o), A.shared_strings(n)
    ost, nst = A.style_table(o), A.style_table(n)
    npart = {name: part for name, part, kind in nsheets if kind == "worksheet"}
    totals = {"cells": 0, "valueLost": 0, "valueChanged": 0, "precisionLoss": 0, "formulaLost": 0, "styled": 0, "styleChanged": 0, "sheetsMissing": 0}
    for name, part, kind in osheets:
        if kind != "worksheet" or not part:
            continue
        odata = o.read(part)
        if odata is None:
            continue
        ndata = n.read(npart[name]) if name in npart else None
        if ndata is None:
            totals["sheetsMissing"] += 1
            ndata = b""
        r = A.compare_sheet(odata, ndata, osst, nsst, ost, nst, skip.get(name, set()))
        for k, v in r.items():
            totals[k] += v
    res["cells"] = totals

    # Did each edit land? Read the edited cells back from the output.
    found = {}
    for sheet, keys in skip.items():
        data = n.read(npart[sheet]) if sheet in npart else None
        if not data:
            continue
        for key, val, has_f, _s in A.iter_cells(data, nsst):
            if key in keys:
                found[(sheet, key)] = (val, has_f)
    out_edits = []
    for e in edits:
        val, has_f = found.get((e["sheet"], key_of(e["cell"])), (None, False))
        if e["kind"] == "f":
            ok = has_f
        elif e["kind"] == "n":
            ok = val is not None and val[0] == "n" and abs(val[1] - float(e["value"])) < 1e-9
        else:
            ok = val == ("s", e["value"])
        out_edits.append({**e, "ok": bool(ok)})
    res["edits"] = out_edits
    print(json.dumps(res))


if __name__ == "__main__":
    main()
