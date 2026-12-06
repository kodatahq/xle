//! Blank cells saved with a type (`<c t="n"/>`, as some non-Excel writers do) are blank to the
//! evaluator, as they are to Excel.

use serde_json::{json, Value};
use std::io::{Read, Write};
use xle_agent::edit::EditSpec;
use xle_core::{CellValue, Workbook};

fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}

fn book(edits: &[EditSpec]) -> Vec<u8> {
    xle_agent::layout::create(&[], edits).unwrap().1
}

/// Rewrite the first worksheet's XML.
fn patch_sheet(bytes: &[u8], f: impl Fn(String) -> String) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for i in 0..z.len() {
        let mut e = z.by_index(i).unwrap();
        let name = e.name().unwrap().to_string();
        let mut data = vec![];
        e.read_to_end(&mut data).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let x = f(String::from_utf8(data).unwrap());
            assert!(x.contains("<c r=\"A1\""), "fixture XML: {x}");
            data = x.into_bytes();
        }
        w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(&data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn calc(bytes: &[u8], edits: &[EditSpec], targets: &[&str]) -> Vec<Value> {
    let t: Vec<String> = targets.iter().map(|s| s.to_string()).collect();
    let v = xle_agent::calc(bytes, edits, &t, None, 200).unwrap();
    v["cells"].as_array().unwrap().clone()
}

#[test]
fn typed_blank_cells_are_blank() {
    // A1 is a placeholder, then saved as <c r="A1" t="n"/> (a typed cell with no value), the way
    // some non-Excel writers save empty formatted cells. Excel reads it as blank.
    let b = book(&[edit("A1", json!(0)), edit("B1", json!(20000)), edit("A2", json!("x"))]);
    let b = patch_sheet(&b, |x| {
        let start = x.find("<c r=\"A1\"").unwrap();
        let end = start + x[start..].find("</c>").unwrap() + 4;
        format!("{}<c r=\"A1\" t=\"n\"/>{}", &x[..start], &x[end..])
    });
    assert_eq!(Workbook::open(b.clone()).unwrap().get_cell("Sheet1", "A1").unwrap().value, CellValue::Empty);
    let cells = calc(
        &b,
        &[
            edit("C1", json!("=ISBLANK(A1)")),
            edit("C2", json!("=IF(A1<>\"\",A1,B1)")),
            edit("C3", json!("=COUNTBLANK(A1:A3)")),
            edit("C4", json!("=A1=\"\"")),
            edit("C5", json!("=SUMPRODUCT(--(A1:A2=\"\"))")),
        ],
        &["C1", "C2", "C3", "C4", "C5"],
    );
    let vals: Vec<&Value> = cells.iter().map(|c| &c["value"]).collect();
    assert_eq!(vals, [&json!(true), &json!(20000), &json!(2), &json!(true), &json!(1)], "{cells:?}");
    for c in &cells {
        assert_eq!(c["status"], json!("computed"), "{c}");
    }
}
