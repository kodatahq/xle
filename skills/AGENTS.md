## Excel files (.xlsx / .xlsm)

Workbooks in this repo are hand-built (charts, pivots, macros, validation). Do not open
and re-save them with pandas, openpyxl or exceljs: that drops features. Use `xle`,
which changes only what you ask for and proves it:

- `xle summary FILE`, `xle read FILE 'Sheet!A1:F20' [--formulas] [--styles]`, `xle features FILE`
  (comments, CF, validation, charts, pivots, names): look before editing; no need to unzip.
- `xle set FILE -o OUT 'Sheet!B4=1200' 'Sheet!C2:C99==A2*B2'`, `xle fill-down`, `xle fill`: edit cells.
- `xle insert-rows|delete-rows|insert-cols|delete-cols FILE -o OUT 'Sheet!8'`, `xle add-sheet`,
  `xle name` (defined names), `xle note` (cell notes), `xle table`, `xle link`, `xle image`, `xle copy-sheet`, `xle rename-sheet`, `xle delete-sheet`: structural changes with every reference updated
  (a delete is refused while something uses the sheet; `--force` makes formula references `#REF!`).
- `xle style FILE -o OUT 'Sheet!A1:H1' --bold --fill yellow --format '0.0%' --border thin --align center`;
  `--like above` on `set` makes new cells look like their neighbours.
- `xle import old.xls|.xlsb|.ods -o new.xlsx` (lists what is not carried over), `xle import data.csv -o OUT.xlsx [--header]` (or `--into BOOK.xlsx`), `xle export-csv FILE Sheet -o out.csv`.
- `xle validate FILE -o OUT 'Orders!C2:C500' --list 'Open,Done'`, `xle cond-format FILE -o OUT 'Orders!D2:D500' --when '>1000' --fill yellow`.
- `xle chart FILE -o OUT 'Sales!A1:C13' --type line --title 'Sales'` (column, bar, line, pie, scatter).
- `xle new OUT.xlsx --sheets 'Summary,Data' 'Data!A1=Region' …`: a new workbook; then `xle columns FILE -o OUT
  'Data!A:F' --autofit`, `xle freeze FILE -o OUT 'Data!A2'`, `xle merge FILE -o OUT 'Data!A1:F1' --center`.
- `xle calc FILE 'Dashboard!B4' ['Sheet!D2=12']`: trusted results / what-if; `new`/`set`/`fill` store them (`--no-recalc` to skip); `xle recalc` after other edits.
- `xle find FILE France 'GDP (current US$)'`: rows containing every term, for lookups in large sheets.
- `xle audit FILE`: likely model bugs (double counting, typed-in results, ranges that stop short, …); every write
  also audits the cells it wrote, so act on `audit of the cells you wrote:` lines.
- Models: `xle model FILE` before building (notes with sign/unit/period conventions, rows still empty);
  `xle check OUT --since FILE` when done (new findings incl. signs, and a 10% input-perturbation test of
  what you wrote: what moves, which way, what does not move).
- `xle diff FILE OUT`: confirm only the intended cells changed ("Nothing else changed"). End your
  reply with the `in one line` check every write prints, e.g. "Only Data!B11 and Data!C11 changed;
  everything else is byte-identical."

Change only the cells the user asked for; for anything else that looks like it should change
(a title, a date, a formula), ask first or suggest it in your reply.

If a command refuses a change, tell the user; never fake inserts or renames by moving values.
Full guide: `skills/xle/SKILL.md`.
