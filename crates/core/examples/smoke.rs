//! Edit A1 on the first worksheet of every .xlsx/.xlsm in a directory, save,
//! re-open and check the value. Usage: cargo run --release --example smoke -- <dir>
use xle_core::{CellValue, SheetKind, Workbook};

fn main() {
    let dir = std::env::args().nth(1).expect("dir");
    let (mut ok, mut fail) = (0, 0);
    let mut entries: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        if !matches!(ext.as_str(), "xlsx" | "xlsm" | "xltx" | "xltm") {
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let res = (|| -> Result<(), String> {
            let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
            let mut wb = Workbook::open(bytes).map_err(|e| format!("open: {e}"))?;
            let sheet = match wb.sheets().iter().find(|s| s.kind == SheetKind::Worksheet) {
                Some(s) => s.name.clone(),
                None => return Ok(()),
            };
            wb.set_value(&sheet, "A1", CellValue::String("EDITED".into())).map_err(|e| format!("edit: {e}"))?;
            let out = wb.save().map_err(|e| format!("save: {e}"))?;
            let mut wb2 = Workbook::open(out).map_err(|e| format!("reopen: {e}"))?;
            let v = wb2.get_cell(&sheet, "A1").map_err(|e| format!("reread: {e}"))?.value;
            if v != CellValue::String("EDITED".into()) {
                return Err(format!("value mismatch: {v:?}"));
            }
            wb2.cells(&sheet).map_err(|e| format!("cells: {e}"))?;
            Ok(())
        })();
        match res {
            Ok(()) => ok += 1,
            Err(e) => {
                fail += 1;
                println!("FAIL {name}: {e}");
            }
        }
    }
    println!("ok={ok} fail={fail}");
}
