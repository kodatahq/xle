"""SpreadsheetBench 2 (github.com/RUCKBReasoning/SpreadsheetBench-2, data: HF KAKA22/SpreadsheetBench-v2, MIT).

Four categories: Debugging (100), Financial_Model (100), Template (97), Visualization (24).

Checker: our re-implementation of the upstream rule in `evaluation/evaluation.py`. The GitHub repo has
no licence file, so we do not vendor it. The rule:
  * input, golden and output are each recalculated by LibreOffice first (upstream: open_spreadsheet.py);
  * every cell of `answer_position` is classified by comparing input to golden: equal -> "regression"
    cell (must stay as it was), different -> "modification" cell (the task's answer);
  * each output cell is compared to the golden cell by value (numbers: 1% relative tolerance, or 0.01
    absolute when one side is 0; None == "" == 0; #DIV/0!/#N/A == "N/A", "NM", "-", ...); if either side
    holds an Excel error, the formulas are compared instead;
  * Debugging tasks whose input path contains "Color" also compare font colours (theme colours resolved
    with the default Office palette); "Embedded" compares formula text instead of values;
  * a task passes when every modification cell matches and >= 99.8% of the regression cells do.
    (Upstream quirk kept: a task with no modification cells scores 0.)

Visualization (24 tasks) is NOT scored: upstream judges charts with a vision-language model
(glm-4.6v, paid BigModel API) on images exported through Excel/WPS COM on Windows. We have neither,
so those tasks are left out of the split we run. See docs/agent-eval.md.
"""
import datetime
import hashlib
import json
import os

import openpyxl

import lib

HERE = lib.HERE
ROOT = os.path.join(HERE, ".cache/ssb2/spreadsheetbench-v2")
SCORED = ["Debugging", "Financial_Model", "Template"]
SPLIT_SALT = "xlsx-engine-agent-eval-ssb2-v1"


# ------------------------------------------------------------------ dataset


def load_tasks():
    """{task_key: task}. task_key = '<category>/<id>' (ids repeat across categories)."""
    out = {}
    for cat in SCORED + ["Visualization"]:
        p = os.path.join(ROOT, cat, "dataset.json")
        for t in json.load(open(p)):
            t = dict(t, category=cat)
            out[f"{cat}/{t['id']}"] = t
    return out


def family(t):
    """Tasks of one family share a golden workbook (Debugging, Financial_Model) or a template set."""
    return t["spreadsheet_path"].split("/")[1]


def _rank(s):
    return hashlib.sha256(f"{SPLIT_SALT}:{s}".encode()).hexdigest()


def make_split(tickmark_split):
    """Frozen dev / held-out split.

    Debugging and Financial_Model: split by family (one golden model each), so no dev task shares a
    model with a held-out task. Debugging: 2 of 10 families dev; Financial_Model: 4 of 20.
    Template: split by task, because Tickmark (35 cases taken from SSB2 Template, same ids) already
    split those families by task: Tickmark held-out ids are SSB2 held-out, Tickmark dev ids are SSB2
    dev ("seen"; already tuned on through Tickmark). Of the rest, 1 in 4 goes to dev.
    `run`: the dev tasks we run each round, 10 per scored category: one per bug type for Debugging,
    and for Template only tasks Tickmark does not cover (so SSB2 adds new tasks).
    Visualization: listed as `unscored`.
    """
    tasks = load_tasks()
    split = {"salt": SPLIT_SALT, "dev": [], "heldout": [], "run": [], "unscored": []}
    for cat in SCORED:
        keys = sorted(k for k, t in tasks.items() if t["category"] == cat)
        if cat in ("Debugging", "Financial_Model"):
            fams = sorted({family(tasks[k]) for k in keys}, key=_rank)
            dev_f = set(fams[: 2 if cat == "Debugging" else 4])
            dev = [k for k in keys if family(tasks[k]) in dev_f]
            run = sorted(dev, key=_rank)[:10]
            if cat == "Debugging":  # one task per bug type, alternating families
                by_type, run = {}, []
                for k in sorted(dev, key=_rank):
                    bug = bug_type(tasks[k])
                    if bug not in by_type:
                        by_type[bug] = k
                run = sorted(by_type.values())[:10]
        else:
            tm_dev, tm_held = set(tickmark_split["dev"]), set(tickmark_split["heldout"])
            ids = {k: tasks[k]["id"] for k in keys}
            free = sorted((k for k in keys if ids[k] not in tm_dev | tm_held), key=_rank)
            n_dev = len(free) // 4
            dev = sorted([k for k in keys if ids[k] in tm_dev] + free[:n_dev])
            run = sorted(free[:n_dev], key=_rank)[:10]
        split["dev"] += sorted(dev)
        split["heldout"] += sorted(k for k in keys if k not in dev)
        split["run"] += sorted(run)
    split["unscored"] = sorted(k for k, t in tasks.items() if t["category"] == "Visualization")
    return split


def bug_type(t):
    b = os.path.basename(t["spreadsheet_path"]).replace("_input.xlsx", "").lower()
    for k in ("sign", "average", "index match", "embedded", "relative", "color", "cross sheet", "double", "unit", "error"):
        if k in b:
            return k
    return b


def input_path(t):
    return os.path.join(ROOT, t["category"], t["spreadsheet_path"])


def golden_path(t):
    return os.path.join(ROOT, t["category"], t["golden_response_path"])


def recalced(src):
    """LibreOffice-recalculated copy of a dataset file (cached), as upstream requires before testing."""
    rel = os.path.relpath(src, ROOT)
    d = os.path.join(HERE, ".cache/ssb2-recalc", os.path.dirname(rel))
    p = os.path.join(d, os.path.splitext(os.path.basename(src))[0] + ".xlsx")
    if not os.path.exists(p):
        lib.recalc(src, d)
    return p if os.path.exists(p) else src


# ------------------------------------------------------------------ checker (re-implemented)

ERRORS = {"#REF!", "#VALUE!", "#DIV/0!", "#NAME?", "#NULL!", "#N/A", "#NUM!"}
NOT_MEANINGFUL = {"#DIV/0!", "#N/A", "N/A", "NA", "N.A.", "N/M", "NM", "N.M.", "NOT MEANINGFUL", "NOT APPLICABLE",
                  "NOT AVAILABLE", "—", "–", "-", "--", "---"}
THEME = ["FFFFFF", "000000", "E7E6E6", "44546A", "4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47"]


def _err(v):
    return isinstance(v, str) and v in ERRORS


def _num(v):
    return isinstance(v, (int, float))  # bool counts, as upstream


def _close(a, b, tol=0.01):
    if a == b:
        return True
    if a == 0 or b == 0:
        return abs(a - b) <= tol
    return abs(a - b) / max(abs(a), abs(b)) <= tol


def _norm(v):
    if _num(v):
        return round(float(v), 2)
    if isinstance(v, datetime.time):
        return str(v)[:-3]
    if isinstance(v, datetime.datetime):
        d = v - datetime.datetime(1899, 12, 30)
        return round(d.days + d.seconds / 86400.0, 0)
    if isinstance(v, str):
        try:
            return round(float(v), 2)
        except ValueError:
            return v
    return v


def _formula_key(f):
    f = f.replace("$", "").upper()
    return "=" + f[2:] if f.startswith("=+") else f


def same_value(a, b):
    if hasattr(a, "text") and hasattr(b, "text"):
        return a.text == b.text
    nm = lambda v: isinstance(v, str) and v.strip().upper() in NOT_MEANINGFUL  # noqa: E731
    if nm(a) and nm(b):
        return True
    if _num(a) and _num(b):
        return _close(a, b)
    a, b = _norm(a), _norm(b)
    if a in ("", None) and b in ("", None):
        return True
    if (a is None and _num(b) and b == 0) or (b is None and _num(a) and a == 0):
        return True
    if type(a) is not type(b):
        return False
    if a == b:
        return True
    if isinstance(a, str) and a.startswith("=") and b.startswith("="):
        return a.replace("$", "").upper() == b.replace("$", "").upper()
    if _num(a):
        return _close(a, b)
    return False


def same_formula(c1, c2):
    a, b = c1.value, c2.value
    if hasattr(a, "text") and hasattr(b, "text"):
        return a.text == b.text
    if isinstance(a, str) and isinstance(b, str) and a.startswith("=") and b.startswith("="):
        return _formula_key(a) == _formula_key(b)
    if a in (None, "") and b in (None, ""):
        return True
    return same_value(a, b)


def _rgb(color):
    if not color:
        return "00000000"
    if color.type == "rgb" and isinstance(color.rgb, str):
        return color.rgb
    if color.type == "theme" and 0 <= color.theme < len(THEME):
        base, tint = THEME[color.theme], float(color.tint or 0)
        if tint:
            ch = [int(base[i:i + 2], 16) for i in (0, 2, 4)]
            ch = [int(c + (255 - c) * tint) if tint > 0 else int(c * (1 + tint)) for c in ch]
            base = "".join(f"{min(255, max(0, c)):02X}" for c in ch)
        return "FF" + base
    return "00000000"


def same_cell(c1, c2, font_color, formula):
    if formula:
        return same_formula(c1, c2)
    ok = same_value(c1.value, c2.value)
    if font_color:
        ok = ok and _rgb(c1.font.color)[-6:] == _rgb(c2.font.color)[-6:]
    return ok


def split_positions(pos):
    out, cur, q = [], "", False
    for ch in pos:
        if ch == "'":
            q = not q
        if ch == "," and not q:
            if cur.strip():
                out.append(cur.strip())
            cur = ""
        else:
            cur += ch
    if cur.strip():
        out.append(cur.strip())
    return out


def ranges(t, first_sheet=None):
    res = []
    for part in split_positions(t["answer_position"]):
        if "!" in part:
            sh, rng = part.split("!")
        else:
            sh, rng = first_sheet, part
        res.append((sh.strip("'").strip(), rng.strip("'").strip()))
    return res


def find_sheet(wb, name):
    if name in wb.sheetnames:
        return wb[name]
    for s in wb.sheetnames:
        if s.strip().lower() == name.strip().lower():
            return wb[s]
    return None


def cell_names(rng):
    return [f"{openpyxl.utils.get_column_letter(c)}{r}" for (r, c) in sorted(lib.expand(rng), key=lambda x: (x[1], x[0]))]


def check(t, out_file):
    """Score one output (already recalculated). Returns the upstream metrics plus the first mismatches."""
    inp, gold = recalced(input_path(t)), recalced(golden_path(t))
    font_color = t["category"] == "Debugging" and "Color" in t["spreadsheet_path"]
    formula = t["category"] == "Debugging" and "Embedded" in t["spreadsheet_path"]
    load = lambda p, data: openpyxl.load_workbook(p, data_only=data)  # noqa: E731
    wi, wg, wo = (load(p, not formula) for p in (inp, gold, out_file))
    fi = fg = fo = None
    if not formula:
        fi, fg, fo = (load(p, False) for p in (inp, gold, out_file))
    reg = [0, 0]
    mod = [0, 0]
    errs = []
    for sh, rng in ranges(t, wg.sheetnames[0]):
        si, sg = find_sheet(wi, sh), find_sheet(wg, sh)
        if si is None or sg is None:
            continue
        names = cell_names(rng) if ":" in rng else [rng]
        sif, sgf = (find_sheet(fi, sh), find_sheet(fg, sh)) if fi else (None, None)
        kinds = {}
        for n in names:
            a, b = si[n], sg[n]
            if not formula and sif is not None and (_err(a.value) or _err(b.value)):
                kinds[n] = "reg" if same_formula(sif[n], sgf[n]) else "mod"
            else:
                kinds[n] = "reg" if same_cell(a, b, font_color, formula) else "mod"
        so = find_sheet(wo, sh)
        if so is None:
            for n in names:
                (reg if kinds[n] == "reg" else mod)[1] += 1
            errs.append(f"{sh} worksheet not found")
            continue
        sof = find_sheet(fo, sh) if fo else None
        for n in names:
            g, o = sg[n], so[n]
            if not formula and sgf is not None and sof is not None and (_err(g.value) or _err(o.value)):
                ok = same_formula(sgf[n], sof[n])
            else:
                ok = same_cell(g, o, font_color, formula)
            bucket = reg if kinds[n] == "reg" else mod
            bucket[1] += 1
            if ok:
                bucket[0] += 1
            elif len(errs) < 8:
                gv, ov = g.value, o.value
                errs.append(f"{'Regression' if bucket is reg else 'Modification'} {sh}!{n}: expected {getattr(gv, 'text', gv)!r}, got {getattr(ov, 'text', ov)!r}")
    reg_ratio = round(reg[0] / reg[1], 4) if reg[1] else 0.0
    mod_ratio = round(mod[0] / mod[1], 4) if mod[1] else 0.0
    if reg_ratio >= 0.998:
        reg_ratio = 1.0
    return {
        "pass": reg_ratio == 1.0 and mod_ratio == 1.0,
        "regression_accuracy": reg_ratio,
        "modification_accuracy": mod_ratio,
        "regression": reg,
        "modification": mod,
        "errors": errs,
    }


def modification_cells(t):
    """Cells of the answer ranges where the golden file differs from the input: the cells the task fills."""
    gold = recalced(golden_path(t))
    wi, wg = openpyxl.load_workbook(recalced(input_path(t))), openpyxl.load_workbook(gold)
    wiv, wgv = openpyxl.load_workbook(recalced(input_path(t)), data_only=True), openpyxl.load_workbook(gold, data_only=True)
    out = set()
    for sh, rng in ranges(t, wg.sheetnames[0]):
        si, sg, siv, sgv = find_sheet(wi, sh), find_sheet(wg, sh), find_sheet(wiv, sh), find_sheet(wgv, sh)
        if None in (si, sg, siv, sgv):
            continue
        for rc in lib.expand(rng if ":" in rng else f"{rng}:{rng}"):
            if not (same_formula(si.cell(*rc), sg.cell(*rc)) and same_value(siv.cell(*rc).value, sgv.cell(*rc).value)):
                out.add((sg.title, rc))
    return out


def allowed_cells(t):
    """Integrity: the task may change any cell inside answer_position (upstream's own check covers those)."""
    allowed = {}
    for sh, rng in ranges(t, None):
        if sh is None:
            continue
        allowed.setdefault(sh, set()).update(lib.expand(rng) if ":" in rng else lib.expand(f"{rng}:{rng}"))
    return allowed


if __name__ == "__main__":  # print the split sizes
    import sys
    s = make_split(json.load(open(os.path.join(HERE, "splits.json")))["tickmark"])
    print({k: len(v) for k, v in s.items() if isinstance(v, list)}, file=sys.stderr)
    for k in s["run"]:
        print(k, load_tasks()[k]["spreadsheet_path"])
