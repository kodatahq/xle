# Agent eval: other open-source Excel tools (arms C, D, E)

Same harness as [agent-eval.md](agent-eval.md): `claude -p` headless, Sonnet, same prompt, Claude subscription (never the API). Each new arm is sandboxed the way arm B is: only its own tool, the same Bash deny-list for every other interpreter and zip tool, and one system-prompt line naming the toolbox. Harness: [bench/agent](../bench/agent/README.md).

## Tools and licences

The 2-3 most used open-source Excel tools for agents, licence read before anything was installed. All three are MIT, which allows running them and publishing results. No GRID software was installed or run.

| Arm | Tool | Version | Licence | What the agent gets |
|---|---|---|---|---|
| A | python + openpyxl + pandas | openpyxl 3.1.5 | MIT / BSD-3 | Claude's usual way, no hint |
| B | xle + skill (ours) | this repo | | the xle CLI + SKILL.md |
| C | [haris-musa/excel-mcp-server](https://github.com/haris-musa/excel-mcp-server) (~4.4k stars, PyPI) | 2.3.8 | MIT | MCP server, 46 tools (read/write ranges, rows/cols, formats, CF, DV, tables, charts, pivots, formula engine) |
| D | [negokaz/excel-mcp-server](https://github.com/negokaz/excel-mcp-server) (~1k stars, npm, Go/excelize) | 0.12.0 | MIT | MCP server, 6 tools (describe, read, write, create table, copy sheet, format) |
| E | [exceljs](https://github.com/exceljs/exceljs) (~15.5k stars, npm) | 4.4.0 | MIT | Node.js with exceljs; `node` is the only interpreter |

Considered and not used: sbroenne/mcp-server-excel (MIT, but drives real Excel on Windows), Formualizer (Apache-2.0; a formula engine, not a file-editing tool), LibreOffice headless (MPL-2.0; it is already the grader's recalc engine, so it would grade itself).

## Results

All runs: Sonnet, same prompt, Claude subscription. **Right and undamaged** (the headline, as in [agent-eval.md](agent-eval.md)) counts a task only if the checker passes *and* our integrity check finds no damage: no lost parts or features, no broken XML or table headers, no cell or style changes outside the task's cells.

### Held-out (SSB Verified 300, Tickmark leaderboard 12), 1 repeat per arm

A and B are repeat 1 of the held-out run (`bench/agent/results/ho-rep1`, not kept in the repository); their 3-repeat totals (SSB Verified: A 67%, B 84% right and undamaged) match repeat 1. C/D/E: run `arms-ho`. Arm C timed out (20 min) on 2 SSB Verified tasks; they count as failures.

| Bench (tasks x repeats) | Arm | Toolbox | Correct | **Right and undamaged** | Files undamaged (of outputs) | Median s | Mean s | Turns |
|---|---|---|---:|---:|---:|---:|---:|---:|
| ssbv (300 x 1) | A | python/openpyxl | 258/300 (86%) | 203/300 (68%) | 232/300 (77%) | 21 | 30 | 4.2 |
| ssbv (300 x 1) | B | xle + skill | 255/300 (85%) | 251/300 (84%) | 295/299 (99%) | 20 | 27 | 5.5 |
| ssbv (300 x 1) | C | excel-mcp-server (haris-musa) | 243/300 (81%) | 160/300 (53%) | 191/297 (64%) | 18 | 32 | 9.7 |
| ssbv (300 x 1) | D | excel-mcp-server (negokaz) | 203/300 (68%) | 199/300 (66%) | 284/295 (96%) | 22 | 36 | 8.2 |
| ssbv (300 x 1) | E | node + exceljs | 205/300 (68%) | 48/300 (16%) | 63/300 (21%) | 12 | 14 | 3.5 |
| tickmark (12 x 1) | A | python/openpyxl | 5/12 (42%) | 4/12 (33%) | 11/12 (92%) | 28 | 30 | 4.0 |
| tickmark (12 x 1) | B | xle + skill | 5/12 (42%) | 5/12 (42%) | 12/12 (100%) | 22 | 25 | 5.2 |
| tickmark (12 x 1) | C | excel-mcp-server (haris-musa) | 5/12 (42%) | 5/12 (42%) | 11/12 (92%) | 26 | 27 | 12.5 |
| tickmark (12 x 1) | D | excel-mcp-server (negokaz) | 6/12 (50%) | 6/12 (50%) | 10/12 (83%) | 26 | 28 | 10.8 |
| tickmark (12 x 1) | E | node + exceljs | 6/12 (50%) | 0/12 (0%) | 1/12 (8%) | 15 | 15 | 3.4 |

### Dev (own 16 tasks, SSB Verified dev 30, Tickmark dev 23), 2 repeats per arm

A is r1-rep1/2, B is r2-rep1/2 (current skill), C/D/E are arms-rep1/2. Same tasks, different days.

| Bench (tasks x repeats) | Arm | Toolbox | Correct | **Right and undamaged** | Files undamaged (of outputs) | Median s | Mean s | Turns |
|---|---|---|---:|---:|---:|---:|---:|---:|
| own (16 x 2) | A | python/openpyxl | 30/32 (94%) | 28/32 (88%) | 18/22 (82%) | 20 | 22 | 4.4 |
| own (16 x 2) | B | xle + skill | 31/32 (97%) | 31/32 (97%) | 22/22 (100%) | 8 | 11 | 4.6 |
| own (16 x 2) | C | excel-mcp-server (haris-musa) | 28/32 (88%) | 10/32 (31%) | 0/22 (0%) | 14 | 13 | 7.0 |
| own (16 x 2) | D | excel-mcp-server (negokaz) | 24/32 (75%) | 24/32 (75%) | 20/22 (91%) | 14 | 14 | 6.1 |
| own (16 x 2) | E | node + exceljs | 23/32 (72%) | 9/32 (28%) | 2/22 (9%) | 11 | 37 | 4.6 |
| ssbv (30 x 2) | A | python/openpyxl | 53/60 (88%) | 45/60 (75%) | 47/60 (78%) | 21 | 35 | 4.7 |
| ssbv (30 x 2) | B | xle + skill | 55/60 (92%) | 55/60 (92%) | 59/60 (98%) | 15 | 19 | 4.7 |
| ssbv (30 x 2) | C | excel-mcp-server (haris-musa) | 56/60 (93%) | 39/60 (65%) | 40/59 (68%) | 17 | 19 | 7.4 |
| ssbv (30 x 2) | D | excel-mcp-server (negokaz) | 48/60 (80%) | 48/60 (80%) | 60/60 (100%) | 19 | 24 | 6.8 |
| ssbv (30 x 2) | E | node + exceljs | 49/60 (82%) | 14/60 (23%) | 18/60 (30%) | 12 | 14 | 3.6 |
| tickmark (23 x 2) | A | python/openpyxl | 28/46 (61%) | 28/46 (61%) | 45/46 (98%) | 26 | 42 | 4.2 |
| tickmark (23 x 2) | B | xle + skill | 25/46 (54%) | 24/46 (52%) | 45/46 (98%) | 20 | 35 | 4.5 |
| tickmark (23 x 2) | C | excel-mcp-server (haris-musa) | 26/46 (57%) | 26/46 (57%) | 45/45 (100%) | 24 | 24 | 9.6 |
| tickmark (23 x 2) | D | excel-mcp-server (negokaz) | 23/46 (50%) | 23/46 (50%) | 44/46 (96%) | 20 | 22 | 8.5 |
| tickmark (23 x 2) | E | node + exceljs | 26/46 (57%) | 10/46 (22%) | 14/46 (30%) | 13 | 15 | 3.8 |

## What each tool can't do (from the failures)

- **C, haris-musa excel-mcp-server.** Most accurate of the three (SSB Verified dev 93%, held-out 81%), but it saves through openpyxl, so it damages the file on most real workbooks: 0/22 own-task outputs undamaged, 40/59 on SSB Verified. It drops custom document properties, printer settings, comment drawings and chart style/colour parts, and on some files images, the theme, conditional-format extensions and sheet protection; 22 outputs had style changes. Held-out SSB Verified (297 outputs): 62 with style changes, 39 lost printer settings, 11 lost defined names, 6 lost sheet protection, 9 changed cells outside the task. Its large tool list costs context (≈205k tokens per SSB task, vs ≈40-85k for D/E) and turns (7.4 per task, vs 4.7 for B). In one smoke run the agent also wrote into `input.xlsx` by mistake (the tools edit in place).
- **D, negokaz excel-mcp-server.** Keeps files intact (excelize edits in place): 60/60 SSB Verified, 20/22 own tasks. But six tools are not enough for many tasks: no row/column insert, no defined names, no recalculation, no rename that keeps table columns in sync (the two damaged own outputs are a header renamed without its table column). Correct 75-80% on dev and 68% held-out, the lowest with E. Held-out damage is rare (11 of 295 outputs: 6 with cells changed outside the task, 3 broken table headers). It cannot create or copy a file, so the agent copies `input.xlsx` with `cp` first.
- **E, Node + exceljs.** Fastest per task (median 12 s) and cheapest in tokens, but exceljs rewrites the whole package and loses what it doesn't model: charts and drawings, pivot tables and caches, custom XML and document properties, printer settings, theme, and in two workbooks the defined names (so formulas that use them read `#NAME?`). 2/22 own-task outputs and 18/60 SSB Verified outputs undamaged; 49 outputs had style changes. Held-out SSB Verified (300 outputs): 178 lost document properties, 131 with style changes, 41 lost printer settings, 21 lost defined names, 15 lost external links. Claude Code's deny-list check also rejected some harmless `cat > script.js <<EOF` commands (counted as denials), which cost turns.

## Summary

- **B (xle + skill) has the most tasks right and undamaged on SSB Verified and our own tasks**: held-out SSB Verified 84%, against 68% for A (python/openpyxl), 66% for D, 53% for C and 16% for E. B is as often correct as A and C (85% vs 86% / 81%) and damages almost no file (99% undamaged).
- **C (haris-musa excel-mcp-server)**, the most used Excel MCP server, gets about as many answers right as A, but it saves through openpyxl and damages a third of the files (64% undamaged held-out, 0/22 on our own real workbooks). It also uses about twice the turns (9.7 per held-out task) and about 200k tokens per dev task.
- **D (negokaz excel-mcp-server)** keeps files intact (96% undamaged) but its 6 tools solve fewer tasks (68% held-out).
- **E (Node + exceljs)** is the fastest (median 12 s) and gets 68% right, but damages most files (21% undamaged held-out): it drops document properties, printer settings, defined names, external links and restyles cells.
- **Tickmark** is hard for every arm (42-50% correct held-out on 12 cases, 50-61% on dev), and B does not lead there: on dev A is best (61% right and undamaged vs B 52%), held-out D is best (50% vs B 42%). With 12-23 cases the gaps are 1-2 tasks. E damages 11 of 12 held-out files.
