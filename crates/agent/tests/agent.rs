//! Tests for summary / read / apply / diff / CLI on the committed fixtures
//! (always) and on the benchmark corpus (when `corpus/.cache` is present).

use serde_json::{json, Value};
use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use xle_agent::{edit::EditSpec, read::ReadArgs};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(root().join("tests/fixtures").join(name)).unwrap()
}
/// Corpus file, or None when the corpus has not been fetched.
fn corpus(name: &str) -> Option<Vec<u8>> {
    std::fs::read(root().join("corpus/.cache").join(name)).ok()
}
fn edit(cell: &str, value: Value) -> EditSpec {
    EditSpec { target: cell.into(), sheet: None, value, style: None }
}
fn read(bytes: &[u8], target: &str) -> Value {
    xle_agent::read(bytes, &ReadArgs { target: Some(target.into()), ..Default::default() }).unwrap()
}

#[test]
fn summary_counts_pivots_charts_and_sheet_kinds() {
    let v = xle_agent::summary(&fixture("WithChartSheet.xlsx"), Some("WithChartSheet.xlsx")).unwrap();
    assert_eq!(v["totals"]["sheets"], 7);
    assert_eq!(v["totals"]["pivots"], 5);
    assert_eq!(v["totals"]["charts"], 1);
    let sheets = v["sheets"].as_array().unwrap();
    assert_eq!(sheets[0]["name"], "Sheet1");
    assert_eq!(sheets[0]["used"], "A1:F13");
    assert_eq!(sheets[0]["header"]["row"], 1);
    assert_eq!(sheets[6]["kind"], "chartsheet");
    let text = xle_agent::summary::summary_text(&v);
    assert!(text.starts_with("WithChartSheet.xlsx: 7 sheets, 1 charts, 5 pivots\n"), "{text}");
    assert!(text.contains("header row 1: A=Year | B=Category | C=Cost | D=Revenue"), "{text}");
}

#[test]
fn summary_tables_names_vba() {
    let v = xle_agent::summary(&fixture("57181.xlsm"), None).unwrap();
    assert_eq!(v["totals"]["vba"], true);
    assert!(v["totals"]["names"].as_u64().unwrap() > 100);
    assert_eq!(v["names"].as_array().unwrap().len(), 12, "names list is capped");
    assert!(v["names_omitted"].as_u64().unwrap() > 0);
    let v = xle_agent::summary(&fixture("ExcelPivotTableSample.xlsx"), None).unwrap();
    let t = &v["sheets"][0]["tables"][0];
    assert_eq!(t["name"], "Tabelle1");
    assert_eq!(t["cols"], json!(["Field1", "Field2", "Field3"]));
}

#[test]
fn read_range_grid_markdown_and_truncation() {
    let b = fixture("WithChartSheet.xlsx");
    let v = read(&b, "Sheet1!A1:D3");
    assert_eq!(v["rows"][0], json!(["Year", "Category", "Cost", "Revenue"]));
    assert_eq!(v["truncated"], false);
    let md = xle_agent::read::read_markdown(&v);
    assert!(md.contains("| 1 | Year | Category | Cost | Revenue |"), "{md}");

    // Cap: 8 cells over 4 columns -> 2 rows, with a pointer to the rest.
    let v = xle_agent::read(
        &b,
        &ReadArgs { target: Some("Sheet1!A1:D13".into()), max_cells: Some(8), ..Default::default() },
    )
    .unwrap();
    assert_eq!(v["rows"].as_array().unwrap().len(), 2);
    assert_eq!(v["truncated"], true);
    assert_eq!(v["next"], "Sheet1!A3:D13");
    assert!(xle_agent::read::read_markdown(&v).contains("truncated; next: Sheet1!A3:D13"));

    // Whole sheet and whole columns resolve to the used range.
    assert_eq!(read(&b, "Sheet1")["range"], "A1:F13");
    assert_eq!(read(&b, "Sheet1!B:C")["range"], "B1:C13");
}

#[test]
fn read_table_as_records_and_errors_list_candidates() {
    let b = fixture("ExcelPivotTableSample.xlsx");
    let v = read(&b, "Tabelle1");
    assert_eq!(v["source"], "table");
    assert_eq!(v["columns"], json!(["Field1", "Field2", "Field3"]));
    assert_eq!(v["records"].as_array().unwrap().len(), 3);
    assert_eq!(v["total_records"], 3);
    assert!(v["records"][0].get("Field2").is_some());
    let col = read(&b, "Tabelle1[Field2]");
    assert_eq!(col["range"], "F2:F4");
    let e = xle_agent::read(&b, &ReadArgs { target: Some("Nope".into()), ..Default::default() }).unwrap_err();
    assert!(e.0.contains("tables: Tabelle1"), "{e}");
}

#[test]
fn set_and_diff_prove_only_edited_cells_changed() {
    let b = fixture("WithChartSheet.xlsx");
    let (out, rep) = xle_agent::apply(
        &b,
        &[edit("Sheet1!C2", json!(1)), edit("Sheet1!D2", json!("=C2*3")), edit("Sheet1!H40", json!("new"))],
        true,
    )
    .unwrap();
    assert_eq!(rep["cells_set"], 3);
    assert_eq!(rep["changes"][0]["before"], 889017);
    let d = xle_agent::diff(&b, &out, 50).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert_eq!(d["cells_changed"], 3);
    // Sheet, workbook.xml (recalc flag) and the 3 pivot caches reading Sheet1 (refresh flag).
    assert_eq!(d["parts"]["byte_identical"].as_u64().unwrap() + 5, d["parts"]["before"].as_u64().unwrap());
    assert_eq!(d["sheets"][0]["rest_of_sheet_identical"], true);
    let note = d["sheets"][0]["note"].as_str().unwrap();
    assert!(note.contains("A1:F13 → A1:H40") && note.contains("new <row>"), "{note}");
    assert_eq!(d["cells"][1]["after"]["f"], "=C2*3");
    let v = read(&out, "Sheet1!C2:D2");
    assert_eq!(v["rows"][0][0], 1);

    // Identical files.
    let d = xle_agent::diff(&b, &b, 10).unwrap();
    assert_eq!(d["cells_changed"], 0);
    assert_eq!(d["lossless"], true);
    assert!(d["verdict"].as_str().unwrap().contains("Nothing else changed"));
}

/// Rewrite one zip entry, to simulate a tool that touched something it should not have.
fn rewrite_part(bytes: &[u8], part: &str, f: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut w = zip::ZipWriter::new(Cursor::new(vec![]));
    for i in 0..z.len() {
        let mut e = z.by_index(i).unwrap();
        let name = e.name().unwrap().to_string();
        let mut data = vec![];
        e.read_to_end(&mut data).unwrap();
        if name == part {
            data = f(&data);
        }
        w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(&data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[test]
fn diff_flags_collateral_damage() {
    let b = fixture("WithChartSheet.xlsx");
    let chart = xle_core::Workbook::open(b.clone())
        .unwrap()
        .part_names()
        .into_iter()
        .find(|p| p.starts_with("xl/charts/chart"))
        .unwrap();
    let broken = rewrite_part(&b, &chart, |x| {
        String::from_utf8_lossy(x).replacen("<c:chart>", "<c:chart><!--x-->", 1).into_bytes()
    });
    let d = xle_agent::diff(&b, &broken, 10).unwrap();
    assert_eq!(d["lossless"], false);
    assert!(d["verdict"].as_str().unwrap().contains(&format!("ATTENTION: {chart} changed")), "{}", d["verdict"]);
    // Everything was recompressed by the rewrite but the content is the same.
    assert!(d["parts"]["recompressed_same_content"].as_array().unwrap().len() > 30);

    // A change inside the sheet outside any cell (e.g. sheet protection) is caught too.
    let sheet = "xl/worksheets/sheet1.xml";
    let broken = rewrite_part(&b, sheet, |x| {
        String::from_utf8_lossy(x)
            .replacen("</sheetData>", "</sheetData><sheetProtection sheet=\"1\"/>", 1)
            .into_bytes()
    });
    let d = xle_agent::diff(&b, &broken, 10).unwrap();
    assert_eq!(d["lossless"], false, "{}", d["verdict"]);
    assert_eq!(d["sheets"][0]["rest_of_sheet_identical"], false);

    // Widths given to columns that had the default are an addition: described, not flagged.
    let wide = rewrite_part(&b, sheet, |x| {
        String::from_utf8_lossy(x)
            .replacen(
                "<sheetData>",
                "<cols><col min=\"1\" max=\"1\" width=\"30\" customWidth=\"1\"/></cols><sheetData>",
                1,
            )
            .into_bytes()
    });
    let d = xle_agent::diff(&b, &wide, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    assert!(d["verdict"].as_str().unwrap().contains("column widths: A default→30"), "{}", d["verdict"]);
    // Changing a width that was set is flagged.
    let narrow = rewrite_part(&wide, sheet, |x| {
        String::from_utf8_lossy(x).replacen("width=\"30\"", "width=\"12\"", 1).into_bytes()
    });
    let d = xle_agent::diff(&wide, &narrow, 10).unwrap();
    assert_eq!(d["lossless"], false, "{}", d["verdict"]);
}

#[test]
fn edits_are_atomic_and_validated() {
    let b = fixture("WithChartSheet.xlsx");
    let e = xle_agent::apply(&b, &[edit("Sheet1!A1", json!(1)), edit("Nope!A1", json!(2))], true).unwrap_err();
    assert!(e.0.contains("no sheet named"), "{e}");
    let e = xle_agent::apply(&b, &[edit("Sheet1!A1:B2", json!(1))], true).unwrap_err();
    assert!(e.0.contains("4 cells"), "{e}");
    let e = xle_agent::apply(&b, &[edit("Chart2!A1", json!(1))], true).unwrap_err();
    assert!(e.0.contains("not a worksheet"), "{e}");
    // 2-D array fill, dates, explicit text.
    let (out, _) = xle_agent::apply(
        &b,
        &[
            edit("Sheet1!A20:B21", json!([[1, 2], [3, 4]])),
            edit("Sheet1!C20", json!({"date": "2024-01-31"})),
            edit("Sheet1!D20", json!("'=not a formula")),
        ],
        true,
    )
    .unwrap();
    let v = read(&out, "Sheet1!A20:D21");
    // The date gets a date format, so it reads back as a date, not the serial 45322.
    assert_eq!(v["rows"], json!([[1, 2, "2024-01-31", "=not a formula"], [3, 4, null, null]]));
}

#[test]
fn cli_end_to_end() {
    let dir = std::env::temp_dir().join(format!("xle-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = root().join("tests/fixtures/WithChartSheet.xlsx");
    let out = dir.join("out.xlsx");
    let s = |v: &[&str]| -> (i32, String, String) {
        let args: Vec<String> = v.iter().map(|x| x.to_string()).collect();
        xle_agent::cli::run(&args, &mut std::io::empty())
    };
    let (code, o, _) = s(&["summary", src.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(o.contains("7 sheets"));
    let (code, o, e) = s(&[
        "set",
        src.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--sheet",
        "Sheet1",
        "C2=5",
        "D2==C2*2",
        "--json",
    ]);
    assert_eq!(code, 0, "{e}");
    let v: Value = serde_json::from_str(&o).unwrap();
    assert_eq!(v["lossless"], true);
    assert_eq!(v["cells_set"], 2);
    let (code, o, _) = s(&["diff", src.to_str().unwrap(), out.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(o.contains("Sheet1!D2: 1140362.5 → =C2*2"), "{o}");
    let (code, o, _) = s(&["read", out.to_str().unwrap(), "Sheet1!C2:D2", "--formulas"]);
    assert_eq!(code, 0);
    // set computes what it wrote by default.
    assert!(o.contains("=C2*2 → 10"), "{o}");
    // --no-recalc leaves the result for the next calculation.
    let (code, _, e) = s(&[
        "set",
        src.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--sheet",
        "Sheet1",
        "C2=5",
        "D2==C2*2",
        "--no-recalc",
    ]);
    assert_eq!(code, 0, "{e}");
    let (_, o, _) = s(&["read", out.to_str().unwrap(), "Sheet1!C2:D2", "--formulas"]);
    assert!(o.contains("=C2*2 → (not calculated yet)"), "{o}");
    let (code, _, e) = s(&["set", src.to_str().unwrap(), "C2=5"]);
    assert_eq!(code, 2);
    assert!(e.contains("-o OUT"));
    let (code, _, _) = s(&["read", "/nonexistent.xlsx"]);
    assert_eq!(code, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Corpus (skipped when corpus/.cache is absent: run corpus/fetch.sh) ----

#[test]
fn corpus_budget_template_names_tables_and_fill() {
    let Some(b) = corpus("poi_monthly_budget.xlsx") else { return };
    let v = xle_agent::summary(&b, None).unwrap();
    assert_eq!(v["totals"]["tables"], 2);
    assert_eq!(v["totals"]["charts"], 1);
    let r = read(&b, "tblIncome");
    assert_eq!(r["records"][0], json!({"Item": "Income 1", "Amount": 2500}));
    let (out, rep) = xle_agent::apply(&b, &[edit("tblIncome[Amount]", json!([3000, 1200, 300]))], true).unwrap();
    assert_eq!(rep["cells_set"], 3);
    let d = xle_agent::diff(&b, &out, 10).unwrap();
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    // A name that is a formula cannot be written to.
    let e = xle_agent::apply(&b, &[edit("TotalMonthlyIncome", json!(1))], true).unwrap_err();
    assert!(e.0.contains("not a cell range"), "{e}");
}

#[test]
fn corpus_dates_and_formats() {
    let Some(b) = corpus("gov_us_eia_steo.xlsx") else { return };
    let v = xle_agent::read(&b, &ReadArgs { target: Some("Dates!D2".into()), formats: true, ..Default::default() })
        .unwrap();
    let d = v["rows"][0][0].as_str().unwrap();
    assert!(d.len() == 10 && d.as_bytes()[4] == b'-', "ISO date expected, got {d}");
    assert!(v["formats"].as_object().unwrap().keys().any(|k| k.contains("yyyy")));
}

#[test]
fn corpus_summary_and_lossless_edit_on_every_file() {
    let dir = root().join("corpus/.cache");
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    for f in rd.flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        if f.metadata().unwrap().len() > 5_000_000 {
            continue; // large files are covered by the benchmark
        }
        let b = std::fs::read(f.path()).unwrap();
        let s = xle_agent::summary(&b, Some(&name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let sheet = xle_agent::read::default_sheet(&xle_core::Workbook::open(b.clone()).unwrap()).unwrap();
        let _ = s;
        let target = format!("'{}'!A1", sheet.replace('\'', "''"));
        let (out, _) =
            xle_agent::apply(&b, &[edit(&target, json!("xle-edit"))], true).unwrap_or_else(|e| panic!("{name}: {e}"));
        let d = xle_agent::diff(&b, &out, 5).unwrap();
        assert_eq!(d["lossless"], true, "{name}: {}", d["verdict"]);
        assert_eq!(d["cells_changed"], 1, "{name}");
    }
}

#[test]
fn cli_help_for_one_command_and_typo_hints() {
    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        xle_agent::cli::run(&args, &mut std::io::empty())
    };
    // Top-level help starts with the one-sentence description.
    let (code, out, _) = run(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.replace('\n', " ").starts_with(xle_agent::cli::DESCRIPTION), "{out}");
    // Every listed command has its own help, which names it and its options.
    for c in xle_agent::cli::commands() {
        for args in [vec![c, "--help"], vec!["help", c], vec![c, "-h"]] {
            let (code, out, _) = run(&args);
            assert_eq!(code, 0, "{args:?}");
            assert!(
                out.starts_with(&format!(
                    "xle {}",
                    if c.contains("-cols") || c == "delete-rows" { "insert-rows" } else { c }
                )),
                "{args:?}: {out}"
            );
            assert!(out.len() < xle_agent::cli::USAGE.len() / 2, "{args:?} printed the whole usage");
        }
    }
    let (_, out, _) = run(&["set", "--help"]);
    assert!(out.contains("ASSIGN   TARGET=VALUE") && out.contains("--in-place"), "{out}");
    // A typo gets a suggestion and the usage exit code.
    let (code, _, err) = run(&["sumary", "x.xlsx"]);
    assert_eq!(code, 2);
    assert!(err.contains("did you mean `xle summary`"), "{err}");
    let (_, _, err) = run(&["frobnicate"]);
    assert!(!err.contains("did you mean"), "{err}");
}

#[test]
fn opening_a_file_that_is_not_a_workbook_says_what_to_do() {
    let dir = std::env::temp_dir().join(format!("xle-notbook-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("data.csv");
    std::fs::write(&csv, "a,b\n1,2\n").unwrap();
    let args = vec!["summary".to_string(), csv.to_string_lossy().into_owned()];
    let (code, _, err) = xle_agent::cli::run(&args, &mut std::io::empty());
    assert_eq!(code, 1);
    assert!(err.contains("not an Excel workbook") && err.contains("xle import"), "{err}");
    let broken = dir.join("broken.xlsx");
    std::fs::write(&broken, b"PK\x03\x04 truncated").unwrap();
    let args = vec!["summary".to_string(), broken.to_string_lossy().into_owned()];
    let (_, _, err) = xle_agent::cli::run(&args, &mut std::io::empty());
    assert!(err.contains("damaged or incomplete"), "{err}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn circular_formula_is_not_computed_and_never_stores_an_engine_error() {
    let dir = std::env::temp_dir().join(format!("xle-circ-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("c.xlsx");
    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        xle_agent::cli::run(&args, &mut std::io::empty())
    };
    let o = out.to_string_lossy().into_owned();
    let (code, text, err) = run(&["new", &o, "A1=1", "B1==B1+A1"]);
    assert_eq!(code, 0, "{err}");
    assert!(text.contains("not computed Sheet1!B1: circular reference"), "{text}");
    let (_, xml, _) = run(&["xml", &o, "Sheet1!B1"]);
    assert!(!xml.contains("#CIRC!") && !xml.contains("t=\"e\""), "{xml}");
    // --as-values refuses and writes nothing.
    let o2 = dir.join("v.xlsx").to_string_lossy().into_owned();
    let (code, _, err) = run(&["set", &o, "-o", &o2, "C1==C1*2", "--as-values"]);
    assert_eq!(code, 1);
    assert!(err.contains("circular reference"), "{err}");
    assert!(!std::path::Path::new(&o2).exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cli_write_ends_with_the_one_line_proof() {
    // Agents end an edit reply with this line: the cells written, the formula results that moved
    // with them, and that nothing else changed. Not after an insert, where cells only moved.
    let dir = std::env::temp_dir().join(format!("xle-proof-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = root().join("docs/samples/monthly-report.xlsx");
    let s = |v: &[&str]| -> (i32, String, String) {
        let args: Vec<String> = v.iter().map(|x| x.to_string()).collect();
        xle_agent::cli::run(&args, &mut std::io::empty())
    };
    let out = dir.join("oct.xlsx");
    let (code, o, e) =
        s(&["set", src.to_str().unwrap(), "-o", out.to_str().unwrap(), "Data!B11=48200", "Data!C11=39100"]);
    assert_eq!(code, 0, "{e}");
    assert!(
        o.contains("in one line (end your reply with it): Only Data!B11 and Data!C11 changed (plus 8 formula result(s) that depend on them); everything else is byte-identical.\n"),
        "{o}"
    );
    let (_, o, _) = s(&["set", src.to_str().unwrap(), "-o", out.to_str().unwrap(), "Data!F2=x", "--json"]);
    let v: Value = serde_json::from_str(&o).unwrap();
    let p = v["proof"].as_str().unwrap();
    assert!(p.starts_with("Only Data!F1 and Data!F2 changed; also: table Monthly grew"), "{p}");
    let (_, o, _) = s(&["columns", src.to_str().unwrap(), "-o", out.to_str().unwrap(), "Data!B:B", "--width", "20"]);
    assert!(o.contains("Only this changed: Data: column widths: B 12→20. Nothing else changed."), "{o}");
    let (_, o, _) = s(&["insert-rows", src.to_str().unwrap(), "-o", out.to_str().unwrap(), "Data!5"]);
    assert!(!o.contains("in one line"), "{o}");
}
