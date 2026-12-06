"""Score SpreadsheetBench Verified outputs with the UNMODIFIED upstream checker.

Runs under the `.cache/official` venv (Python 3.12, openpyxl 3.1.3 as upstream's requirements.txt pins).
Upstream code: .cache/ssb-official (github.com/RUCKBReasoning/SpreadsheetBench, pinned in fetch.sh).

For each task:
  1. copy the golden file and the agent's output into a fresh folder,
  2. run upstream `evaluation/open_spreadsheet.py --dir_path <folder>` (LibreOffice backend, unmodified),
     exactly as upstream's README says to do before evaluating,
  3. call upstream `evaluation.compare_workbooks(gt, proc, instruction_type, answer_position)`, imported
     from the unmodified evaluation.py.

Glue that cannot be upstream's (upstream's `evaluation()` loop hard-codes three `{n}_{id}_answer.xlsx` /
`{n}_{id}_input.xlsx` pairs from the 912-task layout, and its proc_path points at the input file): which
files to compare. Verified ships one pair per task (`1_{id}_golden.xlsx`, or `golden.xlsx`, or the misnamed
`1_43930_golden.xlsx` for 42930), so the hard and soft restriction are both the single test case result.
Like upstream's loop, an exception inside compare_workbooks counts as a fail.

  python ssbo_score.py jobs.json out.json
  jobs.json: [{"id", "golden", "output", "instruction_type", "answer_position", "workdir"}]
"""
import contextlib
import io
import json
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
UP = os.path.join(HERE, ".cache/ssb-official/evaluation")
sys.path.insert(0, UP)
import evaluation  # noqa: E402  (upstream, unmodified)


def recalc(folder):
    """Upstream open_spreadsheet.py on the folder (it converts every .xlsx in place). One retry: LibreOffice
    with the default user profile sometimes fails when another soffice holds the profile lock."""
    import fcntl  # one soffice on the default profile at a time, across processes
    lock = open(os.path.join(HERE, ".cache/lo-default-profile.lock"), "w")
    fcntl.flock(lock, fcntl.LOCK_EX)
    for _ in range(2):
        p = subprocess.run([sys.executable, os.path.join(UP, "open_spreadsheet.py"), "--dir_path", folder,
                            "--backend", "libreoffice"], capture_output=True, text=True, timeout=600, cwd=UP)
        if "0 failed" in p.stdout:
            return True, p.stdout[-500:]
    return False, (p.stdout + p.stderr)[-500:]


def diagnose(gt, proc, answer_position):
    """Not part of the score: the first mismatch per range, from upstream's own cell_level_compare (whose
    message compare_workbooks drops), with the same sheet/range parsing as compare_workbooks."""
    import openpyxl
    out = []
    try:
        with contextlib.redirect_stdout(io.StringIO()):
            wg = openpyxl.load_workbook(gt, data_only=True)
            wp = openpyxl.load_workbook(proc, data_only=True)
            for scr in answer_position.split(","):
                if "!" in scr:
                    sh, rng = scr.split("!")
                else:
                    sh, rng = wg.sheetnames[0], scr
                sh, rng = sh.strip("'"), rng.strip("'")
                try:
                    ok, m = evaluation.cell_level_compare(wg, wp, sh, rng)
                except Exception as e:  # noqa: BLE001
                    ok, m = False, f"exception: {type(e).__name__}: {e}"
                if not ok:
                    out.append(f"{sh}!{rng}: " + " ".join(m.split()))
    except Exception as e:  # noqa: BLE001
        out.append(f"exception: {type(e).__name__}: {e}")
    return "; ".join(out)[:600]


def score_one(j):
    wd = j["workdir"]
    shutil.rmtree(wd, ignore_errors=True)
    os.makedirs(wd)
    res = {"id": j["id"]}
    if not j.get("output") or not os.path.exists(j["output"]):
        res.update(pass_=False, msg="File not exist", recalc_ok=None)
        return res
    gt = os.path.join(wd, "gt_" + os.path.basename(j["golden"]))
    proc = os.path.join(wd, "proc_" + os.path.basename(j["output"]))
    shutil.copy(j["golden"], gt)
    shutil.copy(j["output"], proc)
    ok, log = recalc(wd)
    res["recalc_ok"] = ok
    if not ok:
        res["recalc_log"] = log
    buf = io.StringIO()
    try:
        with contextlib.redirect_stdout(buf):
            r, _ = evaluation.compare_workbooks(gt, proc, j["instruction_type"], j["answer_position"])
        res["pass_"] = bool(r)
        res["msg"] = "" if r else diagnose(gt, proc, j["answer_position"])
    except Exception as e:  # upstream's loop: `except: result = False`
        res["pass_"] = False
        res["msg"] = f"exception: {type(e).__name__}: {e}"[:300]
    res["gt_recalc"], res["proc_recalc"] = gt, proc
    return res


def main():
    jobs = json.load(open(sys.argv[1]))
    out = [score_one(j) for j in jobs]
    json.dump(out, open(sys.argv[2], "w"), indent=1)


if __name__ == "__main__":
    main()
