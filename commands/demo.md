---
description: Try xle in one minute: build a sample workbook in a temp folder, edit it, recalculate and show the diff
allowed-tools: Bash(mktemp:*), mcp__plugin_xle_xle
---

Give the user a short guided tour of xle on a throwaway workbook. Work in this new,
empty temporary folder (call it DIR): !`mktemp -d "${TMPDIR:-/tmp}/xle-demo.XXXXXX"`

Use only the xle MCP tools (`xlsx_*`). Do not use Python, openpyxl or pandas, and do not
touch any other file. Keep each step's explanation to one or two sentences.

1. **Create** `DIR/budget.xlsx` with `xlsx_create`: sheet `Budget` with
   A1 `Item`, B1 `Qty`, C1 `Price`, D1 `Total`; rows 2 to 4 for `Laptops` (3, 1200),
   `Monitors` (5, 300) and `Desks` (4, 450); `D2:D4` = `=B2*C2` (relative refs adjust per
   row); A5 `Total`, D5 `=SUM(D2:D4)`. Then `xlsx_recalc` and `xlsx_save` it to the same
   path, so the file has computed values.
2. **Open** it with `xlsx_open` and show the overview in a few lines.
3. **Edit**: `xlsx_set_cells` Monitors quantity B3 5 → 8. The edit is staged in memory;
   nothing is written yet.
4. **Calculate**: `xlsx_calc` with targets `Budget!D3` and `Budget!D5` computes the new
   totals from the staged edit (mention that `xlsx_calc` with `edits` gives a what-if without
   staging anything). Then `xlsx_recalc` so the stored results of D3 and D5 match.
5. **Diff**: `xlsx_diff` on the file. Point out that only B3, D3 and D5 changed and that
   the verdict says nothing else did.
6. **Save** to `DIR/budget-v2.xlsx` with `xlsx_save` (the original stays as it was).

End with: the two file paths, a one-line summary of what changed (old → new grand total),
and three things to try next on the user's own files, as copyable prompts:

- `/xle:summary /path/to/your/workbook.xlsx`
- `/xle:check /path/to/your/model.xlsx`
- "In /path/to/your/model.xlsx, set Inputs!B4 to 1200, show me the diff, then save a copy."

Tell them to pass absolute paths, and that xle edits only the cells they ask for: charts,
pivots, macros, styles and everything else stay byte-for-byte.
