//! Structural safety: table headers, pivot refresh, fill-down, sheets, row/column
//! insertion and deletion, recalculation. Fixture tests always run; corpus tests
//! run when `corpus/.cache` is present (corpus/fetch.sh).

use serde_json::{json, Value};
use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use xle_agent::edit::EditSpec;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(root().join("tests/fixtures").join(name)).unwrap()
}
fn corpus(name: &str) -> Option<Vec<u8>> {
    std::fs::read(root().join("corpus/.cache").join(name)).ok()
}
fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}
fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut f = z.by_name(name).unwrap();
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    s
}
fn rewrite_part(bytes: &[u8], name: &str, f: impl Fn(&str) -> String) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut w = zip::ZipWriter::new(Cursor::new(vec![]));
    for i in 0..z.len() {
        let mut e = z.by_index(i).unwrap();
        let n = e.name().unwrap().to_string();
        let mut data = vec![];
        e.read_to_end(&mut data).unwrap();
        if n == name {
            data = f(&String::from_utf8(data).unwrap()).into_bytes();
        }
        w.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(&data).unwrap();
    }
    w.finish().unwrap().into_inner()
}
fn cell(bytes: &[u8], sheet: &str, a1: &str) -> xle_core::Cell {
    xle_core::Workbook::open(bytes.to_vec()).unwrap().get_cell(sheet, a1).unwrap()
}

// ---------------------------------------------------------------- table headers

#[test]
fn table_header_write_renames_the_column() {
    let b = fixture("ExcelPivotTableSample.xlsx");
    let (out, rep) = xle_agent::apply(&b, &[edit("Tabelle1!F1", json!("Amount"))], true).unwrap();
    assert!(part(&out, "xl/tables/table1.xml").contains(r#"name="Amount""#));
    let notes = rep["notes"].to_string();
    assert!(notes.contains("renamed to \\\"Amount\\\""), "{notes}");
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(d["other_changes"].to_string().contains("column names updated to match"), "{d}");
    // Pivot cache 2 reads the table: its field follows the rename.
    assert!(part(&out, "xl/pivotCache/pivotCacheDefinition2.xml").contains(r#"cacheField name="Amount""#));
}

#[test]
fn table_header_refuses_non_text_and_duplicates() {
    let b = fixture("ExcelPivotTableSample.xlsx");
    for v in [json!(42), json!(null), json!("=1+1"), json!("Field1")] {
        let e = xle_agent::apply(&b, &[edit("Tabelle1!F1", v.clone())], true).unwrap_err();
        assert!(e.0.contains("header of column \"Field2\" in table Tabelle1"), "{v}: {e}");
    }
    // The same text is a no-op, and data cells below the header are free to edit.
    let (out, rep) =
        xle_agent::apply(&b, &[edit("Tabelle1!F1", json!("Field2")), edit("Tabelle1!F2", json!(7))], true).unwrap();
    assert!(!rep["notes"].to_string().contains("renamed"), "{rep}");
    assert_eq!(part(&out, "xl/tables/table1.xml"), part(&b, "xl/tables/table1.xml"));
}

#[test]
fn corpus_table_rename_updates_structured_refs_and_pivot_field() {
    let Some(b) = corpus("poi_cities_pivot_chart.xlsx") else { return };
    let (out, _) = xle_agent::apply(&b, &[edit("Table!F2", json!("Population 2015"))], true).unwrap();
    assert_eq!(cell(&out, "Table", "F15").formula.unwrap(), "SUBTOTAL(109,BigCity[Population 2015])");
    assert_eq!(cell(&out, "Formula", "D5").formula.unwrap(), "BigCity[[#Totals],[Population 2015]]");
    // The SmallCity table has its own Population column: untouched.
    assert!(part(&out, "xl/tables/table2.xml").contains(r#"name="Population""#));
    let pc = part(&out, "xl/pivotCache/pivotCacheDefinition1.xml");
    assert!(pc.contains(r#"cacheField name="Population 2015""#) && pc.contains(r#"refreshOnLoad="1""#));
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
}

// ---------------------------------------------------------------- pivots

#[test]
fn editing_pivot_source_sets_refresh_on_load_and_diff_reports_stale() {
    let b = fixture("ExcelPivotTableSample.xlsx");
    let (out, rep) = xle_agent::apply(&b, &[edit("Tabelle1!B2", json!(99))], true).unwrap();
    // Cache 1 reads Tabelle1!A1:C4; cache 2 reads the table at E1:G4.
    assert!(part(&out, "xl/pivotCache/pivotCacheDefinition1.xml").contains(r#"refreshOnLoad="1""#));
    assert!(!part(&out, "xl/pivotCache/pivotCacheDefinition2.xml").contains("refreshOnLoad"));
    assert!(rep["notes"].to_string().contains("refreshOnLoad"));
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(d.get("stale_pivots").is_none());
    // A tool that changes the source but not the flag leaves stale pivots: diff says so.
    let mut stale = out.clone();
    stale = rewrite_part(&stale, "xl/pivotCache/pivotCacheDefinition1.xml", |x| x.replace(r#" refreshOnLoad="1""#, ""));
    let d = xle_agent::diff(&b, &stale, 10).unwrap();
    assert_eq!(d["stale_pivots"].as_array().unwrap().len(), 1, "{d}");
    assert!(d["verdict"].as_str().unwrap().contains("STALE"));
    // Cells outside the source do not flag anything.
    let (out, _) = xle_agent::apply(&b, &[edit("Tabelle1!A9", json!(1))], true).unwrap();
    assert!(!part(&out, "xl/pivotCache/pivotCacheDefinition1.xml").contains("refreshOnLoad"));
}

// ---------------------------------------------------------------- fill down / right

#[test]
fn formula_on_a_range_fills_relative_refs() {
    let b = fixture("WithChartSheet.xlsx");
    let (out, rep) = xle_agent::apply(&b, &[edit("Sheet1!G2:H4", json!("=C2*$D$2+SUM(C$2:C2)"))], true).unwrap();
    assert_eq!(rep["cells_set"], 6);
    assert_eq!(cell(&out, "Sheet1", "G2").formula.unwrap(), "C2*$D$2+SUM(C$2:C2)");
    assert_eq!(cell(&out, "Sheet1", "H4").formula.unwrap(), "D4*$D$2+SUM(D$2:D4)");
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    // References pushed off the sheet are refused rather than written as #REF!.
    let e = xle_agent::apply(&b, &[edit("Sheet1!G1:G3", json!("=C1048576"))], true).unwrap_err();
    assert!(e.0.contains("off the sheet"), "{e}");
}

#[test]
fn fill_down_and_right_copy_the_source_row() {
    let b = fixture("WithChartSheet.xlsx");
    let (out, _) =
        xle_agent::apply(&b, &[edit("Sheet1!G2", json!("=C2+D2")), edit("Sheet1!H2", json!("k"))], true).unwrap();
    let (out2, rep) = xle_agent::fill(&out, "Sheet1!G2:H5", None, None, false, true, true).unwrap();
    assert_eq!(rep["cells_set"], 6);
    assert_eq!(cell(&out2, "Sheet1", "G5").formula.unwrap(), "C5+D5");
    assert_eq!(cell(&out2, "Sheet1", "H5").value, xle_core::CellValue::String("k".into()));
    let (out3, _) = xle_agent::fill(&out, "Sheet1!G2:I2", None, None, true, true, true).unwrap();
    assert_eq!(cell(&out3, "Sheet1", "I2").formula.unwrap(), "E2+F2");
    // Explicit formula through the CLI.
    let dir = std::env::temp_dir().join(format!("xle-fill-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let inp = dir.join("in.xlsx");
    std::fs::write(&inp, &b).unwrap();
    let o = dir.join("o.xlsx");
    let args: Vec<String> = ["fill-down", inp.to_str().unwrap(), "-o", o.to_str().unwrap(), "Sheet1!G2:G13", "=C2-D2"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (code, stdout, stderr) = xle_agent::cli::run(&args, &mut std::io::empty());
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("set 12 cell(s)") && stdout.contains("Nothing else changed"), "{stdout}");
    let ob = std::fs::read(&o).unwrap();
    assert_eq!(cell(&ob, "Sheet1", "G13").formula.unwrap(), "C13-D13");
    std::fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------- sheets

#[test]
fn add_sheet_with_cells_is_reported_as_expected() {
    let b = fixture("WithChartSheet.xlsx");
    let edits = [edit("A1", json!("Year")), edit("B2:B3", json!("=SUM(Sheet1!C2:C13)*$A$1"))];
    let (out, rep) = xle_agent::add_sheet(&b, "By Year", None, Some("Sheet1"), None, &edits, true).unwrap();
    assert_eq!(rep["sheet_added"], "By Year");
    assert_eq!(rep["cells_set"], 3);
    let wb = xle_core::Workbook::open(out.clone()).unwrap();
    assert_eq!(wb.sheet_names()[0], "By Year");
    assert_eq!(cell(&out, "By Year", "B3").formula.unwrap(), "SUM(Sheet1!C3:C14)*$A$1");
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert_eq!(d["sheets_added"][0]["cells"], 3);
    // Name rules.
    for bad in ["Sheet1", "sheet1", "a/b", "History", ""] {
        assert!(xle_agent::add_sheet(&b, bad, None, None, None, &[], true).is_err(), "{bad}");
    }
}

#[test]
fn copy_sheet_copies_cells_and_refuses_what_it_cannot_copy() {
    let b = fixture("WithChartSheet.xlsx");
    let (out, rep) = xle_agent::add_sheet(&b, "Copy", Some("Sheet1"), None, None, &[], true).unwrap();
    assert!(rep["notes"].to_string().contains("copy of"));
    let mut wb = xle_core::Workbook::open(out.clone()).unwrap();
    assert_eq!(wb.sheet_names()[1], "Copy");
    assert_eq!(wb.cells("Copy").unwrap(), wb.cells("Sheet1").unwrap());
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    // A sheet with a drawing or table is refused, not half-copied.
    let e = xle_agent::add_sheet(&fixture("ExcelPivotTableSample.xlsx"), "X", Some("Tabelle1"), None, None, &[], true)
        .unwrap_err();
    assert!(e.0.contains("table") && e.0.contains("refused"), "{e}");
}

#[test]
fn corpus_add_sheet_first_is_lossless_on_every_file() {
    let Ok(rd) = std::fs::read_dir(root().join("corpus/.cache")) else { return };
    let mut n = 0;
    for f in rd.flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        if f.metadata().unwrap().len() > 20_000_000 || !name.contains(".xls") {
            continue;
        }
        n += 1;
        let b = std::fs::read(f.path()).unwrap();
        let first = xle_core::Workbook::open(b.clone()).unwrap().sheet_names()[0].clone();
        let (out, _) = xle_agent::add_sheet(&b, "xle new", None, Some(&first), None, &[edit("A1", json!(1))], true)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let d = xle_agent::diff(&b, &out, 5).unwrap();
        assert_eq!(d["lossless"], true, "{name}: {}", d["verdict"]);
        assert_eq!(d["cells_changed"], 0, "{name}");
    }
    assert!(n >= 25, "only {n} corpus files");
}

// ---------------------------------------------------------------- calc / recalc

fn calc_cell<'a>(v: &'a Value, cell: &str) -> &'a Value {
    v["cells"].as_array().unwrap().iter().find(|c| c["cell"] == cell).unwrap_or_else(|| panic!("{cell} in {v}"))
}

#[test]
fn calc_what_if_reports_trusted_values_and_writes_nothing() {
    let b = fixture("WithChartSheet.xlsx");
    let (with_f, _) = xle_agent::apply(&b, &[edit("Sheet1!G2", json!("=C2*2+D2"))], true).unwrap();
    let v =
        xle_agent::calc(&with_f, &[edit("Sheet1!C2", json!(10))], &["Sheet1!G2".into(), "Sheet1!C2".into()], None, 50)
            .unwrap();
    let g = calc_cell(&v, "Sheet1!G2");
    let d2 = cell(&b, "Sheet1", "D2").value;
    let xle_core::CellValue::Number(d2) = d2 else { panic!() };
    assert_eq!(g["value"], json!(20.0 + d2));
    assert_eq!(g["status"], "computed");
    assert_eq!(calc_cell(&v, "Sheet1!C2")["status"], "input");
}

#[test]
fn recalc_writes_cached_values_and_keeps_formulas() {
    let b = fixture("WithChartSheet.xlsx");
    let (out, _) = xle_agent::apply(&b, &[edit("Sheet1!G2:G13", json!("=C2+D2"))], true).unwrap();
    let (out2, rep) = xle_agent::recalc(&b, &out, true).unwrap();
    assert_eq!(rep["cached_values_written"], 12, "{rep}");
    let g = cell(&out2, "Sheet1", "G13");
    assert_eq!(g.formula.unwrap(), "C13+D13");
    let (xle_core::CellValue::Number(c), xle_core::CellValue::Number(d)) =
        (cell(&b, "Sheet1", "C13").value, cell(&b, "Sheet1", "D13").value)
    else {
        panic!()
    };
    assert_eq!(g.value, xle_core::CellValue::Number(c + d));
    let d = xle_agent::diff(&b, &out2, 50).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
}

/// Round-1 failure (SSB 53167): IronCalc returned 120 for `LOOKUP(2,1/($B$3:B6=B7),$D$3:D6)` where
/// Excel gives 110, and `calc` called it computed. Array-style formulas are written as array formulas
/// and computed by xle's array evaluator with Excel's semantics (110 here); dependants follow.
#[test]
fn calc_computes_array_style_formulas_with_excel_semantics() {
    let b = fixture("WithChartSheet.xlsx");
    let data = [("A1", "A"), ("A2", "B"), ("A3", "A"), ("A4", "A")];
    let mut edits: Vec<EditSpec> = data.iter().map(|(c, v)| edit(&format!("T!{c}"), json!(v))).collect();
    for (i, w) in [120, 120, 110, 105].iter().enumerate() {
        edits.push(edit(&format!("T!B{}", i + 1), json!(w)));
    }
    let (b, _) = xle_agent::add_sheet(&b, "T", None, None, None, &edits, true).unwrap();
    let f = |c: &str, f: &str| edit(c, json!(f));
    let v = xle_agent::calc(
        &b,
        &[
            f("T!D4", "=LOOKUP(2,1/($A$1:A3=A4),$B$1:B3)"),
            f("T!D5", "=SUM((A1:A4=\"A\")*B1:B4)"),
            f("T!D6", "=SUM(COUNTIF(A1:A4,{\"A\",\"B\"}))"),
            f("T!D7", "=SUMPRODUCT((A1:A4=\"A\")*B1:B4)"),
            f("T!D8", "=SUMPRODUCT(--(A1:A4=\"A\"))"),
            f("T!D9", "=SUMIFS(B1:B4,A1:A4,\"A\")"),
            f("T!D10", "=SUM(B1:B4)*2"),
            f("T!D11", "=D4+1"),
            f("T!D12", "=COUNTIF(A1:A4,\"<>\"&A1)"),
        ],
        &["T!D4:D12".into()],
        None,
        50,
    )
    .unwrap();
    for (c, want) in [
        ("T!D4", 110),
        ("T!D5", 335),
        ("T!D6", 4),
        ("T!D7", 335),
        ("T!D8", 3),
        ("T!D9", 335),
        ("T!D10", 910),
        ("T!D11", 111),
        ("T!D12", 1),
    ] {
        let o = calc_cell(&v, c);
        assert_eq!(o["status"], "computed", "{c}: {o}");
        assert_eq!(o["value"], json!(want), "{c}: {o}");
    }
}

/// An array-style formula that reproduced Excel's saved value stays verified
/// only while its inputs are unchanged.
#[test]
fn calc_keeps_verified_array_formulas_only_while_inputs_are_unchanged() {
    let b = fixture("WithChartSheet.xlsx");
    let edits =
        vec![edit("T!B1", json!(0)), edit("T!B2", json!(0)), edit("T!B3", json!(3)), edit("T!C4", json!("=C3*10"))];
    let (b, _) = xle_agent::add_sheet(&b, "T", None, None, None, &edits, true).unwrap();
    let mut w = xle_core::Workbook::open(b).unwrap();
    // A plain (not array-entered) formula already in the file: Excel intersects B1:B3 with
    // row 3 and shows 3; the evaluator sums the array and also gets 3. (The agent API now
    // writes such a formula as an array formula, so it is set through the core API here.)
    w.set_formula("T", "C3", "SUM(B1:B3*1)").unwrap();
    w.set_cached_value("T", "C3", xle_core::CellValue::Number(3.0)).unwrap();
    w.set_cached_value("T", "C4", xle_core::CellValue::Number(30.0)).unwrap();
    let b = w.save().unwrap();
    // Unrelated edit: still verified.
    let v = xle_agent::calc(&b, &[edit("T!E9", json!(5))], &["T!C3:C4".into()], None, 50).unwrap();
    assert_eq!(calc_cell(&v, "T!C3")["status"], "verified", "{v}");
    assert_eq!(calc_cell(&v, "T!C4")["status"], "verified", "{v}");
    // An input changes (Excel still shows 3; the evaluator would say 8): refused, and so is its dependent.
    let v = xle_agent::calc(&b, &[edit("T!B1", json!(5))], &["T!C3:C4".into()], None, 50).unwrap();
    let c3 = calc_cell(&v, "T!C3");
    assert_eq!(c3["status"], "refused", "{v}");
    assert!(c3["reason"].as_str().unwrap().contains("inputs changed"), "{c3}");
    assert_eq!(calc_cell(&v, "T!C4")["status"], "refused", "{v}");
    // recalc does not write a value for it.
    let (after, _) = xle_agent::apply(&b, &[edit("T!B1", json!(5))], true).unwrap();
    let (out, rep) = xle_agent::recalc(&b, &after, true).unwrap();
    assert!(rep["refused"].to_string().contains("T!C3"), "{rep}");
    // ...and drops the stale saved values (3 and 30), so a reader that trusts cached values
    // (LibreOffice on a file saved by Excel) computes them instead of showing old numbers.
    assert_eq!(rep["stale_values_cleared"], json!(2), "{rep}");
    let mut w = xle_core::Workbook::open(out).unwrap();
    let cells: std::collections::HashMap<String, xle_core::CellValue> =
        w.cells("T").unwrap().into_iter().map(|(at, c)| (at.to_a1(), c.value)).collect();
    assert_eq!(cells["C3"], xle_core::CellValue::Empty);
    assert_eq!(cells["C4"], xle_core::CellValue::Empty);
}

/// Round-4 failure (SSB Verified 48365, official-style run): the evaluator returned 0 for
/// `SUMPRODUCT(SUMIFS(…,B:B,C11:C13))` where Excel gives 92, and `set` stored that 0. A criteria
/// argument given as a multi-cell range is lifted to an array by Excel; IronCalc does not lift, so these
/// go to xle's array evaluator, which does.
#[test]
fn calc_lifts_criteria_ranges_to_arrays() {
    let b = fixture("WithChartSheet.xlsx");
    let mut edits = vec![];
    for (i, (r, v)) in [("EMEA", 92), ("LAC", 3), ("US", 72), ("EMEA", 8)].iter().enumerate() {
        edits.push(edit(&format!("T!A{}", i + 1), json!(r)));
        edits.push(edit(&format!("T!B{}", i + 1), json!(v)));
    }
    edits.push(edit("T!D1", json!("EMEA")));
    edits.push(edit("T!D2", json!("US")));
    let (b, _) = xle_agent::add_sheet(&b, "T", None, None, None, &edits, true).unwrap();
    let f = |c: &str, f: &str| edit(c, json!(f));
    let v = xle_agent::calc(
        &b,
        &[
            f("T!F1", "=SUMPRODUCT(SUMIFS(B1:B4,A1:A4,D1:D2))"),
            f("T!F2", "=SUMPRODUCT(COUNTIFS(A1:A4,D1:D2))"),
            f("T!F3", "=SUMPRODUCT(SUMIF(A1:A4,D1:D2,B1:B4))"),
            f("T!F4", "=SUMIFS(B1:B4,A1:A4,D1)"),
            f("T!F5", "=COUNTIF(A1:A4,MAX(D1:D2))"),
        ],
        &["T!F1:F5".into()],
        None,
        50,
    )
    .unwrap();
    for (c, want) in [("T!F1", 172), ("T!F2", 3), ("T!F3", 172)] {
        let o = calc_cell(&v, c);
        assert_eq!(o["status"], "computed", "{c}: {o}");
        assert_eq!(o["value"], json!(want), "{c}: {o}");
    }
    assert_eq!(calc_cell(&v, "T!F4")["value"], json!(100), "{v}");
    assert_eq!(calc_cell(&v, "T!F5")["status"], "computed", "{v}");
}

#[test]
fn corpus_calc_refuses_what_it_cannot_verify() {
    let Some(b) = corpus("poi_monthly_budget.xlsx") else { return };
    // Named formulas over a table: verified after the evaluation-only rewrite.
    let v = xle_agent::calc(
        &b,
        &[edit("'Simple Monthly Budget'!C5", json!(3100))],
        &["'Simple Monthly Budget'!G9".into()],
        None,
        50,
    )
    .unwrap();
    assert_eq!(calc_cell(&v, "'Simple Monthly Budget'!G9")["value"], json!(2014));
    let Some(b) = corpus("gov_us_eia_steo.xlsx") else { return };
    let v = xle_agent::calc(&b, &[], &[], None, 1000).unwrap();
    let refused: Vec<&Value> = v["cells"].as_array().unwrap().iter().filter(|c| c["status"] == "refused").collect();
    assert!(!refused.is_empty());
    assert!(refused.iter().all(|c| c["value"].is_null() && c["reason"].is_string()));
    // Files the evaluator cannot load give a clean error, not a crash.
    if let Some(b) = corpus("poi_65016_chart.xlsx") {
        let e = xle_agent::calc(&b, &[], &[], None, 10).unwrap_err();
        assert!(e.0.contains("evaluator"), "{e}");
    }
}

// ---------------------------------------------------------------- insert / delete rows and columns

#[test]
fn insert_rows_updates_pivot_sources_and_passes_the_undo_check() {
    let b = fixture("WithChartSheet.xlsx");
    let (out, rep) =
        xle_agent::shift(&b, "Sheet1!5", None, Some(2), true, Some(true), &[edit("A5", json!(2099))], true).unwrap();
    assert_eq!(rep["lossless"], true, "{rep}");
    assert!(rep["check"].as_str().unwrap().starts_with("undo check passed"), "{rep}");
    assert_eq!(rep["cells_set"], 1);
    assert_eq!(cell(&out, "Sheet1", "A5").value, xle_core::CellValue::Number(2099.0));
    assert_eq!(cell(&out, "Sheet1", "C7"), cell(&b, "Sheet1", "C5"));
    let pc = part(&out, "xl/pivotCache/pivotCacheDefinition1.xml");
    assert!(pc.contains(r#"ref="A1:D15""#) && pc.contains(r#"refreshOnLoad="1""#), "{pc}");
}

#[test]
fn delete_rows_lists_what_is_lost() {
    let b = fixture("WithChartSheet.xlsx");
    let (out, rep) = xle_agent::shift(&b, "Sheet1!3:4", None, None, false, Some(true), &[], true).unwrap();
    assert_eq!(rep["lossless"], true, "{rep}");
    assert!(rep["removed"].as_array().unwrap().len() >= 8, "{rep}");
    assert_eq!(cell(&out, "Sheet1", "C3"), cell(&b, "Sheet1", "C5"));
}

#[test]
fn unsafe_structure_changes_are_refused() {
    let b = fixture("ExcelPivotTableSample.xlsx");
    for (spec, rows, ins, why) in [
        ("Tabelle1!F", false, true, "inside table"),
        ("Tabelle1!1", true, false, "header row"),
        ("Tabelle1!E:F", false, false, "overlap table"),
        ("Tabelle2!2", true, true, "pivot table"),
    ] {
        let e = xle_agent::shift(&b, spec, None, None, ins, Some(rows), &[], true).unwrap_err();
        assert!(e.0.contains("refused") && e.0.contains(why), "{spec}: {e}");
    }
    // Row/column mismatch is a usage error.
    assert!(xle_agent::shift(&b, "Tabelle1!C", None, None, true, Some(true), &[], true).is_err());
}

#[test]
fn corpus_insert_rows_and_cols_pass_the_undo_check_or_refuse() {
    let Ok(rd) = std::fs::read_dir(root().join("corpus/.cache")) else { return };
    let mut n = 0;
    for f in rd.flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        if f.metadata().unwrap().len() > 20_000_000 || !name.contains(".xls") {
            continue;
        }
        n += 1;
        let b = std::fs::read(f.path()).unwrap();
        let wb = xle_core::Workbook::open(b.clone()).unwrap();
        let sheet = wb.sheets().iter().find(|s| s.kind == xle_core::SheetKind::Worksheet).unwrap().name.clone();
        let q = format!("'{}'", sheet.replace('\'', "''"));
        for (at, rows) in [("3", true), ("B", false)] {
            match xle_agent::shift(&b, &format!("{q}!{at}"), None, Some(2), true, Some(rows), &[], true) {
                Ok((_, rep)) => assert_eq!(rep["lossless"], true, "{name} {at}: {}", rep["check"]),
                Err(e) => assert!(e.0.contains("refused"), "{name} {at}: {e}"),
            }
        }
    }
    assert!(n >= 25, "only {n} corpus files");
}

// ---------------------------------------------------------------- inspect

#[test]
fn errors_trace_and_goal_seek() {
    let b = fixture("WithChartSheet.xlsx");
    let (b, _) =
        xle_agent::apply(&b, &[edit("Sheet1!G2", json!("=C2*2")), edit("Sheet1!H2", json!("=G2+1"))], true).unwrap();
    let (b, _) = xle_agent::recalc(&fixture("WithChartSheet.xlsx"), &b, true).unwrap();
    let v = xle_agent::inspect::trace(&b, "Sheet1!C2", None, true, 2, 50).unwrap();
    assert_eq!(v["levels"][0]["items"][0]["cell"], "Sheet1!G2");
    assert_eq!(v["levels"][1]["items"][0]["cell"], "Sheet1!H2");
    let v = xle_agent::inspect::trace(&b, "Sheet1!H2", None, false, 2, 50).unwrap();
    assert_eq!(v["levels"][1]["items"][0]["reads"], "Sheet1!C2");
    let v = xle_agent::inspect::goal_seek(&b, "Sheet1!H2", 101.0, "Sheet1!C2", None).unwrap();
    assert_eq!(v["found"], true, "{v}");
    assert!((v["value"].as_f64().unwrap() - 50.0).abs() < 1e-6, "{v}");
    assert!(xle_agent::inspect::goal_seek(&b, "Sheet1!H2", 1.0, "Sheet1!G2", None).is_err()); // formula input
    let v = xle_agent::inspect::errors(&b, 10).unwrap();
    assert_eq!(v["count"], 0);
    if let Some(c) = corpus("poi_formula_eval.xlsx") {
        let v = xle_agent::inspect::errors(&c, 10).unwrap();
        assert!(v["count"].as_u64().unwrap() > 100 && v["by_kind"]["#DIV/0!"].as_u64().unwrap() > 0, "{v}");
    }
}

/// Official-style SSB run, dev 44389: `TEXTJOIN(",",TRUE,IF(B2:N2=O2,$B$1:$N$1,""))` written as a plain
/// formula is intersected with its row by Excel and LibreOffice (#VALUE!). Array-style formulas are now
/// stored as single-cell array formulas; plain ones stay plain.
#[test]
fn array_style_formulas_are_written_as_array_formulas() {
    let b = fixture("WithChartSheet.xlsx");
    let (b, _) = xle_agent::add_sheet(&b, "T", None, None, None, &[edit("T!A1", json!(1))], true).unwrap();
    let edits = vec![
        edit("T!C1", json!("=TEXTJOIN(\",\",TRUE,IF(A1:A5=1,B1:B5,\"\"))")),
        edit("T!C2", json!("=SUM(A1:A5)")),
        edit("T!C3", json!("=SUMPRODUCT((A1:A5=1)*B1:B5)")),
    ];
    let (out, rep) = xle_agent::apply(&b, &edits, true).unwrap();
    assert_eq!(rep["array_formulas"], json!(1), "{rep}");
    let sheet_xml = |bytes: &[u8]| {
        let mut w = xle_core::Workbook::open(bytes.to_vec()).unwrap();
        let part = w.sheets().iter().find(|s| s.name == "T").unwrap().part.clone().unwrap();
        String::from_utf8(w.read_part(&part).unwrap().unwrap()).unwrap()
    };
    let x = sheet_xml(&out);
    let cell = |c: &str| x[x.find(&format!("r=\"{c}\"")).unwrap()..].split("</c>").next().unwrap().to_string();
    assert!(cell("C1").contains(r#"t="array" ref="C1""#), "{}", cell("C1"));
    assert!(!cell("C2").contains("array"), "{}", cell("C2"));
    assert!(!cell("C3").contains("array"), "{}", cell("C3"));
    // The cell stays editable: overwrite it with a plain formula.
    let (out2, _) = xle_agent::apply(&out, &[edit("T!C1", json!("=A1*2"))], true).unwrap();
    let x2 = sheet_xml(&out2);
    let c1 = x2[x2.find("r=\"C1\"").unwrap()..].split("</c>").next().unwrap();
    assert!(!c1.contains("array"), "{c1}");
}
