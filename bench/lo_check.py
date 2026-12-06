"""Open a workbook in LibreOffice (headless), export one sheet to CSV and check
that the edited cell shows the expected value.

Usage: python -I lo_check.py <file> <sheet-number-1-based> <expected> <workdir>
Prints JSON: { opens, editVisible, error }
"""
import csv
import json
import os
import shutil
import subprocess
import sys

SOFFICE = shutil.which("soffice") or "/Applications/LibreOffice.app/Contents/MacOS/soffice"


def main():
    path, sheet_no, expected, work = sys.argv[1:5]
    os.makedirs(work, exist_ok=True)
    profile = os.path.join(work, "profile")
    outdir = os.path.join(work, "csv")
    shutil.rmtree(outdir, ignore_errors=True)
    os.makedirs(outdir)
    # CSV filter: comma, double quote, UTF-8, start row 1, ..., sheet number (LibreOffice >= 7.2).
    flt = f"csv:Text - txt - csv (StarCalc):44,34,76,1,,0,false,true,false,false,false,{int(sheet_no)}"
    cmd = [SOFFICE, f"-env:UserInstallation=file://{profile}", "--headless", "--norestore", "--convert-to", flt, "--outdir", outdir, path]
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=int(os.environ.get("LO_TIMEOUT", "600")))
    except subprocess.TimeoutExpired:
        print(json.dumps({"opens": False, "editVisible": False, "error": "timeout"}))
        return
    files = [f for f in os.listdir(outdir) if f.endswith(".csv")]
    if p.returncode != 0 or not files:
        print(json.dumps({"opens": False, "editVisible": False, "error": (p.stderr or p.stdout)[-300:]}))
        return
    with open(os.path.join(outdir, files[0]), newline="", encoding="utf-8", errors="replace") as fh:
        first = next(csv.reader(fh), [])
    print(json.dumps({"opens": True, "editVisible": bool(first) and first[0] == expected, "a1": first[0] if first else None}))


if __name__ == "__main__":
    main()
