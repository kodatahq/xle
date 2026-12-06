"""Shared pieces of the agent eval: the two arms, LibreOffice recalc, the integrity check."""
import importlib.util
import json
import os
import re
import shutil
import subprocess
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
CACHE = os.path.join(HERE, ".cache")
CLAUDE = shutil.which("claude") or os.path.expanduser("~/.local/bin/claude")
SOFFICE = shutil.which("soffice") or "/Applications/LibreOffice.app/Contents/MacOS/soffice"
# Arm B's skill and xle binary; a batch of runs can pin frozen copies (XLE_SKILL, XLE_BIN_DIR) so that
# development in the repo does not change arm B mid-batch.
SKILL = os.environ.get("XLE_SKILL") or os.path.join(REPO, "skills/xle/SKILL.md")
ARM_B_BIN = os.environ.get("XLE_BIN_DIR") or os.path.join(CACHE, "arm-b-bin")

_spec = importlib.util.spec_from_file_location("analyze", os.path.join(REPO, "bench/analyze.py"))
analyze = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(analyze)

# ------------------------------------------------------------------ arms
#
# Both arms: same model, same prompt, headless `claude -p`, no user/project settings,
# no MCP servers, no skills/slash commands, workspace outside the repo (so the agent
# cannot discover this codebase). Only the toolbox differs.
#
# A  "usual way": Bash/Read/Write/Edit, a Python with openpyxl + pandas on PATH, no hint.
# B  "xle": the xle CLI on PATH, plus the skill text appended to the system prompt.
#    The shell is otherwise usable (ls, grep, …) but every tool that could read or write
#    the raw package or run a script is denied (BLOCKED), so the work goes through xle.

BASE_PATH = "/usr/bin:/bin:/usr/sbin:/sbin"
ARM_VERSION = 3  # v3: arm B = full shell minus a deny-list (no interpreters, no zip tools)
# Arm B must go through xle: anything that can read or write the raw package is denied.
BLOCKED = ["python", "python3", "pip", "pip3", "uv", "uvx", "unzip", "zip", "zipinfo", "ditto", "tar", "bsdtar",
           "perl", "ruby", "node", "osascript", "swift", "xcrun", "jar", "soffice", "libreoffice", "npm",
           "python3.12", "python3.13", "python3.14", "bun", "deno", "php", "lua"]
BLOCKED_DIRS = ["", "/usr/bin/", "/bin/", "/opt/homebrew/bin/", "/usr/local/bin/"]


# The other open-source tools agents use, each in the same sandbox style as arm B (its own
# toolbox on PATH or as an MCP server; the deny-list blocks every other way to touch the file):
# C  haris-musa/excel-mcp-server 2.3.8 (MIT, PyPI; Python/openpyxl + its own formula engine), MCP stdio
# D  negokaz/excel-mcp-server 0.12.0 (MIT, npm; Go/excelize binary), MCP stdio
# E  exceljs 4.4.0 (MIT, npm): Node.js with exceljs on NODE_PATH; every other interpreter denied
# New arms get one line saying what their toolbox is (arm B gets the skill; arm A gets nothing).
ARMS = ("A", "B", "C", "D", "E")
ARM_NAMES = {"A": "python/openpyxl", "B": "xle + skill", "C": "excel-mcp-server (haris-musa)",
             "D": "excel-mcp-server (negokaz)", "E": "node + exceljs"}
HARIS = os.path.join(CACHE, "mcp-haris/bin/excel-mcp-server")
NEGOKAZ = os.path.join(CACHE, "mcp-negokaz/node_modules/@negokaz/excel-mcp-server/dist/excel-mcp-server_darwin_arm64_v8.0/excel-mcp-server")
EXCELJS_BIN = os.path.join(CACHE, "arm-exceljs/bin")  # holds a `node` symlink only
EXCELJS_MODULES = os.path.join(CACHE, "arm-exceljs/node_modules")
TOOLS = "Bash,Read,Write,Edit,Glob,Grep"
MCP_NOTE = ("Your spreadsheet toolbox is the `excel` MCP server: use its tools to read and change workbooks "
            "(give them absolute paths; the current folder is {wd}). Script interpreters (python, node, …) and zip tools "
            "are not available.")
EXCELJS_NOTE = ("Your spreadsheet toolbox is Node.js with the exceljs library (`require('exceljs')`, version 4.4). "
                "Write and run .js/.cjs scripts with `node`. Python and other interpreters are not available.")


def _deny(blocked):
    return [f"Bash({d}{b}:*)" for b in blocked for d in BLOCKED_DIRS]


def _mcp(workdir, command, args, env=None):
    cfg = {"mcpServers": {"excel": {"type": "stdio", "command": command, "args": args, "env": env or {}}}}
    path = os.path.join(os.path.dirname(workdir.rstrip("/")), f".mcp-{os.path.basename(workdir.rstrip('/'))}.json")
    with open(path, "w") as fh:
        json.dump(cfg, fh)
    return path


def arm_config(arm, workdir=None):
    if arm == "A":
        return {
            "path": os.path.join(CACHE, "arm-a/bin") + ":" + BASE_PATH,
            "args": ["--tools", TOOLS, "--permission-mode", "bypassPermissions"],
        }
    if arm == "B":
        return {
            "path": ARM_B_BIN + ":" + BASE_PATH,
            "args": [
                "--tools", TOOLS,
                "--permission-mode", "bypassPermissions",
                "--disallowedTools", *_deny(BLOCKED),
                "--append-system-prompt", open(SKILL).read(),
            ],
        }
    if arm in ("C", "D"):
        if arm == "C":
            mcp = _mcp(workdir, HARIS, ["stdio", "--allow-dir", workdir])
        else:
            mcp = _mcp(workdir, NEGOKAZ, ["stdio"], {"EXCEL_MCP_PAGING_CELLS_LIMIT": "4000"})
        return {
            "path": BASE_PATH,
            "mcp": mcp,
            "args": [
                "--tools", TOOLS,
                "--permission-mode", "bypassPermissions",
                "--mcp-config", mcp,
                "--disallowedTools", *_deny(BLOCKED),
                "--append-system-prompt", MCP_NOTE.format(wd=workdir),
            ],
        }
    if arm == "E":
        return {
            "path": EXCELJS_BIN + ":" + BASE_PATH,
            "env": {"NODE_PATH": EXCELJS_MODULES},
            "args": [
                "--tools", TOOLS,
                "--permission-mode", "bypassPermissions",
                "--disallowedTools", *_deny([b for b in BLOCKED if b != "node"]),
                "--append-system-prompt", EXCELJS_NOTE,
            ],
        }
    raise ValueError(arm)


# Env vars that would bill an API account instead of the logged-in subscription.
API_AUTH_VARS = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK",
                 "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY", "AWS_BEARER_TOKEN_BEDROCK", "ANTHROPIC_BASE_URL"]


def require_subscription():
    """Refuse to run unless the claude CLI is logged in with a claude.ai subscription and no API
    credentials are in the environment (runs must never bill an API account)."""
    present = [v for v in API_AUTH_VARS if os.environ.get(v)]
    if present:
        raise SystemExit(f"refusing to run: API credentials in the environment ({', '.join(present)}); unset them")
    p = subprocess.run([CLAUDE, "auth", "status"], capture_output=True, text=True, timeout=60)
    try:
        st = json.loads(p.stdout)
    except Exception:  # noqa: BLE001
        raise SystemExit(f"refusing to run: cannot read `claude auth status`: {p.stdout[:200]} {p.stderr[:200]}")
    if st.get("authMethod") != "claude.ai" or not st.get("loggedIn") or st.get("apiProvider") != "firstParty":
        raise SystemExit(f"refusing to run: claude auth is {st.get('authMethod')!r}/{st.get('apiProvider')!r}, not a claude.ai subscription")
    return st


LIMIT_MARKERS = ("usage limit", "rate limit", "limit reached", "limit will reset", "out of extra usage", "429", "overloaded",
                 "weekly limit", "hit your limit", "hit your", "· resets")


def hit_usage_limit(agent):
    """True if the run ended on a plan usage / rate limit (the attempt is not a real result)."""
    text = ((agent.get("result") or "") + " " + (agent.get("stderr") or "")).lower()
    return bool(agent.get("is_error") or agent.get("rc") not in (0, None)) and any(m in text for m in LIMIT_MARKERS)


def transient_error(agent):
    """True if the run died on a network/API error (e.g. "API Error: Can't reach the API server"), not a result."""
    res = (agent.get("result") or "").strip()
    return bool(agent.get("is_error")) and agent.get("rc") not in (0, None) and res.startswith("API Error")


def run_agent(arm, prompt, workdir, model, timeout=1200, budget=None):
    """Run one headless Claude Code session in `workdir`; return metrics + final text."""
    cfg = arm_config(arm, os.path.realpath(workdir))
    # stream-json: the transcript (every tool call and result) is kept next to the output for failure
    # analysis; its last "result" event carries the same fields as --output-format json.
    cmd = [CLAUDE, "-p", prompt, "--model", model, "--output-format", "stream-json", "--verbose", "--no-session-persistence",
           "--setting-sources", "", "--strict-mcp-config", "--disable-slash-commands", *cfg["args"]]
    if budget:
        cmd += ["--max-budget-usd", str(budget)]
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("VIRTUAL_ENV", "PYTHON", "CLAUDECODE", "CLAUDE_CODE_ENTRY")) and k not in API_AUTH_VARS}
    env["PATH"] = cfg["path"]
    env.update(cfg.get("env") or {})
    t0 = time.time()
    try:
        p = subprocess.run(cmd, cwd=workdir, env=env, capture_output=True, text=True, timeout=timeout)
        out, err, rc = p.stdout, p.stderr, p.returncode
    except subprocess.TimeoutExpired as e:
        out, err, rc = (e.stdout or b"").decode() if isinstance(e.stdout, bytes) else (e.stdout or ""), "timeout", -1
    wall = time.time() - t0
    d = {}
    for line in reversed((out or "").splitlines()):
        try:
            ev = json.loads(line)
        except Exception:  # noqa: BLE001
            continue
        if ev.get("type") == "result":
            d = ev
            break
    try:
        with open(os.path.join(os.path.dirname(workdir.rstrip("/")), f"transcript-{os.path.basename(workdir.rstrip('/'))}.jsonl"), "w") as fh:
            fh.write(out or "")
    except OSError:
        pass
    u = d.get("usage") or {}
    return {
        "arm": arm,
        "arm_version": ARM_VERSION,
        "rc": rc,
        "wall_s": round(wall, 1),
        "turns": d.get("num_turns"),
        "cost_usd": d.get("total_cost_usd"),
        "input_tokens": (u.get("input_tokens") or 0) + (u.get("cache_read_input_tokens") or 0) + (u.get("cache_creation_input_tokens") or 0),
        "output_tokens": u.get("output_tokens"),
        "denials": len(d.get("permission_denials") or []),
        "denied": [x.get("tool_input", {}).get("command", x.get("tool_name")) for x in (d.get("permission_denials") or [])][:10],
        "is_error": d.get("is_error", True),
        "result": (d.get("result") or "")[-4000:],
        "stderr": (err or "")[-1000:],
    }


# ------------------------------------------------------------------ LibreOffice recalc

_XCU = """<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<item oor:path="/org.openoffice.Office.Calc/Formula/Load">
  <prop oor:name="OOXMLRecalcMode" oor:op="fuse"><value>0</value></prop>
</item>
<item oor:path="/org.openoffice.Office.Calc/Formula/Load">
  <prop oor:name="ODFRecalcMode" oor:op="fuse"><value>0</value></prop>
</item>
</oor:items>
"""


def recalc(src, dst_dir, timeout=300):
    """Open `src` in headless LibreOffice with 'always recalculate on load' and save
    an .xlsx copy into dst_dir. Returns (path or None, error). Doubles as the
    'opens in LibreOffice' check."""
    os.makedirs(dst_dir, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="lo-") as prof:
        os.makedirs(os.path.join(prof, "user"))
        with open(os.path.join(prof, "user", "registrymodifications.xcu"), "w") as fh:
            fh.write(_XCU)
        cmd = [SOFFICE, f"-env:UserInstallation=file://{prof}", "--headless", "--norestore", "--calc",
               "--convert-to", "xlsx:Calc MS Excel 2007 XML", "--outdir", dst_dir, src]
        try:
            p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        except subprocess.TimeoutExpired:
            return None, "timeout"
    out = os.path.join(dst_dir, os.path.splitext(os.path.basename(src))[0] + ".xlsx")
    if p.returncode != 0 or not os.path.exists(out):
        return None, (p.stderr or p.stdout)[-300:]
    return out, None


# ------------------------------------------------------------------ integrity

CELL_RE = re.compile(r"^\$?([A-Za-z]{1,3})\$?(\d+)$")


def expand(range_str):
    """'A1:C3' -> set of (row, col)."""
    parts = range_str.replace("$", "").split(":")
    a = CELL_RE.match(parts[0])
    b = CELL_RE.match(parts[-1])
    if not a or not b:
        return set()
    r1, c1 = int(a.group(2)), analyze.col_num(a.group(1).upper())
    r2, c2 = int(b.group(2)), analyze.col_num(b.group(1).upper())
    return {(r, c) for r in range(min(r1, r2), max(r1, r2) + 1) for c in range(min(c1, c2), max(c1, c2) + 1)}


def nonempty_extlst(pkg):
    total = 0
    for name, part, kind in analyze.sheets(pkg):
        if part and kind == "worksheet":
            total += len(re.findall(rb"<(?:\w+:)?extLst\s*>", pkg.read(part) or b""))
    return total


def table_header_mismatch(path):
    """Excel requires a table's header cells to equal its tableColumn names; a mismatch
    triggers the 'We found a problem with some content' repair prompt."""
    try:
        import openpyxl
        wb = openpyxl.load_workbook(path)
    except Exception:  # noqa: BLE001
        return []
    bad = []
    for ws in wb.worksheets:
        for t in ws.tables.values():
            if t.headerRowCount == 0:
                continue
            cells = next(iter(ws[t.ref]), ())
            for c, col in zip(cells, t.tableColumns):
                if c.value is not None and str(c.value) != col.name:
                    bad.append(f"{ws.title}!{c.coordinate}={c.value!r} vs {t.name}[{col.name}]")
    return bad


def integrity(orig, out, allowed=None):
    """What did the edit break or lose outside the cells the task allowed to change?

    allowed: {sheet_name: set((row, col))} or {sheet_name: "*"} (whole sheet may change).
    Returns a dict; `clean` is True when nothing was lost or damaged.
    """
    allowed = allowed or {}
    try:
        o, n = analyze.Pkg(orig), analyze.Pkg(out)
    except Exception as e:  # noqa: BLE001
        return {"clean": False, "validZip": False, "error": str(e)[:200]}
    op, np_ = {p.lower(): p for p in o.parts()}, {p.lower() for p in n.parts()}
    # calcChain is a cache; sharedStrings may legitimately go when strings are written inline.
    lost = sorted(p for l, p in op.items() if l not in np_ and not l.endswith(("calcchain.xml", "sharedstrings.xml")))
    fo, fn = analyze.features(o, analyze.sheets(o)), analyze.features(n, analyze.sheets(n))
    # Empty <extLst/> carries nothing: count only non-empty extension lists.
    fo["extLst"], fn["extLst"] = nonempty_extlst(o), nonempty_extlst(n)
    flost = {k: fo[k] - fn.get(k, 0) for k in fo if fo[k] > fn.get(k, 0)}
    if "comments" not in flost:  # comment parts renamed (comments1.xml -> comments/comment1.xml) are not lost
        lost = [p for p in lost if not re.search(r"comments?\d*\.xml$|/comments/|vmlDrawing|commentsDrawing", p, re.I)]
    integ = analyze.integrity(n)
    integ["tableHeaderMismatch"] = table_header_mismatch(out)
    # Only count damage the edit introduced: problems already in the input (e.g. SSB 41589 ships
    # [trash]/*.dat parts with no content type) are not the agent's doing.
    pre = analyze.integrity(o)
    pre["tableHeaderMismatch"] = table_header_mismatch(orig)
    integ = {k: [x for x in v if x not in (pre.get(k) or [])] if isinstance(v, list) else v for k, v in integ.items()}
    broken = {k: v for k, v in integ.items() if v}
    osst, nsst = analyze.shared_strings(o), analyze.shared_strings(n)
    ost, nst = analyze.style_table(o), analyze.style_table(n)
    nmap = {name: part for name, part, kind in analyze.sheets(n) if kind == "worksheet"}
    tot = {"valueLost": 0, "valueChanged": 0, "formulaLost": 0, "styleChanged": 0, "sheetsMissing": 0, "cells": 0}
    for name, part, kind in analyze.sheets(o):
        if kind != "worksheet" or not part or allowed.get(name) == "*":
            continue
        od = o.read(part)
        if od is None:
            continue
        if name not in nmap:
            tot["sheetsMissing"] += 1
            continue
        r = analyze.compare_sheet(od, n.read(nmap[name]) or b"", osst, nsst, ost, nst, frozenset(allowed.get(name, ())))
        for k in ("valueLost", "valueChanged", "formulaLost", "styleChanged", "cells"):
            tot[k] += r[k]
    names_lost = sorted(analyze.vocabulary(o) - analyze.vocabulary(n))
    collateral = tot["valueLost"] + tot["valueChanged"] + tot["formulaLost"] + tot["sheetsMissing"]
    return {
        "clean": not lost and not flost and not broken and collateral == 0 and tot["styleChanged"] == 0,
        "validZip": True,
        "lostParts": lost,
        "featuresLost": flost,
        "broken": {k: v[:5] for k, v in broken.items()},
        "collateralCells": collateral,
        "stylesChanged": tot["styleChanged"],
        "detail": tot,
        "xmlNamesLost": names_lost[:30],
        "identicalParts": sum(1 for l, p in op.items() if l in np_ and o.read(p) == n.read(p)),
        "partsOrig": len(op),
    }
