# Why xle

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

Agents edit files that people built by hand. Most tools they reach for load the workbook into
an object model and write a new file from it, so whatever the model does not cover is dropped
without a word. xle patches the bytes of the cells it changes and copies everything else as it
was, then proves it with a diff.

## How the common options compare

| | Edit an existing file, keep the rest | Formula results | Runs where | Agent use |
|---|---|---|---|---|
| **xle** | Surgical patch: **30/30** files fully intact after a one-cell edit, median **90%** of zip parts byte-identical ([bench](../bench/RESULTS.md)) | Computes them; reports a value only when it reproduces Excel's saved results, refuses the rest | Locally, Node.js 18+; no Excel, no network | MCP server, CLI, skill, Claude Code and Codex plugin |
| openpyxl | Model rebuild: **4/30** intact; drops images, some charts, extLst and printer settings ([bench](../bench/RESULTS.md)) | None | Python | Used by most Python Excel MCP servers and by Anthropic's `xlsx` skill |
| pandas `read_excel` / `to_excel` | Does not edit: writes a new file with the data only | None | Python | Used for bulk data by most skills |
| LibreOffice headless | Opens and re-exports: its xlsx export is a full rewrite | Recalculates, with some differences from Excel on locale-dependent text parsing | Needs a LibreOffice install | Used to recalculate files written by openpyxl |
| Excel through COM / xlwings | Excel itself opens and saves the file | Exact | Windows or macOS with Excel, a licence and a desktop session | Several MCP servers drive it; not usable in CI or on Linux |
| [haris-musa/excel-mcp-server](https://github.com/haris-musa/excel-mcp-server) | openpyxl plus a package layer it says keeps sheet extensions; **not measured by us yet** | 479-function calculator that refuses what it cannot reproduce | Python | MCP server, ~50 tools |

Numbers come from our benchmark of 30 real-world files (`bench/RESULTS.md`, run 2026-11-30):
open, change one cell, save, then check every part, feature, style, value and relationship.
The full survey of libraries, MCP servers and agent skills is in [landscape.md](landscape.md),
and what xle covers feature by feature is in [feature-matrix.md](feature-matrix.md).

## What xle does not do

No password-protected workbooks; `.xls`, `.xlsb` and `.ods` are converted to `.xlsx`, not
edited in place; macros are kept but not run; pivot tables are kept and marked to refresh, not
recomputed; formula results are stored only when xle's calculator can be trusted for them.
Full list: [what xle does and does not do](what-xle-does.md).
