//! Node.js binding (napi-rs). The ergonomic API lives in `index.js`; this is
//! the thin native layer underneath it.

use napi::bindgen_prelude::*;
use napi_derive::napi;
use xle_core::{CellValue, SheetKind};

fn err(e: xle_core::Error) -> Error {
    Error::new(Status::GenericFailure, e.to_string())
}

#[napi(object)]
pub struct NativeCell {
    /// "empty" | "number" | "string" | "boolean" | "error"
    pub kind: String,
    pub number: Option<f64>,
    pub text: Option<String>,
    pub boolean: Option<bool>,
    pub formula: Option<String>,
    pub style: Option<u32>,
}

#[napi(object)]
pub struct NativeSheetInfo {
    pub name: String,
    /// "worksheet" | "chartsheet" | "dialogsheet" | "other"
    pub kind: String,
    pub state: String,
}

fn to_native(c: xle_core::Cell) -> NativeCell {
    let mut n = NativeCell {
        kind: "empty".into(),
        number: None,
        text: None,
        boolean: None,
        formula: c.formula,
        style: c.style,
    };
    match c.value {
        CellValue::Empty => {}
        CellValue::Number(x) => {
            n.kind = "number".into();
            n.number = Some(x);
        }
        CellValue::String(s) => {
            n.kind = "string".into();
            n.text = Some(s);
        }
        CellValue::Bool(b) => {
            n.kind = "boolean".into();
            n.boolean = Some(b);
        }
        CellValue::Error(e) => {
            n.kind = "error".into();
            n.text = Some(e);
        }
    }
    n
}

#[napi]
pub struct NativeWorkbook {
    inner: xle_core::Workbook,
}

#[napi]
impl NativeWorkbook {
    #[napi(factory)]
    pub fn open(data: &[u8]) -> Result<Self> {
        Ok(NativeWorkbook { inner: xle_core::Workbook::open(data.to_vec()).map_err(err)? })
    }

    #[napi]
    pub fn sheets(&self) -> Vec<NativeSheetInfo> {
        self.inner
            .sheets()
            .iter()
            .map(|s| NativeSheetInfo {
                name: s.name.clone(),
                kind: match s.kind {
                    SheetKind::Worksheet => "worksheet",
                    SheetKind::Chartsheet => "chartsheet",
                    SheetKind::Dialogsheet => "dialogsheet",
                    SheetKind::Other => "other",
                }
                .into(),
                state: s.state.clone(),
            })
            .collect()
    }

    #[napi]
    pub fn get_cell(&mut self, sheet: String, reference: String) -> Result<NativeCell> {
        self.inner.get_cell(&sheet, &reference).map(to_native).map_err(err)
    }

    /// All non-empty cells as [ref, cell] pairs, row-major.
    #[napi]
    pub fn cells(&mut self, sheet: String) -> Result<Vec<(String, NativeCell)>> {
        Ok(self.inner.cells(&sheet).map_err(err)?.into_iter().map(|(r, c)| (r.to_a1(), to_native(c))).collect())
    }

    #[napi]
    pub fn dimension(&mut self, sheet: String) -> Result<Option<String>> {
        Ok(self.inner.dimension(&sheet).map_err(err)?.map(|r| r.to_a1()))
    }

    #[napi]
    pub fn set_number(&mut self, sheet: String, reference: String, value: f64) -> Result<()> {
        self.inner.set_value(&sheet, &reference, CellValue::Number(value)).map_err(err)
    }

    #[napi]
    pub fn set_string(&mut self, sheet: String, reference: String, value: String) -> Result<()> {
        self.inner.set_value(&sheet, &reference, CellValue::String(value)).map_err(err)
    }

    #[napi]
    pub fn set_boolean(&mut self, sheet: String, reference: String, value: bool) -> Result<()> {
        self.inner.set_value(&sheet, &reference, CellValue::Bool(value)).map_err(err)
    }

    #[napi]
    pub fn set_error(&mut self, sheet: String, reference: String, value: String) -> Result<()> {
        self.inner.set_value(&sheet, &reference, CellValue::Error(value)).map_err(err)
    }

    #[napi]
    pub fn set_formula(&mut self, sheet: String, reference: String, formula: String) -> Result<()> {
        self.inner.set_formula(&sheet, &reference, &formula).map_err(err)
    }

    #[napi]
    pub fn clear(&mut self, sheet: String, reference: String) -> Result<()> {
        self.inner.clear(&sheet, &reference).map_err(err)
    }

    #[napi]
    pub fn set_recalc_on_open(&mut self, on: bool) {
        self.inner.options.recalc_on_open = on;
    }

    #[napi]
    pub fn save(&mut self) -> Result<Buffer> {
        Ok(self.inner.save().map_err(err)?.into())
    }
}

#[napi(object)]
pub struct AgentResult {
    /// JSON-encoded result.
    pub json: String,
    /// Compact text / markdown rendering of the result.
    pub text: String,
    /// New file bytes (`set` / `fill` only).
    pub bytes: Option<Buffer>,
}

/// Agent operations: `summary`, `read`, `set`, `fill` (one input file) and
/// `diff` (two). `args` is a JSON string; see the xle-agent docs.
#[napi]
pub fn agent_call(op: String, inputs: Vec<Buffer>, args: String) -> Result<AgentResult> {
    let refs: Vec<&[u8]> = inputs.iter().map(|b| b.as_ref()).collect();
    let r = xle_agent::call_json(&op, &refs, &args).map_err(|e| Error::new(Status::InvalidArg, e.0))?;
    Ok(AgentResult { json: r.json.to_string(), text: r.text, bytes: r.bytes.map(Into::into) })
}

#[napi(object)]
pub struct CliResult {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Run the `xle` command line with the given arguments (without the program name).
#[napi]
pub fn cli_run(argv: Vec<String>) -> CliResult {
    let (code, stdout, stderr) = xle_agent::cli::run(&argv, &mut std::io::stdin());
    CliResult { code, stdout, stderr }
}
