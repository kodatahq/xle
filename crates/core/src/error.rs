use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("cannot open the workbook: the file is damaged or incomplete (zip error: {0})")]
    Zip(#[from] zip::result::ZipError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed XML: {0}")]
    Xml(String),
    #[error("invalid package: {0}")]
    Package(String),
    #[error("sheet not found: {0}")]
    SheetNotFound(String),
    #[error("not a worksheet (chartsheet or dialogsheet): {0}")]
    NotAWorksheet(String),
    #[error("invalid cell reference: {0}")]
    InvalidRef(String),
    #[error("cell {0} is part of an array or data-table formula range {1}; edit the whole range in Excel")]
    ArrayFormula(String, String),
    #[error("{0}")]
    TableHeader(String),
    /// A structural change that cannot be done without breaking the file.
    #[error("refused: {0}")]
    Refused(String),
    #[error("this is a legacy .xls file or a password-protected workbook; xle edits .xlsx/.xlsm: convert a .xls with `xle import FILE.xls -o FILE.xlsx` (formatting is not carried over); remove a password in Excel")]
    Encrypted,
    #[error("not an Excel workbook: .xlsx and .xlsm files are zip packages and this file is not one. A CSV or text file has to be imported first (`xle import FILE.csv -o FILE.xlsx`, or xlsx_create with `from`)")]
    NotAWorkbook,
}

pub type Result<T> = std::result::Result<T, Error>;
