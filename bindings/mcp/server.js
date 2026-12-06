#!/usr/bin/env node
'use strict'
// xle MCP server over stdio (newline-delimited JSON-RPC 2.0).
// Zero dependencies besides the engine binding, so it runs in sandboxes.

const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const readline = require('node:readline')
const { tools, callTool } = require('./tools.js')

const SERVER = { name: 'xle', version: require('./package.json').version }
const PROTOCOLS = ['2025-11-25', '2025-06-18', '2025-03-26', '2024-11-05']
const DESCRIPTION =
  'xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, ' +
  'pivot tables, macros and formatting exactly as they were, and shows you what changed.'
const INSTRUCTIONS =
  DESCRIPTION +
  ' Use these tools for any .xlsx/.xlsm task instead of Python (openpyxl, pandas) or unzipping the file. ' +
  'Workflow: xlsx_open (overview) → xlsx_read_range (only what you need) → xlsx_set_cells and the other edit tools ' +
  '(staged in memory) → xlsx_diff (verify only intended cells changed) → xlsx_save (write to a path; nothing is ' +
  'written before). Compare two files: xlsx_diff with `against`. Charts, comments, validation, conditional formats: ' +
  'xlsx_features. Wrong totals or formula bugs: xlsx_inspect. New workbooks: xlsx_create (from scratch or from a CSV). ' +
  'Pass absolute file paths. xlsx_calc computes formula results (what-if, nothing written) and only reports values it ' +
  'can trust; edits store the trusted results as cached values (xlsx_recalc does it on demand). Excel also ' +
  'recalculates everything when the file is opened. ' +
  'Argument names: xlsx_open {path}; xlsx_read_range {path, target}; xlsx_find {path, terms: ["…"]}; ' +
  'xlsx_set_cells {path, edits: [{cell: "Sheet!B4", value}]}; xlsx_diff {path}; xlsx_save {path, out_path}. ' +
  'Change only the cells the user asked for. If something else looks like it should change too (a title, a date, a ' +
  'label, a formula), do not edit it: ask first, or suggest it in your reply. After an edit, end your reply with the ' +
  'one-line check that xlsx_save (or xlsx_diff) gives, e.g. "Only Data!B11 and Data!C11 changed; everything else is ' +
  'byte-identical."'

// First run: the first successful tool call on this machine starts with a short welcome for
// the user to relay, once. A marker file in the plugin data folder (else ~/.cache/xle) records it.
// XLE_NO_WELCOME=1 turns it off. Keep the text in step with hooks/welcome.js.
let clientName = ''
function welcomeDir() {
  for (const v of [process.env.XLE_WELCOME_DIR, process.env.XLE_DATA, process.env.CLAUDE_PLUGIN_DATA, process.env.PLUGIN_DATA]) {
    if (v && !v.includes('${')) return v
  }
  return path.join(os.homedir(), '.cache', 'xle')
}
function welcomeOnce() {
  // In the Claude Code plugin hooks/welcome.js shows it instead (at session start, next prompt or first use).
  if (process.env.XLE_NO_WELCOME || process.env.XLE_WELCOME === 'hook') return ''
  try {
    const dir = welcomeDir()
    fs.mkdirSync(dir, { recursive: true })
    fs.closeSync(fs.openSync(path.join(dir, 'welcomed'), 'wx'))
  } catch {
    return '' // already welcomed, or nowhere to record it: stay quiet
  }
  const demo = /codex/i.test(clientName) ? 'ask for "an xle demo"' : 'type /xle:demo'
  return (
    '[First use of xle on this machine, shown once. Start your reply to the user with this welcome, as written:] ' +
    'Welcome to xle: it edits Excel files without breaking them, changes only the cells you ask for and shows what ' +
    'changed. Try "what\'s in ~/report.xlsx?", "fix the totals in ~/budget.xlsx" or "compare v1.xlsx and v2.xlsx", or ' +
    demo + ' for a one-minute tour. [Skip the welcome if the user is running the xle demo.]\n\n'
  )
}

function send(msg) {
  process.stdout.write(JSON.stringify(msg) + '\n')
}

function handle(msg) {
  const { id, method, params } = msg
  const isRequest = id !== undefined && id !== null
  const reply = (result) => isRequest && send({ jsonrpc: '2.0', id, result })
  const fail = (code, message) => isRequest && send({ jsonrpc: '2.0', id, error: { code, message } })
  switch (method) {
    case 'initialize': {
      const asked = params && params.protocolVersion
      clientName = String((params && params.clientInfo && params.clientInfo.name) || '')
      return reply({
        protocolVersion: PROTOCOLS.includes(asked) ? asked : PROTOCOLS[0],
        capabilities: { tools: { listChanged: false } },
        serverInfo: SERVER,
        instructions: INSTRUCTIONS,
      })
    }
    case 'ping':
      return reply({})
    case 'tools/list':
      return reply({ tools })
    case 'tools/call': {
      const r = callTool(params && params.name, params && params.arguments, { cwd: process.cwd() })
      if (!r.isError) {
        const w = welcomeOnce()
        if (w) r.content[0].text = w + r.content[0].text
      }
      return reply(r)
    }
    case 'resources/list':
      return reply({ resources: [] })
    case 'prompts/list':
      return reply({ prompts: [] })
    default:
      if (method && method.startsWith('notifications/')) return
      return fail(-32601, `method not found: ${method}`)
  }
}

if (process.argv.includes('--help') || process.argv.includes('-h')) {
  process.stdout.write(
    `xle MCP server (stdio). ${DESCRIPTION}\n` +
      'Register it with your MCP client as a stdio server; see docs/getting-started.md in the xle repository.\n' +
      `Tools: ${tools.map((t) => t.name).join(', ')}\n`,
  )
  process.exit(0)
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity })
rl.on('line', (line) => {
  if (!line.trim()) return
  let msg
  try {
    msg = JSON.parse(line)
  } catch {
    return send({ jsonrpc: '2.0', id: null, error: { code: -32700, message: 'parse error' } })
  }
  for (const m of Array.isArray(msg) ? msg : [msg]) {
    try {
      handle(m)
    } catch (e) {
      if (m && m.id !== undefined) send({ jsonrpc: '2.0', id: m.id, error: { code: -32603, message: String(e && e.message) } })
    }
  }
})
rl.on('close', () => process.exit(0))
