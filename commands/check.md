---
description: Audit an Excel model for formula errors and likely bugs, without changing it
argument-hint: <path/to/workbook.xlsx> [sheet or range]
---

Audit the Excel workbook at: $ARGUMENTS

Use the xle MCP tools (absolute paths). Do not edit or save anything.

1. `xlsx_open` the file for the overview.
2. `xlsx_inspect` with `what: "errors"` for cells that evaluate to an Excel error.
3. `xlsx_inspect` with `what: "model"` for the model map: notes with sign, unit and period
   conventions, rows still empty, links between sheets, outputs.
4. `xlsx_inspect` with `what: "audit"` (scoped to the sheet or range if one was given) for
   likely model bugs: double counting, typed-in results, ranges that stop short, signs that
   break the sheet's own conventions.
5. `xlsx_inspect` with `what: "check"` and `since_open: false`: each input is raised 10% and the
   outputs recomputed. Flag outputs that do not move, and costs that raise profit.
6. For each finding worth acting on, `xlsx_read_range` the cells around it (with formulas)
   to confirm it is real, and trace precedents with `xlsx_inspect` if the cause is unclear.

Report each confirmed problem with its cell address, what is wrong, and the fix you would
make. Say which findings you checked and dismissed, and why.
