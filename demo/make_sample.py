"""Build the demo's own sample workbook: styled table, formulas, a bar chart,
a line chart, comments, conditional formatting, data validation, a merged title.

Usage: uv run --with openpyxl==3.1.5 python -I make_sample.py <out.xlsx>
"""

import sys

from openpyxl import Workbook
from openpyxl.chart import BarChart, LineChart, Reference
from openpyxl.comments import Comment
from openpyxl.formatting.rule import CellIsRule, ColorScaleRule
from openpyxl.styles import Alignment, Border, Font, PatternFill, Side
from openpyxl.worksheet.datavalidation import DataValidation

wb = Workbook()
ws = wb.active
ws.title = "Sales"

thin = Side(style="thin", color="999999")
head_fill = PatternFill("solid", fgColor="1F4E78")
ws["A1"] = "Quarterly sales (demo)"
ws["A1"].font = Font(size=16, bold=True, color="1F4E78")
ws.merge_cells("A1:E1")

headers = ["Region", "Q1", "Q2", "Q3", "Q4", "Total"]
for i, h in enumerate(headers, start=1):
    c = ws.cell(row=3, column=i, value=h)
    c.font = Font(bold=True, color="FFFFFF")
    c.fill = head_fill
    c.alignment = Alignment(horizontal="center")
    c.border = Border(top=thin, bottom=thin, left=thin, right=thin)

rows = [
    ("North", 1200, 1350, 1100, 1600),
    ("South", 900, 950, 1300, 1250),
    ("East", 1500, 1400, 1450, 1700),
    ("West", 700, 820, 910, 1000),
]
for r, row in enumerate(rows, start=4):
    for c, v in enumerate(row, start=1):
        cell = ws.cell(row=r, column=c, value=v)
        cell.border = Border(top=thin, bottom=thin, left=thin, right=thin)
        if c > 1:
            cell.number_format = "#,##0 €"
        if r % 2 == 0:
            cell.fill = PatternFill("solid", fgColor="DDEBF7")
    t = ws.cell(row=r, column=6, value=f"=SUM(B{r}:E{r})")
    t.number_format = "#,##0 €"
    t.font = Font(bold=True)
    t.border = Border(top=thin, bottom=thin, left=thin, right=thin)

ws["A8"] = "Total"
ws["A8"].font = Font(bold=True)
for c in "BCDEF":
    ws[f"{c}8"] = f"=SUM({c}4:{c}7)"
    ws[f"{c}8"].number_format = "#,##0 €"
    ws[f"{c}8"].font = Font(bold=True)
    ws[f"{c}8"].fill = PatternFill("solid", fgColor="FFF2CC")

ws["A10"] = "Status"
ws["B10"] = "Approved"
ws["B10"].comment = Comment("Pick a status from the list.", "Demo")
ws["F3"].comment = Comment("Total = Q1 + Q2 + Q3 + Q4", "Demo")
dv = DataValidation(type="list", formula1='"Draft,Approved,Rejected"', allow_blank=True)
ws.add_data_validation(dv)
dv.add("B10")

ws.conditional_formatting.add("B4:E7", ColorScaleRule(start_type="min", start_color="F8696B", end_type="max", end_color="63BE7B"))
ws.conditional_formatting.add("F4:F7", CellIsRule(operator="greaterThan", formula=["5000"], fill=PatternFill("solid", fgColor="C6EFCE")))

ws.column_dimensions["A"].width = 14
for c in "BCDEF":
    ws.column_dimensions[c].width = 12
ws.freeze_panes = "B4"

bar = BarChart()
bar.title = "Sales by region"
bar.add_data(Reference(ws, min_col=2, max_col=5, min_row=3, max_row=7), titles_from_data=True)
bar.set_categories(Reference(ws, min_col=1, min_row=4, max_row=7))
ws.add_chart(bar, "H3")

line = LineChart()
line.title = "Trend"
line.add_data(Reference(ws, min_col=1, max_col=5, min_row=4, max_row=7), titles_from_data=True, from_rows=True)
line.set_categories(Reference(ws, min_col=2, max_col=5, min_row=3))
ws.add_chart(line, "H20")

notes = wb.create_sheet("Notes")
notes["A1"] = "This workbook was generated for the xle demo."
notes["A1"].font = Font(italic=True)

wb.save(sys.argv[1])
