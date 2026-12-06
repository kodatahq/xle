# SpreadsheetBench V1 Verified, official-style run

Where xle stands on the official SpreadsheetBench V1 Verified (400 tasks), scored by the benchmark's **own
checker, unmodified**, and what it would take to reach the top of the leaderboard. Nothing was submitted and
nothing is public. Runs on 2026-12-02, Claude subscription only.

## Headline

| Run | Model | Checker | All 400 | Dev 100 | Held-out 300 |
|---|---|---|---:|---:|---:|
| Baseline: xle `0dd9171` + skill | Sonnet 5.5 | upstream, unmodified | **333 = 83.25%** | 87 | 246 = 82.0% |
| Same outputs | | the repo's re-implementation (forced recalc) | 337 = 84.25% | 89 | 248 = 82.7% |
| Opus 5.5 on the 67 baseline misses only | Opus 5.5 | upstream | 27 of 67 pass (a 2nd Sonnet run: 12) | | |
| Hill-climbed on dev (r3): xle `4c459c4` + skill | Sonnet 5.5 | upstream | **344 = 86.0%** | 88 | 256 = 85.3% |
| Same config (r3), all 400 | Opus 5.5 | upstream | **348 = 87.0%** | 92 | 256 = 85.3% |
| Round 5 (r5d): xle `f946d94` + skill | Sonnet 5.5 | upstream | **354 = 88.5%** | 91 | 263 = 87.7% |
| Same config (r5d), all 400 | Opus 5.5 | upstream | **350 = 87.5%** | 91 | 259 = 86.3% |

Leaderboard ([leaderboard-v1-verified.json](https://spreadsheetbench.github.io/data/leaderboard-v1-verified.json), read 2026-12-02):
top 99.25% (ByteDance Data Analysis Agent, CMCC JT-DA-Agent), 98.5% JT AlphaData, 96.75% WPS AI, 91.25% GRID Agent and
Leni, 86% Shortcut.ai, 84.25% Kyra, 82.5% Decide Agent.

- **The baseline sits at 83.25%**, between Kyra (84.25%) and Decide (82.5%), below Shortcut (86%) and 8 points
  below GRID (91.25%).
- **The ceiling under the unmodified checker is 99.0% (396/400).** Four tasks have a malformed `answer_position`
  that crashes or misdirects upstream's parser, so even the golden file scores 0 on them (below). The two 99.25%
  entries (397) therefore were not scored with this checker as published: a fixed parser, hand-corrected
  positions or a manual review.
- **About half of the baseline misses are benchmark noise.** Of 67 misses, 29 are the checker, the golden file,
  LibreOffice or an ambiguous task (Opus recovers 4 of them). 38 are real: wrong logic (17), wrong cached values
  written by xle (7), formatting/type (8), tool gaps (6).

- **After the dev hill-climb, Sonnet scores 344 = 86.0%** (held-out 85.3%, +10 tasks), level with Shortcut.ai.
  25 tasks were fixed and 14 broke. The 14 are agent variance: stripping the new array-formula wrapper from those
  outputs changes nothing, and a plain Sonnet rerun flips a similar share. All 7 cached-value misses are gone.
  Excluding the 11 tasks a correct answer cannot pass (4 checker, 7 golden recalc), the final run solves 344 of 389 = 88.4%.
- **Opus 5.5 on all 400 with the final config scores 348 = 87.0%**, 4 tasks above Sonnet (all on dev: 92
  against 88; held-out is 256 for both). Its misses are not Sonnet's: 332 tasks pass with both and 360 (90.0%)
  with at least one. The model matters less than the misses-only sample suggested (below). The 16-task gap between
  either model and each one suggests that a second, checked attempt is worth more than the bigger model.
- **Round 5 (tool gaps + skill, PR #29) brings Sonnet to 354 = 88.5%** (held-out 263 = 87.7%, +7 on held-out,
  +10 overall) and Opus to 350 = 87.5% (held-out 259). Between Shortcut.ai (86%) and GRID/Leni (91.25%).
  Excluding the 11 tasks a correct answer cannot pass, Sonnet solves 354 of 389 = 91.0%. Details below
  ("Round 5").
- **What it would take to reach ~99%:** the 11 noise tasks are out of reach under this checker and backend, and
  most of the 15 ambiguity tasks need the annotator's choice. The real remaining misses in the final run are wrong logic (17, a
  different set each run), formatting conventions (7), tool gaps (4: unmerge, bulk text work) and one evaluator
  bug (45372). A verify-and-retry loop that compares each answer with the task's examples is the next lever.
  Without a fixed checker or an Excel backend, a realistic ceiling for this setup is about 93–95%.

## How close to official the run is

**Official, unchanged**

- Tasks: all 400 of `spreadsheetbench_verified_400.tar.gz` (sha256 `10ef893d…c949`, identical in the GitHub repo
  and on Hugging Face at `ab0b742`). Instruction = `dataset.json` `instruction` (equal to each `prompt.txt`).
- Checker: [`evaluation/evaluation.py`](https://github.com/RUCKBReasoning/SpreadsheetBench/blob/49b73a9/evaluation/evaluation.py)
  and [`evaluation/open_spreadsheet.py`](https://github.com/RUCKBReasoning/SpreadsheetBench/blob/49b73a9/evaluation/open_spreadsheet.py)
  at `49b73a9` (2026-03-12, the latest commit), fetched by `bench/agent/fetch.sh` and **not modified**
  (`git status` clean). The checker runs in its own venv: Python 3.12, openpyxl 3.1.3 as upstream's
  `requirements.txt` pins.
- Recalculation: upstream's `open_spreadsheet.py --backend libreoffice` on a folder holding the golden file and
  the output, as upstream's README says ("open all spreadsheet files" of the task folder before evaluating).
- Comparison: upstream's `compare_workbooks(gt, proc, instruction_type, answer_position)`, imported from the
  unmodified module. An exception counts as a fail, as in upstream's loop.
- Prompt: upstream's multi-round prompt `PROMPT_NO_DF_RCT_FORMAT` (`inference/prompt_format.py`, the
  `react_exec` setting), read from the upstream file at run time, filled with the task's `instruction`,
  `instruction_type`, `answer_position` (raw, as upstream passes it: no sheet name when the dataset has none),
  `spreadsheet_path` and `output_path`. Input and output use upstream's file names `1_{id}_input.xlsx` and
  `1_{id}_output.xlsx`.

**Differences that remain** (every one we know of)

| # | Difference | Why | Effect |
|---|---|---|---|
| 1 | The agent is Claude Code headless (`claude -p`) with xle and its skill (arm B of `bench/agent`), not upstream's LLM + Jupyter loop | That is what is being measured; leaderboard entries use their own agents too | — |
| 2 | Prompt: first line "…manipulate spreadsheets through Python code." loses "through Python code"; the closing paragraph about `{max_turn_num}` rounds of Python is dropped | Arm B has no Python (interpreters and zip tools are denied); the paragraph would tell the agent to use a tool it cannot run | Small; the task block is verbatim |
| 3 | No 5-round cap. A run ends when the agent stops or after 1,200 s | Claude Code's own loop | No run hit the timeout |
| 4 | Paths are absolute local paths in a temp folder, not `/mnt/data/...` | No Docker | None |
| 5 | The xle skill is appended to the system prompt; the workbook is read with `xle`, not pandas | Arm B | — |
| 6 | Scoring driver (`bench/agent/ssbo_score.py`): upstream's `evaluation()` loop cannot be run as is on Verified. It hard-codes three `{n}_{id}_answer.xlsx`/`_input.xlsx` pairs (the 912-task layout) and its `proc_path` points at the input file (the output path is commented out). The driver passes `1_{id}_golden.xlsx` (or `golden.xlsx`, or the misnamed `1_43930_golden.xlsx` of task 42930) and the agent's output to the same `compare_workbooks` | Verified has one test case per task | Soft and hard restriction are the same single result |
| 7 | Recalculation backend: LibreOffice 26.8.3.1 on macOS (locale `en_FR`), not Excel via win32com | No Windows/Excel here; LibreOffice is upstream's documented default on macOS/Linux | See "What the LibreOffice backend does" |
| 8 | Transient API errors (`ENOTFOUND`) are retried; 2 runs hit one and were rerun | Not a result | None |

**What the LibreOffice backend does** (it is upstream's code, but it shapes the score):

- `open_spreadsheet.py` starts LibreOffice with the user's default profile. LibreOffice does not recalculate a
  file whose `docProps/app.xml` says it was saved by Microsoft Excel. xle keeps that part byte for byte, so the
  checker reads the **cached** `<v>` values xle wrote, not a fresh calculation. A formula without a cached
  value is calculated. Excel (the win32com backend) would recalculate (the file has `fullCalcOnLoad="1"`).
  7 baseline misses come from this (category `cached` below).
- The golden files are recalculated too. LibreOffice turns some Excel-365 results in them into `#VALUE!` or
  other values, and some date text parses differently under its locale. 7 misses pass against the golden as
  shipped and fail against the recalculated one (`golden_recalc`); 3 more are LibreOffice evaluating the
  output differently from Excel (`lo_eval`).

## Checker sanity: golden vs golden, input vs golden

Before any agent ran, the unmodified checker scored every golden file against itself and every untouched input
against its golden (`.cache/ssbo-sanity-{gg,ig}.out.json`):

| Check | Pass | Tasks |
|---|---:|---|
| Golden vs golden | 396 / 400 | Fails: **130-9** (sheet name `b2b, sez, de` contains commas; `answer_position` is split on `,`), **283-32** (`Sheet3'!A:G`: whole columns, `int('')` crash), **45944** (`G4:G6, G11:G13`: the space makes `' G11'`), **49300** (a non-breaking space before `'Sheet1'`) |
| Untouched input vs golden | 3 / 400 | **13-1** (no sheet in `A3:D32`, so the checker reads the first sheet `RANGES`, which the task does not change, instead of `answer_sheet` `LISTS`), **73-45** (`BD2:308` parses as an empty range), **54196** (the input already holds the answer) |

So the official score moves between 3 free tasks and 4 impossible ones: the reachable maximum is 396 (99.0%).

## Baseline (Sonnet 5.5, xle `0dd9171`)

| Set | Pass |
|---|---:|
| All 400 | 333 (83.25%) |
| Dev 100 | 87 |
| Held-out 300 | 246 (82.0%) |
| Cell-level (275) | 225 (81.8%) |
| Sheet-level (125) | 108 (86.4%) |

Mean 15.2 s and 4.2 turns per task (median 11.6 s, max 126 s); no timeouts. List-price equivalent $0.073 per
task ($29 for 400), not billed. 394 of 400 output files were clean by the repo's integrity check.

For comparison, the earlier held-out runs in [benchmark-results.md](benchmark-results.md) scored arm B at 85.0%
with the repo's own checker (forced recalc, `answer_sheet`), its own prompt (`Put the answer in 'Sheet'!range`)
and the input named `input.xlsx`. The same outputs of this run, scored with the repo's checker, give 337 (held-out 248 = 82.7%). The checker
explains 4 tasks; the rest of the 85.0% → 82.7% gap is the prompt and file naming (upstream's prompt gives the
raw `answer_position`, often without a sheet name) and run-to-run variance (about ±1 point, below).

## Model effect: Opus 5.5 on the 67 misses

Opus 5.5, same frozen xle and skill, run once on each of the 67 tasks Sonnet missed: **27 pass** (40%). Mean
27.5 s and 5.6 turns per task, $0.20 list-price equivalent (2.8× Sonnet).

To separate the model from run-to-run variance (the 67 were chosen *because* Sonnet missed them), Sonnet ran
the same 67 a second time with the same setup: **12 pass**. Every one of those 12 is also an Opus pass. So
about 12 of Opus's 27 is variance any rerun would collect, and **about 15 tasks (3.75 points) is the model**.

| Category (n) | Sonnet, 2nd run | Opus |
|---|---:|---:|
| Checker cannot pass (4) | 0 | 0 |
| Golden broken by recalc (7) | 0 | 0 |
| xle cached value (7) | 4 | **7** |
| LibreOffice evaluates differently (3) | 1 | 1 |
| Ambiguity / golden quirk (15) | 2 | 3 |
| Formatting / type (8) | 1 | 4 |
| Tool gap (6) | 1 | 2 |
| Wrong logic (17) | 3 | **10** |
| **Total (67)** | **12** | **27** |

Neither run recovers any of the 11 checker and golden-recalc tasks, which supports calling them noise. Opus gets
all 7 cached-value tasks: it wrote formulas the evaluator computes correctly, or checked and rewrote them. Its
clearest gain over a Sonnet rerun is wrong logic (10 against 3).

**Opus on all 400 (final config r3).** 348 = 87.0% (dev 92, held-out 256), against Sonnet's 344 with the same
xle and skill. 332 tasks pass with both models, 16 only with Opus, 12 only with Sonnet, 360 with either. Mean
20.7 s, 4.3 turns and $0.17 list-price equivalent per task ($69 for 400, not billed; Sonnet $0.07). Opus leaves
no cached-value miss; of the 17 baseline logic misses it still fails 8 (Sonnet's final run: 10); it fails all 11
checker and golden-recalc tasks like every other run. The misses-only sample overstated
the model effect: there, Opus could only gain; over all 400 it also loses 12 tasks Sonnet passes.

## Every miss, by category

`bench/agent/ssbvo_categories.json` has one line per task. Automatic evidence (written by the run, not kept in the repository): `results/ssbvo-sonnet/ssbvo-triage.json`
(golden vs itself, forced recalc, unrecalculated golden) and `ssbvo-diag.json`; the rest was read by hand from
the instruction, the mismatching cells and the agent's final message.

| Category | n | Noise? | Tasks | What would fix it | Est. gain |
|---|---:|---|---|---|---:|
| **Checker cannot pass** (malformed `answer_position`) | 4 | yes | 130-9, 283-32, 45944, 49300 | Nothing on our side. A fixed parser would make them passable | 0 |
| **Golden broken by upstream's LibreOffice recalc** | 7 | yes | 42354, 46646, 48257, 49667, 50250, 59734, 59902 | Nothing on our side (Excel backend, or not recalculating the golden) | 0 |
| **LibreOffice evaluates the output differently from Excel** | 3 | mostly | 33157 (`VALUE("16/01/2009")` fails under its locale), 9448 (`DATEVALUE` on month text), 54590 (`#NAME?`) | Formulas that avoid locale-dependent text parsing (skill) | 0–1 |
| **Ambiguity / golden quirk** | 15 | mostly | 395-36 (answer sheet `MyResult` is not in the input), 44389 (golden `,,,,,,,,,MMX,,,,` despite "commas without spaces"), 45300 / 51680 (golden keeps trailing spaces), 50486 (task says `Chep`, golden `CHEP`), 45738 (task says `-`, golden 0), 469-9 (debit sign), 524-31 / 56786 (golden `#N/A`), 534-26 ("current month"), 80-42 (input already consolidated), 50193 (golden range empty), 146-49 (pair order), 43657 (count green highlights), 39903 (golden `#VALUE!`) | Skill: create a missing answer sheet; keep text as given. Most are not fixable without guessing the annotator | 2–3 |
| **Formatting / type** | 8 | partly | 177-6, 395-36 (dev, round 1) and others: 0 vs blank both ways (48983, 54667, 56915, 55427, 58949), number vs text `66.67% WIN RATE` (49036), numbers into date-formatted cells (409-45) | Skill: follow the examples on blank vs 0 and on text vs number; self-check against expected output | 2–4 |
| **xle stored a wrong cached value** | 7 | no | 12307, 17111, 41969, 48365, 50952, 51262, 55976 | **xle (done, rounds 1–2):** refuse what the evaluator cannot compute (criteria ranges, ranges passed to single-value functions); drop stale cached values | 5–7 |
| **Tool gap** | 6 | no | 38703, 496-34 (no unmerge command); 35742, 45896, 50768 (array formulas saved as plain `<f>`: `#VALUE!` in LibreOffice and Excel); 118-50 (needs a script over 5,000 words) | **xle (done, round 1):** save array-style formulas as array formulas. Not done: an `unmerge` command (evidence is held-out only); a compute step for bulk text work | 3–5 |
| **Wrong logic** | 17 | no | 170-13, 192-22, 22-47, 3002, 38074, 382-10, 38985, 43436, 44017, 486-17, 50631, 52305, 54925, 57232, 57590, 59129, 59358 | Skill: read the results back and compare with the task's examples before finishing (most misses say "I didn't check the results"); Opus | 5–10 |

Honest reading: 29 of 67 misses (4 + 7 + 3 + 15) are noise or close to it; a perfect agent on this pipeline
would still lose about 20 of them. Excluding the 11 hard noise tasks (checker + golden recalc), the baseline
solves 333 of 389 = 85.6% of what can be solved.

## Hill-climb on the 100 dev tasks

Only dev outputs and transcripts were read to choose changes. The held-out misses above were categorised for
this report but did not drive any change; the unmerge command, which only held-out tasks need, is listed and
not built.

Each round froze the xle binary and the skill (`.cache/frozen/<round>`) and ran the 100 dev tasks once with
Sonnet 5.5. One dev run moves by about ±2 tasks from variance alone (402-43 passed, failed, then passed again with
no relevant change), so a round is kept for a reason, not only for its count.

| Round | xle / skill | What changed | Dev | Fixed | Broke |
|---|---|---|---:|---|---|
| base | `0dd9171` | — | 87 | | |
| r1 | `fc97c1c` | **calc** refuses a criteria argument given as a range (`SUMPRODUCT(SUMIFS(…,B:B,C11:C13))`: the evaluator said 0, Excel 92) and drops a refused cell's stale cached value; **set** saves array-style formulas as single-cell array formulas; **skill** "Check the answer before you finish" (read results back, compare with the task's examples, hand-check what is not computed, answer exactly where asked, create a missing answer sheet) | **91** | 48365, 55976 (cached), 54925, 382-10, 43657 (logic) | 402-43 (variance) |
| r2 | `075b41f` | **calc** refuses a range passed to a single-value function (`MOD(B2:B9,1)`, `LEN(A1:A9)`, `ISNUMBER(SEARCH(x,C2:C9))`: the evaluator returns `#VALUE!` or a wrong 0 even inside SUMPRODUCT); **skill** rule "empty is not zero" | 89 | 395-36 (the new rule), 402-43 | 48643 (the new rule blanked rows the golden carries forward), 43657, 32023, 73-45 (variance: a mismatched SUMPRODUCT, a TODAY-dependent rule, a denied command) |
| r3 | `4c459c4` | r2 without the "empty is not zero" rule (+1/−1 on dev, and the held-out format misses go both ways) | 88 (in the final full run) | | |

The calc changes are correctness fixes, kept whatever one dev run says: they stop xle from reporting, and
storing, a number Excel does not show. In the baseline that happened in 7 of 400 tasks.

The dev tasks still missed after r1/r2 are 5 noise tasks (45944 and 49300 cannot pass; 50250 and 59902 pass
against the golden as shipped; 44389 now answers `MMX` where the golden says `,,,,,,,,,MMX,,,,`), 33157 (LibreOffice
cannot parse the sheet's `dd/mm/yyyy` text, so the golden's own values are LibreOffice artifacts) and 1–3
variance tasks. On dev the official checker leaves little to climb: the reachable dev ceiling is about 94.

**Not built** (evidence is in held-out misses only, so building it would be tuning on held-out): an `unmerge`
command (38703, 496-34), a compute step for bulk text work such as anagram search over 5,000 words (118-50).

## Final full run (r3, Sonnet 5.5, all 400, once)

| Set | Baseline | Final |
|---|---:|---:|
| All 400 | 333 (83.25%) | **344 (86.0%)** |
| Dev 100 | 87 | 88 |
| Held-out 300 | 246 (82.0%) | **256 (85.3%)** |
| Cell-level (275) | 225 | 236 |
| Sheet-level (125) | 108 | 108 |
| Mean time / task | 15.2 s | 14.3 s |
| Files clean (integrity check) | 394 | 395 |

25 baseline misses now pass: all 7 cached-value tasks, 7 logic, 4 formatting, 3 ambiguity, 3 tool gap (array
formulas) and 1 LibreOffice task. 14 baseline passes now fail. Stripping the array-formula wrapper from the
four of them that hold array formulas gives the same mismatches, so the wrapper did not cause them. They are
the agent's variance (a plain Sonnet rerun of the 67 hard tasks flipped 12 of them the other way). Read the +11
as +11 ± about 5.

The 56 misses of the final run:

| | n | Tasks |
|---|---:|---|
| Checker cannot pass / golden broken by recalc | 13 | the 11 baseline tasks, plus 54144 and 59884 (pass against the golden as shipped) |
| LibreOffice evaluates differently | 2 | 33157, 54590 |
| Ambiguity / golden quirk | 12 | as in the baseline table, minus 395-36, 50193, 43657 |
| Wrong logic | 17 | 10 from the baseline, 7 new (408-5, 59595, 13284, 38537, 50051, 41-47, 31202) |
| Formatting / type | 7 | 4 from the baseline, plus 32255 (0 vs blank), 1925 (`New` vs `NEW`), 61-4 (trailing space) |
| Tool gap | 4 | 38703, 496-34 (unmerge), 118-50 (bulk text), 398-14 (the agent wanted Python to fix formatting) |
| xle cached value | 1 | 45372 (dev): the evaluator computed `IF(A2<TIME(9,45,0),B2,C2)` rows differently from LibreOffice, so `SUM(E2:E14)` stored 233 where LibreOffice gets 548. Next xle fix; not in this run |

About 27 of the 56 are noise or close to it; 29 are real.

## Round 5 (r5d): tool gaps, stale cached values, a checked answer

Runs on 2026-12-03, Claude subscription only, `--jobs 2`, upstream checker unmodified. Changes were chosen
from dev outputs and transcripts only; held-out misses were read only to categorise them for this report.

**What changed** (PR #29)

- **Evaluator bug (dev 45372), fixed at its root.** After an edit, the formulas that read the changed cells
  kept their old cached `<v>`. LibreOffice does not recalculate an Excel-saved file, so the checker read the
  stale `SUM` (233, the right value is 548), and `xle calc` refused the cell ("disagrees with Excel on the file
  as saved"). `set`, `fill`, `fill-down/right` and `sort` now drop the cached result of every formula that reads
  a changed cell, transitively; `calc` then computes it. Dependency propagation is indexed per column (it was
  quadratic).
- **Tool gaps.** `xle unmerge … --fill` (each cell of the unmerged range takes the top-left value);
  `xle sort RANGE --by COL[:desc],… [--header]` (Data > Sort: rows move whole, formulas follow, blanks last;
  notes a text first row sorted as data); `xle set … --as-values` (compute the written formulas and store the
  results; all or nothing, refused when a result is not trusted). Before these, the agent tried Python
  (denied in arm B) for sorting and bulk work, and in one dev run wrote no output at all (142-19).
- **Formatting / type.** Write reports note text that looks like a number, percent or ISO date
  (`"66.67%"`, `"1,234"`) and small numbers written into date-formatted cells.
- **Skill.** Rows for the new commands; "Computing without a script" (try a formula with `calc` as a what-if,
  `--as-values`, `sort`, one formula per row for running rules); two more check steps: keep the type the cells
  already hold, read boundary words literally ("between", "equal to or"), and always save the output file even
  when part of the task cannot be done.

**Dev rounds** (100 dev tasks, Sonnet 5.5, 2 repeats each; the current-main baseline already includes PR #28's
`unmerge`/`merge` and other layout commands):

| Round | What | Dev rep 1 | Dev rep 2 | Files clean |
|---|---|---:|---:|---|
| base | main `d6b0f84` | 88 | 90 | 96, 97 |
| r5a | tool changes + skill (commands, computing without a script, type/boundary checks) | 90 | 91 | 97, 96 |
| r5b | r5a + a "plan first" step (cells, rule naming each stated condition, rows to match) + "an example mismatch means re-read the task" | 90 | 89 | 96, 97 |
| r5c | r5a + "always save the output file" + sort header note | 90 | 90 | 97, 97 |
| r5d | r5c, with the type step reworded (r5a's "a date as a date" made the agent turn text dates into real dates: dev 49196 failed 4 of 6 runs, 0 of 2 before) | 90 | 90 | 97, 96 |

The **plan-first step was measured and dropped**: it did not move dev (90/89 against 90/91) and made runs longer.
Dev is at its ceiling for this pipeline: of the ~10 misses per run, 6 are noise (45944 and 49300 cannot pass;
50250 and 59902 are broken by the golden recalc; 33157 is LibreOffice's date parsing; 44389 is a golden quirk),
and the rest are 52305 (the golden counts two criteria the agent combined with three more), 48643 (blank vs
carried-forward total) and 1–2 variance tasks. So the dev gain is small (+1.5 on the mean) and the real test is
held-out.

**Full rerun (r5d, Sonnet 5.5, all 400, once):**

| Set | r3 final | r5d final |
|---|---:|---:|
| All 400 | 344 (86.0%) | **354 (88.5%)** |
| Dev 100 | 88 | 91 |
| Held-out 300 | 256 (85.3%) | **263 (87.7%)** |
| Cell-level (275) | 236 | 244 |
| Sheet-level (125) | 108 | 110 |
| Mean time / turns / list-price equivalent per task | 14.3 s / 4.3 / $0.07 | 22.5 s / 4.6 / $0.13 |
| Files clean (integrity check) | 395 | 390 |

18 r3 misses now pass: 8 logic (31202, 38537, 408-5, 41-47, 43657, 50051, 57590, 59129),
4 formatting/type (1925, 32255, 58949, 61-4), the unmerge task 38703, 398-14 (formatting the agent previously wanted
Python for), the evaluator bug 45372, 54590 (LibreOffice), 80-42 (ambiguity) and 59884 (golden recalc; it passes
in some runs). 8 r3 passes now fail: 0 vs blank on 48983, 54667, 55427 (the same tasks flipped the other way
between the baseline and r3), 45300 (golden keeps trailing spaces), 48643, and logic on 170-13, 192-22, 455-35.
Read the +10 as +10 ± about 5, as before; held-out alone moved +7.

**Opus 5.5, same r5d config, all 400, once: 350 = 87.5%** (dev 91, held-out 259 = 86.3%; r3 Opus: 348). 345
tasks pass with both models, 5 only with Opus, 9 only with Sonnet, 359 (89.75%) with either. Files clean 395/400.
Mean 19.4 s, 4.1 turns and $0.20 list-price equivalent per task (not billed). As in r3, the bigger model does not
beat Sonnet with this skill; the union (359) again says a second attempt is worth more than the model.

**Integrity.** Sonnet: 390 files are clean against 395. The 8 newly flagged files are all changes the task asked for:
fills, shading, number formats or alignment on the named range (54638, 51586, 50631, 56427, 45738 and 47766's
"change the values in table J39:O53", where the agent applied the table's currency format), the requested unmerge
(38703) and the requested sheet deletion (254-34). Two files flagged in r3 are clean now. No value, formula, part
or sheet was lost outside the asked-for scope.

The 46 misses of the r5d run:

| | n | Tasks |
|---|---:|---|
| Checker cannot pass / golden broken by recalc | 12 | the 11 baseline tasks, plus 54144 (passes against the golden as shipped) |
| LibreOffice evaluates differently | 1 | 33157 |
| Ambiguity / golden quirk | 11 | 146-49, 39903, 44389, 45300, 45738, 469-9, 50486, 51680, 524-31, 534-26, 56786 |
| Wrong logic | 15 | 13284, 170-13, 192-22, 22-47, 3002, 382-10, 43436, 44017, 455-35, 486-17, 48643, 496-34 (an unmerge task; the agent places the totals differently from the golden), 52305, 59358, 59595 |
| Formatting / type | 6 | 177-6, 48983, 49036, 54667, 55427, 56915 |
| Tool gap | 1 | 118-50: the anagram search now runs (sort + formulas) but finds a different set of pairs than the golden |

About 24 of the 46 are noise or close to it; 22 are real. Excluding the 11 tasks a correct answer cannot pass
(4 checker, 7 golden recalc), r5d solves 354 of 389 = 91.0%.

**Where this leaves the gap to the leaders (99.25%).** The ceiling under the unmodified checker is 99.0%, and with
the LibreOffice backend about 96–97% (12 tasks are lost to the golden recalc, the checker or LibreOffice's
parsing). The remaining real misses are wrong logic (15, a different set each run) and formatting conventions
(6, mostly blank vs 0, which goes both ways across runs). A second, checked attempt per task, or a stronger model,
is the next lever; another skill rule is not, on this evidence (the plan step did not help).

## Reproduce

```sh
cd bench/agent
./fetch.sh                                    # Verified data, upstream code at 49b73a9, checker venv, xle
.cache/official/bin/python ssbo_score.py …    # (used by run.py; scoring only)
mkdir -p .cache/frozen/base && cp ../../target/release/xle ../../skills/xle/SKILL.md .cache/frozen/base/
./run_ssbvo.sh ssbvo-sonnet sonnet .cache/frozen/base                 # 400 tasks, --jobs 2, resumable
./run_ssbvo.sh ssbvo-opus-fail opus .cache/frozen/base --only <ids>   # a model on chosen tasks
./run_ssbvo.sh ssbvo-r2-dev sonnet .cache/frozen/r2 --split dev       # a dev round
./run_ssbvo.sh r5d-dev1 sonnet .cache/frozen/r5d --split dev        # round 5 (xle f946d94 + skill of PR #29)
./run_ssbvo.sh ssbvo-r5-final sonnet .cache/frozen/r5d               # round 5, all 400
./run_ssbvo.sh ssbvo-r5-final-opus opus .cache/frozen/r5d           # round 5, all 400, Opus
.cache/harness/bin/python run.py --bench ssbvo --split all --i-am-reporting --arms B --run-id ssbvo-sonnet --rescore --jobs 1
python3 ssbvo_report.py ssbvo-sonnet --fails
.cache/harness/bin/python ssbvo_diag.py ssbvo-sonnet         # forced-recalc re-score of misses
.cache/official/bin/python ssbvo_triage.py ssbvo-sonnet      # + golden-vs-golden, unrecalculated golden
.cache/harness/bin/python ssbvo_ourchecker.py ssbvo-sonnet   # the repo's own checker on the same outputs
```

Results are written to `bench/agent/results/ssbvo-*/` (not kept in the repository). The upstream repository is fetched, not vendored. Its README states
CC BY-SA 4.0 for the project; the data is CC BY-SA 4.0 on Hugging Face, so no task files are committed.
