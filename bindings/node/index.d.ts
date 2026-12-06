/// <reference types="node" />

export type CellValue = number | string | boolean | CellError | null

export declare class CellError {
  constructor(code: string)
  readonly code: string
}

export declare class Cell {
  readonly sheet: string
  readonly ref: string
  /** Value (cached result for formula cells). Setting it keeps the cell style and drops any formula. Dates are stored as Excel serial numbers. */
  value: CellValue | Date | bigint | undefined
  /** Formula without the leading "=", or null. */
  formula: string | null
  /** cellXfs style index, preserved on edit. */
  readonly style: number | null
  clear(): void
}

export interface CellEntry {
  ref: string
  value: CellValue
  formula: string | null
  style: number | null
}

export declare class Sheet {
  readonly name: string
  readonly kind: 'worksheet' | 'chartsheet' | 'dialogsheet' | 'other'
  readonly state: string
  readonly dimension: string | null
  cell(ref: string): Cell
  cells(): IterableIterator<CellEntry>
}

export declare class Workbook {
  readonly sheetNames: string[]
  readonly sheets: Sheet[]
  sheet(nameOrIndex: string | number): Sheet
  recalcOnOpen: boolean
  save(): Buffer
}

export declare function open(data: Buffer | Uint8Array): Workbook
export declare function dateToSerial(d: Date): number

export interface AgentCallResult<T = any> {
  /** Parsed JSON result. */
  result: T
  /** Compact text / markdown rendering (what an LLM should read). */
  text: string
  /** Edited file bytes (set / fill only). */
  bytes?: Buffer
}
export interface AgentEdit {
  /** A1 cell or range, `Sheet!A1`, defined name, or table column `Table[Column]`. */
  cell: string
  sheet?: string
  /** number | string | boolean | null (clear) | {date} | {formula} | {error} | {text}, or arrays for ranges. Strings starting with "=" are formulas. */
  value?: unknown
  formula?: string
  /** Formatting for the cells written. */
  style?: AgentStyle
}
export interface AgentStyle {
  /** Start from another cell's style: "above", "left" or a cell such as "Sheet1!B5". */
  like?: string
  /** Number format code: "0.00%", "#,##0", "yyyy-mm-dd", "General". */
  number_format?: string
  bold?: boolean
  italic?: boolean
  /** Fill colour (hex or a name such as "yellow"), or "none". */
  fill?: string | null
  /** Font colour (hex or a name). */
  color?: string
}
export declare const agent: {
  call(op: string, inputs: Uint8Array[], args?: object): AgentCallResult
  summary(data: Uint8Array, args?: { file_name?: string }): AgentCallResult
  read(
    data: Uint8Array,
    args?: { target?: string; sheet?: string; formulas?: boolean; formats?: boolean; styles?: boolean; records?: boolean; max_cells?: number; offset?: number },
  ): AgentCallResult
  set(data: Uint8Array, edits: AgentEdit[], args?: { sheet?: string; recalc?: boolean }): AgentCallResult
  fill(data: Uint8Array, values: Record<string, unknown>, args?: { sheet?: string; recalc?: boolean }): AgentCallResult
  fillDown(data: Uint8Array, target: string, args?: { formula?: string; sheet?: string; recalc?: boolean }): AgentCallResult
  fillRight(data: Uint8Array, target: string, args?: { formula?: string; sheet?: string; recalc?: boolean }): AgentCallResult
  addSheet(data: Uint8Array, name: string, args?: { before?: string; after?: string; edits?: AgentEdit[]; recalc?: boolean }): AgentCallResult
  copySheet(data: Uint8Array, source: string, name: string, args?: { before?: string; after?: string; recalc?: boolean }): AgentCallResult
  insertRows(data: Uint8Array, at: string, args?: { count?: number; edits?: AgentEdit[]; recalc?: boolean; format_from?: 'above' | 'below' | 'none' }): AgentCallResult
  deleteRows(data: Uint8Array, at: string, args?: { count?: number; edits?: AgentEdit[]; recalc?: boolean }): AgentCallResult
  insertCols(data: Uint8Array, at: string, args?: { count?: number; edits?: AgentEdit[]; recalc?: boolean }): AgentCallResult
  deleteCols(data: Uint8Array, at: string, args?: { count?: number; edits?: AgentEdit[]; recalc?: boolean }): AgentCallResult
  style(data: Uint8Array, targets: string | string[], style: AgentStyle, args?: { sheet?: string; recalc?: boolean }): AgentCallResult
  renameSheet(data: Uint8Array, sheet: string, name: string, args?: { recalc?: boolean }): AgentCallResult
  features(
    data: Uint8Array,
    args?: { sheet?: string; only?: Array<'comments' | 'merged' | 'cond_formats' | 'validations' | 'links' | 'tables' | 'charts' | 'pivots' | 'sheet' | 'names'> },
  ): AgentCallResult
  xml(data: Uint8Array, args?: { part?: string; target?: string; sheet?: string; offset?: number; max_chars?: number }): AgentCallResult
  errors(data: Uint8Array, args?: { max_cells?: number }): AgentCallResult
  trace(data: Uint8Array, target: string, args?: { direction?: 'precedents' | 'dependents'; depth?: number; sheet?: string }): AgentCallResult
  goalSeek(data: Uint8Array, setCell: string, to: number, changing: string, args?: { sheet?: string }): AgentCallResult
  calc(data: Uint8Array, args?: { targets?: string[]; edits?: AgentEdit[]; sheet?: string; max_cells?: number }): AgentCallResult
  recalc(data: Uint8Array, original?: Uint8Array, args?: { recalc?: boolean }): AgentCallResult
  diff(before: Uint8Array, after: Uint8Array, args?: { max_cells?: number }): AgentCallResult
  cli(argv: string[]): { code: number; stdout: string; stderr: string }
}
