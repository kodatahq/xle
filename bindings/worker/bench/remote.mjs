// Remote timings against the deployed Worker: one request per op (upload +
// run + reply), wall time measured here. Needs XLE_URL and XLE_TOKEN in the
// environment. Usage: [REPS=5] [PAUSE_MS=0] node bench/remote.mjs file.xlsx [...]
import { readFileSync } from 'node:fs'
import path from 'node:path'

const URL_ = process.env.XLE_URL
const TOKEN = process.env.XLE_TOKEN
if (!URL_ || !TOKEN) throw new Error('set XLE_URL and XLE_TOKEN')

async function run(name, data, steps) {
  const form = new FormData()
  form.append('file', new Blob([data]), name)
  form.append('steps', JSON.stringify(steps))
  const t0 = performance.now()
  const r = await fetch(`${URL_}/v1/run`, { method: 'POST', headers: { authorization: `Bearer ${TOKEN}` }, body: form })
  const body = await r.text()
  const ms = performance.now() - t0
  let j = null
  try {
    j = JSON.parse(body)
  } catch {}
  const err = r.status !== 200 ? `HTTP ${r.status} ${body.slice(0, 40)}` : j.results.find((x) => x.isError)?.text?.slice(0, 160)
  return { ms, status: r.status, err, mem: j && j.peak_memory }
}

const REPS = Number(process.env.REPS || 5)
// Pause before each request (ms): the free plan tolerates short CPU bursts, then
// enforces its limit strictly, so back-to-back runs understate what works.
const PAUSE = Number(process.env.PAUSE_MS || 0)
console.log(`| file | size | op | ok / ${REPS} | wall ms (median of ok) | wasm heap | first failure |`)
console.log('|---|---:|---|---:|---:|---:|---|')
for (const f of process.argv.slice(2)) {
  const data = readFileSync(f)
  const name = path.basename(f)
  const p = { path: name }
  const ops = {
    noop: [{ tool: 'xlsx_xml', arguments: { ...p, part: '[Content_Types].xml', max_chars: 10 } }],
    open: [{ tool: 'xlsx_open', arguments: p }],
    read: [{ tool: 'xlsx_read_range', arguments: { ...p, target: 'A1:J50' } }],
    set: [{ tool: 'xlsx_set_cells', arguments: { ...p, edits: [{ cell: 'AAA1', value: 1 }] } }],
    recalc: [
      { tool: 'xlsx_set_cells', arguments: { ...p, edits: [{ cell: 'AAA1', value: 1 }] } },
      { tool: 'xlsx_recalc', arguments: p },
    ],
    diff: [
      { tool: 'xlsx_set_cells', arguments: { ...p, edits: [{ cell: 'AAA1', value: 1 }] } },
      { tool: 'xlsx_diff', arguments: p },
    ],
  }
  for (const [op, steps] of Object.entries(ops)) {
    const rs = []
    for (let i = 0; i < REPS; i++) {
      if (PAUSE) await new Promise((r) => setTimeout(r, PAUSE))
      rs.push(await run(name, data, steps))
    }
    const good = rs.filter((r) => r.status === 200 && !r.err).sort((a, b) => a.ms - b.ms)
    const bad = rs.find((r) => r.status !== 200 || r.err)
    const med = good.length ? good[Math.floor(good.length / 2)] : null
    const mem = med && med.mem ? `${(med.mem / 2 ** 20).toFixed(0)} MiB` : '-'
    const why = bad ? (bad.status !== 200 ? `HTTP ${bad.status} ${bad.status === 503 ? '(1102 resource limits)' : ''}` : bad.err) : ''
    console.log(`| ${name} | ${(data.length / 1e6).toFixed(2)} MB | ${op} | ${good.length} | ${med ? med.ms.toFixed(0) : '-'} | ${mem} | ${why} |`)
  }
}
