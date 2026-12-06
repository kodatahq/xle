# FAQ

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

## The basics

**Do I need Excel installed?**
No. xle reads and writes the file format directly. You need Excel (or LibreOffice, or
Numbers) only to look at the result.

**Does my data leave my machine?**
No. The engine runs locally and makes no network calls. When an AI agent uses xle, the
agent sees what the tools return (the cells it reads, the reports), like any other tool
it uses; the file itself stays on your disk.

**Which files does it work with?**
`.xlsx` and `.xlsm` (with macros), including templates (`.xltx`). It converts `.xls`,
`.xlsb`, `.ods` and CSV into new `.xlsx` files. It cannot open password-protected
workbooks. See [What xle does and does not do](what-xle-does.md).

**Will Excel complain when it opens the file?**
It should not: xle writes only what Excel itself would write, and every edit is compared
with the original. If Excel ever reports a problem, please
[report it](troubleshooting.md#excel-says-we-found-a-problem-with-some-content).

**Does it change my original file?**
Only if you ask. The command line writes to `-o NEW.xlsx` unless you pass `--in-place`.
The MCP tools stage edits in memory and write only when the agent calls `xlsx_save`, to
the path it chooses (the plugin's skill tells it to save to a new name unless you asked to
overwrite).

**What does "byte-for-byte" mean, and why should I care?**
An `.xlsx` file is a zip of many parts: one per sheet, the styles, each chart, each pivot,
the macros. xle copies every part you did not edit exactly as it was, without even
decompressing it, and inside an edited sheet it changes only the cells you edited. So
whatever your file contains, including features xle knows nothing about, survives. Other
tools rebuild the file from what they understood and silently drop the rest.

## Results and formulas

**Why does it say "not computed" for some formulas?**
xle stores a formula's result only when it is confident it matches what Excel would show:
its calculator must support every function in the formula and reproduce the values
already saved in the file. Otherwise it leaves the result to Excel, which recalculates
everything when it opens the file. It never guesses a number.

**Are formula results up to date after an edit?**
Yes for what xle could compute (the report lists them). Excel recalculates everything
on open anyway, so the file is always right in Excel. Tools that read saved values
without calculating (pandas, previews) see the results xle stored.

**Can it run my macros?**
No. Macros are kept untouched, and still work in Excel.

**Can it refresh pivot tables?**
No. When a pivot's source data changes, xle marks the pivot to refresh when Excel opens the
file.

## AI agents

**Which agents does it work with?**
Any that speak MCP: Claude Code and Codex (with the plugin), Claude Desktop, Cursor,
VS Code, Windsurf and others (with the MCP server). Agents that can run shell commands can
also use the `xle` command directly.

**Why not let the agent use openpyxl or pandas?**
They rewrite the whole file and drop what they do not model (charts formatting, pivots,
slicers, sparklines, some conditional formats, macros in some cases). The agent will not
notice, and you may not either until later. xle also gives the agent short summaries
instead of thousands of cells, and a diff it can check before saving.

**How do I know the agent changed only what I asked?**
Ask it to show the diff (`xlsx_diff`), or run `xle diff original.xlsx edited.xlsx`
yourself. Every changed cell is listed with its old and new value; anything else that
changed is flagged `ATTENTION`.

**Does the agent read the whole workbook?**
No. `xlsx_open` returns a short overview (sheets, tables, names, counts), and reads are
capped at 500 cells per call with a pointer to the next page. A 100,000-row sheet costs
only the rows the agent asks for.

## The project

**Is it free?**
xle is licensed under the AGPL-3.0. A commercial licence will be available for companies
that cannot meet the AGPL's terms (for example, inside a closed-source hosted product).

**Why can't I `npm install` or `pip install` it?**
The packages are ready but not published yet. Install from the GitHub repo: see
[Getting started](getting-started.md).

**Where do I report a bug or ask for a feature?**
Open an issue on the repo (`kodatahq/xle`), with the command or prompt, the
error, and `xle --version`. Attach the workbook only if it holds nothing confidential.
