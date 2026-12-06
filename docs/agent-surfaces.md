# Agent surfaces: test results (2026-11-30)

## Summary size (5+ corpus files)

`xle summary FILE` (text) and `--json`, tokens counted with tiktoken `cl100k_base` as a proxy
(Claude's tokenizer differs slightly).

| file | size | sheets | text tokens | json tokens |
|---|---:|---:|---:|---:|
| poi_monthly_budget.xlsx | 18 KB | 1 | 133 | 172 |
| poi_lo_sparklines.xlsx | 1796 KB | 2 | 172 | 196 |
| gov_us_bls_cpi.xlsx | 147 KB | 2 | 167 | 186 |
| poi_chartsheet_pivots.xlsx | 29 KB | 7 | 304 | 357 |
| poi_dv_table_range.xlsx | 113 KB | 2 | 452 | 595 |
| poi_structured_refs.xlsx | 317 KB | 5 | 500 | 596 |
| poi_57181_macros_charts.xlsm | 326 KB | 9 | 527 | 643 |
| gov_us_eia_steo.xlsx | 1070 KB | 28 | 1518 | 1738 |

Speed: summary of the 82 MB World Bank file (850k-row sheet) takes 1.2 s; the 6.9 MB QCEW file 0.15 s.

## End to end: Claude Code + MCP server

Scratch dir with a copy of `poi_lo_sparklines.xlsx` (2 charts, pivot, 11 sparklines, comments,
images, a table) as `sales.xlsx`; `claude -p --mcp-config mcp.json --strict-mcp-config` with only
the six `mcp__xlsx__*` tools allowed. Prompt: set Q4 for Camembert to 3500 and Lavash to 1600,
write "Updated by agent" in `'Basic features'!G2`, diff, save as `sales_updated.xlsx`.
9 turns, $0.29. Tool calls (excerpt):

```text
[tool_use] xlsx_open {"path": "sales.xlsx"}
[tool_result] sales.xlsx: 2 sheets, 1 tables, 2 charts, 1 pivots, 4 images
- 'Basic features' (A1:G25, 25 rows, 6 formulas, 7 merged, 1 cond formats, 2 charts, 1 comments)
  table Таблица1 A2:E13: Item | Sum for Q1  |  Sum for Q2  | Sum for Q3 | Sum for Q4
- 'Advanced features' (A1:F16, 15 rows, 4 merged, 1 pivots, 4 images)
[tool_use] xlsx_read_range {"path": "sales.xlsx", "sheet": "Basic features", "formulas": true, "records": false}
[tool_use] xlsx_set_cells {"path": "sales.xlsx", "sheet": "Basic features", "edits": [{"cell": "E5", "value": 3500}, {"cell": "E10", "value": 1600}, {"cell": "G2", "value": "Updated by agent"}]}
[tool_result] set 3 cell(s)
  'Basic features'!E5: 3060 → 3500
  'Basic features'!E10: 1434 → 1600
  'Basic features'!G2: (empty) → "Updated by agent"
[tool_use] xlsx_diff {"path": "sales.xlsx"}
[tool_result] 3 cell(s) changed in 'Basic features'. 34 of 36 parts byte-identical (same compressed bytes). In edited
sheets, everything except the listed cells is byte-identical. Expected bookkeeping: xl/workbook.xml. Nothing else changed.
[tool_use] xlsx_save {"path": "sales.xlsx", "out_path": "sales_updated.xlsx"}
[assistant] ... The Total cell E13 still holds the old cached value of 27527.01 inside the file. Excel will
recalculate it to 28133.01 when the file opens. The pivot table on 'Advanced features' will keep showing the
old Q4 numbers until you refresh it in Excel (Data → Refresh All).
```

Bench check (`bench/analyze.py sales.xlsx sales_updated.xlsx "Basic features" G2 "Updated by agent"`):
valid zip, 36 → 36 parts, 0 lost parts, 34 identical, no integrity problems, no XML names lost,
feature counts identical (2 charts, 1 pivot, 11 sparklines, 4 images, 2 comments parts, 11 merges),
`valueChanged: 2` (the two intended numeric edits), `styleChanged: 0`, `editOk: true`.
LibreOffice headless opens the file.

## End to end: CLI in a plain shell

`env -i PATH=/usr/bin:/bin:<node>` (no network use, no root), `poi_monthly_budget.xlsx` (chart, 2 tables,
conditional formats, names) as `budget.xlsx`:

```text
$ xle fill budget.xlsx -o budget_march.xlsx --values '{"tblIncome[Amount]":[3100,1200,180],"Simple Monthly Budget!A1":"MARCH BUDGET"}'
set 4 cell(s)
  'Simple Monthly Budget'!C5 (via tblIncome[Amount]): 2500 → 3100
  'Simple Monthly Budget'!C6 (via tblIncome[Amount]): 1000 → 1200
  'Simple Monthly Budget'!C7 (via tblIncome[Amount]): 250 → 180
  'Simple Monthly Budget'!A1: "SIMPLE MONTHLY BUDGET" → "MARCH BUDGET"
check: 4 cell(s) changed in 'Simple Monthly Budget'. 22 of 24 parts byte-identical (same compressed bytes). In edited
sheets, everything except the listed cells is byte-identical. Expected bookkeeping: xl/workbook.xml. Nothing else changed.
wrote budget_march.xlsx
$ xle fill budget.xlsx -o x.xlsx TotalMonthlyIncome=5000; echo exit=$?
xle: TotalMonthlyIncome: defined name TotalMonthlyIncome is the formula "SUM(tblIncome[Amount])", not a cell range; read or write the cells it uses instead
exit=1
```

Bench check: 24 → 24 parts, 0 lost, 22 identical, features identical, `valueChanged: 3` (the three
intended table edits), `styleChanged: 0`, `editOk: true`; LibreOffice opens it and shows "MARCH BUDGET" in A1.
