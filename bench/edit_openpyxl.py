"""openpyxl adapter: same contract as edit.mjs."""
import json
import resource
import sys
import time

import openpyxl

inp, out, sheet, cell, value = sys.argv[1:6]
t0 = time.perf_counter()
try:
    wb = openpyxl.load_workbook(inp, keep_vba=inp.lower().endswith(".xlsm"), keep_links=True, rich_text=True)
    wb[sheet][cell] = value
    wb.save(out)
    ok, err = True, None
except Exception as e:  # noqa: BLE001
    ok, err = False, f"{type(e).__name__}: {e}"[:300]
ms = (time.perf_counter() - t0) * 1000
rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
rss_mb = rss / (1024 * 1024) if sys.platform == "darwin" else rss / 1024
print(json.dumps({"ok": ok, "ms": ms, "maxRssMB": rss_mb, "error": err}))
