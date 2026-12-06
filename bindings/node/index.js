'use strict'
const { NativeWorkbook, agentCall, cliRun } = require('./native.js')

/** An Excel error value such as #N/A or #DIV/0!. */
class CellError {
  constructor(code) {
    this.code = code
  }
  toString() {
    return this.code
  }
}

// Excel serial date (1900 date system, with Excel's 1900 leap-year bug).
const MS_PER_DAY = 86400000
const EPOCH = Date.UTC(1899, 11, 30)
function dateToSerial(d) {
  return (d.getTime() - EPOCH) / MS_PER_DAY
}

function fromNative(c) {
  switch (c.kind) {
    case 'number':
      return c.number
    case 'string':
      return c.text
    case 'boolean':
      return c.boolean
    case 'error':
      return new CellError(c.text)
    default:
      return null
  }
}

class Cell {
  constructor(wb, sheet, ref) {
    this._wb = wb
    this.sheet = sheet
    this.ref = ref
  }
  _get() {
    return this._wb._native.getCell(this.sheet, this.ref)
  }
  /** The cell value: number | string | boolean | CellError | null. For formula cells, the cached result. */
  get value() {
    return fromNative(this._get())
  }
  set value(v) {
    const n = this._wb._native
    if (v === null || v === undefined) n.clear(this.sheet, this.ref)
    else if (typeof v === 'number') n.setNumber(this.sheet, this.ref, v)
    else if (typeof v === 'bigint') n.setNumber(this.sheet, this.ref, Number(v))
    else if (typeof v === 'string') n.setString(this.sheet, this.ref, v)
    else if (typeof v === 'boolean') n.setBoolean(this.sheet, this.ref, v)
    else if (v instanceof Date) n.setNumber(this.sheet, this.ref, dateToSerial(v))
    else if (v instanceof CellError) n.setError(this.sheet, this.ref, v.code)
    else throw new TypeError(`unsupported cell value type: ${Object.prototype.toString.call(v)}`)
  }
  /** Formula text without the leading "=", or null. */
  get formula() {
    return this._get().formula ?? null
  }
  set formula(f) {
    if (f === null || f === undefined) this._wb._native.clear(this.sheet, this.ref)
    else this._wb._native.setFormula(this.sheet, this.ref, String(f))
  }
  /** Index into the workbook's cellXfs (styles.xml), or null. Preserved on edit. */
  get style() {
    return this._get().style ?? null
  }
  clear() {
    this._wb._native.clear(this.sheet, this.ref)
  }
}

class Sheet {
  constructor(wb, info) {
    this._wb = wb
    this.name = info.name
    this.kind = info.kind
    this.state = info.state
  }
  cell(ref) {
    return new Cell(this._wb, this.name, ref)
  }
  /** Declared used range, e.g. "A1:D20", or null. */
  get dimension() {
    return this._wb._native.dimension(this.name) ?? null
  }
  /** Iterate over non-empty cells: yields { ref, value, formula, style }. */
  *cells() {
    for (const [ref, c] of this._wb._native.cells(this.name)) {
      yield { ref, value: fromNative(c), formula: c.formula ?? null, style: c.style ?? null }
    }
  }
}

class Workbook {
  constructor(native) {
    this._native = native
    this._sheets = native.sheets()
    this._recalc = true
  }
  get sheetNames() {
    return this._sheets.map((s) => s.name)
  }
  get sheets() {
    return this._sheets.map((s) => new Sheet(this, s))
  }
  /** Get a sheet by name (case-insensitive fallback) or by 0-based index. */
  sheet(nameOrIndex) {
    const info =
      typeof nameOrIndex === 'number'
        ? this._sheets[nameOrIndex]
        : this._sheets.find((s) => s.name === nameOrIndex) ||
          this._sheets.find((s) => s.name.toLowerCase() === String(nameOrIndex).toLowerCase())
    if (!info) throw new Error(`sheet not found: ${nameOrIndex}`)
    return new Sheet(this, info)
  }
  /** When true (default), edited workbooks ask Excel/LibreOffice to recalculate on open. */
  get recalcOnOpen() {
    return this._recalc
  }
  set recalcOnOpen(on) {
    this._recalc = Boolean(on)
    this._native.setRecalcOnOpen(this._recalc)
  }
  /** Serialize. Untouched parts are copied byte-for-byte. */
  save() {
    return this._native.save()
  }
}

/** Open an .xlsx/.xlsm workbook from a Buffer or Uint8Array. */
function open(data) {
  return new Workbook(NativeWorkbook.open(data))
}

/**
 * Agent-facing operations on file bytes. Each returns { result, text } where
 * `result` is the parsed JSON and `text` a compact text/markdown rendering;
 * `set` and `fill` also return `bytes` (the edited file).
 */
function call(op, inputs, args) {
  const r = agentCall(op, inputs.map((b) => (Buffer.isBuffer(b) ? b : Buffer.from(b))), JSON.stringify(args ?? {}))
  const out = { result: JSON.parse(r.json), text: r.text }
  if (r.bytes) out.bytes = r.bytes
  return out
}
const agent = {
  call,
  /** Workbook overview: sheets, used ranges, header rows, tables, names, charts/pivots counts. */
  summary: (data, args) => call('summary', [data], args),
  /** Read a range / sheet / table / table column / defined name. args: { target, sheet, formulas, formats, records, max_cells, offset } */
  read: (data, args) => call('read', [data], args),
  /** Batch edits. edits: [{ sheet?, cell, value? , formula? }]. */
  set: (data, edits, args) => call('set', [data], { ...args, edits }),
  /** Fill named ranges / cells: values = { name_or_cell: value }. */
  fill: (data, values, args) => call('fill', [data], { ...args, values }),
  /** Fill a range down (Ctrl+D): formula for the top-left cell, or copy the first row. args: { formula, sheet } */
  fillDown: (data, target, args) => call('fill_down', [data], { ...args, target }),
  /** Fill a range right (Ctrl+R). */
  fillRight: (data, target, args) => call('fill_right', [data], { ...args, target }),
  /** Add an empty sheet, optionally with cells: args { before, after, edits }. */
  addSheet: (data, name, args) => call('add_sheet', [data], { ...args, name }),
  /** Copy a worksheet (refused for sheets with charts, tables, comments, pivots). args { before, after } */
  copySheet: (data, source, name, args) => call('copy_sheet', [data], { ...args, source, name }),
  /** Insert rows before `at` ("Sales!8"), updating every reference. args: { count, edits } */
  insertRows: (data, at, args) => call('insert_rows', [data], { ...args, at: String(at) }),
  deleteRows: (data, at, args) => call('delete_rows', [data], { ...args, at: String(at) }),
  insertCols: (data, at, args) => call('insert_cols', [data], { ...args, at: String(at) }),
  deleteCols: (data, at, args) => call('delete_cols', [data], { ...args, at: String(at) }),
  /** Formula errors in the saved results. */
  style: (data, targets, style, args) => call('style', [data], { ...args, targets: Array.isArray(targets) ? targets : [targets], style }),
  renameSheet: (data, sheet, name, args) => call('rename_sheet', [data], { ...args, sheet, name }),
  features: (data, args) => call('features', [data], args),
  xml: (data, args) => call('xml', [data], args),
  errors: (data, args) => call('errors', [data], args),
  /** Precedents / dependents: args { direction: 'precedents'|'dependents', depth } */
  trace: (data, target, args) => call('trace', [data], { ...args, target }),
  /** Value of `changing` that makes `setCell` equal `to` (nothing written). */
  goalSeek: (data, setCell, to, changing, args) => call('goal_seek', [data], { ...args, set_cell: setCell, to, changing }),
  /** Compute formula results (what-if, nothing written). args: { targets, edits, sheet } */
  calc: (data, args) => call('calc', [data], args),
  /** Write trusted computed results as cached values. `original` is the trust baseline (default: data). */
  recalc: (data, original, args) => call('recalc', original ? [data, original] : [data], args),
  /** Compare two files: changed cells, changed parts, proof the rest is byte-identical. */
  diff: (before, after, args) => call('diff', [before, after], args),
  /** Run the `xle` CLI in-process: returns { code, stdout, stderr }. */
  cli: (argv) => cliRun(argv),
}

module.exports = { open, Workbook, Sheet, Cell, CellError, dateToSerial, agent }
