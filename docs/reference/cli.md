# CLI reference

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

This page covers every `xle` command with an example. The examples use the
[sample files](../use-cases/README.md#get-the-sample-files) and are run by CI, so they work
as written. `xle --help` lists everything; `xle COMMAND --help` explains one command.

## How every command works

- **Read commands** (`summary`, `read`, `features`, `find`, `calc`, `audit`…) never write.
- **Write commands** need `-o OUT` (write a new file; the input is untouched) or
  `--in-place` (overwrite the input). `--dry-run` shows the report without writing.
  The write is atomic: a failed command leaves no half-written file.
- Every write prints the cells it changed and a **check**: a comparison of the input and
  the output that ends with `Nothing else changed.` when only the listed cells (and
  expected bookkeeping) differ.
- Writes that change formulas or their inputs **compute the results** and store them, so
  the next read shows current numbers. `--no-recalc` leaves that to Excel (which always
  recalculates when it opens the file).
- `--json` prints the same report as JSON, for scripts and agents.
- Exit codes: `0` ok, `1` error (nothing written), `2` wrong usage.

### Targets: which cells

| You write | Means |
|---|---|
| `B2`, `B2:D9` | cells on the first visible sheet, or on `--sheet NAME` |
| `Data!B2`, `'My sheet!A1:C9'` | cells on a named sheet. Put targets in single quotes in the shell; a sheet name with spaces needs nothing more. Never use double quotes around a `!`: bash and zsh expand it |
| `B:D`, `3:5` | whole columns or rows (their used part) |
| `Data` | a sheet's used range |
| `Monthly` | an Excel table's data rows |
| `Monthly[Revenue]` | one column of a table |
| `ReportMonth` | a defined name (named cell or range) |

### Values: what you type

| You type | The cell gets |
|---|---|
| `B2=42`, `B2=-1.5`, `B2=1e3` | a number |
| `B2=true` | TRUE |
| `B2=Hello world` | text (quote the whole argument in the shell) |
| `B2==SUM(A1:A9)` | a formula: the first `=` separates cell and value |
| `B2='007`, `B2='=not a formula` | text, kept as typed (leading apostrophe) |
| `B2=` | an empty cell (clears it) |
| `A2:A4=[1,2,3]`, `A1:B2=[[1,2],[3,4]]` | several cells (a JSON array: one row or column, or rows) |
| `B2:B9==A2*2` | one formula filled down the range, references adjusted |
| `--edits '[{"cell":"B2","value":{"date":"2026-01-31"}}]'` | a real Excel date, shown as `yyyy-mm-dd` unless the cell already has a date format (JSON edits; `@file.json` reads a file, `-` reads stdin) |

---

## Look inside

### xle summary

What is in a workbook: sheets with their used range, header row, tables and their
columns, defined names, counts of formulas, charts, pivots, comments, validations.

```sh
xle summary monthly-report.xlsx
```
<!-- expect: monthly-report.xlsx: 2 sheets, 1 tables, 1 charts, 1 names -->

### xle read

Cells as a Markdown table (or JSON with `--json`). Tables come back as records keyed by
column name, dates as ISO dates. Capped at 500 cells, with the offset of the next page.
`--formulas` shows formulas, `--formats` number formats, `--styles` bold, fills, colours
and borders.

```sh
xle read monthly-report.xlsx Monthly --max-cells 15
xle read monthly-report.xlsx Summary --formulas
xle read monthly-report.xlsx 'Monthly[Revenue]' --json
```
<!-- expect: | Month | Revenue | Costs | Profit | Margin | -->
<!-- expect: =SUM(Monthly[Revenue]) → 397600 -->

### xle features

Everything besides cell values: comments, merged cells, conditional formats, validation
rules, links, tables, chart series ranges, pivots, frozen panes, names. `--only charts,validations`
narrows it.

```sh
xle features monthly-report.xlsx
xle features monthly-report.xlsx Data --only validations
```
<!-- expect: chart line at D2 title "Revenue and costs, 2026" -->

### xle find

Rows containing every term (text: case-insensitive; numbers: equal), with each cell
labelled by its column header. Streams the sheet, so it is fast on 100,000-row files.

```sh
xle import sales-2026-q3.csv -o sales.xlsx --sheet Sales > /dev/null
xle find sales.xlsx North 'Monitor arm'
```
<!-- expect: A(Date)=2026-07-05 | B(Order ID)=SO-24103 | C(Region)=North -->

### xle xml

The raw XML inside the file, read-only: the list of parts, one part (paged), or the
stored XML of some cells. Rarely needed; useful to see exactly how something is stored.

```sh
xle xml monthly-report.xlsx | head -5
xle xml monthly-report.xlsx 'Data!B2:D2'
```
<!-- expect: <c r="D2" -->

---

## Edit cells

### xle set

Change values and formulas. Cells keep their format (add [style options](#xle-style)
to format the cells you write, e.g. `--bold`, or `--like above`).

```sh
xle set monthly-report.xlsx -o october.xlsx 'Data!B11=48200' 'Data!C11=39100' 'ReportMonth=October 2026'
xle set price-list-v1.xlsx -o prices.xlsx 'Prices!F1=Price incl. VAT' 'Prices!F2:F6==D2*1.2' --bold
```
<!-- expect: Summary!B1 (via ReportMonth): "September 2026" → "October 2026" -->
<!-- expect: Prices!F3 (via Prices!F2:F6): (empty) → =D3*1.2 -->

`--as-values` computes the formulas you write and stores only their results (Excel's
Paste Values); it refuses, writing nothing, if a result cannot be trusted:

```sh
xle set price-list-v1.xlsx -o upper.xlsx 'Prices!F2:F6==UPPER(B2)' --as-values
```
<!-- expect: Prices!F2 (via Prices!F2:F6): (empty) → "DESK LAMP" -->
<!-- fails -->
```sh
# A formula cannot read its own cell (circular): refused, nothing written.
xle set price-list-v1.xlsx -o bad.xlsx 'Prices!B2==UPPER(B2)' --as-values
```

### xle fill

Fill a template by name: defined names, table columns (filled top-down) or cells. Values
as `KEY=VALUE` arguments or a JSON object (`--values @file.json`).

```sh
xle fill invoice-template.xlsx -o invoice.xlsx --values @invoice-1042.json
xle fill invoice-template.xlsx -o quick.xlsx CustomerName='Contoso Ltd' InvoiceNo=INV-1043
```
<!-- expect: Invoice!A4 (via CustomerName): (empty) → "Contoso Ltd" -->

### xle fill-down, xle fill-right

Excel's Ctrl+D and Ctrl+R. Without a formula, the first row (or column) of the range is
copied, references adjusted; with one, every cell gets it.

```sh
xle fill-right budget-with-mistakes.xlsx -o budget2.xlsx 'Budget!B9:E9'
xle fill-down budget-with-mistakes.xlsx -o budget3.xlsx 'Budget!H2:H8' '=IF(G2=0,"",F2/G2)'
```
<!-- expect: Budget!E9: =SUM(E2:E7) (cached 225000) → =SUM(E2:E8) -->

---

## Change structure

Structural changes update every reference to the cells that move: formulas on all
sheets, names, charts, pivot sources, conditional formats, validation, merged cells,
tables, comments. Each is checked by undoing it in memory and comparing with the
original; what cannot be done safely is refused.

### xle insert-rows, xle delete-rows, xle insert-cols, xle delete-cols

`WHERE` is `Sheet!8` (one row), `Sheet!8:10` (three), `Sheet!C` or `Sheet!C:E`. New rows
take the format of the row above. `ASSIGN` arguments fill the new cells in the same step.

```sh
xle insert-rows price-list-v1.xlsx -o p1.xlsx 'Prices!4' A4=A-115 'B4=Desk mat' C4=8 D4=19
xle fill-down p1.xlsx -o p2.xlsx 'Prices!E3:E4'
xle delete-rows p2.xlsx -o p3.xlsx 'Prices!7'
xle insert-cols p3.xlsx -o p4.xlsx 'Prices!C' 'C1=Supplier'
xle delete-cols p4.xlsx -o p5.xlsx 'Prices!C'
xle read p5.xlsx 'Prices!A1:E7'
```
<!-- expect: | 4 | A-115 | Desk mat | 8 | 19 | -->

### xle add-sheet, xle copy-sheet

`add-sheet` adds an empty sheet (at the end, or `--before`/`--after` a sheet) and can fill
it in the same step; formulas on it are computed. `copy-sheet` duplicates a sheet (cells,
formats, merges, validation, print setup); sheets with charts, images, tables, comments
or pivots are refused rather than half copied.

```sh
xle add-sheet monthly-report.xlsx -o with-notes.xlsx Notes 'A1=Prepared by' 'B1=Finance' --before Summary
xle copy-sheet price-list-v1.xlsx -o two-lists.xlsx Prices 'Prices (draft)'
```
<!-- expect: New sheet(s): 'Prices (draft)' -->

### xle rename-sheet

Every reference follows: formulas, names, charts, pivots, links. References written as
text inside `INDIRECT` and VBA code are listed, not changed.

```sh
xle rename-sheet monthly-report.xlsx -o renamed.xlsx Data 'Sales data'
xle features renamed.xlsx --only charts
```
<!-- expect: values: 'Sales data'!$B$2:$B$13 -->

### xle delete-sheet

Refused while formulas, names, charts, pivots, rules or links use the sheet. `--force`
deletes it anyway and turns those formula references into `#REF!`, as Excel does, listing
each one.

```sh
xle delete-sheet with-notes.xlsx -o without-notes.xlsx Notes
```
<!-- expect: wrote without-notes.xlsx -->
<!-- fails -->
```sh
# The summary formulas use Data, so this is refused:
xle delete-sheet monthly-report.xlsx -o broken.xlsx Data
```

### xle name

Defined names (Formulas > Name Manager). A range is stored absolute and sheet-qualified
(`Data!B2` becomes `Data!$B$2`); a constant or a formula is kept as given. Naming an
existing name again points it somewhere else, and the formulas that use it are
recalculated. `--scope SHEET` makes a name local to one sheet. `--remove` deletes a name,
and is refused while formulas, rules or charts use it (`--force` deletes it anyway; those
formulas then show `#NAME?`, as in Excel).

```sh
xle name monthly-report.xlsx -o named.xlsx FirstMonth 'Data!B2'
xle name named.xlsx -o named2.xlsx VatRate 0.2
xle features named2.xlsx --only names
```
<!-- expect: FirstMonth =Data!$B$2 -->

### xle table

Insert > Table: turns a range into an Excel table with banded rows, a filter button on each
header and a name formulas can use (`Sales[Amount]`). The range's first row must hold
unique column names (numbers are turned into text, as Excel does). Give one cell and the
block of data around it is used, as Ctrl+T does. `--name` (default `Table1`, `Table2`…),
`--style` (a built-in style, default `TableStyleMedium2`), `--totals` adds a totals row
under the data: `Total` in the first column and a `SUBTOTAL` sum under the last column
(Excel's default), computed right away. Refused over another table, merged cells or a sheet
AutoFilter.

```sh
xle table price-list-v1.xlsx -o prices-table.xlsx 'Prices!A1:E6' --name PriceList
xle read prices-table.xlsx 'PriceList[Price]'
```
<!-- expect: table PriceList created on Prices!A1:E6 -->

Like Excel, a table grows when you write next to it: a value in the column just right of
it adds a column (named from its header cell, or `Column6` if that is empty; a repeated
name is made unique), and a value in the row just below a table without a totals row adds
a row. The range, the filter and the column list follow; formulas such as
`SUM(PriceList[Price incl. VAT])` see the new cells. `--no-extend-tables` on `set` / `fill` / `fill-down` / `fill-right`
(MCP: `extend_tables=false`) leaves tables as they are, like turning off Excel's AutoCorrect
option "Include new rows and columns in table".

```sh
xle set prices-table.xlsx -o prices-vat.xlsx 'Prices!F1=Price incl. VAT' 'Prices!F2:F6==D2*1.2'
```
<!-- expect: table PriceList extended to Prices!A1:F6 (was A1:E6; added column "Price incl. VAT") -->

### xle link

Insert > Link: a hyperlink on a cell, to a web or mail address (`https://…`, `mailto:…`,
`www.…`) or to a place in the workbook (`'Data'!A1`, `#Sheet2!B5`, or a defined name).
`--text` sets the cell's text (an empty cell shows the target), `--tooltip` the hover text.
The cell gets Excel's Hyperlink look (blue, underlined) unless `--no-style`. A link already
on the cell is replaced; `--remove CELL...` deletes links and keeps the text. For a link
that a formula computes, write `=HYPERLINK(…)` with `xle set`.

```sh
xle link monthly-report.xlsx -o linked.xlsx 'Summary!A10' 'Data!A1' --text 'See the data'
xle link linked.xlsx --in-place 'Summary!A11' https://example.com/report --text 'Web report'
xle features linked.xlsx Summary --only links
```
<!-- expect: link A11; target: https://example.com/report -->

### xle image

Insert > Pictures: a PNG, JPEG or GIF placed with its top-left corner at `--at CELL`. It
keeps its own size unless `--width`/`--height` (pixels) are given; with only one of them the
proportions are kept. `--alt` sets the alternative text read by screen readers, `--name`
the picture's name. `xle features FILE --only images` lists the pictures already there.

```sh
xle image monthly-report.xlsx -o with-logo.xlsx logo.png --at Summary!D18 --width 120 --alt 'Company logo'
xle features with-logo.xlsx --only images
```
<!-- expect: picture "Picture 2" at D18, 120x36 px -->

### xle sort

Sort the rows of a range like Data > Sort: rows move whole, formulas follow, blanks go
last. `--header` keeps the first row in place and lets `--by` use column names.

```sh
xle sort price-list-v1.xlsx -o sorted.xlsx 'Prices!A1:E6' --header --by 'Price:desc'
xle read sorted.xlsx 'Prices!A1:D3'
```
<!-- expect: | 2 | A-110 | Monitor arm | 38 | 79 | -->

---

## Format

Formats are added as new style records; existing ones are never changed, so other cells
that share a style are not affected.

### xle style

`--bold --italic --underline` (and `--no-bold`…), `--fill COLOR`, `--color COLOR`,
`--format CODE` (`'#,##0'`, `'0.0%'`, `yyyy-mm-dd`, or a short name: `integer`, `number`,
`percent`, `percent1`, `currency`, `eur`, `gbp`, `accounting`, `date`, `datetime`, `text`),
`--font NAME --size PT`, `--align left|center|right`, `--valign`, `--wrap`,
`--border thin|medium|thick|… [--border-sides top,bottom]`, `--like CELL|above|left`.
Colours: hex (`FFFF00`) or `yellow`, `red`, `green`, `blue`, `orange`, `gray`, `lightgray`,
`lightblue`, `lightgreen`, `lightyellow`, `pink`.

```sh
xle style price-list-v1.xlsx -o styled.xlsx 'Prices!A1:E1' --bold --fill lightblue --border thin --border-sides bottom
xle style styled.xlsx --in-place 'Prices!C2:D6' --format eur
```
<!-- expect: wrote styled.xlsx -->

### xle columns

Column widths: `--width N`, `--autofit`, `--hide`, `--unhide`.

```sh
xle columns price-list-v1.xlsx -o wide.xlsx 'Prices!A:E' --autofit
```
<!-- expect: column widths -->

### xle rows

Row heights and hidden rows: `--hide`, `--unhide`, `--height N` (points; Excel's default is
15) or `--height default`. ROWS is `Sheet!3:5`, `7`, or a range (its rows). Rows that hold
no cells get an empty row element to carry the setting; showing them again removes it.
`xle features FILE --only sheet` lists hidden rows and columns.

```sh
xle rows monthly-report.xlsx -o rows.xlsx 'Data!8:10' --hide
xle rows rows.xlsx --in-place 'Data!1' --height 30
xle features rows.xlsx Data --only sheet
```
<!-- expect: hidden_rows=8:10 -->

### xle hide-sheet, xle unhide-sheet

Hide a sheet (`--very`: very hidden, so only VBA or the Excel object model can show it) or
show it again. The last visible sheet cannot be hidden. Hiding the active sheet makes the
first visible sheet active, as Excel does. Formulas that read a hidden sheet keep working.

```sh
xle hide-sheet monthly-report.xlsx -o hidden.xlsx Data
xle summary hidden.xlsx
xle unhide-sheet hidden.xlsx -o shown.xlsx Data
```
<!-- expect: - Data (hidden, -->

### xle freeze

Keep rows or columns visible while scrolling: `A2` freezes row 1, `B2` row 1 and column
A, `none` unfreezes.

```sh
xle freeze price-list-v1.xlsx -o frozen.xlsx 'Prices!B2'
```
<!-- expect: frozen panes -->

### xle merge, xle unmerge

`merge` keeps the top-left value and refuses to drop other values (Excel would, silently)
unless you pass `--discard`; `--center` centres it. `unmerge --fill` copies the value
into every cell of the former merge.

```sh
xle merge invoice-template.xlsx -o merged.xlsx 'Invoice!A1:C1' --center
xle unmerge merged.xlsx -o unmerged.xlsx 'Invoice!A1:C1'
```
<!-- expect: wrote unmerged.xlsx -->

### xle validate

Data validation: drop-down lists (`--list 'Yes,No'` or `--list 'Lists!$A$2:$A$9'`),
`--whole 1:100`, `--decimal '>=0'`, `--date 2026-01-01..2026-12-31`, `--text-length '<=50'`,
`--custom '=…'`; with `--prompt`, `--error`, `--style stop|warning|information`;
`--remove` deletes rules.

```sh
xle validate price-list-v1.xlsx -o checked.xlsx 'Prices!D2:D100' --decimal '>=0' --error 'Prices cannot be negative'
xle features checked.xlsx --only validations
```
<!-- expect: Prices cannot be negative -->

### xle cond-format

Highlight cells by rule: `--when '>100'`, `--when 'between 1 and 5'`, `--formula
'=$C2>$D2'`, `--contains TEXT`, `--duplicates`, `--unique`, `--top N` / `--bottom N`
(`--percent`), `--above-average`, `--below-average`, `--color-scale`, `--data-bar`; style
with `--fill`, `--color`, `--bold` (default: light red fill, dark red text). `--remove`
deletes rules.

```sh
xle cond-format budget-with-mistakes.xlsx -o highlighted.xlsx 'Budget!F2:F8' --when '>200000' --fill yellow
xle cond-format highlighted.xlsx --in-place 'Budget!B2:E8' --color-scale
```
<!-- expect: wrote highlighted.xlsx -->

### xle chart

A column, bar, line, pie or scatter chart from a range whose first row names the series
and whose first column holds the categories. `--at Sheet!E2` places it, `--size-cells
8x15` sizes it.

```sh
xle chart price-list-v1.xlsx -o chart.xlsx 'Prices!B1:B6' 'Prices!D1:D6' --type column --title 'Prices' 2>/dev/null \
  || xle chart price-list-v1.xlsx -o chart.xlsx 'Prices!B1:D6' --type column --title 'Cost and price'
```
<!-- expect: Parts added -->

---

### xle note

Notes (Review > New Note): the box shown when you hover over a cell. Give CELL TEXT
pairs; a cell that already has a note gets the new text. `--author` sets the name shown in
the note (default `xle`). `--remove CELL...` deletes notes; when the last one on a sheet
goes, everything that was added for it goes too. A cell with a threaded comment (an Excel
365 conversation) is refused.

```sh
xle note monthly-report.xlsx -o noted.xlsx 'Data!B2' 'Source: 2026 ledger' --author Finance
xle features noted.xlsx --only comments
```
<!-- expect: comment B2 [Finance]: Source: 2026 ledger -->

## Calculate

xle reports a formula result only when it can trust it: its calculator must reproduce the
values Excel saved in the file and support every function involved. Other cells are
listed as "not computed" with the reason, and Excel computes them when it opens the file.

### xle calc

Compute results without writing anything. `ASSIGN` arguments are applied in memory first,
so it doubles as a what-if. With no target it lists every formula whose value differs from
the one saved in the file.

```sh
xle calc monthly-report.xlsx 'Summary!B3:B8'
xle calc monthly-report.xlsx Summary!B5 'Data!B11=60000' 'Data!C11=45000'
```
<!-- expect: Summary!B5: =B3-B4 → 88000 (was 73000) -->
<!-- expect: what-if only: nothing written -->

Dynamic-array formulas spill like Excel 365, and their results are stored too: FILTER,
SORT, SORTBY, UNIQUE, SEQUENCE, TAKE/DROP, VSTACK/HSTACK, CHOOSECOLS/CHOOSEROWS, TEXTSPLIT,
TOCOL/TOROW, WRAPROWS/WRAPCOLS, EXPAND, LET, LAMBDA, MAP and friends, and XLOOKUP with a
range of lookup values (one result each). What xle cannot model is listed as not computed;
Excel computes it on open.

```sh
xle set price-list-v1.xlsx -o sizes.xlsx 'Prices!J1==TEXTSPLIT("S,M,L",",")' 'Prices!J3==XLOOKUP(A2:A4,A2:A6,D2:D6)'
xle read sizes.xlsx 'Prices!J1:L3'
```
<!-- expect: | 1 | S | M | L | -->

### xle recalc

Store the trusted results as cached values (formulas unchanged), for tools that read
values without calculating (pandas, previews, mail attachments). `set`, `fill`, `new`
and `fill-down` already do this.

```sh
xle recalc monthly-report.xlsx -o recalculated.xlsx
```
<!-- expect: recalc: -->

### xle goal-seek

Find the input value that gives a target result (Excel's Goal Seek). Nothing is written.

```sh
xle goal-seek monthly-report.xlsx 'Summary!B5' 100000 'Data!B10'
```
<!-- expect: goal seek: Data!B10 = 73900 -->

---

## Check a model

### xle errors

Formula cells whose result is an error (`#DIV/0!`, `#N/A`, `#REF!`, `#VALUE!`…).

```sh
xle errors budget-with-mistakes.xlsx
```
<!-- expect: Budget!H7: =F7/G7 → #DIV/0! -->

### xle audit

Patterns that are often bugs: double counting, a typed number among formulas, a formula
unlike its neighbours, a range that stops short, approximate lookups, text in arithmetic,
a link to a differently labelled row or period, broken colour coding. `--since BEFORE`
reports only what is new compared with an earlier file.

```sh
xle audit budget-with-mistakes.xlsx
```
<!-- expect: range-stops-short (1) -->

### xle trace

What a cell reads (precedents), or with `--dependents` what reads it. `--depth N` follows
the chain.

```sh
xle trace monthly-report.xlsx Summary!B5 --depth 2
xle trace monthly-report.xlsx Data!B2 --dependents
```
<!-- expect: precedents of Summary!B5 -->

### xle model

A map of a model before you change it: notes (sign, unit and period conventions), the
period header, every labelled row (inputs, formulas, links, empty), which sheets feed
which, outputs, and empty cells that formulas read.

```sh
xle model budget-with-mistakes.xlsx
```
<!-- expect: Budget -->

### xle check

A self-check when a model is finished: audit findings new since the original
(`--since ORIGINAL`), then each input feeding the formulas is raised by 10% and the
results recomputed: what moves, which way, and what does not move at all.

```sh
xle check budget-with-mistakes.xlsx
```
<!-- expect: input test: -->

---

## Create and convert

### xle new

A new workbook. Bare cells go to the first sheet; `--sheets` names the sheets; style
options apply to the cells written. Refuses to overwrite a file unless `--force`.

```sh
xle new budget.xlsx --sheets 'Summary,Data' 'Data!A1:B1=["Item","Cost"]' 'Data!A2:B3=[["Rent",1200],["Power",150]]' 'Summary!A1=Total' 'Summary!B1==SUM(Data!B:B)' --bold
xle read budget.xlsx Summary
```
<!-- expect: | 1 | Total | 1350 | -->

### xle import

A CSV or TSV into a new workbook (or, with `--into BOOK.xlsx`, a new sheet of one).
Encoding, delimiter and a decimal comma (`1 234,50`) are detected; numbers, dates and
booleans are typed; a column with codes that have leading zeros (`06000`) stays text
throughout; `dd/mm/yyyy` dates are read day first when some value shows it (`15/03/2026`),
and stay text when none does; nothing becomes a formula. `--header` makes row 1 bold, frozen
and autofit; `--text` keeps everything as text; `--decimal-comma` / `--decimal-point`
override the detection. Also converts `.xls`, `.xlsb` and `.ods` to `.xlsx` (values, formulas,
merges, names; it lists what is not carried over).

```sh
xle import sales-2026-q3.csv -o imported.xlsx --header
xle import sales-2026-q3.csv --into monthly-report.xlsx -o report-with-orders.xlsx --sheet Orders
```
<!-- expect: imported 61 rows × 6 columns -->

### xle export-csv

The saved values of a sheet or range as CSV (UTF-8, dates as ISO). `-o -` prints to the
terminal; `--bom` and `--delimiter ';'` help Excel open it.

```sh
xle export-csv monthly-report.xlsx Monthly -o - | head -3
```
<!-- expect: 2026-01-01,41200,33900,7300 -->

---

## Compare

### xle diff

Compare two files: every changed cell (before → after), which internal parts changed,
and a verdict. `--max-cells N` lists more cells (default 200); `--json` for scripts.

```sh
xle diff price-list-v1.xlsx price-list-v2.xlsx
```
<!-- expect: Prices!D3: 79 → 84 -->

See [Compare two versions](../use-cases/compare-versions.md) for how to read it.
