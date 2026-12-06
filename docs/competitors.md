# Competitor check: lossless round-trip XLSX editing

_Checked 2026-11-30. Weekly downloads come from the npm, PyPI and crates.io APIs. "Round-trip" means: open an existing file, change a cell, save, and keep everything else._

_See also [landscape.md](landscape.md) (every open-source Excel tool, MCP server and agent skill, 2026-12-04) and [feature-matrix.md](feature-matrix.md) (what xle does per feature, tested)._

## Verdict

**Nothing we found does lossless round-trip editing with Node bindings and a permissive licence.** The build goes ahead.

The closest is **hucre** (MIT, pure TypeScript). Its `openXlsx`/`saveXlsx` path says it copies every part it does not regenerate. But it still regenerates the worksheet, style, shared-string and table XML from its own model. In a first test on 6 Apache POI test files (one cell edited), it **dropped comments, drawings, images or table parts in 3 of the 6 files** and rewrote 15 to 92 parts per file. hucre and modern-xlsx are in the benchmark (`bench/RESULTS.md`), so this claim is measured, not just read from docs.

Every other library either rebuilds the workbook from an in-memory model, which loses whatever the model does not cover, or only reads, or only writes.

## Summary table

| Library | Lang / bindings | Licence | Activity | Traction | Lossless round-trip edit? |
|---|---|---|---|---|---|
| **exceljs** | JS | MIT | Last release v4.4.0 on 2023-10-19, last push 2025-01, 835 open issues | ~27M dl/wk, 15.5k★ | **No.** Model rebuild. Known to drop charts, pivots, slicers, images in some cases, and unknown extensions |
| **SheetJS CE** (`xlsx`) | JS | Apache-2.0 (CE), Pro is paid | npm frozen at 0.18.5. CE 0.20.x is only on cdn.sheetjs.com | ~13.8M dl/wk (npm, stale) | **No.** The CE writer drops styles, charts, CF, DV and drawings. Pro keeps more but is closed and paid |
| **hucre** | TS | MIT | Active (push 2026-10) | ~126k dl/wk, 2.3k★ | **Partial.** Has an `openXlsx`/`saveXlsx` preservation path, but sheets, styles and tables are regenerated, and parts went missing in our test |
| **modern-xlsx** | Rust → WASM, JS/TS API | MIT | Very active (v1.3.0, 2026-11) | ~700 dl/wk, 9★ | **No.** Model rebuild. Its docs say a round trip rewrites slicers and timelines into a custom dialect, while "other chart XML is preserved verbatim". Needs Node ≥ 24 |
| **xlsx-populate** | JS | MIT | Dormant (last push 2024-03) | ~278k dl/wk, 1k★ | **Partial.** Keeps unknown parts and edits sheet XML through a DOM, but re-serializes every sheet and loses some things (e.g. shared formulas, styles on edit) |
| **excelize** (+ `excelize-wasm`, Python `excelize`) | Go, WASM/JS, Python | BSD-3-Clause | Very active | 21k★ (Go). wasm ~26k dl/wk. PyPI ~1.3k dl/wk | **Partial.** Keeps unknown parts, but unmarshals sheets, styles and workbook into Go structs and marshals them back, so unknown elements/attributes inside them can be lost. The best of the model-based tools |
| **umya-spreadsheet** | Rust | MIT | Active (4.0 beta) | ~600k recent crate dl, 497★ | **No.** Full model read/write, no Node/Python bindings |
| **calamine** (+ python-calamine) | Rust, Python | MIT | Very active | 8.5M recent crate dl. PyPI ~2.9M dl/wk | N/A: **read-only** |
| **rust_xlsxwriter** | Rust (+ wasm-xlsxwriter) | MIT/Apache-2.0 | Very active | 3.7M recent dl, 603★ | N/A: **write-only** (new files) |
| **edit-xlsx** | Rust | MIT | Dormant (crate 2024-11) | ~300 recent dl, 32★ | Partial, small, no bindings |
| **ooxmlsdk** | Rust | MIT/Apache-2.0 | Active | ~25k recent dl, 75★ | A low-level typed OOXML SDK, not an editing API. No Node/Python bindings |
| **openpyxl** | Python | MIT | Maintained, slow | ~86M dl/wk (PyPI) | **No.** The docs say shapes, images and charts are lost on load/save. VBA is kept only with `keep_vba=True` |
| Apache POI (XSSF) | Java | Apache-2.0 | Active | Huge (JVM) | Mostly yes: it keeps unknown parts and edits the XmlBeans DOM. But it is JVM-only and heavy, with no Node/Python story |

## Takeaways for positioning

1. **The gap is real in JS and Python**, the two biggest spreadsheet-automation ecosystems. The tools people use most (exceljs, SheetJS CE, openpyxl) are model-rebuild designs and lose features by construction.
2. **The pitch is "surgical edits"**: patch only the bytes of the cells you touched, and copy every other part *byte-for-byte, still compressed*. That is a different design from hucre, excelize and modern-xlsx, which rebuild sheets from a model. We should show this with numbers (parts changed, bytes changed) and not just say "lossless".
3. **Watch hucre.** It has a lot of momentum (2.3k★ in under a year) and already markets round-trip preservation. Its weak spots are the regenerated parts (sheets, styles, tables, comments). If our benchmark shows a clear gap, that is our comparison page.
4. **exceljs's real traction is ~27M downloads a week**, not 3M. The migration audience is bigger than the research report assumed.

## Sources

- npm registry metadata and `api.npmjs.org/downloads/point/last-week/<pkg>` (2026-11-23 → 2026-11-29)
- crates.io API (`/api/v1/crates/<name>`), PyPI stats (`pypistats.org`)
- GitHub API repo metadata (stars, last push, licence)
- modern-xlsx README and `docs/FEATURE-COMPARISON.md` (github.com/ABCrimson/modern-xlsx)
- hucre README, section "Round-trip Preservation" (github.com/productdevbook/hucre)
- First hucre test: `hucre@1.3.0`, `openXlsx` → edit A1 of sheet 1 → `saveXlsx`, on Apache POI `test-data/spreadsheet` files (ConditionalFormattingSamples.xlsx, DataTableCities.xlsx, 57181.xlsm, LIBRE_OFFICE-128382-0.xlsx, dataValidationTableRange.xlsx, ExcelPivotTableSample.xlsx)
