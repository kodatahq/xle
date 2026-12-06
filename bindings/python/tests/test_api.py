import pathlib
import zipfile
import io

import xle

FIX = pathlib.Path(__file__).resolve().parents[3] / "tests" / "fixtures"


def test_roundtrip_preserves_parts():
    src = (FIX / "ExcelPivotTableSample.xlsx").read_bytes()
    wb = xle.open(src)
    name = wb.sheet_names[0]
    sh = wb[name]
    sh["B2"] = "edited"
    sh["C2"] = 3.5
    sh["D2"] = True
    sh["E2"] = xle.CellError("#N/A")
    sh.set_formula("F2", "=C2*2")
    out = wb.save()
    a, b = zipfile.ZipFile(io.BytesIO(src)), zipfile.ZipFile(io.BytesIO(out))
    assert set(a.namelist()) == set(b.namelist())
    changed = [n for n in a.namelist() if a.read(n) != b.read(n)]
    # Pivot caches reading the edited cells are flagged to refresh on open (refreshOnLoad).
    assert all(
        n.startswith("xl/worksheets/") or n == "xl/workbook.xml" or n.startswith("xl/pivotCache/pivotCacheDefinition")
        for n in changed
    ), changed
    wb2 = xle.open(out)
    s2 = wb2[name]
    assert s2["B2"] == "edited"
    assert s2["C2"] == 3.5
    assert s2["D2"] is True
    assert s2["E2"] == xle.CellError("#N/A")
    assert s2.formula("F2") == "C2*2"
    assert len(s2.cells()) > 10


def test_errors():
    wb = xle.open((FIX / "WithChartSheet.xlsx").read_bytes())
    try:
        wb["nope"]
        assert False
    except KeyError:
        pass


def test_agent_call_and_cli():
    import json

    data = (FIX / "WithChartSheet.xlsx").read_bytes()
    res, text, _ = xle.agent_call("summary", [data])
    assert json.loads(res)["totals"]["pivots"] == 5
    assert "7 sheets" in text
    res, text, new = xle.agent_call("set", [data], json.dumps({"edits": [{"cell": "Sheet1!C2", "value": 3}]}))
    assert json.loads(res)["cells_set"] == 1
    res, _, _ = xle.agent_call("diff", [data, new])
    assert json.loads(res)["lossless"] is True
    code, out, err = xle.cli_run(["--help"])
    assert code == 0 and "xle summary" in out
