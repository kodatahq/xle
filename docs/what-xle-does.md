# What xle does and does not do

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

## The problem it solves

Most tools that write spreadsheets (pandas, openpyxl, exceljs, SheetJS, and the AI agents
built on them) work like this: read the whole file into memory, then write a brand new
file from what they understood. Anything they did not understand is lost on the way: a
chart's formatting, a pivot table, a slicer, macros, a sparkline, a data validation list, a
custom number format. Often nobody notices until the file is back in someone's hands.

xle works the other way round. It copies the original file and changes only the bytes
that hold the cells you edited. Every other part of the file (the chart, the pivot, the
macros, the other 10,000 cells) is copied byte for byte, still compressed. After each edit
it compares the new file with the original and tells you, in plain words, what changed:

```text
check: 3 cell(s) changed in Data, Summary. 14 of 16 parts byte-identical (same compressed
bytes). In edited sheets, everything except the listed cells is byte-identical.
Nothing else changed.
```

If something else did change, the check says so (`ATTENTION`) instead of `Nothing else
changed.`

## What it does

**Look inside a workbook** without Excel: sheets, tables, named cells, charts, pivots,
comments, validation lists, conditional formats, formulas (`xle summary`, `read`,
`features`, `find`). Output is short and readable by people and AI agents.

**Edit cells**: values, formulas, dates, whole columns of a table, named cells of a
template (`xle set`, `fill`, `fill-down`). The cell keeps its format.

**Change structure safely**: insert or delete rows and columns, add, copy, rename or
delete sheets, sort. Every reference follows (formulas on all sheets, named ranges,
charts, pivot sources, conditional formats, validation, merged cells). Each structural
change is checked by undoing it in memory and comparing with the original. What cannot be
done safely is refused with the reason, never half done.

**Format**: bold, colours, number formats, borders, alignment, column widths, frozen
panes, merges, data validation (drop-down lists), conditional formats, simple charts
(column, bar, line, pie, scatter), Excel tables, named ranges, cell notes, hyperlinks and
pictures. New formats are added; existing ones are never
changed, so other cells that share a style are not affected.

**Calculate**: compute formula results, run a what-if without writing anything (`xle
calc`), store results so tools that do not recalculate (pandas, previews) see current
numbers, goal seek, trace what a cell depends on. xle reports a result only when it can
trust it: its calculator must reproduce the values Excel saved in the file and support
every function involved. Otherwise it says "not computed" and why, and Excel recalculates
when the file is opened.

**Check a model**: formula errors (`#DIV/0!`, `#REF!`…), and patterns that are often bugs:
a typed number among formulas, a total that stops one row short, double counting, text
used in arithmetic, approximate lookups (`xle errors`, `audit`, `check`).

**Create** new workbooks from scratch or from a CSV file; convert old `.xls`, `.xlsb` and
`.ods` files to `.xlsx` (values, formulas, merges and names; it lists what it could not
carry over).

**Compare** two versions of a workbook cell by cell (`xle diff`).

All of it runs locally: no network access, no account, no data leaves your machine.

## What it does not do

- **Open password-protected (encrypted) workbooks.** Remove the password in Excel first
  (File > Info > Protect Workbook > Encrypt with Password, clear the box).
- **Edit `.xls`, `.xlsb` or `.ods` in place.** It converts them to a new `.xlsx`; their
  formatting, charts and macros are not carried over (the conversion lists what was left
  out). Google Sheets and Numbers files: export them as `.xlsx` first.
- **Run macros (VBA)** or edit them. Macros in an `.xlsm` are kept exactly as they were.
- **Create or refresh pivot tables.** Existing pivots are kept, and when their source data
  changes xle marks them to refresh when Excel opens the file.
- **Restyle an existing chart** (colours, axes, labels). It keeps charts as they are and
  can add new simple ones.
- **Edit part of an array formula** (a legacy `{=…}` formula or data table spread over
  several cells): edit the whole range in Excel. Dynamic-array formulas that spill are
  supported.
- **Calculate every Excel function.** Functions its calculator does not implement (and
  anything depending on them) are reported as "not computed"; Excel calculates them when
  it opens the file. Values are never guessed.
- **Show the spreadsheet** (render, print, export PDF). Use Excel, LibreOffice or a viewer.
- **Recover a damaged file.** It refuses to open a file that is not a valid workbook and
  says so.

## How you use it

- **In Claude Code or Codex**: install the plugin and ask in plain words ("update the
  October numbers in /path/report.xlsx and show me what changed"). The agent uses the MCP
  tools; the skill tells it to look before editing and to check the diff before saving.
- **In other AI apps** (Claude Desktop, Cursor, VS Code…): add the MCP server.
- **In a terminal or a script**: the `xle` command. Every command takes `--json` for
  machine-readable output.
- **In code**: Rust, Node.js and Python libraries (see [xle for developers](developers.md); the
  packages are not published yet).

See [Getting started](getting-started.md) to install, and [Use cases](use-cases/README.md)
for worked examples.
