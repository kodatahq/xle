use std::io::{Cursor, Read, Write};
use xle_core::{CellValue, Error, Workbook};
use zip::write::SimpleFileOptions;

const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/calcChain.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/><Override PartName="/customXml/item1.xml" ContentType="application/xml"/></Types>"#;
const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
const WB: &str = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data &amp; More" sheetId="1" r:id="rId1"/><sheet name="Chart1" sheetId="2" r:id="rId9"/></sheets><calcPr calcId="191029"/></workbook>"#;
const WB_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet" Target="chartsheets/sheet1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain" Target="calcChain.xml"/><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#;
const SST: &str = r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="3" uniqueCount="3"><si><t>hello</t></si><si><r><rPr><b/></rPr><t>rich</t></r><r><t xml:space="preserve"> text</t></r><rPh sb="0" eb="1"><t>PHONETIC</t></rPh></si><si><t>a_x000D_b</t></si></sst>"#;
const SHEET: &str = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:x14ac="http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac"><dimension ref="A1:C4"/><cols><col min="5" max="5" width="9" style="7" customWidth="1"/></cols><sheetData><row r="1" spans="1:3"><c r="A1" t="s"><v>0</v></c><c r="B1" s="3"><v>1.5</v></c><c r="C1" t="s"><v>1</v></c></row><row r="2"><c r="A2"><v>10</v></c><c r="B2"><f t="shared" ref="B2:B4" si="0">A2*2</f><v>20</v></c><c r="C2" t="inlineStr"><is><t>inline</t></is></c></row><row r="3"><c r="A3"><v>11</v></c><c r="B3"><f t="shared" si="0"/><v>22</v></c><c r="C3" t="b"><v>1</v></c></row><row r="4" s="9" customFormat="1"><c r="A4"><v>12</v></c><c r="B4"><f t="shared" si="0"/><v>24</v></c><c r="C4" t="e"><v>#N/A</v></c></row><row r="6"/><row r="8"><c r="D8"><f t="array" ref="D8:D9">A2:A3*2</f><v>20</v></c></row></sheetData><conditionalFormatting sqref="A1:A10"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>5</formula></cfRule></conditionalFormatting><dataValidations count="1"><dataValidation type="list" sqref="C1"><formula1>"a,b"</formula1></dataValidation></dataValidations><extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD7539E65}"><x14:unknownThing xmlns:x14="urn:x"/></ext></extLst></worksheet>"#;

fn build(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, x) in parts {
        w.start_file(*n, SimpleFileOptions::default()).unwrap();
        w.write_all(x.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn fixture() -> Vec<u8> {
    build(&[
        ("[Content_Types].xml", CT),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", WB),
        ("xl/_rels/workbook.xml.rels", WB_RELS),
        ("xl/worksheets/sheet1.xml", SHEET),
        ("xl/chartsheets/sheet1.xml", "<chartsheet/>"),
        ("xl/calcChain.xml", r#"<calcChain><c r="B2" i="1"/></calcChain>"#),
        ("xl/sharedStrings.xml", SST),
        ("customXml/item1.xml", "<unknown>keep me</unknown>"),
        ("xl/vbaProject.bin", "\u{1}\u{2}binary"),
    ])
}

fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>, u32, Vec<u8>)> {
    // name, decompressed data, crc, raw (compressed) data
    let mut a = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap();
    let mut out = vec![];
    for i in 0..a.len() {
        let (name, crc, raw) = {
            let mut f = a.by_index_raw(i).unwrap();
            let mut raw = vec![];
            f.read_to_end(&mut raw).unwrap();
            (f.name().unwrap().to_string(), f.crc32(), raw)
        };
        let mut f = a.by_index(i).unwrap();
        let mut d = vec![];
        f.read_to_end(&mut d).unwrap();
        out.push((name, d, crc, raw));
    }
    out
}

fn part(bytes: &[u8], name: &str) -> Option<String> {
    entries(bytes).into_iter().find(|e| e.0 == name).map(|e| String::from_utf8(e.1).unwrap())
}

const S: &str = "Data & More";

#[test]
fn reads_all_value_types() {
    let mut wb = Workbook::open(fixture()).unwrap();
    assert_eq!(wb.sheet_names(), vec!["Data & More", "Chart1"]);
    let g = |wb: &mut Workbook, r| wb.get_cell(S, r).unwrap();
    assert_eq!(g(&mut wb, "A1").value, CellValue::String("hello".into()));
    assert_eq!(g(&mut wb, "B1").value, CellValue::Number(1.5));
    assert_eq!(g(&mut wb, "B1").style, Some(3));
    assert_eq!(g(&mut wb, "C1").value, CellValue::String("rich text".into()));
    assert_eq!(g(&mut wb, "C2").value, CellValue::String("inline".into()));
    assert_eq!(g(&mut wb, "C3").value, CellValue::Bool(true));
    assert_eq!(g(&mut wb, "C4").value, CellValue::Error("#N/A".into()));
    assert_eq!(g(&mut wb, "B2").formula.as_deref(), Some("A2*2"));
    // Shared formula dependents are reported with shifted references.
    assert_eq!(g(&mut wb, "B4").formula.as_deref(), Some("A4*2"));
    assert_eq!(g(&mut wb, "Z99").value, CellValue::Empty);
    assert!(matches!(wb.get_cell("Chart1", "A1"), Err(Error::NotAWorksheet(_))));
    assert!(matches!(wb.get_cell("Nope", "A1"), Err(Error::SheetNotFound(_))));
    assert_eq!(wb.cells(S).unwrap().len(), 13);
}

#[test]
fn untouched_save_is_identical_per_part() {
    let src = fixture();
    let mut wb = Workbook::open(src.clone()).unwrap();
    wb.get_cell(S, "A1").unwrap();
    let out = wb.save().unwrap();
    let (a, b) = (entries(&src), entries(&out));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.0, y.0);
        assert_eq!(x.3, y.3, "raw compressed bytes differ for {}", x.0);
    }
}

#[test]
fn edit_changes_only_the_edited_cell() {
    let src = fixture();
    let mut wb = Workbook::open(src.clone()).unwrap();
    wb.set_value(S, "B1", CellValue::Number(99.0)).unwrap();
    let out = wb.save().unwrap();

    // Every part except the sheet and workbook.xml (fullCalcOnLoad) is raw-identical.
    let (a, b) = (entries(&src), entries(&out));
    for (x, y) in a.iter().zip(&b) {
        if x.0 == "xl/worksheets/sheet1.xml" || x.0 == "xl/workbook.xml" {
            continue;
        }
        assert_eq!(x.3, y.3, "{} changed", x.0);
    }
    let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
    assert_eq!(sheet, SHEET.replace(r#"<c r="B1" s="3"><v>1.5</v></c>"#, r#"<c r="B1" s="3"><v>99</v></c>"#));
    // No formula touched: calc chain kept.
    assert!(part(&out, "xl/calcChain.xml").is_some());
    assert!(part(&out, "xl/workbook.xml").unwrap().contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#));

    let mut wb2 = Workbook::open(out).unwrap();
    assert_eq!(
        wb2.get_cell(S, "B1").unwrap(),
        xle_core::Cell { value: CellValue::Number(99.0), formula: None, style: Some(3) }
    );
}

#[test]
fn inserts_cells_and_rows_in_order() {
    let mut wb = Workbook::open(fixture()).unwrap();
    wb.set_value(S, "D1", CellValue::String("end of row".into())).unwrap(); // append to row
    wb.set_value(S, "A6", CellValue::Number(6.0)).unwrap(); // self-closing row
    wb.set_value(S, "B5", CellValue::Bool(false)).unwrap(); // new row between 4 and 6
    wb.set_value(S, "A20", CellValue::String("  spaced <&> ".into())).unwrap(); // new last row
    wb.set_value(S, "E2", CellValue::Number(0.1)).unwrap(); // column style
    wb.set_value(S, "D4", CellValue::Number(1e-7)).unwrap(); // row style
    let out = wb.save().unwrap();
    let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
    assert!(
        sheet.contains(r#"<c r="C1" t="s"><v>1</v></c><c r="D1" t="inlineStr"><is><t>end of row</t></is></c></row>"#)
    );
    assert!(sheet.contains(r#"<row r="5"><c r="B5" t="b"><v>0</v></c></row><row r="6"><c r="A6"><v>6</v></c></row>"#));
    assert!(sheet.contains(r#"<row r="20"><c r="A20" t="inlineStr"><is><t xml:space="preserve">  spaced &lt;&amp;&gt; </t></is></c></row></sheetData>"#));
    assert!(sheet.contains(r#"<c r="E2" s="7"><v>0.1</v></c></row>"#));
    assert!(sheet.contains(r#"<c r="D4" s="9"><v>0.0000001</v></c></row>"#));
    assert!(sheet.contains(r#"<dimension ref="A1:E20"/>"#));
    let mut wb2 = Workbook::open(out).unwrap();
    assert_eq!(wb2.get_cell(S, "A20").unwrap().value, CellValue::String("  spaced <&> ".into()));
    assert_eq!(wb2.get_cell(S, "D4").unwrap().value, CellValue::Number(1e-7));
    assert_eq!(wb2.get_cell(S, "B5").unwrap().value, CellValue::Bool(false));
}

#[test]
fn overwriting_shared_formula_master_expands_dependents() {
    let mut wb = Workbook::open(fixture()).unwrap();
    wb.set_value(S, "B2", CellValue::Number(0.0)).unwrap();
    let out = wb.save().unwrap();
    let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
    assert!(sheet.contains(r#"<c r="B3"><f>A3*2</f><v>22</v></c>"#), "{sheet}");
    assert!(sheet.contains(r#"<c r="B4"><f>A4*2</f><v>24</v></c>"#));
    assert!(!sheet.contains("t=\"shared\""));
    // Formula touched -> calc chain removed with its relationship and override.
    assert!(part(&out, "xl/calcChain.xml").is_none());
    assert!(!part(&out, "xl/_rels/workbook.xml.rels").unwrap().contains("calcChain"));
    assert!(!part(&out, "[Content_Types].xml").unwrap().contains("calcChain"));
    assert!(part(&out, "[Content_Types].xml").unwrap().contains("/customXml/item1.xml"));
}

#[test]
fn formulas_and_array_guard() {
    let mut wb = Workbook::open(fixture()).unwrap();
    wb.set_formula(S, "C6", "=SUM(A2:A4)&\"<x>\"").unwrap();
    assert!(matches!(wb.set_value(S, "D9", CellValue::Number(1.0)), Err(Error::ArrayFormula(_, _))));
    assert_eq!(wb.get_cell(S, "C6").unwrap().formula.as_deref(), Some("SUM(A2:A4)&\"<x>\""));
    let out = wb.save().unwrap();
    let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
    assert!(sheet.contains(r#"<row r="6"><c r="C6"><f>SUM(A2:A4)&amp;"&lt;x&gt;"</f></c></row>"#), "{sheet}");
    let mut wb2 = Workbook::open(out).unwrap();
    assert_eq!(wb2.get_cell(S, "C6").unwrap().formula.as_deref(), Some("SUM(A2:A4)&\"<x>\""));
}

#[test]
fn clear_keeps_style_and_unknown_content() {
    let mut wb = Workbook::open(fixture()).unwrap();
    wb.clear(S, "B1").unwrap();
    wb.clear(S, "A1").unwrap();
    let out = wb.save().unwrap();
    let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
    assert!(sheet.contains(r#"<row r="1" spans="1:3"><c r="B1" s="3"/><c r="C1""#));
    assert!(sheet.contains("<x14:unknownThing xmlns:x14=\"urn:x\"/>"));
    assert!(sheet.contains("<conditionalFormatting"));
    assert!(sheet.contains("<dataValidations"));
    assert_eq!(part(&out, "customXml/item1.xml").unwrap(), "<unknown>keep me</unknown>");
}

#[test]
fn xstring_and_control_chars() {
    let mut wb = Workbook::open(fixture()).unwrap();
    // sst entry "a_x000D_b" decodes to a CR.
    assert_eq!(wb.cells(S).unwrap().len(), 13);
    wb.set_value(S, "F1", CellValue::String("x\u{1}y_x0041_".into())).unwrap();
    let out = wb.save().unwrap();
    let mut wb2 = Workbook::open(out).unwrap();
    assert_eq!(wb2.get_cell(S, "F1").unwrap().value, CellValue::String("x\u{1}y_x0041_".into()));
}

#[test]
fn prefixed_namespace_and_implicit_refs() {
    let sheet = r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:sheetData><x:row><x:c><x:v>1</x:v></x:c><x:c><x:v>2</x:v></x:c></x:row><x:row><x:c t="str"><x:v>s</x:v></x:c></x:row></x:sheetData></x:worksheet>"#;
    let wb_xml = r#"<x:workbook xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><x:sheets><x:sheet name="S" sheetId="1" r:id="rId1"/></x:sheets></x:workbook>"#;
    let src = build(&[
        ("[Content_Types].xml", CT),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", wb_xml),
        ("xl/_rels/workbook.xml.rels", WB_RELS),
        ("xl/worksheets/sheet1.xml", sheet),
    ]);
    let mut wb = Workbook::open(src).unwrap();
    assert_eq!(wb.get_cell("S", "B1").unwrap().value, CellValue::Number(2.0));
    assert_eq!(wb.get_cell("S", "A2").unwrap().value, CellValue::String("s".into()));
    wb.set_value("S", "C1", CellValue::Number(3.0)).unwrap();
    wb.set_value("S", "A3", CellValue::Number(4.0)).unwrap();
    let out = wb.save().unwrap();
    let s = part(&out, "xl/worksheets/sheet1.xml").unwrap();
    assert!(s.contains(r#"<x:c><x:v>2</x:v></x:c><x:c r="C1"><x:v>3</x:v></x:c></x:row>"#), "{s}");
    assert!(s.contains(r#"<x:row r="3"><x:c r="A3"><x:v>4</x:v></x:c></x:row></x:sheetData>"#));
    // calcPr inserted after </x:sheets>
    assert!(part(&out, "xl/workbook.xml").unwrap().contains(r#"</x:sheets><x:calcPr fullCalcOnLoad="1"/>"#));
    let mut wb2 = Workbook::open(out).unwrap();
    assert_eq!(wb2.get_cell("S", "C1").unwrap().value, CellValue::Number(3.0));
}

#[test]
fn empty_sheet_data_and_repeated_saves() {
    let sheet =
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#;
    let src = build(&[
        ("[Content_Types].xml", CT),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", WB),
        ("xl/_rels/workbook.xml.rels", WB_RELS),
        ("xl/worksheets/sheet1.xml", sheet),
    ]);
    let mut wb = Workbook::open(src).unwrap();
    wb.set_value(S, "B2", CellValue::Number(1.0)).unwrap();
    let out1 = wb.save().unwrap();
    wb.set_value(S, "A1", CellValue::Number(2.0)).unwrap();
    let out2 = wb.save().unwrap();
    assert!(part(&out1, "xl/worksheets/sheet1.xml")
        .unwrap()
        .contains(r#"<sheetData><row r="2"><c r="B2"><v>1</v></c></row></sheetData>"#));
    assert!(part(&out2, "xl/worksheets/sheet1.xml")
        .unwrap()
        .contains(r#"<sheetData><row r="1"><c r="A1"><v>2</v></c></row><row r="2">"#));
}

#[test]
fn rejects_encrypted_and_garbage() {
    assert!(matches!(Workbook::open(vec![0xD0, 0xCF, 0x11, 0xE0, 0, 0]), Err(Error::Encrypted)));
    assert!(Workbook::open(b"not a zip".to_vec()).is_err());
}

#[test]
fn cached_values_keep_formula_bytes() {
    let mut wb = Workbook::open(fixture()).unwrap();
    wb.set_cached_value(S, "B3", CellValue::Number(99.0)).unwrap(); // shared child
    wb.set_cached_value(S, "B2", CellValue::String("x<y".into())).unwrap(); // shared master
    assert!(wb.set_cached_value(S, "A2", CellValue::Number(1.0)).is_err()); // no formula
                                                                            // Array formula cells take results too (master and members); the <f> bytes stay.
    wb.set_cached_value(S, "D8", CellValue::Number(1.0)).unwrap();
    wb.set_cached_value(S, "D9", CellValue::Number(2.0)).unwrap();
    let out = wb.save().unwrap();
    let x = part(&out, "xl/worksheets/sheet1.xml").unwrap();
    assert!(
        x.contains(
            r#"<c r="D8"><f t="array" ref="D8:D9">A2:A3*2</f><v>1</v></c></row><row r="9"><c r="D9"><v>2</v></c>"#
        ),
        "{x}"
    );
    assert!(x.contains(r#"<c r="B3"><f t="shared" si="0"/><v>99</v></c>"#), "{x}");
    assert!(x.contains(r#"<c r="B2" t="str"><f t="shared" ref="B2:B4" si="0">A2*2</f><v>x&lt;y</v></c>"#), "{x}");
    // Only caches changed: the calc chain is still valid and kept.
    assert!(part(&out, "xl/calcChain.xml").is_some());
    let mut w2 = Workbook::open(out).unwrap();
    assert_eq!(w2.get_cell(S, "B4").unwrap().formula.as_deref(), Some("A4*2"));
    assert_eq!(w2.get_cell(S, "B3").unwrap().value, CellValue::Number(99.0));
}

#[test]
fn insert_and_delete_rows_shift_references() {
    let mut wb = Workbook::open(fixture()).unwrap();
    // Shared formula B2:B4 (=A2*2 …); insert a row at 3, inside the group.
    wb.insert_rows(S, 3, 1).unwrap();
    let out = wb.save().unwrap();
    let mut w = Workbook::open(out.clone()).unwrap();
    assert_eq!(w.get_cell(S, "B2").unwrap().formula.as_deref(), Some("A2*2"));
    assert_eq!(w.get_cell(S, "B3").unwrap(), xle_core::Cell::empty());
    assert_eq!(w.get_cell(S, "B4").unwrap().formula.as_deref(), Some("A4*2"));
    assert_eq!(w.get_cell(S, "B5").unwrap().formula.as_deref(), Some("A5*2"));
    assert_eq!(w.get_cell(S, "A5").unwrap().value, CellValue::Number(12.0));
    let x = part(&out, "xl/worksheets/sheet1.xml").unwrap();
    assert!(x.contains(r#"<dimension ref="A1:C5"/>"#), "{x}");
    assert!(x.contains(r#"sqref="A1:A11""#) && x.contains(r#"<f t="array" ref="D9:D10">A2:A4*2</f>"#), "{x}");
    // Array formula split by an insertion: refused, nothing changed.
    let mut w = Workbook::open(out).unwrap();
    let e = w.insert_rows(S, 10, 1).unwrap_err();
    assert!(matches!(e, Error::Refused(_)), "{e}");
    // Delete the row again: back to the original cell contents.
    w.delete_rows(S, 3, 1).unwrap();
    let back = w.save().unwrap();
    let mut a = Workbook::open(fixture()).unwrap();
    let mut b = Workbook::open(back).unwrap();
    assert_eq!(a.cells(S).unwrap(), b.cells(S).unwrap());
}
