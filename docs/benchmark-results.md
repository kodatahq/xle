# Public benchmark results (held-out)

Latest: **round 6 regression check on main `337e006`, 2026-12-04** (1 repeat, below). The 3-repeat run of 2026-12-01
(main `60af109`) follows it and is still the reference for variance. The dev-split rounds that got us here are in
[agent-eval.md](agent-eval.md).

## Round 6: main `337e006`, 2026-12-04 (1 repeat)

Same harness, prompt and arms as the 3-repeat run below. Arm A is Claude with Python, openpyxl and pandas. Arm B is
Claude with only the `xle` CLI and its skill. Sonnet (`claude -p --model sonnet`, Claude Code 2.1.333), Claude
subscription only (`claude auth status` = claude.ai / max, no API credentials; `run.py` enforces both), 2 jobs,
19:20–21:40 CET plus a rerun of the own tasks at 21:42. No usage limit was hit. The owner cut this round to
regression checks: Tickmark and SpreadsheetBench 2 were not run.

| Held-out, 1 repeat | Correct, A | Correct, B | Files clean, A | Files clean, B | **Right and undamaged, A** | **Right and undamaged, B** | Median s, A | Median s, B |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| SpreadsheetBench Verified (300) | 262 = 87.3% | 259 = 86.3% | 233/300 = 78% | 293/300 = 98% | **204 = 68.0%** | **253 = 84.3%** | 21.6 | 15.3 |
| Previous run, 3 repeats, median (2026-12-01) | 258 = 86.0% | 255 = 85.0% | 232/300 | 296/300 | 203 = 68% | 251 = 84% | 21.1 | 18.9 |
| Our integrity tasks (16; 11 edit a file) | 15/16 | 15/16 | 9/11 | 11/11 | | | 18.4 | 7.8 |

What it says:

- **The north star holds: right and undamaged 84.3% for B, 68.0% for A, a 16.3-point gap** (previous run: 16 points;
  each previous repeat was 48–53 tasks apart). The coordinator's rule was to run 2 more repeats if the gap moved by
  more than 5 points; it moved by 0.3, so 1 repeat stands.
- **Correctness is still a tie**: A 262, B 259, both 1–4 tasks above their previous medians, inside the previous
  repeats' spread (A 256–260, B 255–257).
- **B's per-task changes against the 3 previous repeats**: 3 tasks failed in all 3 before and pass now (38703, 45896,
  50486), 1 passed in all 3 and fails now (59884, a blank answer cell). 38703 is the "unmerge" counter-example
  below: `xle unmerge` now exists, and B passes it. A has no such changes.
- **B is faster and uses fewer turns than before**: median 15.3 s (was 18.8–19.9), 90th percentile 34 s (was 47 s;
  A 41 s), 4.2 turns (was 5.2–5.5; A 4.3), 95k input tokens per task (was 100–103k; A 61k). List-price equivalent
  $0.117 per task against A's $0.085 (not billed). One B run took more than 120 s, against nine for A.
- **B's 7 flagged files are agent choices, as before**: 42216 and 47766 as below; 38703 removed merged cells, which
  the task asks for; 37462 changed 5 cells and 50631, 51586 and 54638 restyled 13–152 cells outside the scored
  range. None lost a part or a feature.
- **Integrity tasks**: both arms solve 15 of 16 (both fail E2, the `.xlsm` input task). B left all 11 edited files
  clean; A damaged 2 (E2: 5 cells restyled; E5: 11 cells changed outside the task).

Setup: `bench/agent/run_r6.sh north`. Arm B is a frozen copy of main `337e006` in `.cache/frozen/r6`
(`xle` sha256 `2c5ea0e4aee628d7c6ee70a411fb639f52a861bdef0b28e8dc0be5a512717b14`, `SKILL.md` sha256
`5d14b7e660a60113d1464cee0e6dbd59030a561519f5f65cb1681cda1ddc5ec1`); every arm-B result records
`xle_build: 337e006`. The 16 own tasks first crashed in this worktree because the public corpus
(`corpus/.cache`) had not been fetched; it was copied from another worktree, checked against `corpus/sha256.txt`
(all match), and the own tasks were run again. Table:
`bench/agent/results/r6-heldout-summary.md` (`python3 bench/agent/heldout_report.py r6-rep1`). Per-task raw results and run logs are not kept in the repository; the scripts in `bench/agent/` regenerate them.

### What changed in xle since the previous run, and why

Four earlier full runs of SpreadsheetBench Verified were used to group
the tasks xle still gets wrong, on the **dev split only** (100 tasks; no held-out transcript was read). Round 4
already ran with array-formula computation (#36, #37): its no-recalc ("inline") score rose to 340/400, from
298–308 in rounds 1–3, and its official-checker score was 337/400. On dev, round 4 failed 12 tasks under the
inline grader:

| Category (dev, round 4 and rounds 1–3) | Tasks | Fixed in |
|---|---|---|
| Engine: the evaluator read the saved file differently from Excel | 41-47 (a blank cell saved as `<c t="n"/>` read as 0, so `ISBLANK` and `<>""` were wrong and reported as trusted; 32 of the 400 inputs hold such cells); 183-8 (`#DIV/0!` cached as text counted as a disagreement, so the dependent cell was saved blank) | #44, #45 |
| Tool: answer saved without a value | 41-47 (the MCP verifier edited after the last `xlsx_recalc`; MCP edits did not store results, CLI edits did) | #46 |
| Engine: array form refused | 48365 (`SUMPRODUCT(SUMIFS(…, criteria list))` with empty criteria cells; Excel counts an empty criteria cell as 0) | #47 |
| Engine: not fixed | 14240 (external-workbook references `[1]BA!$AE$10`, 1 dev task, 4 of 400 inputs); 33157 (`VALUE` of a dd/mm/yyyy text date, locale-dependent) | |
| Agent logic or task ambiguity | the rest: 209-30, 414-20, 4714, 52575, 32023, 5835, 382-10, 433-47, … | not a tool fix |

#46 changes only the MCP tools, which this harness's arm B does not use (it runs the CLI). #44, #45 and #47 change
the evaluator that arm B's `xle` uses. Their effect on this held-out run is within noise. Apart from 38703, we did
not check which change explains the newly passed B tasks: that would mean reading held-out transcripts. Each fix came with a regression sweep of `xle calc` over all 400
inputs (no verified/refused count changed outside the target task).

## Previous run: main `60af109`, 2026-12-01 (3 repeats)

Run on 2026-12-01, 15:07–20:00 CET.

Scored by SpreadsheetBench's own unmodified checker, with its own prompt, on all 400 Verified tasks: see [ssb-v1-official.md](ssb-v1-official.md) (Sonnet 5.5 arm B: 83.25% baseline, 86.0% after the dev hill-climb).

## Headline

Same model and same prompt in both arms. **A** is Claude's usual way: Python with openpyxl and pandas, no hint. **B** is Claude with only the `xle` CLI and the xle skill; Python, unzip, LibreOffice and similar tools are blocked.
Each arm ran every held-out task 3 times. The table shows the median of the 3 repeats, with the range in brackets.

| Benchmark (held-out tasks) | Correct, A | Correct, B | Files left clean, A | Files left clean, B | Median time / task, A | Median time / task, B |
|---|---:|---:|---:|---:|---:|---:|
| SpreadsheetBench Verified (300) | **258 (256–260) = 86.0%** | 255 (255–257) = 85.0% | 232 (230–233) of 300 = 77% | **296 (295–297) of 300 = 99%** | 21.1 s (21.1–21.2) | **18.9 s (18.8–19.9)** |
| Tickmark hard cases (12) | 5 (5–5) | 5 (5–5) | 11 (11–12) of 12 | **12 (12–12) of 12** | 28.0 s (27.8–28.2) | **22.9 s (22.0–22.9)** |
| SpreadsheetBench: **correct and clean** | 203 (198–203) = 68% | **251 (251–254) = 84%** | | | | |

What to say:

- **Correctness is a tie.** On SpreadsheetBench Verified, A is 1 point ahead: 86.0% against 85.0%. The repeats overlap almost completely (A 256–260, B 255–257). By task, A passed 251 tasks in all 3 repeats and B 248. Both failed the same kind of task: 37 tasks failed in every A repeat and 38 in every B repeat. The two arms split the same way on cell-level and sheet-level tasks. On Tickmark both arms passed the same 5 of 12 cases in every repeat. Both failed the same 7, which are modelling errors, not tool problems.
- **Files left clean is the clear win.** A's output file lost or changed something outside the task in 23% of runs (205 of 900). In 170 of those runs the answer was still right. In 40 tasks that happened in all 3 repeats. B's outputs were clean in 99% of runs. None of B's 11 flagged files (of 899) came from the tool damaging the file. Each one is an agent choice the strict checker counts, such as writing beyond the scored range when the task asked for it (details below).
- **Correct and clean together: 84% for B, 68% for A.** That is the number a user feels: the right answer in a file that has not been quietly damaged.
- **Typical tasks are faster, but B costs more per task.**
  - The median time per task is about 10% lower for B on SpreadsheetBench and 18% lower on Tickmark.
  - A has a longer tail: 15 SpreadsheetBench runs over 120 s, against 4 for B.
  - B is slower at the 90th percentile: 47 s against 37 s.
  - On list-price-equivalent cost, B is **more** expensive: $0.114 per SpreadsheetBench task against $0.082, and $0.125 against $0.096 on Tickmark. B takes more turns (5.3 against 4.2) and reads about 75% more input tokens per task (101k against 58k): the skill, about 2.3k tokens, is re-read every turn, and `xle` reports are longer than openpyxl prints. Nothing was billed: this was a subscription run.

## Setup (frozen)

| | |
|---|---|
| Tool | `xle` built from **main `60af109`** (PR #7 merged). The binary was copied to `bench/agent/.cache/arm-b-bin/xle` before the first run and not rebuilt: sha256 `5e7e5bae8d6983cade4eac4a3faeda72990c0bee82f2e91b9f4950a12f312151`. Every arm-B result records `xle_build: 60af109`. |
| Skill | `skills/xlsx-engine/SKILL.md` at `60af109`, appended to arm B's system prompt |
| Agent | `claude -p --model sonnet` (Claude Code 2.1.332, the same CLI and model alias as rounds 1–2), harness `arm_version 3` for both arms, no user/project settings, no MCP servers, temp folder outside the repo |
| Account | Claude subscription only. `claude auth status`: `claude.ai`, `firstParty`, plan `max`. No API credentials in the environment; `run.py` refuses to start otherwise and strips them from each agent's environment. No usage limit was hit. |
| Tasks | SpreadsheetBench Verified **held-out split**: 300 of 400 tasks (frozen salted-hash split in `splits.json`; dev was the other 100). Tickmark **held-out**: its 12 public leaderboard ("hard") cases. Nobody tuned on either. |
| Runs | 3 repeats × 2 arms × 312 tasks = **1,872 agent runs**, 3 at a time. List-price equivalent ≈ $184, not billed. |
| Scoring | SpreadsheetBench: our re-implementation of the upstream checker, run after a LibreOffice recalc. Tickmark: its own grader (values, formulas, traceability, input perturbation; a case passes only if every check passes). Both: our integrity check (`bench/agent/lib.py`). |

Reproduce: `bench/agent/run_heldout.sh`, then `python3 bench/agent/heldout_report.py ho-rep1 ho-rep2 ho-rep3`. The full tables are in [bench/agent/results/heldout-summary.md](../bench/agent/results/heldout-summary.md), and the per-run results go to `bench/agent/results/ho-rep{1,2,3}/` when you run it (they are not kept in the repository).

Two harness fixes happened during the run, neither to the tool:

1. **SpreadsheetBench 42930 has a misnamed answer file upstream** (`1_43930_golden.xlsx`). Rep 1 crashed while building the prompt, before any agent ran. `ssb_file` now finds the folder's only `*_golden.xlsx`. 42930 was run for rep 1 after rep 3, with the same binary; reps 2 and 3 ran it in order.
2. **The integrity check counted damage already in the input.** SpreadsheetBench 41589 ships two `[trash]/*.dat` parts with no content type, and both arms' outputs were flagged "broken" for keeping them. The check now counts only problems the edit introduced. All held-out SpreadsheetBench outputs were re-checked; only 41589 changed (A and B, reps 1–2). Pass/fail was not touched.

## Per arm and benchmark

| Bench | Arm | Correct per repeat | Clean per repeat (of outputs) | Median s per repeat | Mean s | Max s | $ / task (list-price equiv.) | No output |
|---|---|---|---|---|---|---|---:|---|
| SpreadsheetBench Verified | A | 258 / 260 / 256 | 232/300 / 233/300 / 230/300 | 21.2 / 21.1 / 21.1 | 30 / 25 / 28 | 371 / 163 / 431 | 0.082 | 0 / 0 / 0 |
| SpreadsheetBench Verified | B | 255 / 257 / 255 | 295/299 / 297/300 / 296/300 | 19.9 / 18.9 / 18.8 | 27 / 26 / 25 | 561 / 508 / 350 | 0.114 | 1 / 0 / 0 |
| Tickmark hard (12) | A | 5 / 5 / 5 | 11/12 / 11/12 / 12/12 | 27.8 / 28.2 / 28.0 | 30 / 29 / 30 | 43 / 41 / 40 | 0.096 | 0 |
| Tickmark hard (12) | B | 5 / 5 / 5 | 12/12 / 12/12 / 12/12 | 22.0 / 22.9 / 22.9 | 25 / 25 / 26 | 45 / 42 / 48 | 0.125 | 0 |

Stability per task: on SpreadsheetBench, A passed 251 tasks 3/3, 9 tasks 2/3, 3 tasks 1/3 and 37 tasks 0/3. B passed 248, 9, 5 and 38. Only one task splits the arms in every repeat (38703, example 3).

What A's flagged files lost, over 900 runs. One run can count in several rows.

| What changed outside the task | A runs | B runs |
|---|---:|---:|
| Cell styles changed (median 11 cells, max 21,383) | 116 | 8 (median 5, max 30) |
| Parts dropped | 85 | 0 |
| Printer settings dropped | 65 | 0 |
| A defined name dropped (mostly the hidden autofilter range) | 18 | 0 |
| Values or formulas changed outside the answer | 13 | 6 |
| Custom XML parts dropped | 10 | 0 |
| **Sheet protection removed** | 9 | 0 |
| Drawing parts dropped (all empty in this task) | 3 | 0 |
| Merged cells removed (asked for by the task) | 3 | 0 |

B's 11 flagged runs, all agent choices:

- **42216** (3 runs): the agent inserted a row, which moves 338 cells below it.
- **47766** (3 runs): the task says "change the values in table J39:O53", but only K40 is scored. The agent formatted the cells it wrote.
- **38985** (2 runs): the agent widened the answer from D8:D11 to D8:G11 and said so.
- **50971** (1 run): the task asked for the layout of G3:K14, but only G3:G13 is scored.
- **33722** (1 run): the task asked for column E to be formatted, and the agent formatted the header too.

## Three examples for launch material

**1. Right answer, damaged file: the staff attendance sheet (SpreadsheetBench 11842).** *"Use the COUNTIFS formula … to calculate the full-year attendance for each individual … by setting the criteria to a specific person's name from a dropdown list in cell O3 in the Total sheet."*

- **A** got the right answer in all 3 repeats, and its own check in LibreOffice agreed. In 2 of the 3 runs, it also left these changes:
  - It removed **sheet protection from 3 sheets**.
  - It dropped the printer settings of all 13 sheets.
  - It changed the style of **1,957 cells**.

  A's own note mentions only the printer settings: "saving the file dropped the sheets' stored printer settings, so check page setup before printing." SpreadsheetBench counts all 3 runs as passes.
- **B** got it right 3 times, with every file clean (30–54 s).

This is not rare. In 40 of 300 held-out tasks, A got the answer right in all 3 repeats and left the file damaged each time. In two of them (35739, 54513) a protected sheet came back unprotected. No value-only benchmark sees any of it.

**2. The same answers, every file clean, in less time: Tickmark's hard cases.** These are 12 three-statement, LBO, cash-sweep and debt-waterfall models.

- Both arms built the same 5 models correctly in every repeat, and failed the same 7.
- B was faster on median (22.9 s against 28.0 s), and all 36 of its files were clean.
- A changed one cell's style outside the model in 2 of 3 runs (13_06).

Tickmark is a modelling benchmark. The tool does not make the model a better analyst, and it does not get in the way either.

**3. Counter-example, keep it honest: "First unmerge any merged cells" (SpreadsheetBench 38703).** This is the only task that splits the arms in every repeat. A passed it 3/3. B failed it 3/3.

- `xle` has no unmerge command. B wrote the formulas, explained that H10 is hidden inside the merged block H2:O10, and gave the user the Excel steps to unmerge. It did not work around the tool, and left the file clean.
- The checker reads H10 as empty, so B fails.
- A unmerged by rewriting the file. Our integrity check flags that as "merged cells removed", even though the task asked for it.

**This is a capability gap: add `xle unmerge` (and `merge`).**

## Caveats

- **Our checker, not the official one.** The upstream SpreadsheetBench repo has no licence, so `run.py` re-implements its rule:
  - LibreOffice recalc, then the cells of `answer_position` compared one by one.
  - Numbers and numeric strings rounded to 2 decimals, dates compared as day serials.
  - Times compared as HH:MM; empty and None are equal.
  - Both sides must have the same type.

  We did not run the official `evaluation.py` on these outputs, so small differences are possible.
- **The answer range is in the prompt.** We append "Put the answer in 'Sheet'!RANGE" (the dataset's `answer_position`) to every task. That tells the agent exactly where the checker looks. We did not confirm whether upstream's own inference prompt does the same. Our prompt also asks for `output.xlsx`. A leaderboard entry would need the official prompt format.
- **One test case per task.** Verified ships one input/answer pair per task. The original 912-task set has 3 test cases per task and reports soft and hard pass rates. Our numbers are the Verified-style pass rate and not comparable to the 912-task board.
- **Noise.** 3 repeats, 300 tasks. A and B differ by 1–5 tasks per repeat, within each arm's own spread (A ranged 4 tasks, B 2 tasks). Report it as a tie. On the dev split, the gap was also 0–2 tasks either way.
- **Our integrity check is strict.** It counts any change outside the scored range, even when the task text asks for more than the scored range (B's 47766, 50971) or explicitly asks for it (A's unmerge in 38703). It counts all style changes equally. Printer settings and the hidden autofilter name matter less to most users than sheet protection or 1,957 restyled cells. That is why the loss table above is broken down by kind.
- **Arm A is not a straw man.** It is Claude Code's usual toolbox, and it often finds LibreOffice and checks its own work. On risky files it often edits the XML by hand. A careful human using openpyxl would do about as well.
- **One model.** Sonnet via Claude Code only. Other models or agents may use the tool differently.
- **Tickmark comparison.** Tickmark's own leaderboard (12 hard cases, graded with Excel) lists Claude Sonnet 5 at 6/12 and Opus 5.5 at 7/12. Our 5/12 uses LibreOffice as the engine and our prompt wrapper, so it is not the same measurement.
- **Cost.** B is about 40% more per task at list price, from more turns and more input tokens. Shortening the skill and the `xle` reports is the obvious next step. It does not affect the subscription runs.

## Submitting to the official SpreadsheetBench leaderboard (not done)

The leaderboard at [spreadsheetbench.github.io](https://spreadsheetbench.github.io/) has tabs for "V2 - Full", "V1 - Full (912)" and "V1 - Verified (400)". To submit, per that page:

1. **Email** `spreadsheetbench@gmail.com` with:
   - **The running log** of inference: the model inputs, outputs and the necessary intermediate steps.
   - **The output files** the system produced.
   - **The results JSON** from the **unmodified official evaluation code** (`evaluation/evaluation.py` in [RUCKBReasoning/SpreadsheetBench](https://github.com/RUCKBReasoning/SpreadsheetBench)). It reports `soft_restriction` and `hard_restriction` per task.
2. They review and verify submissions "in batches once per week". The answer files are public, so their check is a review of the logs and outputs, not a hidden test set.

What we would have to do first:

- **Run all 400 Verified tasks**, not just our 300 held-out ones. The dev 100 were used for tuning, so say so in the submission.
- **Save full transcripts.** The harness keeps only the final message and metrics. It would need `--output-format stream-json` saved per run.
- **Use the official prompt and file layout.** Name outputs as upstream expects, check whether their inference prompt states `answer_position` and match it, and drop our "Save the result as output.xlsx" wrapper.
- **Score with the official script and its LibreOffice re-save** (`open_spreadsheet.py`), not our re-implementation. Report its numbers even if they differ from ours.
- **Decide what to submit.** The leaderboard ranks correctness only, so arm B would rank about level with plain Claude. Our differentiator (files left clean) is not measured there. Submit only if a "Claude + xle" entry at about 85% helps the launch story.
- The data is CC-BY-SA-4.0. Sending outputs derived from their files back to them is fine; publishing the files elsewhere needs attribution and share-alike.
