// Open a workbook with one engine, set one cell, save. Prints one JSON line:
// { ok, ms, maxRssMB, error }. Timing covers read + edit + write (not process startup).
// Usage: node edit.mjs <engine> <in> <out> <sheet> <cell> <value>
import fs from 'node:fs'
import { createRequire } from 'node:module'
const require = createRequire(import.meta.url)

const [engine, inPath, outPath, sheet, cell, value] = process.argv.slice(2)
const isXlsm = /\.xlsm$/i.test(inPath)

const engines = {
  async 'xlsx-engine'(buf) {
    const xe = require('@xlehq/node')
    const wb = xe.open(buf)
    wb.sheet(sheet).cell(cell).value = value
    return wb.save()
  },
  async exceljs(buf) {
    const ExcelJS = require('exceljs')
    const wb = new ExcelJS.Workbook()
    await wb.xlsx.load(buf)
    wb.getWorksheet(sheet).getCell(cell).value = value
    return Buffer.from(await wb.xlsx.writeBuffer())
  },
  async sheetjs(buf) {
    const XLSX = require('xlsx')
    // Most-preserving options available in the Community Edition.
    const wb = XLSX.read(buf, { type: 'buffer', cellStyles: true, cellFormula: true, cellNF: true, bookVBA: true, cellDates: false })
    const ws = wb.Sheets[sheet]
    const prev = ws[cell] || {}
    ws[cell] = { ...prev, t: 's', v: value, w: undefined, f: undefined }
    const range = XLSX.utils.decode_range(ws['!ref'] || 'A1')
    const c = XLSX.utils.decode_cell(cell)
    range.s.r = Math.min(range.s.r, c.r); range.s.c = Math.min(range.s.c, c.c)
    range.e.r = Math.max(range.e.r, c.r); range.e.c = Math.max(range.e.c, c.c)
    ws['!ref'] = XLSX.utils.encode_range(range)
    return XLSX.write(wb, { type: 'buffer', bookType: isXlsm ? 'xlsm' : 'xlsx', cellStyles: true, bookVBA: true, compression: true })
  },
  async hucre(buf) {
    const { openXlsx, saveXlsx } = await import('hucre/xlsx')
    const wb = await openXlsx(buf)
    const ws = wb.sheets.find((s) => s.name === sheet)
    const c = require('xlsx').utils.decode_cell(cell)
    while (ws.rows.length <= c.r) ws.rows.push([])
    if (!ws.rows[c.r]) ws.rows[c.r] = []
    ws.rows[c.r][c.c] = value
    return Buffer.from(await saveXlsx(wb))
  },
  async 'modern-xlsx'(buf) {
    const mx = await import('modern-xlsx')
    await mx.initWasm()
    const wb = await mx.readBuffer(new Uint8Array(buf))
    wb.getSheet(sheet).cell(cell).value = value
    return Buffer.from(await wb.toBuffer())
  },
  async 'xlsx-populate'(buf) {
    const XlsxPopulate = require('xlsx-populate')
    const wb = await XlsxPopulate.fromDataAsync(buf)
    wb.sheet(sheet).cell(cell).value(value)
    return Buffer.from(await wb.outputAsync())
  },
  async excelize(buf) {
    const { init } = require('excelize-wasm')
    const excelize = await init(require.resolve('excelize-wasm/excelize.wasm.gz'))
    const f = excelize.OpenReader(new Uint8Array(buf))
    if (f.error) throw new Error(f.error)
    const r = f.SetCellValue(sheet, cell, value)
    if (r && r.error) throw new Error(r.error)
    const { buffer, error } = f.WriteToBuffer()
    if (error) throw new Error(error)
    return Buffer.from(buffer)
  },
}

const buf = fs.readFileSync(inPath)
const t0 = performance.now()
try {
  const out = await engines[engine](buf)
  const ms = performance.now() - t0
  fs.writeFileSync(outPath, out)
  console.log(JSON.stringify({ ok: true, ms, maxRssMB: process.resourceUsage().maxRSS / 1024 }))
} catch (e) {
  console.log(JSON.stringify({ ok: false, ms: performance.now() - t0, maxRssMB: process.resourceUsage().maxRSS / 1024, error: String(e && e.message || e).slice(0, 300) }))
}
process.exit(0)
