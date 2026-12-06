// Peak wasm heap per op, each op on a fresh engine instance (as in the Worker,
// which drops the instance after every request). Usage: node bench/memory.mjs f.xlsx [...]
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { setModule, agent, resetEngine, engineMemory } from '../src/engine.js'

const here = path.dirname(fileURLToPath(import.meta.url))
setModule(new WebAssembly.Module(readFileSync(path.join(here, '../pkg/xle_wasm_bg.wasm'))))
const mib = (n) => `${(n / 2 ** 20).toFixed(0)}`
console.log('| file | size | open | read | set | recalc | diff | (MiB of wasm heap per op) |')
console.log('|---|---:|---:|---:|---:|---:|---:|---|')
for (const f of process.argv.slice(2)) {
  const data = readFileSync(f)
  const peak = (fn) => {
    resetEngine()
    let r
    try {
      r = fn()
    } catch (e) {
      return [`err`, null]
    }
    return [mib(engineMemory()), r]
  }
  const [mo, sum] = peak(() => agent.summary(data, {}))
  const sheet = sum && sum.result.sheets.find((s) => s.used)?.name
  const [mr] = peak(() => agent.read(data, { sheet, target: 'A1:J50' }))
  const [ms, set] = peak(() => agent.set(data, [{ sheet, cell: 'AAA1', value: 1 }], {}))
  const [mc] = (process.env.SKIP_RECALC || '').split(',').includes(path.basename(f)) ? ['skipped'] : peak(() => agent.recalc(set.bytes, data, {}))
  const [md] = peak(() => agent.diff(data, set.bytes, { max_cells: 200 }))
  console.log(`| ${path.basename(f)} | ${(data.length / 1e6).toFixed(2)} MB | ${mo} | ${mr} | ${ms} | ${mc} | ${md} | |`)
  resetEngine()
}
