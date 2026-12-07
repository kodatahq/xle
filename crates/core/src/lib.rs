//! # xle
//!
//! Lossless round-trip XLSX editing. Open an existing workbook, change cells,
//! save: every part you did not touch (charts, pivots, drawings, VBA, custom
//! XML, unknown extensions…) is copied byte-for-byte, still compressed, and
//! inside an edited worksheet only the edited `<c>` elements change.
//!
//! ```no_run
//! use xle_core::{Workbook, CellValue};
//! let bytes = std::fs::read("report.xlsx").unwrap();
//! let mut wb = Workbook::open(bytes).unwrap();
//! wb.set_value("Sheet1", "B2", CellValue::Number(42.0)).unwrap();
//! wb.set_formula("Sheet1", "B3", "B2*2").unwrap();
//! std::fs::write("report.out.xlsx", wb.save().unwrap()).unwrap();
//! ```

pub mod cellref;
pub mod charts;
mod create;
mod delete;
mod error;
pub mod formula;
pub mod hyperlinks;
pub mod images;
pub mod layout;
pub mod notes;
mod package;
pub mod refs;
pub mod rels;
mod rename;
pub mod rules;
mod sheet;
pub mod sheets;
pub mod shift;
mod spill;
pub mod structure;
pub mod styles;
pub mod tables;
pub mod visibility;
mod workbook;
pub mod xml;

pub use cellref::{CellRef, Range};
pub use create::{blank_xlsx, check_defined_name};
pub use delete::DeleteReport;
pub use error::{Error, Result};
pub use layout::ColChange;
pub use package::{check_unzipped_size, check_zip_bytes, max_unzipped_bytes, read_entry, DEFAULT_MAX_UNZIPPED_BYTES};
pub use rename::RenameReport;
pub use sheet::{Cell, CellValue};
pub use structure::{PivotCacheDef, PivotSource, TableDef};
pub use styles::{StyleChange, Styles};
pub use workbook::{SaveOptions, SheetInfo, SheetKind, Workbook};
