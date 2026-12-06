//! An error result cached as text (`t="str"`, `<v>#DIV/0!</v>`, as LibreOffice and some libraries
//! write it) matches the evaluator's error.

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
fn text_cached_error_matches_the_evaluator() {
    // J7 = AVERAGE(J3:J6) over empty cells, its #DIV/0! cached as text (t="str"), as LibreOffice
    // and some libraries write it. Before, this was "the evaluator disagrees with Excel (Excel:
    // "#DIV/0!", evaluator: "#DIV/0!")", so J7 was refused and lost its value after an edit.
    let b = book(&[edit("A1", json!("x")), edit("J7", json!("=AVERAGE(J3:J6)"))]);
    let b = patch_sheet(&b, |x| {
        let start = x.find("<c r=\"J7\"").unwrap();
        let end = start + x[start..].find("</c>").unwrap() + 4;
        format!("{}<c r=\"J7\" t=\"str\"><f>AVERAGE(J3:J6)</f><v>#DIV/0!</v></c>{}", &x[..start], &x[end..])
    });
    let cells = calc(&b, &[], &["J7"]);
    assert_eq!(cells[0]["status"], json!("verified"), "{cells:?}");
    // An edit upstream now gives J7 a value, stored by recalc.
    let (after, _) = xle_agent::apply(&b, &[edit("J3", json!(4)), edit("J4", json!(6))], true).unwrap();
    let (out, _) = xle_agent::recalc(&b, &after, true).unwrap();
    assert_eq!(Workbook::open(out).unwrap().get_cell("Sheet1", "J7").unwrap().value, CellValue::Number(5.0));
    // Text that is not an error literal still disagrees with an error.
    let b2 = patch_sheet(&b, |x| x.replace("<v>#DIV/0!</v>", "<v>n/a</v>"));
    assert_eq!(calc(&b2, &[], &["J7"])[0]["status"], json!("refused"));
}
