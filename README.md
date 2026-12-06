<h1>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg">
  <img alt="xle: give your agent Excel superpowers." src="docs/assets/banner-light.svg" width="720">
</picture>
</h1>

**xle lets your AI agent (Claude, Codex, any MCP agent) open, read, edit, calculate and create
Excel files, without breaking charts, formulas or macros.**

> **84%** of [SpreadsheetBench](https://spreadsheetbench.github.io/) tasks done right with the
> file left intact, with xle, against **68%** with Python + openpyxl. Same agent and model
> (Claude Sonnet), 300 held-out tasks, 3 repeats.
> [Benchmarks](#benchmarks) · [how we measured](docs/benchmark-results.md)

[![Homepage: xle.mrpt.dev](https://img.shields.io/badge/homepage-xle.mrpt.dev-0f766e)](https://xle.mrpt.dev/)
[![Licence: AGPL-3.0 or commercial](https://img.shields.io/badge/licence-AGPL--3.0%20%7C%20commercial-0f766e)](#licence)
[![Platforms: macOS, Linux, Windows](https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-0f766e)](docs/getting-started.md)
[![MCP server](https://img.shields.io/badge/MCP-server-0f766e)](docs/reference/mcp-tools.md)

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

![You ask Claude Code to add October's revenue and costs to monthly-report.xlsx. Claude opens the workbook with xle, reads the data and the formulas, sets three cells, and the diff reports 11 cells changed (the inputs and the formulas that depend on them), 14 of 16 parts byte-identical, nothing else changed.](docs/assets/agent-demo.gif)

<sub>A real Claude Code session (Sonnet, xle plugin) on
[`monthly-report.xlsx`](docs/samples/monthly-report.xlsx), replayed from its
[transcript](docs/assets/agent-demo.json): request, tool calls, results and reply verbatim,
long results cut to their first lines, waits shortened.</sub>

## Install from your agent

**Claude Code**: type these two lines in a session. xle works right away, no restart.

```text
/plugin marketplace add kodatahq/xle
/plugin install xle@xle
```

**Codex**: type `/plugins`, add the marketplace `kodatahq/xle`, then install **xle**
([step by step](docs/quickstart.md)).

You need Node.js 18+. The engine comes prebuilt for macOS, Linux and Windows: no Excel, no
Rust, no account, and your files never leave your machine. Claude Desktop, Cursor and
other MCP apps, or the `xle` command line: [other ways to install](docs/getting-started.md).

## Try it

Ask in plain words with the path to your file. You do not need to say "xle".

- "What's in ~/Downloads/report.xlsx?"
- "Add October to ~/reports/monthly.xlsx, revenue 48,200 and costs 39,100, and show me what changed."
- "Check ~/models/budget.xlsx for formula mistakes. Don't change anything."
- "Compare ~/v1.xlsx and ~/v2.xlsx."

Or type `/xle:demo` in Claude Code for a one-minute tour on a sample workbook.

## What it does

- **Understand** a workbook in a few hundred tokens: sheets, tables, names, formulas, charts,
  pivots. Read any range as Markdown or JSON, find values, trace formulas.
- **Edit safely**: set cells, fill templates by field name, add rows, columns and sheets,
  format, name ranges, add notes and links. Tables grow like they do in Excel, and inserting
  rows updates every formula, chart and rule that points at them.
- **Compute**: recalculate, run what-ifs without writing anything, and goal-seek an input.
- **Build** new workbooks from scratch or from data, with formulas, tables and charts.
- **Check** a model for errors, typed-in totals and ranges that stop short.
- **Import** CSV, `.xls`, `.xlsb` and `.ods`; export any sheet to CSV.
- **Compare** two versions cell by cell.

**The lossless guarantee.** xle never rebuilds the file. It rewrites only the cells you
changed; every other part of the workbook is copied byte for byte, still compressed. Each
edit ends with a diff that lists the changed cells and checks that nothing else moved, so
the agent can prove it to you before it saves. Saves go to a new file unless you ask to
overwrite. What it does not do (password-protected files, running macros, refreshing
pivots): [what xle does and does not do](docs/what-xle-does.md).

## Why xle

Most tools agents reach for (openpyxl, pandas, exceljs) load the workbook into a model and
write a new file, dropping whatever the model does not cover ([benchmarks](#benchmarks)).
LibreOffice headless rewrites the whole file, and driving
Excel needs Windows or a Mac with Excel and a desktop session. xle runs anywhere Node.js does.
The full comparison, including other Excel MCP servers: [why xle](docs/why-xle.md).

## Benchmarks

On 30 real-world files, edited one cell each, xle kept all 30 fully intact; openpyxl kept 4
and exceljs 2. The agent tasks come from [SpreadsheetBench](https://spreadsheetbench.github.io/), a public benchmark of
real spreadsheet tasks ([paper](https://arxiv.org/abs/2406.14991), [dataset](https://huggingface.co/datasets/KAKA22/SpreadsheetBench)): on 300 held-out Verified
tasks, the same agent was as accurate with Python as with xle, but left the file damaged far
more often.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/bench-intact-dark.svg">
  <img alt="Files left fully intact after a one-cell edit, out of 30: xle 30, excelize-wasm 29, modern-xlsx 21, xlsx-populate 11, openpyxl 4, exceljs 2, hucre 2, SheetJS CE 0." src="docs/assets/bench-intact-light.svg" width="720">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/bench-agents-dark.svg">
  <img alt="Agent tasks right and undamaged, out of 300, Claude Sonnet: xle 84%, Python + openpyxl 68%, negokaz excel-mcp-server 66%, haris-musa excel-mcp-server 53%, Node + exceljs 16%." src="docs/assets/bench-agents-light.svg" width="720">
</picture>

<sub>Agent tasks: [SpreadsheetBench](https://spreadsheetbench.github.io/) Verified, 300 held-out tasks; we used it to
measure and improve xle. Full results and method: [library benchmark](bench/RESULTS.md),
[agent benchmark](docs/benchmark-results.md), [other tools](docs/agent-eval-arms.md).
Charts drawn by [`bench/charts/make-charts.mjs`](bench/charts/make-charts.mjs).</sub>

## Use cases

- **Fix a financial model**: find the `#DIV/0!`, the hard-coded total and the short `SUM`,
  fix only those cells. [Guide](docs/use-cases/audit-a-workbook.md)
- **Fill a template**: invoices, quotes and forms filled by field name from JSON.
  [Guide](docs/use-cases/fill-template.md)
- **Update a recurring report** without breaking its chart, table or conditional formats.
  [Guide](docs/use-cases/monthly-report.md)
- **Clean up and import data**: turn a CSV export into a formatted workbook with a summary
  and a chart. [Guide](docs/use-cases/import-csv.md)
- **Review changes** between two versions someone sent you.
  [Guide](docs/use-cases/compare-versions.md)

## Documentation

[Quickstart](docs/quickstart.md) ·
[Examples](docs/use-cases/README.md) ·
[MCP tools](docs/reference/mcp-tools.md) ·
[CLI](docs/reference/cli.md) ·
[Troubleshooting](docs/troubleshooting.md) ·
[FAQ](docs/faq.md) ·
[For developers](docs/developers.md) (libraries for Node.js, Python and Rust, build and test)

## Contributing

Pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) for how to build and
test, and sign the one-time [contributor licence agreement](CLA.md) on your first pull
request. Bug reports with a sample file help too: open an issue, and remove anything
private from the workbook first.

## Licence

xle is licensed under the [GNU Affero General Public License v3.0](LICENSE)
(`AGPL-3.0-only`). A commercial licence is available for companies that cannot meet the
AGPL's terms, for example to ship xle inside a closed-source product, a hosted service or an
agent platform. To ask about it, open an issue in this repository.

Copyright (C) 2026 the xle authors. Contributing: [CONTRIBUTING.md](CONTRIBUTING.md).
Security issues: [SECURITY.md](SECURITY.md).
