// Re-run analyze.py on existing outputs (after an analyzer fix) without re-running engines.
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
const PY = process.env.PYTHON || 'python3'
const R = JSON.parse(fs.readFileSync('out/results.json', 'utf8'))
for (const [f, r] of Object.entries(R)) {
  const ext = path.extname(f)
  for (const [e, x] of Object.entries(r.engines)) {
    const dst = path.resolve('out', `${path.basename(f, ext)}.${e}${ext}`)
    if (!x.run.ok || !fs.existsSync(dst)) continue
    const p = spawnSync(PY, ['-I', 'analyze.py', path.resolve('../corpus/.cache', f), dst, r.sheet, 'A1', 'EDITED-BY-BENCH'], { encoding: 'utf8', maxBuffer: 64 << 20 })
    x.analysis = JSON.parse(p.stdout.trim().split('\n').pop())
  }
  console.log('reanalyzed', f)
}
fs.writeFileSync('out/results.json', JSON.stringify(R, null, 1))
