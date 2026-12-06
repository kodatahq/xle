//! Round 4: sign and empty-reference audit rules, the model map (`model`) and the
//! model self-check with input perturbation (`check`).

use serde_json::{json, Value};
use std::path::PathBuf;
use xle_agent::edit::EditSpec;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name)).unwrap()
}
fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}

/// A free-cash-flow model on a new sheet "Model": inputs in rows 3-6, calculations from row 8.
/// `extra` overrides or adds cells.
fn fcf(extra: &[(&str, Value)]) -> Vec<u8> {
    let mut e = vec![
        edit("A1", json!("All figures in millions USD")),
        edit("B2", json!("Q1 2025")),
        edit("C2", json!("Q2 2025")),
        edit("D2", json!("Q3 2025")),
        edit("E2", json!("Q4 2025")),
        edit("A3", json!("Revenue")),
        edit("B3:E3", json!([[100, 110, 120, 130]])),
        edit("A4", json!("EBIT Margin")),
        edit("B4:E4", json!([[0.2, 0.2, 0.2, 0.2]])),
        edit("A5", json!("Tax Rate")),
        edit("B5:E5", json!([[0.25, 0.25, 0.25, 0.25]])),
        edit("A6", json!("Capital Expenditure")),
        edit("B6:E6", json!([[5, 6, 7, 8]])),
        edit("A8", json!("EBIT")),
        edit("B8:E8", json!("=B3*B4")),
        edit("A9", json!("Tax Expense")),
        edit("B9:E9", json!("=B8*B5")),
        edit("A10", json!("NOPAT (EBIT - Tax)")),
        edit("B10:E10", json!("=B8-B9")),
        edit("A11", json!("Less: Capital Expenditure")),
        edit("B11:E11", json!("=-B6")),
        edit("A12", json!("Free Cash Flow")),
        edit("B12:E12", json!("=B10+B11")),
        edit("A14", json!("FN: Express deductions as negative values")),
    ];
    // null removes a base cell; anything else overrides or adds
    for (c, v) in extra {
        e.retain(|x| x.target != *c);
        if !v.is_null() {
            e.push(edit(c, v.clone()));
        }
    }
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
fn correct_model_has_no_sign_findings() {
    let v = audit(&fcf(&[]));
    assert_eq!(v["count"], json!(0), "{v:#}");
}

#[test]
fn deduction_positive_against_the_note() {
    // capex as a positive number although the sheet asks for deductions as negatives
    let v = audit(&fcf(&[("B11:E11", json!("=B6")), ("B12:E12", json!("=B10-B11"))]));
    let r = rules(&v);
    assert!(r.contains(&("sign-convention".into(), "Model!B11:E11".into())), "{v:#}");
    assert!(v["findings"][0]["message"].as_str().unwrap().contains("A14"), "{v:#}");
}

#[test]
fn no_sign_rule_without_a_note() {
    let v = audit(&fcf(&[("A14", json!("")), ("B11:E11", json!("=B6")), ("B12:E12", json!("=B10-B11"))]));
    assert!(!rules(&v).iter().any(|(r, _)| r == "sign-convention"), "{v:#}");
}

#[test]
fn label_that_subtracts_wins_over_the_note() {
    // Tax stored negative and added: the label "NOPAT (EBIT - Tax)" says subtract a positive tax
    let v = audit(&fcf(&[("B9:E9", json!("=-B8*B5")), ("B10:E10", json!("=B8+B9"))]));
    let r = rules(&v);
    assert!(r.contains(&("label-sign".into(), "Model!B9:E9".into())), "{v:#}");
    assert!(r.contains(&("label-sign".into(), "Model!B10:E10".into())), "{v:#}");
    // the tax row is not also told to be negative
    assert!(!r.iter().any(|(k, c)| k == "sign-convention" && c.contains("B9")), "{v:#}");
}

#[test]
fn empty_reference_inside_a_filled_row() {
    let hole = [("B6:E6", json!(null)), ("B6", json!(5)), ("D6", json!(7)), ("E6", json!(8))];
    let mut x = hole.to_vec();
    x.extend([("A13", json!("Check")), ("C13", json!("=C6*2"))]);
    let v = audit(&fcf(&x));
    assert!(rules(&v).contains(&("empty-reference".into(), "Model!C13".into())), "{v:#}");
    // a reference to an empty row is not flagged
    let v = audit(&fcf(&[("A13", json!("Ref to empty row")), ("C13", json!("=C7*2"))]));
    assert!(!rules(&v).iter().any(|(r, _)| r == "empty-reference"), "{v:#}");
}

#[test]
fn write_report_flags_sign_on_new_formulas() {
    let base = fcf(&[("B11:E11", json!(null))]);
    let (after, _) = xle_agent::apply(&base, &[edit("Model!B11:E11", json!("=B6"))], true).unwrap();
    let cells: Vec<(String, xle_core::CellRef)> =
        (2..=5).map(|c| ("Model".to_string(), xle_core::CellRef { row: 11, col: c })).collect();
    let au = xle_agent::audit::new_on_cells(&base, &after, &cells).unwrap().expect("findings");
    assert!(rules(&au).iter().any(|(r, _)| r == "sign-convention"), "{au:#}");
}

#[test]
fn model_map_lists_notes_periods_rows() {
    let b = fcf(&[("B9:E9", json!(null))]);
    let v = xle_agent::check::model(&b, Some("Model"), 100).unwrap();
    let s = &v["sheets"][0];
    assert_eq!(s["periods"]["kind"], json!("quarterly"), "{s:#}");
    assert_eq!(s["periods"]["row"], json!(2));
    let notes: Vec<&str> = s["notes"].as_array().unwrap().iter().map(|n| n["text"].as_str().unwrap()).collect();
    assert!(notes.iter().any(|n| n.contains("negative")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("millions")), "{notes:?}");
    let row = |r: u64| s["rows"].as_array().unwrap().iter().find(|x| x["row"] == json!(r)).cloned().unwrap();
    assert_eq!(row(3)["kind"], json!("inputs"));
    assert_eq!(row(8)["kind"], json!("formulas"));
    assert_eq!(row(9)["kind"], json!("empty"));
    assert_eq!(row(9)["empty"], json!(["B9:E9"]));
    assert_eq!(s["signs"]["labels_that_subtract"][0]["subtracts"], json!(["tax"]));
    // FCF is the output; the empty tax row is read by NOPAT
    let outs = s["outputs"].to_string();
    assert!(outs.contains("B12:E12"), "{outs}");
    let er = s["empty_cells_read"].to_string();
    assert!(er.contains("B9"), "{er}");
    let text = xle_agent::check::model_text(&v);
    assert!(text.contains("quarterly") && text.contains("NOPAT (EBIT - Tax)"), "{text}");
}

#[test]
fn check_perturbs_inputs_of_written_formulas() {
    let orig = fcf(&[("B9:E9", json!(null)), ("B10:E10", json!(null)), ("B12:E12", json!(null))]);
    // the agent's version: tax right, NOPAT right, but FCF typed in for Q4
    let (done, _) = xle_agent::apply(
        &orig,
        &[
            edit("Model!B9:E9", json!("=B8*B5")),
            edit("Model!B10:E10", json!("=B8-B9")),
            edit("Model!B12:D12", json!("=B10+B11")),
            edit("Model!E12", json!("=17.5+0")),
        ],
        true,
    )
    .unwrap();
    let v = xle_agent::check::check(&done, Some(&orig), None, 60).unwrap();
    assert_eq!(v["scope"], json!("formulas written since the original file"));
    assert!(v["sensitivity"]["inputs_tested"].as_u64().unwrap() >= 8, "{v:#}");
    // NOPAT rises with revenue and margin, falls with the tax rate
    let nopat = v["results"].as_array().unwrap().iter().find(|r| r["label"] == json!("NOPAT (EBIT - Tax)")).unwrap();
    let dir = |name: &str| {
        nopat["moved_by"].as_array().unwrap().iter().find(|d| d["input"] == json!(name)).map(|d| d["direction"].clone())
    };
    assert_eq!(dir("Revenue"), Some(json!("+")), "{nopat:#}");
    assert_eq!(dir("Tax Rate"), Some(json!("-")), "{nopat:#}");
    // the typed-in Q4 result moves with nothing
    let nm = v["not_moving"].to_string();
    assert!(nm.contains("E12"), "{v:#}");
    assert!(v["direction_warnings"].as_array().unwrap().is_empty(), "{v:#}");
    let t = xle_agent::check::check_text(&v);
    assert!(t.contains("DOES NOT MOVE") && t.contains("input test"), "{t}");
}

#[test]
fn check_warns_when_a_cost_raises_profit() {
    let orig = fcf(&[("B12:E12", json!(null))]);
    // capex subtracted twice over: FCF = NOPAT - (-capex) rises with capex
    let (done, _) = xle_agent::apply(&orig, &[edit("Model!B12:E12", json!("=B10-B11"))], true).unwrap();
    let v = xle_agent::check::check(&done, Some(&orig), None, 60).unwrap();
    let w = v["direction_warnings"].to_string();
    assert!(w.contains("Free Cash Flow") && w.contains("Capital Expenditure"), "{v:#}");
}

#[test]
fn check_without_since_tests_outputs() {
    let v = xle_agent::check::check(&fcf(&[]), None, Some("Model"), 60).unwrap();
    assert_eq!(v["scope"], json!("the model's outputs"));
    let fcf_row = v["results"].as_array().unwrap().iter().find(|r| r["label"] == json!("Free Cash Flow")).unwrap();
    assert!(fcf_row["moved_by"].as_array().unwrap().len() >= 4, "{fcf_row:#}");
}

#[test]
fn cli_model_and_check() {
    let dir = std::env::temp_dir().join(format!("xle-r4-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let orig = dir.join("in.xlsx");
    let out = dir.join("out.xlsx");
    std::fs::write(&orig, fcf(&[("B11:E11", json!(null))])).unwrap();
    let xle = env!("CARGO_BIN_EXE_xle");
    let run = |args: &[&str]| {
        let o = std::process::Command::new(xle).args(args).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    let m = run(&["model", orig.to_str().unwrap(), "Model"]);
    assert!(m.contains("notes") && m.contains("Less: Capital Expenditure: empty B11:E11"), "{m}");
    let w = run(&["set", orig.to_str().unwrap(), "-o", out.to_str().unwrap(), "Model!B11:E11==B6"]);
    assert!(w.contains("sign-convention") && w.contains("make it negative"), "{w}");
    assert!(w.contains("next, when the model is complete: xle check"), "{w}");
    let c = run(&["check", out.to_str().unwrap(), "--since", orig.to_str().unwrap()]);
    assert!(c.contains("sign-convention") && c.contains("input test"), "{c}");
    let j: Value =
        serde_json::from_str(&run(&["check", out.to_str().unwrap(), "--since", orig.to_str().unwrap(), "--json"]))
            .unwrap();
    assert!(j["results"].as_array().is_some_and(|a| !a.is_empty()));
    let _ = std::fs::remove_dir_all(&dir);
}
