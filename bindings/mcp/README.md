# @xlehq/mcp

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

This is its MCP server (stdio). The package is not published yet: install it with the
plugin, or with `node ~/.xle/launcher/xle.js setup` for any other MCP client (see
[docs/getting-started.md](../../docs/getting-started.md)). From a checkout:

```sh
cd bindings/node && npm ci && npm run build && cd ../..
claude mcp add xle -- node "$PWD/bindings/mcp/server.js"
```

Full tool reference: [docs/reference/mcp-tools.md](../../docs/reference/mcp-tools.md).

| Tool | Does |
|---|---|
| `xlsx_open` | Open by path, return a compact overview (sheets, header rows, tables, names, counts). |
| `xlsx_read_range` | Markdown or JSON for a range / sheet / table / table column / defined name, capped, with paging. |
| `xlsx_set_cells` | Stage a batch of `{cell, value | formula}` edits in memory (atomic). |
| `xlsx_fill_template` | Stage `{name_or_cell: value}` edits (defined names, table columns, cells). |
| `xlsx_fill_down` | Ctrl+D / Ctrl+R over a range, or one formula filled with relative references. |
| `xlsx_add_sheet` | Add an empty sheet (with cells) or copy a sheet. |
| `xlsx_insert_rows` | Insert / delete rows or columns with every reference updated; proven by undoing it. |
| `xlsx_format` | Number format, bold, italic, underline, fill, font colour, font and size, alignment, wrap, borders, or "like" another cell; style records appended only. |
| `xlsx_create` | A new workbook from scratch, or from a CSV (encoding, delimiter and types detected; never formulas) or a legacy .xls / .xlsb / .ods (lists what is not carried over). |
| `xlsx_export_csv` | A sheet or range as CSV (saved values, ISO dates, UTF-8). |
| `xlsx_layout` | Column widths, autofit, hide/show columns, freeze panes, merge / unmerge (merging never drops values silently). |
| `xlsx_rules` | Data validation (lists, number/date/length limits, custom) and conditional formats (value rules, formulas, text, duplicates, top N, averages, colour scales, data bars). |
| `xlsx_chart` | Column, bar, line, pie or scatter chart from a range. |
| `xlsx_define_name` | Create, re-point or delete a defined name (Name Manager); formulas that use it are recalculated. |
| `xlsx_note` | Add, replace or delete cell notes (Review > New Note); threaded comments are left alone. |
| `xlsx_table` | Insert > Table: make a range an Excel table (style, filters, structured references), optional totals row. |
| `xlsx_link` | Insert > Link: hyperlinks to web or mail addresses or places in the workbook. |
| `xlsx_image` | Insert > Pictures: place a PNG, JPEG or GIF at a cell, with alt text. |
| `xlsx_rename_sheet` | Rename a sheet; formulas, names, charts, pivots, links and controls follow. |
| `xlsx_delete_sheet` | Delete a sheet and its parts; refused while referenced, or references become #REF! (force), as Excel does. |
| `xlsx_features` | Comments, merged ranges, conditional formats, validations, links, tables, chart series, pivots, panes, names. |
| `xlsx_xml` | Raw XML, read-only: part list, a part, or the stored XML of some cells. |
| `xlsx_calc` / `xlsx_recalc` | Trusted formula results (what-if), or store them as cached values. |
| `xlsx_find` | Rows containing every search term, cells labelled by header; streams large sheets. |
| `xlsx_inspect` | Model audit (likely bugs, sign conventions), model map (`model`), model self-check with input perturbation (`check`), formula errors, precedents / dependents, goal seek. Write tools also audit the cells they wrote. |
| `xlsx_diff` | Staged state vs file as opened, or two files: changed cells, changed parts, lossless verdict. |
| `xlsx_save` | Atomically write the staged workbook to `out_path`. |

Files are addressed by path; pass absolute paths (relative ones resolve against the
server's working directory). Edits store the formula results xle can trust; Excel
recalculates everything on open (the recalc-on-open flag is set).
