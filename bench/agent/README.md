# Agent eval harness

Claude Code (`claude -p`, headless) solves spreadsheet tasks in several arms, with the same model and the same prompt:

| Arm | Toolbox |
|---|---|
| **A**, "usual way" | Bash/Read/Write/Edit with a Python that has openpyxl + pandas; no hint |
| **B**, xle | the `xle` CLI on PATH + `skills/xle/SKILL.md` appended to the system prompt; every interpreter and zip tool (python, perl, node, unzip, tar, soffice, …) is denied, so the work goes through `xle` |

Arms C/D/E are the other open-source Excel tools agents use. Each gets the same sandbox style as arm B: its tool only, the same Bash deny-list for every other interpreter and zip tool, and one line in the system prompt naming the toolbox:

| Arm | Toolbox | Licence |
|---|---|---|
| **C** | [haris-musa/excel-mcp-server](https://github.com/haris-musa/excel-mcp-server) 2.3.8 (PyPI), MCP stdio, 46 tools, openpyxl + its own formula engine | MIT |
| **D** | [negokaz/excel-mcp-server](https://github.com/negokaz/excel-mcp-server) 0.12.0 (npm, Go/excelize binary), MCP stdio, 6 tools | MIT |
| **E** | Node.js + [exceljs](https://github.com/exceljs/exceljs) 4.4.0 on `NODE_PATH`; `node` is the only interpreter allowed | MIT |

`run_arms.sh` runs C/D/E (dev x2, then held-out x1). It first waits until no `claude -p` has run for 30 minutes (`wait_quiet.sh`), so it does not compete with another eval for the subscription.

All arms run with no user/project settings, no MCP servers, no skills, in a temp folder outside this repo.
Results, the findings and the full-run estimate: [docs/agent-eval.md](../../docs/agent-eval.md).

Each output is scored twice:

1. **The benchmark's own checker.** SpreadsheetBench Verified: answer cells compared after a LibreOffice recalc, using our re-implementation of the upstream rule (upstream code has no licence). Tickmark: its own evaluator, which checks values, formulas and traceability, then perturbs the inputs.
2. **Our integrity check** (`lib.integrity`, built on `bench/analyze.py`). It looks for lost parts and features (charts, pivots, VBA, CF, DV, non-empty extLst, …), broken XML/rels, table header vs tableColumn mismatches, and cells or styles changed *outside* the cells the task may change. LibreOffice must open the file.

```sh
./fetch.sh                                   # SSB Verified, Tickmark (pinned), arm A venv, harness venv, xle
python3 split.py                             # only if splits.json is missing (it is committed)
PY=.cache/harness/bin/python
$PY run.py --bench ssbv --split dev --limit 30 --run-id pilot     # arms A,B; --jobs 4; resumable
$PY run.py --bench tickmark --split dev --run-id pilot
$PY run.py --bench own --run-id pilot                              # our 16 integrity tasks (own_tasks.py)
$PY run.py --bench ssb2 --split dev --run-id r3                    # SpreadsheetBench 2: the 30-task dev run list (ssb2.py)
$PY ssb2_selftest.py                                               # SSB2 checker self-test: golden passes, input fails (no agent)
$PY audit_check.py                                                 # `xle audit` recall/noise on SSB2 Debugging dev (no agent)
$PY run.py --bench ssbv --run-id pilot --rescore                   # re-score saved outputs, no agent calls
./run_ssbvo.sh ssbvo-sonnet sonnet .cache/frozen/base                # SSB Verified, all 400, upstream's own checker + prompt (docs/ssb-v1-official.md)
python3 report.py pilot                                            # markdown tables + results/pilot/summary.json
./run_heldout.sh && python3 heldout_report.py ho-rep1 ho-rep2 ho-rep3   # held-out, 3 repeats (docs/benchmark-results.md)
```

**Dev vs held-out.** `splits.json` is frozen. SpreadsheetBench 2: 78 dev (30 run each round), 219 held-out, 24 Visualization unscored (needs a paid VLM judge); see `ssb2.py`. SSB Verified has 100 dev and 300 held-out tasks, assigned by a salted sha256. Tickmark's held-out set is its 12-case public leaderboard set, and the other 23 cases are dev. Debug and tune on dev only. `--split heldout` refuses to run without `--i-am-reporting`. Use it for a reported number, and do not read those transcripts.

Requirements: LibreOffice (`soffice`), `uv`, Rust toolchain, and a logged-in `claude` CLI. Agent runs are billed to that account.

`arms_compare.py` puts arms from different runs in one table (correct / files undamaged / time), e.g. `python3 arms_compare.py A=r1-rep1,r1-rep2 B=r2-rep1,r2-rep2 C,D,E=arms-rep1,arms-rep2`. Results: [docs/agent-eval-arms.md](../../docs/agent-eval-arms.md).
