// The xle engine compiled to WebAssembly, behind the same `agent` interface the
// Node binding exposes (bindings/node/index.js), so bindings/mcp/tools.js runs
// unchanged on top of it.
import { initSync, agent_call, last_panic, __xle_reset } from '../pkg/xle_wasm.js'

let wasmModule = null
let live = false

/** Give the engine its compiled module (a WebAssembly.Module). */
export function setModule(m) {
  wasmModule = m
  live = false
}

function ensure() {
  if (!live) {
    initSync({ module: wasmModule })
    live = true
  }
}

/**
 * Drop the instance. The next call builds a new one with a fresh, empty heap:
 * nothing from one request stays in engine memory for the next, and a trap
 * (a Rust panic aborts on wasm32) does not poison later calls.
 */
export function resetEngine() {
  __xle_reset()
  live = false
}

/** Bytes of linear memory the current instance holds (0 when none). */
export function engineMemory() {
  if (!live) return 0
  const w = initSync({ module: wasmModule })
  return w.memory.buffer.byteLength
}

function call(op, inputs, args) {
  ensure()
  const lens = new Uint32Array(inputs.length)
  let total = 0
  inputs.forEach((b, i) => {
    lens[i] = b.length
    total += b.length
  })
  const data = new Uint8Array(total)
  let at = 0
  for (const b of inputs) {
    data.set(b, at)
    at += b.length
  }
  let r
  try {
    r = agent_call(op, data, lens, JSON.stringify(args ?? {}))
  } catch (e) {
    if (e instanceof WebAssembly.RuntimeError) {
      let why = e.message
      try {
        why = last_panic() || why
      } catch {}
      resetEngine()
      throw new Error(`the engine crashed on this workbook (${why})`)
    }
    throw e
  }
  const out = { result: JSON.parse(r.json), text: r.text }
  const bytes = r.bytes
  if (bytes) out.bytes = bytes
  r.free()
  return out
}

export const agent = {
  call,
  summary: (data, args) => call('summary', [data], args),
  read: (data, args) => call('read', [data], args),
  set: (data, edits, args) => call('set', [data], { ...args, edits }),
  fill: (data, values, args) => call('fill', [data], { ...args, values }),
  diff: (before, after, args) => call('diff', [before, after], args),
  recalc: (data, original, args) => call('recalc', original ? [data, original] : [data], args),
  calc: (data, args) => call('calc', [data], args),
}
