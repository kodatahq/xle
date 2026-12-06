# Use cases

Six everyday jobs, step by step, on sample files you can download. Each guide shows two
ways to do it:

- **Ask your agent**: what to type in Claude Code, Codex or any app with the xle MCP
  server. The agent runs the same steps through the `xlsx_*` tools.
- **With the command line**: the `xle` commands, which you can run yourself. Every
  command in these guides is run by CI on each change, so they all work as written.

| Guide | You will |
|---|---|
| [Update a monthly report without breaking its chart](monthly-report.md) | type October's numbers into a report with a table, a chart and conditional formats, and prove nothing else changed |
| [Fill a template](fill-template.md) | fill an invoice template by field name from a JSON file |
| [Build a model from scratch](build-a-model.md) | create a five-year forecast with inputs, formulas, formats and a chart, then self-check it |
| [Audit a workbook for errors](audit-a-workbook.md) | find a `#DIV/0!`, a typed-in total and a sum that stops short, then fix them |
| [Import a CSV and format it](import-csv.md) | turn a sales export into a formatted workbook with a summary sheet and a chart |
| [Compare two versions](compare-versions.md) | see exactly which prices and formulas changed between two files |

## Get the sample files

The samples are in `samples/` on the plugin branch and in `docs/samples/` on `main`.
If you installed the [command-line tool](../getting-started.md#the-xle-command-line-tool):

<!-- norun -->
```sh
cp -r ~/.xle/samples ~/xle-samples && cd ~/xle-samples
```

From a checkout of the repo: `cp -r docs/samples ~/xle-samples && cd ~/xle-samples`.
Run the commands of each guide in that folder. They never change the sample files
themselves (each writes a new file with `-o`), so you can run them again.

| File | What it is |
|---|---|
| `monthly-report.xlsx` | a sales report: a `Monthly` table (Jan to Sep filled in), a summary with formulas, a line chart, a drop-down rule, a red highlight for loss months, a named cell `ReportMonth` |
| `invoice-template.xlsx` | an invoice with named fields (`CustomerName`, `InvoiceNo`, `InvoiceDate`…), a `Lines` table and tax formulas |
| `invoice-1042.json` | the values for one invoice |
| `budget-with-mistakes.xlsx` | a department budget with three planted mistakes |
| `price-list-v1.xlsx`, `price-list-v2.xlsx` | two versions of a price list |
| `sales-2026-q3.csv` | a raw export of 60 orders |
| `logo.png` | a small company logo (160 × 48 px) |

The workbooks were made with openpyxl, another library, so these guides show xle editing
files it did not create. `docs/samples/make_samples.py` rebuilds them.
