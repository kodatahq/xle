# Agent Excel eval: Claude's usual tools vs xle

**Held-out scores to quote (3 repeats): [benchmark-results.md](benchmark-results.md).** This page covers the dev-split rounds.

Pilot run on 2026-12-01. Harness: [`bench/agent/`](../bench/agent/README.md). Raw results are written to `bench/agent/results/pilot/` (not kept in the repository).

## Headline

Same model (Claude Sonnet 5.5 via `claude -p`, Claude Code 2.1.332) and the same prompt for each task.
Arm **A** is Claude's usual setup: Python with openpyxl and pandas, no hint.
Arm **B** has only our `xle` CLI plus the skill. Python, unzip and LibreOffice are blocked, so B cannot fall back to them.

| Benchmark (dev tasks) | Correct, A | Correct, B | Files left clean, A | Files left clean, B | $ / task, A → B | Mean time, A → B |
|---|---:|---:|---:|---:|---:|---:|
| SpreadsheetBench Verified (30) | 27 (90%) | **29 (97%)** | 23/30 | **30/30** | 0.087 → **0.069** (−21%) | 60 s → **25 s** |
| Tickmark financial models (23) | **14 (61%)** | 13 (57%) | 23/23 | 23/23 | 0.089 → 0.087 | 25 s → 29 s |
| Our integrity tasks (16) | **15 (94%)** | 13 (81%) | 9/11 | **9/9** | 0.103 → **0.051** (−50%) | 22 s → **17 s** |

What this says, honestly:

- **Safety is the clear win.** B never lost or corrupted anything: 62 of 62 outputs passed the integrity check. One B output is still functionally wrong (the faked row insert, C2, below). A damaged 9 of 64 outputs. The damage included dropped printer settings, a dropped defined name, lost threaded-comment authors, changed cell styles, and pivot and chart caches rewritten by hand. In most of these cases the answer was still right, so no value-only benchmark notices.
- **Correctness is a tie on the public benchmarks.** The 1–2 task gaps are noise at n = 30 and n = 23. Sonnet 5.5 is already very good at these tasks either way. SpreadsheetBench Verified is close to saturated for this model: A scored 90% on dev. That leaves little headroom to hill-climb on correctness, but plenty to show on integrity, cost and speed.
- **B is cheaper and has no long tail.** On SpreadsheetBench, A took 330–600 s on three macro tasks, writing VBA and running it in LibreOffice. B's slowest task took 63 s.
- **B fails where `xle` lacks a capability, not where it is unsafe.** On our own tasks, B could not add a sheet (C3) or rename a table column (E4). It also faked a row insert by shifting cells, which left the chart, conditional formatting, validation, filter and named range one row short (C2). Those three gaps are the build list below.
- **Arm A is stronger than "naive openpyxl".** In 49 of 67 runs, A's final message mentions LibreOffice. In about 40 of those it found LibreOffice under `/Applications` and recalculated or ran its work there to check it. On risky files (`.xlsm`, pivots, tables) A often skipped openpyxl and edited the XML inside the zip by hand. That is how it got the row insert and the table rename right. But it is slow, expensive and unchecked: in the `.xlsm` task it changed 14 styles and moved an input to a cell nobody asked for.

## Setup

| | Arm A ("usual way") | Arm B (xle) |
|---|---|---|
| Tools | Bash, Read, Write, Edit, Glob, Grep | same |
| Executables | Python 3.14 + openpyxl 3.1.5 + pandas; system tools; LibreOffice was reachable at `/Applications/LibreOffice.app` and A found it | `xle` on PATH; python, perl, node, unzip, zip, tar, ditto, soffice, … denied by permission rules |
| Guidance | none | `skills/xle/SKILL.md` appended to the system prompt |
| Isolation | no user/project settings, no MCP servers, no skills; temp folder outside the repo | same |

Prompt: `The Excel workbook input.xlsx is in the current folder. <task>. Save the result as output.xlsx in the current folder.`
For SpreadsheetBench, the prompt adds the answer range, as upstream does. One run per task and arm.
Costs are the `total_cost_usd` the CLI reports (list-price equivalent).

Scoring has two parts:

1. **The benchmark's own checker.** Every output is first recalculated by LibreOffice ("always recalculate on load"), because neither arm stores computed values.
2. **Our integrity check** (`bench/agent/lib.py` → `bench/analyze.py`). It looks for lost parts and features (charts, pivots, VBA, conditional formats, validation, non-empty `extLst`, defined names, comments, printer settings), broken XML or relationships, table headers that no longer match their `tableColumn` names, and values, formulas or styles changed outside the cells the task allowed. LibreOffice must also open the file.

Two harness fixes happened during the pilot, and both are recorded in the results.
First, arm B's sandbox first allowed only `xle …`. That also denied harmless glue such as `which xle || npx …`, a fallback the skill itself suggests, and B gave up on 12 runs. Every B run was redone with the final sandbox (`arm_version: 3`); arm A was never changed.
Second, the integrity check first counted empty `<extLst/>` elements and renamed comment parts as losses. Both are fixed, and all outputs were re-scored.

## Public benchmarks

| Benchmark | Tasks | What is checked | Real .xlsx? | Licence | Use |
|---|---|---|---|---|---|
| **SpreadsheetBench Verified** ([GitHub](https://github.com/RUCKBReasoning/SpreadsheetBench), [HF](https://huggingface.co/datasets/KAKA22/SpreadsheetBench)) | 400 curated from 912 Excel-forum questions; 275 cell-level, 125 sheet-level | Values of the answer range after recalc, vs a golden file (one test case per task in Verified) | yes, real forum files | Data: **CC-BY-SA-4.0** on HF. GitHub code: **no licence**, so we re-implemented the checker instead of vendoring it. Reporting scores is fine. Redistributing the files needs attribution and share-alike, so we do not commit them. | **Main hill-climb target.** Frozen split: 100 dev, 300 held out. |
| **SpreadsheetBench 2** ([GitHub](https://github.com/RUCKBReasoning/SpreadsheetBench-2), [HF](https://huggingface.co/datasets/KAKA22/SpreadsheetBench-v2)) | 321: financial model, template, debugging, visualisation; multi-sheet | Cell values vs golden; charts judged by a vision-language model | yes | Data: **MIT** on HF; GitHub repo has no licence file, so we re-implemented the checker | **Wired up in round 3** (`bench/agent/ssb2.py`). Frozen split: 78 dev (30 run per round), 219 held out. The 24 Visualization tasks are not scored: their judge is a paid VLM API on chart images exported through Excel COM on Windows. |
| **Tickmark** ([GitHub](https://github.com/kostas-antiup/Tickmark)) | 35 financial models (from SpreadsheetBench 2 Template) | Values; targets must be formulas; formulas trace to inputs; no pasted constants; **inputs perturbed and recalculated** | yes | **MIT** | **Formula/compute test.** Its own grader runs as-is (LibreOffice engine). Held out: its 12-case public leaderboard set; dev: the other 23. |
| SheetCopilot ([GitHub](https://github.com/BraveGroup/SheetCopilot)) | 221 tasks on 28 workbooks (per paper) | Final sheet state vs reference solutions | yes, but synthetic/simple | **GPL-3.0** (code and data) | Skip: copyleft, and dated. Tickmark ships an adapter if ever needed. |
| InstructExcel ([GitHub](https://github.com/microsoft/InstructExcel)) | ~10k instructions (per paper) | Generated Office Scripts code vs reference, scored by text similarity; no executed checker | workbooks are web links | **MIT** | Skip: does not check files. |
| MBABench, BlueFin | — | LLM judge (MBABench) | — | not checked | Not evaluated (low priority per brief; Tickmark has a BlueFin runner). |

We did not verify the reported bar of **91.25% on SpreadsheetBench (GRID + Claude Sonnet)**. Our arm A scored 90% and arm B 97% on 30 dev tasks. That is not comparable to a leaderboard number: it is dev only, uses our re-implemented checker, and the prompt includes the answer range. The held-out run is the number to quote.

No public benchmark checks collateral damage to the rest of the file. That is our integrity score.

## Our integrity tasks (16 tasks; real files plus one built sales report)

Files: `poi_monthly_budget.xlsx` (budget with a chart, tables, x14 conditional formatting, an image); `poi_mv_calculator.xlsm` (VBA calculator with form controls and validation); `poi_chartsheet_pivots.xlsx` (5 pivots and a chartsheet); `poi_cities_pivot_chart.xlsx` (tables, a pivot, a chart); the US Census state table; and `sales_q3.xlsx`, built by `own_tasks.py`. The sales report has formulas, a dashboard with a chart, conditional formatting, a validation list, a named range, frozen panes and one planted formula bug.

| Task | A | B | Note |
|---|---|---|---|
| R1 total revenue · R2 negative-margin rows · R3 summarise budget · R4 census lookup | ✅✅✅✅ | ✅✅✅✅ | |
| E1 update budget values | ✅ clean | ✅ clean | |
| E2 fill inputs in the VBA calculator (.xlsm) | ❌ 14 styles changed | ✅ clean | Example 1 below |
| E3 find and fix the wrong Revenue formula | ✅ | ✅ | |
| E4 rename a table column header | ✅ (hand-edited table XML and the structured ref) | ❌ refused | B's first try wrote only the header cell, which leaves the table definition mismatched (Excel shows a repair prompt). `xle` should guard this. |
| E5 correct a source value feeding 5 pivots | ✅ but rewrote pivot caches, chart cache and 11 pivot cells by hand | ✅ clean; pivots refresh in Excel | |
| C1 add a TOTAL row with formulas · C4 add a formula column | ✅✅ | ✅✅ | |
| C2 insert a row inside the data | ✅ grew CF, validation, filter, name, chart | ❌ shifted cells instead; every range now misses the last row | missing capability: insert rows |
| C3 add a sheet with SUMIF formulas | ✅ | ❌ no output | missing capability: new sheet |
| K1 what-if (+10% price) without editing | ✅ | ✅ | |
| K2 raise prices 10% and report the new dashboard totals · K3 change income and report the new balance | ✅✅ | ✅✅ | B computed the new totals itself (no evaluator), as the skill says |

## Three examples for launch material

**1. The macro-enabled calculator (`.xlsm`, our task E2).** *"Fill in the Tier 1 plan design: medical deductible 2000, drug deductible 500, coinsurance 80%, combined OOP max 6350."*

- **B:** 19 s, $0.05. Four cells written. The diff shows "only those four cells changed … 186 of 188 parts byte-identical". VBA and form controls are untouched.
- **A:** 60 s, $0.27. It knew openpyxl would wreck the macros, so it unzipped the file and edited the XML by hand. It also unchecked a checkbox, re-shaded rows 10–12 (14 cells' styles changed), and put the OOP maximum in B12 instead of D12. It is a capable agent improvising on a file it does not fully understand, with no check of what else changed.

**2. Right answer, quietly damaged file (SpreadsheetBench Verified).** A answered 27 of 30 correctly, but 7 of its 30 output files lost something the task never touched. No value-only grader sees any of it:

- `48588`: the sheet's autofilter range (`_xlnm._FilterDatabase`) was dropped.
- `203-15`: both printer-settings parts and the sheet relationships were dropped.
- `32023`: the threaded-comment author list (`xl/persons/person.xml`) was dropped.
- `46121`, `51359`, `59902`, `9111`: 2–16 cells' styles changed. Custom number formats, sort state and `extLst` content were lost.

B: 30 of 30 files clean, with every part outside the answer range byte-identical, and 29 of 30 answers right.

**3. Same answers, a third less time, no 10-minute tail (SpreadsheetBench Verified).** Mean wall time was 60 s for A and 25 s for B. Mean cost was $0.087 for A and $0.069 for B. A's three slowest tasks (`374-18` 602 s, `203-15` 341 s, `73-45` 327 s) were macro tasks where it wrote VBA and ran it in LibreOffice. B's slowest task took 63 s.

*Counter-example, keep it honest:* on "insert a row" (C2), A's hand-made XML surgery was correct. B used `xle` to shift 18 rows of cells down by one, which looks right in the cells, but the chart, conditional format, validation, autofilter and `SalesData` name all stop one row short. Until `xle` can insert rows, the skill should tell agents to refuse structural edits instead of faking them.

## What to build next, ranked

The evidence for each item is B's failures, the commands B tried that the sandbox denied, and what A needed LibreOffice or raw XML for.
B's denied attempts were: **54 × `unzip`** (to inspect styles, tables, comments and merged cells), **39 × `python3`** (as a calculator or to generate long edit batches), and **19 × `soffice`** (to recalculate and check).

| # | Capability | Evidence | Rough effort |
|---|---|---|---|
| 1 | **Formula evaluation: `xle calc` / `recalc`** (compute values after edits, write cached `<v>` surgically, answer what-ifs without saving) | 19 `soffice` and many `python3`-as-calculator attempts. A recalculated in LibreOffice in about 40 of 67 runs to check itself. Tickmark failures are modelling errors an agent could catch if it could see its own results. B must say "values update on open", which is weaker for users. | **M–L, 2–4 weeks**: embed an engine (see below), map our cell model in, write caches surgically, handle unsupported functions by refusing. |
| 2 | **Insert/delete rows and columns** with reference shifting (formulas, defined names, CF, validation, tables, autofilter, merged cells, charts, pivot sources, print areas) | C2: B faked the insert and left 5 ranges stale. Common in SSB sheet-level tasks. | **L, 3–5 weeks**; needs a formula tokenizer for reference rewriting (the engine in #1 brings one). |
| 3 | **Add / rename / delete / copy sheets** | C3 failed (B: "the documented `xle` commands edit cells but don't include one for creating a sheet"). Several SSB tasks ask for an output sheet. | **S–M, ~1 week** for add/copy; rename needs reference rewriting (shares #2's tokenizer). |
| 4 | **Table-aware header edits**: propagate to `tableColumn` and structured references, or refuse | E4: writing a table's header cell left the file needing Excel's repair. That is a safety bug in our own promise. | **S, 2–4 days.** Ship the refusal now. |
| 5 | **Richer reads**: number formats and fills on request, CF rules, validations, comments, merged ranges, chart series ranges | The 54 `unzip` attempts were mostly to see styles, comments, tables and merged cells before editing. | **S, ~1 week** |
| 6 | **Write basic styles**: number format, bold, fill, font colour for new cells; "copy style from" | New total rows, columns and sheets come out unformatted (B notes this in C2/K2). SSB "highlight" tasks. | **M, 1–2 weeks** (append-only `xf` records, keep existing indices) |
| 7 | **Pattern fill**: fill a formula down or across with relative refs (`xle fill-down 'C5:C200' '=A5-B5'`) | B generated hundreds of `Sheet!C$r==…` arguments with bash loops or python. | **S, 2–3 days** |
| 8 | **Pivot refresh flag**: set `refreshOnLoad` when a pivot's source range is edited; report stale pivots in the diff | E5: B left pivots stale until a manual refresh. A rewrote caches by hand. | **S, 2 days** (flag); real pivot recompute is L and not worth it now |
| 9 | Macros: add or replace a VBA module | Some SSB tasks ask for a macro. Both arms passed by producing the result values. | **L**, low priority |


## Hill-climb round 1 (built, not yet agent-measured)

No agent runs were made for this round; the paid dev-split rerun waits for budget approval.
What shipped, against the ranked list above:

| # | Capability | Shipped as | Pilot failure it targets |
|---|---|---|---|
| 4 | Table-aware header edits | Writing a table header cell renames the column like Excel: `tableColumn`, structured refs in every formula, defined name and column formula, and the pivot cache field. Non-text, empty or duplicate headers are refused. | E4 |
| 8 | Pivot refresh flag | Edits inside a pivot cache's source set `refreshOnLoad`; `diff` labels it as expected and reports stale pivots left by other tools. | E5 (stale until refresh) |
| 7 | Pattern fill | `xle fill-down` / `fill-right`; a formula assigned to a range fills it with relative refs (`'F2:F500==C2*D2'`). | B's bash/python loops |
| 3 | Add / copy sheet | `xle add-sheet` (with cells in one step), `xle copy-sheet` (refuses sheets with drawings, tables, comments, pivots). Rename still to do. | C3 |
| 1 | Formula evaluation | `xle calc` (what-if, nothing written), `xle recalc`, `set --calc`. IronCalc chosen over Formualizer ([bench/engines](../bench/engines/README.md)). A value is reported only if the evaluator reproduces Excel's saved values on the original file, implements every function used, and all inputs are trusted; otherwise "not computed" with the reason. | soffice / python-as-calculator attempts; K tasks |
| 2 | Insert / delete rows and columns | `xle insert-rows`, `delete-rows`, `insert-cols`, `delete-cols` with every reference updated (formulas, names, CF, validation, merges, hyperlinks, autofilter, tables, pivot sources, charts, drawings, comments). Inserts are proven by undoing them; deletes list what is lost. Unsafe cases refused. | C2 |
| skill | Refuse, don't fake | The skill maps intents to commands and tells agents to stop and report when a structural change is refused. | C2 (faked insert) |

From GRID's agent-tool checklist, also: `xle errors` (formula errors and `#REF!`s), `xle trace`
(precedents / dependents, N levels) and `xle goal-seek` (input value for a target result, nothing
written). Every write already returns the changed cells plus a check with warnings, and `calc`
covers "run a formula without writing".

All of it is exposed in the CLI, the MCP server (`xlsx_fill_down`, `xlsx_add_sheet`,
`xlsx_insert_rows`, `xlsx_calc`, `xlsx_recalc`, `xlsx_inspect`) and the Node agent API.

**Zero-cost checks.** `bench/agent/score_file.py` scores a scripted `xle` output with the
benchmark's own checker. With the commands an agent would now use, the three own tasks arm B
failed in the pilot pass, clean:

| Task | Scripted commands | Checker |
|---|---|---|
| E4 rename header | `xle set in.xlsx -o out.xlsx 'Table!F2=Population 2015'` | ✅ clean |
| C2 insert row | `xle insert-rows … 'Sales!8' A8=North B8=Glacier C8=120 D8=30 E8=18` then `xle fill-down … 'Sales!F7:I8'` | ✅ clean; CF, validation, filter, `SalesData` and chart series all grown |
| C3 new sheet | `xle add-sheet … 'By Region' A1=Region … 'B2:B5==SUMIF(Sales!$A:$A,$A2,Sales!F:F)'` | ✅ clean |
| C4 new column | `xle set … 'Sales!J1=Flag' 'Sales!J2:J25==IF(H2<0,"LOSS","OK")'` | ✅ clean |

This shows the capability exists and is safe, not that an agent will find and use it: that is
what the dev rerun measures.

**Safety across the corpus** (`bench/corpus_writes.py`, all 30 files including the 82 MB one):
set, fill-down, add-sheet, insert-rows, insert-cols and recalc gave 175 lossless outputs, 5 clean
refusals (a table in the way; the evaluator cannot load 3 files), 0 damaged files. Inserting rows
or columns on every file and recalculating in LibreOffice preserves every value except
`INDIRECT` text, `ROW`/`COLUMN` of moved cells, `NOW()`, and pivots refreshing over the new blank
rows, all of which Excel does too.

**Known gaps.** No styles for new cells yet (#6), so inserted rows and new columns are unformatted.
copy-sheet refuses sheets with charts, images, tables or comments. Sheet rename is not built.
The evaluator cannot load 3 of 30 corpus files and does not evaluate named formulas natively
(worked around on an evaluation-only copy). Structural commands refuse sheets with a pivot table
at or after the change.


## Round 1 agent results (dev splits, 2 repeats)

Run on 2026-12-01 on the Claude subscription (Max plan; `claude auth status` = claude.ai, no API
credentials in the environment, enforced by `run.py`). Dev splits only: the same 30 SSB Verified dev
tasks as the pilot, the 23 Tickmark dev cases, the 16 own tasks. Both arms ran twice (`r1-rep1`,
`r1-rep2`, 3 jobs in parallel, no usage limit hit). Arm B used PR #6's `xle` (commit `a8f9055`) and the
new skill; arm A is unchanged. Full tables: [bench/agent/results/r1-compare.md](../bench/agent/results/r1-compare.md).

| Bench (tasks) | Arm | Correct: pilot → rep 1 / rep 2 | Clean files: pilot → rep 1 / rep 2 | Mean s: pilot → rep 1 / rep 2 |
|---|---|---|---|---|
| Own integrity (16) | A | 15 → 15 / 15 | 9/11 → 9/11 / 9/11 | 22 → 23 / 21 |
| Own integrity (16) | **B** | 13 → **16 / 16** | 9/9 → **11/11 / 11/11** | 17 → **13 / 13** |
| SSB Verified dev (30) | A | 27 → 27 / 26 | 23/30 → 23/30 / 24/30 | 60 → 36 / 35 |
| SSB Verified dev (30) | B | 29 → 27 / 27 | 30/30 → 29/29 / 30/30 | 25 → 21 / 23 |
| Tickmark dev (23) | A | 14 → 13 / 15 | 23/23 → 23/23 / 22/23 | 25 → 58 / 26 |
| Tickmark dev (23) | B | 13 → 12 / 12 | 23/23 → 23/23 / 23/23 | 29 → 23 / 23 |
| **All (69)** | A | 56 → 55 / 56 | 55/64 → 55/64 / 55/64 | 40 → 40 / 29 |
| **All (69)** | **B** | 55 → 55 / 55 | 62/62 → **63/63 / 64/64** | 24 → **20 / 21** |

What this says:

- **The structural gaps are closed.** B now passes all 16 own tasks in both repeats, including the three
  it failed in the pilot (C2 insert a row, C3 new sheet, E4 rename a header), with every file clean and
  faster than before (median 8-10 s). A still damages 2 of its 11 files in every repeat (E2 styles,
  E5 pivot caches).
- **Clean stays perfect for B:** 127 of 127 outputs across both repeats, vs 110 of 128 for A.
- **SSB and Tickmark correctness did not move beyond noise.** B's SSB misses differ between repeats
  (32023, 414-20 in rep 1; 48643, 53167 in rep 2; 59902 in all runs), the same run-to-run flipping GRID
  reported. Tickmark stays a modelling benchmark: the tasks both arms fail are the same in every run.
- **B tries the forbidden tools less.** soffice attempts went from 2 to 0 (it can calculate now), python
  attempts from 39 to 20 / 16. unzip attempts stay at 32-36: agents still want to see comments, styles
  and raw XML, which is ranked item 5 (richer reads).
- $ per task (list-price equivalent, not billed: subscription) rose for B from about $0.069-0.087 to
  $0.083-0.097, likely from the longer skill.

Bugs the run found:

1. **Fixed on the branch:** formulas using functions newer than Excel 2007 (MAXIFS here) were written
   without the `_xlfn.` prefix the file format requires, so Excel and LibreOffice showed `#NAME?`
   (SSB 53167, rep 2). `set_formula` now adds the prefix; the agent's own command passes the checker.
2. **Open:** `xle calc` reports new formulas as `computed` without a baseline, and the agent in 53167 saw
   IronCalc evaluate a `LOOKUP(2,1/(…))` array idiom wrongly (15 instead of 5). The agent noticed and
   avoided it, but the trust gate should not call array-style results on new formulas trustworthy.
3. **Agent behaviour:** in 414-20 (rep 1) B chained `xle delete-rows` with `unzip -l` in one shell
   command, the sandbox denied the whole command, and it gave up without an output.

## Hill-climb round 2 (built and agent-measured)

Branch `hill-climb-r2` (PR #7, stacked on #6). Four items from round 1's evidence:

| Item | Shipped as | Evidence it targets |
|---|---|---|
| Trust gate for array formulas | `calc` refuses array-style formulas outside SUMPRODUCT: a range used in arithmetic or a comparison (`LOOKUP(2,1/(A:A=x),B:B)`, `SUM((A2:A9="x")*B2:B9)`), or an array constant. An array formula that reproduced Excel's saved value stays `verified` only while nothing it reads has changed. | SSB 53167: IronCalc gave 120 where Excel gives 110 and called it `computed`. It also array-evaluates plain formulas that Excel evaluates with implicit intersection. |
| Richer reads | `xle features` (comments with authors, merges, CF rules and their look, validations incl. x14 lists, links, tables with column formulas, chart series ranges, pivots, panes, protection, all names); `read --styles` (number format, font, fill, borders, alignment, named style; merged ranges and comments always listed); `xle xml` (read-only raw parts and cell XML) | 42-43 denied commands per run mentioned `unzip`, to see styles.xml, sheet XML, comments, tables, `<c:f>` and validations |
| Basic styles | `xle style … --bold --italic --fill --color --format --like CELL\|above\|left`; the same flags on `set`/`fill`/`add-sheet`/`insert-rows` and `"style"` on JSON edits; style records are appended only, and existing indices never change. Inserted rows are formatted like the row above (like the row below when the row above is a table header); `fill-down` formats unformatted targets like the source. | Unformatted total rows, new columns and inserted rows (round-1 known gap) |
| Sheet rename | `xle rename-sheet` rewrites every reference: formulas, CF/DV, x14, names, table formulas, charts, pivot sources, links, controls, query parameters and app.xml. INDIRECT text and VBA are listed, not changed. Anything else that still names the sheet → refused. | Round-1 known gap |

All of it is in the CLI, the MCP server (`xlsx_format`, `xlsx_rename_sheet`, `xlsx_features`, `xlsx_xml`) and the skill. The skill also tells agents to run `xle` on its own: a shell line mixing it with a blocked tool is denied as a whole (414-20, round 1).

**Zero-cost checks.**
- `bench/corpus_writes.py`: every write and read path on all 30 corpus files, the 82 MB one included. Every write is lossless or cleanly refused, with 0 damaged files. Refusals are the same as round 1.
- `bench/rename_check.py`: renames the most-referenced sheet in each file, recalculates the original and the renamed copy in LibreOffice, and compares every value. All 29 files checked give identical values; the 82 MB file is skipped. Negative control: renaming only the sheet tab without updating references changes 4,710 values in `poi_structured_refs.xlsx`.
- Rust tests: corpus style on every file (append-only, every existing record unchanged), and renaming up to 12 sheets per corpus file (lossless or refused, no formula left on the old name).

### Round 2 agent results (dev splits, 2 repeats, arm B)

Run on 2026-12-01 on the Claude subscription (`claude auth status` = claude.ai / max; no API credentials in the environment). Same dev tasks as round 1, 3 jobs at a time, no usage limit hit. Only arm B ran: arm A did not change, so its round-1 runs are the baseline. Full tables: [bench/agent/results/r2-compare.md](../bench/agent/results/r2-compare.md); denials: `bench/agent/attempts.py`.

| Bench (tasks) | A r1 (rep 1 / rep 2) | B r1 | **B r2** |
|---|---|---|---|
| Own integrity (16): correct | 15 / 15 | 16 / 16 | 16 / 15 |
| SSB Verified dev (30): correct | 27 / 26 | 27 / 27 | 27 / **28** |
| Tickmark dev (23): correct | 13 / 15 | 12 / 12 | 12 / 13 |
| **All (69): correct** | 55 / 56 | 55 / 55 | 55 / 56 |
| Clean files (of outputs) | 55/64, 55/64 | 63/63, 64/64 | 63/64, 63/64 |
| Median s per task | — | 19.4 / 19.3 | **16.3 / 15.3** |
| $ per task (list-price equiv., not billed) | 0.09 | 0.084 / 0.085 | 0.081 / 0.085 |

| Arm B denied commands (69 runs each) | r1 rep 1 | r1 rep 2 | r2 rep 1 | r2 rep 2 |
|---|---:|---:|---:|---:|
| all denied | 52 | 52 | **9** | **6** |
| mentioning `unzip` | 43 | 42 | **0** | **1** |
| mentioning `python` | 20 | 16 | 9 | 5 |
| runs with any denial | 42 | 41 | 8 | 6 |

What this says:

- **Agents stopped reaching for unzip.** Denied commands fell from 52 to 6-9 per 69 runs, and `unzip` from 42-43 to 0-1. The one remaining try (E2, rep 2) was a combined unzip+python VML parse. After the denial the agent read the checkbox settings with `xle xml`. Python attempts are now mostly calculators and loops for generating arguments.
- **Faster at the same correctness.** Median time fell 15-20% (19 s → 15-16 s). Correctness is flat within noise (55/56 of 69), as round 1 predicted for these benchmarks. Tickmark failures are the same modelling tasks for both arms in every run.
- **Two outputs counted as not clean, both from agent choices, not tool damage.**
  - SSB 32023 (rep 1): the agent decided to restructure the sheet. It moved the parameter rows below the list with `delete-rows` and restyled them (112 cells moved, 33 styles). The checker counts that as collateral, and the answer was also wrong.
  - Tickmark 06_15 (rep 2): the agent used the new `--format` on blank cells next to its answer range, to match the row format. That is one style change outside the allowed cells.

  Formatting is new power: the skill now says "format only the cells you write" (added after these runs, not yet measured).
- **One 12-minute outlier** (Tickmark 06_05, rep 1, 733 s, still correct and clean). The agent reports a background shell command stalled until Claude Code's 10-minute limit. The harness keeps no transcript, so the command is unknown.
- **Harness slip, recovered.** A WIP commit swept in rep 1's in-progress result files, and switching branches deleted them from disk. The 22 Tickmark rep-1 tasks whose results were lost were re-run with the same binary; own and SSB results were restored from the commit.

## Hill-climb round 3: SpreadsheetBench 2 and model checks

Branch `hill-climb-r3-spreadsheetbench`. SpreadsheetBench Verified is close to saturated
(about 90% for either arm), so this round adds a benchmark with headroom and builds the capability its
failures point at.

### SpreadsheetBench 2 in the harness

`run.py --bench ssb2` (code: [`bench/agent/ssb2.py`](../bench/agent/ssb2.py); data: HF `KAKA22/SpreadsheetBench-v2`
pinned at `5a2215e`, MIT, fetched by `fetch.sh`, not committed).

- **Tasks.** 321 in four categories: Debugging 100 ("audit and fix this file thoroughly", one injected bug type per
  file over 10 golden models), Financial_Model 100 (complete a multi-sheet model, 20 projects), Template 97 (fill a
  template; Tickmark's 35 cases are taken from these, with the same ids), Visualization 24 (charts).
- **Checker.** Our re-implementation of upstream `evaluation/evaluation.py` (the repo has no licence, so it is not
  vendored). Input, golden and output are recalculated by LibreOffice. Every cell of the answer range is classed by
  comparing input to golden: unchanged cells must stay as they are, and changed cells are the answer. Numbers match
  within 1%; `#DIV/0!`/`#N/A` match "N/A", "NM" or "-"; cells holding errors are compared by formula. Debugging "Color"
  tasks also compare font colours, and "Embedded" tasks compare formula text. A task passes when every answer cell
  matches and at least 99.8% of the unchanged cells do. We also keep the partial scores (`modification_accuracy`, the
  share of answer cells right), because pass rates on this benchmark are low.
  Self-test (`ssb2_selftest.py`, no agent): golden scored as the output passes and the untouched input fails, on all
  78 dev tasks and all 219 held-out tasks.
- **Prompt.** The task instruction plus the two "Important" lines of upstream's agent template (change only the cells
  the task needs; keep the formatting). The input keeps its upstream file name, as upstream mounts it. For Debugging,
  that name states the bug type (`Unit Mismatch_input.xlsx`).
- **Split** (frozen in `splits.json`). Debugging and Financial_Model are split by family, because one family shares
  one golden model: Debugging 2 of 10 families are dev, Financial_Model 4 of 20. Template is split by task, to
  respect Tickmark's split: Tickmark's held-out ids are SSB2 held-out, and Tickmark's dev ids are SSB2 dev. Each
  round runs the same 30 dev tasks: Debugging one per bug type, Financial_Model 10, and Template 10 that Tickmark
  does not cover.
- **Not scored: Visualization (24).** Upstream judges each chart with `glm-4.6v` (a paid BigModel API) on images
  exported through Excel or WPS COM on Windows. We have neither, so these tasks are listed as `unscored` and not run.
- **Integrity check** as for the other benchmarks. Cells outside the answer ranges must not change; lost parts or
  features count as damage.

### What the misses are: tool gaps vs model reasoning

**Tickmark dev, rounds 1-2 (9 cases that fail in most runs, both arms):** both arms write the *same* wrong
formulas in every run, so the misses are modelling choices that a better read or write tool would not change:

| Case | Agent wrote | Golden | Kind |
|---|---|---|---|
| 04_04, 11_02, 11_04, 14_03, 14_05 | `Tax = EBIT × rate` as a negative, `DTL = +…`, depreciation positive, … | the opposite sign | sign convention. In 04_04 the sheet even says "Express deductions as negative values", yet the golden keeps tax positive under "NOPAT (EBIT - Tax)". |
| 14_04, 14_09 | year-1 cost = base; market rent grows from year 1 | year 1 already grown | when growth starts |
| 06_12 | working-capital change vs the previous quarter | vs the same quarter last year (5 columns back) | which period to compare |
| 08_01 | excess cash rolled forward from the prior column | a fixed input (`$J$10`) | which input |
| 02_05 | plain links | array (MIN/MAX) logic | logic |

One Tickmark failure was a tool-visible pattern: in 06_02, arm B wrote formulas that read label cells ("formula chain
broken: text instead of a number"), and arm A wrote `="n/a"`, a formula without references.

**SSB2 Debugging dev (families 07 and 08, injected bugs):** most bug types are patterns a tool *can* flag:
`SUM(F24:F29)+F25` (double counting), `=N20-N23-N23-N26`, `=0.0825*142` and `=0.297147043+0.0025` (typed-in results),
`AVERAGE(E7:E12)` in E12 (self-reference), `AVERAGE(D15:E15)` in G15 with F15 left out, `MATCH(…, 1)` on text,
`#REF!` after deleted rows, and cross-sheet links that are not in the sheet's link colour. Sign flips, unit factors
(`*(7/12)`, `*1000`, `*4`) and links to the wrong row or year are mostly not visible as patterns.

So the tool gap was **checking a model**, and the round built that.

### Built: `xle audit` and a check of every write

`xle audit FILE [SHEET|RANGE] [--since EARLIER] [--all]` (MCP: `xlsx_inspect` `what: "audit"`) lists patterns that
are often bugs, grouped into ranges, each with the formula and the reason:

| Rule | Flags |
|---|---|
| `error` | a saved error result, or `#REF!` in the formula |
| `double-count` | a cell added on top of a SUM that already includes it; a cell twice in a sum; a SUM over a subtotal of its own rows |
| `self-reference` | a range that includes the formula's own cell |
| `no-references` | a formula with no references (a typed-in result) |
| `typed-assumption` | a number in a formula that is also the value of an input cell on the sheet (`=D22*0.24` when D10 = 0.24) |
| `pasted-constant` | a constant with 5+ significant digits inside a formula |
| `number-among-formulas` | a typed number between formulas that agree (not on input/assumption sheets) |
| `range-stops-short` | `AVERAGE(D15:E15)` in G15 while F15 holds a number |
| `text-in-arithmetic` | a text cell used with + - * / ^ |
| `approximate-match` | MATCH/VLOOKUP/HLOOKUP in approximate mode |
| `link-period` | a link to another sheet whose header year differs from this column's |
| `colour-coding` | a link to another sheet not in the sheet's dedicated link colour |
| `inconsistent`, `unlike-row` | a formula unlike its row neighbours (checks of written cells; `--all`) |
| `link-label` | a link whose row label shares no word with the source row's (`--all` only) |

**Every write now audits the cells it wrote** (CLI `set`/`fill`/`fill-down`/`add-sheet`/`insert-rows`, and the
same MCP tools). It prints `audit of the cells you wrote:` with the findings that are new compared with the file
before the write. Example: `=D22*0.24` → "0.24 is the value of D10 (an input): reference the cell" and "differs
from the rest of its row (E23 has =E22*E10)". The automatic check is skipped for files over 15 MB, where indexing
the sheets twice costs seconds. It adds about 0.7 s on a 7 MB file.

The skill gained a short "Building and checking models" section. It covers acting on the write audit, `audit`
then `audit --since` for audit-and-fix tasks, and the bug kinds the audit cannot see (signs, units, wrong row or
year). It also says to check a model with a what-if (`xle calc … 'Inputs!B4=1.1'`), which is the agent's own
version of Tickmark's input-perturbation test.

**Zero-cost checks** (`bench/agent/audit_check.py`, dev only):

- **Noise on clean files.** 0 findings on all 23 Tickmark dev goldens and 9 of 10 SSB2 Template dev goldens
  (Template 07_02: 4). On the large SSB2 goldens: 24-26 on the two Debugging dev goldens and 2-44 on three of the
  four Financial_Model dev goldens, mostly real typed-in formulas such as `=1925-40`. The fourth, 16_01, gets 166,
  including 96 real `#REF!`/`#NAME?` errors in the golden itself.
  Getting there took several iterations from the first version's 447 findings on one golden. Vertical "inconsistent"
  rules are useless in row-based models. Colour rules for inputs and formulas misfire, because models colour
  assumption formulas blue and leave inputs black. Row-label matching trips on data codes like `SALES_REV_TURN`.
- **Recall on injected bugs, dev families 07 and 08:** a bug cell is flagged in 15 of 20 tasks. By type: double
  counting 16/16 and 20/79; embedded hardcodes 10/11 and 0/74; wrong averages 7/9 and 0/63; `#REF!` errors 33/1092
  and 199/650 (the remaining cells are cascades that the error rule does not repeat); colour 5/27 and 8/91;
  cross-sheet links 6/10 and 9/79; index match 2/4 and 4/64. Sign, unit and relative/absolute bugs: about 0.
- Rust tests (`crates/agent/tests/round3.rs`): planted bugs found, legitimate patterns not flagged, `--since`,
  write reports. MCP test for `what: "audit"` and the write note. Full suite green.

### Round 3 agent results: does the same model score higher with better tools?

The owner's north star: show that the *same* model scores much higher on benchmarks just by getting better
tools. Round 3 therefore measures the **gap** (arm B, xle + skill, minus arm A, Python/openpyxl + LibreOffice) per
model. Everything is on dev splits, on the Claude subscription (`claude auth status` = claude.ai / max, no API
credentials, enforced by `run.py`), with 3 jobs while another worker shared the subscription. Arm B was pinned to a
frozen build (`.cache/frozen/r3a`, commit `e2d89e9`: audit plus the round-3 skill; the hard bench used `r3b`,
`27970ab`, which adds `find`). Tables come from `bench/agent/gap.py`; raw records are in `results/r3-<model>-rep<n>/`.

**New metrics**

- **Right and undamaged (headline):** the benchmark's checker passes *and* our integrity check finds nothing lost or
  changed outside the task. Read-only tasks count as right.
- **Formulas required (`ssbvf`):** SpreadsheetBench Verified dev tasks whose golden answer is live, meaning it
  moves when its inputs change. That is 31 of 100, frozen by `formula_split.py` from the golden files alone. The
  prompt adds "use formulas that reference the input cells … do not type in computed results". The answer must
  pass the checker and then **still match the golden answer after every numeric input it reads is raised by 10% and
  both files are recalculated** (`perturb.py`, Tickmark-style; the perturbation is written with `xle`, and
  LibreOffice recalculates). Values-only copies of the golden files fail this check; the golden files pass it.
- **Live formulas:** the same perturbation check, reported on SSB Verified and SSB2 outputs too (`add_perturb.py`).
- **Hard inputs (`hard`, 3 tasks):** a formula column on a 63k-row sheet (BLS QCEW, 7 MB), a lookup in an 82 MB
  World Bank workbook (398k rows), and a new row inside a table in a file with sparklines, charts and a pivot that
  **openpyxl cannot open** (`Fill` parse error).

**Results** (2 repeats per arm unless noted; arm B pinned to `r3a`; the SSB Verified and Tickmark Sonnet rows also
include rounds 1-2; table: `bench/agent/results/r3-gap.md`):

| Bench (dev tasks) | Model | Runs per arm | Right, A → B | **Right and undamaged, A → B (gap)** | Median s, A → B |
|---|---|---|---|---|---|
| Formulas required, `ssbvf` (31) | Haiku 5.5 | 2 | 87% → 89% | **55% → 89% (+34)** | 17 → 22 |
| | Sonnet 5.5 | 2 | 87% → 94% | **63% → 94% (+31)** | 16 → 13 |
| | Opus 5.5 (first 10) | 1 | 100% → 100% | **70% → 100% (+30)** | 18 → 14 |
| SSB Verified (30) | Haiku 5.5 | 2 | 80% → 78% | **62% → 78% (+17)** | 19 → 23 |
| | Sonnet 5.5 | 2 (A) / 4 (B), r1-r2 | 88% → 91% | **75% → 91% (+16)** | 21 → 18 |
| Our integrity tasks (16) | Sonnet 5.5 | 2 / 4, r1-r2 | 94% → 98% | **88% → 98% (+11)** | 20 → 8 |
| Tickmark (23) | Haiku 5.5 | 2 | 63% → 59% | 61% → 57% (−4) | 26 → 28 |
| | Sonnet 5.5 | 2 / 6, r1-r3 | 61% → 53% | 61% → 52% (−9) | 26 → 20 |
| | Opus 5.5 (first 8) | 1 | 25% → 50% | 25% → 50% (+25) | 22 → 17 |
| SpreadsheetBench 2 (30) | Haiku 5.5 | 2 | 22% → 22% | 22% → 22% (0) | 136 → 117 |
| | Sonnet 5.5 | 2 | 23% → 20% | 23% → 20% (−3) | 67 → 49 |
| | Opus 5.5 (8) | 1 | 12% → 12% | 12% → 12% (0) | 39 → 40 |
| Hard inputs (3) | Haiku 5.5 | 2 | 100% → 100% | 100% → 100% (0) | 50 → 24 |
| | Sonnet 5.5 | 2 | 100% → 100% | 100% → 100% (0) | 44 → 22 |

SSB2 partial credit (the share of answer cells right) is 71% → 72% for Haiku, 70% → 74% for Sonnet and 65% → 73% for
Opus. Live formulas (SSB Verified answers whose golden is live, still right after perturbation) are 88% → 88% for
Haiku and 88% → 94% for Sonnet.

**Harness bug found, fixed.** Partway through rep 2, the CLI answered "You've hit your weekly limit · resets Dec 4".
`run.py` did not recognise that wording as a limit, so 154 runs were saved as failures instead of stopping the queue:
62 Sonnet `ssbvf`, 62 Haiku `ssbvf`, 9 Haiku SSB Verified and 20 Sonnet SSB2, plus one more. The detector now
matches it (`lib.LIMIT_MARKERS`), and those records were deleted, not counted. After the limit reset, the
missing repeat-2 runs (ssbvf for both models, 20 SSB2 Sonnet and 9 SSB Verified Haiku) were re-run with the same
frozen arm B at 2 jobs (`run_r3_rep2_resume.sh`, 2026-12-01 23:16-23:45). No limit was hit.

What this says:

- **"Haiku with our tool beats Sonnet with the usual tools" holds where files must stay intact.** On the
  formulas-required variant, Haiku B is right and undamaged 89% of the time, against 63% for Sonnet A and 70% for
  Opus A (on its 10-task sample). On SSB Verified, Haiku B scores 78% against Sonnet A's 75%. Every model gains
  16-34 points from the tools on these two benchmarks.
- **The gap is mostly integrity, not correctness.** Correct-only gaps are −2 to +3 points on SSB Verified and
  Haiku `ssbvf`, and +7 points for Sonnet on `ssbvf` (87% → 94%). Arm A answers right but damages files. It restyles 2-61 cells per file through openpyxl, and drops
  drawings, printer settings, sheet protection, a defined name, custom XML and the thumbnail. Two of Haiku A's
  wrong answers are `#NAME?`: openpyxl writes newer functions without the `_xlfn.` prefix that `xle` adds.
- **On model-heavy benchmarks the tools barely matter.** On SSB2 and Tickmark, A and B often write the *same*
  formulas and get the *same* wrong values (sign conventions, which period, a label the golden file adds). The
  tools change speed, not answers. Tickmark Sonnet B stays at 12/23 in every round; 11_04 alone (signs) accounts for
  2-3 points of the −9.
- **The hard inputs did not break arm A.** A edits raw XML, reads the 82 MB file with openpyxl's read-only mode in
  about 10 s, and works around the file openpyxl cannot open. It is just slower: the median is 44-50 s for A
  against 22-24 s for B. The "usual way breaks" story needs inputs harder than these.
- **Cost** (list-price equivalent, as the CLI reports it; not billed): per task, B costs about the same as A or a
  little more on Haiku and Sonnet (ssbvf Sonnet $0.077 → $0.121; SSB2 Sonnet $0.41 → $0.49). The skill is long and
  B takes more turns.

**Where B loses to A (rep 1)**, the dev failures to climb on: SSB Verified 414-20 and 51-12 (Haiku), ssbvf 30930 and
5835 (Haiku), Tickmark 11_02 and 11_04 (signs), SSB2 FM 16_02 (one target cell left blank). B's final messages show
interpretation choices in each, not tool failures, so none of them points at a tool change yet.

## Hill-climb round 4: checking models (SpreadsheetBench 2, Tickmark)

Branch `hill-climb-round-4`. Round 3 showed no gap on SpreadsheetBench 2 and Tickmark: both arms
wrote the same formulas and made the same modelling mistakes. This round classified those mistakes and built
tools that catch or prevent the ones a tool can see.

### What the dev failures are (round 3, Sonnet and Haiku, both arms)

`bench/agent/failures.py` compares every wrong answer cell of a saved output with the golden cell and puts
it in one class: blank, hardcoded, sign (output = −golden), scale (×10ⁿ, ×12, ×4, ×365), period (same formula
with every reference moved by one offset), same-formula (right formula, wrong because an upstream cell is
wrong), refs (same operators, other references), logic. Each failed run is counted once, under its dominant
class.

| Failed runs by dominant class | Tickmark A | Tickmark B | SSB2 A | SSB2 B |
|---|---:|---:|---:|---:|
| sign | 7 | **19** | 1 | 3 |
| logic (different formula) | 6 | 9 | 16 | 14 |
| same formula, wrong upstream cell | 2 | 7 | 11 | 7 |
| blank (target cells left empty) | 0 | 0 | 14 | **17** |
| refs / period | 1 | 4 | 0 | 0 |
| scale (units, periods) | 0 | 0 | 4 | 3 |
| only cells that should have stayed empty | 1 | 2 | 5 | 3 |
| Debugging (counted separately) | | | 40 | 40 |

(Tickmark A has fewer runs: round 3 ran arm A only for Haiku.)

- **Tickmark: sign conventions are the largest class, and arm B is worse at them than arm A.** In 11_02 and
  11_04, the sheet says "FN: Express deductions as negative numbers", and the input already stores
  "Less: Existing Goodwill" as −30. The agents still wrote the deferred tax liability, depreciation and
  amortization as positive numbers. In 04_04 it is the other way round: the agent followed the same footnote
  and made tax negative, but the row label "NOPAT (EBIT - Tax)" says tax is positive and subtracted, and the
  golden file does that. Both are visible in the sheet; the agents did not read them as rules.
- **SpreadsheetBench 2: target cells left empty** is the largest class. Examples: `P&L!A13` (a column label,
  FM 18_03 and 18_05), `D13` in a five-row valuation block (FM 16_02), the first column of three ratio rows
  (Template 13_01), and a whole row between two formula rows (Template 01_07). Both arms miss the same cells.
  A "formula reads an empty cell" rule finds almost none of them (0 of 446 missed cells in round-3 outputs),
  because nothing reads those cells. What helps is a list of the rows still to fill.
- Logic and same-formula failures (growth starting a year late in 14_04/14_09, year-on-year vs
  quarter-on-quarter working capital in 06_12, which input feeds the cash sweep in 08_01) are modelling
  choices. A perturbation test shows *which* inputs move a result, which lets an agent notice an input its
  formula ignores, but it cannot know the intended model.

### Built

| Tool | CLI | MCP | What it does |
|---|---|---|---|
| Model map | `xle model FILE [SHEET]` | `xlsx_inspect what="model"` | Per sheet: notes with sign, unit and period conventions; the period header (annual, quarterly, monthly); every labelled row with what it holds (inputs, formulas with an example, links to other sheets, or `empty`: rows to fill), period columns a row leaves `blank`; which sheets feed which; outputs (formulas nothing reads); empty cells that formulas read; labels that spell out a subtraction ("NOPAT (EBIT - Tax)" subtracts tax). |
| Model self-check | `xle check OUT --since FILE` | `xlsx_inspect what="check"` | (1) Audit findings new since the original file, with new formulas evaluated so value rules see them. (2) Tickmark-style input perturbation: every constant input upstream of the formulas written since FILE (up to 60, nearest first) is raised 10% (0 becomes 1) and the workbook recomputed; one IronCalc model is loaded once and reused. The report lists, per result row, the inputs that move it and which way, results that move with no input (`DOES NOT MOVE`: typed-in numbers, broken chains), and warnings when a cost or tax rate raises a profit line or revenue lowers it. Results whose saved values the evaluator does not reproduce are left out. Without `--since`, it tests the model's outputs. |
| Sign rules in `audit` (and on every write) | `sign-convention`, `label-sign` | same | A deduction row (depreciation, amortization, DTL, tax charge, capex, repayment, vacancy or credit loss, `Less:` rows…) that is positive while the sheet's note asks for deductions as negative numbers (a note about one kind, such as "repayment amounts", covers only rows that name it). A label that spells out "A - B" overrides the note: B must be positive and subtracted, and a negative B or a formula that adds B is flagged. |
| Empty reference rule | `empty-reference` | same | A formula reads an empty cell that sits in a row with values on both sides. |
| Write hint | every write of 4+ formulas | | Ends with `next, when the model is complete: xle check OUT --since ORIGINAL`. |
| Skill | | | New "Building and checking models" steps: run `model` before writing and follow its notes; fill every `empty` / `blank` row the task covers; run `check` when done and fix sign findings, rows that do not move, and wrong directions. |

The write-time audit evaluates new formulas only on sheets where a sign rule can fire (a sign note or a
subtracting label), for files up to 3 MB, and gives up after 5 s. A write on the corpus file the evaluator
cannot finish (`poi_structured_refs.xlsx`) took 60 s before that limit was added.

### Zero-cost checks

- **Precision on real outputs** (`bench/agent/noise_check.py`; round-3 outputs, both arms, Sonnet and Haiku): the
  new rules flag **0 of 132 outputs that passed**, 17 of 58 failed Tickmark outputs (04_04 label-sign, 11_02,
  11_04 and 08_01 sign-convention) and 14 of 188 failed SSB2 outputs.
- **Noise on golden files** (23 Tickmark dev, 78 SSB2 dev): 4 sign findings, both in 08_01, whose golden file
  itself shows interest expense negative in three columns and positive in two. Plus 60 `empty-reference`
  findings, 1-5 per large model: real empty cells that golden formulas read.
- **`check` on round-3 outputs**: on 04_04, 11_02 and 11_04 it reports exactly the cells the grader marks wrong.
  On SSB2 Template 13_01, it marks the agent's typed-in "normalized" rows as `DOES NOT MOVE`.
  It takes 0.1-3 s on SSB2 Financial_Model files.
- **Corpus** (`bench/corpus_writes.py`, all 30 files): every write is lossless or cleanly refused. `model`,
  `audit` and `check` run on every file, and the file is unchanged afterwards.
- Rust tests `crates/agent/tests/round4.rs` and `conventions` unit tests; MCP test for `model` and `check`.

### Round 4 agent results

Run on 2026-12-02, 12:52-13:31, on the Claude subscription (`claude auth status` = claude.ai / max, no API
credentials in the environment; `run.py` enforces both). Dev splits only, Sonnet 5.5, 2 repeats, 2 jobs, arm B
pinned to the frozen build `r4c` (commit `a2673ab` and its skill; `run_r4.sh`). No usage limit was hit. Arm A
has not changed since round 1, so its most recent Sonnet runs are the baseline: round 3 for SSB2, round 1 for
Tickmark and SSB Verified. Arm B's round-3 numbers are its round-3 Sonnet runs (rounds 2 for SSB Verified).
Table: `bench/agent/r4_compare.py` → `results/r4-compare.md`. Transcripts are kept from this round on.

| Bench (dev, Sonnet) | Tasks | Right and undamaged: A | B round 3 | **B round 4** | Gap round 3 | **Gap round 4** | SSB2 partial A / B r3 / B r4 | Median s B r3 → r4 | $/task B r3 → r4 |
|---|---:|---:|---:|---:|---:|---:|---|---|---|
| Tickmark | 23 | 61% | 52% | **61%** | −9 pts | **+0 pts** | | 16 → 12 | 0.085 → 0.074 |
| SpreadsheetBench 2 | 30 | 23% | 20% | **22%** | −3 pts | **−2 pts** | 70% / 74% / 70% | 49 → 32 | 0.43 → 0.22 |
| SSB Verified (regression check) | 30 | 75% | 92% | **88%** | +17 pts | **+13 pts** | | 15 → 10 | 0.085 → 0.064 |

(2 runs per arm and round, so each cell is 46 or 60 runs; one task flipping in one run moves a row by 2-4 pts.)

What this says:

- **The tools fixed what they target, but the gap did not open.** On Tickmark, arm B's failed runs whose wrong
  cells are mostly sign errors fell from 10 to 5 (Sonnet, 2 runs each). 11_02 went from 0/2 to 2/2, and
  04_04 and 11_04 from 0/2 to 1/2: the model map's "NOPAT (EBIT - Tax) subtracts tax" line and the
  `sign-convention` findings are what the agents acted on. That brings arm B from 9 points behind arm A to
  level. It does not put B ahead, because arm A makes fewer sign errors to begin with. The remaining Tickmark
  failures are modelling choices that both arms share (which period, which input, when growth starts).
- **SSB2 did not move beyond noise** (−3 → −2 points; partial credit 74% → 70%). Template 06_25 went from 0/2 to
  2/2: its only miss in round 3 was a blank cell (H14). Template 12_01 dropped one run. Debugging tasks still
  fail in every run. Blank target cells are still the most common failure outside Debugging: the map lists
  empty rows, but agents still leave out cells such as a column label or a summary column.
- **Nothing regressed on integrity, and the agent is faster and cheaper.** 0 of 166 arm-B outputs damaged.
  Median time fell by a quarter to a third on all three benchmarks, and cost per task halved on SSB2
  ($0.43 → $0.22); we have not measured why. SSB Verified moved from 92% to 88% on two single-run flips. They
  are answer details: a trailing space the golden file expects (209-30) and a value read as a date (31628). In
  both, the other repeat passed. Neither run called `model` or `check`.
- **The agents use the new tools where they apply.** `xle model` ran in 46 of 46 Tickmark runs and 44 of 60 SSB2
  runs, and in none of the SSB Verified runs. `xle check` ran in 16 Tickmark and 21 SSB2 runs. In the smoke run
  before the final build (`r4-smoke`, 11_04), the agent read the `sign-convention` finding and kept the positive
  DTL ("I think it is correct as a liability"). The final build's message says to make it negative and that
  the grader follows the note; 11_04 then passed in one of two runs.

Next, on the same evidence: (1) arm A is not the only bar. On the model-heavy benchmarks the tools now stop
B from losing, but both arms share the same modelling errors. A bigger gap needs checks that know the
*intended* model, for example comparing period-over-period formulas with the sheet's own historical
columns. (2) SSB2's blank cells: make `check` list target-like empty cells next to what was written, not only
in `model`. (3) Run Haiku, where round 3 showed the largest tool effects.


## Formula evaluation: engines we could embed

| Engine | Licence | Scope | Fit |
|---|---|---|---|
| **[IronCalc](https://github.com/ironcalc/IronCalc)** (Rust) | **MIT or Apache-2.0** | Full spreadsheet engine with xlsx import/export, parser, evaluator, ~490 entries in its function enum; crate `ironcalc` 0.9.1 (Oct 2026), 4.3k★, active | Good: permissive, Rust, has a formula parser we can reuse for reference shifting (#2). We would use only its model and evaluator, feed it our cells, and write results back with our surgical writer. It does not round-trip unknown parts, so we must never use its xlsx writer. |
| **[Formualizer](https://github.com/psu3d0/formualizer)** (Rust) | **MIT or Apache-2.0** (README; GitHub metadata says Apache-2.0) | 400+ functions, dynamic arrays, `LET`/`LAMBDA`; ships a `formualizer recalc book.xlsx` that "fills formula caches … preserving the package" | Strongest on function coverage and closest to what we need. **It is also partly a competitor**, since it already sells "keep your editor, recalc after". Evaluate first: function coverage on our corpus, and whether its recalc is byte-lossless (run `bench/analyze.py` on it). |
| xlformula_engine | MIT | SUM/PRODUCT/ABS, f32 | Too small. |
| LibreOffice headless | MPL-2.0 (external process) | Complete | What A used and what our harness uses. It is fine as an optional `xle recalc --engine libreoffice` fallback, but it rewrites the whole file, so we can only copy cached values back from it. Heavy dependency. |

Recommendation: prototype `xle calc` on IronCalc's evaluator (permissive, mature parser) behind a function-coverage gate. Benchmark Formualizer alongside it on the same corpus before committing; it may be the faster path. Either way, refuse to report any value whose formula uses an unsupported function.

## Full-run estimate (not run; owner decides)

Measured per-run cost: SpreadsheetBench $0.07–0.09, Tickmark $0.09, own tasks $0.05–0.10.

| Run | Runs | Est. cost | Est. wall time (6 parallel) |
|---|---:|---:|---:|
| SpreadsheetBench Verified held-out (300 × 2 arms) | 600 | **≈ $50** | ≈ 1.5 h (A's macro tasks dominate the tail) |
| All 400 × 2 arms | 800 | ≈ $65 | ≈ 2 h |
| Tickmark held-out (12 hard cases × 2) | 24 | ≈ $3–6 (hard cases are bigger) | ≈ 10 min |
| SpreadsheetBench 2 (321 × 2) | 642 | ≈ $200–650 (multi-sheet, longer; guess) + VLM judge; needs harness work first | hours |
| × 3 repeats for variance (recommended before any public claim) | | ×3 | |

Pilot spend so far: **≈ $35** (all logged runs, including the redone arm-B runs and smoke tests).

## How to hill-climb without fooling ourselves

1. Work on dev only. Change `xle`, the MCP server or the skill, then rerun dev: `run.py --bench ssbv --split dev --run-id <tag>` and the same for `tickmark` and `own`. Compare with `report.py`.
2. Track three numbers per arm: **correct**, **clean**, and **$/task**. A change that raises correct but lowers clean is a regression for this product.
3. Run held-out only for a reported number (`--split heldout --i-am-reporting`), and do not read those transcripts.
4. With n = 30, a gap of 1–2 tasks is noise. Use all 100 dev tasks plus repeats before calling a win.

## Reproduce

```sh
cd bench/agent && ./fetch.sh
.cache/harness/bin/python run.py --bench ssbv --split dev --limit 30 --run-id pilot --jobs 6
.cache/harness/bin/python run.py --bench tickmark --split dev --run-id pilot
.cache/harness/bin/python run.py --bench own --run-id pilot
python3 report.py pilot
```

## Per-task results (pilot)

✅ = passed the benchmark's checker. Clean = our integrity check (⚠️ = something outside the task changed, - = no output file).

| Bench | Task | A pass | A clean | B pass | B clean | notes |
|---|---|---|---|---|---|---|
| own | C1-total-row | ✅ | ✅ | ✅ | ✅ |  |
| own | C2-insert-row | ✅ | ✅ | ❌ | ✅ |  |
| own | C3-new-sheet | ✅ | ✅ | ❌ | - |  |
| own | C4-new-column | ✅ | ✅ | ✅ | ✅ |  |
| own | E1-budget-values | ✅ | ✅ | ✅ | ✅ |  |
| own | E2-xlsm-inputs | ❌ | ⚠️ | ✅ | ✅ | A: 14 styles |
| own | E3-fix-formula | ✅ | ✅ | ✅ | ✅ |  |
| own | E4-rename-header | ✅ | ✅ | ❌ | - |  |
| own | E5-update-source | ✅ | ⚠️ | ✅ | ✅ | A: 11 cells |
| own | K1-whatif | ✅ | - | ✅ | - |  |
| own | K2-apply-and-report | ✅ | ✅ | ✅ | ✅ |  |
| own | K3-budget-recalc | ✅ | ✅ | ✅ | ✅ |  |
| own | R1-total | ✅ | - | ✅ | - |  |
| own | R2-negmargin | ✅ | - | ✅ | - |  |
| own | R3-summary | ✅ | - | ✅ | - |  |
| own | R4-lookup | ✅ | - | ✅ | - |  |
| ssbv | 10747 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 157-4 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 18935 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 203-15 | ✅ | ⚠️ | ✅ | ✅ | A: lost printerSettings:2; 4 parts |
| ssbv | 209-30 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 31628 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 32023 | ❌ | ⚠️ | ✅ | ✅ | A: 1 parts |
| ssbv | 359-21 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 374-18 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 39667 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 414-20 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 41691 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 43213 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 43657 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 46121 | ✅ | ⚠️ | ✅ | ✅ | A: 16 styles |
| ssbv | 46167 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 48588 | ✅ | ⚠️ | ✅ | ✅ | A: lost definedNames:1 |
| ssbv | 48643 | ❌ | ✅ | ✅ | ✅ |  |
| ssbv | 49857 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 51-12 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 51359 | ✅ | ⚠️ | ✅ | ✅ | A: 4 styles |
| ssbv | 52917 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 53167 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 56563 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 58109 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 5835 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 59902 | ❌ | ⚠️ | ❌ | ✅ | A: 4 styles |
| ssbv | 73-45 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 8942 | ✅ | ✅ | ✅ | ✅ |  |
| ssbv | 9111 | ✅ | ⚠️ | ✅ | ✅ | A: 2 styles |
| tickmark | 02_01 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 02_05 | ❌ | ✅ | ❌ | ✅ |  |
| tickmark | 04_04 | ❌ | ✅ | ❌ | ✅ |  |
| tickmark | 06_02 | ❌ | ✅ | ❌ | ✅ |  |
| tickmark | 06_04 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 06_05 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 06_12 | ❌ | ✅ | ❌ | ✅ |  |
| tickmark | 06_15 | ✅ | ✅ | ❌ | ✅ |  |
| tickmark | 06_18 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 06_21 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 06_23 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 06_24 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 08_01 | ❌ | ✅ | ❌ | ✅ |  |
| tickmark | 10_01 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 11_02 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 11_04 | ✅ | ✅ | ❌ | ✅ |  |
| tickmark | 14_02 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 14_03 | ❌ | ✅ | ❌ | ✅ |  |
| tickmark | 14_04 | ❌ | ✅ | ❌ | ✅ |  |
| tickmark | 14_05 | ❌ | ✅ | ❌ | ✅ |  |
| tickmark | 14_07 | ✅ | ✅ | ✅ | ✅ |  |
| tickmark | 14_09 | ❌ | ✅ | ✅ | ✅ |  |
| tickmark | 16_04 | ✅ | ✅ | ✅ | ✅ |  |
