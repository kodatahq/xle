# Update a monthly report without breaking its chart

**The job:** every month someone types the new numbers into the same report. The report
has a table, summary formulas, a chart, a drop-down rule and conditional formatting. With
most tools, writing the numbers from a script quietly damages some of that. With xle only
the cells you type change, and you get proof.

**Sample:** `monthly-report.xlsx` ([get the samples](README.md#get-the-sample-files)).
January to September are filled in; we add October.

## Ask your agent

> In ~/xle-samples/monthly-report.xlsx, enter October: revenue 48200 and costs 39100 on
> the Data sheet, and set the report month to "October 2026". Show me the summary numbers
> and the diff, then save it as monthly-report-october.xlsx next to the original.

The agent opens the file (`xlsx_open`), reads the table, stages the three cells
(`xlsx_set_cells`), shows the new totals, checks `xlsx_diff` ("Nothing else changed") and
saves with `xlsx_save`.

## With the command line

**1. Look at the workbook.** Before changing anything, see what is in it:

```sh
xle summary monthly-report.xlsx
```
<!-- expect: table Monthly A1:E13 (12 data rows): Month | Revenue | Costs | Profit | Margin -->
<!-- expect: names: ReportMonth=Summary!$B$1 -->

```text
monthly-report.xlsx: 2 sheets, 1 tables, 1 charts, 1 names
- Summary (A1:B8, 7 rows, 6 formulas, 1 charts)
  header row 1: A=Report month | B=September 2026
- Data (A1:E13, 13 rows, 24 formulas, 1 cond formats, 1 validations)
  table Monthly A1:E13 (12 data rows): Month | Revenue | Costs | Profit | Margin
names: ReportMonth=Summary!$B$1
```

**2. Find the row to fill.** The table is called `Monthly`; read it (rows come back as
records, dates as ISO dates). October is row 11 of the sheet:

```sh
xle read monthly-report.xlsx 'Data!A9:C13'
```
<!-- expect: | 11 | 2026-10-01 |  |  | -->

**3. Type the numbers** and write a copy. `ReportMonth` is a named cell, so you can use the
name instead of `Summary!B1`:

```sh
xle set monthly-report.xlsx -o monthly-report-october.xlsx \
  'Data!B11=48200' 'Data!C11=39100' 'ReportMonth=October 2026'
```
<!-- expect: Data!B11: (empty) → 48200 -->
<!-- expect: Summary!B1 (via ReportMonth): "September 2026" → "October 2026" -->
<!-- expect: Nothing else changed. -->

```text
set 3 cell(s)
  Data!B11: (empty) → 48200
  Data!C11: (empty) → 39100
  Summary!B1 (via ReportMonth): "September 2026" → "October 2026"
recalc: 8 cached value(s) written, 22 already current; formula cells: 30 verified …
check: 11 cell(s) changed in Data, Summary. 14 of 16 parts byte-identical (same compressed
bytes). In edited sheets, everything except the listed cells is byte-identical.
Nothing else changed.
wrote monthly-report-october.xlsx
```

Three cells were typed; eleven changed, because xle also computed the formulas that depend
on them (profit, margin, the year-to-date totals) and stored the new results. "verified"
means its calculator reproduced the numbers Excel would show. The original file is
untouched.

**4. Check the totals:**

```sh
xle read monthly-report-october.xlsx Summary
```
<!-- expect: | 3 | Revenue, year to date | 445800 | -->
<!-- expect: | 7 | Months reported | 10 | -->

**5. Check the chart still points at the data.** The chart is not redrawn or rewritten;
its series still cover all twelve months, so October now shows up in Excel:

```sh
xle features monthly-report-october.xlsx --only charts
```
<!-- expect: values: 'Data'!$B$2:$B$13 -->

**6. See every change at once**, any time later:

```sh
xle diff monthly-report.xlsx monthly-report-october.xlsx
```
<!-- expect: Nothing else changed. -->

**7. Put the company logo on the summary.** Pictures (PNG, JPEG, GIF) are placed at a
cell, at their own size or at `--width`/`--height` in pixels (one of them keeps the
proportions). `features` lists the pictures of each sheet:

```sh
xle image monthly-report-october.xlsx --in-place logo.png --at Summary!D18 --alt 'Company logo'
xle features monthly-report-october.xlsx Summary --only images
```
<!-- expect: picture "Picture 2" at D18, 160x48 px, alt "Company logo" (xl/media/image1.png) -->

## What to look for

- The last line of every edit: `Nothing else changed.` If anything outside the listed
  cells had changed, it would say `ATTENTION` and name the part.
- `not computed` lines, if any: those results are left for Excel to calculate when the
  file is opened (it always recalculates on open).

## Variations

- Fill several months at once from a script: `--edits @october.json` with
  `[{"cell":"Data!B11","value":48200}, …]`.
- Overwrite the file instead of writing a copy: `--in-place`.
- Preview without writing anything: `--dry-run`.
- A what-if without writing: `xle calc monthly-report.xlsx Summary!B5 'Data!B11=60000'`.
