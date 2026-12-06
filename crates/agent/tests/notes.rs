//! Cell notes (Review > New Note): add, replace, remove; parts created and cleaned up; existing
//! comments, VML and threaded comments respected.

use serde_json::{json, Value};
use xle_agent::edit::EditSpec;
use xle_core::{CellRef, Workbook};

fn book() -> Vec<u8> {
    let e = |c: &str, v: Value| EditSpec { target: c.into(), sheet: None, value: v, style: None };
    xle_agent::layout::create(
        &["Data".into(), "Other".into()],
        &[e("Data!A1", json!("Region")), e("Data!B2", json!(5))],
    )
    .unwrap()
    .1
}

fn note(bytes: &[u8], args: Value) -> Result<(Vec<u8>, Value), String> {
    xle_agent::call("note", &[bytes], &args).map(|r| (r.bytes.unwrap(), r.json)).map_err(|e| e.0)
}

fn notes(bytes: &[u8], sheet: &str) -> Vec<(String, String, String)> {
    let mut wb = Workbook::open(bytes.to_vec()).unwrap();
    wb.notes(sheet).unwrap().into_iter().map(|(c, a, t)| (c.to_a1(), a, t)).collect()
}

fn parts(bytes: &[u8]) -> Vec<String> {
    Workbook::open(bytes.to_vec()).unwrap().part_names()
}

fn lossless(before: &[u8], after: &[u8]) -> Value {
    xle_agent::diff::diff_allow(before, after, 0, &["legacyDrawing".into(), "notes".into()]).unwrap()
}

fn cell(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

#[test]
fn add_replace_remove_round_trip() {
    let b0 = book();
    let (b1, rep) = note(
        &b0,
        json!({"notes": [{"cell": "Data!B2", "text": "Source: 2024 audit"}, {"cell": "Data!A1", "text": "a < b & c"}], "author": "Analyst"}),
    )
    .unwrap();
    assert_eq!(rep["cell_notes"].as_array().unwrap().len(), 2);
    // Stored in row, then column order.
    assert_eq!(
        notes(&b1, "Data"),
        vec![
            ("A1".into(), "Analyst".into(), "a < b & c".into()),
            ("B2".into(), "Analyst".into(), "Source: 2024 audit".into())
        ]
    );
    let p = parts(&b1);
    assert!(p.iter().any(|n| n == "xl/comments1.xml"), "{p:?}");
    assert!(p.iter().any(|n| n == "xl/drawings/vmlDrawing1.vml"), "{p:?}");
    let d = lossless(&b0, &b1);
    assert_eq!(d["lossless"], json!(true), "{d}");
    // Cell values are untouched.
    let mut wb = Workbook::open(b1.clone()).unwrap();
    assert_eq!(wb.get_cell("Data", "B2").unwrap().value, xle_core::CellValue::Number(5.0));
    let sx = String::from_utf8(wb.read_part("xl/worksheets/sheet1.xml").unwrap().unwrap()).unwrap();
    assert!(sx.contains("<legacyDrawing r:id="), "{sx}");
    let vml = String::from_utf8(wb.read_part("xl/drawings/vmlDrawing1.vml").unwrap().unwrap()).unwrap();
    assert_eq!(vml.matches("ObjectType=\"Note\"").count(), 2);
    assert!(vml.contains("<x:Row>1</x:Row><x:Column>1</x:Column>"), "{vml}");

    // Replace: new text and a new author, same shape.
    let (b2, rep) = note(&b1, json!({"cell": "Data!B2", "text": "Checked", "author": "Reviewer"})).unwrap();
    assert_eq!(rep["cell_notes"][0]["before"], "Source: 2024 audit");
    assert_eq!(notes(&b2, "Data")[1], ("B2".into(), "Reviewer".into(), "Checked".into()));
    let vml2 = Workbook::open(b2.clone()).unwrap().read_part("xl/drawings/vmlDrawing1.vml").unwrap().unwrap();
    assert_eq!(String::from_utf8(vml2).unwrap(), vml);

    // Remove one, then the last: every added part and entry goes, giving back the original.
    let (b3, _) = note(&b2, json!({"cell": "Data!A1", "remove": true})).unwrap();
    assert_eq!(notes(&b3, "Data").len(), 1);
    let (b4, _) = note(&b3, json!({"cell": "Data!B2", "remove": true})).unwrap();
    assert!(notes(&b4, "Data").is_empty());
    let d = xle_agent::diff::diff(&b0, &b4, 0).unwrap();
    assert!(d["verdict"].as_str().unwrap().contains("Nothing else changed"), "{d}");
    assert_eq!(parts(&b4), parts(&b0));
    assert!(note(&b4, json!({"cell": "Data!B2", "remove": true})).unwrap_err().contains("no note"));
}

#[test]
fn second_sheet_gets_its_own_parts_and_shape_ids() {
    let (b1, _) = note(&book(), json!({"cell": "Data!B2", "text": "one"})).unwrap();
    let (b2, _) = note(&b1, json!({"cell": "C3", "sheet": "Other", "text": "two"})).unwrap();
    assert_eq!(notes(&b2, "Other"), vec![("C3".into(), "xle".into(), "two".into())]);
    let mut wb = Workbook::open(b2).unwrap();
    let v1 = String::from_utf8(wb.read_part("xl/drawings/vmlDrawing1.vml").unwrap().unwrap()).unwrap();
    let v2 = String::from_utf8(wb.read_part("xl/drawings/vmlDrawing2.vml").unwrap().unwrap()).unwrap();
    assert!(v1.contains("data=\"1\"") && v1.contains("_x0000_s1025"), "{v1}");
    assert!(v2.contains("data=\"2\"") && v2.contains("_x0000_s2049"), "{v2}");
}

#[test]
fn bad_input_is_refused() {
    assert!(note(&book(), json!({"cell": "Data!B2:C3", "text": "x"})).is_err());
    assert!(note(&book(), json!({"cell": "Nope!B2", "text": "x"})).unwrap_err().contains("no sheet"));
    assert!(note(&book(), json!({"cell": "Data!B2", "text": "  "})).unwrap_err().contains("empty"));
    assert!(note(&book(), json!({"cell": "Data!B2"})).is_err());
}

fn corpus(name: &str) -> Option<Vec<u8>> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/.cache").join(name)).ok()
}

#[test]
fn existing_comments_and_threaded_comments() {
    // A file with legacy comments: a new note joins them, an old one can be replaced.
    if let Some(b) = corpus("poi_comments.xlsx") {
        let before = notes(&b, "Sheet1");
        let (b2, _) = note(
            &b,
            json!({"notes": [{"cell": "Sheet1!A1", "text": "replaced"}, {"cell": "Sheet1!D9", "text": "new"}]}),
        )
        .unwrap();
        let after = notes(&b2, "Sheet1");
        assert_eq!(after.len(), before.len() + 1);
        assert_eq!(after.iter().find(|n| n.0 == "A1").unwrap().2, "replaced");
        assert_eq!(after.iter().find(|n| n.0 == "D9").unwrap().2, "new");
        assert_eq!(lossless(&b, &b2)["lossless"], json!(true));
        // Exactly one new VML shape.
        let count = |x: &[u8]| {
            let mut wb = Workbook::open(x.to_vec()).unwrap();
            let v = wb.read_part("xl/drawings/vmlDrawing1.vml").unwrap().unwrap();
            String::from_utf8_lossy(&v).matches("<v:shape ").count()
        };
        assert_eq!(count(&b2), count(&b) + 1);
    }
    // A threaded comment (a conversation) is not overwritten by a note.
    if let Some(b) = corpus("poi_lo_sparklines.xlsx") {
        let e = note(&b, json!({"cell": "'Basic features'!B25", "text": "x"})).unwrap_err();
        assert!(e.contains("threaded comment"), "{e}");
        let (b2, _) = note(&b, json!({"cell": "'Basic features'!C3", "text": "fine"})).unwrap();
        assert!(notes(&b2, "Basic features").iter().any(|n| n.0 == "C3"));
        let mut wb = Workbook::open(b2).unwrap();
        assert!(wb.read_part("xl/threadedComments/threadedComment1.xml").unwrap().is_some());
        let _ = cell("A1");
    }
}
