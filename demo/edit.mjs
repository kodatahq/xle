// Apply a list of cell edits with one engine and save. Runs in its own process so
// a crash or a hang in one engine cannot take the server down.
// Usage: node edit.mjs <engine> <in> <out> <edits.json>
// edits.json: [{ sheet, cell, kind: 'n'|'s'|'f', value }]
// Prints one JSON line: { ok, ms, error }. Timing covers read + edits + write.
import fs from 'node:fs'
import { createRequire } from 'node:module'
const require = createRequire(import.meta.url)

const [engine, inPath, outPath, editsPath] = process.argv.slice(2)
const edits = JSON.parse(fs.readFileSync(editsPath, 'utf8'))

const engines = {
  async 'xlsx-engine'(buf) {
    const xe = require('@xlehq/node')
    const wb = xe.open(buf)
    for (const e of edits) {
      const c = wb.sheet(e.sheet).cell(e.cell)
      if (e.kind === 'f') c.formula = e.value
      else c.value = e.kind === 'n' ? Number(e.value) : e.value
    }
    return wb.save()
  },
  async exceljs(buf) {
    const ExcelJS = require('exceljs')
    const wb = new ExcelJS.Workbook()
    await wb.xlsx.load(buf)
    for (const e of edits) {
      const ws = wb.getWorksheet(e.sheet)
      if (!ws) throw new Error(`exceljs cannot find sheet "${e.sheet}"`)
      const c = ws.getCell(e.cell)
      c.value = e.kind === 'f' ? { formula: e.value } : e.kind === 'n' ? Number(e.value) : e.value
    }
    return Buffer.from(await wb.xlsx.writeBuffer())
  },
}

const buf = fs.readFileSync(inPath)
const t0 = performance.now()
try {
  const out = await engines[engine](buf)
  const ms = performance.now() - t0
  fs.writeFileSync(outPath, out)
  console.log(JSON.stringify({ ok: true, ms }))
} catch (e) {
  console.log(JSON.stringify({ ok: false, ms: performance.now() - t0, error: String((e && e.message) || e).slice(0, 300) }))
}
process.exit(0)
