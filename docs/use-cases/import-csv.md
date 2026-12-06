# Import a CSV and format it

**The job:** a system exports raw data as CSV. People want a real workbook: numbers as
numbers, dates as dates, a bold frozen header, currency formats, a summary per region and
a chart. And identifiers like `007` must not lose their leading zeros.

**Sample:** `sales-2026-q3.csv` ([get the samples](README.md#get-the-sample-files)), 60
orders:

```sh
head -3 sales-2026-q3.csv
```
<!-- expect: Date,Order ID,Region,Product,Units,Amount -->

```text
Date,Order ID,Region,Product,Units,Amount
2026-07-01,SO-24100,North,Footrest,9,315.00
2026-07-02,SO-24101,West,Footrest,8,280.00
```

## Ask your agent

> Import ~/xle-samples/sales-2026-q3.csv into a new workbook sales-q3.xlsx with a Sales
> sheet: bold frozen header, amounts as currency, highlight the five biggest orders. Add a
> "By region" sheet that totals the amounts per region with formulas, and a bar chart of it.

The agent uses `xlsx_create` with `from` (the CSV), `xlsx_format`, `xlsx_rules`, `xlsx_table`,
`xlsx_add_sheet`, `xlsx_chart`, then `xlsx_save`.

## With the command line

**1. Import.** The encoding and delimiter are detected; each field is typed carefully
(numbers, dates and TRUE/FALSE become values; codes with leading zeros, very long numbers
and ambiguous dates like `03/04/2026` stay text; nothing becomes a formula). `--header`
makes row 1 bold, frozen and sizes the columns:

```sh
xle import sales-2026-q3.csv -o sales-q3.xlsx --sheet Sales --header
```
<!-- expect: imported 61 rows × 6 columns into Sales!A1:F61 (encoding utf-8, delimiter ,): 120 numbers, 60 dates, 0 booleans, 186 text -->

Check the counts it prints against what you expect: 60 dates, 120 numbers (units and
amounts). If a column you expected as numbers is counted as text, look at the file (a
European export needs `--delimiter ';' --decimal-comma`).

**2. Format the amounts and highlight the top five orders:**

```sh
xle style sales-q3.xlsx --in-place 'Sales!F2:F61' --format currency
xle cond-format sales-q3.xlsx --in-place 'Sales!F2:F61' --top 5 --fill lightgreen
```
<!-- expect: wrote sales-q3.xlsx -->

**3. Make the orders a table** (Insert > Table): banded rows, a filter button on each
header, a totals row, and names to use in formulas (`Orders[Amount]`). One cell of the
block is enough; the table covers the data around it:

```sh
xle table sales-q3.xlsx --in-place Sales!A1 --name Orders --totals
xle read sales-q3.xlsx 'Sales!A62:F62' --formulas
```
<!-- expect: =SUBTOTAL(109,Orders[Amount]) → 17408 -->

**4. Add a summary sheet** with one formula per region (filled down the range like
Ctrl+D), styled and computed in the same step:

```sh
xle add-sheet sales-q3.xlsx --in-place 'By region' \
  'A1:B1=["Region","Revenue"]' \
  'A2:A5=["North","South","East","West"]' \
  'B2:B5==SUMIF(Sales!$C:$C,A2,Sales!$F:$F)'
xle style sales-q3.xlsx --in-place 'By region!A1:B1' --bold
xle style sales-q3.xlsx --in-place 'By region!B2:B5' --format currency
xle read sales-q3.xlsx 'By region'
```
<!-- expect: | 2 | North | 5050 | -->

A sheet name with spaces needs no extra quotes as long as the whole argument is in single
quotes: `'By region!A1'`. (Excel writes `'By region'!A1`, which works too, but avoid
double quotes around anything with `!` in it: bash and zsh treat `!` inside double quotes
as a history command.)

**5. Chart it:**

```sh
xle chart sales-q3.xlsx --in-place 'By region!A1:B5' --type bar --title 'Q3 revenue by region' --at 'By region!D2'
xle summary sales-q3.xlsx
```
<!-- expect: - 'By region' (A1:B5, 5 rows, 4 formulas, 1 charts) -->

## Back to CSV

`export-csv` writes the saved values of a sheet or range (formula results, dates as ISO
dates, UTF-8):

```sh
xle export-csv sales-q3.xlsx 'By region' -o by-region.csv
cat by-region.csv
```
<!-- expect: North,5050 -->

Add `--bom` if the CSV will be opened by double-clicking in Excel, and `--delimiter ';'`
for European Excel.

## Variations

- Add the CSV as a new sheet of an existing workbook: `xle import new.csv --into
  report.xlsx -o report-updated.xlsx --sheet Raw`.
- Keep every field as text (for IDs and codes): `--text`.
- Old `.xls`, `.xlsb` or `.ods` files convert the same way: `xle import old.xls -o
  new.xlsx` (it lists what it could not carry over, such as formatting).
