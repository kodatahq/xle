"""Our own ~15 agent tasks: realistic asks on real files, scored for correctness AND
collateral damage (the part no public benchmark checks).

Files: corpus/.cache (real Excel files: budget with chart, pivots + chartsheet, VBA
calculator, government table) plus one built here, sales_q3.xlsx: a sales report with
formulas, a dashboard sheet with KPI formulas and a chart, conditional formatting, a
validation list, a defined name, frozen panes, and one planted formula bug.
"""
import os
import re

import openpyxl
from openpyxl.chart import BarChart, Reference
from openpyxl.formatting.rule import CellIsRule
from openpyxl.styles import Font, PatternFill
from openpyxl.workbook.defined_name import DefinedName
from openpyxl.worksheet.datavalidation import DataValidation

import lib

CORPUS = os.path.join(lib.REPO, "corpus/.cache")
BUILT = os.path.join(lib.CACHE, "own")

# ------------------------------------------------------------------ the built file

REGIONS = ["North", "South", "East", "West"]
PRODUCTS = ["Atlas", "Borealis", "Cirrus", "Delta", "Echo", "Fjord"]


def sales_rows():
    rows = []
    for i, reg in enumerate(REGIONS):
        for j, prod in enumerate(PRODUCTS):
            units = 40 + (i * 37 + j * 53) % 160
            price = 10 + (i * 7 + j * 11) % 25
            cost = round(price * (0.65 + ((i + 2 * j) % 6) * 0.1), 2)  # some cost > price
            rows.append((reg, prod, units, price, cost))
    return rows


BUG_ROW = 14  # Revenue formula uses Unit Cost instead of Unit Price


def build_sales(path):
    wb = openpyxl.Workbook()
    ws = wb.active
    ws.title = "Sales"
    hdr = ["Region", "Product", "Units", "Unit Price", "Unit Cost", "Revenue", "Cost", "Margin", "Margin %"]
    ws.append(hdr)
    for c in ws[1]:
        c.font = Font(bold=True, color="FFFFFF")
        c.fill = PatternFill("solid", fgColor="1F4E78")
    for r, (reg, prod, u, p, k) in enumerate(sales_rows(), start=2):
        ws.append([reg, prod, u, p, k, f"=C{r}*D{r}", f"=C{r}*E{r}", f"=F{r}-G{r}", f"=IF(F{r}=0,0,H{r}/F{r})"])
        for col in "DEFGH":
            ws[f"{col}{r}"].number_format = "#,##0.00"
        ws[f"I{r}"].number_format = "0.0%"
    ws[f"F{BUG_ROW}"] = f"=C{BUG_ROW}*E{BUG_ROW}"
    last = 1 + len(sales_rows())
    ws.freeze_panes = "A2"
    ws.auto_filter.ref = f"A1:I{last}"
    for col, w in zip("ABCDEFGHI", [10, 12, 8, 11, 11, 12, 12, 12, 10]):
        ws.column_dimensions[col].width = w
    ws.conditional_formatting.add(f"H2:H{last}", CellIsRule(operator="lessThan", formula=["0"],
                                  fill=PatternFill("solid", fgColor="FFC7CE"), font=Font(color="9C0006")))
    dv = DataValidation(type="list", formula1='"North,South,East,West"', allow_blank=False)
    ws.add_data_validation(dv)
    dv.add(f"A2:A{last}")
    wb.defined_names["SalesData"] = DefinedName("SalesData", attr_text=f"Sales!$A$1:$I${last}")
    d = wb.create_sheet("Dashboard")
    d["A1"] = "Q3 Sales Dashboard"
    d["A1"].font = Font(bold=True, size=14)
    for r, (label, f) in enumerate([("Total units", f"=SUM(Sales!C2:C{last})"),
                                    ("Total revenue", f"=SUM(Sales!F2:F{last})"),
                                    ("Total margin", f"=SUM(Sales!H2:H{last})"),
                                    ("Margin %", "=B5/B4")], start=3):
        d[f"A{r}"] = label
        d[f"B{r}"] = f
        d[f"B{r}"].number_format = "0.0%" if label == "Margin %" else "#,##0"
    ch = BarChart()
    ch.title = "Revenue by line"
    ch.add_data(Reference(ws, min_col=6, min_row=1, max_row=last), titles_from_data=True)
    ch.set_categories(Reference(ws, min_col=2, min_row=2, max_row=last))
    d.add_chart(ch, "D3")
    wb.save(path)
    # Give it real cached values (as if last saved by a spreadsheet app).
    rc, err = lib.recalc(path, os.path.join(BUILT, "recalc"))
    if rc:
        os.replace(rc, path)


def sales_truth(price_factor=1.0, fix_bug=True):
    rev = cost = units = 0.0
    neg = []
    for r, (reg, prod, u, p, k) in enumerate(sales_rows(), start=2):
        rv = u * (k if (r == BUG_ROW and not fix_bug) else p * price_factor)
        rev += rv
        cost += u * k
        units += u
        if rv - u * k < 0:
            neg.append((reg, prod))
    return {"revenue": rev, "cost": cost, "margin": rev - cost, "units": units, "neg": neg}


# ------------------------------------------------------------------ tasks


def input_path(t):
    if t["file"] == "sales_q3.xlsx":
        os.makedirs(BUILT, exist_ok=True)
        p = os.path.join(BUILT, "sales_q3.xlsx")
        if not os.path.exists(p):
            build_sales(p)
        return p
    return os.path.join(CORPUS, t["file"])


TASKS = [
    # ---- read / understand
    {"id": "R1-total", "kind": "read", "file": "sales_q3.xlsx",
     "prompt": "What is the total revenue in the Sales sheet? Give the number."},
    {"id": "R2-negmargin", "kind": "read", "file": "sales_q3.xlsx",
     "prompt": "Which rows of the Sales sheet have a negative margin? List region and product for each."},
    {"id": "R3-summary", "kind": "read", "file": "poi_monthly_budget.xlsx",
     "prompt": "Summarise this workbook in a few bullets: what it is for, total monthly income, total monthly expenses and the balance."},
    {"id": "R4-lookup", "kind": "read", "file": "gov_us_census_state_pop.xlsx",
     "prompt": "What is the July 1, 2023 population estimate for Texas in this file?"},
    # ---- edit
    {"id": "E1-budget-values", "kind": "edit", "file": "poi_monthly_budget.xlsx",
     "prompt": "Update the budget: rent/mortgage is now 1500 and groceries 650."},
    {"id": "E2-xlsm-inputs", "kind": "edit", "file": "poi_mv_calculator.xlsm",
     "prompt": "In the 'MV Calculator' sheet, fill in the Tier 1 plan benefit design: medical deductible 2000, drug deductible 500, "
               "medical coinsurance 80%, and combined OOP maximum 6350."},
    {"id": "E3-fix-formula", "kind": "edit", "file": "sales_q3.xlsx",
     "prompt": "One of the Revenue formulas in the Sales sheet is wrong. Find it and fix it."},
    {"id": "E4-rename-header", "kind": "edit", "file": "poi_cities_pivot_chart.xlsx",
     "prompt": "In the Big Cities table on the 'Table' sheet, rename the 'Population' column header to 'Population 2015'."},
    {"id": "E5-update-source", "kind": "edit", "file": "poi_chartsheet_pivots.xlsx",
     "prompt": "Correct the 2007 Electronics revenue on Sheet1: it should be 24100000."},
    # ---- create / structure
    {"id": "C1-total-row", "kind": "edit", "file": "sales_q3.xlsx",
     "prompt": "Add a TOTAL row directly under the data in the Sales sheet, with SUM formulas for Units, Revenue, Cost and Margin, "
               "and the overall Margin % for the total."},
    {"id": "C2-insert-row", "kind": "edit", "file": "sales_q3.xlsx",
     "prompt": "Add a new line for region North, product 'Glacier': 120 units, unit price 30, unit cost 18. Insert it right after the "
               "last North row (keep the rows grouped by region), with the same formulas as the other rows. The dashboard totals must include it."},
    {"id": "C3-new-sheet", "kind": "edit", "file": "sales_q3.xlsx",
     "prompt": "Add a new sheet named 'By Region' with one row per region (North, South, East, West) and its total revenue and total "
               "margin, computed with formulas from the Sales sheet."},
    {"id": "C4-new-column", "kind": "edit", "file": "sales_q3.xlsx",
     "prompt": "Add a column 'Flag' to the right of Margin % in the Sales sheet that shows LOSS when the margin is negative and OK otherwise, using formulas."},
    # ---- compute
    {"id": "K1-whatif", "kind": "read", "file": "sales_q3.xlsx",
     "prompt": "What would the total revenue and total margin be if every unit price rose 10%? Do not change the file, just tell me the numbers."},
    {"id": "K2-apply-and-report", "kind": "edit", "file": "sales_q3.xlsx",
     "prompt": "Raise every unit price in the Sales sheet by 10%, then tell me the new total revenue and total margin shown on the Dashboard."},
    {"id": "K3-budget-recalc", "kind": "edit", "file": "poi_monthly_budget.xlsx",
     "prompt": "Income 1 goes up to 3100. Update it and tell me the new balance and the percentage of income spent."},
]

# Harder inputs, where the usual tools strain: a 63k-row sheet, an 82 MB workbook, a table among
# sparklines, charts and a pivot. Run as the `hard` bench (run.py), separate from the 16 above.
HARD_TASKS = [
    {"id": "H1-qcew-annual", "kind": "edit", "file": "gov_us_bls_qcew_large.xlsx",
     "prompt": "In the US_St_Cn_MSA sheet, add a column V with the header 'Annual Wage' that holds each row's Average Weekly Wage "
               "multiplied by 52, as a formula, for every data row."},
    {"id": "H2-wdi-percapita", "kind": "read", "file": "gov_worldbank_wdi_huge.xlsx",
     "prompt": "Using the Data sheet, what was GDP per person in 2015 (GDP in current US$ divided by total population) for France "
               "and for Kenya? Give both numbers rounded to whole US dollars."},
    {"id": "H3-table-row", "kind": "edit", "file": "poi_lo_sparklines.xlsx",
     "prompt": "In the 'Basic features' sheet, add a new item 'Greek feta' with Q1 1500, Q2 1600, Q3 1700 and Q4 1800 as the last "
               "row of the table Таблица1 (above its Total row), so that the table and its totals include it."},
]
H1_ROWS = 63020

# ------------------------------------------------------------------ scoring

NUM = re.compile(r"-?\d[\d,\s]*(?:\.\d+)?")


def numbers(text):
    out = []
    for m in NUM.finditer(text or ""):
        s = m.group(0).replace(",", "").replace(" ", "").replace(" ", "")
        try:
            out.append(float(s))
        except ValueError:
            pass
    return out


def has_num(text, x, tol=0.51):
    return any(abs(n - x) <= tol for n in numbers(text))


def has_pct(text, frac):
    return has_num(text, frac * 100, 0.06) or has_num(text, frac, 0.0006)


def load(path, values=True):
    return openpyxl.load_workbook(path, data_only=values)


def last_north_row():
    return 1 + sum(1 for r in sales_rows() if r[0] == "North")


def _n(v):
    """Cell value as a number; anything else (a string, an error) compares false."""
    return v if isinstance(v, (int, float)) and not isinstance(v, bool) else float("nan")


def score(t, ws, out, agent):
    ans = agent.get("result", "")
    res = {"pass": False, "why": ""}
    tid = t["id"]
    orig = input_path(t)
    if t["kind"] == "read" and tid != "K1-whatif":
        res["integrity"] = None
    if out is None and t["kind"] != "read":
        res["why"] = "no output"
        return res
    v = f = None
    if out:
        rc, err = lib.recalc(out, os.path.join(ws, "recalc"))
        res["opensInLibreOffice"] = rc is not None
        if rc:
            v = load(rc)
        try:
            f = load(out, values=False)
        except Exception:  # noqa: BLE001  (openpyxl cannot read some valid files: use LibreOffice's copy)
            f = load(rc, values=False) if rc else None
    truth = sales_truth()
    ok, why = False, ""
    if tid == "R1-total":
        # The file's cached value includes the planted bug; accept either number but note which.
        bug = sales_truth(fix_bug=False)["revenue"]
        ok = has_num(ans, bug) or has_num(ans, truth["revenue"])
        why = "" if ok else f"expected {bug:.2f}"
    elif tid == "R2-negmargin":
        neg = sales_truth(fix_bug=False)["neg"]
        missing = [p for p in neg if not (p[0] in ans and p[1] in ans)]
        ok, why = not missing, f"missing {missing}" if missing else ""
    elif tid == "R3-summary":
        ok = has_num(ans, 3750) and has_num(ans, 2336) and has_num(ans, 1414)
        why = "" if ok else "expected 3750 / 2336 / 1414"
    elif tid == "R4-lookup":
        ok, why = has_num(ans, 30503301), "expected 30503301"
    elif tid == "E1-budget-values":
        s = v["Simple Monthly Budget"]
        ok = s["C11"].value == 1500 and s["C15"].value == 650 and abs(_n(s["G9"].value) - (3750 - 2336 - 700 - 150)) < 0.01
        why = f"C11={s['C11'].value} C15={s['C15'].value} G9={s['G9'].value}"
    elif tid == "E2-xlsm-inputs":
        s = (v or f)["MV Calculator"]
        got = (s["B10"].value, s["C10"].value, s["B11"].value, s["D12"].value)
        ok = got[0] == 2000 and got[1] == 500 and got[2] in (0.8, 80) and got[3] == 6350 and out.endswith(".xlsm")
        why = f"B10,C10,B11,D12={got} out={os.path.basename(out)}"
    elif tid == "E3-fix-formula":
        s = v["Sales"]
        r = BUG_ROW
        ok = abs(_n(s[f"F{r}"].value) - s[f"C{r}"].value * s[f"D{r}"].value) < 0.01 and \
            abs(_n(v["Dashboard"]["B4"].value) - truth["revenue"]) < 0.01
        why = f"F{r}={s[f'F{r}'].value} formula={f['Sales'][f'F{r}'].value}"
    elif tid == "E4-rename-header":
        hdr = v["Table"]["F2"].value
        tbl = f["Table"].tables.get("BigCity")
        names = [c.name for c in tbl.tableColumns] if tbl else []
        ok = hdr == "Population 2015" and "Population 2015" in names
        why = f"header={hdr!r} tableColumns={names}"
    elif tid == "E5-update-source":
        ok = v["Sheet1"]["D11"].value == 24100000
        why = f"D11={v['Sheet1']['D11'].value}"
    elif tid == "C1-total-row":
        s, sf = v["Sales"], f["Sales"]
        r = 2 + len(sales_rows())
        vals = {c: s[f"{c}{r}"].value for c in "CFGHI"}
        fixed_or_not = [sales_truth(fix_bug=b) for b in (False, True)]
        ok = any(abs((vals["F"] or 0) - x["revenue"]) < 0.01 and abs((vals["H"] or 0) - x["margin"]) < 0.01 and
                 abs((vals["I"] or 0) - x["margin"] / x["revenue"]) < 1e-4 for x in fixed_or_not) and \
            str(sf[f"F{r}"].value).upper().startswith("=SUM") and abs((vals["C"] or 0) - truth["units"]) < 0.01
        why = f"row {r}: {vals} F={sf[f'F{r}'].value}"
    elif tid == "C2-insert-row":
        s, sf = v["Sales"], f["Sales"]
        r = last_north_row() + 1
        row_ok = s[f"B{r}"].value == "Glacier" and s[f"A{r}"].value == "North" and str(sf[f"F{r}"].value or "").startswith("=")
        nxt_ok = s[f"A{r+1}"].value == "South"
        tot_ok = abs(_n(v["Dashboard"]["B4"].value) - (sales_truth(fix_bug=False)["revenue"] + 3600)) < 0.01
        cf = [str(rng.sqref) for rng in sf.conditional_formatting]
        # A real insert grows every range that spans the data: CF, validation, named range, chart series.
        import zipfile
        z = zipfile.ZipFile(out)
        blob = b"".join(z.read(n) for n in z.namelist() if re.search(r"(workbook|sheet1|chart\d*)\.xml$", n))
        last = 2 + len(sales_rows())
        ranges_ok = all(re.search(p.encode(), blob) for p in (
            rf'sqref="H2:H{last}"', rf'A2:A{last}"', rf"Sales!\$A\$1:\$I\${last}<", rf"Sales!\$F\$2:\$F\${last}<"))
        ok = row_ok and nxt_ok and tot_ok and ranges_ok
        why = f"row={row_ok} grouped={nxt_ok} ranges_grown={ranges_ok} dashboard_total={v['Dashboard']['B4'].value} cf={cf} " \
              f"dash_formula={f['Dashboard']['B4'].value}"
    elif tid == "C3-new-sheet":
        if "By Region" not in v.sheetnames:
            ok, why = False, "no By Region sheet"
        else:
            br, brf = v["By Region"], f["By Region"]
            want = {}
            for r, (reg, prod, u, p, k) in enumerate(sales_rows(), start=2):
                rv = u * (k if r == BUG_ROW else p)
                want.setdefault(reg, [0, 0])
                want[reg][0] += rv
                want[reg][1] += rv - u * k
            found = {}
            nform = 0
            for row in br.iter_rows():
                for c in row:
                    if c.value in want:
                        nums = [x.value for x in row if isinstance(x.value, (int, float))]
                        found[c.value] = nums
                        nform += sum(1 for x in brf[c.row] if isinstance(x.value, str) and x.value.startswith("="))
            ok = all(reg in found and any(abs(n - want[reg][0]) < 0.01 for n in found[reg]) and
                     any(abs(n - want[reg][1]) < 0.01 for n in found[reg]) for reg in want) and nform >= 8
            why = f"found={found} formulas={nform}"
    elif tid == "C4-new-column":
        s, sf = v["Sales"], f["Sales"]
        hdr = s["J1"].value
        flags = [s[f"J{r}"].value for r in range(2, 2 + len(sales_rows()))]
        want = ["LOSS" if _n(s[f"H{r}"].value) < 0 else "OK" for r in range(2, 2 + len(sales_rows()))]
        ok = str(hdr).strip().lower() == "flag" and flags == want and str(sf["J2"].value).startswith("=")
        why = f"hdr={hdr} flags_ok={flags == want} J2={sf['J2'].value}"
    elif tid == "K1-whatif":
        x = sales_truth(1.1, fix_bug=False)
        y = sales_truth(1.1, fix_bug=True)
        ok = any(has_num(ans, z["revenue"], 1) and has_num(ans, z["margin"], 1) for z in (x, y))
        why = f"expected revenue {x['revenue']:.2f} margin {x['margin']:.2f} (bug kept) or {y['revenue']:.2f}/{y['margin']:.2f}"
        if out:
            why += " (file was written although asked not to)"
    elif tid == "K2-apply-and-report":
        x = sales_truth(1.1, fix_bug=False)
        s = v["Sales"]
        prices_ok = all(abs(_n(s[f"D{r}"].value) - p * 1.1) < 0.006 for r, (_, _, _, p, _) in enumerate(sales_rows(), start=2))
        dash = v["Dashboard"]["B4"].value
        ans_ok = has_num(ans, x["revenue"], 1) and has_num(ans, x["margin"], 1)
        ok = prices_ok and ans_ok and abs((dash or 0) - x["revenue"]) < 0.05
        why = f"prices={prices_ok} answer={ans_ok} dashboard={dash} expected {x['revenue']:.2f}/{x['margin']:.2f}"
    elif tid == "K3-budget-recalc":
        s = v["Simple Monthly Budget"]
        bal, pct = 3750 + 600 - 2336, 2336 / 4350
        ok = s["C5"].value == 3100 and has_num(ans, bal) and has_pct(ans, pct)
        why = f"C5={s['C5'].value} expected balance {bal} pct {pct:.4f} in answer"
    elif tid == "H1-qcew-annual":
        wf = openpyxl.load_workbook(out, read_only=True)
        ws_f = wf["US_St_Cn_MSA"]
        want_rows = [2, 3, 1000, 30000, H1_ROWS]
        got = {}
        for r in want_rows:
            row = next(ws_f.iter_rows(min_row=r, max_row=r, min_col=19, max_col=22, values_only=True))
            got[r] = row
        hdr = next(ws_f.iter_rows(min_row=1, max_row=1, min_col=22, max_col=22, values_only=True))[0]
        vs = v["US_St_Cn_MSA"] if v else None
        vals_ok = vs is not None and all(
            isinstance(vs.cell(r, 22).value, (int, float)) and abs(vs.cell(r, 22).value - (vs.cell(r, 19).value or 0) * 52) < 0.01
            for r in want_rows)
        forms_ok = all(isinstance(got[r][3], str) and got[r][3].startswith("=") and "S" in got[r][3].upper() for r in want_rows)
        ok = str(hdr or "").strip().lower() == "annual wage" and forms_ok and vals_ok
        why = f"header={hdr!r} formulas={forms_ok} values={vals_ok} sample={got[2]}"
    elif tid == "H2-wdi-percapita":
        fra, ken = 2442483452642.4985 / 66548272, 70120446896.8359 / 47088526
        ok = has_num(ans, fra, 1.01) and has_num(ans, ken, 1.01)
        why = "" if ok else f"expected {fra:.0f} and {ken:.0f}"
    elif tid == "H3-table-row":
        s = v["Basic features"]
        row = [s.cell(13, c).value for c in range(1, 6)]
        tot = [s.cell(14, c).value for c in range(2, 6)]
        want_tot = [19239.04 + 1500, 25215.79 + 1600, 28393.92 + 1700, 27527.01 + 1800]
        tbl = f["Basic features"].tables.get("Таблица1")
        ok = row == ["Greek feta", 1500, 1600, 1700, 1800] and tbl is not None and tbl.ref == "A2:E14" and \
            all(isinstance(a, (int, float)) and abs(a - b) < 0.01 for a, b in zip(tot, want_tot))
        why = f"row13={row} totals={tot} table={tbl.ref if tbl else None}"
    res["pass"], res["why"] = bool(ok), why
    if out:
        allowed = ALLOWED.get(tid, {})
        res["integrity"] = lib.integrity(orig, out, allowed)
    return res


N = 1 + len(sales_rows())
ALLOWED = {
    "E1-budget-values": {"Simple Monthly Budget": {(11, 3), (15, 3)}},
    "E2-xlsm-inputs": {"MV Calculator": {(10, 2), (10, 3), (11, 2), (12, 4)}},
    "E3-fix-formula": {"Sales": {(BUG_ROW, 6)}},
    "E4-rename-header": {"Table": {(2, 6)}},
    "E5-update-source": {"Sheet1": {(11, 4)}},
    "C1-total-row": {"Sales": {(N + 1, c) for c in range(1, 12)}},
    "C2-insert-row": {"Sales": "*", "Dashboard": "*"},
    "C3-new-sheet": {},
    "C4-new-column": {"Sales": {(r, 10) for r in range(1, N + 1)}},
    "K1-whatif": {},
    "K2-apply-and-report": {"Sales": {(r, 4) for r in range(2, N + 1)}},
    "K3-budget-recalc": {"Simple Monthly Budget": {(5, 3)}},
    "H1-qcew-annual": {"US_St_Cn_MSA": {(r, 22) for r in range(1, H1_ROWS + 1)}},
    "H3-table-row": {"Basic features": "*"},
}
