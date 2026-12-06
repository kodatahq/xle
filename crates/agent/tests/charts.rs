//! Charts from ranges.

use serde_json::{json, Value};
use std::path::PathBuf;

fn check(before: &[u8], after: &[u8], rep: &Value) -> Value {
    let allow: Vec<String> =
        rep["settings_changed"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    xle_agent::diff::diff_allow(before, after, 10, &allow).unwrap()
}
fn book() -> Vec<u8> {
    let e = xle_agent::edit::EditSpec {
        target: "Sales!A1:C5".into(),
        sheet: None,
        value: json!([["Month", "North", "South"], ["Jan", 10, 7], ["Feb", 12, 9], ["Mar", 9, 11], ["Apr", 14, 12]]),
        style: None,
    };
    xle_agent::layout::create(&["Sales".into(), "Dash".into()], &[e]).unwrap().1
}

#[test]
fn every_chart_type_is_written_and_read_back() {
    let b = book();
    for t in ["column", "bar", "line", "pie", "scatter"] {
        let r = xle_agent::call(
            "chart",
            &[&b],
            &json!({"type": t, "data": "Sales!A1:C5", "title": format!("By month {t}")}),
        )
        .unwrap();
        let out = r.bytes.clone().unwrap();
        let d = check(&b, &out, &r.json);
        assert_eq!(d["lossless"], true, "{t}: {}", d["verdict"]);
        assert!(
            d["verdict"]
                .as_str()
                .unwrap()
                .contains("Parts added: chart xl/charts/chart1.xml; drawing xl/drawings/drawing1.xml"),
            "{}",
            d["verdict"]
        );
        // A plain file-to-file diff lists the added chart as an addition, not as damage.
        let plain = xle_agent::diff(&b, &out, 5).unwrap();
        assert_eq!(plain["lossless"], true, "{}", plain["verdict"]);
        assert!(plain["verdict"].as_str().unwrap().contains("chart xl/charts/chart1.xml"), "{}", plain["verdict"]);
        let f = xle_agent::features::features(&out, None, &["charts".into()]).unwrap().to_string();
        assert!(f.contains(&format!("By month {t}")), "{t}: {f}");
        assert!(f.contains("$B$2:$B$5"), "{t}: {f}");
    }
}

#[test]
fn second_chart_goes_into_the_same_drawing_and_on_another_sheet() {
    let b = book();
    let r1 = xle_agent::call("chart", &[&b], &json!({"data": "Sales!A1:C5"})).unwrap();
    let b1 = r1.bytes.unwrap();
    let r2 =
        xle_agent::call("chart", &[&b1], &json!({"type": "pie", "data": "Sales!A1:B5", "at": "Sales!E20"})).unwrap();
    let b2 = r2.bytes.clone().unwrap();
    let d = check(&b1, &b2, &r2.json);
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(
        d["verdict"].as_str().unwrap().contains("1 chart(s) appended")
            || d["other_changes"].to_string().contains("1 chart(s) appended"),
        "{d}"
    );
    let r3 =
        xle_agent::call("chart", &[&b2], &json!({"data": "Sales!A1:C5", "at": "Dash!B2", "size": "10x20"})).unwrap();
    assert!(r3.text.contains("Dash!B2:L22"), "{}", r3.text);
    let mut wb = xle_core::Workbook::open(r3.bytes.unwrap()).unwrap();
    assert_eq!(wb.part_names().iter().filter(|p| p.starts_with("xl/charts/chart")).count(), 3);
    assert!(wb.read_part("xl/drawings/drawing2.xml").unwrap().is_some());
}

#[test]
fn refusals() {
    let b = book();
    assert!(xle_agent::call("chart", &[&b], &json!({"data": "Sales!A1:A5"}))
        .err()
        .unwrap()
        .to_string()
        .contains("no numbers"));
    assert!(xle_agent::call("chart", &[&b], &json!({"data": "Sales!A1:C5", "type": "radar"})).is_err());
    let cs = std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/WithChartSheet.xlsx"))
        .unwrap();
    let names = xle_core::Workbook::open(cs.clone())
        .unwrap()
        .sheets()
        .iter()
        .filter(|s| s.kind == xle_core::SheetKind::Chartsheet)
        .map(|s| s.name.clone())
        .collect::<Vec<_>>();
    if let Some(n) = names.first() {
        let e = xle_agent::call("chart", &[&cs], &json!({"data": "Sheet1!A1:C5", "at": format!("'{n}'!A1")}));
        assert!(e.is_err());
    }
}

#[test]
fn sheet_without_relationships_namespace_gets_it_declared() {
    use std::io::{Cursor, Read, Write};
    let b = book();
    // Rewrite the sheet with a prefixed root and no xmlns:r, as some producers do.
    let mut z = zip::ZipArchive::new(Cursor::new(b.clone())).unwrap();
    let mut w = zip::ZipWriter::new(Cursor::new(vec![]));
    for i in 0..z.len() {
        let mut e = z.by_index(i).unwrap();
        let n = e.name().unwrap().to_string();
        let mut data = vec![];
        e.read_to_end(&mut data).unwrap();
        if n == "xl/worksheets/sheet1.xml" {
            data = String::from_utf8(data)
                .unwrap()
                .replace(r#" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#, "")
                .into_bytes();
        }
        w.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(&data).unwrap();
    }
    let b = w.finish().unwrap().into_inner();
    let r = xle_agent::call("chart", &[&b], &json!({"data": "Sales!A1:C5"})).unwrap();
    let out = r.bytes.clone().unwrap();
    assert_eq!(check(&b, &out, &r.json)["lossless"], true);
    let mut wb = xle_core::Workbook::open(out).unwrap();
    let x = String::from_utf8(wb.read_part("xl/worksheets/sheet1.xml").unwrap().unwrap()).unwrap();
    assert!(
        x.contains(r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#)
            && x.contains("<drawing r:id="),
        "{x}"
    );
}
