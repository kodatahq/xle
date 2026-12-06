//! Edit one cell of one file and report time. Usage: edit_one <in> <out> <sheet> <cell> <value>
use xle_core::{CellValue, Workbook};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = std::time::Instant::now();
    let mut wb = Workbook::open(std::fs::read(&a[1]).unwrap()).unwrap();
    wb.set_value(&a[3], &a[4], CellValue::String(a[5].clone())).unwrap();
    let out = wb.save().unwrap();
    eprintln!("{:?}", t.elapsed());
    std::fs::write(&a[2], out).unwrap();
}
