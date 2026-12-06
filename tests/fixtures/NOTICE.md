# Test fixtures

`57181.xlsm`, `ExcelPivotTableSample.xlsx` and `WithChartSheet.xlsx` come from the Apache POI test corpus
(https://github.com/apache/poi, `test-data/spreadsheet/`), licensed under the Apache License 2.0.

`legacy/SampleSS.xls` and `legacy/testVarious.xlsb` come from the same Apache POI test corpus
(commit `52401ba0d834014c098a60873f24022ee401df3f`), Apache License 2.0.
`legacy/made-by-xle.ods` and `legacy/made-by-xle.xls` were made for these tests: a workbook written
with `xle new`, converted by LibreOffice.

`orders-table.xlsx` was made for these tests: one sheet with an Excel table `Orders` (A1:G12: a header
row, 10 orders, a totals row with `=SUBTOTAL(109,Orders[Total])`).

`orders-demo.xlsx` was made with xle for these tests: `orders-table.xlsx` plus an `Incl. VAT` column
(`=G2*(1+VATRate)`), a `Settings` sheet holding the `VATRate` name, a `By product` sheet with SUMIFS
over the table and a bar chart, notes, a data bar, a highlight rule and two validations (one a list
from `'By product'!$A$2:$A$8`).
