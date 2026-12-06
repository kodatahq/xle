// probe <ironcalc|formualizer> <fixture.xlsx> <targets.json> <values.json>
use serde_json::{json, Value};
use std::collections::HashMap;

fn coords(r: &str) -> (u32, u32) {
    let b = r.as_bytes();
    let mut i = 0;
    let mut col = 0u32;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        col = col * 26 + (b[i].to_ascii_uppercase() - b'A' + 1) as u32;
        i += 1;
    }
    (r[i..].parse().unwrap(), col)
}

/// Engine value as a comparable scalar.
#[derive(Debug, Clone, PartialEq)]
enum V { N(f64), S(String), B(bool), E(String), Empty }

fn same(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::N(x), V::N(y)) => (x - y).abs() <= 1e-9_f64.max(1e-9 * x.abs().max(y.abs())),
        (V::E(x), V::E(y)) => x.trim_end_matches('!').eq_ignore_ascii_case(y.trim_end_matches('!')) || (x.starts_with('#') && y.starts_with('#') && x[..3] == y[..3]),
        (V::S(x), V::Empty) | (V::Empty, V::S(x)) => x.is_empty(),
        _ => a == b,
    }
}

/// corpus mode: compare engine values with Excel's cached values for every formula cell.
fn corpus(engine: &str, path: &str) {
    use xle_core::{CellValue, Workbook};
    let bytes = std::fs::read(path).unwrap();
    let mut ours = Workbook::open(bytes.clone()).unwrap();
    let mut cases = vec![];
    for s in ours.sheets().to_vec() {
        if s.kind != xle_core::SheetKind::Worksheet { continue; }
        for (at, c) in ours.cells(&s.name).unwrap_or_default() {
            if let Some(f) = c.formula {
                let v = match c.value {
                    CellValue::Number(n) => V::N(n),
                    CellValue::String(x) => V::S(x),
                    CellValue::Bool(b) => V::B(b),
                    CellValue::Error(e) => V::E(e),
                    CellValue::Empty => V::Empty,
                };
                cases.push((s.name.clone(), at.row, at.col, f, v));
            }
        }
    }
    let t0 = std::time::Instant::now();
    let got: Vec<Option<V>> = match engine {
        "ironcalc" => {
            let wb = match ironcalc::import::load_from_xlsx_bytes(&bytes, "f", "en", "UTC") { Ok(w) => w, Err(e) => { println!("{{\"file\":{:?},\"error\":{:?}}}", path, e.to_string()); return; } };
            let mut m = match ironcalc_base::Model::from_workbook(wb, "en") { Ok(m) => m, Err(e) => { println!("{{\"file\":{:?},\"error\":{:?}}}", path, e); return; } };
            m.evaluate();
            let idx: HashMap<String, u32> = m.get_worksheets_properties().iter().enumerate().map(|(i, p)| (p.name.clone(), i as u32)).collect();
            cases.iter().map(|(s, r, c, _, _)| {
                let si = idx.get(s)?;
                Some(match m.get_cell_value_by_index(*si, *r as i32, *c as i32).ok()? {
                    ironcalc_base::cell::CellValue::Number(n) => V::N(n),
                    ironcalc_base::cell::CellValue::String(x) if x.starts_with('#') && (x.ends_with('!') || x.ends_with('?') || x == "#N/A") => V::E(x),
                    ironcalc_base::cell::CellValue::String(x) => V::S(x),
                    ironcalc_base::cell::CellValue::Boolean(b) => V::B(b),
                    ironcalc_base::cell::CellValue::None => V::Empty,
                })
            }).collect()
        }
        _ => {
            use formualizer_workbook::{LiteralValue, LoadStrategy, NativeXlsxAdapter, SpreadsheetReader, Workbook as FW, WorkbookConfig};
            let ad = match NativeXlsxAdapter::open_bytes(bytes.clone()) { Ok(a) => a, Err(e) => { println!("{{\"file\":{:?},\"error\":{:?}}}", path, e.to_string()); return; } };
            let mut wb = match FW::from_reader(ad, LoadStrategy::EagerAll, WorkbookConfig::ephemeral()) { Ok(w) => w, Err(e) => { println!("{{\"file\":{:?},\"error\":{:?}}}", path, e.to_string()); return; } };
            let _ = wb.evaluate_all();
            cases.iter().map(|(s, r, c, _, _)| {
                let v = wb.get_value(s, *r, *c)?;
                let v = if let LiteralValue::Array(a) = &v { a.first()?.first()?.clone() } else { v };
                Some(match v {
                    LiteralValue::Int(i) => V::N(i as f64),
                    LiteralValue::Number(n) => V::N(n),
                    LiteralValue::Text(x) => V::S(x),
                    LiteralValue::Boolean(b) => V::B(b),
                    LiteralValue::Error(e) => V::E(e.kind.to_string()),
                    LiteralValue::Empty => V::Empty,
                    other => V::N(other.as_serial_number()?),
                })
            }).collect()
        }
    };
    let ms = t0.elapsed().as_millis();
    let mut ok = 0; let mut bad = vec![];
    for (c, g) in cases.iter().zip(&got) {
        match g { Some(g) if same(g, &c.4) => ok += 1, _ => bad.push(format!("{}!{}{} ={} excel={:?} got={:?}", c.0, xle_core::cellref::col_to_letters(c.2), c.1, c.3, c.4, g)) }
    }
    println!("{}", json!({"file": path.rsplit('/').next(), "formulas": cases.len(), "match": ok, "ms": ms, "examples": bad.iter().take(6).collect::<Vec<_>>()}));
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a[1] == "corpus" { return corpus(&a[2], &a[3]); }
    let (engine, fixture, targets, out) = (&a[1], &a[2], &a[3], &a[4]);
    let targets: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(targets).unwrap()).unwrap();
    let bytes = std::fs::read(fixture).unwrap();
    let mut res = serde_json::Map::new();
    match engine.as_str() {
        "ironcalc" => {
            let wb = ironcalc::import::load_from_xlsx_bytes(&bytes, "f", "en", "UTC").expect("load");
            let mut m = ironcalc_base::Model::from_workbook(wb, "en").expect("model");
            m.evaluate();
            let idx: HashMap<String, u32> =
                m.get_worksheets_properties().iter().enumerate().map(|(i, p)| (p.name.clone(), i as u32)).collect();
            for t in &targets {
                let (s, r) = (t["sheet"].as_str().unwrap(), t["ref"].as_str().unwrap());
                let key = format!("{s}!{r}");
                let v = match idx.get(s) {
                    None => Value::Null,
                    Some(si) => {
                        let (row, col) = coords(r);
                        match m.get_cell_value_by_index(*si, row as i32, col as i32) {
                            Ok(ironcalc_base::cell::CellValue::Number(n)) => json!(n),
                            Ok(ironcalc_base::cell::CellValue::String(x)) if x.is_empty() => Value::Null,
                            Ok(ironcalc_base::cell::CellValue::String(x)) => json!(x),
                            Ok(ironcalc_base::cell::CellValue::Boolean(b)) => json!(b),
                            _ => Value::Null,
                        }
                    }
                };
                res.insert(key, v);
            }
        }
        "formualizer" => {
            use formualizer_workbook::{LiteralValue, LoadStrategy, NativeXlsxAdapter, SpreadsheetReader, Workbook, WorkbookConfig};
            let ad = NativeXlsxAdapter::open_bytes(bytes).expect("open");
            let mut wb = Workbook::from_reader(ad, LoadStrategy::EagerAll, WorkbookConfig::ephemeral()).expect("load");
            let _ = wb.evaluate_all();
            for t in &targets {
                let (s, r) = (t["sheet"].as_str().unwrap(), t["ref"].as_str().unwrap());
                let (row, col) = coords(r);
                let v = match wb.get_value(s, row, col) {
                    Some(LiteralValue::Int(i)) => json!(i as f64),
                    Some(LiteralValue::Number(n)) => json!(n),
                    Some(LiteralValue::Text(x)) if x.is_empty() => Value::Null,
                    Some(LiteralValue::Text(x)) => json!(x),
                    Some(LiteralValue::Boolean(b)) => json!(b),
                    Some(LiteralValue::Error(e)) => json!(e.kind.to_string()),
                    Some(LiteralValue::Array(a)) => match a.first().and_then(|r| r.first()) {
                        Some(LiteralValue::Number(n)) => json!(n),
                        Some(LiteralValue::Int(i)) => json!(*i as f64),
                        Some(LiteralValue::Text(x)) => json!(x),
                        Some(LiteralValue::Boolean(b)) => json!(b),
                        Some(LiteralValue::Error(e)) => json!(e.kind.to_string()),
                        _ => Value::Null,
                    },
                    Some(LiteralValue::Date(_) | LiteralValue::DateTime(_) | LiteralValue::Time(_) | LiteralValue::Duration(_)) => {
                        // Serial numbers.
                        match wb.get_value(s, row, col).unwrap().as_serial_number() {
                            Some(n) => json!(n),
                            None => Value::Null,
                        }
                    }
                    _ => Value::Null,
                };
                res.insert(format!("{s}!{r}"), v);
            }
        }
        _ => panic!("engine"),
    }
    std::fs::write(out, serde_json::to_string(&Value::Object(res)).unwrap()).unwrap();
}
