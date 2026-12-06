// Benchmark driver. For each corpus file and each engine: edit one cell, save,
// then analyze what survived and check the result in LibreOffice.
// Usage: node run.mjs [--only <substring>] [--engines a,b] [--no-lo]
// Writes out/results.json (raw) incrementally.
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { createRequire } from 'node:module'
const require = createRequire(import.meta.url)
const xe = require('@xlehq/node')

const args = process.argv.slice(2)
const opt = (k) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : null }
const ONLY = opt('--only')
const ENGINES = (opt('--engines') || 'xlsx-engine,exceljs,sheetjs,hucre,modern-xlsx,xlsx-populate,excelize,openpyxl').split(',')
const NO_LO = args.includes('--no-lo')
const PY = process.env.PYTHON || 'python3'
const CORPUS = path.resolve('../corpus/.cache')
const OUT = path.resolve('out')
const RESULTS = path.join(OUT, 'results.json')
const CELL = 'A1'
const VALUE = 'EDITED-BY-BENCH'
const EDIT_TIMEOUT = 15 * 60 * 1000

fs.mkdirSync(OUT, { recursive: true })
const results = fs.existsSync(RESULTS) ? JSON.parse(fs.readFileSync(RESULTS, 'utf8')) : {}
const save = () => fs.writeFileSync(RESULTS, JSON.stringify(results, null, 1))

function json(cmd, argv, timeout) {
  const p = spawnSync(cmd, argv, { encoding: 'utf8', timeout, maxBuffer: 64 << 20 })
  if (p.error) return { ok: false, error: p.error.code === 'ETIMEDOUT' ? 'timeout' : String(p.error) }
  const line = (p.stdout || '').trim().split('\n').pop()
  try {
    return JSON.parse(line)
  } catch {
    return { ok: false, error: `exit ${p.status} ${p.signal || ''}: ${(p.stderr || '').trim().split('\n').slice(-2).join(' ').slice(0, 300)}` }
  }
}

const files = fs.readdirSync(CORPUS).filter((f) => /\.xls[xm]$/i.test(f) && (!ONLY || f.includes(ONLY))).sort()
for (const f of files) {
  const src = path.join(CORPUS, f)
  const info = xe.open(fs.readFileSync(src)).sheets
  const idx = info.findIndex((s) => s.kind === 'worksheet' && s.state === 'visible')
  const sheet = info[idx].name
  const r = (results[f] ||= { sheet, sheetNo: idx + 1, size: fs.statSync(src).size, engines: {} })
  if (!NO_LO && !r.loOriginal) r.loOriginal = json(PY, ['-I', 'lo_check.py', src, String(idx + 1), '__none__', path.join(OUT, 'lo')], 15 * 60 * 1000)
  for (const e of ENGINES) {
    const ext = path.extname(f)
    const dst = path.join(OUT, `${path.basename(f, ext)}.${e}${ext}`)
    process.stdout.write(`${f} :: ${e} ... `)
    const run = e === 'openpyxl'
      ? json(PY, ['edit_openpyxl.py', src, dst, sheet, CELL, VALUE], EDIT_TIMEOUT)
      : json(process.execPath, ['edit.mjs', e, src, dst, sheet, CELL, VALUE], EDIT_TIMEOUT)
    const res = { run }
    if (run.ok) {
      res.analysis = json(PY, ['-I', 'analyze.py', src, dst, sheet, CELL, VALUE], 30 * 60 * 1000)
      if (!NO_LO) res.lo = json(PY, ['-I', 'lo_check.py', dst, String(idx + 1), VALUE, path.join(OUT, 'lo')], 15 * 60 * 1000)
      if (f.includes('huge')) fs.rmSync(dst, { force: true }) // keep disk usage sane
    }
    r.engines[e] = res
    save()
    const a = res.analysis || {}
    console.log(run.ok ? `ok ${run.ms.toFixed(0)}ms ${run.maxRssMB.toFixed(0)}MB lost=${(a.lostParts || []).length} edit=${a.editOk} lo=${res.lo ? res.lo.editVisible : '-'}` : `FAIL ${run.error}`)
  }
}
