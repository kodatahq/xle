"""Agent eval runner: Claude Code headless, arm A (Python/openpyxl) vs arm B (xle + skill), plus
arms C/D/E: other open-source Excel tools (see lib.ARM_NAMES).

  .cache/harness/bin/python run.py --bench ssbv --split dev --limit 30 --arms A,B --run-id pilot
  .cache/harness/bin/python run.py --bench tickmark --split dev --arms A,B --run-id pilot
  .cache/harness/bin/python run.py --bench own --arms A,B --run-id pilot

Results: results/<run-id>/<bench>/<task>.<arm>.json (resumable: existing results are kept).
Workspaces (the agent's folder, its output.xlsx): $TMPDIR/xle-agent-eval/<run-id>/...

`--split heldout` refuses to run unless --i-am-reporting is given: held-out tasks are for a
final reported number only, never for debugging or tuning.
"""
import argparse
import glob
import subprocess
import threading
import time
import datetime
import json
import os
import shutil
import subprocess
import tempfile
import traceback
from concurrent.futures import ThreadPoolExecutor, as_completed

import openpyxl

import lib

HERE = lib.HERE
SPLITS = json.load(open(os.path.join(HERE, "splits.json")))
def prompt_for(task_text, input_name, writes=True):
    p = f"The Excel workbook `{input_name}` is in the current folder.\n\n{task_text.strip()}"
    if writes:
        p += f"\n\nSave the result as `output{os.path.splitext(input_name)[1]}` in the current folder."
    return p


# ------------------------------------------------------------------ SpreadsheetBench Verified
#
# Checker: our re-implementation of the upstream rule (evaluation/evaluation.py at
# RUCKBReasoning/SpreadsheetBench; the repo has no licence, so we do not vendor it):
# both files recalculated by LibreOffice, then every cell of answer_position compared by
# value via openpyxl data_only; numbers rounded to 2 decimals, datetimes to day serials,
# times to "HH:MM", numeric strings as numbers, ""/None equal.


def _tv(v):
    if isinstance(v, bool):
        return v
    if isinstance(v, (int, float)):
        return round(float(v), 2)
    if isinstance(v, datetime.datetime):
        d = v - datetime.datetime(1899, 12, 30)
        return round(d.days + d.seconds / 86400.0, 0)
    if isinstance(v, datetime.time):
        return str(v)[:-3]
    if isinstance(v, str):
        try:
            return round(float(v), 2)
        except ValueError:
            return v
    return v


def _same(a, b):
    a, b = _tv(a), _tv(b)
    if a in ("", None) and b in ("", None):
        return True
    return type(a) is type(b) and a == b


def ssb_file(tid, kind):
    """kind: 'init' or 'golden'. Most tasks use 1_<id>_<kind>.xlsx; five use initial.xlsx/golden.xlsx."""
    d = os.path.join(SSBV.root, "spreadsheet", tid)
    p = os.path.join(d, f"1_{tid}_{kind}.xlsx")
    if os.path.exists(p):
        return p
    # 42930's golden file is misnamed upstream (1_43930_golden.xlsx): take the folder's only *_<kind>.xlsx.
    alt = glob.glob(os.path.join(d, f"1_*_{kind}.xlsx"))
    if len(alt) == 1:
        return alt[0]
    return os.path.join(d, "initial.xlsx" if kind == "init" else "golden.xlsx")


def first_sheet(t):
    """Upstream falls back to the golden workbook's first sheet."""
    tid = str(t["id"])
    p = ssb_file(tid, "golden")
    return openpyxl.load_workbook(p, read_only=True).sheetnames[0]


def ssb_ranges(t):
    out = []
    for part in t["answer_position"].split(","):
        if "!" in part:
            sh, rng = part.rsplit("!", 1)
            sh = sh.strip("'")
        else:
            sh, rng = t.get("answer_sheet") or first_sheet(t), part
        out.append((sh, rng.strip("'")))
    return out


def ssb_compare(golden, proc, t):
    wg = openpyxl.load_workbook(golden, data_only=True)
    wp = openpyxl.load_workbook(proc, data_only=True)
    for sh, rng in ssb_ranges(t):
        if sh not in wp.sheetnames:
            return False, f"sheet {sh} missing"
        for (r, c) in sorted(lib.expand(rng)):
            g, p = wg[sh].cell(r, c).value, wp[sh].cell(r, c).value
            if not _same(g, p):
                return False, f"{sh}!{openpyxl.utils.get_column_letter(c)}{r}: expected {g!r}, got {p!r}"
    return True, ""


def perturb_score(bench, tid, out, ws, ranges, same, targets=None):
    """Input-perturbation check of an output (perturb.py); golden side cached per task."""
    import perturb
    try:
        return perturb.score(bench.golden_for_perturb(tid), out, ranges, same, os.path.join(ws, "perturb"),
                             golden_cache=os.path.join(HERE, ".cache/perturb", bench.name.rstrip("f"), tid.replace("/", "__")),
                             targets=targets)
    except Exception as e:  # noqa: BLE001
        return {"applicable": None, "why": f"perturb error: {e}"[:300]}


class SSBV:
    name = "ssbv"
    root = os.path.join(HERE, ".cache/ssbv")

    def __init__(self):
        self.tasks = {str(t["id"]): t for t in json.load(open(os.path.join(self.root, "dataset.json")))}

    def ids(self, split):
        return SPLITS["ssbv"][split]

    def prepare(self, tid, ws):
        t = self.tasks[tid]
        shutil.copy(ssb_file(tid, "init"), os.path.join(ws, "input.xlsx"))
        where = ", ".join(f"'{s}'!{r}" for s, r in ssb_ranges(t))
        return prompt_for(f"{t['instruction']}\n\nPut the answer in {where}.", "input.xlsx")

    def golden_recalc(self, tid):
        d = os.path.join(HERE, ".cache/ssbv-golden-recalc", tid)
        src = ssb_file(tid, "golden")
        p = os.path.join(d, os.path.basename(src))
        if not os.path.exists(p):
            lib.recalc(src, d)
        return p if os.path.exists(p) else src

    def score(self, tid, ws, out, agent):
        t = self.tasks[tid]
        res = {}
        rc, err = lib.recalc(out, os.path.join(ws, "recalc"))
        res["opensInLibreOffice"] = rc is not None
        try:
            ok, msg = ssb_compare(self.golden_recalc(tid), rc or out, t)
        except Exception as e:  # noqa: BLE001
            ok, msg = False, f"checker error: {e}"[:300]
        res["pass"], res["why"] = ok, msg
        allowed = {}
        for sh, rng in ssb_ranges(t):
            allowed.setdefault(sh, set()).update(lib.expand(rng))
        if t["instruction_type"].startswith("Sheet"):
            allowed = {sh: "*" for sh in allowed}  # sheet-level tasks may restructure their sheet
        res["integrity"] = lib.integrity(ssb_file(tid, "init"), out, allowed)
        res["perturb"] = perturb_score(self, tid, out, ws, ssb_ranges(t), _same)
        return res

    def golden_for_perturb(self, tid):
        return ssb_file(tid, "golden")


class SSBVF(SSBV):
    """SpreadsheetBench Verified, formulas required: the prompt asks for live formulas, and the answer must
    also survive the input-perturbation check (perturb.py). Only tasks whose golden answer moves when its
    inputs change (frozen in splits.json under ssbv_formula)."""
    name = "ssbvf"

    def ids(self, split):
        return SPLITS["ssbv_formula"][split]

    def prepare(self, tid, ws):
        p = super().prepare(tid, ws)
        return p.replace("\n\nSave the result", "\n\nUse formulas that reference the input cells, so the answer "
                         "updates when the data changes; do not type in computed results.\n\nSave the result", 1)

    def score(self, tid, ws, out, agent):
        res = super().score(tid, ws, out, agent)
        p = res.get("perturb") or {}
        res["pass_static"] = res["pass"]
        res["pass"] = bool(res["pass"]) and bool(p.get("pass")) if p.get("applicable") else bool(res["pass"])
        if res["pass_static"] and not res["pass"]:
            res["why"] = "not live: " + "; ".join(p.get("mismatches") or [p.get("why", "")])[:250]
        return res


# ------------------------------------------------------------------ SpreadsheetBench Verified, official style
#
# `ssbvo`: the 400 Verified tasks scored by upstream's own, unmodified checker (ssbo_score.py runs
# evaluation/open_spreadsheet.py + evaluation.compare_workbooks from .cache/ssb-official), with upstream's
# multi-round prompt (inference/prompt_format.py PROMPT_NO_DF_RCT_FORMAT, the react_exec setting) and its
# file names. Every remaining difference from upstream is listed in docs/ssb-v1-official.md.

OFFICIAL = os.path.join(HERE, ".cache/ssb-official")
OFFICIAL_PY = os.path.join(HERE, ".cache/official/bin/python")
_LO_LOCK = threading.Lock()  # upstream's recalc uses the default LibreOffice profile: one soffice at a time


def official_prompt(t, input_path, output_path):
    """Upstream's react_exec prompt. Two edits, both forced by the toolbox (no Python in arm B): the first
    line's "through Python code" and the closing paragraph about Python rounds are dropped."""
    import importlib.util
    spec = importlib.util.spec_from_file_location("prompt_format", os.path.join(OFFICIAL, "inference/prompt_format.py"))
    pf = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(pf)
    tpl = pf.PROMPT_NO_DF_RCT_FORMAT
    head = "You are a spreadsheet expert who can manipulate spreadsheets through Python code."
    tail = "\nThe solution of the question can be generate through {max_turn_num} rounds"
    assert tpl.startswith(head) and tail in tpl, "upstream prompt changed"
    tpl = "You are a spreadsheet expert who can manipulate spreadsheets." + tpl[len(head):tpl.index(tail)]
    return tpl.format_map({"instruction": t["instruction"], "spreadsheet_path": input_path,
                           "instruction_type": t["instruction_type"], "answer_position": t["answer_position"],
                           "output_path": output_path}).rstrip() + "\n"


class SSBVO(SSBV):
    name = "ssbvo"

    def ids(self, split):
        if split == "all":
            return SPLITS["ssbv"]["dev"] + SPLITS["ssbv"]["heldout"]
        return SPLITS["ssbv"][split]

    def output_path(self, tid, ws):
        return os.path.join(ws, f"1_{tid}_output.xlsx")

    def prepare(self, tid, ws):
        # upstream inference names the input 1_{id}_input.xlsx and the output 1_{id}_output.xlsx
        inp = os.path.join(os.path.realpath(ws), f"1_{tid}_input.xlsx")
        shutil.copy(ssb_file(tid, "init"), inp)
        return official_prompt(self.tasks[tid], inp, self.output_path(tid, os.path.realpath(ws)))

    def score(self, tid, ws, out, agent):
        t = self.tasks[tid]
        job = {"id": tid, "golden": os.path.abspath(ssb_file(tid, "golden")), "output": out,
               "instruction_type": t["instruction_type"], "answer_position": t["answer_position"],
               "workdir": os.path.join(ws, "official")}
        jf = os.path.join(ws, "official-job.json")
        of = os.path.join(ws, "official-result.json")
        json.dump([job], open(jf, "w"))
        with _LO_LOCK:
            p = subprocess.run([OFFICIAL_PY, os.path.join(HERE, "ssbo_score.py"), jf, of], capture_output=True,
                               text=True, timeout=1800)
        if p.returncode != 0:
            return {"pass": False, "why": "official scorer crashed: " + p.stderr[-300:], "integrity": None}
        r = json.load(open(of))[0]
        res = {"pass": r["pass_"], "why": r.get("msg", ""), "official": r}
        allowed = {}
        for sh, rng in ssb_ranges(t):
            allowed.setdefault(sh, set()).update(lib.expand(rng))
        if t["instruction_type"].startswith("Sheet"):
            allowed = {sh: "*" for sh in allowed}
        try:
            res["integrity"] = lib.integrity(ssb_file(tid, "init"), out, allowed)
        except Exception as e:  # noqa: BLE001
            res["integrity"] = {"clean": None, "error": str(e)[:200]}
        return res


# ------------------------------------------------------------------ Tickmark


class Tickmark:
    name = "tickmark"
    root = os.path.join(HERE, ".cache/tickmark/data/cases")

    def ids(self, split):
        return SPLITS["tickmark"][split]

    def prepare(self, tid, ws):
        case = json.load(open(os.path.join(self.root, tid, "case.json")))
        shutil.copy(os.path.join(self.root, tid, "input.xlsx"), os.path.join(ws, "input.xlsx"))
        return prompt_for(case["instruction"], "input.xlsx")

    def score(self, tid, ws, out, agent):
        case = json.load(open(os.path.join(self.root, tid, "case.json")))
        res = {}
        rc, err = lib.recalc(out, os.path.join(ws, "recalc"))
        res["opensInLibreOffice"] = rc is not None
        p = subprocess.run(["uv", "run", "-q", "--project", os.path.join(HERE, ".cache/tickmark"), "python",
                            os.path.join(HERE, "grade_tickmark.py"), os.path.join(self.root, tid), out],
                           capture_output=True, text=True, timeout=1800,
                           env={**os.environ, "TICKMARK_LIBREOFFICE_WORKERS": "1"})
        try:
            g = json.loads(p.stdout.strip().splitlines()[-1])
        except Exception:  # noqa: BLE001
            g = {"passed": False, "error": (p.stderr or p.stdout)[-400:]}
        res["pass"] = bool(g.get("passed"))
        res["correct"] = g.get("correct")
        res["tickmark"] = g
        allowed = {}
        for ref in case["target_cells"]:
            sh, rng = ref.rsplit("!", 1)
            allowed.setdefault(sh.strip("'"), set()).update(lib.expand(rng))
        res["integrity"] = lib.integrity(os.path.join(self.root, tid, "input.xlsx"), out, allowed)
        return res


# ------------------------------------------------------------------ own integrity tasks


class Own:
    name = "own"

    def __init__(self):
        import own_tasks
        self.mod = own_tasks
        self.tasks = {t["id"]: t for t in own_tasks.TASKS}

    def ids(self, split):
        return list(self.tasks)

    def prepare(self, tid, ws):
        t = self.tasks[tid]
        src = self.mod.input_path(t)
        name = "input" + os.path.splitext(src)[1]
        shutil.copy(src, os.path.join(ws, name))
        return prompt_for(t["prompt"], name, writes=t["kind"] != "read")

    def output_path(self, tid, ws):
        t = self.tasks[tid]
        return os.path.join(ws, "output" + os.path.splitext(self.mod.input_path(t))[1])

    def score(self, tid, ws, out, agent):
        return self.mod.score(self.tasks[tid], ws, out, agent)


# ------------------------------------------------------------------ SpreadsheetBench 2
#
# Checker and split: ssb2.py. The prompt is the task instruction plus the two "Important" lines of
# upstream's agent template (config/spreadsheet.yaml). The input keeps its upstream file name, as the
# upstream harness mounts it (Debugging names carry the bug type, e.g. "Unit Mismatch_input.xlsx").

SSB2_NOTE = ("Strictly avoid altering any cells that already contain values unless explicitly instructed. "
             "Modify only the cells that are required for the task. Complete the instructions and ensure that "
             "the original formatting is preserved as much as possible.")


class SSB2:
    name = "ssb2"

    def __init__(self):
        import ssb2
        self.mod = ssb2
        self.tasks = ssb2.load_tasks()

    def ids(self, split):
        # dev runs use the fixed 30-task run list; --split dev-all runs every dev task
        s = SPLITS["ssb2"]
        return {"dev": s["run"], "dev-all": s["dev"], "heldout": s["heldout"]}[split]

    def _input_name(self, tid):
        return os.path.basename(self.tasks[tid]["spreadsheet_path"])

    def prepare(self, tid, ws):
        t = self.tasks[tid]
        name = self._input_name(tid)
        shutil.copy(self.mod.input_path(t), os.path.join(ws, name))
        return prompt_for(f"{t['instruction'].strip()}\n\n{SSB2_NOTE}", name)

    def score(self, tid, ws, out, agent):
        t = self.tasks[tid]
        res = {}
        rc, err = lib.recalc(out, os.path.join(ws, "recalc"))
        res["opensInLibreOffice"] = rc is not None
        try:
            c = self.mod.check(t, rc or out)
            res["pass"] = c.pop("pass")
            res["ssb2"] = c
            res["why"] = (c["errors"] or [""])[0][:300]
        except Exception as e:  # noqa: BLE001
            res["pass"], res["why"] = False, f"checker error: {e}"[:300]
        res["integrity"] = lib.integrity(self.mod.input_path(t), out, self.mod.allowed_cells(t))
        if t["category"] != "Debugging":
            res["perturb"] = perturb_score(self, tid, out, ws, self.mod.ranges(t, None), self.mod.same_value,
                                           targets=self.targets(tid))
        return res

    def golden_for_perturb(self, tid):
        return self.mod.golden_path(self.tasks[tid])

    def targets(self, tid):
        p = os.path.join(HERE, ".cache/perturb/ssb2", tid.replace("/", "__"), "targets.json")
        if os.path.exists(p):
            return {(sh, tuple(rc)) for sh, rc in json.load(open(p))}
        tg = self.mod.modification_cells(self.tasks[tid])
        os.makedirs(os.path.dirname(p), exist_ok=True)
        json.dump(sorted([sh, list(rc)] for sh, rc in tg), open(p, "w"))
        return tg


class Hard(Own):
    """Harder inputs (own_tasks.HARD_TASKS): large and feature-rich files."""
    name = "hard"

    def __init__(self):
        import own_tasks
        self.mod = own_tasks
        self.tasks = {t["id"]: t for t in own_tasks.HARD_TASKS}


BENCHES = {"hard": Hard, "ssbv": SSBV, "ssbvo": SSBVO, "ssbvf": SSBVF, "tickmark": Tickmark, "own": Own, "ssb2": SSB2}


def find_output(ws, preferred):
    if os.path.exists(preferred):
        return preferred
    for f in sorted(os.listdir(ws)):
        if f.startswith("output") and f.endswith((".xlsx", ".xlsm")):
            return os.path.join(ws, f)
    return None


STOP = threading.Event()


def xle_build():
    """Commit of the xle that arm B runs (the repo this harness lives in, or a frozen copy's label)."""
    if os.environ.get("XLE_BUILD_LABEL"):
        return os.environ["XLE_BUILD_LABEL"]
    try:
        sha = subprocess.run(["git", "-C", lib.REPO, "rev-parse", "--short", "HEAD"], capture_output=True, text=True).stdout.strip()
        dirty = subprocess.run(["git", "-C", lib.REPO, "status", "--porcelain", "--", "crates"], capture_output=True, text=True).stdout.strip()
        return sha + ("-dirty" if dirty else "")
    except Exception:  # noqa: BLE001
        return None


def one(bench, tid, arm, args, wsroot, resdir):
    rp = os.path.join(resdir, f"{tid.replace('/', '__')}.{arm}.json")
    if os.path.exists(rp) and args.rescore:
        rec = json.load(open(rp))
        if rec.get("output") and os.path.exists(rec["output"]) or rec["score"].get("integrity") is None:
            try:
                rec["score"] = bench.score(tid, rec["workspace"], rec.get("output"), rec["agent"]) if rec.get("output") or \
                    (bench.name in ("own", "hard") and bench.tasks[tid]["kind"] == "read") else rec["score"]
            except Exception:  # noqa: BLE001
                rec["score"] = {"pass": False, "why": "scoring crashed", "trace": traceback.format_exc()[-1500:]}
            json.dump(rec, open(rp, "w"), indent=1, default=str)
        return rec
    if args.rescore:
        return None  # --rescore never runs an agent, even for a task with no saved result
    if os.path.exists(rp) and not args.force:
        return json.load(open(rp))
    if STOP.is_set():
        return None
    ws = os.path.join(wsroot, bench.name, tid, arm)
    shutil.rmtree(ws, ignore_errors=True)
    os.makedirs(ws)
    prompt = bench.prepare(tid, ws)
    for attempt in range(3):
        agent = lib.run_agent(arm, prompt, ws, args.model, timeout=args.timeout, budget=args.budget)
        if not lib.transient_error(agent) or lib.hit_usage_limit(agent):
            break
        # A network/API failure before the agent did anything is not a result: retry on a clean workspace.
        print(f"transient API error on {bench.name} {tid} {arm} (attempt {attempt + 1}): {agent.get('result', '')[:120]}", flush=True)
        time.sleep(60)
        shutil.rmtree(ws, ignore_errors=True)
        os.makedirs(ws)
        prompt = bench.prepare(tid, ws)
    if lib.transient_error(agent) and not lib.hit_usage_limit(agent):
        print(f"giving up on {bench.name} {tid} {arm} for now (transient API errors); rerun to resume", flush=True)
        return None
    if lib.hit_usage_limit(agent):
        # Not a result: do not save it (the run resumes later), and stop everything.
        STOP.set()
        print(f"USAGE LIMIT hit on {bench.name} {tid} {arm}: stopping. {agent.get('result', '')[:200]}", flush=True)
        return None
    preferred = bench.output_path(tid, ws) if hasattr(bench, "output_path") else os.path.join(ws, "output.xlsx")
    out = find_output(ws, preferred)
    rec = {"bench": bench.name, "task": tid, "arm": arm, "model": args.model, "prompt": prompt, "agent": agent,
           "output": out, "workspace": ws, "xle_build": XLE_BUILD if arm == "B" else None, "arm_name": lib.ARM_NAMES[arm]}
    try:
        if out or (bench.name in ("own", "hard") and bench.tasks[tid]["kind"] == "read"):
            rec["score"] = bench.score(tid, ws, out, agent)
        else:
            rec["score"] = {"pass": False, "why": "no output file", "integrity": None}
    except Exception:  # noqa: BLE001
        rec["score"] = {"pass": False, "why": "scoring crashed", "trace": traceback.format_exc()[-1500:]}
    json.dump(rec, open(rp, "w"), indent=1, default=str)
    return rec


XLE_BUILD = None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bench", required=True, choices=list(BENCHES))
    ap.add_argument("--split", default="dev", choices=["dev", "dev-all", "heldout", "all"])
    ap.add_argument("--i-am-reporting", action="store_true")
    ap.add_argument("--limit", type=int)
    ap.add_argument("--only", help="comma-separated task ids")
    ap.add_argument("--arms", default="A,B", help="comma-separated, from " + ",".join(lib.ARMS))
    ap.add_argument("--model", default="sonnet")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--timeout", type=int, default=1200)
    ap.add_argument("--budget", type=float, help="per-run USD cap (--max-budget-usd)")
    ap.add_argument("--run-id", required=True)
    ap.add_argument("--force", action="store_true", help="re-run the agent even if a result exists")
    ap.add_argument("--rescore", action="store_true", help="re-score existing outputs, no agent runs")
    args = ap.parse_args()
    if os.path.exists(os.path.join(HERE, ".cache/PAUSE")):
        print("PAUSED (.cache/PAUSE exists): not starting", flush=True)
        raise SystemExit(3)
    if args.split in ("heldout", "all") and not args.i_am_reporting:
        raise SystemExit("held-out split: only for a final reported score (add --i-am-reporting)")
    if not args.rescore:
        st = lib.require_subscription()
        print(f"auth: {st.get('authMethod')} ({st.get('subscriptionType')}), no API credentials in env", flush=True)
    global XLE_BUILD
    XLE_BUILD = xle_build()
    if bad := set(args.arms.split(",")) - set(lib.ARMS):
        raise SystemExit(f"unknown arm(s): {bad}")
    bench = BENCHES[args.bench]()
    ids = args.only.split(",") if args.only else bench.ids(args.split)
    if args.limit:
        ids = ids[: args.limit]
    resdir = os.path.join(HERE, "results", args.run_id, bench.name)
    os.makedirs(resdir, exist_ok=True)
    wsroot = os.path.join(tempfile.gettempdir(), "xle-agent-eval", args.run_id)
    jobs = [(tid, arm) for tid in ids for arm in args.arms.split(",")]
    with ThreadPoolExecutor(args.jobs) as ex:
        futs = {ex.submit(one, bench, tid, arm, args, wsroot, resdir): (tid, arm) for tid, arm in jobs}
        for f in as_completed(futs):
            tid, arm = futs[f]
            try:
                r = f.result()
                if r is None:
                    continue
                s, a = r["score"], r["agent"]
                integ = (s.get("integrity") or {}).get("clean")
                print(f"{bench.name} {tid:>10} {arm} pass={s.get('pass')!s:5} clean={integ!s:5} "
                      f"${a.get('cost_usd') or 0:.3f} {a.get('wall_s')}s turns={a.get('turns')} {s.get('why', '')[:80]}", flush=True)
            except Exception:  # noqa: BLE001
                print(f"{tid} {arm} CRASH {traceback.format_exc()[-500:]}", flush=True)


    if STOP.is_set():
        print("STOPPED on a usage limit: rerun the same command later to resume", flush=True)
        raise SystemExit(3)


if __name__ == "__main__":
    main()
