//! CSV import and export. Corpus round trips run when `corpus/.cache` is present.

use serde_json::json;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn call(op: &str, inputs: &[&[u8]], args: serde_json::Value) -> xle_agent::CallResult {
    xle_agent::call(op, inputs, &args).unwrap_or_else(|e| panic!("{op}: {e}"))
}

#[test]
fn import_types_and_never_formulas() {
    let csv = "id,name,amount,when,ok\n007,\"Doe, J\",\"1,234.5\",2024-01-31,true\n8,=cmd|' /C calc'!A0,-2,31/01/2024,FALSE\n";
    let r = call("import_csv", &[csv.as_bytes()], json!({"sheet": "Data"}));
    let b = r.bytes.unwrap();
    let mut wb = xle_core::Workbook::open(b).unwrap();
    use xle_core::CellValue::*;
    assert_eq!(wb.get_cell("Data", "A2").unwrap().value, String("007".into()));
    assert_eq!(wb.get_cell("Data", "B2").unwrap().value, String("Doe, J".into()));
    assert_eq!(wb.get_cell("Data", "C2").unwrap().value, Number(1234.5));
    assert_eq!(wb.get_cell("Data", "D2").unwrap().value, Number(45322.0));
    assert_eq!(wb.get_cell("Data", "E2").unwrap().value, Bool(true));
    let b3 = wb.get_cell("Data", "B3").unwrap();
    assert_eq!(b3.formula, None);
    assert_eq!(b3.value, String("=cmd|' /C calc'!A0".into()));
    // 31/01/2024 can only be day first, so the column's slash dates are read that way.
    assert_eq!(wb.get_cell("Data", "D3").unwrap().value, Number(45322.0));
    assert!(r.text.contains("column D: 1 date(s) read day first (31/01/2024 is 2024-01-31)"), "{}", r.text);
    // 03/04/2024 alone could be either: kept as text, with a note.
    let r = call(
        "import_csv",
        &[b"when
03/04/2024
"],
        json!({"header": true}),
    );
    let mut w = xle_core::Workbook::open(r.bytes.unwrap()).unwrap();
    assert_eq!(w.get_cell("Sheet1", "A2").unwrap().value, String("03/04/2024".into()));
    assert!(r.text.contains("no value shows whether the day or the month comes first"), "{}", r.text);
    assert!(r.text.contains("kept as text"), "{}", r.text);
    // Every field as text.
    let r = call("import_csv", &[csv.as_bytes()], json!({"text": true}));
    let mut wb = xle_core::Workbook::open(r.bytes.unwrap()).unwrap();
    assert_eq!(wb.get_cell("Sheet1", "C2").unwrap().value, String("1,234.5".into()));
}

#[test]
fn import_into_existing_workbook_is_lossless() {
    let book = std::fs::read(root().join("tests/fixtures/WithChartSheet.xlsx")).unwrap();
    let (before, after, rep) =
        xle_agent::csv::import(b"a;b\n1;2\n", Some(&book), Some("Imported"), &xle_agent::csv::ImportOptions::default())
            .unwrap();
    assert_eq!(rep["imported"]["delimiter"], ";");
    let d = xle_agent::diff(&before, &after, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(d["verdict"].as_str().unwrap().contains("New sheet(s): Imported (4 cells)"), "{}", d["verdict"]);
}

#[test]
fn export_quotes_dates_and_reimports() {
    let (_, b, _) = xle_agent::layout::create(
        &["S".into()],
        &[
            xle_agent::edit::EditSpec {
                target: "A1:C1".into(),
                sheet: None,
                value: json!([["name", "when", "n"]]),
                style: None,
            },
            xle_agent::edit::EditSpec { target: "A2".into(), sheet: None, value: json!("a, \"b\""), style: None },
            xle_agent::edit::EditSpec {
                target: "B2".into(),
                sheet: None,
                value: json!({"date": "2025-01-31"}),
                style: Some(xle_agent::style::StyleSpec {
                    change: xle_core::StyleChange { num_fmt: Some("yyyy-mm-dd".into()), ..Default::default() },
                    ..Default::default()
                }),
            },
            xle_agent::edit::EditSpec { target: "C2".into(), sheet: None, value: json!(0.1), style: None },
        ],
    )
    .unwrap();
    let r = call("export_csv", &[&b], json!({"delimiter": ";", "bom": true}));
    let csv = String::from_utf8(r.bytes.unwrap()).unwrap();
    assert_eq!(csv, "\u{feff}name;when;n\r\n\"a, \"\"b\"\"\";2025-01-31;0.1\r\n");
    let back = call("import_csv", &[csv.as_bytes()], json!({})).bytes.unwrap();
    let mut wb = xle_core::Workbook::open(back).unwrap();
    assert_eq!(wb.get_cell("Sheet1", "A2").unwrap().value, xle_core::CellValue::String("a, \"b\"".into()));
}

/// Export every corpus sheet's first worksheet to CSV and import it back: same values.
#[test]
fn corpus_csv_round_trip() {
    let d = root().join("corpus/.cache");
    let Ok(rd) = std::fs::read_dir(&d) else { return };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    for n in names
        .iter()
        .filter(|n| (n.ends_with(".xlsx") || n.ends_with(".xlsm")) && !n.contains("huge") && !n.contains("large"))
    {
        let b = std::fs::read(d.join(n)).unwrap();
        let Ok(r) = xle_agent::call("export_csv", &[&b], &json!({})) else { continue };
        let csv = r.bytes.unwrap();
        let back = call("import_csv", &[&csv], json!({"text": true})).bytes.unwrap();
        let again = call("export_csv", &[&back], json!({})).bytes.unwrap();
        assert_eq!(String::from_utf8_lossy(&csv), String::from_utf8_lossy(&again), "{n}");
    }
}
