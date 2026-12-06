// Repeat runs on the large files for stable speed/memory numbers.
// Usage: node perf.mjs [--runs 3]. Writes out/perf.json. The 82 MB WDI file is
// excluded (its single run in results.json is used).
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'

const runs = Number(process.argv[process.argv.indexOf('--runs') + 1]) || 3
const PY = process.env.PYTHON || 'python3'
const ENGINES = ['xlsx-engine', 'exceljs', 'sheetjs', 'hucre', 'modern-xlsx', 'xlsx-populate', 'excelize', 'openpyxl']
const R = JSON.parse(fs.readFileSync('out/results.json', 'utf8'))
const files = Object.keys(R).filter((f) => R[f].size > 800000 && !f.includes('huge'))
const out = { runs, files: {} }
for (const f of files) {
  const src = path.resolve('../corpus/.cache', f)
  const ext = path.extname(f)
  for (const e of ENGINES) {
    const samples = []
    for (let i = 0; i < runs; i++) {
      const dst = path.resolve('out', `perf.${e}${ext}`)
      const argv = e === 'openpyxl'
        ? [PY, ['edit_openpyxl.py', src, dst, R[f].sheet, 'A1', 'EDITED-BY-BENCH']]
        : [process.execPath, ['edit.mjs', e, src, dst, R[f].sheet, 'A1', 'EDITED-BY-BENCH']]
      const p = spawnSync(argv[0], argv[1], { encoding: 'utf8', timeout: 15 * 60 * 1000 })
      let r
      try { r = JSON.parse(p.stdout.trim().split('\n').pop()) } catch { r = { ok: false, error: p.error ? String(p.error) : `exit ${p.status} ${p.signal || ''}` } }
      samples.push(r)
      if (!r.ok) break
    }
    const ok = samples.filter((s) => s.ok)
    const med = (xs) => xs.sort((a, b) => a - b)[Math.floor(xs.length / 2)]
    ;(out.files[f] ||= {})[e] = ok.length === samples.length
      ? { ok: true, ms: med(ok.map((s) => s.ms)), maxRssMB: Math.max(...ok.map((s) => s.maxRssMB)), samples: ok.map((s) => Math.round(s.ms)) }
      : samples[samples.length - 1]
    console.log(f, e, JSON.stringify(out.files[f][e]))
  }
}
fs.writeFileSync('out/perf.json', JSON.stringify(out, null, 1))
