//! Defined names (Name Manager): create, re-point, scope, delete; formulas that use a name follow.

use serde_json::{json, Value};
use xle_agent::edit::EditSpec;
use xle_core::{CellValue, Workbook};

fn e(c: &str, v: Value) -> EditSpec {
    EditSpec { target: c.into(), sheet: None, value: v, style: None }
}

fn book() -> Vec<u8> {
    xle_agent::layout::create(
        &["Inputs".into(), "Calc".into()],
        &[e("Inputs!B2", json!(0.2)), e("Inputs!B3", json!(0.3)), e("Calc!A1", json!(100))],
    )
    .unwrap()
    .1
}

fn name(bytes: &[u8], args: Value) -> Result<(Vec<u8>, Value), String> {
    xle_agent::call("define_name", &[bytes], &args).map(|r| (r.bytes.unwrap(), r.json)).map_err(|e| e.0)
}

fn names(bytes: &[u8]) -> Vec<(String, Option<usize>, String)> {
    Workbook::open(bytes.to_vec()).unwrap().defined_names_raw().unwrap()
}

fn value(bytes: &[u8], sheet: &str, cell: &str) -> CellValue {
    Workbook::open(bytes.to_vec()).unwrap().get_cell(sheet, cell).unwrap().value
}

#[test]
fn define_use_repoint_and_remove() {
    let (b, rep) = name(&book(), json!({"name": "TaxRate", "refers_to": "Inputs!B2"})).unwrap();
    assert_eq!(rep["name_defined"]["refers_to"], "=Inputs!$B$2");
    assert_eq!(names(&b), vec![("TaxRate".into(), None, "Inputs!$B$2".into())]);
    // Only workbook.xml changed, and the check calls it expected.
    let d = xle_agent::diff::diff_allow(&book(), &b, 0, &["definedNames".into()]).unwrap();
    assert_eq!(d["lossless"], json!(true), "{d}");

    // A formula reads the name; re-pointing it recalculates the formula.
    let b =
        xle_agent::call("set", &[&b], &json!({"edits": [{"cell": "Calc!B1", "formula": "A1*TaxRate"}], "calc": true}))
            .unwrap()
            .bytes
            .unwrap();
    assert_eq!(value(&b, "Calc", "B1"), CellValue::Number(20.0));
    let (b, rep) = name(&b, json!({"name": "taxrate", "refers_to": "=Inputs!$B$3"})).unwrap();
    assert_eq!(rep["name_changed"]["was"], "=Inputs!$B$2");
    assert_eq!(rep["used_by"], json!(["Calc!B1"]));
    assert_eq!(names(&b), vec![("TaxRate".into(), None, "Inputs!$B$3".into())]);
    assert!((matches!(value(&b, "Calc", "B1"), CellValue::Number(n) if (n - 30.0).abs() < 1e-9)));

    // Deleting a name in use is refused; force deletes it and lists the cells now #NAME?.
    let err = name(&b, json!({"name": "TaxRate", "remove": true})).unwrap_err();
    assert!(err.contains("Calc!B1") && err.contains("#NAME?"), "{err}");
    let (b, rep) = name(&b, json!({"name": "TaxRate", "remove": true, "force": true})).unwrap();
    assert_eq!(rep["now_name_errors"], json!(["Calc!B1"]));
    assert!(names(&b).is_empty());
    let x = Workbook::open(b).unwrap().read_part("xl/workbook.xml").unwrap().unwrap();
    assert!(!String::from_utf8_lossy(&x).contains("definedNames"), "empty <definedNames> left behind");
}

#[test]
fn constants_formulas_and_sheet_scope() {
    let (b, _) = name(&book(), json!({"name": "Vat", "refers_to": "0.2"})).unwrap();
    let (b, _) = name(&b, json!({"name": "Total", "refers_to": "=SUM(Calc!A:A)"})).unwrap();
    // A bare range uses `sheet`.
    let (b, _) =
        name(&b, json!({"name": "Rates", "refers_to": "B2:B3", "sheet": "Inputs", "scope": "Inputs"})).unwrap();
    // Same name, other scope: a second, workbook-level name, with a note.
    let (b, rep) = name(&b, json!({"name": "Rates", "refers_to": "Calc!A1"})).unwrap();
    assert!(rep["notes"].to_string().contains("sheet Inputs scope"), "{rep}");
    assert_eq!(
        names(&b),
        vec![
            ("Vat".into(), None, "0.2".into()),
            ("Total".into(), None, "SUM(Calc!A:A)".into()),
            ("Rates".into(), Some(0), "Inputs!$B$2:$B$3".into()),
            ("Rates".into(), None, "Calc!$A$1".into()),
        ]
    );
    // The local name is the one removed when scope is given.
    let (b, _) = name(&b, json!({"name": "Rates", "scope": "Inputs", "remove": true})).unwrap();
    assert_eq!(names(&b).iter().filter(|n| n.0 == "Rates").count(), 1);
    // Formulas can use them.
    let r = xle_agent::call(
        "calc",
        &[&b],
        &json!({"edits": [{"cell": "Calc!C1", "formula": "Vat*Total"}], "targets": ["Calc!C1"]}),
    )
    .unwrap();
    assert_eq!(r.json["cells"][0]["value"].as_f64(), Some(20.0), "{}", r.json);
}

#[test]
fn invalid_names_and_targets_are_refused() {
    for bad in ["A1", "TAX2025", "xfd1048576", "R1C1", "R", "c", "Bad Name", "1st", "a-b", ""] {
        let r = name(&book(), json!({"name": bad, "refers_to": "1"}));
        assert!(r.is_err(), "{bad:?} accepted");
    }
    // Look-alikes that are valid names.
    for ok in ["TAXES2025", "Rate_1", "_hidden", "Q1.Total", "XFE1"] {
        name(&book(), json!({"name": ok, "refers_to": "1"})).unwrap_or_else(|e| panic!("{ok}: {e}"));
    }
    assert!(name(&book(), json!({"name": "X", "refers_to": "Nope!A1"})).unwrap_err().contains("no sheet named"));
    assert!(name(&book(), json!({"name": "X", "refers_to": "1", "scope": "Nope"})).unwrap_err().contains("no sheet"));
    assert!(name(&book(), json!({"name": "X"})).is_err());
    assert!(name(&book(), json!({"name": "Missing", "remove": true})).unwrap_err().contains("no defined name"));
}

#[test]
fn uses_are_found_in_rules_and_skip_strings() {
    assert!(xle_agent::names::mentions("A1*TaxRate", "TaxRate"));
    assert!(xle_agent::names::mentions("SUM(taxrate,1)", "TaxRate"));
    assert!(!xle_agent::names::mentions("\"TaxRate\"&A1", "TaxRate"));
    assert!(!xle_agent::names::mentions("TaxRate2*2", "TaxRate"));
    assert!(!xle_agent::names::mentions("'TaxRate'!A1", "TaxRate"));
    assert!(!xle_agent::names::mentions("TaxRate!A1", "TaxRate"));
    assert!(!xle_agent::names::mentions("TAXRATE(1)", "TaxRate"));
    // A validation list that uses the name keeps it from being deleted.
    let (b, _) = name(&book(), json!({"name": "Choices", "refers_to": "Inputs!B2:B3"})).unwrap();
    let b = xle_agent::call("validate", &[&b], &json!({"targets": ["Calc!D1:D5"], "list": "=Choices"}))
        .unwrap()
        .bytes
        .unwrap();
    let err = name(&b, json!({"name": "Choices", "remove": true})).unwrap_err();
    assert!(err.contains("Calc rule"), "{err}");
}

#[test]
fn corpus_names_round_trip() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/.cache/gov_us_eia_steo.xlsx");
    let Ok(b) = std::fs::read(p) else { return };
    let before = names(&b);
    let (first, local, _) = before.first().cloned().expect("the EIA file has names");
    let scope = local.map(|i| Workbook::open(b.clone()).unwrap().sheet_names()[i].clone());
    let (b2, _) = name(&b, json!({"name": first, "scope": scope, "refers_to": "Dates!A1"})).unwrap();
    let after = names(&b2);
    assert_eq!(after.len(), before.len());
    assert_eq!(after[0].2, "Dates!$A$1");
    assert_eq!(after[1..], before[1..]);
}
