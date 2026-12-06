//! Data validation and conditional formatting authoring.

use serde_json::{json, Value};
use std::io::{Cursor, Read};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}
fn check(before: &[u8], after: &[u8], rep: &Value) -> Value {
    let allow: Vec<String> =
        rep["settings_changed"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    xle_agent::diff::diff_allow(before, after, 10, &allow).unwrap()
}
fn call(op: &str, b: &[u8], args: Value) -> xle_agent::CallResult {
    xle_agent::call(op, &[b], &args).unwrap_or_else(|e| panic!("{op}: {e}"))
}
fn blank() -> Vec<u8> {
    xle_agent::layout::create(&["Orders".into(), "Lists".into()], &[]).unwrap().1
}

#[test]
fn validation_kinds_and_replace() {
    let b = blank();
    let r = call("validate", &b, json!({"targets": ["Orders!A2:A50"], "list": ["Open", "Done"], "prompt": "Pick one"}));
    let x = part(r.bytes.as_ref().unwrap(), "xl/worksheets/sheet1.xml");
    assert!(x.contains(r#"<formula1>"Open,Done"</formula1>"#), "{x}");
    assert!(x.contains(r#"showInputMessage="1""#) && x.contains(r#"prompt="Pick one""#), "{x}");
    let d = check(&b, r.bytes.as_ref().unwrap(), &r.json);
    assert_eq!(d["lossless"], true, "{}", d["verdict"]);
    let b2 = r.bytes.unwrap();
    // Overlap refused, then replaced.
    let e = xle_agent::call("validate", &[&b2], &json!({"targets": ["Orders!A10"], "whole": ">=0"})).err().unwrap();
    assert!(e.to_string().contains("replace"), "{e}");
    let r = call("validate", &b2, json!({"targets": ["Orders!A10"], "whole": ">=0", "replace": true}));
    let x = part(r.bytes.as_ref().unwrap(), "xl/worksheets/sheet1.xml");
    assert!(x.contains(r#"sqref="A2:A9 A11:A50""#), "{x}");
    for (k, v) in [
        ("decimal", "between 0 and 1"),
        ("date", "2025-01-01..2025-12-31"),
        ("text_length", "<=50"),
        ("custom", "=COUNTIF($A:$A,A2)=1"),
    ] {
        let r = call("validate", &b, json!({"targets": ["Orders!B2:B9"], k: v}));
        assert!(part(r.bytes.as_ref().unwrap(), "xl/worksheets/sheet1.xml").contains("<dataValidation "), "{k}");
    }
    assert!(xle_agent::call("validate", &[&b], &json!({"targets": ["Orders!B2"], "whole": "lots"})).is_err());
    assert!(xle_agent::call("validate", &[&b], &json!({"targets": ["Orders!B2"]})).is_err());
    // Remove.
    let r = call("validate", &b2, json!({"targets": ["Orders!A:A"], "remove": true}));
    assert!(!part(r.bytes.as_ref().unwrap(), "xl/worksheets/sheet1.xml").contains("dataValidation"));
}

#[test]
fn conditional_formats_and_styles() {
    let b = blank();
    let mut cur = b.clone();
    for args in [
        json!({"when": ">100"}),
        json!({"when": "between 1 and 5", "fill": "yellow"}),
        json!({"formula": "=$B2>$C2", "bold": true, "color": "red"}),
        json!({"contains": "late"}),
        json!({"duplicates": true}),
        json!({"top": 10, "percent": true}),
        json!({"below_average": true}),
        json!({"color_scale": true}),
        json!({"color_scale": ["white", "green"]}),
        json!({"data_bar": "orange"}),
    ] {
        let mut a = args.clone();
        a["targets"] = json!(["Orders!B2:B100"]);
        let r = call("cond_format", &cur, a);
        let next = r.bytes.clone().unwrap();
        let d = check(&cur, &next, &r.json);
        assert_eq!(d["lossless"], true, "{args}: {}", d["verdict"]);
        cur = next;
    }
    let x = part(&cur, "xl/worksheets/sheet1.xml");
    assert_eq!(x.matches("<conditionalFormatting ").count(), 10);
    assert!(x.contains(r#"priority="10""#));
    assert!(x.contains(r#"<formula>NOT(ISERROR(SEARCH("late",B2)))</formula>"#), "{x}");
    let st = part(&cur, "xl/styles.xml");
    assert!(st.contains(r#"<dxfs count="3">"#), "{st}");
    let r = call("cond_format", &cur, json!({"targets": ["Orders!B:B"], "remove": true}));
    assert!(!part(r.bytes.as_ref().unwrap(), "xl/worksheets/sheet1.xml").contains("conditionalFormatting"));
    assert!(xle_agent::call(
        "cond_format",
        &[&b],
        &json!({"targets": ["Orders!B2"], "when": ">1", "duplicates": true})
    )
    .is_err());
}

/// On every corpus file: add a validation and a conditional format far from the data; lossless
/// apart from those, priorities after existing rules (x14 included).
#[test]
fn corpus_rules_are_lossless() {
    let d = root().join("corpus/.cache");
    let Ok(rd) = std::fs::read_dir(&d) else { return };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    for n in names
        .iter()
        .filter(|n| (n.ends_with(".xlsx") || n.ends_with(".xlsm")) && !n.contains("huge") && !n.contains("large"))
    {
        let b = std::fs::read(d.join(n)).unwrap();
        let sm = xle_agent::summary(&b, None).unwrap();
        let sheet = sm["sheets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["kind"].as_str().unwrap_or("worksheet") == "worksheet")
            .unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string();
        let q = format!("'{}'!ZZ5:ZZ9", sheet.replace('\'', "''"));
        for (op, args) in [
            ("validate", json!({"targets": [q.clone()], "list": "a,b"})),
            ("cond_format", json!({"targets": [q.clone()], "when": ">1"})),
            ("cond_format", json!({"targets": [q.clone()], "color_scale": true})),
        ] {
            match xle_agent::call(op, &[&b], &args) {
                Ok(r) => {
                    let out = r.bytes.clone().unwrap();
                    let dd = check(&b, &out, &r.json);
                    assert_eq!(dd["lossless"], true, "{n} {op}: {}", dd["verdict"]);
                }
                Err(e) => panic!("{n} {op}: {e}"),
            }
        }
    }
}
