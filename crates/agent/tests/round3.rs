//! Round 3: `audit` (model checks) and the audit of written cells in write reports.

use serde_json::{json, Value};
use std::path::PathBuf;
use xle_agent::edit::EditSpec;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name)).unwrap()
}
fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}

/// A small model on a new sheet: inputs in row 2-3, a projection in rows 5-9.
fn model(extra: &[(&str, Value)]) -> Vec<u8> {
    let mut e = vec![
        edit("A1", json!("Item")),
        edit("B1", json!(2024)),
        edit("C1", json!(2025)),
        edit("D1", json!(2026)),
        edit("E1", json!(2027)),
        edit("A2", json!("Revenue")),
        edit("B2", json!(100)),
        edit("C2", json!(110)),
        edit("D2", json!(121)),
        edit("E2", json!(133)),
        edit("A3", json!("Tax rate")),
        edit("B3", json!(0.24)),
        edit("A5", json!("Tax")),
        edit("B5:E5", json!("=B2*$B$3")),
        edit("A6", json!("Net")),
        edit("B6:E6", json!("=B2-B5")),
        edit("A7", json!("Cost a")),
        edit("B7:E7", json!([[5, 5, 5, 5]])),
        edit("A8", json!("Cost b")),
        edit("B8:E8", json!([[7, 7, 7, 7]])),
        edit("A9", json!("Total cost")),
        edit("B9:E9", json!("=SUM(B7:B8)")),
    ];
    e.extend(extra.iter().map(|(c, v)| edit(c, v.clone())));
    let (b, _) = xle_agent::add_sheet(&fixture("WithChartSheet.xlsx"), "Model", None, None, None, &e, true).unwrap();
    b
}

fn audit(b: &[u8]) -> Value {
    xle_agent::audit::audit(b, Some("Model"), None, None, 100, false).unwrap()
}
fn rules(v: &Value) -> Vec<(String, String)> {
    v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["rule"].as_str().unwrap().to_string(), f["cells"].as_str().unwrap().to_string()))
        .collect()
}

#[test]
fn clean_model_has_no_findings() {
    let v = audit(&model(&[]));
    assert_eq!(v["count"], json!(0), "{v:#}");
}

#[test]
fn finds_planted_bugs() {
    let b = model(&[
        ("A10", json!("Total twice")),
        ("B10", json!("=SUM(B7:B8)+B8")),
        ("A11", json!("Self")),
        ("B11", json!("=SUM(B9:B11)")),
        ("A12", json!("Typed")),
        ("B12", json!("=0.24*100")),
        ("A13", json!("Assumption in formula")),
        ("B13", json!("=B2*0.24")),
        ("A14", json!("Text")),
        ("B14", json!("=A2*2")),
        ("A15", json!("Lookup")),
        ("B15", json!("=MATCH(\"Net\",A2:A9,1)")),
        ("A16", json!("Twice in a chain")),
        ("B16", json!("=B2-B7-B7")),
        ("C6", json!(12.5)),
        ("A17", json!("Average")),
        ("E17", json!("=AVERAGE(B2:C2)")),
    ]);
    let r = rules(&audit(&b));
    let has = |rule: &str, cells: &str| r.iter().any(|(a, c)| a == rule && c == cells);
    assert!(has("double-count", "Model!B10"), "{r:?}");
    assert!(has("self-reference", "Model!B11"), "{r:?}");
    assert!(has("no-references", "Model!B12"), "{r:?}");
    assert!(has("typed-assumption", "Model!B13"), "{r:?}");
    assert!(has("text-in-arithmetic", "Model!B14"), "{r:?}");
    assert!(has("approximate-match", "Model!B15"), "{r:?}");
    assert!(has("double-count", "Model!B16"), "{r:?}");
    assert!(has("number-among-formulas", "Model!C6"), "{r:?}");
    // inconsistent is off in whole-file audits by default
    assert!(!r.iter().any(|(a, _)| a == "inconsistent"), "{r:?}");
}

#[test]
fn range_stops_short_and_subtotal() {
    let b = model(&[
        ("A10", json!("Avg")),
        ("E10", json!("=AVERAGE(B10:C10)")),
        ("B10", json!(1)),
        ("C10", json!(2)),
        ("D10", json!(3)),
    ]);
    let r = rules(&audit(&b));
    assert!(r.contains(&("range-stops-short".into(), "Model!E10".into())), "{r:?}");
    let b = model(&[("A10", json!("Grand")), ("B10", json!("=SUM(B7:B9)"))]);
    let r = rules(&audit(&b));
    assert!(r.contains(&("double-count".into(), "Model!B10".into())), "{r:?}");
}

#[test]
fn not_flagged_legit_patterns() {
    let b = model(&[
        ("A10", json!("Link")),
        ("B10", json!("=+A2")), // text link, not arithmetic
        ("A11", json!("Days")),
        ("B11", json!("=B2/365*30")), // whole numbers are not typed assumptions
        ("A12", json!("Row")),
        ("B12", json!("=ROW(B12)")), // address only, not circular
        ("A13", json!("Exact")),
        ("B13", json!("=MATCH(\"Net\",A2:A9,0)")),
    ]);
    let v = audit(&b);
    assert_eq!(v["count"], json!(0), "{v:#}");
}

#[test]
fn since_reports_only_new_findings() {
    let before = model(&[("A10", json!("Typed")), ("B10", json!("=0.24*100"))]);
    let (after, _) = xle_agent::apply(&before, &[edit("Model!B11", json!("=SUM(B7:B8)+B7"))], true).unwrap();
    let v = xle_agent::audit::audit(&after, None, None, Some(&before), 100, false).unwrap();
    let r = rules(&v);
    assert_eq!(r, vec![("double-count".to_string(), "Model!B11".to_string())], "{v:#}");
}

#[test]
fn write_reports_audit_the_written_cells() {
    let b = model(&[]);
    let (after, _) = xle_agent::apply(&b, &[edit("Model!B5", json!("=B2*0.24"))], true).unwrap();
    let r = xle_agent::call("audit_written", &[&b, &after], &json!({})).unwrap();
    let got = rules(&r.json);
    assert!(got.contains(&("typed-assumption".into(), "Model!B5".into())), "{got:?}");
    assert!(got.contains(&("unlike-row".into(), "Model!B5".into())), "{got:?}");
    assert!(r.text.starts_with("audit of the cells you wrote"), "{}", r.text);
    // a clean write adds nothing
    let (after, _) = xle_agent::apply(&b, &[edit("Model!F5", json!("=F2*$B$3"))], true).unwrap();
    let r = xle_agent::call("audit_written", &[&b, &after], &json!({})).unwrap();
    assert_eq!(r.json["count"], json!(0), "{:#}", r.json);
    assert!(r.text.is_empty());
}

#[test]
fn cli_write_prints_audit() {
    let dir = std::env::temp_dir().join(format!("xle-r3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let inp = dir.join("in.xlsx");
    std::fs::write(&inp, model(&[])).unwrap();
    let out = dir.join("out.xlsx");
    let args: Vec<String> = ["set", inp.to_str().unwrap(), "-o", out.to_str().unwrap(), "Model!B10==SUM(B7:B8)+B8"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (code, stdout, _) = xle_agent::cli::run(&args, &mut std::io::empty());
    assert_eq!(code, 0);
    assert!(stdout.contains("audit of the cells you wrote"), "{stdout}");
    assert!(stdout.contains("double-count"), "{stdout}");
    let args: Vec<String> = ["audit", out.to_str().unwrap()].iter().map(|s| s.to_string()).collect();
    let (code, stdout, _) = xle_agent::cli::run(&args, &mut std::io::empty());
    assert_eq!(code, 0);
    assert!(stdout.contains("Model!B10"), "{stdout}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn find_rows_with_every_term() {
    let b = model(&[]);
    let v = xle_agent::find::find(&b, &["tax".into(), "0.24".into()], Some("Model"), 10).unwrap();
    assert_eq!(v["rows_found"], json!(1), "{v:#}");
    assert_eq!(v["rows"][0]["row"], json!(3));
    // header labels come from the sheet's first text row
    let t = xle_agent::find::find_text(&v);
    assert!(t.contains("A(Item)=Tax rate"), "{t}");
    let v = xle_agent::find::find(&b, &["revenue".into()], None, 10).unwrap();
    assert!(v["rows_found"].as_u64().unwrap() >= 1);
    let v = xle_agent::find::find(&b, &["no such text".into()], Some("Model"), 10).unwrap();
    assert_eq!(v["rows_found"], json!(0));
}
