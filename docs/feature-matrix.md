# Feature matrix: what xle does with the Excel features people use

_Checked 2026-12-04 on `main` at 337e006, plus the fixes in PRs #48, #49, #52 and later gap PRs (#54 tables, #55 hidden rows and sheets, #60 array functions, #58 hyperlinks, #57 pictures). Every xle cell in this page was tested with the release CLI on new workbooks and on the 30-file corpus (`corpus/`), not taken from the docs. The commands are in [How xle was tested](#4-how-xle-was-tested). The other tools are described from their docs, except preservation ("Keep"), which comes from our benchmark (`bench/RESULTS.md`, 30 real files, one cell edited, 2026-11-30). See [landscape.md](landscape.md) for the full tool list._

Legend: ✓ works · ◐ partial (see note) · ✗ not possible · **K** kept byte-identical on edit, but no tool to create or change it.
Columns for xle: **Create** (in a new or existing file) · **Read** (agent can see it) · **Edit** (change existing) · **Compute** · **Keep** (survives any xle write).

## 1. xle, feature by feature

| Feature | Create | Read | Edit | Compute | Keep | Notes from testing |
|---|:-:|:-:|:-:|:-:|:-:|---|
| Cell values: number, text, bool, error, blank | ✓ | ✓ | ✓ | – | ✓ | `set`, `fill`, arrays into ranges and table columns; leading `'` forces text; notes warn about text that looks numeric |
| Dates and times | ✓ | ✓ (ISO) | ✓ | ✓ | ✓ | `{"date": "2025-01-31"}`. **Before #48 the date had no format and Excel showed 45688; now it gets `yyyy-mm-dd`.** The CLI `A1=2025-01-31` form stays text (by design, with a note). 1904 date system respected |
| Formulas (write, read, R1C1 not needed) | ✓ | ✓ | ✓ | ✓ | ✓ | Shared formulas expanded only when the master is overwritten |
| Function coverage | – | – | – | ◐ | – | 197 of 217 common functions computed in a sweep (193 before #60; list in §4). Missing: GROUPBY/PIVOTBY, RANDARRAY, T.TEST, CHISQ.TEST, INFO; array **constants** inside IRR/XNPV/XIRR/MIRR (`IRR({-100,50,60})`). OFFSET/INDIRECT compute, but are refused if any other cell in the book is refused |
| Dynamic arrays / spills | ✓ | ✓ | ✓ | ✓ | ✓ | FILTER, SORT, SORTBY, UNIQUE, SEQUENCE, LET, LAMBDA, MAP, BYROW, REDUCE, SCAN, MAKEARRAY, TAKE/DROP, VSTACK/HSTACK, CHOOSECOLS, and since #60 TEXTSPLIT, TOCOL/TOROW, WRAPROWS/WRAPCOLS, EXPAND and XLOOKUP with a range of lookup values, computed and spilled with metadata. CSE `{=…}` arrays supported |
| Cached values (recalc) | ✓ | ✓ | ✓ | ✓ | – | `new`, `set` and `fill` store trusted results; `recalc`; `calc` for what-ifs. Untrusted results are refused, never guessed |
| Tables (ListObjects) | ✓ (#54) | ✓ | ✓ cells, column rename via header | ✓ structured refs | ✓ | Read/write by `Sales[Amount]`, insert rows grows tables. **Before #54 a table could not be created.** Now `xle table` / `xlsx_table`: from a range or one cell (Ctrl+T's block), optional totals row computed right away; refused over tables, merged cells or a sheet AutoFilter |
| Defined names | ✓ (#49) | ✓ | ✓ (#49) | ✓ | ✓ | **Before #49: read only.** Now `xle name` / `xlsx_define_name`: create, re-point (formulas recalculated) and delete (refused while used). Also `_xlnm.Print_Area` with `--scope` |
| Cell formatting (font, fill, border, align, wrap) | ✓ | ✓ (`--styles`) | ✓ | – | ✓ | New style records are appended; existing ones never change |
| Number formats | ✓ | ✓ (`--formats`) | ✓ | ✓ (display text) | ✓ | Short names (percent, currency, eur, date…) |
| Conditional formatting | ✓ | ✓ | ◐ (add/remove, no edit in place) | – | ✓ | cellIs, expression, contains, duplicates/unique, top/bottom, above/below average, colour scale, data bar. **No icon sets.** x14 rules kept |
| Data validation | ✓ | ✓ | ✓ (`--replace`, `--remove`) | – | ✓ | list (inline or range), whole, decimal, date, text length, custom |
| Charts | ◐ | ✓ (type, series ranges) | ✗ | – | ✓ | Column, bar, line, pie, scatter. No area, combo, secondary axis, trendline or 2016 types. Series follow row/column inserts and sheet renames |
| Pivot tables | ✗ | ✓ (source, location) | ✗ | ✗ | ✓ | Source ranges follow structure changes. The diff warns when a pivot's source changed and it will not refresh on open |
| Notes (legacy comments) | ✓ (#52) | ✓ (with author) | ✓ (#52) | – | ✓ | **Before #52: read only.** Now `xle note` / `xlsx_note`: add, replace, delete. Removing every added note gives back the original bytes |
| Threaded comments | ✗ | ✓ | ✗ (refused) | – | ✓ | A note on a cell with a thread is refused |
| Hyperlinks | ✓ (#58) | ✓ (target, location, display) | ✓ (#58: replace, remove) | – | ✓ | Follow inserts and renames. **Before #58 a link could not be created.** Now `xle link` / `xlsx_link`: web, mail or in-workbook targets, with the Hyperlink look |
| Images and shapes | ✓ pictures (#57) | ✓ pictures (#57: `features` `images`; `summary` counts them) | ✗ | – | ✓ | **Before #57 pictures were invisible to `features` and could not be added.** Now `xle image` / `xlsx_image` (PNG, JPEG, GIF, alt text). Shapes are kept but not listed |
| Merged cells | ✓ | ✓ | ✓ | – | ✓ | Refuses to drop values unless `--discard` |
| Freeze panes | ✓ | ✓ | ✓ | – | ✓ | |
| Column width / autofit | ✓ | ◐ (`xml`) | ✓ | – | ✓ | |
| Row height | ✓ (#55) | ◐ (`xml`) | ✓ (#55) | – | ✓ | `xle rows --height` / `xlsx_layout` `row_height` |
| Hidden columns | ✓ | ✓ (#55: `features` `hidden_columns`) | ✓ | – | ✓ | |
| Hidden rows | ✓ (#55) | ✓ (#55: `features` `hidden_rows`) | ✓ (#55) | – | ✓ | **Before #55 not possible.** `xle rows --hide/--unhide` / `xlsx_layout` `hide_rows`, `show_rows`; hiding then showing empty rows gives back the original bytes |
| Hidden / very hidden sheets | ✓ (#55) | ✓ | ✓ (#55) | – | ✓ | `xle hide-sheet [--very]`, `unhide-sheet` / `xlsx_layout` `hide_sheet`, `show_sheet`; the active tab moves off a hidden sheet; the last visible sheet is refused |
| Grouping / outline | ✗ | ✗ | ✗ | – | ✓ | |
| Sheets: add, copy, rename, delete | ✓ | ✓ | ✓ | – | ✓ | Rename rewrites every reference; delete refuses while used; copy refuses sheets with charts/images/tables |
| Rows/columns: insert, delete | ✓ | – | ✓ | – | ✓ | Every reference shifts (formulas, names, CF, DV, tables, charts, pivots, drawings, comments); proven by the undo check |
| Sort | ✓ | – | ✓ | – | ✓ | Formulas follow |
| Autofilter | ✗ | ✓ | ✗ | – | ✓ | |
| Sheet / workbook protection | ✗ | ✓ (sheet) | ✗ | – | ✓ | Password-encrypted workbooks are refused with a clear message |
| Print settings (area, titles, page setup) | ◐ (print area via `name`, #49) | ◐ (names) | ✗ | – | ✓ | Page setup and headers/footers kept, not editable |
| Macros / VBA (.xlsm) | ✗ | ◐ (summary says "vba") | ✗ | – | ✓ | VBA part byte-identical; sheet renames list VBA text that still names the sheet |
| Form controls, ActiveX, OLE objects | ✗ | ✗ | ✗ | – | ✓ | |
| External links | ✗ | ◐ | ✗ | ✗ (refused) | ✓ | Formulas using `[1]Book!A1` are not computed |
| Sparklines, slicers, timelines, extLst | ✗ | ✗ | ✗ | – | ✓ | |
| Custom XML, data connections, Power Query | ✗ | ✗ | ✗ | – | ✓ | |
| `.xlsx` / `.xlsm` | ✓ | ✓ | ✓ | ✓ | ✓ | |
| `.xls`, `.xlsb`, `.ods` | – | via `import` | – | – | ✗ (formatting, charts, macros not carried, and listed) | `import` uses calamine: values, formulas, merges, names, hidden sheets. `read` on a .xls points to `import` |
| CSV / TSV | ✓ import | – | – | – | – | Delimiter and encoding detection, `--decimal-comma`, leading zeros and >15 digits kept as text. Unambiguous `31/01/2025` stays text (only ISO dates convert) |
| Export | CSV only | – | – | – | – | No export to .xls, .ods or PDF (LibreOffice does this) |
| Large files | ✓ | ✓ (streams) | ✓ | ✓ | ✓ | 100k rows (6.9 MB): summary 0.1 s, one-cell edit 3.1 s / 720 MB. 290 MB sheet XML (World Bank): summary 1.1 s, one-cell edit **17 s / 4.6 GB** |
| Agent surfaces | MCP (25 tools with #49/#52), CLI, skill, plugin, Node/Python/Rust, Worker | | | | | Every write prints a lossless check |

## 2. Side by side with the main open-source tools

For the other tools: what the docs say, plus preservation **measured** in our bench (files fully intact out of 30, one cell edited). "Agent": MCP or CLI that agents call.

| Feature | **xle** | openpyxl | exceljs | SheetJS CE | excelize | Apache POI | LibreOffice headless | haris-musa excel-mcp-server | formualizer |
|---|---|---|---|---|---|---|---|---|---|
| Keeps what it does not model (bench, /30 intact) | **30/30** | 4/30 | 2/30 | 0/30 | 29/30 (WASM) | not measured (keeps unknown parts) | full rewrite on save | not measured (openpyxl + package layer) | not measured |
| Formula evaluation | ✓ (IronCalc + own array engine; refuses untrusted) | ✗ | ✗ | ✗ | ◐ | ✓ | ✓ | ✓ (479 functions) | ✓ (400+) |
| Dynamic arrays | ✓ (spill + metadata) | ◐ (text only) | ◐ | ✗ | ◐ | ◐ | ✓ | ✓ | ✓ |
| Tables: create | ✓ (#54) | ✓ | ✓ | ✗ | ✓ | ✓ | ✓ | ✓ | ✗ |
| Defined names: create | ✓ (#49) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ◐ |
| Notes: create | ✓ (#52) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ |
| Hyperlinks: create | ✓ (#58) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ |
| Images: insert | ✓ (#57) | ✓ (lost on re-save of others) | ✓ | ✗ (CE) | ✓ | ✓ | ✓ | ✓ | ✗ |
| Charts: create | ◐ 5 types | ✓ many | ✗ | ✗ | ✓ many | ✓ | ✓ | ✓ many + 2016 types | ✗ |
| Pivots: create | ✗ | ✗ | ✗ | ✗ | ✓ | ◐ | ✓ | ✓ | ✗ |
| CF / DV: create | ✓ / ✓ (no icon sets) | ✓ / ✓ | ✓ / ✓ | ✗ | ✓ / ✓ | ✓ / ✓ | ✓ | ✓ / ✓ (icon sets too) | ✗ |
| Insert rows with reference updates | ✓ (all parts, undo-proven) | ✗ (cells only) | ◐ | ✗ | ✓ | ◐ (`shiftRows`) | ✓ | ✓ | ◐ |
| Hide rows / sheets, row height, grouping | ◐ (all but grouping, #55) | ✓ | ✓ | ◐ | ✓ | ✓ | ✓ | ✓ | ✗ |
| Protection, print setup: set | ✗ | ✓ | ✓ | ✗ | ✓ | ✓ | ✓ | ✓ | ✗ |
| VBA | keep | keep (`keep_vba`) | lose | keep (bench 3/3) | keep | keep | keep/convert | read; write opt-in | – |
| .xls / .xlsb / .ods | import | ✗ | ✗ | ✓ R/W | ✗ | .xls R/W | ✓ R/W all | import | ✓ read (calamine) |
| Export PDF / .ods / .xls | ✗ | ✗ | ✗ | ✓ (.ods/.xls) | ✗ | .xls | ✓ | ◐ (export) | ✗ |
| Audit / check / trace / goal seek | ✓ (`audit`, `check`, `trace`, `goal-seek`, `model`) | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | trace, goal seek | ◐ |
| Diff with a lossless verdict | ✓ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ | ✗ |
| Agent surface | MCP, CLI, skill, plugin | via skills/servers | via servers | – | via negokaz server | – | via skills (recalc) | MCP (~50 tools) | CLI + MCP |
| Licence | AGPL-3.0 (private) | MIT | MIT | Apache-2.0 | BSD-3 | Apache-2.0 | MPL-2.0 | MIT | MIT/Apache-2.0 |

## 3. Gaps, ranked

Rank = how often agents meet the feature × how bad the failure is. "Silent" (a wrong result nobody is told about) is worse than "refused" (the agent is told, then tries something else). A refusal that pushes the agent to openpyxl is serious too, because that is where files lose charts and images (4/30 intact).

| # | Gap | How often agents meet it | Failure today | Severity | Status |
|---|---|---|---|---|---|
| 1 | Dates written with `{"date"}` showed as serial numbers (45688) in Excel, `read` and CSV export | Very often (dates are in most business sheets) | **Silent**: the change log said "2025-01-31" | High | **Fixed: PR #48** |
| 2 | Defined names could not be created, re-pointed or deleted | Often (modelling: "name the input cells", print areas) | Refused, so the agent falls back to openpyxl or hand-edited XML | High | **Fixed: PR #49** |
| 3 | Cell notes could not be added or removed | Often (review tasks: "flag this cell", "cite the source") | Refused, same fallback | High | **Fixed: PR #52** |
| 4 | Create a table (Insert > Table), totals row | Often for data tasks | Refused (no command) | Medium-high | **Fixed: PR #54** |
| 5 | Hide/unhide rows and sheets, row height, outline grouping | Medium | Refused | Medium | **Fixed: PR #55** (grouping still open) |
| 6 | Images are invisible to `features`; no insert | Medium (logos, screenshots in reports) | Agent cannot see an image is there; cannot add one | Medium | **Fixed: PR #57** (shapes still not listed) |
| 7 | Hyperlinks: create | Medium (index sheets, sources) | Refused | Medium | **Fixed: PR #58** |
| 8 | Newer array functions (TEXTSPLIT, TOCOL/TOROW, WRAPROWS/COLS, EXPAND, GROUPBY/PIVOTBY, RANDARRAY) and array constants in IRR/XNPV | Medium (text clean-up, 365 users) | Refused honestly; Excel computes on open; `calc`/`read` show "not computed" | Medium-low | **Mostly fixed: PR #60** (TEXTSPLIT, TOCOL/TOROW, WRAPROWS/WRAPCOLS, EXPAND, XLOOKUP over several values); GROUPBY/PIVOTBY, RANDARRAY and array constants in IRR/XNPV still open |
| 9 | Charts: area, combo, secondary axis, trendlines; CF icon sets | Medium | Refused | Medium-low | Open |
| 10 | Protection and print setup: set | Low-medium | Refused (kept byte-identical) | Low | Open |
| 11 | Pivot tables: create or refresh | Medium for analysts, but agents usually compute with formulas | Refused; stale caches are warned about | Medium-low | Open |
| 12 | Export to PDF / .ods / .xls; `read` straight from .xls | Low-medium | Refused (use `import`, or LibreOffice) | Low | Open |
| 13 | Very large sheets: 4.6 GB RAM for one cell in a 290 MB sheet | Rare | Slow or out of memory on small machines | Medium when it happens | Open |
| 14 | CSV import keeps an unambiguous `31/01/2025` as text | Medium (European CSVs) | Silent but visible (text dates) | Low-medium | Open (deliberate; could convert when day > 12) |
| 15 | VBA: read the code | Low | Not possible (kept) | Low | Open |
| 16 | Autofilter: create; find & replace; remove duplicates | Low-medium | Refused | Low | Open |

The next three by rank (tables, hidden rows/sheets, images in `features`) are the obvious follow-ups. Two of the open gaps are also features haris-musa/excel-mcp-server already ships: tables and images.

## 4. How xle was tested

Built with `cargo build --release -p xle-agent`; corpus from `corpus/fetch.sh` (checksums OK).

- **Cells, formulas, styles, rules, chart, layout**: `xle new` → `set` (with `{"date"}`) → `style` → `cond-format` → `validate` → `chart` → `freeze` → `merge` → `columns --hide/--autofit` → `sort`, then `xle features` and `xle read --formats/--styles`.
- **Function sweep**: one workbook with 217 formulas, one per cell 6 rows apart so spills don't collide, written with `xle new --edits`, read back with `xle read --json`. Failures were re-checked one at a time with `xle calc` to get the reason. Not computed: IRR/XNPV/XIRR/MIRR with array constants only, RANDARRAY, GROUPBY, PIVOTBY, INFO, T.TEST, CHISQ.TEST. MINVERSE, MDETERM, FREQUENCY, KURT, STEYX and PROB compute with ranges.
- **Preservation**: `xle set FILE -o OUT 'Sheet!ZZ999=1' --no-recalc` on all 22 POI corpus files plus two government files: every check verdict said "Nothing else changed" (40/41, 48/49, 187/188 … parts byte-identical; the rest are the edited sheet and expected bookkeeping).
- **Legacy formats**: `xle import` on `tests/fixtures/legacy/{SampleSS.xls, made-by-xle.xls, made-by-xle.ods, testVarious.xlsb}`. Each import lists what is not carried over.
- **CSV**: a `;`-separated, decimal-comma file with `31/01/2025` and `2025-02-01`.
- **Large files**: `/usr/bin/time -l xle summary|set` on `gov_us_bls_qcew_large.xlsx` and `gov_worldbank_wdi_huge.xlsx`.
- **Names (#49)**: create, use in a formula, re-point (the cached value changes from 20 to 30), refused and forced delete, invalid names (`A1`, `TAX2025`, `R1C1`, spaces); on `poi_mv_calculator.xlsm` and `poi_monthly_budget.xlsx`.
- **Notes (#52)**: add two, replace, remove both (bytes back to the original); notes on `poi_comments.xlsx` and on `57181.xlsm` (protected sheets, existing comments, VBA); refused on the threaded comment in `poi_lo_sparklines.xlsx`; insert rows above a note (it moves); LibreOffice headless `--convert-to ods` shows the notes with their authors.
