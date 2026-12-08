---
description: Summarise an Excel workbook (sheets, tables, names, formulas, charts, pivots) without changing it
argument-hint: <path/to/workbook.xlsx>
---

Summarise the Excel workbook at: $ARGUMENTS

Use the xle MCP tools; do not unzip the file or load it with pandas or openpyxl.

1. `xlsx_open` the file (use an absolute path).
2. For each sheet that matters, `xlsx_read_range` only its header row and the first few data
   rows. Read more only if a sheet's purpose is still unclear.
3. `xlsx_features` for charts, pivots, validations, conditional formats and names, if the
   overview shows any.

Reply with: what the workbook is for, one line per sheet (purpose, size, key columns),
inputs vs. calculated cells, charts and pivots and what they show, and anything that looks
broken (formula errors, hard-coded totals). Do not edit or save anything.
