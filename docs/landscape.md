# Landscape: open-source tools for Excel files, and what agents use

_Checked 2026-12-04. This extends [competitors.md](competitors.md) (2026-11-30, round-trip editing libraries only). This page covers every open-source tool we found that people or agents use to **read, write, create, compute or check** Excel files, plus every Excel MCP server and agent skill we found._

How the data was gathered:
- **Repo data** (stars, licence, last push, archived) comes from the GitHub REST API (`api.github.com/repos/<owner>/<repo>`).
- **Weekly downloads** come from `api.npmjs.org` (npm), `pypistats.org` (PyPI), and "recent downloads" (90 days) from `crates.io`.
- **Candidates** came from GitHub search ("excel mcp", "xlsx mcp", "spreadsheet mcp server", "mcp-server-excel", "openpyxl mcp", "excel agent skill", …), the official MCP registry (`registry.modelcontextprotocol.io/v0/servers?search=excel|xlsx`), and the dependency lists of the servers found.

Every URL below is on the project's own host: github.com, pypi.org, npmjs.com or crates.io, or LibreOffice's and Gnumeric's own sites. There are no mirror domains. The licence column shows what the repo's LICENSE file says, read directly when GitHub's API reported `NOASSERTION`. Nothing was installed or run for this page except xle itself and LibreOffice headless. Preservation results come from our own benchmark (`bench/RESULTS.md`, 30 real files, one cell edited). GRID (commercial) is named only from its public pages, and no GRID software was installed or run.

Columns: **R** read · **W** edit an existing file · **C** create a new file · **Calc** formula evaluation · **Keep** what an edit keeps of the parts the tool does not model (see the bench) · **Agent**: MCP server, CLI or skill.
✓ yes · ◐ partial · ✗ no.

## 1. Libraries: Python

| Tool | Licence | R | W | C | Calc | Keep | Agent | Activity (2026-12) |
|---|---|:-:|:-:|:-:|:-:|---|---|---|
| [openpyxl](https://pypi.org/project/openpyxl/) (code on foss.heptapod.net) | MIT | ✓ | ✓ | ✓ | ✗ | **Poor**: the bench kept 4/30 files intact; it drops images, charts on some files, extLst, printer settings and custom XML | Used by most Python MCP servers and by Anthropic's `xlsx` skill | 3.1.5; ~91M dl/wk |
| [XlsxWriter](https://github.com/jmcnamara/XlsxWriter) | BSD-2 | ✗ | ✗ | ✓ | ✗ | n/a (write-only) | – | 4.0k★, pushed 2026-12-03; ~46M dl/wk |
| [pandas](https://github.com/pandas-dev/pandas) `read_excel`/`to_excel` | BSD-3 | ✓ | ✗ | ✓ | ✗ | n/a (it writes a new file) | Used for bulk data by most skills | 50.8k★; ~173M dl/wk |
| [python-calamine](https://github.com/dimastbk/python-calamine) | MIT | ✓ (xlsx/xlsb/xls/ods) | ✗ | ✗ | ✗ | n/a | – | 523★; ~2.8M dl/wk |
| [fastexcel](https://github.com/ToucanToco/fastexcel) (polars' `read_excel` engine) | MIT | ✓ | ✗ | ✗ | ✗ | n/a | – | 256★; ~1.0M dl/wk |
| [xlrd](https://github.com/python-excel/xlrd) | BSD | ✓ .xls only (2.x) | ✗ | ✗ | ✗ | n/a | – | 2.2k★; ~23M dl/wk |
| [xlwt](https://github.com/python-excel/xlwt) | BSD | ✗ | ✗ | ✓ .xls | ✗ | n/a | – | **archived**; ~2.4M dl/wk |
| [pyxlsb](https://github.com/willtrnr/pyxlsb) | LGPL-3 | ✓ .xlsb | ✗ | ✗ | ✗ | n/a | – | 97★, last push 2023-08; ~2.5M dl/wk |
| [PyExcelerate](https://github.com/kz26/PyExcelerate) | BSD-2 | ✗ | ✗ | ✓ (fast) | ✗ | n/a | – | 560★; ~96k dl/wk |
| [pyexcel](https://github.com/pyexcel/pyexcel) | BSD-3 | ✓ | ◐ (rewrites) | ✓ | ✗ | Poor (plugin writers) | – | 1.3k★; ~184k dl/wk |
| [pylightxl](https://pypi.org/project/pylightxl/) | MIT | ✓ | ◐ | ✓ | ✗ | Poor | – | ~103k dl/wk |
| [xlsx2csv](https://github.com/dilshod/xlsx2csv) | MIT | ✓ → CSV | ✗ | ✗ | ✗ | n/a | CLI | 1.8k★; ~343k dl/wk |
| [excelize-py](https://github.com/xuri/excelize-py) | BSD-3 | ✓ | ✓ | ✓ | ◐ | Good (see excelize) | – | 52★; ~1.2k dl/wk |
| [xlwings](https://github.com/xlwings/xlwings) | BSD-3 (core) + commercial PRO | ✓ | ✓ | ✓ | ✓ (via Excel) | **Excel itself** (needs Excel on Windows or macOS) | Several MCP servers wrap it | 3.4k★; ~207k dl/wk |
| [formulas](https://github.com/vinci1it2000/formulas) | EUPL-1.1 | ✓ | ✗ | ◐ (writes computed books) | ✓ (formula engine and model compiler) | n/a | Used by haris-musa's MCP server | 505★; ~1.2M dl/wk |
| [pycel](https://github.com/dgorissen/pycel) | GPL-3 | ✓ | ✗ | ✗ | ✓ (compiles a workbook to Python) | n/a | – | 635★, active |
| [xlcalculator](https://github.com/bradbase/xlcalculator) | MIT | ✓ | ✗ | ✗ | ✓ | n/a | – | 163★, last push 2026-04 |
| [koala2](https://github.com/vallettea/koala) | GPL-3 | ✓ | ✗ | ✗ | ✓ | n/a | – | 158★ |
| [formualizer](https://github.com/PSU3D0/formualizer) (Rust; Python, npm and WASM) | MIT/Apache-2.0 | ✓ | ◐ (`recalc` fills caches; "styles and the rest of the package are preserved", per its README) | ◐ | ✓ ("400+ functions", dynamic arrays, LET/LAMBDA) | Not measured | **CLI + MCP** ("agent-spreadsheet") | 222★, pushed 2026-12-04; PyPI ~23k dl/wk |
| [IronCalc](https://github.com/ironcalc/IronCalc) (Python wheel `ironcalc`) | MIT/Apache-2.0 | ✓ | ◐ (model rebuild) | ✓ | ✓ | Poor (model rebuild) | – | see Rust |
| [msoffcrypto-tool](https://github.com/nolze/msoffcrypto-tool) | MIT | decrypts password-protected files | – | – | – | – | CLI | ~5.0M dl/wk |
| [oletools](https://github.com/decalage2/oletools) (`olevba`) | BSD-2 | reads VBA source | – | – | – | – | CLI | 3.5k★ |
| [markitdown](https://github.com/microsoft/markitdown) | MIT | ✓ → Markdown | ✗ | ✗ | ✗ | n/a | CLI + MCP (`markitdown-mcp`) | 200k★; ~9.0M dl/wk |
| [odfpy](https://github.com/eea/odfpy) | GPL-2/Apache-2/LGPL | ✓ .ods | ✓ .ods | ✓ .ods | ✗ | – | – | 368★ |
| [duckdb-excel](https://github.com/duckdb/duckdb-excel) | MIT | ✓ (SQL over sheets) | ✗ | ✓ | ✗ | n/a | – | 65★ |

## 2. Libraries: JavaScript / TypeScript

| Tool | Licence | R | W | C | Calc | Keep | Agent | Activity |
|---|---|:-:|:-:|:-:|:-:|---|---|---|
| [exceljs](https://www.npmjs.com/package/exceljs) | MIT | ✓ | ✓ (model rebuild) | ✓ | ✗ | **Poor**: 2/30 intact in the bench | Used by several MCP servers | last release 2023-10 (4.4.0), push 2025-01; ~30M dl/wk |
| [SheetJS CE `xlsx`](https://www.npmjs.com/package/xlsx) | Apache-2.0 (Pro is paid) | ✓ (many formats) | ◐ | ✓ | ✗ | **Worst**: 0/30 intact; drops styles, charts, CF, DV | – | npm frozen at 0.18.5; newer CE releases only on cdn.sheetjs.com; ~14M dl/wk |
| [xlsx-js-style](https://github.com/gitbrent/xlsx-js-style) | Apache-2.0 | ✓ | ◐ | ✓ (with styles) | ✗ | SheetJS-based | – | ~1.3M dl/wk |
| [xlsx-populate](https://github.com/dtjohnson/xlsx-populate) | MIT | ✓ | ✓ (DOM) | ✓ | ✗ | Fair: 11/30 intact | – | dormant (push 2024-03); ~299k dl/wk |
| [hucre](https://github.com/productdevbook/hucre) | MIT | ✓ | ✓ | ✓ | ✗ | Fair: 2/30 intact, but charts and pivots kept | – | 2.3k★, active; ~157k dl/wk |
| [modern-xlsx](https://github.com/ABCrimson/modern-xlsx) (Rust → WASM) | MIT | ✓ | ✓ | ✓ | ✗ | Good: 21/30 intact | – | ~750 dl/wk |
| [excelize-wasm](https://github.com/xuri/excelize-wasm) | BSD-3 | ✓ | ✓ | ✓ | ◐ | **Good**: 29/30 intact; slow on large files | – | ~34k dl/wk |
| [read-excel-file](https://github.com/catamphetamine/read-excel-file) / [write-excel-file](https://github.com/catamphetamine/write-excel-file) | MIT | ✓ / ✗ | ✗ | ✗ / ✓ | ✗ | n/a | – | ~6.0M / ~3.3M dl/wk |
| [node-xlsx](https://github.com/mgcrea/node-xlsx) | Apache-2.0 | ✓ | ✗ | ✓ | ✗ | n/a (SheetJS) | – | ~587k dl/wk |
| [xlsx-template](https://github.com/optilude/xlsx-template) | MIT | – | ◐ (fills placeholders) | – | ✗ | Fair | – | ~30k dl/wk |
| [HyperFormula](https://github.com/handsontable/hyperformula) | **Proprietary since v4** (the LICENSE now reads "licensed, not sold"; it used to be GPL-3/commercial) | – | – | – | ✓ (engine only, no file I/O) | – | Used by ishayoyo/excel-mcp | 2.8k★; ~622k dl/wk |
| [Formula.js](https://github.com/formulajs/formulajs) | MIT | – | – | – | ◐ (functions, no dependency graph) | – | – | ~847k dl/wk |
| [fast-formula-parser](https://github.com/LesterLyu/fast-formula-parser) | MIT | – | – | – | ◐ | – | – | ~413k dl/wk |
| [xlsx-calc](https://github.com/fabiooshiro/xlsx-calc) | MIT (package.json; no LICENSE file) | – | – | – | ◐ (on SheetJS objects) | – | – | ~145k dl/wk |
| [Univer](https://github.com/dream-num/univer) | Apache-2.0 | ◐ (xlsx import/export is in the paid "Pro" tier) | – | – | ✓ (full engine) | – | Has MCP integrations | 32.5k★; `@univerjs/core` ~955k dl/wk |
| [FortuneSheet](https://github.com/ruilisi/fortune-sheet) / [x-spreadsheet](https://github.com/myliang/x-spreadsheet) | MIT | UI components, not file libraries | | | ◐ | – | – | 3.8k★ / 14.6k★ (x-spreadsheet dormant since 2024-08) |
| [@ironcalc/wasm](https://www.npmjs.com/package/@ironcalc/wasm) | MIT/Apache-2.0 | see IronCalc | | | | | | ~191k dl/wk |

## 3. Libraries: Rust, Go, Java, .NET, C/C++, PHP, Ruby, R, Julia

| Tool | Lang | Licence | R | W | C | Calc | Keep | Activity |
|---|---|---|:-:|:-:|:-:|:-:|---|---|
| [calamine](https://github.com/tafia/calamine) | Rust | MIT | ✓ (xlsx/xlsb/xls/ods) | ✗ | ✗ | ✗ | n/a | 2.5k★; 9.2M crate dl (90 d). **xle uses it for `.xls`/`.xlsb`/`.ods` import** |
| [rust_xlsxwriter](https://github.com/jmcnamara/rust_xlsxwriter) | Rust | MIT/Apache-2.0 | ✗ | ✗ | ✓ | ✗ | n/a | 605★; 3.9M dl |
| [umya-spreadsheet](https://github.com/MathNya/umya-spreadsheet) | Rust | MIT | ✓ | ✓ (model) | ✓ | ✗ | Poor (model rebuild) | 496★; 631k dl |
| [IronCalc](https://github.com/ironcalc/IronCalc) | Rust (+ Python, WASM) | MIT/Apache-2.0 | ✓ | ◐ | ✓ | ✓ | Model rebuild | 4.3k★, very active. **xle's scalar evaluator** |
| [formualizer](https://github.com/PSU3D0/formualizer) | Rust | MIT/Apache-2.0 | ✓ | ◐ | ◐ | ✓ | see Python | 5.4k crate dl |
| [spreadsheet-ods](https://crates.io/crates/spreadsheet-ods) | Rust | MIT/Apache-2.0 | ✓ .ods | ✓ | ✓ | ✗ | – | 12.5k dl |
| [edit-xlsx](https://crates.io/crates/edit-xlsx) | Rust | MIT | ✓ | ◐ | ✓ | ✗ | – | dormant |
| [excelize](https://github.com/qax-os/excelize) | Go | BSD-3 | ✓ | ✓ | ✓ | ◐ (`CalcCellValue`) | **Good** (29/30 via WASM in the bench) | 21.2k★, very active. Used by negokaz/excel-mcp-server |
| [tealeg/xlsx](https://github.com/tealeg/xlsx) | Go | BSD-3 | ✓ | ◐ | ✓ | ✗ | Poor | **archived** |
| [Apache POI](https://github.com/apache/poi) (XSSF/HSSF/SXSSF) | Java | Apache-2.0 | ✓ (xls, xlsx) | ✓ (DOM) | ✓ | ✓ (`FormulaEvaluator`) | Mostly good (keeps unknown parts) | 2.3k★, active |
| [Apache Fesod](https://github.com/apache/fesod) (was Alibaba EasyExcel, now archived) | Java | Apache-2.0 | ✓ (streaming) | ✗ | ✓ | ✗ | n/a | 6.3k★ |
| [dhatim/fastexcel](https://github.com/dhatim/fastexcel) | Java | Apache-2.0 | ✓ | ✗ | ✓ (fast) | ✗ | n/a | 918★ |
| [docx4j](https://github.com/plutext/docx4j) (xlsx4j) | Java | Apache-2.0 | ✓ | ✓ (JAXB) | ✓ | ✗ | Fair | 2.4k★ |
| [ClosedXML](https://github.com/ClosedXML/ClosedXML) | .NET | MIT | ✓ | ✓ (model) | ✓ | ✓ | Fair (model rebuild) | 5.8k★ |
| [EPPlus](https://github.com/EPPlusSoftware/EPPlus) | .NET | **Polyform Noncommercial** (v5+; commercial licence for business use) | ✓ | ✓ | ✓ | ✓ | Fair | 2.0k★ |
| [NPOI](https://github.com/nissl-lab/npoi) | .NET | Apache-2.0 | ✓ (xls, xlsx) | ✓ | ✓ | ✓ | Mostly good (POI port) | 6.2k★ |
| [Open XML SDK](https://github.com/dotnet/Open-XML-SDK) | .NET | MIT | ✓ (typed DOM) | ✓ (low level) | ✓ | ✗ | **Good** (part-level editing) | 4.6k★ |
| [ExcelDataReader](https://github.com/ExcelDataReader/ExcelDataReader) / [Sylvan.Data.Excel](https://github.com/MarkPflug/Sylvan.Data.Excel) | .NET | MIT | ✓ | ✗ | ✗ / ◐ | ✗ | n/a | 4.4k★ / 362★ |
| [MiniExcel](https://github.com/mini-software/MiniExcel) | .NET | Apache-2.0 | ✓ (streaming) | ◐ (template fill) | ✓ | ✗ | Fair | 3.7k★ |
| [libxlsxwriter](https://github.com/jmcnamara/libxlsxwriter) | C | BSD-2 | ✗ | ✗ | ✓ | ✗ | n/a | 1.8k★ |
| [OpenXLSX](https://github.com/troldal/OpenXLSX) / [xlnt](https://github.com/tfussell/xlnt) / [QXlsx](https://github.com/QtExcel/QXlsx) | C++ | BSD-3 / MIT / MIT | ✓ | ✓ | ✓ | ✗ | Fair to poor | 1.8k★ / 1.7k★ (dormant since 2024-08) / 1.5k★ |
| [libxls](https://github.com/libxls/libxls) | C | BSD-2 | ✓ .xls | ✗ | ✗ | ✗ | n/a | 540★ |
| [PhpSpreadsheet](https://github.com/PHPOffice/PhpSpreadsheet) | PHP | MIT | ✓ (many formats) | ✓ (model) | ✓ | ✓ | Poor (drops charts unless asked) | 14.0k★ |
| [OpenSpout](https://github.com/openspout/openspout) | PHP | MIT | ✓ (streaming) | ✗ | ✓ | ✗ | n/a | 1.3k★ |
| [roo](https://github.com/roo-rb/roo) / [caxlsx](https://github.com/caxlsx/caxlsx) / [rubyXL](https://github.com/weshatheleopard/rubyXL) / [write_xlsx](https://github.com/cxn03651/write_xlsx) | Ruby | MIT | ✓ / ✗ / ✓ / ✗ | ✗ / ✗ / ✓ / ✗ | ✗ / ✓ / ✓ / ✓ | ✗ | rubyXL: fair | 2.9k★ / 654★ / 1.3k★ / 303★ |
| [readxl](https://github.com/tidyverse/readxl) / [openxlsx](https://github.com/ycphs/openxlsx) / [openxlsx2](https://github.com/JanMarvin/openxlsx2) / [writexl](https://github.com/ropensci/writexl) / [tidyxl](https://github.com/nacnudus/tidyxl) | R | MIT / MIT / MIT / BSD-2 / GPL-3 | ✓ / ✓ / ✓ / ✗ / ✓ (cells and formulas) | ✗ / ✓ / ✓ / ✗ / ✗ | ✗ / ✓ / ✓ / ✓ / ✗ | ✗ | openxlsx2: fair | active |
| [XLSX.jl](https://github.com/JuliaData/XLSX.jl) | Julia | MIT | ✓ | ✓ | ✓ | ✗ | Fair | 314★ |

## 4. Applications run headless

| Tool | Licence | What agents use it for | Notes |
|---|---|---|---|
| [LibreOffice](https://www.libreoffice.org/) (`soffice --headless`, UNO) | MPL-2.0 | **Recalculating** files written by openpyxl (Anthropic's `xlsx` skill does this with `recalc.py`). Converting xls/xlsx/ods/csv/pdf. Opening a file to check it | The LibreOffice evaluator differs from Excel on some locale-dependent text parsing (`docs/ssb-v1-official.md`). Its own xlsx export is a full rewrite |
| [Gnumeric `ssconvert`](https://gitlab.gnome.org/GNOME/gnumeric) | GPL-2/3 | Format conversion and recalculation | Rarely used by agents |
| [ONLYOFFICE Document Server](https://github.com/ONLYOFFICE/DocumentServer) | AGPL-3.0 | Server-side conversion and editing | Heavy (a server) |
| Microsoft Excel via COM / AppleScript / xlwings | Proprietary | **Real Excel**: exact calculation, Power Query, VBA | Windows (or macOS with xlwings), a licence, a desktop session. Several MCP servers below drive it |

## 5. Excel MCP servers

Sorted by GitHub stars. "Engine" is the library each one uses, read from its dependency file (pyproject.toml, package.json, go.mod, Cargo.toml) or its README.

| Server | Licence | Engine | Lang | Tools (README) | Calc | Keep on edit | ★ / activity |
|---|---|---|---|---|---|---|---|
| [haris-musa/excel-mcp-server](https://github.com/haris-musa/excel-mcp-server) (PyPI `excel-mcp-server`) | MIT | **openpyxl + formulas**, plus "a package layer [that] keeps" sheet extensions (pyproject comment) | Python | ~50: read/write ranges, formatting, CF, DV, **tables, charts (incl. 2016 types), pivot tables, slicers, sparklines, images, notes, defined names, print setup, protection, grouping**, insert/delete rows with reference updates, sort/filter/replace, goal seek, trace, VBA read (write opt-in), import/export | ✓ "479 functions, checked against 25,000+ formulas recorded from real Excel"; refuses what it cannot reproduce | Claims threaded comments, shapes and form controls are "kept as they are". **Not measured by us**; openpyxl itself scores 4/30 in our bench | **4.4k★**, pushed 2026-12-03; PyPI ~97k dl/wk. **The main open-source competitor** |
| [negokaz/excel-mcp-server](https://github.com/negokaz/excel-mcp-server) (npm `@negokaz/excel-mcp-server`) | MIT | excelize (+ go-ole for live Excel on Windows) | Go | read/write sheet, format range, create table, copy sheet, screen capture | ✗ | Good (excelize) | 1.0k★, last push 2025-07; ~4.9k dl/wk |
| [sbroenne/mcp-server-excel](https://github.com/sbroenne/mcp-server-excel) | MIT | **Excel COM** (real Excel) | C# | Power Query, DAX/Data Model, VBA, tables, ranges, charts; MCP + CLI | ✓ (Excel) | Excel itself | 986★, pushed 2026-12-04. Windows + Excel only |
| [Lillard01/chatExcel-mcp](https://github.com/Lillard01/chatExcel-mcp) | MIT | pandas / openpyxl | Python | analysis and code execution | ✗ | Poor | 241★, last push 2025-06 |
| [Aimino-Tech/opendocswork-mcp](https://github.com/Aimino-Tech/opendocswork-mcp) | GPL-3.0 | calamine + rust_xlsxwriter | Rust | Office documents (Excel, Word, PowerPoint) | ✗ | n/a (read, then write a new file) | 168★ |
| [yzfly/mcp-excel-server](https://github.com/yzfly/mcp-excel-server) | none stated | pandas | Python | read, analyse, write | ✗ | Poor | 95★ |
| [PSU3D0/formualizer](https://github.com/PSU3D0/formualizer) "agent-spreadsheet" | MIT/Apache-2.0 | formualizer | Rust | CLI + MCP: recalc, evaluate, inspect | ✓ | Recalc fills caches only | 222★, very active |
| [jwadow/mcp-excel](https://github.com/jwadow/mcp-excel) | AGPL-3.0 | pandas / openpyxl | Python | atomic analysis operations | ✗ | read-mostly | 46★ |
| [ishayoyo/excel-mcp](https://github.com/ishayoyo/excel-mcp) | MIT | exceljs + HyperFormula | TS | read/write/analyse, formulas | ✓ (HyperFormula) | Poor (exceljs) | 38★ |
| [guillehr2/Excel-MCP-Server-Master](https://github.com/guillehr2/Excel-MCP-Server-Master) | MIT | openpyxl / pandas | Python | create, edit, charts | ✗ | Poor | 35★ |
| [VOYAGER-Inc/excel-vision-mcp](https://github.com/VOYAGER-Inc/excel-vision-mcp) | MIT | openpyxl (+ image extraction) | Python | read with embedded images, write | ✗ | Poor | 20★ |
| [jonemo/openpyxl-mcp-server](https://github.com/jonemo/openpyxl-mcp-server) | MIT | openpyxl | Python | thin openpyxl wrapper | ✗ | Poor | 19★ |
| [ThepExcel/ThepExcelMCP](https://github.com/ThepExcel/ThepExcelMCP) | MIT | – | Python | – | – | – | 18★, active |
| [WilliamSmithEdward/xlide_mcp](https://github.com/WilliamSmithEdward/xlide_mcp) (registry: `xlide-excel-office-vba-mcp`) | MIT | own VBA/OLE tooling | Python | read, write, test and diff **VBA**, forms, Power Query | – | – | 13★, active |
| [dosev-ai/mcp-office](https://github.com/dosev-ai/mcp-office) (registry: "65-tool Excel MCP server") | MIT | openpyxl (+ pywin32 COM on Windows) | Python | 65 tools: read, write, format, export | ◐ (COM) | Poor without COM | 9★ |
| [senoff/xlsx-for-ai](https://github.com/senoff/xlsx-for-ai) (npm `xlsx-for-ai`) | MIT | own (only the MCP SDK as a dependency) | JS | schema, diff, eval, validate, redact, convert, "doctor" | ◐ | not measured | 6★; ~2.3k dl/wk |
| [zavora-ai/excel-mcp-server](https://github.com/zavora-ai/excel-mcp-server) | Apache-2.0 | own Rust workspace | Rust | open/create/save workbook, write rows, cells, rich text, page setup, visibility, properties | ✗ | – | 4★ |
| [mickey-ichi/graph-excel-mcp](https://github.com/mickey-ichi/graph-excel-mcp) | MIT | Microsoft Graph | TS | workbooks on SharePoint/OneDrive | ✓ (Excel Online) | Excel Online | 4★ |
| [koleharv/xlsx-audit-mcp](https://github.com/koleharv/xlsx-audit-mcp) (registry: `arose26/xlsx-audit-mcp`) | MIT | fast-xml-parser + fflate | TS | audit (read-only) | – | – | 0★ |
| [Antrakt92/mcp-server-excel](https://github.com/Antrakt92/mcp-server-excel) | MIT | Excel COM | C# | audit, compute with desktop Excel | ✓ (Excel) | Excel | new |
| Many single-author servers: zhiwei5576, fish0710, mort-lab, mbeps, az-coder-123, TangentDomain (game config tables), kousunh, xuhongxin, fbeelm, ykarapazar (OLE), shuncongci (COM), llllxxlllll (xlwings), prizmPrograms (VBA), j4flmao/slim-sheet, simonliu-ai-product/open-spreadsheet, … | mostly MIT | openpyxl, exceljs, xlwings or COM | – | small read/write sets | – | – | 0–51★ each |

Registry-only entries with no public source (named here, not assessed): `com.stagenth/excel-chart`, `de.innov-ai-tive.excel-ai-ze/excelaize`, `io.github.AlgForce/exceldashboard-ai`, `io.github.diyaluo/excel-toolkit-mcp`, `com.myclawn/excel`, `cn.com.grapecity/gcexcel` (documentation for the commercial GcExcel).

## 6. Agent skills

| Skill | Licence | What it does | Engine |
|---|---|---|---|
| [anthropics/skills `xlsx`](https://github.com/anthropics/skills/tree/main/skills/xlsx) | Apache-2.0 (LICENSE.txt in the skill) | Create and edit workbooks; "Zero formula errors"; mandatory recalc | **openpyxl** for edits, pandas for bulk data, markitdown for reading, LibreOffice `recalc.py` for values |
| [openai/skills](https://github.com/openai/skills) | – | **No spreadsheet skill** in `.curated` or `.system` (checked 2026-12-04; there are pdf, jupyter and others) | – |
| [freyzo/excel-agent-skills](https://github.com/freyzo/excel-agent-skills) | none stated | MCP tools for Excel "without burning context" | – |
| formualizer `skills/` | MIT/Apache-2.0 | ships agent skills for its CLI | formualizer |
| **xle** `skills/xle` + `skills/AGENTS.md` + plugin | AGPL-3.0 | lossless edit, calc, audit, check | xle |

## 7. Commercial (public pages only, nothing tested)

Aspose.Cells, GrapeCity/MESCIUS SpreadJS and GcExcel, Syncfusion XlsIO, Spire.XLS, SheetJS Pro, and GRID. GRID's licence forbids competitive analysis, so it was not installed or run. Also Microsoft Graph's Excel REST API and Office.js (both need Microsoft 365), and the Copilot / Claude / ChatGPT agents that work inside Excel. They are listed so the comparison is complete, not assessed.

## What changed since competitors.md (2026-11-30)

1. **haris-musa/excel-mcp-server is now the open-source tool to beat for agents.** It is no longer a thin openpyxl wrapper. It covers tables, pivots, slicers, sparklines, images, notes, defined names, print setup, protection, row/column insert with reference updates, goal seek and tracing, with a 479-function calculator that refuses what it cannot reproduce. Its weak point is still the engine: openpyxl loads the file into a model and writes it back. It claims a package layer keeps the rest; **our benchmark has not measured it yet. That is the next measurement to add (it is MIT, so it can be run).**
2. **formualizer** is a new Rust engine with Python and npm bindings, a CLI and an MCP server ("agent-spreadsheet"). It is positioned as "keep your editor, run `formualizer recalc` last", which competes with `xle recalc`/`xle calc`. It is not measured yet.
3. **HyperFormula changed licence** to proprietary (v4). It is no longer an open-source option.
4. Excel-COM servers (sbroenne, Antrakt92, shuncongci, …) give exact Excel results but need Windows, Excel and a desktop session. They are not a substitute in CI, on servers or for Linux agents.
5. Downloads now: exceljs ~30M/wk, openpyxl ~91M/wk, xlsxwriter ~46M/wk, python-calamine ~2.8M/wk. Anthropic's `xlsx` skill steers Claude to openpyxl + LibreOffice.
