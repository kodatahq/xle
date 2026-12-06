"""Run every xle write path on every corpus file and check each output is lossless or cleanly refused;
run the read paths (features, read --styles, xml, model, audit, check) and check none fails or touches the file.

    cargo build --release -p xle-agent && python3 bench/corpus_writes.py target/release/xle /tmp/scratch [--lo CMD,CMD]

--lo: also open the outputs of these commands in LibreOffice (headless convert to xlsx) and
fail if LibreOffice cannot read them. Files over 20 MB are skipped for this check.
"""

import json, os, shutil, subprocess, sys, time
X, S = sys.argv[1], sys.argv[2]
LO = set(sys.argv[sys.argv.index("--lo") + 1].split(",")) if "--lo" in sys.argv else set()
SOFFICE = shutil.which("soffice") or "/Applications/LibreOffice.app/Contents/MacOS/soffice"


def lo_opens(path):
    out = os.path.join(S, "lo")
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)
    prof = os.path.join(S, "lo-profile")
    p = subprocess.run([SOFFICE, f"-env:UserInstallation=file://{prof}", "--headless", "--norestore", "--convert-to", "xlsx",
                        "--outdir", out, path], capture_output=True, text=True, timeout=900)
    return any(f.endswith(".xlsx") for f in os.listdir(out)) and p.returncode == 0


d = "corpus/.cache"
files = sorted(f for f in os.listdir(d) if f.endswith((".xlsx", ".xlsm")))
print(len(files), "files")
tot = {"ok": 0, "refused": 0, "fail": 0}
for n in files:
    f = os.path.join(d, n)
    sm = json.loads(subprocess.run([X, "summary", f, "--json"], capture_output=True, text=True).stdout)
    sh = [s["name"] for s in sm["sheets"] if s.get("kind", "worksheet") == "worksheet"][0]
    last = sm["sheets"][-1]["name"]
    q = "'" + sh.replace("'", "''") + "'"
    out = os.path.join(S, "all30.xlsx")
    cmds = {
        "set": ["set", f, "-o", out, f"{q}!ZZ1=xle", f"{q}!ZZ2==1+1"],
        "fill-down": ["fill-down", f, "-o", out, f"{q}!ZZ1:ZZ50", "=ROW()*2"],
        "add-sheet": ["add-sheet", f, "-o", out, "xle new", "A1=1", "B1==A1*2"],
        "insert-rows": ["insert-rows", f, "-o", out, f"{q}!3", "2"],
        "insert-cols": ["insert-cols", f, "-o", out, f"{q}!B"],
        "recalc": ["recalc", f, "-o", out],
        "style": ["style", f, "-o", out, f"{q}!A1:C3", "--bold", "--fill", "yellow", "--format", "0.00%"],
        "set-styled": ["set", f, "-o", out, f"{q}!ZZ2==1+1", "--like", "above", "--color", "red"],
        "rename-sheet": ["rename-sheet", f, "-o", out, sh, "xle renamed"],
        "columns": ["columns", f, "-o", out, f"{q}!B:D", "--width", "17.5"],
        "autofit": ["columns", f, "-o", out, f"{q}!A:C", "--autofit"],
        "freeze": ["freeze", f, "-o", out, f"{q}!B2"],
        "merge": ["merge", f, "-o", out, f"{q}!ZX1:ZZ2", "--center"],
        "delete-sheet": ["delete-sheet", f, "-o", out, last, "--force"],
        "validate": ["validate", f, "-o", out, f"{q}!ZX5:ZX9", "--list", "a,b"],
        "cond-format": ["cond-format", f, "-o", out, f"{q}!ZX5:ZX9", "--when", ">1"],
        "color-scale": ["cond-format", f, "-o", out, f"{q}!ZX5:ZX9", "--color-scale"],
        "chart": ["chart", f, "-o", out, f"{q}!A1:D30", "--type", "line", "--title", "xle"],
        "style-borders": ["style", f, "-o", out, f"{q}!A1:C3", "--border", "thin", "--align", "center", "--size", "12", "--wrap"],
    }
    reads = {
        "features": ["features", f],
        "read-styles": ["read", f, q, "--styles", "--max-cells", "200"],
        "xml-cells": ["xml", f, f"{q}!A1:B2"],
        "model": ["model", f, "--max-rows", "60"],
        "audit": ["audit", f],
        "check": ["check", f],
    }
    res = []
    for k, c in cmds.items():
        t0 = time.time()
        p = subprocess.run([X, *c, "--json"], capture_output=True, text=True, env={**os.environ, "XLE_CALC_TIMEOUT": "60"})
        dt = time.time() - t0
        if p.returncode != 0:
            msg = p.stderr.strip().splitlines()[-1] if p.stderr.strip() else "?"
            kind = "refused" if ("refused" in msg or "evaluator" in msg) else "fail"
            tot[kind] += 1
            res.append(f"{k}:{kind.upper()}({msg[5:90]})")
            continue
        r = json.loads(p.stdout)
        ok = r.get("lossless") is True
        lo = ""
        if ok and k in LO and os.path.getsize(out) < 20_000_000:
            ok = lo_opens(out)
            lo = ",LO" if ok else ",LO-FAIL"
        tot["ok" if ok else "fail"] += 1
        res.append(f"{k}:{'ok' if ok else 'FAIL'}({dt:.1f}s{lo})")
    before = open(f, "rb").read()
    for k, c in reads.items():
        t0 = time.time()
        p = subprocess.run([X, *c, "--json"], capture_output=True, text=True, env={**os.environ, "XLE_CALC_TIMEOUT": "60"})
        dt = time.time() - t0
        ok = p.returncode == 0 and json.loads(p.stdout) is not None
        # check/model/audit evaluate in memory: a refusal to evaluate is fine, a crash is not
        if not ok and k == "check" and "evaluator" in p.stderr:
            tot["refused"] += 1
            res.append(f"{k}:REFUSED({p.stderr.strip()[-60:]})")
            continue
        tot["ok" if ok else "fail"] += 1
        res.append(f"{k}:{'ok' if ok else 'FAIL(' + p.stderr.strip()[-80:] + ')'}" + (f"({dt:.1f}s)" if dt > 1 else ""))
    # read paths never touch the file
    if open(f, "rb").read() != before:
        tot["fail"] += 1
        res.append("READ-CHANGED-FILE")
    print(n, " ".join(res), flush=True)
print(tot)
