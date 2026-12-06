//! Reading .xls, .xlsb and .ods into a new .xlsx.

use serde_json::json;
use std::path::PathBuf;

fn fx(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/legacy").join(name)).unwrap()
}

fn import(name: &str) -> (Vec<u8>, xle_agent::CallResult) {
    let b = fx(name);
    let r = xle_agent::call("import", &[&b], &json!({})).unwrap_or_else(|e| panic!("{name}: {e}"));
    (b, r)
}

#[test]
fn xls_and_ods_carry_values_formulas_dates_hidden_sheets() {
    for f in ["made-by-xle.xls", "made-by-xle.ods"] {
        let (_, r) = import(f);
        let out = r.bytes.unwrap();
        let mut wb = xle_core::Workbook::open(out.clone()).unwrap();
        assert_eq!(wb.sheet_names(), vec!["Data", "Calc", "Secret"], "{f}");
        assert_eq!(wb.sheets()[2].state, "hidden", "{f}");
        let b1 = wb.get_cell("Calc", "B1").unwrap();
        assert_eq!(b1.formula.as_deref(), Some("SUM(Data!B2:B3)"), "{f}");
        assert_eq!(b1.value, xle_core::CellValue::Number(6.5), "{f}");
        assert_eq!(wb.get_cell("Calc", "B2").unwrap().formula.as_deref(), Some("IF(B1>5,\"big\",\"small\")"), "{f}");
        let v = xle_agent::read(&out, &xle_agent::read::ReadArgs::from_json(&json!({"target": "Data!C2"}))).unwrap();
        assert!(v.to_string().contains("2024-03-01"), "{f}: {v}");
        assert!(r.text.contains("not carried over"), "{}", r.text);
        if f.ends_with(".xls") {
            assert!(r.text.contains("1 merged ranges"), "{}", r.text);
            assert_eq!(wb.merged("Calc").unwrap().len(), 1);
        } else {
            assert!(r.text.contains("merged cells (the reader does not expose them for .ods)"), "{}", r.text);
        }
    }
}

#[test]
fn poi_xls_and_xlsb() {
    let (_, r) = import("SampleSS.xls");
    assert_eq!(r.json["imported"]["format"], "xls");
    assert!(r.json["imported"]["values"].as_u64().unwrap() > 10);
    let (_, r) = import("testVarious.xlsb");
    assert_eq!(r.json["imported"]["format"], "xlsb");
    let mut wb = xle_core::Workbook::open(r.bytes.unwrap()).unwrap();
    assert_eq!(wb.get_cell("mySheet1", "B13").unwrap().formula.as_deref(), Some("C13*2"));
}

#[test]
fn legacy_files_get_a_clear_error_elsewhere() {
    for f in ["SampleSS.xls", "testVarious.xlsb", "made-by-xle.ods"] {
        let e = xle_agent::call("summary", &[&fx(f)], &json!({})).err().unwrap().to_string();
        assert!(e.contains("xle import"), "{f}: {e}");
    }
    // Into an existing workbook is CSV only.
    let book = xle_core::blank_xlsx(&["S"]).unwrap();
    assert!(xle_agent::call("import", &[&fx("SampleSS.xls"), &book], &json!({})).is_err());
}

#[test]
fn ods_formula_conversion() {
    assert_eq!(
        xle_agent::legacy::ods_formula("of:=SUM([.A1:.B2];[$Other.C3])").as_deref(),
        Some("SUM(A1:B2,Other!C3)")
    );
}

#[test]
fn damaged_legacy_files_are_errors_not_crashes() {
    let b = fx("SampleSS.xls");
    for cut in [600, 4096, 9000, b.len() - 100] {
        let r = std::panic::catch_unwind(|| xle_agent::call("import", &[&b[..cut]], &json!({})));
        assert!(r.is_ok(), "panicked at cut {cut}");
        assert!(r.unwrap().is_err(), "cut {cut} should be an error");
    }
}

#[test]
fn import_check_is_lossless_against_the_skeleton() {
    for f in ["made-by-xle.xls", "made-by-xle.ods", "SampleSS.xls", "testVarious.xlsb"] {
        let (skel, out, _) = xle_agent::legacy::import(&fx(f)).unwrap();
        let rep = xle_agent::legacy::import(&fx(f)).unwrap().2;
        let allow: Vec<String> = rep["settings_changed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(String::from))
            .collect();
        let d = xle_agent::diff::diff_allow(&skel, &out, 5, &allow).unwrap();
        assert_eq!(d["lossless"], true, "{f}: {}", d["verdict"]);
    }
}
