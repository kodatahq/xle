#!/usr/bin/env node
// Start an MCP stdio server with the given command, do the handshake, list its tools,
// then call xlsx_open on FILE. Exits non-zero unless every step answers.
//   node scripts/release/mcp-smoke.mjs FILE -- npx --no-install @xlehq/mcp
import { spawn } from 'node:child_process'
import readline from 'node:readline'
import path from 'node:path'

const sep = process.argv.indexOf('--')
const file = path.resolve(process.argv[2])
const [cmd, ...argv] = process.argv.slice(sep + 1)
if (sep < 0 || !cmd) {
  console.error('usage: mcp-smoke.mjs FILE -- COMMAND [ARGS…]')
  process.exit(2)
}
// npx is a .cmd shim on Windows.
const p = spawn(cmd, argv, { stdio: ['pipe', 'pipe', 'inherit'], shell: process.platform === 'win32' })
const timer = setTimeout(() => fail('timed out after 120 s'), 120_000)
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
function fail(msg) {
  console.error(`mcp-smoke: ${msg}`)
  process.exit(1)
}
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

const init = await req('initialize', {
  protocolVersion: '2025-06-18',
  capabilities: {},
  clientInfo: { name: 'release-smoke', version: '0' },
})
console.log(`server ${init.serverInfo.name} ${init.serverInfo.version}, protocol ${init.protocolVersion}`)
p.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n')
const { tools } = await req('tools/list', {})
console.log(`${tools.length} tools: ${tools.map((t) => t.name).join(', ')}`)
if (tools.length < 10) fail('expected the full tool list')
const r = await req('tools/call', { name: 'xlsx_open', arguments: { path: file } })
if (r.isError) fail(`xlsx_open: ${r.content[0].text}`)
console.log(r.content[0].text.split('\n').slice(0, 4).join('\n'))
clearTimeout(timer)
p.stdin.end()
p.kill()
process.exit(0)
