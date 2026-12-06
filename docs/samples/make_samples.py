"""Build the sample workbooks used by the guides in docs/.

The samples are written with openpyxl, a different library from xle, so the guides show
xle editing files it did not create (charts, tables, names, validation and conditional
formats made by someone else). Then `xle recalc` stores the formula results, as Excel
would when it saves.

    uv run --with openpyxl==3.1.5 python docs/samples/make_samples.py [path/to/xle]

The .xlsx files are committed; run this only to change a sample. Output is not
byte-for-byte reproducible (openpyxl stamps the creation time), which does not matter.
"""

import csv
import datetime as dt
import os
import random
import subprocess
import sys

from openpyxl import Workbook
from openpyxl.chart import BarChart, LineChart, Reference
from openpyxl.formatting.rule import CellIsRule
from openpyxl.styles import Alignment, Border, Font, PatternFill, Side
from openpyxl.workbook.defined_name import DefinedName
from openpyxl.worksheet.datavalidation import DataValidation
from openpyxl.worksheet.table import Table, TableStyleInfo

HERE = os.path.dirname(os.path.abspath(__file__))
XLE = sys.argv[1] if len(sys.argv) > 1 else "xle"

HEADER_FILL = PatternFill("solid", fgColor="1F4E78")
HEADER_FONT = Font(bold=True, color="FFFFFF")
INPUT_FONT = Font(color="0000FF")  # blue = typed input, the usual modelling convention
THIN = Side(style="thin", color="999999")
MONEY = '#,##0;[Red]-#,##0'
PCT = "0.0%"


def header(ws, row, labels, col=1):
    for i, label in enumerate(labels):
        c = ws.cell(row=row, column=col + i, value=label)
        c.font = HEADER_FONT
        c.fill = HEADER_FILL
        c.alignment = Alignment(horizontal="center")


def name(wb, label, ref):
    wb.defined_names[label] = DefinedName(label, attr_text=ref)


def monthly_report():
    """A monthly sales report: a data table, a summary and a chart. Jan to Sep are in."""
    wb = Workbook()
    summary = wb.active
    summary.title = "Summary"
    data = wb.create_sheet("Data")

    header(data, 1, ["Month", "Revenue", "Costs", "Profit", "Margin"])
    months = [dt.date(2026, m, 1) for m in range(1, 13)]
    revenue = [41200, 39800, 44100, 45900, 47300, 46100, 43800, 42500, 46900]
    costs = [33900, 33100, 35800, 36200, 37900, 37400, 36800, 35900, 37600]
    for i, month in enumerate(months):
        r = i + 2
        data.cell(row=r, column=1, value=month).number_format = "mmm yyyy"
        if i < len(revenue):
            data.cell(row=r, column=2, value=revenue[i])
            data.cell(row=r, column=3, value=costs[i])
        for col in (2, 3):
            data.cell(row=r, column=col).number_format = MONEY
            data.cell(row=r, column=col).font = INPUT_FONT
        data.cell(row=r, column=4, value=f'=IF(B{r}="","",B{r}-C{r})').number_format = MONEY
        data.cell(row=r, column=5, value=f'=IF(B{r}="","",D{r}/B{r})').number_format = PCT
    table = Table(displayName="Monthly", ref="A1:E13")
    table.tableStyleInfo = TableStyleInfo(name="TableStyleMedium2", showRowStripes=True)
    data.add_table(table)
    for col, width in zip("ABCDE", (12, 12, 12, 12, 10)):
        data.column_dimensions[col].width = width
    data.freeze_panes = "A2"
    # Revenue and costs can't be negative; a loss month shows in red.
    dv = DataValidation(type="decimal", operator="greaterThanOrEqual", formula1="0",
                        showErrorMessage=True, error="Enter an amount of 0 or more")
    data.add_data_validation(dv)
    dv.add("B2:C13")
    data.conditional_formatting.add(
        "D2:D13", CellIsRule(operator="lessThan", formula=["0"], font=Font(color="9C0006"),
                             fill=PatternFill("solid", bgColor="FFC7CE")))

    summary["A1"] = "Report month"
    summary["B1"] = "September 2026"
    summary["B1"].font = INPUT_FONT
    name(wb, "ReportMonth", "Summary!$B$1")
    rows = [
        ("Revenue, year to date", "=SUM(Monthly[Revenue])", MONEY),
        ("Costs, year to date", "=SUM(Monthly[Costs])", MONEY),
        ("Profit, year to date", "=B3-B4", MONEY),
        ("Margin", "=IF(B3=0,0,B5/B3)", PCT),
        ("Months reported", "=COUNT(Monthly[Revenue])", "0"),
        ("Average monthly revenue", "=IF(B7=0,0,B3/B7)", MONEY),
    ]
    for i, (label, formula, fmt) in enumerate(rows):
        summary.cell(row=i + 3, column=1, value=label)
        c = summary.cell(row=i + 3, column=2, value=formula)
        c.number_format = fmt
    summary["A3"].font = Font(bold=True)
    summary.column_dimensions["A"].width = 26
    summary.column_dimensions["B"].width = 16

    chart = LineChart()
    chart.title = "Revenue and costs, 2026"
    chart.y_axis.title = "EUR"
    chart.add_data(Reference(data, min_col=2, max_col=3, min_row=1, max_row=13), titles_from_data=True)
    chart.set_categories(Reference(data, min_col=1, min_row=2, max_row=13))
    chart.height, chart.width = 8, 16
    summary.add_chart(chart, "D2")
    wb.save(os.path.join(HERE, "monthly-report.xlsx"))


def invoice_template():
    """An invoice template with named fields and a table of lines."""
    wb = Workbook()
    ws = wb.active
    ws.title = "Invoice"
    ws["A1"] = "INVOICE"
    ws["A1"].font = Font(bold=True, size=18)
    for label, cell, ref, fmt in [
        ("Invoice no.", "E2", "InvoiceNo", None),
        ("Date", "E3", "InvoiceDate", "yyyy-mm-dd"),
        ("Due", "E4", None, "yyyy-mm-dd"),
    ]:
        ws[f"D{cell[1:]}"] = label
        if ref:
            name(wb, ref, f"Invoice!${cell[0]}${cell[1:]}")
        if fmt:
            ws[cell].number_format = fmt
    ws["E4"] = '=IF(E3="","",E3+30)'
    ws["A3"] = "Bill to"
    ws["A3"].font = Font(bold=True)
    name(wb, "CustomerName", "Invoice!$A$4")
    name(wb, "CustomerAddress", "Invoice!$A$5")

    header(ws, 8, ["Description", "Qty", "Unit price", "Amount"])
    for r in range(9, 14):
        ws.cell(row=r, column=2).number_format = "0"
        ws.cell(row=r, column=3).number_format = "#,##0.00"
        c = ws.cell(row=r, column=4, value=f'=IF(B{r}="","",B{r}*C{r})')
        c.number_format = "#,##0.00"
    table = Table(displayName="Lines", ref="A8:D13")
    table.tableStyleInfo = TableStyleInfo(name="TableStyleLight9", showRowStripes=True)
    ws.add_table(table)

    ws["C15"], ws["D15"] = "Subtotal", "=SUM(Lines[Amount])"
    ws["C16"], ws["D16"] = "Tax rate", 0.2
    name(wb, "TaxRate", "Invoice!$D$16")
    ws["C17"], ws["D17"] = "Tax", "=D15*TaxRate"
    ws["C18"], ws["D18"] = "Total due", "=D15+D17"
    for r in (15, 17, 18):
        ws[f"D{r}"].number_format = "#,##0.00"
    ws["D16"].number_format = "0%"
    ws["C18"].font = ws["D18"].font = Font(bold=True)
    ws["D18"].border = Border(top=THIN, bottom=Side(style="double"))
    ws.column_dimensions["A"].width = 34
    for col in "BCDE":
        ws.column_dimensions[col].width = 13
    ws.print_area = "A1:E18"
    wb.save(os.path.join(HERE, "invoice-template.xlsx"))


def budget_with_mistakes():
    """A department budget with three planted mistakes for the audit guide:
    - Engineering's total is a typed number among formulas (it no longer adds up),
    - the Q4 total stops one row short (it misses Support),
    - Legal has a headcount of 0, so its cost per head is #DIV/0!.
    """
    wb = Workbook()
    ws = wb.active
    ws.title = "Budget"
    header(ws, 1, ["Department", "Q1", "Q2", "Q3", "Q4", "Total", "Headcount", "Per head"])
    depts = [
        ("Sales", [52000, 54000, 55000, 58000], 12),
        ("Marketing", [31000, 29000, 33000, 36000], 6),
        ("Engineering", [88000, 90000, 91000, 93000], 18),
        ("IT", [12000, 12500, 12500, 13000], 3),
        ("Finance", [15000, 15000, 15500, 15500], 4),
        ("Legal", [9000, 9000, 9500, 9500], 0),
        ("Support", [21000, 21500, 22000, 23000], 7),
    ]
    for i, (dept, quarters, heads) in enumerate(depts):
        r = i + 2
        ws.cell(row=r, column=1, value=dept)
        for q, v in enumerate(quarters):
            c = ws.cell(row=r, column=2 + q, value=v)
            c.number_format = MONEY
            c.font = INPUT_FONT
        total = 352000 if dept == "Engineering" else f"=SUM(B{r}:E{r})"
        ws.cell(row=r, column=6, value=total).number_format = MONEY
        ws.cell(row=r, column=7, value=heads).font = INPUT_FONT
        ws.cell(row=r, column=8, value=f"=F{r}/G{r}").number_format = MONEY
    last = len(depts) + 1
    t = last + 1
    ws.cell(row=t, column=1, value="Total").font = Font(bold=True)
    for col in "BCDEF":
        end = last - 1 if col == "E" else last
        ws[f"{col}{t}"] = f"=SUM({col}2:{col}{end})"
        ws[f"{col}{t}"].number_format = MONEY
        ws[f"{col}{t}"].font = Font(bold=True)
    ws.column_dimensions["A"].width = 14
    for col in "BCDEFGH":
        ws.column_dimensions[col].width = 11
    wb.save(os.path.join(HERE, "budget-with-mistakes.xlsx"))


def price_list(version):
    """Two versions of a price list for the compare guide. v2 raises two prices, changes
    the discount, adds a product and changes the margin formula."""
    wb = Workbook()
    ws = wb.active
    ws.title = "Prices"
    header(ws, 1, ["SKU", "Product", "Cost", "Price", "Margin"])
    items = [
        ("A-100", "Desk lamp", 14.0, 29.0),
        ("A-110", "Monitor arm", 38.0, 79.0),
        ("A-120", "Laptop stand", 21.0, 45.0),
        ("A-130", "Cable tray", 6.5, 15.0),
        ("A-140", "Footrest", 17.0, 35.0),
    ]
    if version == 2:
        items[1] = ("A-110", "Monitor arm", 38.0, 84.0)
        items[3] = ("A-130", "Cable tray", 6.5, 16.0)
        items.append(("A-150", "Under-desk drawer", 24.0, 52.0))
    for i, (sku, product, cost, price) in enumerate(items):
        r = i + 2
        ws.cell(row=r, column=1, value=sku)
        ws.cell(row=r, column=2, value=product)
        ws.cell(row=r, column=3, value=cost).number_format = "#,##0.00"
        ws.cell(row=r, column=4, value=price).number_format = "#,##0.00"
        margin = f"=IF(D{r}=0,0,(D{r}-C{r})/D{r})" if version == 2 else f"=(D{r}-C{r})/D{r}"
        ws.cell(row=r, column=5, value=margin).number_format = PCT
    ws["G1"], ws["H1"] = "Trade discount", 0.1 if version == 1 else 0.12
    ws["H1"].number_format = "0%"
    name(wb, "Discount", "Prices!$H$1")
    ws.column_dimensions["B"].width = 20
    wb.save(os.path.join(HERE, f"price-list-v{version}.xlsx"))


def sales_csv():
    """Raw sales export for the CSV guide (semicolon-free, comma-separated, UTF-8)."""
    rng = random.Random(7)
    regions = ["North", "South", "East", "West"]
    products = [("Desk lamp", 29.0), ("Monitor arm", 79.0), ("Laptop stand", 45.0), ("Footrest", 35.0)]
    with open(os.path.join(HERE, "sales-2026-q3.csv"), "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["Date", "Order ID", "Region", "Product", "Units", "Amount"])
        day = dt.date(2026, 7, 1)
        for i in range(60):
            product, price = rng.choice(products)
            units = rng.randint(1, 12)
            w.writerow([(day + dt.timedelta(days=i * 3 // 2)).isoformat(), f"SO-{24100 + i}",
                        rng.choice(regions), product, units, f"{units * price:.2f}"])


def invoice_values():
    with open(os.path.join(HERE, "invoice-1042.json"), "w", encoding="utf-8") as f:
        f.write("""{
  "InvoiceNo": "INV-1042",
  "InvoiceDate": {"date": "2026-11-30"},
  "CustomerName": "Northwind Traders",
  "CustomerAddress": "12 Harbour Road, Bristol",
  "Lines[Description]": ["Desk lamp", "Monitor arm", "Installation (hours)"],
  "Lines[Qty]": [4, 2, 3],
  "Lines[Unit price]": [29, 79, 45]
}
""")


def logo():
    """A 160x48 PNG (two coloured bands), written with zlib only."""
    import struct
    import zlib

    w, h = 160, 48
    rows = b"".join(b"\x00" + (bytes([31, 78, 121]) if y < 32 else bytes([242, 169, 0])) * w for y in range(h))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")
    with open(os.path.join(HERE, "logo.png"), "wb") as f:
        f.write(png)


if __name__ == "__main__":
    logo()
    monthly_report()
    invoice_template()
    budget_with_mistakes()
    price_list(1)
    price_list(2)
    sales_csv()
    invoice_values()
    # Store formula results, as Excel does when it saves.
    for f in ["monthly-report.xlsx", "invoice-template.xlsx", "budget-with-mistakes.xlsx",
              "price-list-v1.xlsx", "price-list-v2.xlsx"]:
        subprocess.run([XLE, "recalc", os.path.join(HERE, f), "--in-place"], check=True,
                       stdout=subprocess.DEVNULL)
    print("samples written to", HERE)
