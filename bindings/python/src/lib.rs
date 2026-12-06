//! Python binding (pyo3).
//!
//! ```python
//! import xle
//! wb = xle.open(open("in.xlsx", "rb").read())
//! wb["Sheet1"]["B2"] = 42
//! wb["Sheet1"].set_formula("B3", "B2*2")
//! open("out.xlsx", "wb").write(wb.save())
//! ```

use engine::{CellValue, Error};
use pyo3::exceptions::{PyKeyError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyFloat, PyInt, PyString};

fn err(e: Error) -> PyErr {
    match e {
        Error::SheetNotFound(_) => PyKeyError::new_err(e.to_string()),
        _ => PyValueError::new_err(e.to_string()),
    }
}

fn to_py(py: Python<'_>, v: CellValue) -> PyResult<Py<PyAny>> {
    Ok(match v {
        CellValue::Empty => py.None(),
        CellValue::Number(n) => n.into_pyobject(py)?.into_any().unbind(),
        CellValue::String(s) => s.into_pyobject(py)?.into_any().unbind(),
        CellValue::Bool(b) => PyBool::new(py, b).to_owned().into_any().unbind(),
        CellValue::Error(e) => CellErrorValue { code: e }.into_pyobject(py)?.into_any().unbind(),
    })
}

/// An Excel error value such as `#N/A`.
#[pyclass(name = "CellError", frozen, from_py_object)]
#[derive(Clone)]
struct CellErrorValue {
    #[pyo3(get)]
    code: String,
}

#[pymethods]
impl CellErrorValue {
    #[new]
    fn new(code: String) -> Self {
        CellErrorValue { code }
    }
    fn __repr__(&self) -> String {
        format!("CellError({:?})", self.code)
    }
    fn __eq__(&self, other: PyRef<'_, CellErrorValue>) -> bool {
        self.code == other.code
    }
}

#[pyclass(unsendable)]
struct Workbook {
    inner: engine::Workbook,
}

#[pymethods]
impl Workbook {
    #[getter]
    fn sheet_names(&self) -> Vec<String> {
        self.inner.sheet_names()
    }

    fn __getitem__(slf: Bound<'_, Self>, name: String) -> PyResult<Sheet> {
        if !slf.borrow().inner.sheet_names().iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            return Err(PyKeyError::new_err(format!("sheet not found: {name}")));
        }
        Ok(Sheet { wb: slf.unbind(), name })
    }

    #[setter]
    fn set_recalc_on_open(&mut self, on: bool) {
        self.inner.options.recalc_on_open = on;
    }

    fn save<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let out = self.inner.save().map_err(err)?;
        Ok(PyBytes::new(py, &out))
    }
}

#[pyclass(unsendable)]
struct Sheet {
    wb: Py<Workbook>,
    #[pyo3(get)]
    name: String,
}

#[pymethods]
impl Sheet {
    fn __getitem__(&self, py: Python<'_>, reference: &str) -> PyResult<Py<PyAny>> {
        let c = self.wb.borrow_mut(py).inner.get_cell(&self.name, reference).map_err(err)?;
        to_py(py, c.value)
    }

    fn __setitem__(&self, py: Python<'_>, reference: &str, value: Bound<'_, PyAny>) -> PyResult<()> {
        let v = if value.is_none() {
            CellValue::Empty
        } else if value.is_instance_of::<PyBool>() {
            CellValue::Bool(value.extract()?)
        } else if value.is_instance_of::<PyInt>() || value.is_instance_of::<PyFloat>() {
            CellValue::Number(value.extract()?)
        } else if value.is_instance_of::<PyString>() {
            CellValue::String(value.extract()?)
        } else if let Ok(e) = value.cast::<CellErrorValue>() {
            CellValue::Error(e.get().code.clone())
        } else {
            return Err(PyTypeError::new_err("unsupported cell value type"));
        };
        let mut wb = self.wb.borrow_mut(py);
        match v {
            CellValue::Empty => wb.inner.clear(&self.name, reference),
            v => wb.inner.set_value(&self.name, reference, v),
        }
        .map_err(err)
    }

    fn formula(&self, py: Python<'_>, reference: &str) -> PyResult<Option<String>> {
        Ok(self.wb.borrow_mut(py).inner.get_cell(&self.name, reference).map_err(err)?.formula)
    }

    fn set_formula(&self, py: Python<'_>, reference: &str, formula: &str) -> PyResult<()> {
        self.wb.borrow_mut(py).inner.set_formula(&self.name, reference, formula).map_err(err)
    }

    /// All non-empty cells as (ref, value) tuples, row-major.
    fn cells(&self, py: Python<'_>) -> PyResult<Vec<(String, Py<PyAny>)>> {
        let cells = self.wb.borrow_mut(py).inner.cells(&self.name).map_err(err)?;
        cells.into_iter().map(|(r, c)| Ok((r.to_a1(), to_py(py, c.value)?))).collect()
    }
}

/// Open a workbook from bytes.
#[pyfunction]
fn open(data: &[u8]) -> PyResult<Workbook> {
    Ok(Workbook { inner: engine::Workbook::open(data.to_vec()).map_err(err)? })
}

/// Agent operations on file bytes: `summary`, `read`, `set`, `fill` (one
/// input) and `diff` (two). `args` is a JSON string. Returns
/// `(result_json, text, new_bytes_or_None)`.
#[pyfunction]
#[pyo3(signature = (op, inputs, args = "{}"))]
fn agent_call<'py>(
    py: Python<'py>,
    op: &str,
    inputs: Vec<Vec<u8>>,
    args: &str,
) -> PyResult<(String, String, Option<Bound<'py, PyBytes>>)> {
    let refs: Vec<&[u8]> = inputs.iter().map(|b| b.as_slice()).collect();
    let r = agent::call_json(op, &refs, args).map_err(|e| pyo3::exceptions::PyValueError::new_err(e.0))?;
    Ok((r.json.to_string(), r.text, r.bytes.map(|b| PyBytes::new(py, &b))))
}

/// Run the `xle` CLI with `argv` (without the program name). Returns (code, stdout, stderr).
#[pyfunction]
fn cli_run(argv: Vec<String>) -> (i32, String, String) {
    agent::cli::run(&argv, &mut std::io::stdin())
}

/// Console-script entry point for `xle` (reads sys.argv, writes sys.stdout/stderr).
#[pyfunction]
fn cli(py: Python<'_>) -> PyResult<i32> {
    let sys = py.import("sys")?;
    let argv: Vec<String> = sys.getattr("argv")?.extract()?;
    let (code, out, err) = agent::cli::run(argv.get(1..).unwrap_or(&[]), &mut std::io::stdin());
    sys.getattr("stdout")?.call_method1("write", (out,))?;
    sys.getattr("stderr")?.call_method1("write", (err,))?;
    Ok(code)
}

#[pymodule]
fn xle(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(open, m)?)?;
    m.add_function(wrap_pyfunction!(agent_call, m)?)?;
    m.add_function(wrap_pyfunction!(cli_run, m)?)?;
    m.add_function(wrap_pyfunction!(cli, m)?)?;
    m.add_class::<Workbook>()?;
    m.add_class::<Sheet>()?;
    m.add_class::<CellErrorValue>()?;
    Ok(())
}
