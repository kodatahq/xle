//! Insert > Link: web, mail and in-workbook links on cells; replace, remove, refusals.

use serde_json::{json, Value};
use xle_agent::edit::EditSpec;
use xle_core::{CellValue, Workbook};

fn book() -> Vec<u8> {
    let e = |c: &str, v: Value| EditSpec { target: c.into(), sheet: None, value: v, style: None };
    let (_, b, _) = xle_agent::layout::create(
        &["Index".into(), "Data 2026".into()],
        &[e("Index!A1", json!("Contents")), e("'Data 2026'!A1", json!(5)), e("Index!B3", json!("=1+1"))],
    )
    .unwrap();
    xle_agent::call("define_name", &[&b], &json!({"name": "Start", "refers_to": "'Data 2026'!A1"}))
        .unwrap()
        .bytes
        .unwrap()
}

fn link(bytes: &[u8], args: Value) -> Result<(Vec<u8>, Value), String> {
    xle_agent::call("link", &[bytes], &args).map(|r| (r.bytes.unwrap(), r.json)).map_err(|e| e.0)
}

fn sheet1(bytes: &[u8]) -> String {
    String::from_utf8(Workbook::open(bytes.to_vec()).unwrap().read_part("xl/worksheets/sheet1.xml").unwrap().unwrap())
        .unwrap()
}

fn rels1(bytes: &[u8]) -> Option<String> {
    Workbook::open(bytes.to_vec())
        .unwrap()
        .read_part("xl/worksheets/_rels/sheet1.xml.rels")
        .unwrap()
        .map(|x| String::from_utf8(x).unwrap())
}

#[test]
fn web_mail_and_place_links() {
    let b0 = book();
    let (b1, rep) = link(
        &b0,
        json!({"links": [
            {"cell": "Index!A2", "target": "https://example.com/q3", "text": "Q3 report", "tooltip": "Opens the site"},
            {"cell": "Index!A3", "target": "mailto:finance@example.com"},
            {"cell": "Index!A4", "target": "#'Data 2026'!A1", "text": "Data"},
            {"cell": "Index!A5", "target": "Start"},
        ]}),
    )
    .unwrap();
    assert_eq!(rep["links"].as_array().unwrap().len(), 4);
    let x = sheet1(&b1);
    assert!(x.contains("<hyperlink ref=\"A2\" r:id=\"") && x.contains("tooltip=\"Opens the site\""), "{x}");
    assert!(x.contains("<hyperlink ref=\"A4\" location=\"'Data 2026'!A1\"/>"), "{x}");
    assert!(x.contains("<hyperlink ref=\"A5\" location=\"Start\"/>"), "{x}");
    let r = rels1(&b1).unwrap();
    assert!(r.contains("Target=\"https://example.com/q3\" TargetMode=\"External\""), "{r}");
    assert!(r.contains("Target=\"mailto:finance@example.com\""), "{r}");
    let mut wb = Workbook::open(b1.clone()).unwrap();
    assert_eq!(wb.get_cell("Index", "A2").unwrap().value, CellValue::String("Q3 report".into()));
    assert_eq!(wb.get_cell("Index", "A3").unwrap().value, CellValue::String("mailto:finance@example.com".into()));
    // Styled as a link.
    let st = xle_agent::call("read", &[&b1], &json!({"target": "Index!A2", "styles": true})).unwrap();
    assert!(st.text.contains("underline") && st.text.contains("#0563C1"), "{}", st.text);
    let d = xle_agent::diff::diff_allow(&b0, &b1, 0, &["hyperlinks".into()]).unwrap();
    assert!(d["verdict"].as_str().unwrap().contains("Nothing else changed"), "{d}");
    // features lists them.
    let f = xle_agent::call("features", &[&b1], &json!({"only": ["links"]})).unwrap();
    assert!(
        f.text.contains("link A2; target: https://example.com/q3")
            && f.text.contains("link A4; location: 'Data 2026'!A1"),
        "{}",
        f.text
    );

    // Replace: one hyperlink element and one relationship remain for A2.
    let (b2, rep) = link(&b1, json!({"cell": "Index!A2", "target": "www.example.org"})).unwrap();
    assert_eq!(rep["links"][0]["replaced"], json!(true));
    let x = sheet1(&b2);
    assert_eq!(x.matches("ref=\"A2\"").count(), 1);
    assert!(!rels1(&b2).unwrap().contains("example.com/q3"));
    assert!(rels1(&b2).unwrap().contains("https://www.example.org"));
    // The cell text stays (only text= changes it).
    assert_eq!(
        Workbook::open(b2.clone()).unwrap().get_cell("Index", "A2").unwrap().value,
        CellValue::String("Q3 report".into())
    );

    // Remove all: no <hyperlinks>, no rels part left.
    let (b3, _) = link(&b2, json!({"links": [{"cell": "Index!A2"}, {"cell": "Index!A3"}, {"cell": "Index!A4"}, {"cell": "Index!A5"}], "remove": true})).unwrap();
    assert!(!sheet1(&b3).contains("hyperlink"));
    assert!(rels1(&b3).is_none());
}

#[test]
fn refusals() {
    let b = book();
    assert!(link(&b, json!({"cell": "Index!A2", "target": "somewhere"})).unwrap_err().contains("web address"));
    assert!(link(&b, json!({"cell": "Index!A2", "target": "https://a b"})).unwrap_err().contains("spaces"));
    assert!(link(&b, json!({"cell": "Index!A2", "target": "Nope!A1"})).unwrap_err().contains("no sheet"));
    assert!(link(&b, json!({"cell": "Index!A2:B3", "target": "https://x.org"})).is_err());
    assert!(link(&b, json!({"cell": "Index!B3", "target": "https://x.org", "text": "x"}))
        .unwrap_err()
        .contains("formula"));
    assert!(link(&b, json!({"cell": "Index!A9", "remove": true})).unwrap_err().contains("no hyperlink"));
    // A formula cell keeps its formula when no text is given.
    let (b2, _) = link(&b, json!({"cell": "Index!B3", "target": "https://x.org", "style": false})).unwrap();
    assert_eq!(Workbook::open(b2).unwrap().get_cell("Index", "B3").unwrap().formula.as_deref(), Some("1+1"));
}

#[test]
fn corpus_sheet_with_links() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/.cache/gov_us_eia_steo.xlsx");
    let Ok(b) = std::fs::read(p) else { return };
    let before = xle_agent::call("features", &[&b], &json!({"only": ["links"]})).unwrap().text.matches("link ").count();
    let (b2, _) = link(&b, json!({"cell": "Contents!Z1", "target": "https://www.eia.gov/outlooks/steo/"})).unwrap();
    let after = xle_agent::call("features", &[&b2], &json!({"only": ["links"]})).unwrap().text.matches("link ").count();
    assert_eq!(after, before + 1);
    let d = xle_agent::diff::diff_allow(&b, &b2, 0, &["hyperlinks".into()]).unwrap();
    assert!(d["verdict"].as_str().unwrap().contains("Nothing else changed"), "{d}");
}
