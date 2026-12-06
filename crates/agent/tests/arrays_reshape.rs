//! TEXTSPLIT, TOCOL/TOROW, WRAPROWS/WRAPCOLS, EXPAND and XLOOKUP with several lookup values:
//! computed by xle's array evaluator, spilled like Excel 365, results stored as cached values.

use serde_json::{json, Value};
use xle_agent::edit::EditSpec;
use xle_core::CellValue;

fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}

/// A1:B3 = x 1 / y (blank) / z 3; D1:D3 = z q x.
fn book() -> Vec<u8> {
    let data = [
        ("A1", json!("x")),
        ("A2", json!("y")),
        ("A3", json!("z")),
        ("B1", json!(1)),
        ("B3", json!(3)),
        ("D1", json!("z")),
        ("D2", json!("q")),
        ("D3", json!("x")),
    ];
    let edits: Vec<EditSpec> = data.iter().map(|(c, v)| edit(&format!("T!{c}"), v.clone())).collect();
    xle_agent::layout::create(&["T".into()], &edits).unwrap().1
}

/// Write one formula at T!F1 with results stored; return the F1:I4 values.
fn run(f: &str) -> (Vec<Vec<CellValue>>, Value) {
    let b = book();
    let (after, _) = xle_agent::apply(&b, &[edit("T!F1", json!(format!("={f}")))], true).unwrap();
    let (out, rep) = xle_agent::recalc(&b, &after, true).unwrap();
    let d = xle_agent::diff(&b, &out, 200).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    let mut wb = xle_core::Workbook::open(out).unwrap();
    let mut rows = vec![];
    for r in 1..=4 {
        let mut row = vec![];
        for c in ["F", "G", "H", "I"] {
            row.push(wb.get_cell("T", &format!("{c}{r}")).unwrap().value);
        }
        rows.push(row);
    }
    (rows, rep)
}

fn t(s: &str) -> CellValue {
    CellValue::String(s.into())
}
fn n(x: f64) -> CellValue {
    CellValue::Number(x)
}
fn na() -> CellValue {
    CellValue::Error("#N/A".into())
}
const E: CellValue = CellValue::Empty;

#[test]
fn textsplit() {
    let (r, _) = run(r#"TEXTSPLIT("a,b;c,d,e",",",";")"#);
    assert_eq!(r[0][..3], [t("a"), t("b"), na()], "short rows padded with #N/A");
    assert_eq!(r[1][..3], [t("c"), t("d"), t("e")]);
    let (r, _) = run(r#"TEXTSPLIT("a,,b",",",,TRUE)"#);
    assert_eq!(r[0][..3], [t("a"), t("b"), E], "ignore_empty");
    let (r, _) = run(r#"TEXTSPLIT("aXbxc","x",,,1)"#);
    assert_eq!(r[0][..3], [t("a"), t("b"), t("c")], "match_mode 1 ignores case");
    let (r, _) = run(r#"TEXTSPLIT("1-2/3",{"-","/"})"#);
    assert_eq!(r[0][..3], [t("1"), t("2"), t("3")], "several delimiters; parts stay text");
    let (r, _) = run(r#"TEXTSPLIT("a;b",",",";",FALSE,0,"")"#);
    assert_eq!((r[0][0].clone(), r[1][0].clone()), (t("a"), t("b")), "rows only");
    let (r, _) = run(r#"TEXTSPLIT("a,b","")"#);
    assert_eq!(r[0][0], CellValue::Error("#VALUE!".into()), "empty delimiter");
}

#[test]
fn tocol_torow() {
    let (r, _) = run("TOCOL(A1:B3)");
    let col: Vec<CellValue> = (0..4).map(|i| r[i][0].clone()).collect();
    assert_eq!(col, [t("x"), n(1.0), t("y"), n(0.0)], "row by row; a blank cell reads 0 as in Excel");
    let (r, _) = run("TOCOL(A1:B3,1,TRUE)");
    let col: Vec<CellValue> = (0..4).map(|i| r[i][0].clone()).collect();
    assert_eq!(col, [t("x"), t("y"), t("z"), n(1.0)], "blanks skipped, column by column");
    let (r, _) = run("TOROW(A1:B3,3)");
    assert_eq!(r[0], [t("x"), n(1.0), t("y"), t("z")]);
    let (r, _) = run("ROWS(TOCOL(A1:B3,1))");
    assert_eq!(r[0][0], n(5.0));
    let (r, _) = run("TOCOL(A1:B3,7)");
    assert_eq!(r[0][0], CellValue::Error("#VALUE!".into()));
}

#[test]
fn wraprows_wrapcols_expand() {
    let (r, _) = run("WRAPROWS(A1:A3,2)");
    assert_eq!((&r[0][..2], &r[1][..2]), (&[t("x"), t("y")][..], &[t("z"), na()][..]));
    let (r, _) = run("WRAPCOLS(A1:A3,2,0)");
    assert_eq!((&r[0][..2], &r[1][..2]), (&[t("x"), t("z")][..], &[t("y"), n(0.0)][..]));
    let (r, _) = run("WRAPROWS(A1:B3,2)");
    assert_eq!(r[0][0], CellValue::Error("#VALUE!".into()), "a 2-D array cannot be wrapped");
    let (r, _) = run("WRAPROWS(A1:A3,0)");
    assert_eq!(r[0][0], CellValue::Error("#NUM!".into()));
    let (r, _) = run(r#"EXPAND(A1:B2,3,3,"-")"#);
    assert_eq!(r[0][..3], [t("x"), n(1.0), t("-")]);
    assert_eq!(r[2][..3], [t("-"), t("-"), t("-")]);
    let (r, _) = run("EXPAND(A1:A2,3)");
    assert_eq!((r[2][0].clone(), r[0][1].clone()), (na(), E), "rows only; default pad #N/A");
    let (r, _) = run("EXPAND(A1:B2,1,2)");
    assert_eq!(r[0][0], CellValue::Error("#VALUE!".into()), "smaller than the array");
}

#[test]
fn xlookup_with_several_lookup_values() {
    let (r, _) = run(r#"XLOOKUP(D1:D3,A1:A3,B1:B3,"none")"#);
    let col: Vec<CellValue> = (0..3).map(|i| r[i][0].clone()).collect();
    assert_eq!(col, [n(3.0), t("none"), n(1.0)]);
    let (r, _) = run("XLOOKUP(D1:D3,A1:A3,B1:B3)");
    assert_eq!(r[1][0], na());
    let (r, _) = run("SUM(XLOOKUP(D1:D3,A1:A3,B1:B3,0))");
    assert_eq!(r[0][0], n(4.0));
    // Several results per lookup value (a 2-D return array) is refused, not guessed.
    let (r, rep) = run("XLOOKUP(D1:D3,A1:A3,A1:B3)");
    assert_eq!(r[0][0], E);
    assert!(rep.to_string().contains("refused") || rep.to_string().contains("not computed"), "{rep}");
}
