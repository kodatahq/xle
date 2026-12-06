//! Array formulas end to end: written by `set`, computed by xle's array evaluator, stored as cached
//! values a reader that does not recalculate sees (pandas/openpyxl, previews, graders), spills
//! written as Excel 365 dynamic arrays, and everything else in the file left byte for byte.
//! The formula shapes are ones that SpreadsheetBench Verified runs left without a value.

use serde_json::{json, Value};
use std::io::{Cursor, Read};
use std::path::PathBuf;
use xle_agent::edit::EditSpec;
use xle_core::CellValue;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name)).unwrap()
}
fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}
fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    Some(s)
}
/// The worksheet XML of sheet `T`.
fn sheet_t(bytes: &[u8]) -> String {
    let w = xle_core::Workbook::open(bytes.to_vec()).unwrap();
    let p = w.sheets().iter().find(|s| s.name == "T").unwrap().part.clone().unwrap();
    part(bytes, &p).unwrap()
}
fn value(bytes: &[u8], sheet: &str, a1: &str) -> CellValue {
    xle_core::Workbook::open(bytes.to_vec()).unwrap().get_cell(sheet, a1).unwrap().value
}
fn n(x: f64) -> CellValue {
    CellValue::Number(x)
}
fn t(x: &str) -> CellValue {
    CellValue::String(x.into())
}

/// A sheet `T` with `data` (cell, JSON value) on the fixture workbook.
fn book(data: &[(&str, Value)]) -> Vec<u8> {
    let b = fixture("WithChartSheet.xlsx");
    let edits: Vec<EditSpec> = data.iter().map(|(c, v)| edit(&format!("T!{c}"), v.clone())).collect();
    xle_agent::add_sheet(&b, "T", None, None, None, &edits, true).unwrap().0
}

/// `set` with results stored (as the MCP tool and the CLI do), checked lossless.
fn set(b: &[u8], formulas: &[(&str, &str)]) -> (Vec<u8>, Value) {
    let edits: Vec<EditSpec> = formulas.iter().map(|(c, f)| edit(&format!("T!{c}"), json!(f))).collect();
    let (after, _) = xle_agent::apply(b, &edits, true).unwrap();
    let (out, rep) = xle_agent::recalc(b, &after, true).unwrap();
    let d = xle_agent::diff(b, &out, 200).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    (out, rep)
}

#[test]
fn aggregate_small_extracts_matching_rows() {
    // SpreadsheetBench tasks 10452 / 1818 / 41410 / 58499: AGGREGATE(15,6,row/condition,k).
    let codes = ["FABRIC CARE", "PK01/1", "BONUS", "PK01/2", "PK01/3"];
    let data: Vec<(String, Value)> = codes.iter().enumerate().map(|(i, c)| (format!("B{}", i + 4), json!(c))).collect();
    let data: Vec<(&str, Value)> = data.iter().map(|(c, v)| (c.as_str(), v.clone())).collect();
    let b = book(&data);
    let f = |k: usize| {
        format!(
            "=IFERROR(INDEX($B$4:$B$8,AGGREGATE(15,6,(ROW($B$4:$B$8)-ROW($B$4)+1)/(LEFT($B$4:$B$8,2)=\"PK\"),ROWS($E$4:E{}))),\"\")",
            3 + k
        )
    };
    let fs: Vec<(String, String)> = (1..=4).map(|k| (format!("E{}", 3 + k), f(k))).collect();
    let fs: Vec<(&str, &str)> = fs.iter().map(|(c, f)| (c.as_str(), f.as_str())).collect();
    let (out, rep) = set(&b, &fs);
    assert_eq!(rep["refused_count"], json!(0), "{rep}");
    assert_eq!(value(&out, "T", "E4"), t("PK01/1"));
    assert_eq!(value(&out, "T", "E6"), t("PK01/3"));
    assert_eq!(value(&out, "T", "E7"), t(""));
    // Stored as single-cell array formulas, the formula text as written.
    assert!(sheet_t(&out).contains(r#"<f t="array" ref="E4">"#));
}

#[test]
fn conditional_aggregates_over_arrays() {
    // 33722 MEDIAN(IF), 44913 MAX((A=x)*B), 15387/48620/54085/56378 SMALL(IF), 55965 LARGE(IF).
    let b = book(&[
        ("A2", json!("x")),
        ("A3", json!("y")),
        ("A4", json!("x")),
        ("A5", json!("x")),
        ("B2", json!(3)),
        ("B3", json!(9)),
        ("B4", json!(1)),
        ("B5", json!(7)),
    ]);
    let (out, rep) = set(
        &b,
        &[
            ("D1", "=MEDIAN(IF(A2:A5=\"x\",B2:B5))"),
            ("D2", "=MAX((A2:A5=\"x\")*B2:B5)"),
            ("D3", "=INDEX(B:B,SMALL(IF(A2:A5=\"x\",ROW(A2:A5)),2))"),
            ("D4", "=INDEX(B:B,LARGE(IF(A2:A5=\"x\",ROW(A2:A5)),1))"),
            ("D5", "=SUMPRODUCT(ISNUMBER(SEARCH(\"X\",A2:A5))*B2:B5)"),
            ("D6", "=SUMPRODUCT(1/COUNTIF(A2:A5,A2:A5))"),
            ("D7", "=D2+1"),
        ],
    );
    assert_eq!(rep["refused_count"], json!(0), "{rep}");
    for (c, want) in [("D1", 3.0), ("D2", 7.0), ("D3", 1.0), ("D4", 7.0), ("D5", 11.0), ("D6", 2.0), ("D7", 8.0)] {
        match value(&out, "T", c) {
            CellValue::Number(x) => assert!((x - want).abs() < 1e-9, "{c}: {x}"),
            v => panic!("{c}: {v:?}"),
        }
    }
}

#[test]
fn text_and_lookup_shapes() {
    // 45896/50768 TEXTJOIN(IF), 49333 MATCH(TRIM()), 55468/57558/59734 MATCH(1,(…)*(…),0),
    // 40757/57590 TEXT(range,"mmmm"), 55977 INDEX({…},WEEKDAY()).
    let b = book(&[
        ("A2", json!(" apple ")),
        ("A3", json!("pear")),
        ("A4", json!("plum")),
        ("B2", json!(1)),
        ("B3", json!(2)),
        ("B4", json!(3)),
        ("C2", json!("r")),
        ("C3", json!("g")),
        ("C4", json!("r")),
        ("D2", json!({"date": "2021-01-01"})),
        ("D3", json!({"date": "2021-02-01"})),
        ("D4", json!({"date": "2021-02-11"})),
    ]);
    let (out, rep) = set(
        &b,
        &[
            ("F1", "=TEXTJOIN(\", \",TRUE,IF(C2:C4=\"r\",A2:A4,\"\"))"),
            ("F2", "=INDEX(B2:B4,MATCH(\"apple\",TRIM(A2:A4),0))"),
            ("F3", "=INDEX(B2:B4,MATCH(1,(C2:C4=\"r\")*(B2:B4>1),0))"),
            ("F4", "=SUMPRODUCT((TEXT(D2:D4,\"mmmm\")=\"February\")*B2:B4)"),
            ("F5", "=INDEX({\"Mon\",\"Tue\",\"Wed\",\"Thu\",\"Fri\",\"Sat\",\"Sun\"},WEEKDAY(D2,2))"),
        ],
    );
    assert_eq!(rep["refused_count"], json!(0), "{rep}");
    assert_eq!(value(&out, "T", "F1"), t(" apple , plum"));
    assert_eq!(value(&out, "T", "F2"), n(1.0));
    assert_eq!(value(&out, "T", "F3"), n(3.0));
    assert_eq!(value(&out, "T", "F4"), n(5.0));
    assert_eq!(value(&out, "T", "F5"), t("Fri"));
}

#[test]
fn not_computable_is_refused_not_guessed() {
    // A date typed as text: Excel's reading depends on the locale. No value is stored.
    let b = book(&[("A1", json!("3/4/2021")), ("A2", json!(5))]);
    let (out, rep) = set(&b, &[("C1", "=SUM(A1:A2*1)"), ("C2", "=C1+1")]);
    assert_eq!(rep["refused_count"], json!(2), "{rep}");
    assert_eq!(value(&out, "T", "C1"), CellValue::Empty);
    assert!(rep["refused"].to_string().contains("cannot compute with confidence"), "{rep}");
}

#[test]
fn dynamic_array_spills_like_excel_365() {
    let b = book(&[
        ("A1", json!("b")),
        ("A2", json!("a")),
        ("A3", json!("b")),
        ("A4", json!("c")),
        ("B1", json!(3)),
        ("B2", json!(1)),
        ("B3", json!(4)),
        ("B4", json!(2)),
    ]);
    let (out, rep) =
        set(&b, &[("D1", "=UNIQUE(A1:A4)"), ("E1", "=SORT(A1:B4,2,-1)"), ("H1", "=SUM(D1:D3=\"a\")+COUNTA(D1:D3)")]);
    assert_eq!(rep["spilled"].as_array().map(|a| a.len()), Some(2), "{rep}");
    let x = sheet_t(&out);
    assert!(
        x.contains(r#"<c r="D1" cm="1" t="str"><f t="array" ref="D1:D3">_xlfn.UNIQUE(A1:A4)</f><v>b</v></c>"#),
        "{x}"
    );
    assert!(x.contains(r#"ref="E1:F4">_xlfn._xlws.SORT(A1:B4,2,-1)</f>"#), "{x}");
    for (c, want) in [("D2", t("a")), ("D3", t("c")), ("E1", t("b")), ("F1", n(4.0)), ("E4", t("a")), ("F4", n(1.0))] {
        assert_eq!(value(&out, "T", c), want, "{c}");
    }
    // Formulas reading the spilled cells see the spilled values.
    assert_eq!(value(&out, "T", "H1"), n(3.0));
    // One metadata part, linked from the workbook and typed.
    let m = part(&out, "xl/metadata.xml").unwrap();
    assert!(m.contains("XLDAPR") && m.contains(r#"fDynamic="1""#), "{m}");
    assert!(part(&out, "xl/_rels/workbook.xml.rels").unwrap().contains("/sheetMetadata"));
    assert!(part(&out, "[Content_Types].xml").unwrap().contains("sheetMetadata+xml"));
    // A second spill in a later edit reuses it.
    let (out2, rep2) = set(&out, &[("J1", "=SEQUENCE(3)")]);
    assert_eq!(rep2["spilled"][0]["range"], json!("J1:J3"), "{rep2}");
    assert!(sheet_t(&out2).contains(r#"<c r="J1" cm="1"><f t="array" ref="J1:J3">"#));
    assert_eq!(value(&out2, "T", "J3"), n(3.0));
}

#[test]
fn blocked_spill_stays_a_single_cell_array() {
    let b = book(&[("A1", json!(1)), ("A2", json!(2)), ("A3", json!(3)), ("D2", json!("in the way"))]);
    let (out, rep) = set(&b, &[("D1", "=A1:A3*10")]);
    assert!(rep.get("spilled").is_none(), "{rep}");
    let x = sheet_t(&out);
    assert!(x.contains(r#"<f t="array" ref="D1">A1:A3*10</f><v>10</v>"#), "{x}");
    assert_eq!(value(&out, "T", "D2"), t("in the way"));
    assert!(part(&out, "xl/metadata.xml").is_none());
}

#[test]
fn scalar_array_formula_does_not_spill() {
    let b = book(&[("A1", json!(1)), ("A2", json!(2))]);
    let (out, rep) = set(&b, &[("D1", "=SUM(A1:A2*2)"), ("D2", "=TEXTJOIN(\",\",TRUE,UNIQUE(A1:A2))")]);
    assert!(rep.get("spilled").is_none(), "{rep}");
    assert_eq!(value(&out, "T", "D1"), n(6.0));
    assert_eq!(value(&out, "T", "D2"), t("1,2"));
    assert!(part(&out, "xl/metadata.xml").is_none());
}

/// [`set`] with JSON values (numbers stay numbers).
fn set_v(b: &[u8], cells: &[(&str, Value)]) -> (Vec<u8>, Value) {
    let edits: Vec<EditSpec> = cells.iter().map(|(c, v)| edit(&format!("T!{c}"), v.clone())).collect();
    let (after, _) = xle_agent::apply(b, &edits, true).unwrap();
    let (out, rep) = xle_agent::recalc(b, &after, true).unwrap();
    let d = xle_agent::diff(b, &out, 200).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    (out, rep)
}

fn sales() -> Vec<u8> {
    book(&[
        ("A2", json!("North")),
        ("A3", json!("South")),
        ("A4", json!("East")),
        ("A5", json!("West")),
        ("D2", json!(1140)),
        ("D3", json!(880)),
        ("D4", json!(1312.5)),
        ("D5", json!(720)),
    ])
}

#[test]
fn formula_written_without_results_spills_on_recalc() {
    // `set --no-recalc`, then `recalc` on its own: the formulas were written without results, so they
    // are new to the calculation and spill (they used to keep only their first value).
    let b = sales();
    let edits: Vec<EditSpec> = [("H21", "=FILTER(A2:A5,D2:D5>1000)"), ("J21", "=SORT(D2:D5,1,-1)")]
        .iter()
        .map(|(c, f)| edit(&format!("T!{c}"), json!(f)))
        .collect();
    let (written, _) = xle_agent::apply(&b, &edits, true).unwrap();
    assert_eq!(value(&written, "T", "H21"), CellValue::Empty);
    let (out, rep) = xle_agent::recalc(&written, &written, true).unwrap();
    assert_eq!(rep["spilled"].as_array().map(|a| a.len()), Some(2), "{rep}");
    for (c, want) in [("H21", t("North")), ("H22", t("East")), ("J21", n(1312.5)), ("J24", n(720.0))] {
        assert_eq!(value(&out, "T", c), want, "{c}");
    }
    let x = sheet_t(&out);
    assert!(x.contains(r#"ref="H21:H22">_xlfn._xlws.FILTER"#), "{x}");
    assert!(x.contains(r#"ref="J21:J24">_xlfn._xlws.SORT"#), "{x}");
    assert_eq!(xle_agent::diff(&written, &out, 200).unwrap()["lossless"], true);
}

#[test]
fn spill_resizes_when_its_inputs_change() {
    let b = sales();
    let (out, _) = set(&b, &[("H21", "=FILTER(A2:A5,D2:D5>1000)"), ("J21", "=SORTBY(A2:A5,D2:D5,-1)")]);
    assert!(sheet_t(&out).contains(r#"ref="H21:H22""#));
    // More rows pass the filter: the spill grows.
    let (grown, rep) = set_v(&out, &[("D3", json!(2200)), ("D5", json!(1200))]);
    assert_eq!(rep["refused_count"], json!(0), "{rep}");
    for (c, want) in [("H21", t("North")), ("H22", t("South")), ("H23", t("East")), ("H24", t("West"))] {
        assert_eq!(value(&grown, "T", c), want, "{c}");
    }
    assert!(sheet_t(&grown).contains(r#"ref="H21:H24""#));
    for (c, want) in [("J21", t("South")), ("J22", t("East")), ("J23", t("West")), ("J24", t("North"))] {
        assert_eq!(value(&grown, "T", c), want, "{c}");
    }
    // Fewer: it shrinks and the cells it no longer covers are emptied.
    let (shrunk, _) = set_v(&grown, &[("D2", json!(10)), ("D5", json!(10))]);
    let x = sheet_t(&shrunk);
    assert!(x.contains(r#"ref="H21:H22""#), "{x}");
    assert_eq!(value(&shrunk, "T", "H21"), t("South"));
    assert_eq!(value(&shrunk, "T", "H22"), t("East"));
    assert_eq!(value(&shrunk, "T", "H23"), CellValue::Empty);
    assert_eq!(value(&shrunk, "T", "H24"), CellValue::Empty);
    // Nothing changed: recalculating writes nothing.
    let (again, rep) = xle_agent::recalc(&shrunk, &shrunk, true).unwrap();
    assert_eq!(rep["cached_values_written"], json!(0), "{rep}");
    assert_eq!(again, shrunk);
}

#[test]
fn spill_does_not_grow_over_other_cells() {
    let b = sales();
    let (out, _) = set(&b, &[("H21", "=FILTER(A2:A5,D2:D5>1000)"), ("H24", "kept")]);
    let (after, rep) = set_v(&out, &[("D3", json!(2200)), ("D5", json!(1200))]);
    // Excel shows #SPILL!: xle refuses the formula, keeps the cell's text and drops the stale results.
    assert_eq!(value(&after, "T", "H24"), t("kept"));
    assert!(rep["refused"].to_string().contains("#SPILL!"), "{rep}");
    assert_eq!(value(&after, "T", "H21"), CellValue::Empty);
    assert_eq!(value(&after, "T", "H22"), CellValue::Empty);
}

#[test]
fn cli_new_and_set_store_results() {
    let dir = std::env::temp_dir().join(format!("xle-arrays-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("sales.xlsx");
    let g = dir.join("sales2.xlsx");
    let run = |v: &[&str]| -> (i32, String, String) {
        let args: Vec<String> = v.iter().map(|x| x.to_string()).collect();
        xle_agent::cli::run(&args, &mut std::io::empty())
    };
    let fs = f.to_str().unwrap();
    let gs = g.to_str().unwrap();
    let (code, _, e) = run(&[
        "new",
        fs,
        "--sheets",
        "Sales",
        "A1=Region",
        "B1=Units",
        "C1=Price",
        "D1=Revenue",
        "A2=North",
        "B2=120",
        "C2=9.5",
        "A3=South",
        "B3=80",
        "C3=11",
        "A4=East",
        "B4=150",
        "C4=8.75",
        "A5=West",
        "B5=60",
        "C5=12",
        "D2:D5==B2*C2",
        "A6=Total",
        "D6==SUM(D2:D5)",
    ]);
    assert_eq!(code, 0, "{e}");
    let (_, o, _) = run(&["read", fs, "Sales!A1:D6"]);
    assert!(!o.contains("not calculated"), "{o}");
    assert!(o.contains("| 1140 |") && o.contains("| 4052.5 |"), "{o}");
    let (code, o, e) = run(&["set", fs, "-o", gs, "Sales!B3=200", "Sales!F2==SORTBY(A2:A5,D2:D5,-1)"]);
    assert_eq!(code, 0, "{e}");
    assert!(o.contains("lossless") || o.contains("check:"), "{o}");
    let (_, o, _) = run(&["read", gs, "Sales!D3:F6"]);
    assert!(!o.contains("not calculated"), "{o}");
    assert!(o.contains("| 2200 |") && o.contains("| 5372.5 |"), "{o}");
    // SORTBY spilled: South (2200), East, North, West.
    let wb = std::fs::read(&g).unwrap();
    for (c, want) in [("F2", t("South")), ("F3", t("East")), ("F4", t("North")), ("F5", t("West"))] {
        assert_eq!(value(&wb, "Sales", c), want, "{c}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
