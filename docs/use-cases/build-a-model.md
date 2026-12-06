# Build a model from scratch

**The job:** create a new workbook that a person will open and keep using: inputs they can
change, formulas (not pasted numbers), readable formats, a chart. Then check that the
model actually responds to its inputs.

**Sample:** none, we start from an empty file. The result is a five-year revenue forecast.

## Ask your agent

> Create ~/xle-samples/forecast.xlsx: an Inputs sheet with starting revenue 250,000,
> annual growth 12% and a cost ratio of 68%, and a Forecast sheet for 2027 to 2031 with
> revenue, costs and profit as formulas that use the inputs. Bold headers, thousands
> separators, percentages for the rates, autofit columns, and a column chart of revenue.
> Then check the model.

The agent uses `xlsx_create`, `xlsx_set_cells`, `xlsx_format`, `xlsx_layout`,
`xlsx_chart`, then `xlsx_inspect` with `what: "check"`, and saves with `xlsx_save`.

## With the command line

**1. Create the workbook with its inputs and headers.** `xle new` makes a valid empty
workbook and fills cells in the same step. A JSON array fills a range:

```sh
xle new forecast.xlsx --sheets 'Inputs,Forecast' \
  'Inputs!A1:B1=["Assumption","Value"]' \
  'Inputs!A2:B2=["Starting revenue",250000]' \
  'Inputs!A3:B3=["Annual growth",0.12]' \
  'Inputs!A4:B4=["Cost ratio",0.68]' \
  'Forecast!A1:D1=["Year","Revenue","Costs","Profit"]' \
  'Forecast!A2:A6=[2027,2028,2029,2030,2031]'
```
<!-- expect: new workbook with sheet(s) Inputs, Forecast -->
<!-- expect: wrote forecast.xlsx -->

`new` refuses to overwrite an existing file; add `--force` to start over.

**2. Write the formulas.** On the command line, `CELL==FORMULA` writes a formula (the first
`=` separates the cell from the value). A formula written to a range is filled like
Excel's Ctrl+D: references move with each row, and `$` keeps them fixed:

```sh
xle set forecast.xlsx --in-place \
  'Forecast!B2==Inputs!B2' \
  'Forecast!B3:B6==B2*(1+Inputs!$B$3)' \
  'Forecast!C2:C6==B2*Inputs!$B$4' \
  'Forecast!D2:D6==B2-C2'
xle read forecast.xlsx Forecast
```
<!-- expect: Forecast!B4 (via Forecast!B3:B6): (empty) → =B3*(1+Inputs!$B$3) -->
<!-- expect: | 3 | 2028 | 280000 | 190400 | 89600 | -->

**3. Format it.** Formats are added without changing any existing style:

```sh
xle style forecast.xlsx --in-place 'Inputs!A1:B1' 'Forecast!A1:D1' --bold --fill lightgray --border thin --border-sides bottom
xle style forecast.xlsx --in-place 'Forecast!B2:D6' 'Inputs!B2' --format '#,##0'
xle style forecast.xlsx --in-place 'Inputs!B3:B4' --format percent
xle style forecast.xlsx --in-place 'Inputs!B2:B4' --color blue
xle columns forecast.xlsx --in-place 'Inputs!A:B' 'Forecast!A:D' --autofit
xle freeze forecast.xlsx --in-place 'Forecast!A2'
```
<!-- expect: wrote forecast.xlsx -->

Blue text for typed inputs is the usual convention in financial models: anyone opening
the file sees what they may change.

**4. Add a chart** of the revenue column. The first row names the series and the first
column holds the categories:

```sh
xle chart forecast.xlsx --in-place 'Forecast!A1:B6' --type column --title 'Revenue forecast' --at 'Forecast!F2'
```
<!-- expect: Parts added: chart xl/charts/chart1.xml; drawing xl/drawings/drawing1.xml -->

**5. Check the model.** `xle check` audits the formulas, then raises each input by 10%,
recomputes, and shows which results move and in which direction:

```sh
xle check forecast.xlsx
```
<!-- expect: audit: no findings -->
<!-- expect: Forecast!D3 ← Cost ratio (-), Starting revenue (+), Annual growth (+) -->

```text
check of the model's outputs
audit: no findings
input test: each input cell raised 10% in turn (an input of 0 is set to 1); 3 input(s) move the results: Starting revenue, Cost ratio, Annual growth; 5 result cell(s) recomputed
  Forecast!D2 ← Cost ratio (-), Starting revenue (+)
  Forecast!D3 ← Cost ratio (-), Starting revenue (+), Annual growth (+)
  …
```

Read it as: profit goes down when the cost ratio goes up, and up with revenue and growth.
That is what a forecast should do. An input missing from that list, or a sign the wrong
way round, points at a broken formula.

**6. Try a scenario without changing the file:**

```sh
xle calc forecast.xlsx 'Forecast!D6' 'Inputs!B3=0.2'
```
<!-- expect: what-if only: nothing written -->

## What to look for

- Every formula you write is audited as it is written: a line `audit of the cells you
  wrote:` flags a formula unlike its neighbours, a hard-coded number, or a reference to
  an empty cell.
- Formulas reference the inputs; there are no pasted results. Change `Inputs!B3` in Excel
  and the whole forecast follows.
