'use strict'
// Tool definitions and handlers for the xle MCP server.
// Workbooks are addressed by file path. Edits are staged in memory per path
// and written only by xlsx_save, so an agent can review xlsx_diff first.

const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')

function defaultEngineLoader() {
  try {
    return require('@xlehq/node')
  } catch (e) {
    // Monorepo checkout: use the sibling binding.
    return require(path.join(__dirname, '..', 'node'))
  }
}
// The engine loads on the first tool call, not at startup, so the server can answer
// initialize and tools/list while a launcher (plugin-dev/mcp-launcher.js) still builds it.
// A loader that throws turns each tool call into an error result with its message.
let engineLoader = defaultEngineLoader
let engine = null
function setEngineLoader(fn) {
  engineLoader = fn
  engine = null
}
const agent = new Proxy(
  {},
  {
    get(_, key) {
      if (!engine) engine = engineLoader()
      return engine.agent[key]
    },
  },
)

const VALUE_DOC =
  'Value types: number, string, true/false, null (clears the cell), {"date":"2025-01-31"} (an Excel date; a cell without a date format gets yyyy-mm-dd), ' +
  '{"error":"#N/A"}, {"text":"=literal"} for text that starts with "=". A string starting with "=" is written as a formula; ' +
  'a leading apostrophe forces text ("\'007"). For a multi-cell target pass an array (one row/column) or an array of row arrays.'

const TARGET_DOC =
  'Target forms: "B2", "Sheet1!B2", "\'My Sheet\'!A1:C9", a defined name ("TaxRate"), a table column ("Sales[Amount]"), ' +
  'a whole table ("Sales", its data rows), or whole columns/rows ("B:D", "3:5").'

// Annotations decide whether a client asks the user before a call. Codex asks unless a tool is
// readOnlyHint, or both destructiveHint and openWorldHint are false (both default to true).
// Every tool works on local files only (openWorldHint: false). Staged edits touch nothing on
// disk until xlsx_save, so they are not destructive; only xlsx_save and xlsx_export_csv,
// which write (and may overwrite) a file, are.
const tools = [
  {
    name: 'xlsx_open',
    description:
      'Open an Excel workbook (.xlsx/.xlsm/.xltx) by path and return a compact overview: sheets with used range, row and formula ' +
      'counts, the detected header row, Excel tables with their columns, defined names, and counts of charts, pivots, images, ' +
      'comments, merged cells, conditional formats and data validations. Call this first to orient yourself, then read only the ' +
      'ranges you need. If the file is already open with unsaved edits, the overview reflects those edits; pass reload=true to ' +
      'discard them and re-read the file from disk.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Path to the workbook (absolute, or relative to the server working directory).' },
        reload: { type: 'boolean', description: 'Discard unsaved in-memory edits and re-read from disk. Default false.' },
        format: { type: 'string', enum: ['text', 'json'], description: 'text (default, fewer tokens) or json.' },
      },
      required: ['path'],
    },
    annotations: { title: 'Open workbook / summary', readOnlyHint: true, openWorldHint: false },
  },
  {
    name: 'xlsx_read_range',
    description:
      'Read cells from an open (or not yet opened) workbook, including unsaved edits. Returns a markdown table by default ' +
      '(row numbers and column letters, or column names in records mode) or compact JSON. Dates are returned as ISO strings when ' +
      'the cell has a date format. Formula cells show their cached result: edits store the results xle can compute with ' +
      'confidence; a formula it cannot compute keeps no value until Excel opens the file (xlsx_calc says why). Output is ' +
      'capped at max_cells; when truncated the result says which range or offset to read next. ' +
      TARGET_DOC +
      ' A sheet name alone reads its used range. Tables are returned as records (objects keyed by column name) by default.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        target: { type: 'string', description: 'What to read. Omit to read the used range of `sheet` (or the first sheet).' },
        sheet: { type: 'string', description: 'Sheet for bare A1 targets. Default: first visible worksheet.' },
        formulas: { type: 'boolean', description: 'Include formulas ("=SUM(B2:B9) → 42" in markdown). Default false.' },
        formats: { type: 'boolean', description: 'Include number formats (e.g. "0.00%", "yyyy-mm-dd"). Default false.' },
        styles: {
          type: 'boolean',
          description:
            'Describe cell styles grouped by look: number format, bold/italic, font colour, fill colour, borders, alignment, ' +
            'named cell style ("A1:D1 bold, fill #FFFF00"). Empty but formatted cells are included. Default false. Merged ' +
            'ranges and comments in the range are always listed.',
        },
        records: { type: 'boolean', description: 'Rows as objects keyed by the first row (header). Default true for tables only.' },
        max_cells: { type: 'integer', description: 'Cap on cells returned (default 500).' },
        offset: { type: 'integer', description: 'Skip this many rows (data rows in records mode), for paging.' },
        format: { type: 'string', enum: ['markdown', 'json'], description: 'markdown (default) or json.' },
      },
      required: ['path'],
    },
    annotations: { title: 'Read range', readOnlyHint: true, openWorldHint: false },
  },
  {
    name: 'xlsx_set_cells',
    description:
      'Stage a batch of cell edits in memory (nothing is written until xlsx_save). Each edit keeps the cell\'s existing style. ' +
      'Untouched cells, sheets, charts, pivots, macros and formatting are preserved byte-for-byte on save. The batch is atomic: if ' +
      'any edit fails (unknown sheet, bad reference, editing inside an array formula) nothing is applied. Returns each changed ' +
      'cell with its before and after value. Formula results (of the formulas written and of those that read the edited cells) ' +
      'are computed and stored, as xlsx_recalc does; written cells xle cannot compute with confidence are listed. ' +
      'As in Excel, a value written in the column just right of a table (or the row just below a table without a totals row) ' +
      'grows the table: its range, filter and columns (name from the header cell, or ColumnN) are extended and the report says ' +
      'so ("table Orders extended to A1:H12"); pass extend_tables=false to leave tables as they are. ' +
      TARGET_DOC +
      ' ' +
      VALUE_DOC,
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        edits: {
          type: 'array',
          description: 'Edits applied in order.',
          items: {
            type: 'object',
            properties: {
              cell: { type: 'string', description: 'Target cell or range (see target forms).' },
              sheet: { type: 'string', description: 'Sheet for a bare A1 cell. Default: the top-level `sheet`, else the first sheet.' },
              value: { description: 'New value (see value types). Use null to clear.' },
              formula: { type: 'string', description: 'Formula to write instead of a value, with or without the leading "=".' },
              style: {
                type: 'object',
                description:
                  'Optional formatting for the cells written: {"like": "above" | "left" | "Sheet!B5" (start from that cell\'s ' +
                  'style), "number_format": "0.00%", "bold": true, "italic": false, "fill": "yellow" | "#FFFF00" | "none", ' +
                  '"color": "red"}. New style records are appended; existing formats never change.',
              },
            },
            required: ['cell'],
          },
        },
        sheet: { type: 'string', description: 'Default sheet for edits without one.' },
        extend_tables: {
          type: 'boolean',
          description:
            'Default true: values written next to a table grow it, as Excel does (AutoCorrect "Include new rows and columns in table"). false keeps every table as it is.',
        },
      },
      required: ['path', 'edits'],
    },
    annotations: { title: 'Set cells (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_fill_template',
    description:
      'Fill a template: set values by defined name or cell, staged in memory until xlsx_save. Keys are defined names ' +
      '("CustomerName"), table columns ("Items[Qty]"), or cells ("Inputs!B4"); use xlsx_open to see the names a template defines. ' +
      'Returns each cell changed with before/after values. ' +
      VALUE_DOC,
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        values: {
          type: 'object',
          description: 'Map of name or cell → value, e.g. {"InvoiceDate": {"date":"2025-03-01"}, "Lines[Qty]": [2,5,1], "Summary!B2": 0.2}.',
          additionalProperties: true,
        },
        sheet: { type: 'string', description: 'Sheet for bare A1 keys. Default: first visible worksheet.' },
      },
      required: ['path', 'values'],
    },
    annotations: { title: 'Fill template (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_fill_down',
    description:
      'Fill a range like Excel\'s Ctrl+D (or Ctrl+R with direction="right"), staged until xlsx_save. With `formula` (written ' +
      'for the top-left cell, e.g. target "Sales!F2:F500", formula "=C2*D2"), every cell gets it with relative references ' +
      'adjusted ($-anchored parts stay). Without `formula`, the first row (column) of the range is the source: its formulas are ' +
      'copied with adjusted references and its constants copied. Use this instead of listing hundreds of cells. ' +
      TARGET_DOC,
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        target: { type: 'string', description: 'Range to fill, including the source row/column when no formula is given.' },
        formula: { type: 'string', description: 'Formula for the top-left cell, with or without "=". Optional.' },
        direction: { type: 'string', enum: ['down', 'right'], description: 'down (default) or right.' },
        sheet: { type: 'string', description: 'Sheet for a bare A1 target.' },
      },
      required: ['path', 'target'],
    },
    annotations: { title: 'Fill down / right (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_add_sheet',
    description:
      'Add a worksheet, staged until xlsx_save: empty (optionally with `edits` written into it in the same step), or a copy ' +
      'of `copy_from` (cells, formats, merges, validation, print setup). Copying a sheet that has charts, images, tables, ' +
      'comments or pivots is refused rather than half-done. Sheet names: max 31 characters, none of : \\ / ? * [ ], unique.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        name: { type: 'string', description: 'New sheet name.' },
        copy_from: { type: 'string', description: 'Existing worksheet to copy. Omit for an empty sheet.' },
        before: { type: 'string', description: 'Insert before this sheet. Default: at the end (copies go right after the source).' },
        after: { type: 'string', description: 'Insert after this sheet.' },
        edits: {
          type: 'array',
          description: 'Cells to write on the new sheet, as in xlsx_set_cells (bare A1 cells refer to the new sheet).',
          items: { type: 'object' },
        },
      },
      required: ['path', 'name'],
    },
    annotations: { title: 'Add / copy sheet (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_insert_rows',
    description:
      'Insert or delete rows or columns the way Excel does, staged until xlsx_save, and update every reference to the moved ' +
      'cells: formulas on all sheets, defined names and print areas, conditional formats, validation, merged cells, hyperlinks, ' +
      'autofilter, tables, pivot sources, chart series, drawings and comments. Use this instead of shifting cell values by hand ' +
      '(that leaves ranges, charts and names pointing at the wrong rows). Optional `edits` are applied afterwards, e.g. to fill ' +
      'the new row; then copy formulas into it with xlsx_fill_down. An insert is verified by undoing it (deleting the new rows ' +
      'must give back the original); a delete lists every cell lost or turned into #REF!. Changes that cannot be made safely ' +
      '(table header rows, columns inside a table, split array formulas, pivot tables below the change, comments on deleted ' +
      'cells) are refused: tell the user rather than working around it.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        action: { type: 'string', enum: ['insert_rows', 'delete_rows', 'insert_cols', 'delete_cols'], description: 'What to do. Default insert_rows.' },
        at: { type: 'string', description: 'Where: "Sales!8" (row 8), "Sales!8:10", "Sales!C", "Sales!C:E". Inserted rows go before this row.' },
        count: { type: 'integer', description: 'How many rows/columns (default 1, or the size of the range in `at`).' },
        edits: { type: 'array', items: { type: 'object' }, description: 'Cells to set afterwards, as in xlsx_set_cells (bare A1 cells refer to that sheet).' },
        format_from: {
          type: 'string',
          enum: ['above', 'below', 'left', 'right', 'none'],
          description: 'Formatting of inserted rows/columns. Default: like the row above (columns: the column to the left), as Excel does.',
        },
      },
      required: ['path', 'at'],
    },
    annotations: { title: 'Insert / delete rows or columns (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_format',
    description:
      'Format cells without changing their values, staged until xlsx_save: number format, bold, italic, fill colour, font ' +
      'colour, or the style of another cell ("like"). Use it for highlighting, for new total rows and columns that should look ' +
      'like their neighbours, and for percentages/currency/dates. New style records are appended to the workbook; existing ' +
      'records keep their index, so no other cell changes look. ' +
      TARGET_DOC,
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        targets: { type: 'array', items: { type: 'string' }, description: 'Ranges to format, e.g. ["Sales!A1:H1", "Sales[Margin]"].' },
        style: {
          type: 'object',
          description:
            '{"like": "above" | "left" | "Sheet!B5", "number_format": "0.00%" | "#,##0" | "yyyy-mm-dd" | "General" or a short name ' +
            '(integer, number, percent, percent1, currency, eur, accounting, date, datetime, text), "bold": true, "italic": true, ' +
            '"underline": true, "fill": "yellow" | "#FFFF00" | "none", "color": "red" | "#C00000", "font": "Arial", "size": 14, ' +
            '"align": "left" | "center" | "right" | "center-across", "valign": "top" | "center" | "bottom", "wrap": true, ' +
            '"border": "thin" | "medium" | "thick" | "dashed" | "double" | "none", "border_color": "gray", ' +
            '"border_sides": ["top", "bottom"]}. Give only what should change.',
        },
        sheet: { type: 'string', description: 'Sheet for bare A1 targets.' },
      },
      required: ['path', 'targets', 'style'],
    },
    annotations: { title: 'Format cells (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_create',
    description:
      'Create a new workbook from scratch at `path` (an .xlsx that does not exist yet), staged in memory until xlsx_save. ' +
      'Give the sheet names and, optionally, the first cells to write (as in xlsx_set_cells; bare A1 cells go to the first ' +
      'sheet). Then use the other tools on the same path: xlsx_set_cells / xlsx_fill_down for data and formulas, xlsx_format ' +
      'for fonts, fills, borders, alignment and number formats, xlsx_layout for column widths, frozen panes and merged cells. ' +
      'The file is valid in Excel and LibreOffice; formula results xle can compute are stored as you write, Excel calculates the rest when it opens the file. ' +
      'With `from` = a legacy .xls, .xlsb or .ods file, it is converted: values, formulas with their last results, merged ' +
      'cells, defined names and hidden sheets carry over; formatting, charts, images, comments, validation and macros do ' +
      'not, and the result lists what was left behind (tell the user). ' +
      'With `from` = a .csv/.tsv/.txt path the data is imported: encoding, delimiter and a decimal comma are detected; numbers ' +
      '(1 234,50 too), TRUE/FALSE, ISO dates, dd/mm/yyyy dates when some value shows the day comes first, and percentages ' +
      'become values; a column with identifiers like 007 stays text throughout, ambiguous dates stay text, and nothing ' +
      'becomes a formula. To add a CSV as a new sheet of a workbook that is already open, give `into` = that workbook path.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Where the new workbook will be saved (xlsx_save writes it).' },
        sheets: { type: 'array', items: { type: 'string' }, description: 'Sheet names in order. Default ["Sheet1"].' },
        edits: { type: 'array', items: { type: 'object' }, description: 'Cells to write, as in xlsx_set_cells (with optional style).' },
        overwrite: { type: 'boolean', description: 'Allow replacing an existing file at path on save. Default false.' },
        from: { type: 'string', description: 'Import this .csv/.tsv, .xls, .xlsb or .ods file.' },
        into: { type: 'string', description: 'Add the imported data as a new sheet of this (open) workbook instead of creating one.' },
        sheet: { type: 'string', description: 'Sheet name for imported data (default: the file name).' },
        delimiter: { type: 'string', description: 'Import: , ; | tab (default: detected).' },
        encoding: { type: 'string', description: 'Import: utf-8, utf-16, latin1 (default: detected).' },
        decimal_comma: {
          type: 'boolean',
          description:
            'Import: true reads numbers with a decimal comma (1 234,5 / 1.234,5), false with a decimal point. Default: detected from the file.',
        },
        text: { type: 'boolean', description: 'Import: keep every field as text.' },
        header: { type: 'boolean', description: 'Import: row 1 is a header (bold, frozen, columns autofit).' },
      },
      required: ['path'],
    },
    annotations: { title: 'Create workbook (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_export_csv',
    description:
      'Write a sheet or range of a workbook (including unsaved edits) to a CSV file: saved values (formula results as last ' +
      'stored by the last edit or xlsx_recalc), dates as ISO, UTF-8. The workbook itself is not changed.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        out_path: { type: 'string', description: 'CSV file to write.' },
        target: { type: 'string', description: 'Sheet name or range (default: the first sheet\'s used range).' },
        delimiter: { type: 'string', description: ', (default) ; | or tab.' },
        bom: { type: 'boolean', description: 'Start with a UTF-8 BOM so Excel detects the encoding.' },
      },
      required: ['path', 'out_path'],
    },
    annotations: { title: 'Export CSV', readOnlyHint: false, destructiveHint: true, openWorldHint: false },
  },
  {
    name: 'xlsx_layout',
    description:
      'Sheet layout, staged until xlsx_save. action="column_width": set `width` (characters; "default" resets) of the ' +
      'columns in `targets` ("Sales!B:D", "A"). action="autofit": size columns to their contents. action="hide_columns" / ' +
      '"show_columns". action="hide_rows" / "show_rows": rows in `targets` ("Sales!3:5", "7"); action="row_height": `height` ' +
      'in points ("default" resets). action="hide_sheet" / "show_sheet": `sheet` (very_hidden=true: only VBA can show it; the ' +
      'last visible sheet cannot be hidden). action="freeze": keep the rows above and the columns left of `cell` visible ("B2": row 1 and column A; ' +
      '"A2": row 1 only; "none" unfreezes). action="merge": merge each range in `targets` (center=true also centres, like ' +
      'Merge & Center); Excel keeps only the top-left value, so merging other non-empty cells is refused unless discard=true. ' +
      'action="unmerge": unmerge the merged ranges inside `targets`. Cell values and everything else are untouched.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        action: {
          type: 'string',
          enum: ['column_width', 'autofit', 'hide_columns', 'show_columns', 'hide_rows', 'show_rows', 'row_height', 'hide_sheet', 'show_sheet', 'freeze', 'merge', 'unmerge'],
        },
        targets: { type: 'array', items: { type: 'string' }, description: 'Columns ("Sales!B:D") or ranges ("Report!A1:D1").' },
        width: { description: 'column_width: width in characters (Excel default is 8.43), or "default".' },
        height: { description: 'row_height: height in points (Excel default is 15), or "default".' },
        very_hidden: { type: 'boolean', description: 'hide_sheet: very hidden (only VBA can show it again).' },
        cell: { type: 'string', description: 'freeze: first scrolling cell, e.g. "Sales!B2", or "none".' },
        center: { type: 'boolean', description: 'merge: also centre the text.' },
        discard: { type: 'boolean', description: 'merge: clear values outside the top-left cell instead of refusing.' },
        sheet: { type: 'string', description: 'Sheet for targets without one.' },
      },
      required: ['path', 'action'],
    },
    annotations: { title: 'Layout: widths, hidden rows/columns/sheets, freeze, merge (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_rules',
    description:
      'Data validation and conditional formatting, staged until xlsx_save. kind="validation": what may be typed in ' +
      '`targets`: list ("Yes,No" or a range "Lists!$A$2:$A$9", shown as a dropdown), whole / decimal ("1:100", ">=0", ' +
      '"between 1 and 5"), date ("2025-01-01..2025-12-31"), text_length ("<=50"), or custom (a formula true for valid ' +
      'input). Optional prompt, error (message), style (stop | warning | information), allow_blank (default true). Cells ' +
      'that already have a rule are refused unless replace=true. Values already in the cells are not checked. ' +
      'kind="conditional_format": a look shown when a rule holds: when (">100", "between 1 and 5", "=\\"Done\\""), ' +
      'formula ("=$C2>$D2", written for the top-left cell), contains (text), duplicates, unique, top / bottom (N, with ' +
      'percent), above_average, below_average, color_scale (true, or 2-3 colours low to high), data_bar (true or a colour). ' +
      'Look: fill, color (font), bold, italic; default light red fill with dark red text. New formats come after existing ' +
      'ones. remove=true deletes validation or formats in targets.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        kind: { type: 'string', enum: ['validation', 'conditional_format'] },
        targets: { type: 'array', items: { type: 'string' }, description: 'Ranges, e.g. ["Orders!C2:C500"] or a table column ["Orders[Status]"].' },
        list: { description: 'validation: items ("Yes,No" or ["Yes","No"]) or a range.' },
        whole: { type: 'string' },
        decimal: { type: 'string' },
        date: { type: 'string' },
        text_length: { type: 'string' },
        custom: { type: 'string' },
        prompt: { type: 'string' },
        error: { type: 'string' },
        style: { type: 'string', enum: ['stop', 'warning', 'information'] },
        allow_blank: { type: 'boolean' },
        replace: { type: 'boolean' },
        when: { type: 'string' },
        formula: { type: 'string' },
        contains: { type: 'string' },
        duplicates: { type: 'boolean' },
        unique: { type: 'boolean' },
        top: { type: 'integer' },
        bottom: { type: 'integer' },
        percent: { type: 'boolean' },
        above_average: { type: 'boolean' },
        below_average: { type: 'boolean' },
        color_scale: { description: 'true, or colours low to high, e.g. ["red","yellow","green"].' },
        data_bar: { description: 'true or a colour.' },
        fill: { type: 'string' },
        color: { type: 'string' },
        bold: { type: 'boolean' },
        italic: { type: 'boolean' },
        remove: { type: 'boolean' },
        sheet: { type: 'string' },
      },
      required: ['path', 'kind', 'targets'],
    },
    annotations: { title: 'Validation and conditional formats (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_chart',
    description:
      'Add a chart that plots a range, staged until xlsx_save: type column (default), bar, line, pie or scatter. `data` is ' +
      'read like Excel\'s Insert Chart: a text first row names the series, a text or date first column holds the categories ' +
      '(x values for scatter), every other column is a series (pie: the first one). The chart refers to the cells, so it ' +
      'follows later edits. Placed right of the sheet\'s used cells unless `at` (top-left cell, may be another sheet) is given.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        type: { type: 'string', enum: ['column', 'bar', 'line', 'pie', 'scatter'] },
        data: { type: 'string', description: 'Range with the header row and category column, e.g. "Sales!A1:C13".' },
        title: { type: 'string' },
        at: { type: 'string', description: 'Top-left cell of the chart, e.g. "Dashboard!B2".' },
        size: { type: 'string', description: 'Columns x rows, default "8x15".' },
        legend: { type: 'boolean', description: 'Show the legend (default true).' },
      },
      required: ['path', 'data'],
    },
    annotations: { title: 'Add chart (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_note',
    description:
      'Add a note to a cell (Review > New Note: the box shown on hover, with a red corner mark), replace its text, or delete ' +
      'it, staged until xlsx_save. One note: cell + text; several: notes=[{cell, text}]. remove=true deletes the notes on ' +
      'the cells given. author is shown in the box (default "xle"). Cell values and formats are untouched. A cell with a ' +
      'threaded comment (an Excel 365 conversation) is refused. xlsx_features lists existing notes.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        cell: { type: 'string', description: 'One cell, e.g. "Sales!B2".' },
        text: { type: 'string', description: 'Note text (line breaks allowed).' },
        notes: {
          type: 'array',
          items: { type: 'object', properties: { cell: { type: 'string' }, text: { type: 'string' } }, required: ['cell'] },
          description: 'Several notes at once.',
        },
        author: { type: 'string', description: 'Author shown in the note. Default "xle".' },
        remove: { type: 'boolean', description: 'Delete the notes on the cells given.' },
        sheet: { type: 'string', description: 'Sheet for cells without one.' },
      },
      required: ['path'],
    },
    annotations: { title: 'Cell notes (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_define_name',
    description:
      'Create, change or delete a defined name (Formulas > Name Manager), staged until xlsx_save. refers_to is a range ' +
      '("Inputs!B2", "B2:B9" on `sheet`; stored absolute, Inputs!$B$2), a constant ("0.2") or a formula ("=SUM(Sales!B:B)"). ' +
      'An existing name with the same scope is pointed at the new target and formulas that use it are recalculated. scope: a ' +
      'sheet name makes the name local to that sheet (default: workbook). remove=true deletes it; refused while formulas, ' +
      'rules or charts use it unless force=true (they then show #NAME?, as in Excel). Only workbook.xml changes.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        name: { type: 'string', description: 'Name, e.g. TaxRate (letters, digits, _ and .; not a cell reference like A1).' },
        refers_to: { type: 'string', description: 'Range, constant or formula, e.g. "Inputs!B2", "0.2", "=SUM(Sales!B:B)".' },
        scope: { type: 'string', description: 'Sheet the name is local to. Default: the whole workbook.' },
        sheet: { type: 'string', description: 'Sheet for a range without one. Default: the first visible sheet.' },
        remove: { type: 'boolean', description: 'Delete the name instead.' },
        force: { type: 'boolean', description: 'remove: delete even though formulas use it.' },
      },
      required: ['path', 'name'],
    },
    annotations: { title: 'Define name (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_table',
    description:
      'Insert > Table, staged until xlsx_save: turn a range whose first row holds unique column names into an Excel table ' +
      '(banded style, filter buttons, a name formulas and other tools can use: "Sales[Amount]"). target is the range, or ' +
      'one cell of the block (the data around it is used, as Ctrl+T does). name defaults to Table1, Table2…; style is a ' +
      'built-in table style (default TableStyleMedium2). totals=true adds a totals row under the data ("Total" and a ' +
      'SUBTOTAL sum under the last column, as Excel does), computed right away. Refused over another table, merged cells or a sheet ' +
      'AutoFilter; numeric header cells become text, as in Excel.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        target: { type: 'string', description: 'Range with its header row, e.g. "Sales!A1:F61", or one cell of the block.' },
        name: { type: 'string', description: 'Table name (letters, digits, _ and .; unique among tables and names).' },
        style: { type: 'string', description: 'Built-in table style, e.g. TableStyleMedium2, TableStyleLight9.' },
        totals: { type: 'boolean', description: 'Add a totals row under the data. Default false.' },
        sheet: { type: 'string', description: 'Sheet for a target without one.' },
      },
      required: ['path', 'target'],
    },
    annotations: { title: 'Create table (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_link',
    description:
      'Insert > Link, staged until xlsx_save: put a hyperlink on a cell, to a web or mail address ("https://…", "mailto:…", ' +
      '"www.…") or to a place in the workbook ("\'Data 2026\'!A1", "#Sheet2!B5", or a defined name). text sets the cell ' +
      'text (an empty cell shows the target); tooltip is shown on hover. The cell gets Excel\'s Hyperlink look (blue, ' +
      'underlined) unless style=false. A link already on the cell is replaced. Several at once: links=[{cell, target, text}]. ' +
      'remove=true deletes the links on the cells given (the text stays). For a computed link use the HYPERLINK() formula ' +
      'with xlsx_set_cells instead.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        cell: { type: 'string', description: 'One cell, e.g. "Index!A2".' },
        target: { type: 'string', description: 'Address or place, e.g. "https://example.com", "\'Data 2026\'!A1".' },
        text: { type: 'string', description: 'Text shown in the cell.' },
        tooltip: { type: 'string', description: 'Shown when hovering.' },
        links: {
          type: 'array',
          items: { type: 'object', properties: { cell: { type: 'string' }, target: { type: 'string' }, text: { type: 'string' }, tooltip: { type: 'string' } }, required: ['cell'] },
          description: 'Several links at once.',
        },
        style: { type: 'boolean', description: 'Apply the Hyperlink look (default true).' },
        remove: { type: 'boolean', description: 'Delete the links on the cells given.' },
        sheet: { type: 'string', description: 'Sheet for cells without one.' },
      },
      required: ['path'],
    },
    annotations: { title: 'Hyperlinks (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_image',
    description:
      'Insert > Pictures, staged until xlsx_save: place a PNG, JPEG or GIF file with its top-left corner at `at` ' +
      '("Summary!D18"). It keeps its own size unless width/height (pixels) are given; with only one, the proportions are ' +
      'kept. alt sets the alternative text (accessibility), name the picture name. Cells and other drawings (charts, ' +
      'pictures) are untouched. xlsx_features lists pictures already in the workbook.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        image: { type: 'string', description: 'Picture file path (.png, .jpg/.jpeg, .gif), absolute or relative to the working directory.' },
        at: { type: 'string', description: 'Top-left cell, e.g. "Summary!D18".' },
        width: { type: 'integer', description: 'Width in pixels.' },
        height: { type: 'integer', description: 'Height in pixels.' },
        alt: { type: 'string', description: 'Alternative text.' },
        name: { type: 'string', description: 'Picture name (default "Picture N").' },
        sheet: { type: 'string', description: 'Sheet for `at` without one.' },
      },
      required: ['path', 'image', 'at'],
    },
    annotations: { title: 'Insert picture (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_rename_sheet',
    description:
      'Rename a sheet, staged until xlsx_save, and update every reference to it as Excel does: formulas on all sheets, defined ' +
      'names and print areas, conditional formats, validations, table formulas, chart series and titles, pivot sources, internal ' +
      'hyperlinks, form-control links and query parameters. Formulas that name the sheet inside text (INDIRECT("Old!A1")) and ' +
      'VBA code are not references; they are listed, not changed. Refused if some other part names the sheet in a way the tool ' +
      'cannot rewrite.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        sheet: { type: 'string', description: 'Current sheet name.' },
        name: { type: 'string', description: 'New name (max 31 characters, none of : \\ / ? * [ ], unique).' },
      },
      required: ['path', 'sheet', 'name'],
    },
    annotations: { title: 'Rename sheet (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_delete_sheet',
    description:
      'Delete a sheet, staged until xlsx_save, with everything that belongs only to it (its drawings, charts, comments, ' +
      'tables, sheet-scoped names). Refused if anything else uses the sheet. Formulas or defined names that refer to it are ' +
      'listed and the delete is refused unless force=true, which turns those references into #REF! as Excel does (tell the ' +
      'user which cells). Charts, pivot tables, conditional formats, validation or links that use the sheet always refuse: ' +
      'change those first. The last visible sheet cannot be deleted.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        sheet: { type: 'string', description: 'Sheet to delete.' },
        force: { type: 'boolean', description: 'Turn references to the sheet into #REF! instead of refusing. Default false.' },
      },
      required: ['path', 'sheet'],
    },
    annotations: { title: 'Delete sheet (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_features',
    description:
      'Everything on a sheet besides cell values, read-only: comments and threaded comments (with authors), merged ranges, ' +
      'conditional formats (range, rule, formula, look), data validations (range, type, list source, messages), hyperlinks, ' +
      'tables (columns, style, column formulas, totals row), charts (type, title, position, series name/category/value ranges), ' +
      'pictures (name, cell, size, alt text), ' +
      'pivot tables (location, source), frozen panes, autofilter, protection, and all defined names including print areas. ' +
      'Use it instead of unzipping the file.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        sheet: { type: 'string', description: 'One sheet only. Default: all sheets.' },
        only: {
          type: 'array',
          items: { type: 'string', enum: ['comments', 'merged', 'cond_formats', 'validations', 'links', 'tables', 'charts', 'images', 'pivots', 'sheet', 'names'] },
          description: 'Limit to these kinds.',
        },
        format: { type: 'string', enum: ['text', 'json'] },
      },
      required: ['path'],
    },
    annotations: { title: 'Features: comments, CF, validation, charts…', readOnlyHint: true, openWorldHint: false },
  },
  {
    name: 'xlsx_xml',
    description:
      'Raw XML, read-only, for questions the structured tools do not answer: with no `part`, the list of package parts; with ' +
      '`part` ("xl/styles.xml"), its text (paged by offset); with `cells` ("Sheet1!C14:D15"), the stored <c> elements of those cells.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        part: { type: 'string', description: 'Part name, e.g. xl/workbook.xml.' },
        cells: { type: 'string', description: 'Cells whose stored XML to show (max 200).' },
        offset: { type: 'integer', description: 'Character offset into the part (paging).' },
        max_chars: { type: 'integer', description: 'Characters to return (default 20000).' },
      },
      required: ['path'],
    },
    annotations: { title: 'Raw XML (read-only)', readOnlyHint: true, openWorldHint: false },
  },
  {
    name: 'xlsx_calc',
    description:
      'Compute formula results without writing anything (what-if). Evaluates the workbook as currently staged, after applying ' +
      'optional extra `edits` in memory only, and returns the values of `targets` (cells, ranges, names, table columns), or of ' +
      'every formula whose value differs from the one saved in the file. A value is returned only when it can be trusted: the ' +
      'evaluator must reproduce the values Excel saved in the file, implement every function used, and every input must be ' +
      'trusted too. Other cells come back with status "refused" and the reason: say so, do not guess. Statuses: verified, ' +
      'computed (new formula), volatile (NOW/RAND), refused, input (a constant cell).',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        targets: { type: 'array', items: { type: 'string' }, description: 'What to report, e.g. ["Dashboard!B4:B6", "TotalIncome"].' },
        edits: { type: 'array', items: { type: 'object' }, description: 'Hypothetical edits (as in xlsx_set_cells), applied in memory only.' },
        sheet: { type: 'string', description: 'Sheet for bare A1 targets.' },
        format: { type: 'string', enum: ['text', 'json'], description: 'text (default) or json.' },
      },
      required: ['path'],
    },
    annotations: { title: 'Calculate / what-if', readOnlyHint: true, openWorldHint: false },
  },
  {
    name: 'xlsx_recalc',
    description:
      'Stage computed formula results as cached values (formulas are not changed), so other tools and previews that do not ' +
      'recalculate show current numbers. Only trusted results are written (see xlsx_calc); the rest keep their old cached ' +
      'value and are listed. Excel still recalculates everything when it opens the file.',
    inputSchema: {
      type: 'object',
      properties: { path: { type: 'string', description: 'Workbook path.' } },
      required: ['path'],
    },
    annotations: { title: 'Recalculate (staged)', readOnlyHint: false, destructiveHint: false, openWorldHint: false },
  },
  {
    name: 'xlsx_find',
    description:
      'Find the rows that contain every search term (text: case-insensitive substring; numbers: equal), across all ' +
      'worksheets or one `sheet`, with each row\'s cells labelled by the sheet\'s header row. Streams the sheet, so it is the ' +
      'way to look things up in large sheets (100k+ rows) instead of paging through xlsx_read_range.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        terms: { type: 'array', items: { type: 'string' }, description: 'Every term must appear in the row, e.g. ["France", "GDP (current US$)"].' },
        sheet: { type: 'string' },
        max_rows: { type: 'integer', description: 'Rows to show (default 30).' },
        format: { type: 'string', enum: ['text', 'json'] },
      },
      required: ['path', 'terms'],
    },
    annotations: { title: 'Find rows', readOnlyHint: true, openWorldHint: false },
  },
  {
    name: 'xlsx_inspect',
    description:
      'Read-only analysis. what="audit": model checks that list patterns which are often bugs: double counting, formulas ' +
      'with no references (typed-in results), typed numbers among formulas, ranges that stop short, self-references, approximate ' +
      'MATCH/VLOOKUP, text used in arithmetic, links to a different period, broken link colour coding (all=true adds formulas ' +
      'unlike their neighbours and links to differently labelled rows; since_open=true lists only findings new since the file was ' +
      'opened; `target` limits it to a sheet or range). Write tools already report these for the cells they wrote. ' +
      'what="errors": formula cells whose saved result is an error (#DIV/0!, #N/A, #REF!…) and formulas ' +
      'containing #REF!. what="precedents" / "dependents": what `target` reads, or which formulas read it, `depth` levels deep ' +
      '(use before changing an input to see what it affects). what="goal_seek": the value of the constant input `changing` that ' +
      'makes the formula `target` equal `to` (nothing written; refused if the result cannot be computed reliably). ' +
      'what="model": a map of each sheet before you build: notes with sign/unit/period conventions (e.g. "express deductions ' +
      'as negative numbers"), the period header, every labelled row and what it holds (inputs, formulas, links, or empty: ' +
      'rows to fill), which sheets feed which, outputs, and empty cells that formulas read. what="check": run when the model ' +
      'is done: audit findings new since the file was opened (sign conventions included), then every input feeding the ' +
      'formulas you wrote is raised 10% and the workbook recomputed: which results move, which way, and which do not move ' +
      '(typed-in numbers, broken chains).',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path.' },
        what: { type: 'string', enum: ['audit', 'check', 'model', 'errors', 'precedents', 'dependents', 'goal_seek'] },
        all: { type: 'boolean', description: 'audit: also the noisier checks.' },
        since_open: { type: 'boolean', description: 'audit: only findings that are new since the file was opened. check: default true (test what you wrote); false tests the model\'s outputs.' },
        target: { type: 'string', description: 'Cell for precedents/dependents, or the result cell for goal_seek.' },
        depth: { type: 'integer', description: 'Levels to follow (default 1).' },
        to: { type: 'number', description: 'goal_seek: wanted value of target.' },
        changing: { type: 'string', description: 'goal_seek: the input cell to vary.' },
        sheet: { type: 'string', description: 'Sheet for bare A1 cells.' },
        format: { type: 'string', enum: ['text', 'json'] },
      },
      required: ['path', 'what'],
    },
    annotations: { title: 'Inspect: audit, check, model map, errors, trace, goal seek', readOnlyHint: true, openWorldHint: false },
  },
  {
    name: 'xlsx_diff',
    description:
      'Compare two versions of a workbook: show exactly what changed and prove nothing else did. With `against`, compares the ' +
      'file at `path` (before) with the file at `against` (after), e.g. two versions someone sent, or the original and a saved ' +
      'copy; without it, compares the unsaved in-memory edits of `path` with the file as it was opened. Reports changed cells (before → after), changed package parts with a short excerpt, and a verdict ' +
      'stating how many parts are byte-identical and whether anything outside the edited cells changed (lossless=true/false). ' +
      'Expected bookkeeping (recalculate-on-open flag, dropped calcChain, new used range) is labeled as such.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path (the "before" file when `against` is given).' },
        against: { type: 'string', description: 'Optional second file path to compare with (the "after" file).' },
        max_cells: { type: 'integer', description: 'Cap on listed cells (default 200).' },
        format: { type: 'string', enum: ['text', 'json'], description: 'text (default) or json.' },
      },
      required: ['path'],
    },
    annotations: { title: 'Diff', readOnlyHint: true, openWorldHint: false },
  },
  {
    name: 'xlsx_save',
    description:
      'Write the workbook with its staged edits to out_path (pass the same path as `path` to overwrite the original). Nothing is ' +
      'written to disk before this call. The write ' +
      'is atomic (temp file + rename). Returns the lossless check against the file as originally opened. Saving does not clear ' +
      'the session: later edits build on the saved state and diff still compares with the original.',
    inputSchema: {
      type: 'object',
      properties: {
        path: { type: 'string', description: 'Workbook path (as opened).' },
        out_path: {
          type: 'string',
          description:
            'Where to write. Use a new name to keep the original untouched, or the same path to overwrite it. ' +
            'Optional only for a workbook made with xlsx_create that is not on disk yet (it is saved at `path`).',
        },
      },
      required: ['path'],
    },
    annotations: { title: 'Save', readOnlyHint: false, destructiveHint: true, openWorldHint: false },
  },
]

const sessions = new Map()

function resolvePath(p, cwd, what = 'path') {
  if (typeof p !== 'string' || !p.trim()) throw new Error(`${what} is required`)
  let s = p.trim()
  if (s === '~' || s.startsWith('~/')) s = path.join(os.homedir(), s.slice(1))
  return path.resolve(cwd || process.cwd(), s)
}

function session(p, cwd) {
  const abs = resolvePath(p, cwd)
  let s = sessions.get(abs)
  if (!s) {
    if (!fs.existsSync(abs)) {
      const relative = !path.isAbsolute(String(p).trim()) && !String(p).trim().startsWith('~')
      throw new Error(
        `no file at ${abs}` +
          (relative ? ` (the relative path "${p}" was resolved against the server's working directory, ${cwd || process.cwd()}; pass an absolute path)` : '') +
          '. To make a new workbook, use xlsx_create.',
      )
    }
    if (fs.statSync(abs).isDirectory()) throw new Error(`${abs} is a folder; pass the path of an .xlsx or .xlsm file`)
    const original = fs.readFileSync(abs)
    s = { path: abs, original, current: original, edits: 0, structural: [], settings: [] }
    sessions.set(abs, s)
  }
  return s
}

// The one-line proof an agent ends its reply with after an edit, built from a diff result:
// "Only Data!B11 and Data!C11 changed (plus 8 formula results that depend on them); everything
// else is byte-identical." Cells whose formula is unchanged and only the cached result moved are
// the recalculated results; the rest are the cells written. Empty when the diff found nothing.
function proofLine(d) {
  if (!d || !Array.isArray(d.cells)) return ''
  if (!d.lossless)
    return 'xle found changes outside the cells written (ATTENTION above): tell the user what they are; do not say that nothing else changed.'
  const isFormula = (v) => v && typeof v === 'object' && typeof v.f === 'string'
  const recalc = d.cells.filter((c) => isFormula(c.before) && isFormula(c.after) && c.before.f === c.after.f && !c.style)
  const written = d.cells.filter((c) => !recalc.includes(c)).map((c) => c.cell)
  if (written.length === 0 && recalc.length === 0) return ''
  let what
  if (d.cells_changed > d.cells.length) what = `the ${d.cells_changed} cells listed`
  else if (written.length === 0) what = `${recalc.length} formula result(s)`
  else if (written.length <= 6) what = written.length === 1 ? written[0] : `${written.slice(0, -1).join(', ')} and ${written[written.length - 1]}`
  else {
    // Many cells: one bounding range per sheet ("40 cells in Data!B2:C21").
    const bySheet = new Map()
    for (const ref of written) {
      const m = /^(.*)!\$?([A-Z]+)\$?(\d+)$/.exec(ref)
      if (!m) continue
      const col = [...m[2]].reduce((n, ch) => n * 26 + ch.charCodeAt(0) - 64, 0)
      const b = bySheet.get(m[1]) || { r0: Infinity, r1: 0, c0: Infinity, c1: 0 }
      b.r0 = Math.min(b.r0, +m[3]); b.r1 = Math.max(b.r1, +m[3]); b.c0 = Math.min(b.c0, col); b.c1 = Math.max(b.c1, col)
      bySheet.set(m[1], b)
    }
    const letters = (n) => (n > 26 ? letters(Math.floor((n - 1) / 26)) : '') + String.fromCharCode(65 + ((n - 1) % 26))
    const ranges = [...bySheet].map(([sh, b]) => `${sh}!${letters(b.c0)}${b.r0}:${letters(b.c1)}${b.r1}`)
    what = `${written.length} cells in ${ranges.join(', ')}`
  }
  const plus = d.cells_changed <= d.cells.length && written.length && recalc.length ? ` (plus ${recalc.length} formula result(s) that depend on them)` : ''
  // What the verdict says beyond the cells (a table that grew, a sheet added, column widths…),
  // without the bookkeeping (used range, styles.xml) a reader does not care about.
  const extra = String(d.verdict || '')
    .replace(/^[^.]*\.\s*/, '')
    .replace(/\d+ of \d+ parts byte-identical[^.]*\.\s*/, '')
    .replace(/In edited sheets, everything except the listed cells is byte-identical( apart from)?\.?\s*/, '')
    .replace(/[^;.]*used range \(<dimension>\)[^;.]*[;.]?\s*/g, '')
    .replace(/Expected bookkeeping:.*?\.(\s+|$)/, '')
    .replace(/Nothing else changed\.\s*/, '')
    .replace(/\s*;\s*/g, '; ')
    .replace(/[;\s]+(\.|$)/g, '$1')
    .trim()
  return extra
    ? `Only ${what} changed${plus}; also: ${extra.replace(/\.$/, '')}. Nothing else changed.`
    : `Only ${what} changed${plus}; everything else is byte-identical.`
}

// Appended to xlsx_save and xlsx_diff results so every agent ends an edit reply with the proof.
function proofNote(d) {
  const line = proofLine(d)
  if (!line) return ''
  if (!d.lossless) return '\n' + line
  return `\nEnd your reply to the user with this line, as written: "${line}"`
}

function structuralNote(s) {
  if (!s || !s.structural || s.structural.length === 0) return ''
  return (
    '\nNote: rows/columns were inserted or deleted in this session, so cells moved and a cell-by-cell comparison with the ' +
    'original lists moved cells too. Each structural change was checked when it was made:\n' +
    s.structural.map((x) => `  - ${x}`).join('\n')
  )
}

// Model checks on the cells a write changed (new findings only), appended to the write's report.
function auditNote(before, after) {
  try {
    const r = agent.call('audit_written', [before, after], {})
    return r.text ? '\n' + r.text.trimEnd() : ''
  } catch {
    return ''
  }
}

// After an edit, compute the formulas and store the trusted results as cached values (what
// xlsx_recalc does, and what the CLI's set does), so the staged workbook never holds a formula
// that a reader without a calculator (pandas, previews, graders) sees as blank. `result` is the
// edit's report: only the cells it changed are listed when they cannot be computed. If an
// evaluation fails or times out, the session stops computing after edits (xlsx_recalc still works).
function storeResults(s, result) {
  if (s.noAutoCalc) return ''
  let r
  try {
    r = agent.call('recalc', [s.current, s.original], {})
  } catch (e) {
    s.noAutoCalc = true
    return `\nformula results not stored (${e.message}); run xlsx_recalc before saving`
  }
  s.current = r.bytes
  const c = r.result || {}
  const changed = new Set(((result && result.changes) || []).map((x) => x.cell))
  const refused = (c.refused || []).filter((x) => changed.has(x.cell))
  let text = c.cached_values_written > 0 ? `\nformula results stored: ${c.cached_values_written} cached value(s) written` : ''
  for (const x of refused.slice(0, 5)) text += `\n  not computed ${x.cell}: ${x.reason}`
  if (refused.length > 5) text += `\n  …${refused.length - 5} more not computed (xlsx_recalc lists them)`
  return text
}

// Edits since the last xlsx_save (all of them before the first save). xlsx_diff keeps comparing
// with the file as it was opened, so after a save the note says so.
function stagedNote(s) {
  const n = s.edits - (s.savedEdits || 0)
  if (n <= 0) return ''
  if (s.savedTo)
    return `\n(${n} edit(s) in memory since the last save to ${s.savedTo}; xlsx_save writes them; xlsx_diff still compares with the original as opened)`
  return `\n(${n} unsaved edit(s) in memory; xlsx_save writes them, xlsx_diff shows them)`
}

// xlsx_create with `from`: a new workbook from a CSV, or a new sheet in an open workbook (`into`).
function importInto(a, ctx) {
  const src = resolvePath(a.from, ctx.cwd)
  const data = fs.readFileSync(src)
  const opts = {
    sheet: a.sheet || path.basename(src).replace(/\.[^.]*$/, '').replace(/[:\\/?*[\]]/g, '').slice(0, 31) || 'Sheet1',
    delimiter: a.delimiter,
    encoding: a.encoding,
    decimal_comma: a.decimal_comma,
    text: a.text,
    header: a.header,
  }
  if (a.into) {
    const s = session(a.into, ctx.cwd)
    const r = agent.call('import', [data, s.current], opts)
    s.current = r.bytes
    s.edits += 1
    addSettings(s, r.result)
    return r.text + stagedNote(s)
  }
  const abs = resolvePath(a.path, ctx.cwd)
  if (fs.existsSync(abs) && !a.overwrite) throw new Error(`${abs} already exists; pass overwrite=true, or into=<workbook> to add a sheet`)
  const r = agent.call('import', [data], opts)
  const s = { path: abs, original: r.bytes, current: r.bytes, edits: 0, structural: [], settings: [], created: true }
  sessions.set(abs, s)
  return r.text + `\n(new workbook in memory; xlsx_save writes it to ${abs})`
}

// Sheet settings (column widths, merges, panes, …) this session changed on purpose:
// the lossless check describes them instead of flagging them.
function addSettings(s, result) {
  for (const x of (result && result.settings_changed) || []) if (!s.settings.includes(x)) s.settings.push(x)
}

function writeAtomic(out, bytes) {
  const tmp = path.join(path.dirname(out), `.${path.basename(out)}.xle-tmp`)
  fs.writeFileSync(tmp, bytes)
  fs.renameSync(tmp, out)
}

const handlers = {
  xlsx_open(a, ctx) {
    const abs = resolvePath(a.path, ctx.cwd)
    if (a.reload) sessions.delete(abs)
    const s = session(a.path, ctx.cwd)
    const r = agent.summary(s.current, { file_name: path.basename(abs) })
    return a.format === 'json' ? JSON.stringify(r.result) : r.text + stagedNote(s)
  },
  xlsx_read_range(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const { path: _p, format, ...args } = a
    const r = agent.read(s.current, args)
    return format === 'json' ? JSON.stringify(r.result) : r.text
  },
  xlsx_set_cells(a, ctx) {
    const s = session(a.path, ctx.cwd)
    if (!Array.isArray(a.edits) || a.edits.length === 0) throw new Error('edits must be a non-empty array')
    const r = agent.set(s.current, a.edits, { sheet: a.sheet, extend_tables: a.extend_tables })
    const before = s.current
    s.current = r.bytes
    s.edits += r.result.cells_set
    addSettings(s, r.result)
    const stored = storeResults(s, r.result)
    return r.text + stored + auditNote(before, s.current) + stagedNote(s)
  },
  xlsx_fill_template(a, ctx) {
    const s = session(a.path, ctx.cwd)
    if (!a.values || typeof a.values !== 'object' || Array.isArray(a.values)) throw new Error('values must be an object')
    const r = agent.fill(s.current, a.values, { sheet: a.sheet })
    const before = s.current
    s.current = r.bytes
    s.edits += r.result.cells_set
    addSettings(s, r.result)
    const stored = storeResults(s, r.result)
    return r.text + stored + auditNote(before, s.current) + stagedNote(s)
  },
  xlsx_fill_down(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const op = a.direction === 'right' ? 'fill_right' : 'fill_down'
    const r = agent.call(op, [s.current], { target: a.target, formula: a.formula, sheet: a.sheet })
    const before = s.current
    s.current = r.bytes
    s.edits += r.result.cells_set
    addSettings(s, r.result)
    const stored = storeResults(s, r.result)
    return r.text + stored + auditNote(before, s.current) + stagedNote(s)
  },
  xlsx_add_sheet(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const args = { name: a.name, before: a.before, after: a.after, edits: a.edits }
    const r = a.copy_from
      ? agent.call('copy_sheet', [s.current], { ...args, source: a.copy_from })
      : agent.call('add_sheet', [s.current], args)
    const before = s.current
    s.current = r.bytes
    s.edits += 1 + r.result.cells_set
    const stored = storeResults(s, r.result)
    return r.text + stored + auditNote(before, s.current) + stagedNote(s)
  },
  xlsx_insert_rows(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const op = a.action || 'insert_rows'
    const r = agent.call(op, [s.current], { at: String(a.at), count: a.count, edits: a.edits, format_from: a.format_from })
    const before = s.current
    s.current = r.bytes
    s.structural.push(`${r.result.structure} (${r.result.check})`)
    s.edits += 1 + r.result.cells_set
    const stored = storeResults(s, r.result)
    return r.text + stored + auditNote(before, s.current) + stagedNote(s)
  },
  xlsx_format(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const targets = typeof a.targets === 'string' ? [a.targets] : a.targets
    const r = agent.call('style', [s.current], { targets, style: a.style || {}, sheet: a.sheet })
    s.current = r.bytes
    s.edits += r.result.cells_styled || 0
    return r.text + stagedNote(s)
  },
  xlsx_create(a, ctx) {
    if (a.from) return importInto(a, ctx)
    const abs = resolvePath(a.path, ctx.cwd)
    if (!/\.(xlsx|xlsm)$/i.test(abs)) throw new Error('path must end in .xlsx')
    if (fs.existsSync(abs) && !a.overwrite) throw new Error(`${abs} already exists; open it with xlsx_open, or pass overwrite=true`)
    const blank = agent.call('create', [], { sheets: a.sheets })
    const s = { path: abs, original: blank.bytes, current: blank.bytes, edits: 0, structural: [], settings: [], created: true }
    sessions.set(abs, s)
    // The blank workbook's report says "set 0 cell(s)": keep only its first line when cells follow.
    const hasEdits = Array.isArray(a.edits) && a.edits.length > 0
    let text = hasEdits ? blank.text.split('\n')[0] + '\n' : blank.text
    if (hasEdits) {
      const r = agent.set(s.current, a.edits, { sheet: (a.sheets && a.sheets[0]) || 'Sheet1' })
      s.current = r.bytes
      s.edits += r.result.cells_set
      text += r.text + storeResults(s, r.result)
    }
    return text + `\n(new workbook in memory; xlsx_save writes it to ${abs})`
  },
  xlsx_export_csv(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const out = resolvePath(a.out_path, ctx.cwd)
    const r = agent.call('export_csv', [s.current], { target: a.target, delimiter: a.delimiter, bom: !!a.bom })
    writeAtomic(out, r.bytes)
    return r.text + `wrote ${out}`
  },
  xlsx_layout(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const targets = typeof a.targets === 'string' ? [a.targets] : a.targets || []
    let r
    switch (a.action) {
      case 'column_width':
        if (a.width === undefined) throw new Error('column_width needs width')
        r = agent.call('columns', [s.current], { targets, width: a.width, sheet: a.sheet })
        break
      case 'autofit':
        r = agent.call('columns', [s.current], { targets, autofit: true, sheet: a.sheet })
        break
      case 'hide_columns':
      case 'show_columns':
        r = agent.call('columns', [s.current], { targets, hidden: a.action === 'hide_columns', sheet: a.sheet })
        break
      case 'freeze':
        r = agent.call('freeze', [s.current], { cell: a.cell || targets[0] || 'none', sheet: a.sheet })
        break
      case 'merge':
      case 'unmerge':
        r = agent.call(a.action, [s.current], { targets, center: a.center, discard: a.discard, sheet: a.sheet })
        break
      case 'hide_rows':
      case 'show_rows':
        r = agent.call('rows', [s.current], { targets, hidden: a.action === 'hide_rows', sheet: a.sheet })
        break
      case 'row_height':
        if (a.height === undefined) throw new Error('row_height needs height')
        r = agent.call('rows', [s.current], { targets, height: a.height, sheet: a.sheet })
        break
      case 'hide_sheet':
      case 'show_sheet': {
        const name = a.sheet || targets[0]
        if (!name) throw new Error(`${a.action} needs sheet`)
        r = agent.call('sheet_visibility', [s.current], {
          sheet: name,
          state: a.action === 'show_sheet' ? 'visible' : a.very_hidden ? 'veryHidden' : 'hidden',
        })
        break
      }
      default:
        throw new Error(
          'action must be column_width, autofit, hide_columns, show_columns, hide_rows, show_rows, row_height, hide_sheet, show_sheet, freeze, merge or unmerge',
        )
    }
    s.current = r.bytes
    s.edits += 1
    addSettings(s, r.result)
    return r.text + stagedNote(s)
  },
  xlsx_rules(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const { path: _p, kind, ...args } = a
    if (typeof args.targets === 'string') args.targets = [args.targets]
    const op = kind === 'validation' ? 'validate' : kind === 'conditional_format' ? 'cond_format' : null
    if (!op) throw new Error('kind must be validation or conditional_format')
    const r = agent.call(op, [s.current], args)
    s.current = r.bytes
    s.edits += 1
    addSettings(s, r.result)
    return r.text + stagedNote(s)
  },
  xlsx_chart(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const { path: _p, ...args } = a
    const r = agent.call('chart', [s.current], args)
    s.current = r.bytes
    s.edits += 1
    addSettings(s, r.result)
    return r.text + stagedNote(s)
  },
  xlsx_define_name(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const { path: _p, ...args } = a
    const r = agent.call('define_name', [s.current], args)
    s.current = r.bytes
    s.edits += 1
    addSettings(s, r.result)
    return r.text + stagedNote(s)
  },
  xlsx_note(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const { path: _p, ...args } = a
    const r = agent.call('note', [s.current], args)
    s.current = r.bytes
    s.edits += 1
    addSettings(s, r.result)
    return r.text + stagedNote(s)
  },
  xlsx_table(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const { path: _p, ...args } = a
    const r = agent.call('table', [s.current], args)
    s.current = r.bytes
    s.edits += 1
    addSettings(s, r.result)
    return r.text + stagedNote(s)
  },
  xlsx_link(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const { path: _p, ...args } = a
    const r = agent.call('link', [s.current], args)
    s.current = r.bytes
    s.edits += 1
    addSettings(s, r.result)
    return r.text + stagedNote(s)
  },
  xlsx_image(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const { path: _p, image, ...args } = a
    const pic = fs.readFileSync(resolvePath(image, ctx.cwd, 'image'))
    const r = agent.call('image', [s.current, pic], args)
    s.current = r.bytes
    s.edits += 1
    addSettings(s, r.result)
    return r.text + stagedNote(s)
  },
  xlsx_rename_sheet(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const r = agent.call('rename_sheet', [s.current], { sheet: a.sheet, name: a.name })
    s.current = r.bytes
    s.edits += 1
    return r.text + stagedNote(s)
  },
  xlsx_delete_sheet(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const r = agent.call('delete_sheet', [s.current], { sheet: a.sheet, force: !!a.force })
    s.current = r.bytes
    s.edits += 1
    return r.text + stagedNote(s)
  },
  xlsx_features(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const r = agent.call('features', [s.current], { sheet: a.sheet, only: a.only })
    return a.format === 'json' ? JSON.stringify(r.result) : r.text
  },
  xlsx_xml(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const r = agent.call('xml', [s.current], { part: a.part || a.cells, offset: a.offset, max_chars: a.max_chars })
    return r.text
  },
  xlsx_calc(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const targets = typeof a.targets === 'string' ? [a.targets] : a.targets
    const r = agent.call('calc', [s.current, s.original], { targets, edits: a.edits, sheet: a.sheet })
    return a.format === 'json' ? JSON.stringify(r.result) : r.text
  },
  xlsx_recalc(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const r = agent.call('recalc', [s.current, s.original], {})
    s.current = r.bytes
    s.edits += r.result.cached_values_written
    return r.text + stagedNote(s)
  },
  xlsx_find(a, ctx) {
    const s = session(a.path, ctx.cwd)
    const terms = typeof a.terms === 'string' ? [a.terms] : a.terms
    const r = agent.call('find', [s.current], { terms, sheet: a.sheet, max_cells: a.max_rows })
    return a.format === 'json' ? JSON.stringify(r.result) : r.text
  },
  xlsx_inspect(a, ctx) {
    const s = session(a.path, ctx.cwd)
    let r
    if (a.what === 'audit')
      r = agent.call('audit', a.since_open ? [s.current, s.original] : [s.current], { target: a.target, sheet: a.sheet, all: a.all })
    else if (a.what === 'errors') r = agent.call('errors', [s.current], {})
    else if (a.what === 'goal_seek') r = agent.call('goal_seek', [s.current], { set_cell: a.target, to: a.to, changing: a.changing, sheet: a.sheet })
    else if (a.what === 'precedents' || a.what === 'dependents')
      r = agent.call('trace', [s.current], { target: a.target, direction: a.what, depth: a.depth, sheet: a.sheet })
    else if (a.what === 'model') r = agent.call('model', [s.current], { sheet: a.sheet || a.target })
    else if (a.what === 'check')
      r = agent.call('check', a.since_open === false ? [s.current] : [s.current, s.original], { sheet: a.sheet || a.target })
    else throw new Error('what must be audit, check, model, errors, precedents, dependents or goal_seek')
    return a.format === 'json' ? JSON.stringify(r.result) : r.text
  },
  xlsx_diff(a, ctx) {
    let before, after
    if (a.against) {
      before = fs.readFileSync(resolvePath(a.path, ctx.cwd))
      after = fs.readFileSync(resolvePath(a.against, ctx.cwd))
    } else {
      const s = session(a.path, ctx.cwd)
      before = s.original
      after = s.current
    }
    const s = a.against ? null : sessions.get(resolvePath(a.path, ctx.cwd))
    const r = agent.diff(before, after, { max_cells: a.max_cells ?? 200, allow: s ? s.settings : [] })
    if (a.format === 'json') return JSON.stringify(s && s.structural.length ? { ...r.result, structural_changes: s.structural } : r.result)
    return r.text + structuralNote(s) + (s && !s.structural.length ? proofNote(r.result) : '')
  },
  xlsx_save(a, ctx) {
    const s = session(a.path, ctx.cwd)
    // A workbook made with xlsx_create has nothing on disk yet: save it where it was created.
    if ((typeof a.out_path !== 'string' || !a.out_path.trim()) && !(s.created && !fs.existsSync(s.path))) {
      throw new Error(
        'out_path is required: where to write the edited workbook. Pass a new file name to keep the original ' +
          '(e.g. report.edited.xlsx), or the same path as `path` to overwrite it.',
      )
    }
    const out = a.out_path && a.out_path.trim() ? resolvePath(a.out_path, ctx.cwd, 'out_path') : s.path
    // A workbook made with xlsx_create, saved where it was created for the first time: from now on the
    // file on disk is the original (xlsx_open shows it, xlsx_diff compares with it), not the blank it started from.
    const firstSave = s.created && out === s.path && !fs.existsSync(s.path)
    writeAtomic(out, s.current)
    const d = agent.diff(s.original, s.current, { max_cells: 5000, allow: s.settings })
    if (firstSave) {
      s.original = s.current
      s.created = false
      s.edits = 0
      s.savedEdits = 0
      s.savedTo = undefined
      s.structural = []
      s.settings = []
      return (
        `wrote ${out} (${s.current.length} bytes)\ncheck: ${d.result.verdict}` +
        '\n(saved the new workbook: xlsx_diff on this path now compares with this file as saved)'
      )
    }
    s.savedEdits = s.edits
    s.savedTo = out
    return (
      `wrote ${out} (${s.current.length} bytes)\ncheck: ${d.result.verdict}` +
      structuralNote(s) +
      '\n(saved: no unsaved edits now; xlsx_diff on this path still compares with the file as first opened)' +
      (s.structural.length ? '' : proofNote(d.result))
    )
  },
}

// Argument names agents often guess before they have read a tool's schema (Claude Code loads MCP
// schemas on demand, so the first call can come from memory). Each alias is used only when the
// tool has no argument of that name and the real one is missing, so it never changes a call that
// was already right.
const PATH_ALIASES = ['file', 'file_path', 'filepath', 'filename', 'workbook', 'workbook_path', 'xlsx', 'input', 'input_path']
const OUT_ALIASES = ['output_path', 'output', 'out', 'outfile', 'out_file', 'output_file', 'dest', 'destination', 'save_as', 'save_to', 'new_path', 'target_path', 'to']
const ALIASES = {
  path: PATH_ALIASES,
  out_path: OUT_ALIASES,
  target: ['range', 'ref', 'cells', 'cell', 'address', 'area'],
  terms: ['query', 'term', 'search', 'text', 'q', 'keywords', 'keyword', 'values', 'value'],
  edits: ['cells', 'changes', 'updates', 'writes', 'values', 'data'],
  against: ['other', 'other_path', 'compare_to', 'compare_with', 'with', 'after'],
  targets: ['target', 'range', 'ranges', 'cells'],
}
const EDIT_CELL_ALIASES = ['ref', 'address', 'target', 'range', 'cells']

function normalizeArgs(tool, args) {
  const props = tool.inputSchema.properties || {}
  const a = { ...args }
  for (const [name, aliases] of Object.entries(ALIASES)) {
    if (!(name in props) || a[name] !== undefined) continue
    const alias = aliases.find((x) => !(x in props) && a[x] !== undefined)
    if (alias === undefined) continue
    a[name] = a[alias]
    delete a[alias]
  }
  if (tool.name === 'xlsx_find' && typeof a.terms === 'string') a.terms = [a.terms]
  if (tool.name === 'xlsx_find' && Array.isArray(a.terms)) a.terms = a.terms.map(String)
  if ((tool.name === 'xlsx_set_cells' || tool.name === 'xlsx_create') && a.edits && typeof a.edits === 'object') {
    // {"Data!B11": 48200} → [{cell: "Data!B11", value: 48200}]; one edit object → [edit].
    if (!Array.isArray(a.edits)) {
      const keys = Object.keys(a.edits)
      a.edits = 'cell' in a.edits || EDIT_CELL_ALIASES.some((k) => k in a.edits) ? [a.edits] : keys.map((cell) => ({ cell, value: a.edits[cell] }))
    }
    a.edits = a.edits.map((e) => {
      if (!e || typeof e !== 'object' || e.cell !== undefined) return e
      const k = EDIT_CELL_ALIASES.find((x) => e[x] !== undefined)
      if (k === undefined) return e
      const { [k]: cell, ...rest } = e
      return { cell, ...rest }
    })
  }
  return a
}

// "path (string, required), terms (array of strings, required), sheet (string)…"
function argList(tool) {
  const props = tool.inputSchema.properties || {}
  const req = tool.inputSchema.required || []
  const kind = (p) => (p.type === 'array' ? `array${p.items && p.items.type ? ` of ${p.items.type}s` : ''}` : p.type || 'any')
  return Object.entries(props)
    .map(([k, p]) => `${k} (${kind(p)}${req.includes(k) ? ', required' : ''})`)
    .join(', ')
}

// A missing required argument fails before the tool runs, with the names the tool takes and the
// names it was given, so the next call can be right.
function checkArgs(tool, args) {
  const props = tool.inputSchema.properties || {}
  const missing = (tool.inputSchema.required || []).filter((k) => args[k] === undefined || args[k] === null || args[k] === '')
  // xlsx_save: out_path may be left out only for a workbook made with xlsx_create (the handler checks).
  if (missing.length === 0) return
  const unknown = Object.keys(args).filter((k) => !(k in props))
  throw new Error(
    `${tool.name} is missing ${missing.map((k) => '`' + k + '`').join(', ')}.` +
      (unknown.length ? ` Unknown argument(s): ${unknown.join(', ')}.` : '') +
      ` ${tool.name} takes: ${argList(tool)}.`,
  )
}

/** Run a tool. Returns MCP CallToolResult content. */
function callTool(name, args, ctx = {}) {
  const h = handlers[name]
  const tool = tools.find((t) => t.name === name)
  if (!h || !tool) return { content: [{ type: 'text', text: `unknown tool ${name}` }], isError: true }
  try {
    const a = normalizeArgs(tool, args && typeof args === 'object' ? args : {})
    checkArgs(tool, a)
    let text = h(a, ctx)
    const unknown = Object.keys(a).filter((k) => !(k in (tool.inputSchema.properties || {})))
    if (unknown.length) text += `\nnote: unknown argument(s) ${unknown.join(', ')}; ${name} takes: ${argList(tool)}.`
    return { content: [{ type: 'text', text }] }
  } catch (e) {
    return { content: [{ type: 'text', text: `error: ${e.message}` }], isError: true }
  }
}

module.exports = { tools, callTool, sessions, setEngineLoader }
