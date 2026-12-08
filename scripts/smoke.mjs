#!/usr/bin/env node
// End-to-end check of the plugin on this machine: start the MCP server through the
// launcher (which downloads and verifies the engine if needed), create a workbook, edit
// a cell, check the diff, save, reopen and read it back; then run the `xle` CLI.
//
//   node scripts/smoke.mjs
//
// Uses a temporary cache unless XLE_DATA is set. Exits non-zero on any failure.
import { spawn, spawnSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import readline from 'node:readline'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const LAUNCHER = path.join(ROOT, 'launcher', 'xle.js')
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-smoke-'))
const env = { ...process.env, XLE_DATA: process.env.XLE_DATA || path.join(work, 'data') }
const file = path.join(work, 'smoke.xlsx')
const edited = path.join(work, 'smoke-edited.xlsx')

function fail(msg) {
  console.error(`smoke: ${msg}`)
  process.exit(1)
}
const p = spawn(process.execPath, [LAUNCHER], { stdio: ['pipe', 'pipe', 'inherit'], env })
const timer = setTimeout(() => fail('timed out after 180 s'), 180_000)
const waiting = new Map()
readline.createInterface({ input: p.stdout }).on('line', (l) => {
  let m
  try {
    m = JSON.parse(l)
  } catch {
    return fail(`non-JSON line on stdout: ${l}`)
  }
  waiting.get(m.id)?.(m)
})
p.on('exit', (code) => waiting.size && fail(`server exited (${code}) before answering`))
let id = 0
const req = (method, params) =>
  new Promise((resolve) => {
    const i = ++id
    waiting.set(i, (m) => {
      waiting.delete(i)
      if (m.error) fail(`${method}: ${JSON.stringify(m.error)}`)
      resolve(m.result)
    })
    p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: i, method, params }) + '\n')
  })
const call = async (name, args) => {
  const r = await req('tools/call', { name, arguments: args })
  const text = r.content.map((c) => c.text).join('\n')
  if (r.isError) fail(`${name}: ${text}`)
  console.log(`${name}: ${text.split('\n')[0]}`)
  return text
}

const init = await req('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'xle-smoke', version: '0' } })
console.log(`server ${init.serverInfo.name} ${init.serverInfo.version}`)
p.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n')
const { tools } = await req('tools/list', {})
if (tools.length < 10) fail(`expected the full tool list, got ${tools.map((t) => t.name).join(', ')}`)
console.log(`${tools.length} tools`)
await call('xlsx_create', { path: file, sheets: ['Inputs'], edits: [{ cell: 'A1', value: 'Price' }, { cell: 'B1', value: 10 }, { cell: 'B2', formula: 'B1*2' }] })
await call('xlsx_save', { path: file, out_path: file })
await call('xlsx_open', { path: file })
await call('xlsx_set_cells', { path: file, sheet: 'Inputs', edits: [{ cell: 'B1', value: 21 }] })
const diff = await call('xlsx_diff', { path: file })
if (!/B1/.test(diff)) fail(`diff does not mention B1:\n${diff}`)
await call('xlsx_save', { path: file, out_path: edited })
const back = await call('xlsx_read_range', { path: edited, target: 'Inputs!A1:B2', formulas: true })
if (!back.includes('21')) fail(`B1 was not saved:\n${back}`)
clearTimeout(timer)
p.stdin.end()
p.kill()

const cli = spawnSync(process.execPath, [LAUNCHER, 'cli', 'summary', edited], { env, encoding: 'utf8' })
if (cli.status !== 0) fail(`xle summary exited ${cli.status}: ${cli.stderr}`)
console.log(`xle summary: ${cli.stdout.split('\n')[0]}`)
fs.rmSync(work, { recursive: true, force: true })
console.log('smoke: ok')
