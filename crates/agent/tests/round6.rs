//! Second "use it like an agent" pass over the MCP tools (rename, delete, insert rows,
//! fill down, fill template, links, pictures, CSV import, diff): one test per rough edge.

use serde_json::{json, Value};
use std::path::PathBuf;
use xle_core::{CellValue, Workbook};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name)).unwrap()
}

fn demo() -> Vec<u8> {
    fixture("orders-demo.xlsx")
}

fn call(op: &str, inputs: &[&[u8]], args: Value) -> xle_agent::CallResult {
    xle_agent::call(op, inputs, &args).unwrap_or_else(|e| panic!("{op}: {}", e.0))
}

fn call_err(op: &str, inputs: &[&[u8]], args: Value) -> String {
    match xle_agent::call(op, inputs, &args) {
        Ok(r) => panic!("{op} should fail: {}", r.text),
        Err(e) => e.0,
    }
}

fn part(b: &[u8], name: &str) -> String {
    let mut wb = Workbook::open(b.to_vec()).unwrap();
    String::from_utf8(wb.read_part(name).unwrap().unwrap()).unwrap()
}

// ------------------------------------------------- sheet names with ' or &

#[test]
fn rename_back_from_a_name_with_an_apostrophe_updates_validation() {
    let b0 = demo();
    let b1 = call("rename_sheet", &[&b0], json!({"sheet": "By product", "name": "Product's revenue"})).bytes.unwrap();
    assert!(part(&b1, "xl/worksheets/sheet1.xml").contains("<formula1>'Product''s revenue'!$A$2:$A$8</formula1>"));
    let r = call("rename_sheet", &[&b1], json!({"sheet": "Product's revenue", "name": "Revenue"}));
    let b2 = r.bytes.unwrap();
    let s1 = part(&b2, "xl/worksheets/sheet1.xml");
    assert!(s1.contains("<formula1>Revenue!$A$2:$A$8</formula1>"), "{s1}");
    assert!(r.text.contains("4 reference(s) updated in 3 part(s)"), "{}", r.text);
}

#[test]
fn rename_a_sheet_whose_name_has_an_ampersand() {
    let mut wb = Workbook::new(&["Summary", "R&D"]).unwrap();
    wb.set_value("R&D", "A1", CellValue::Number(5.0)).unwrap();
    wb.set_formula("Summary", "A1", "'R&D'!A1*2").unwrap();
    let b0 = wb.save().unwrap();
    let b1 = call("rename_sheet", &[&b0], json!({"sheet": "R&D", "name": "Research"})).bytes.unwrap();
    let mut w = Workbook::open(b1).unwrap();
    assert_eq!(w.get_cell("Summary", "A1").unwrap().formula.as_deref(), Some("Research!A1*2"));
}

#[test]
fn delete_refuses_a_sheet_with_an_apostrophe_used_by_validation() {
    let b0 = demo();
    let b1 = call("rename_sheet", &[&b0], json!({"sheet": "By product", "name": "Product's revenue"})).bytes.unwrap();
    let e = call_err("delete_sheet", &[&b1], json!({"sheet": "Product's revenue"}));
    assert!(e.contains("refused"), "{e}");
}

#[test]
fn delete_refusal_names_the_rule_that_uses_the_sheet() {
    let e = call_err("delete_sheet", &[&demo()], json!({"sheet": "By product"}));
    assert!(e.contains("validation (Sheet1!D2:D11)"), "{e}");
}

#[test]
fn diff_after_a_rename_names_the_parts_it_rewrote() {
    let b0 = demo();
    let b1 = call("rename_sheet", &[&b0], json!({"sheet": "By product", "name": "Product's revenue"})).bytes.unwrap();
    let d = call("diff", &[&b0, &b1], json!({}));
    let v = d.json["verdict"].as_str().unwrap();
    assert!(v.starts_with("Sheet renamed: 'By product' → 'Product''s revenue'; the rename rewrote "), "{v}");
    assert!(v.contains("xl/charts/chart1.xml") && v.contains("xl/worksheets/sheet1.xml"), "{v}");
    assert!(v.contains("Apart from the rename: 0 cell(s) changed"), "{v}");
}

// ------------------------------------------------- insert rows in a table

fn table1(b: &[u8]) -> String {
    part(b, "xl/tables/table1.xml")
}

#[test]
fn rows_inserted_above_the_totals_row_are_inside_the_filter() {
    let b0 = fixture("orders-table.xlsx");
    let r = call("insert_rows", &[&b0], json!({"at": "Sheet1!12", "count": 2}));
    let x = table1(r.bytes.as_ref().unwrap());
    assert!(x.contains(r#"ref="A1:G14""#) && x.contains(r#"<autoFilter ref="A1:G13"/>"#), "{x}");
    // Deleting them gives the original filter back.
    let r2 = call("delete_rows", &[r.bytes.as_ref().unwrap()], json!({"at": "Sheet1!12:13"}));
    assert!(table1(r2.bytes.as_ref().unwrap()).contains(r#"<autoFilter ref="A1:G11"/>"#));
    // Inside the data rows it was already right.
    let r3 = call("insert_rows", &[&b0], json!({"at": "Sheet1!6"}));
    assert!(table1(r3.bytes.as_ref().unwrap()).contains(r#"<autoFilter ref="A1:G12"/>"#));
}

#[test]
fn insert_in_a_table_names_formula_columns_left_empty() {
    let r = call("insert_rows", &[&demo()], json!({"at": "Sheet1!6"}));
    assert!(
        r.text.contains("the new row 6 of table Orders has no formula in Total while the rows around do")
            && r.text.contains("target Orders[Total]"),
        "{}",
        r.text
    );
    assert!(r.text.contains("format_from=none"), "{}", r.text);
    // Filled by the edits: no note.
    let r =
        call("insert_rows", &[&demo()], json!({"at": "Sheet1!12", "edits": [{"cell": "G12", "value": "=E12*F12"}]}));
    assert!(!r.text.contains("no formula in"), "{}", r.text);
}

// ------------------------------------------------- fill down / fill template

#[test]
fn fill_down_lists_only_the_cells_it_changes() {
    let b0 = demo();
    let b1 = call("insert_rows", &[&b0], json!({"at": "Sheet1!6"})).bytes.unwrap();
    let r = call("fill_down", &[&b1], json!({"target": "Orders[Total]"}));
    assert_eq!(r.json["cells_set"], json!(1), "{}", r.text);
    assert!(r.text.contains("Sheet1!G6: (empty) → =E6*F6"), "{}", r.text);
    assert!(!r.text.contains("Sheet1!G7"), "{}", r.text);
    assert!(r.text.contains("9 cell(s) already held what the fill writes there"), "{}", r.text);
}

#[test]
fn fill_down_next_to_a_table_can_leave_it_as_it_is() {
    let b0 = demo();
    let r = call("fill_down", &[&b0], json!({"target": "Sheet1!H2:H12", "extend_tables": false}));
    assert!(!r.text.contains("extended"), "{}", r.text);
    let r = call("fill_down", &[&b0], json!({"target": "Sheet1!H2:H12"}));
    assert!(r.text.contains("table Orders extended"), "{}", r.text);
}

#[test]
fn template_rows_more_or_fewer_than_the_table_say_what_to_do() {
    let b0 = fixture("orders-table.xlsx");
    let v: Vec<i32> = (1..=12).collect();
    let e = call_err("fill", &[&b0], json!({"values": {"Orders[Quantity]": v}}));
    assert!(e.contains("the table has 10 data row(s). Add 2 row(s)") && e.contains("at Sheet1!12 with count 2"), "{e}");
    let r = call("fill", &[&b0], json!({"values": {"Orders[Quantity]": [1, 2, 3]}}));
    assert!(r.text.contains("3 value(s) for 10 data row(s); the rest, Sheet1!E5:E11, keep their values"), "{}", r.text);
}

// ------------------------------------------------- CSV import

/// A French export: Windows-1252, `;`, decimal comma, space thousands, day-first
/// dates, postal codes with leading zeros.
fn french_csv() -> Vec<u8> {
    let text = "R\u{e9}f\u{e9}rence;Client;Date;Montant TTC;Taux;Code postal\r\n\
                00123;Soci\u{e9}t\u{e9} G\u{e9}n\u{e9}rale;15/03/2026;1 234,50;20%;06000\r\n\
                00124;Cr\u{e9}dit Agricole;02/04/2026;-99,90;5,5%;75008\r\n\
                00125;\"Dupont; Fils\";31/12/2026;1.000.000,00;10%;01000\r\n";
    text.chars().map(|c| c as u32 as u8).collect()
}

#[test]
fn french_csv_reads_like_excel_in_france() {
    let r = call("import_csv", &[&french_csv()], json!({"sheet": "fr", "header": true}));
    let mut wb = Workbook::open(r.bytes.clone().unwrap()).unwrap();
    let mut v = |c: &str| wb.get_cell("fr", c).unwrap().value;
    assert_eq!(v("D2"), CellValue::Number(1234.5), "{}", r.text);
    assert_eq!(v("D3"), CellValue::Number(-99.9));
    assert_eq!(v("D4"), CellValue::Number(1_000_000.0));
    assert_eq!(v("E3"), CellValue::Number(0.055));
    // The postal code column stays text throughout.
    assert_eq!(v("F2"), CellValue::String("06000".into()));
    assert_eq!(v("F3"), CellValue::String("75008".into()));
    // Day-first dates.
    assert_eq!(v("C3"), CellValue::Number(46114.0)); // 2026-04-02
    let t = &r.text;
    assert!(t.contains("decimal comma detected"), "{t}");
    assert!(t.contains("column F (Code postal): 1 number(s) kept as text"), "{t}");
    assert!(
        t.contains("column C (Date): 3 date(s) read day first (15/03/2026 is 2026-03-15), shown as dd/mm/yyyy"),
        "{t}"
    );
    assert!(!t.contains("start with = + - or @"), "{t}");
    // Asked for a decimal point: amounts stay text.
    let r = call("import_csv", &[&french_csv()], json!({"sheet": "fr", "decimal_comma": false}));
    let mut wb = Workbook::open(r.bytes.unwrap()).unwrap();
    assert_eq!(wb.get_cell("fr", "D2").unwrap().value, CellValue::String("1 234,50".into()));
}

#[test]
fn english_csv_is_not_read_with_a_decimal_comma() {
    let csv = b"id,amount\n1,\"1,234.5\"\n2,12.5\n3,\"1,5\"\n";
    let r = call("import_csv", &[csv], json!({}));
    let mut wb = Workbook::open(r.bytes.unwrap()).unwrap();
    assert_eq!(wb.get_cell("Sheet1", "B2").unwrap().value, CellValue::Number(1234.5));
    assert_eq!(wb.get_cell("Sheet1", "B4").unwrap().value, CellValue::String("1,5".into()));
    assert!(!r.text.contains("decimal comma"), "{}", r.text);
}

// ------------------------------------------------- number display

#[test]
fn read_and_edit_reports_show_cached_values_without_float_noise() {
    let b0 = demo();
    let r = call("read", &[&b0], json!({"target": "Sheet1!H6:H6", "formulas": true}));
    assert!(r.text.contains("=G6*(1+VATRate) → 907.2 |"), "{}", r.text);
    assert_eq!(r.json["rows"][0][0], json!(907.1999999999999));
    let r = call("fill_down", &[&b0], json!({"target": "Sheet1!H6:H7", "formula": "=G6*(1+VATRate)"}));
    assert!(r.text.contains("(cached 907.2)"), "{}", r.text);
}

// ------------------------------------------------- diff after links, pictures, inserts

fn png() -> Vec<u8> {
    // 1x1 PNG.
    vec![
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1,
        8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf,
        0xc0, 0xf0, 0x1f, 0, 0x05, 0, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0, 0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae,
        0x42, 0x60, 0x82,
    ]
}

#[test]
fn diff_describes_links_pictures_and_moved_rules_plainly() {
    let b0 = demo();
    let b1 = call("link", &[&b0], json!({"cell": "Settings!D1", "target": "https://example.com", "text": "Source"}))
        .bytes
        .unwrap();
    let b2 = call("image", &[&b1, &png()], json!({"at": "Settings!F2"})).bytes.unwrap();
    let b3 = call("image", &[&b2, &png()], json!({"at": "'By product'!D20"})).bytes.unwrap();
    let d = call("diff", &[&b0, &b3], json!({"allow": ["hyperlinks", "drawing"]}));
    let t = &d.text;
    assert!(t.contains("relationships to the added parts and hyperlink entries (expected)"), "{t}");
    assert!(t.contains("1 picture(s) appended to the drawing (expected)"), "{t}");
    assert!(!t.contains("ATTENTION"), "{t}");
    // Rows inserted: the rules' ranges are named, not "2 → 2 rule(s)".
    let b4 = call("insert_rows", &[&b0], json!({"at": "Sheet1!6"})).bytes.unwrap();
    let d = call("diff", &[&b0, &b4], json!({}));
    assert!(
        d.text.contains("conditional formats: same 2 rule(s), ranges G2:G11 → G2:G12, E2:E11 → E2:E12"),
        "{}",
        d.text
    );
    assert!(d.text.contains("data validation: same 2 rule(s), ranges E2:E11 → E2:E12, D2:D11 → D2:D12"), "{}", d.text);
}

// ------------------------------------------------- check

#[test]
fn check_keeps_results_in_a_table_column_another_sheet_does_not_read() {
    // Grow Orders over the Incl. VAT column: 'By product' reads Orders[Total] and
    // Orders[Product] only, so Incl. VAT stays a result of the model.
    let b0 = demo();
    let r = call("set", &[&b0], json!({"edits": [{"cell": "Sheet1!H1", "value": "Incl. VAT"}]}));
    let b1 = r.bytes.unwrap();
    assert!(r.text.contains("table Orders extended"), "{}", r.text);
    let c = call("check", &[&b1], json!({}));
    assert!(c.text.contains("Incl. VAT"), "{}", c.text);
    assert!(c.text.contains("VAT rate"), "{}", c.text);
}

// ------------------------------------------------- features

#[test]
fn features_shows_link_tooltips_and_says_what_a_filtered_view_lacks() {
    let b1 = call(
        "link",
        &[&demo()],
        json!({"cell": "Settings!D1", "target": "https://example.com", "text": "Source", "tooltip": "Official rates"}),
    )
    .bytes
    .unwrap();
    let r = call("features", &[&b1], json!({"only": ["links"]}));
    assert!(r.text.contains("tooltip: Official rates"), "{}", r.text);
    // Settings has a note but no link: the filtered view does not claim "nothing besides cells".
    assert!(r.text.contains("- Sheet1: no links"), "{}", r.text);
    assert!(!r.text.contains("nothing besides cells"), "{}", r.text);
}

#[test]
fn mailto_with_spaces_is_encoded_like_excel() {
    let r = call(
        "link",
        &[&demo()],
        json!({"cell": "Settings!D3", "target": "mailto:finance@example.com?subject=VAT rate", "text": "Ask finance"}),
    );
    let b = r.bytes.unwrap();
    assert!(part(&b, "xl/worksheets/_rels/sheet2.xml.rels").contains("mailto:finance@example.com?subject=VAT%20rate"));
}
