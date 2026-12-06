# xle for developers

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

This page is for people who build on xle or work on it: how the edit stays lossless, the MCP
tools and CLI commands, the libraries, packages, repository layout and tests. To use xle from
an agent, start with the [Quickstart](quickstart.md).

## How the edit stays lossless

Most spreadsheet libraries (exceljs, SheetJS CE, openpyxl, …) parse the workbook into an object model and write a new
file from it. Anything the model doesn't cover is silently dropped: charts, pivots, slicers, sparklines, VBA, `extLst`
features. xle does **surgical edits** instead:

- the zip container is rewritten, but every untouched part is **raw-copied still compressed** (same bytes, same CRC);
- in an edited worksheet, only the `<c>` elements you changed are spliced. Rows, other cells, conditional formats,
  data validations and `extLst` stay byte-identical;
- strings are written inline (`t="inlineStr"`), so `sharedStrings.xml` is never rewritten;
- consistency fixes are minimal and explicit: overwriting a shared-formula master expands its dependents into standalone
  formulas, `calcChain.xml` is dropped only when a formula cell is touched, and `fullCalcOnLoad="1"` is set on
  `<calcPr>` so cached formula results get recalculated (turn this off with `recalcOnOpen = false`).

## Agent surfaces: MCP server, `xle` CLI, skill

Agents edit files people built, so the edit has to be surgical and checkable. Three surfaces
share one Rust implementation (`crates/agent`):

| Surface | What | Install |
|---|---|---|
| MCP server (stdio) | `xlsx_open`, `xlsx_read_range`, `xlsx_set_cells`, `xlsx_fill_template`, `xlsx_fill_down`, `xlsx_add_sheet`, `xlsx_insert_rows`, `xlsx_format`, `xlsx_create`, `xlsx_export_csv`, `xlsx_layout`, `xlsx_rules`, `xlsx_chart`, `xlsx_define_name`, `xlsx_note`, `xlsx_table`, `xlsx_link`, `xlsx_image`, `xlsx_rename_sheet`, `xlsx_delete_sheet`, `xlsx_features`, `xlsx_xml`, `xlsx_calc`, `xlsx_recalc`, `xlsx_find`, `xlsx_inspect`, `xlsx_diff`, `xlsx_save` | the plugin, or `node ~/.xle/launcher/xle.js setup` for other clients ([getting started](getting-started.md#the-mcp-server-in-another-app)) |
| CLI `xle` | `summary`, `read` (`--styles`), `features`, `xml`, `new`, `import` (CSV, .xls, .xlsb, .ods), `export-csv`, `set`, `fill`, `style`, `columns`, `rows`, `hide-sheet`/`unhide-sheet`, `freeze`, `merge`/`unmerge`, `validate`, `cond-format`, `chart`, `name` (defined names), `note` (cell notes), `table`, `link`, `image`, `fill-down`/`fill-right`, `add-sheet`, `copy-sheet`, `rename-sheet`, `delete-sheet`, `insert-rows`/`delete-rows`/`insert-cols`/`delete-cols`, `calc`, `recalc`, `find`, `audit`, `model`, `check`, `errors`, `trace`, `goal-seek`, `diff`, all with `--json`; no network, no root | `node ~/.xle/launcher/xle.js setup` ([getting started](getting-started.md#the-xle-command-line-tool)) |
| Agent skill | When and how to use the above safely | copy `skills/xle/` to `.claude/skills/`; paste `skills/AGENTS.md` into your AGENTS.md |
| Plugin (Claude Code, Codex) | MCP server + skill + `/xle:demo`, `/xle:summary`, `/xle:check`; prebuilt engine, no Rust; from this repo | [getting started](getting-started.md#claude-code); packaging details in [docs/install-plugin.md](install-plugin.md) |

Structural changes update every reference (formulas, names, CF, validation, tables, charts, pivot sources,
drawings, comments) and are proven by undoing them; what cannot be done safely is refused. `xle calc` evaluates
formulas with IronCalc and reports a value only when the evaluator reproduces Excel's saved values for the file and
implements every function involved. Array formulas (CSE `{=…}`, dynamic arrays) are computed by xle's own array
evaluator with Excel's array semantics on top of IronCalc's results; what it cannot model is refused, never guessed,
and a new formula whose result is several cells spills like Excel 365. `new`, `set` and `fill` store the results
of the formulas they affect as cached values (`--no-recalc` to skip), written by the surgical writer, never by IronCalc. Formatting adds style
records without changing existing ones; a sheet rename rewrites every reference to the sheet.

![The xle commands an agent runs to add October to a monthly report: summary, then set with the change report saying 14 of 16 parts are byte-identical and nothing else changed.](assets/demo.gif)

<sub>The same edit through the `xle` CLI, real output, recorded with
[`assets/demo.tape`](assets/demo.tape).</sub>

What the agent sees:

```text
$ xle summary poi_monthly_budget.xlsx                    # ~130 tokens
poi_monthly_budget.xlsx: 1 sheets, 2 tables, 1 charts, 1 images, 2 names
- 'Simple Monthly Budget' (A1:H23, 22 rows, 5 formulas, 5 merged, 2 cond formats, 1 charts)
  header row 3: B=MONTHLY INCOME | E=PERCENTAGE OF INCOME SP…
  table tblIncome B4:C7 (3 data rows): Item | Amount
  table tblExpenses B10:C23 (13 data rows): Item | Amount
names: TotalMonthlyExpenses=SUM(tblExpenses[Amount]), TotalMonthlyIncome=SUM(tblIncome[Amount])

$ xle fill budget.xlsx -o march.xlsx --values '{"tblIncome[Amount]":[3100,1200,180]}'
set 3 cell(s)
  'Simple Monthly Budget'!C5 (via tblIncome[Amount]): 2500 → 3100
  ...
check: 3 cell(s) changed in 'Simple Monthly Budget'. 22 of 24 parts byte-identical (same compressed bytes).
In edited sheets, everything except the listed cells is byte-identical. Expected bookkeeping: xl/workbook.xml.
Nothing else changed.
```

- **Targets**: `B2`, `'My sheet'!A1:C9`, `B:D`, table `Sales`, table column `Sales[Amount]`, defined name `TaxRate`.
- **Reads** are markdown (or JSON) capped at 500 cells with a pointer to the next page; tables come back as
  records keyed by column name; date-formatted numbers come back as ISO dates; `--formulas`, `--formats`.
- **Diff** compares every zip entry (compressed bytes + CRC), lists changed cells, checks that each edited sheet is
  byte-identical outside those cells, and labels expected bookkeeping (recalc flag, dropped calcChain, new
  `<row>`/`<dimension>`). Additions are listed in plain words (a new sheet, name, chart, notes, a validation
  or conditional-format rule, frozen panes, a table that grew); anything else, such as a changed or removed part or
  name, is flagged `ATTENTION` with `lossless: false`.
- **Tables grow like in Excel**: a value written just right of a table, or just below one without a totals row,
  extends it (range, filter, column list); `--no-extend-tables` / `extend_tables=false` turns that off (on `set`,
  `fill`, `fill-down` / `fill-right`). Rows inserted inside a table stay inside its filter, and the report names the
  formula columns the new rows still need (`xlsx_fill_down`).
- **Formula results**: `new`, `set` and `fill` compute the formulas they affect and store the trusted results, so a
  read right after a write shows current values; anything not computed with confidence is listed and left for Excel
  to calculate on open (`--no-recalc` skips computing).

Library use: `require('@xlehq/node').agent.{summary,read,set,fill,diff}(bytes, …)`,
`xle.agent_call(op, [bytes], json_args)` in Python, or `xle_agent::{summary,read,apply,diff}` in Rust.

### Packages (prepared, not published)

Prebuilt for macOS (arm64, x64), Linux (x64, arm64; glibc ≥ 2.17 and musl/Alpine) and
Windows (x64). The names below are proposed and free on both registries; **none of these
commands work until the first release** (see [docs/RELEASING.md](RELEASING.md)).

```sh
claude mcp add xle -- npx -y @xlehq/mcp   # MCP server
npx -y xle summary report.xlsx            # CLI, Node ≥ 18
uvx xle summary report.xlsx               # CLI, Python ≥ 3.9
npm i -g xle                              # or: npm i @xlehq/node (library + `xle`)
pip install xle                           # `xle` command + `import xle`
```

| Package | Registry | What |
|---|---|---|
| `@xlehq/mcp` | npm | MCP server (stdio), `npx -y @xlehq/mcp` |
| `xle` | npm | `npx xle …` launcher for the CLI |
| `@xlehq/node` | npm | Node API + `xle` bin; pulls one `@xlehq/node-<platform>` prebuilt addon |
| `xle` | PyPI | abi3 wheels (one per platform, CPython ≥ 3.9) + sdist; `xle` command |

From a checkout (needs Rust):

```sh
cargo build --release -p xle-agent && alias xle=$PWD/target/release/xle
xle summary docs/samples/monthly-report.xlsx
cd bindings/node && npm ci && npm run build && cd ../..
claude mcp add xle -- node "$PWD/bindings/mcp/server.js"
```

## Libraries

The Rust core has Node.js (napi-rs) and Python (pyo3) bindings. The packages are not
published yet; build them from this checkout (see Development).

### Node.js

```js
const xe = require('@xlehq/node')
const fs = require('node:fs')

const wb = xe.open(fs.readFileSync('report.xlsx'))
const sheet = wb.sheet('Summary')
sheet.cell('B2').value = 42             // number, string, boolean, Date, null (clear), CellError
sheet.cell('B3').formula = 'B2*2'       // formulas, with or without "="
console.log(sheet.cell('A1').value)     // read values (cached results for formulas)
for (const c of sheet.cells()) {}       // { ref, value, formula, style }
fs.writeFileSync('report.out.xlsx', wb.save())
```

### Python

```python
import xle
wb = xle.open(open("report.xlsx", "rb").read())
wb["Summary"]["B2"] = 42
wb["Summary"].set_formula("B3", "B2*2")
open("report.out.xlsx", "wb").write(wb.save())
```

### Rust

```rust
use xle_core::{Workbook, CellValue};
let mut wb = Workbook::open(std::fs::read("report.xlsx")?)?;
wb.set_value("Summary", "B2", CellValue::Number(42.0))?;
std::fs::write("report.out.xlsx", wb.save()?)?;
```

## Layout

| Path | What |
|---|---|
| `crates/core` | Rust engine: zip/OPC package, byte-offset XML tokenizer, sheet index and splicer, formula shifting |
| `bindings/node` | napi-rs binding + JS API (`index.js`, `index.d.ts`) |
| `bindings/python` | pyo3 binding (maturin), `xle` console script |
| `crates/agent` | Agent surfaces: summary, read, batch edits, lossless diff, `xle` CLI |
| `bindings/mcp` | MCP server (stdio, zero dependencies besides the Node binding) |
| `skills/` | `SKILL.md` for Claude Code / Agent Skills, `AGENTS.md` snippet |
| `tests/fixtures` | Real Excel files from the Apache POI corpus (Apache-2.0) |
| `docs/` | User guides, references, sample files (`docs/samples`); project notes |

## Development

```sh
cargo test -p xle-core -p xle-agent           # core + agent tests (corpus tests run if corpus/.cache exists)
cargo run --release -p xle-core --example smoke -- <dir-of-xlsx>
cd bindings/node && npm ci && npm run build && npm test
cd bindings/mcp && npm test                             # drives the MCP server over stdio
cd bindings/python && maturin develop --release && pytest tests
node scripts/docs/check-docs.mjs                       # docs consistency
node scripts/docs/run-examples.mjs                     # runs every example in docs/ (needs target/release/xle)
```
