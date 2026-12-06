#!/usr/bin/env python3
"""Unprompted pick-up eval: fresh `claude -p` sessions with vague spreadsheet prompts that never name xle.

usage: python3 scripts/eval/pickup.py ARM PLUGIN_DIR REPS [prompt ids...]

PLUGIN_DIR is a plugin tree (this checkout, or a copy of it at another commit). Each run gets
a fresh copy of the fixtures (built from docs/samples) in $RUNROOT/ARM/PROMPT-N/, a neutral
path; uses your normal Claude Code login; turns an installed xle@xle off for that session only
(--settings, nothing is written to ~/.claude); and loads PLUGIN_DIR with --plugin-dir, with the
engine from bindings/node (build it first: cd bindings/node && npm ci && npm run build) and a
fresh welcome marker. It records whether the agent used xle (MCP tools, the skill or the CLI),
detoured through Python/openpyxl or unzip, succeeded (checked on the files or the answer), and
showed the first-run welcome. Results: $RUNROOT/ARM.json. See docs/first-run-walkthrough.md.
"""
import json, os, re, shutil, subprocess, sys, tempfile, time, glob
from concurrent.futures import ThreadPoolExecutor

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
XLE = f'{REPO}/target/release/xle'
ROOT = os.environ.get('RUNROOT', os.path.join(tempfile.gettempdir(), 'sheets-eval'))  # no hint of xle in the cwd
PROMPTS = {
    'fix': 'fix the totals in {D}/budget.xlsx',
    'q3': 'add a Q3 column to this report: {D}/report.xlsx',
    'what': "what's in this spreadsheet? {D}/monthly-report.xlsx",
    'chart': 'make a chart of sales by month in {D}/sales.xlsx',
    'compare': 'compare these two versions: {D}/price-list-v1.xlsx and {D}/price-list-v2.xlsx',
}


def fixtures():
    """Sample workbooks the prompts refer to, built once from docs/samples with the xle CLI."""
    F = f'{ROOT}/fixtures'
    if os.path.exists(f'{F}/report.xlsx'):
        return F
    os.makedirs(F, exist_ok=True)
    samples = f'{REPO}/docs/samples'
    shutil.copy(f'{samples}/budget-with-mistakes.xlsx', f'{F}/budget.xlsx')
    for f in ('monthly-report.xlsx', 'price-list-v1.xlsx', 'price-list-v2.xlsx'):
        shutil.copy(f'{samples}/{f}', F)
    subprocess.run([XLE, 'import', f'{samples}/sales-2026-q3.csv', '-o', f'{F}/sales.xlsx', '--header'], check=True, capture_output=True)
    r = f'{F}/report.xlsx'
    for cmd in (['new', r, '--sheets', 'Report', 'Report!A1=Region', 'Report!B1=Q1', 'Report!C1=Q2', 'Report!D1=Total',
                 'Report!A2:A5=["North","South","East","West"]', 'Report!B2:B5=[12000,9500,14100,8700]',
                 'Report!C2:C5=[13400,9900,13800,9100]', 'Report!D2:D5==SUM(B2:C2)', 'Report!A6=Total', 'Report!B6:D6==SUM(B2:B5)'],
                ['style', r, '--in-place', 'Report!A1:D1', '--bold', '--fill', 'lightgray'],
                ['chart', r, '--in-place', 'Report!A1:C5', '--type', 'column', '--title', 'Sales by region', '--at', 'Report!F2']):
        subprocess.run([XLE, *cmd], check=True, capture_output=True)
    return F


def xle(*a):
    return subprocess.run([XLE, *a], capture_output=True, text=True).stdout


def books(D, stem):
    return [f for f in glob.glob(f'{D}/**/*.xlsx', recursive=True) if os.path.basename(f).startswith(stem)]


def check(pid, D, text):
    t = text.lower()
    if pid == 'fix':
        for f in books(D, 'budget'):
            out = xle('read', f, 'Budget!E9', '--formulas') + xle('read', f, 'Budget!F4', '--formulas')
            if re.search(r'E2:E8|SUM\(E\d+:E8\)', out) and re.search(r'=\s*SUM\(B4', out):
                return True
        return False
    if pid == 'q3':
        for f in books(D, 'report'):
            s = xle('summary', f)
            row1 = xle('read', f, 'Report!A1:H1')
            if 'Q3' in row1 and '1 charts' in s:
                return True
        return False
    if pid == 'what':
        return 'chart' in t and 'summary' in t and 'data' in t
    if pid == 'chart':
        return any(re.search(r'[1-9]\d* charts?', xle('summary', f)) for f in books(D, 'sales'))
    if pid == 'compare':
        return ('a-150' in t or 'drawer' in t) and ('84' in t) and ('12%' in t or '0.12' in t)


def classify(events):
    used_xle = used_other = False
    first = None
    tools = []
    for e in events:
        if e.get('type') != 'assistant':
            continue
        for c in e['message'].get('content', []):
            if c.get('type') != 'tool_use':
                continue
            n, i = c['name'], c.get('input', {})
            tag = None
            if n.startswith('mcp__plugin_xle_xle__'):
                tag = 'xle-mcp'
            elif n == 'Skill':
                sk = i.get('skill', '')
                tag = 'xle-skill' if sk.startswith('xle') else f'skill:{sk}'
            elif n == 'Bash':
                cmd = i.get('command', '')
                if re.search(r'(^|[\s;&|/])xle\s', cmd):
                    tag = 'xle-cli'
                elif re.search(r'openpyxl|pandas|xlsxwriter|python', cmd):
                    tag = 'python'
                elif re.search(r'unzip|zipinfo', cmd):
                    tag = 'unzip'
            elif n == 'ToolSearch':
                tag = 'toolsearch:' + i.get('query', '')[:40]
            tools.append(tag or n)
            if tag and tag.startswith('xle'):
                used_xle = True
                first = first or 'xle'
            elif tag in ('python', 'unzip') or (tag or '').startswith('skill:'):
                used_other = True
                first = first or tag
    return used_xle, used_other, first, tools


def run(arm, plugin_dir, pid, n):
    D = f'{ROOT}/{arm}/{pid}-{n}'
    shutil.rmtree(D, ignore_errors=True)
    shutil.copytree(fixtures(), D)
    prompt = PROMPTS[pid].format(D=D)
    env = {**os.environ, 'XLE_NODE': f'{REPO}/bindings/node', 'XLE_WELCOME_DIR': f'{D}.state'}
    env.pop('CLAUDECODE', None)
    t0 = time.time()
    with open(f'{D}.jsonl', 'w') as out:
        try:
            subprocess.run(['claude', '-p', prompt, '--plugin-dir', plugin_dir,
                            '--settings', '{"enabledPlugins":{"xle@xle":false}}',
                            '--permission-mode', 'bypassPermissions',
                            '--output-format', 'stream-json', '--verbose'],
                           cwd=D, env=env, stdout=out, stderr=subprocess.STDOUT, timeout=600)
        except subprocess.TimeoutExpired:
            pass
    secs = time.time() - t0
    events = []
    for l in open(f'{D}.jsonl'):
        try:
            events.append(json.loads(l))
        except Exception:
            pass
    text = ''.join(e.get('result', '') for e in events if e.get('type') == 'result')
    used_xle, used_other, first, tools = classify(events)
    ok = bool(check(pid, D, text))
    welcome = '/xle:demo' in text or any(e.get('subtype') == 'informational' and 'Welcome to xle' in e.get('content', '') for e in events)
    r = dict(arm=arm, prompt=pid, n=n, xle=used_xle, other=used_other, first=first, ok=ok, secs=round(secs), welcome=welcome,
             tools=tools, answer=text[-600:])
    print(json.dumps({k: r[k] for k in ('arm', 'prompt', 'n', 'xle', 'other', 'first', 'ok', 'secs', 'welcome')}), flush=True)
    return r


if __name__ == '__main__':
    arm, plugin_dir, reps = sys.argv[1], sys.argv[2], int(sys.argv[3])
    pids = sys.argv[4:] or list(PROMPTS)
    jobs = [(p, n) for n in range(1, reps + 1) for p in pids]
    with ThreadPoolExecutor(5) as ex:
        res = list(ex.map(lambda j: run(arm, plugin_dir, *j), jobs))
    with open(f'{ROOT}/{arm}.json', 'w') as f:
        json.dump(res, f, indent=1)
    for p in pids:
        rs = [r for r in res if r['prompt'] == p]
        print(f"{p:8} xle {sum(r['xle'] for r in rs)}/{len(rs)}  ok {sum(r['ok'] for r in rs)}/{len(rs)}  "
              f"other {sum(r['other'] for r in rs)}  welcome {sum(r['welcome'] for r in rs)}  median {sorted(r['secs'] for r in rs)[len(rs)//2]}s")
    print(f"ALL xle {sum(r['xle'] for r in res)}/{len(res)} ok {sum(r['ok'] for r in res)}/{len(res)}")
