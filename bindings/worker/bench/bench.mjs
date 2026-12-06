// Parity and timing: the same agent ops through the wasm engine (this Worker's
// build, run in Node's V8) and the native engine (bindings/node), on corpus
// files. Outputs must match byte for byte. Usage:
//   node bench/bench.mjs [file.xlsx ...]      (default: a small-to-large corpus set)
import { readFileSync, existsSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'
import path from 'node:path'

// Native evaluations give up after this many seconds (wasm has no timeout: the
// Worker's CPU limit plays that role).
process.env.XLE_CALC_TIMEOUT ??= '20'
import { setModule, agent as wasmAgent, resetEngine, engineMemory } from '../src/engine.js'

const here = path.dirname(fileURLToPath(import.meta.url))
const root = path.resolve(here, '../../..')
const require = createRequire(import.meta.url)
const native = require(path.join(root, 'bindings/node')).agent

let t = performance.now()
const mod = new WebAssembly.Module(readFileSync(path.join(here, '../pkg/xle_wasm_bg.wasm')))
const compileMs = performance.now() - t
setModule(mod)
t = performance.now()
wasmAgent.call('create', [], {})
const instMs = performance.now() - t

const DEFAULT = [
  'poi_monthly_budget.xlsx',
  'poi_structured_refs.xlsx',
  'poi_formula_eval.xlsx',
  'gov_us_eia_steo.xlsx',
  'gov_us_census_cities_pop.xlsx',
  'gov_fr_insee_unites_urbaines.xlsx',
  'gov_us_bls_qcew_large.xlsx',
]
const files = process.argv.slice(2).length
  ? process.argv.slice(2)
  : DEFAULT.map((f) => path.join(root, 'corpus/.cache', f)).filter(existsSync)

function time(fn, reps) {
  let best = Infinity
  let out
  for (let i = 0; i < reps; i++) {
    const t0 = performance.now()
    out = fn()
    best = Math.min(best, performance.now() - t0)
  }
  return [best, out]
}

function same(a, b) {
  if (a.text !== b.text) return false
  if (!!a.bytes !== !!b.bytes) return false
  if (a.bytes && Buffer.compare(Buffer.from(a.bytes), Buffer.from(b.bytes)) !== 0) return false
  return true
}

console.log(`wasm compile ${compileMs.toFixed(0)} ms, instantiate+first call ${instMs.toFixed(1)} ms`)
console.log('| file | size | op | native ms | wasm ms | ratio | same output |')
console.log('|---|---:|---|---:|---:|---:|---|')
const fails = []
for (const f of files) {
  const data = readFileSync(f)
  const name = path.basename(f)
  const reps = data.length < 2e6 ? 3 : 1
  resetEngine()
  const sheet = native.summary(data, {}).result.sheets.find((s) => s.used)?.name
  const edits = [{ sheet, cell: 'AAA1', value: 1 }]
  const ops = [
    ['open', (a) => a.summary(data, { file_name: name })],
    ['read', (a) => a.read(data, { sheet, target: 'A1:J50' })],
    ['set', (a) => a.set(data, edits, {})],
  ]
  let edited
  for (const [op, fn] of ops) {
    let nat, wa, tn, tw
    try {
      ;[tn, nat] = time(() => fn(native), reps)
    } catch (e) {
      nat = { text: 'error: ' + e.message }
      tn = NaN
    }
    try {
      ;[tw, wa] = time(() => fn(wasmAgent), reps)
    } catch (e) {
      wa = { text: 'error: ' + e.message }
      tw = NaN
    }
    if (op === 'set') edited = nat.bytes
    const ok = same(nat, wa)
    if (!ok) fails.push(`${name} ${op}`)
    console.log(`| ${name} | ${(data.length / 1e6).toFixed(2)} MB | ${op} | ${tn.toFixed(1)} | ${tw.toFixed(1)} | ${(tw / tn).toFixed(1)}x | ${ok ? 'yes' : 'NO'} |`)
  }
  for (const [op, fn] of [
    ['recalc', (a) => a.recalc(edited, data, {})],
    ['diff', (a) => a.diff(data, edited, { max_cells: 200 })],
  ]) {
    let nat, wa, tn, tw, cold
    try {
      ;[tn, nat] = time(() => fn(native), 1)
    } catch (e) {
      nat = { text: 'error: ' + e.message }
      tn = NaN
    }
    if (/did not finish/.test(nat.text)) {
      console.log(`| ${name} | ${(data.length / 1e6).toFixed(2)} MB | ${op} | timeout | skipped (no wasm timeout) | | |`)
      continue
    }
    try {
      resetEngine()
      ;[cold] = time(() => fn(wasmAgent), 1)
      ;[tw, wa] = time(() => fn(wasmAgent), 1)
    } catch (e) {
      wa = { text: 'error: ' + e.message }
      tw = cold = NaN
    }
    const ok = same(nat, wa)
    if (!ok) fails.push(`${name} ${op}: native ${nat.text.slice(0, 120)} | wasm ${wa.text.slice(0, 120)}`)
    console.log(`| ${name} | ${(data.length / 1e6).toFixed(2)} MB | ${op} | ${tn.toFixed(1)} | ${tw.toFixed(1)} (fresh instance ${cold.toFixed(1)}) | ${(tw / tn).toFixed(1)}x | ${ok ? 'yes' : 'NO'} |`)
  }
  console.log(`|  |  | wasm memory after file | | ${(engineMemory() / 2 ** 20).toFixed(0)} MiB | | |`)
}
if (fails.length) {
  console.log('\nmismatches:\n' + fails.join('\n'))
  process.exitCode = 1
}
