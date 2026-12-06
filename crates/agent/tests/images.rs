//! Insert > Pictures: new drawing or an existing one, sizes, alt text, features, refusals.

use serde_json::{json, Value};
use xle_agent::edit::EditSpec;
use xle_core::Workbook;

/// A w x h PNG (uncompressed deflate blocks; no extra crates).
fn png(w: u32, h: u32) -> Vec<u8> {
    let row: Vec<u8> = std::iter::once(0u8).chain([10u8, 20, 30].repeat(w as usize)).collect();
    let raw: Vec<u8> = row.repeat(h as usize);
    let crc = |data: &[u8]| {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    };
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, blk) in blocks.iter().enumerate() {
        z.push(if i + 1 == blocks.len() { 1 } else { 0 });
        let n = blk.len() as u16;
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(!n).to_le_bytes());
        z.extend_from_slice(blk);
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let chunk = |kind: &[u8], data: &[u8]| {
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend_from_slice(kind);
        c.extend_from_slice(data);
        let mut kd = kind.to_vec();
        kd.extend_from_slice(data);
        c.extend_from_slice(&crc(&kd).to_be_bytes());
        c
    };
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &ihdr));
    out.extend(chunk(b"IDAT", &z));
    out.extend(chunk(b"IEND", b""));
    out
}

fn book() -> Vec<u8> {
    let e = |c: &str, v: Value| EditSpec { target: c.into(), sheet: None, value: v, style: None };
    xle_agent::layout::create(
        &["Report".into(), "Data".into()],
        &[e("Data!A1:B3", json!([["k", "v"], ["a", 1], ["b", 2]]))],
    )
    .unwrap()
    .1
}

fn image(bytes: &[u8], pic: &[u8], args: Value) -> Result<(Vec<u8>, Value), String> {
    xle_agent::call("image", &[bytes, pic], &args).map(|r| (r.bytes.unwrap(), r.json)).map_err(|e| e.0)
}

fn lossless(a: &[u8], b: &[u8]) -> Value {
    xle_agent::diff::diff_allow(a, b, 0, &["drawing".into()]).unwrap()
}

#[test]
fn picture_on_a_sheet_without_drawing_then_with_one() {
    let b0 = book();
    let (b1, rep) = image(&b0, &png(300, 100), json!({"at": "Report!B2", "alt": "Logo"})).unwrap();
    assert_eq!(rep["image"]["width"], 300);
    assert_eq!(rep["image"]["height"], 100);
    let d = lossless(&b0, &b1);
    assert_eq!(d["lossless"], json!(true), "{d}");
    let mut wb = Workbook::open(b1.clone()).unwrap();
    let parts = wb.part_names();
    assert!(
        parts.contains(&"xl/media/image1.png".to_string()) && parts.contains(&"xl/drawings/drawing1.xml".to_string()),
        "{parts:?}"
    );
    let dx = String::from_utf8(wb.read_part("xl/drawings/drawing1.xml").unwrap().unwrap()).unwrap();
    assert!(dx.contains("<xdr:col>1</xdr:col>") && dx.contains("<xdr:row>1</xdr:row>"), "{dx}");
    assert!(dx.contains(&format!("cx=\"{}\" cy=\"{}\"", 300 * 9525, 100 * 9525)), "{dx}");
    assert!(dx.contains("descr=\"Logo\""), "{dx}");
    let sx = String::from_utf8(wb.read_part("xl/worksheets/sheet1.xml").unwrap().unwrap()).unwrap();
    assert!(sx.contains("<drawing r:id="), "{sx}");
    // A second picture with only a width keeps proportions and joins the same drawing.
    let (b2, rep) =
        image(&b1, &png(300, 100), json!({"at": "E10", "sheet": "Report", "width": 150, "name": "Small"})).unwrap();
    assert_eq!((rep["image"]["width"].as_u64(), rep["image"]["height"].as_u64()), (Some(150), Some(50)));
    assert_eq!(lossless(&b1, &b2)["lossless"], json!(true));
    let f = xle_agent::call("features", &[&b2], &json!({"only": ["images"]})).unwrap();
    assert!(
        f.text.contains("picture \"Picture 2\" at B2, 300x100 px, alt \"Logo\" (xl/media/image1.png)"),
        "{}",
        f.text
    );
    assert!(f.text.contains("picture \"Small\" at E10, 150x50 px (xl/media/image2.png)"), "{}", f.text);
    let mut wb = Workbook::open(b2).unwrap();
    assert!(!wb.part_names().contains(&"xl/drawings/drawing2.xml".to_string()));
    // Summary counts them too.
    let s = xle_agent::call("summary", &[&wb.save().unwrap()], &json!({})).unwrap();
    assert!(s.text.contains("2 images"), "{}", s.text);
}

#[test]
fn refusals() {
    let b = book();
    assert!(image(&b, b"%PDF-1.7", json!({"at": "A1"})).unwrap_err().contains("PNG, JPEG or GIF"));
    assert!(image(&b, &png(10, 10), json!({"at": "A1:B2"})).is_err());
    assert!(image(&b, &png(10, 10), json!({"at": "Nope!A1"})).unwrap_err().contains("no sheet"));
    assert!(image(&b, &png(10, 10), json!({"at": "A1", "width": 30000})).unwrap_err().contains("pixels"));
    assert!(xle_agent::call("image", &[&b], &json!({"at": "A1"})).is_err());
}

#[test]
fn corpus_sheet_with_chart_and_pictures() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/.cache/poi_57181_macros_charts.xlsm");
    let Ok(b) = std::fs::read(p) else { return };
    let before = xle_agent::call("features", &[&b], &json!({"only": ["images", "charts"]})).unwrap().text;
    let sheet = Workbook::open(b.clone()).unwrap().sheet_names()[0].clone();
    let (b2, _) = image(&b, &png(20, 20), json!({"at": format!("'{sheet}'!Z1")})).unwrap();
    assert_eq!(lossless(&b, &b2)["lossless"], json!(true), "{}", lossless(&b, &b2));
    let after = xle_agent::call("features", &[&b2], &json!({"only": ["images", "charts"]})).unwrap().text;
    assert_eq!(after.matches("chart ").count(), before.matches("chart ").count());
    assert_eq!(after.matches("picture ").count(), before.matches("picture ").count() + 1);
}
