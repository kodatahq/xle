//! Round 5: stale cached values dropped after an edit, `unmerge --fill`, `set --as-values`,
//! type notes on written values.

use serde_json::{json, Value};
use xle_agent::edit::EditSpec;
use xle_core::{CellValue, Workbook};

fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}

/// A1:A3 numbers, A4 = SUM(A1:A3) with a cached result 6.
fn book() -> Vec<u8> {
    let (_, b, _) = xle_agent::layout::create(
        &[],
        &[
            edit("A1", json!(1)),
            edit("A2", json!(2)),
            edit("A3", json!(3)),
            edit("A4", json!("=SUM(A1:A3)")),
            edit("B1", json!("=A4*2")),
        ],
    )
    .unwrap();
    xle_agent::recalc(&b, &b, true).unwrap().0
}

fn cached(b: &[u8], cell: &str) -> CellValue {
    Workbook::open(b.to_vec()).unwrap().get_cell("Sheet1", cell).unwrap().value
}

#[test]
fn stale_dependents_lose_their_cached_value() {
    let b = book();
    assert_eq!(cached(&b, "A4"), CellValue::Number(6.0));
    let (after, _) = xle_agent::apply(&b, &[edit("A2", json!(20))], true).unwrap();
    assert_eq!(cached(&after, "A4"), CellValue::Number(6.0)); // apply alone keeps it
    let (cleared, cells) = xle_agent::calc::clear_stale(&b, &after).unwrap();
    assert_eq!(cells, vec!["Sheet1!B1".to_string(), "Sheet1!A4".to_string()]);
    assert_eq!(cached(&cleared, "A4"), CellValue::Empty);
    assert_eq!(cached(&cleared, "B1"), CellValue::Empty);
    // Formulas kept.
    let w = Workbook::open(cleared.clone()).unwrap().get_cell("Sheet1", "A4").unwrap();
    assert_eq!(w.formula.as_deref(), Some("SUM(A1:A3)"));
    // An edit nothing reads changes nothing.
    let (after2, _) = xle_agent::apply(&b, &[edit("C9", json!(1))], true).unwrap();
    assert!(xle_agent::calc::clear_stale(&b, &after2).unwrap().1.is_empty());
}

#[test]
fn as_values_stores_results() {
    let b = book();
    let (after, _) =
        xle_agent::apply(&b, &[edit("C1:C3", json!("=A1*10")), edit("D1", json!("=UPPER(\"ab\")"))], true).unwrap();
    let (out, done) = xle_agent::calc::formulas_to_values(&b, &after).unwrap();
    assert_eq!(done.len(), 4);
    let w = Workbook::open(out).unwrap().get_cell("Sheet1", "C3").unwrap();
    assert_eq!((w.formula, w.value), (None, CellValue::Number(30.0)));
    assert_eq!(
        cached(&xle_agent::calc::formulas_to_values(&b, &after).unwrap().0, "D1"),
        CellValue::String("AB".into())
    );
    // Volatile: refused, nothing written.
    let (after, _) = xle_agent::apply(&b, &[edit("C1", json!("=NOW()"))], true).unwrap();
    assert!(xle_agent::calc::formulas_to_values(&b, &after).unwrap_err().to_string().contains("volatile"));
}

#[test]
fn unmerge_fill_copies_the_top_left_value() {
    let b = book();
    let (m, _) = xle_agent::apply(&b, &[edit("E1", json!("North")), edit("F1", json!("=A1"))], true).unwrap();
    let (m, _) =
        xle_agent::layout::merge(&m, &["Sheet1!E1:E3".into(), "Sheet1!F1:F2".into()], None, false, false, false)
            .unwrap();
    let (u, rep) = xle_agent::layout::merge_opts(&m, &["Sheet1!E1:F3".into()], None, true, false, false, true).unwrap();
    assert_eq!(rep["cells_set"], json!(3));
    assert_eq!(cached(&u, "E3"), CellValue::String("North".into()));
    let w = Workbook::open(u).unwrap().get_cell("Sheet1", "F2").unwrap();
    assert_eq!(w.formula.as_deref(), Some("F1"));
}

#[test]
fn type_notes() {
    let b = book();
    let (_, rep) =
        xle_agent::apply(&b, &[edit("C1", json!("12%")), edit("C2", json!("007")), edit("C3", json!("abc"))], true)
            .unwrap();
    let notes = rep["notes"].to_string();
    assert!(notes.contains("1 cell(s) got text that looks like a number") && notes.contains("C1"), "{notes}");
    let (_, rep) = xle_agent::apply(&b, &[edit("C1", json!("'12%"))], true).unwrap();
    assert!(rep.get("notes").is_none());
}

#[test]
fn sort_moves_whole_rows() {
    let (_, b, _) = xle_agent::layout::create(
        &[],
        &[
            edit("A1", json!("Name")),
            edit("B1", json!("Qty")),
            edit("A2", json!("pear")),
            edit("B2", json!(3)),
            edit("A3", json!("Apple")),
            edit("B3", json!(10)),
            edit("A4", json!("fig")),
            edit("A5", json!("kiwi")),
            edit("B5", json!(1)),
            edit("C2:C5", json!("=B2*2")),
        ],
    )
    .unwrap();
    let (out, rep) = xle_agent::sort::sort(&b, "Sheet1!A1:C5", None, "Qty:desc", false, true).unwrap();
    assert_eq!(rep["rows_moved"], json!(4));
    let mut w = Workbook::open(out).unwrap();
    let col = |w: &mut Workbook, c: &str| -> Vec<CellValue> {
        (1..=5).map(|r| w.get_cell("Sheet1", &format!("{c}{r}")).unwrap().value).collect()
    };
    assert_eq!(
        col(&mut w, "A"),
        ["Name", "Apple", "pear", "kiwi", "fig"].iter().map(|s| CellValue::String(s.to_string())).collect::<Vec<_>>()
    );
    // Blank key last; the formula moved with its row and still reads its own row.
    assert_eq!(w.get_cell("Sheet1", "C2").unwrap().formula.as_deref(), Some("B2*2"));
    // Without --header a text first row that moves is reported.
    let (_, rep) = xle_agent::sort::sort(&b, "Sheet1!A1:C5", None, "A", false, false).unwrap();
    assert!(rep["notes"].to_string().contains("--header"));
}
