"""Independent check of `xle rename-sheet` on the corpus: rename the sheet that
other parts reference most, recalculate both files in LibreOffice ("always
recalculate on load") and compare every formula result. A reference left
pointing at the old name would turn into #REF! or a different value.

    bench/agent/.cache/harness/bin/python bench/rename_check.py target/release/xle /tmp/scratch
"""

import json, os, subprocess, sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "agent"))
import lib  # noqa: E402
import openpyxl  # noqa: E402

X, S = sys.argv[1], sys.argv[2]
d = "corpus/.cache"
files = sorted(f for f in os.listdir(d) if f.endswith((".xlsx", ".xlsm")))
NEW = "Renamed it's"
tot = {"same": 0, "differs": 0, "refused": 0, "skipped": 0}


def values(path):
    wb = openpyxl.load_workbook(path, data_only=True, read_only=True)
    out = {}
    for ws in wb.worksheets:
        for row in ws.iter_rows():
            for c in row:
                if c.value is not None:
                    out[(ws.title, c.coordinate)] = c.value
    return out


def formulas(path):
    try:
        wb = openpyxl.load_workbook(path, read_only=True)
    except Exception:  # openpyxl cannot read some originals; LibreOffice's copy then
        return {}
    out = {}
    for ws in wb.worksheets:
        for row in ws.iter_rows():
            for c in row:
                if isinstance(c.value, str) and c.value.startswith("="):
                    out[(ws.title, c.coordinate)] = c.value
    return out


for n in files:
    f = os.path.join(d, n)
    if os.path.getsize(f) > 8_000_000:
        tot["skipped"] += 1
        print(n, "skipped (size)")
        continue
    sm = json.loads(subprocess.run([X, "summary", f, "--json"], capture_output=True, text=True).stdout)
    best, best_n = None, -1
    for s in sm["sheets"]:
        if s.get("kind", "worksheet") != "worksheet":
            continue
        p = subprocess.run([X, "rename-sheet", f, "--dry-run", s["name"], NEW, "--json"], capture_output=True, text=True)
        if p.returncode == 0:
            k = json.loads(p.stdout).get("references_updated", 0)
            if k > best_n:
                best, best_n = s["name"], k
    if best is None:
        tot["refused"] += 1
        print(n, "refused on every sheet")
        continue
    out = os.path.join(S, "renamed.xlsx" if n.endswith(".xlsx") else "renamed.xlsm")
    subprocess.run([X, "rename-sheet", f, "-o", out, best, NEW], check=True, capture_output=True)
    ra, ea = lib.recalc(f, os.path.join(S, "a"))
    rb, eb = lib.recalc(out, os.path.join(S, "b"))
    if not ra or not rb:
        print(n, "LibreOffice failed:", ea or eb)
        tot["differs" if ra and not rb else "skipped"] += 1
        continue
    va, vb = values(ra), values(rb)
    fa = formulas(f) or formulas(ra)
    mp = lambda k: (NEW if k[0] == best else k[0], k[1])  # noqa: E731
    diffs = []
    for k, v in va.items():
        w = vb.get(mp(k))
        if w != v and not (isinstance(v, float) and isinstance(w, float) and abs(v - w) < 1e-9 * max(1, abs(v))):
            fx = fa.get(k, "")
            if any(t in fx.upper() for t in ("INDIRECT", "CELL(", "NOW(", "TODAY(", "RAND")):
                continue  # text references and volatile functions
            diffs.append((k, v, w, fx[:60]))
    tot["same" if not diffs else "differs"] += 1
    print(n, f"[{best}] {best_n} refs:", "same values" if not diffs else f"{len(diffs)} differ, e.g. {diffs[:3]}", flush=True)
print(tot)
