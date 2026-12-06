// The wasm engine (as the Worker runs it) must give the same text and the same
// bytes as the native engine on every fixture. Needs ./build.sh and the native
// Node binding (bindings/node: npm run build).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'
import path from 'node:path'
import { setModule, agent as wasm, resetEngine, engineMemory } from '../src/engine.js'

const here = path.dirname(fileURLToPath(import.meta.url))
const root = path.resolve(here, '../../..')
const native = createRequire(import.meta.url)(path.join(root, 'bindings/node')).agent
setModule(new WebAssembly.Module(readFileSync(path.join(here, '../pkg/xle_wasm_bg.wasm'))))

const fixtures = readdirSync(path.join(root, 'tests/fixtures')).filter((f) => /\.xls[xm]$/.test(f))

function both(fn) {
  const out = []
  for (const a of [native, wasm]) {
    try {
      const r = fn(a)
      out.push({ text: r.text, bytes: r.bytes ? Buffer.from(r.bytes).toString('base64') : null })
    } catch (e) {
      out.push({ error: e.message })
    }
  }
  assert.deepEqual(out[1], out[0])
  return out[0]
}

for (const f of fixtures) {
  test(`same results: ${f}`, () => {
    const data = readFileSync(path.join(root, 'tests/fixtures', f))
    resetEngine()
    const sheet = native.summary(data, {}).result.sheets.find((s) => s.used)?.name
    both((a) => a.summary(data, { file_name: f }))
    both((a) => a.read(data, { sheet, formulas: true }))
    both((a) => a.call('audit', [data], {}))
    const edits = [{ sheet, cell: 'AAA1', value: 1 }, { sheet, cell: 'AAA2', formula: 'AAA1*2' }]
    const set = native.set(data, edits, {})
    both((a) => a.set(data, edits, {}))
    both((a) => a.recalc(set.bytes, data, {}))
    both((a) => a.call('calc', [set.bytes], { targets: [`'${sheet}'!AAA2`] }))
    both((a) => a.diff(data, set.bytes, { max_cells: 50 }))
  })
}

test('a fresh instance after reset starts from a small heap', () => {
  wasm.call('create', [], {})
  resetEngine()
  assert.equal(engineMemory(), 0)
  wasm.call('create', [], {})
  assert.ok(engineMemory() < 32 * 2 ** 20)
})
