'use strict'
const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const path = require('node:path')
const zlib = require('node:zlib')
const xe = require('..')

const FIX = path.join(__dirname, '..', '..', '..', 'tests', 'fixtures')
const read = (f) => fs.readFileSync(path.join(FIX, f))

// Minimal zip central-directory reader: name -> { method, crc, raw }.
function zipEntries(buf) {
  let eocd = buf.length - 22
  while (eocd >= 0 && buf.readUInt32LE(eocd) !== 0x06054b50) eocd--
  const count = buf.readUInt16LE(eocd + 10)
  let p = buf.readUInt32LE(eocd + 16)
  const out = new Map()
  for (let i = 0; i < count; i++) {
    const method = buf.readUInt16LE(p + 10)
    const crc = buf.readUInt32LE(p + 16)
    const csize = buf.readUInt32LE(p + 20)
    const nlen = buf.readUInt16LE(p + 28)
    const xlen = buf.readUInt16LE(p + 30)
    const clen = buf.readUInt16LE(p + 32)
    const off = buf.readUInt32LE(p + 42)
    const name = buf.toString('utf8', p + 46, p + 46 + nlen)
    const lnlen = buf.readUInt16LE(off + 26)
    const lxlen = buf.readUInt16LE(off + 28)
    const start = off + 30 + lnlen + lxlen
    out.set(name, { method, crc, raw: buf.subarray(start, start + csize) })
    p += 46 + nlen + xlen + clen
  }
  return out
}
const text = (e) => (e.method === 0 ? e.raw : zlib.inflateRawSync(e.raw)).toString('utf8')

test('reads sheets and values', () => {
  const wb = xe.open(read('ExcelPivotTableSample.xlsx'))
  assert.ok(wb.sheetNames.length >= 3)
  const s = wb.sheet(0)
  const cells = [...s.cells()]
  assert.ok(cells.length > 10)
  assert.ok(cells.some((c) => typeof c.value === 'string'))
})

test('edit one cell: every other part survives byte-for-byte', () => {
  for (const f of ['ExcelPivotTableSample.xlsx', 'WithChartSheet.xlsx', '57181.xlsm']) {
    const src = read(f)
    const wb = xe.open(src)
    const ws = wb.sheets.find((s) => s.kind === 'worksheet')
    ws.cell('B2').value = 'edited'
    const out = wb.save()
    const a = zipEntries(src)
    const b = zipEntries(out)
    const sheetPart = [...a.keys()].filter((k) => !b.has(k))
    assert.deepStrictEqual(sheetPart, [], `${f}: lost parts`)
    let changed = []
    for (const [name, e] of a) {
      if (Buffer.compare(e.raw, b.get(name).raw) !== 0) changed.push(name)
    }
    // Only the edited worksheet, workbook.xml (fullCalcOnLoad) and pivot caches reading
    // the edited cell (refreshOnLoad) may change.
    assert.ok(changed.filter((n) => !n.startsWith('xl/pivotCache/')).length <= 2, `${f}: changed ${changed}`)
    assert.ok(
      changed.every((n) => n.startsWith('xl/worksheets/') || n === 'xl/workbook.xml' || n.startsWith('xl/pivotCache/pivotCacheDefinition')),
      `${f}: changed ${changed}`,
    )
    assert.strictEqual(xe.open(out).sheet(ws.name).cell('B2').value, 'edited')
  }
})

test('value types, formulas, dates, errors, clear', () => {
  const wb = xe.open(read('ExcelPivotTableSample.xlsx'))
  const s = wb.sheet(0)
  s.cell('Z1').value = 42.5
  s.cell('Z2').value = true
  s.cell('Z3').value = new Date(Date.UTC(2024, 0, 1))
  s.cell('Z4').value = new xe.CellError('#N/A')
  s.cell('Z5').formula = '=SUM(Z1:Z1)*2'
  s.cell('Z6').value = 'temp'
  s.cell('Z6').value = null
  s.cell('Z7').value = 10n
  assert.throws(() => (s.cell('Z8').value = {}), TypeError)
  assert.throws(() => s.cell('NOPE').value, /invalid cell reference/)
  const wb2 = xe.open(wb.save())
  const t = wb2.sheet(0)
  assert.strictEqual(t.cell('Z1').value, 42.5)
  assert.strictEqual(t.cell('Z2').value, true)
  assert.strictEqual(t.cell('Z3').value, 45292)
  assert.ok(t.cell('Z4').value instanceof xe.CellError)
  assert.strictEqual(t.cell('Z4').value.code, '#N/A')
  assert.strictEqual(t.cell('Z5').formula, 'SUM(Z1:Z1)*2')
  assert.strictEqual(t.cell('Z6').value, null)
  assert.strictEqual(t.cell('Z7').value, 10)
})

test('recalcOnOpen=false leaves workbook.xml untouched', () => {
  const src = read('WithChartSheet.xlsx')
  const wb = xe.open(src)
  wb.recalcOnOpen = false
  wb.sheets.find((s) => s.kind === 'worksheet').cell('A1').value = 1
  const out = wb.save()
  assert.strictEqual(Buffer.compare(zipEntries(src).get('xl/workbook.xml').raw, zipEntries(out).get('xl/workbook.xml').raw), 0)
  assert.match(text(zipEntries(out).get('[Content_Types].xml')), /Types/)
})

test('chartsheets and unknown sheets are rejected clearly', () => {
  const wb = xe.open(read('WithChartSheet.xlsx'))
  const cs = wb.sheets.find((s) => s.kind === 'chartsheet')
  assert.ok(cs)
  assert.throws(() => cs.cell('A1').value, /not a worksheet/)
  assert.throws(() => wb.sheet('does not exist'), /sheet not found/)
})
