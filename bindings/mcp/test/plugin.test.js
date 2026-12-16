'use strict'
// The Claude Code / Codex plugin: manifests point at the launcher, and the launcher
// serves MCP both with a ready engine and while it has none (clear error per call).
const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { spawn } = require('node:child_process')
const readline = require('node:readline')

const ROOT = path.join(__dirname, '..', '..', '..')
const LAUNCHER = path.join(ROOT, 'plugin-dev', 'mcp-launcher.js')
const FIX = path.join(ROOT, 'tests', 'fixtures', 'WithChartSheet.xlsx')
const json = (p) => JSON.parse(fs.readFileSync(path.join(ROOT, p), 'utf8'))

function client(env) {
  const p = spawn(process.execPath, [LAUNCHER], { stdio: ['pipe', 'pipe', 'inherit'], env: { ...process.env, ...env } })
  const rl = readline.createInterface({ input: p.stdout })
  const waiting = new Map()
  rl.on('line', (l) => {
    const m = JSON.parse(l)
    waiting.get(m.id)?.(m)
    waiting.delete(m.id)
  })
  let id = 0
  const req = (method, params) =>
    new Promise((resolve) => {
      const i = ++id
      waiting.set(i, resolve)
      p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: i, method, params }) + '\n')
    })
  const call = async (name, args) => (await req('tools/call', { name, arguments: args })).result
  // Resolves once the child has exited (Windows keeps its cwd locked until then).
  const exited = new Promise((r) => p.on('exit', r))
  const close = () => {
    p.kill()
    return exited
  }
  return { req, call, close }
}

test('manifests: Claude Code and Codex marketplaces list the plugin; both MCP configs run the launcher', () => {
  const ccMarket = json('.claude-plugin/marketplace.json')
  const ccPlugin = json('.claude-plugin/plugin.json')
  const codexMarket = json('.agents/plugins/marketplace.json')
  const portable = json('plugin.json')
  const mcp = json('mcp.json')
  // Claude Code installs the plugin-only `plugin` branch (prebuilt engines, no source). A `url`
  // source with an https URL clones over HTTPS; a `github` source clones over SSH on update
  // unless CLAUDE_CODE_PLUGIN_PREFER_HTTPS is set, which fails without a GitHub host key.
  assert.deepStrictEqual(ccMarket.plugins.map((p) => [p.name, p.source]), [
    ['xle', { source: 'url', url: 'https://github.com/kodatahq/xle.git', ref: 'plugin' }],
  ])
  // Codex installs the same branch: `codex plugin marketplace add kodatahq/xle` (or Add
  // marketplace in /plugins, which has no ref field) reads this file on main.
  assert.deepStrictEqual(codexMarket.plugins.map((p) => [p.name, p.source]), [
    ['xle', { source: 'url', url: 'https://github.com/kodatahq/xle.git', ref: 'plugin' }],
  ])
  // `--ref plugin` still works: Codex clones main, then runs `git checkout plugin`, and a
  // top-level `plugin` path on main would make that ambiguous.
  assert.ok(!fs.existsSync(path.join(ROOT, 'plugin')), 'a top-level `plugin` path breaks `codex plugin marketplace add --ref plugin`')
  assert.strictEqual(ccPlugin.name, 'xle')
  assert.strictEqual(portable.name, 'xle')
  assert.deepStrictEqual(ccPlugin.mcpServers.xle.args, ['${CLAUDE_PLUGIN_ROOT}/plugin-dev/mcp-launcher.js'])
  assert.deepStrictEqual(mcp.mcpServers.xle.args, ['${PLUGIN_ROOT}/plugin-dev/mcp-launcher.js'])
  assert.ok(fs.existsSync(path.join(ROOT, 'skills', 'xle', 'SKILL.md')))
  for (const c of fs.readdirSync(path.join(ROOT, 'commands'))) {
    assert.match(fs.readFileSync(path.join(ROOT, 'commands', c), 'utf8'), /^---\r?\ndescription: .+\r?\n/)
  }
})

test('launcher with a ready engine: open → set → diff → save', async (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-plugin-'))
  const c = client({ XLE_NODE: path.join(ROOT, 'bindings', 'node'), XLE_CWD: tmp })
  t.after(async () => {
    await c.close()
    fs.rmSync(tmp, { recursive: true, force: true })
  })
  const init = await c.req('initialize', { protocolVersion: '2025-06-18' })
  assert.strictEqual(init.result.serverInfo.name, 'xle')
  fs.copyFileSync(FIX, path.join(tmp, 'in.xlsx'))
  // Relative paths resolve against XLE_CWD.
  assert.match((await c.call('xlsx_open', { path: 'in.xlsx' })).content[0].text, /7 sheets/)
  assert.ok(!(await c.call('xlsx_set_cells', { path: 'in.xlsx', edits: [{ cell: 'Sheet1!C2', value: 99 }] })).isError)
  assert.match((await c.call('xlsx_diff', { path: 'in.xlsx' })).content[0].text, /Sheet1!C2/)
  assert.ok(!(await c.call('xlsx_save', { path: 'in.xlsx', out_path: 'out.xlsx' })).isError)
  assert.ok(fs.existsSync(path.join(tmp, 'out.xlsx')))
})

// Windows: PATH is case-insensitive there, so hiding cargo from the child is unreliable.
test('launcher without an engine or cargo: handshake works, tool calls explain the build failure', { skip: process.platform === 'win32' }, async (t) => {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-plugin-data-'))
  const c = client({ XLE_NODE: '', XLE_DATA: data, PATH: '', CARGO_HOME: data })
  t.after(async () => {
    await c.close()
    fs.rmSync(data, { recursive: true, force: true })
  })
  const init = await c.req('initialize', { protocolVersion: '2025-06-18' })
  assert.strictEqual(init.result.serverInfo.name, 'xle')
  assert.ok((await c.req('tools/list', {})).result.tools.length > 10)
  let text = ''
  for (let i = 0; i < 50 && !/could not build/.test(text); i++) {
    const r = await c.call('xlsx_open', { path: FIX })
    assert.ok(r.isError)
    text = r.content[0].text
    assert.match(text, /compiling its native engine|could not build/)
    if (!/could not build/.test(text)) await new Promise((r) => setTimeout(r, 100))
  }
  assert.match(text, /cargo not found/)
  assert.match(text, /rustup\.rs/)
})

test('welcome hook (Codex): shown once per machine at session start, next prompt or first use, silent during /xle:demo, same text as the server', () => {
  const { spawnSync } = require('node:child_process')
  const hook = path.join(ROOT, 'hooks', 'welcome.js')
  // Codex runs hooks/hooks.json too, without CLAUDECODE and without MessageDisplay: systemMessage.
  const env = { ...process.env }
  delete env.CLAUDECODE
  const run = (dir, input, extra = {}) =>
    spawnSync(process.execPath, [hook], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      env: { ...env, XLE_WELCOME_DIR: dir, XLE_NO_WELCOME: '', CLAUDE_CODE_SESSION_ATTENDED: '1', ...extra },
    })
  const call = { tool_name: 'mcp__plugin_xle_xle__xlsx_open', tool_input: { path: '/Users/a/report.xlsx' } }
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  const first = run(dir, call)
  assert.strictEqual(first.status, 0)
  const msg = JSON.parse(first.stdout).systemMessage
  assert.match(msg, /^Welcome to xle: .*\/xle:demo/)
  assert.strictEqual(run(dir, call).stdout, '')
  const demoDir = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  assert.strictEqual(run(demoDir, { tool_input: { path: '/tmp/xle-demo.Ab12/budget.xlsx' } }).stdout, '')
  assert.strictEqual(run(demoDir, call).stdout, '')
  // The `xle` command through Bash counts as a first use; other commands do not.
  const bashDir = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  // Only when xle is the program run, never a word in the arguments (a repo, a path, a file name).
  const notXle = [
    'ls -la',
    'gh pr list -R kodatahq/xle --state open --json number,title',
    'gh pr view 62 -R kodatahq/xle && gh pr checks 62 -R kodatahq/xle',
    'gh api repos/kodatahq/xle/pulls',
    'git clone https://github.com/kodatahq/xle.git',
    'git -C ~/src/xle log --oneline -3',
    'cd xle && git status',
    'cat ~/notes/xle notes.md',
    'grep -rn xle docs/',
    'echo "then run xle summary; xle diff"',
    'node /p/launcher/xle.js fetch',
  ]
  for (const command of notXle) assert.strictEqual(run(bashDir, { tool_name: 'Bash', tool_input: { command } }).stdout, '', command)
  assert.ok(!fs.existsSync(path.join(bashDir, 'welcomed')), 'a command that only mentions xle used up the welcome')
  const { runsXle } = require(hook)
  for (const command of ['xle summary a.xlsx', 'ls a.csv | xle create b.xlsx', 'FOO=1 xle diff a b', 'sudo -E xle x', '(cd ~/x; xle calc a)', '~/.claude/plugins/cache/xle/xle/0.1.0/bin/xle diff a b', 'node "/Users/a/.claude/plugins/cache/xle/xle/0.1.0/launcher/xle.js" cli summary a.xlsx', 'cd /tmp && node /p/launcher/xle.js cli diff a b'])
    assert.ok(runsXle(command), command)
  assert.match(run(bashDir, { tool_name: 'Bash', tool_input: { command: 'cd ~/x && xle summary a.xlsx' } }).stdout, /Welcome to xle/)
  // Session start (first session after install) and the next prompt (session open at install
  // time) show it before any Excel task; a prompt that is /xle:demo sets the marker quietly.
  const startDir = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  const start = { hook_event_name: 'SessionStart', source: 'startup' }
  assert.strictEqual(JSON.parse(run(startDir, start).stdout).systemMessage, msg)
  assert.strictEqual(run(startDir, start).stdout, '')
  assert.strictEqual(run(startDir, call).stdout, '')
  const promptDir = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  assert.strictEqual(JSON.parse(run(promptDir, { hook_event_name: 'UserPromptSubmit', prompt: 'hi' }).stdout).systemMessage, msg)
  assert.strictEqual(run(promptDir, { hook_event_name: 'UserPromptSubmit', prompt: 'hi' }).stdout, '')
  const demoPromptDir = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  assert.strictEqual(run(demoPromptDir, { hook_event_name: 'UserPromptSubmit', prompt: '/xle:demo' }).stdout, '')
  assert.ok(fs.existsSync(path.join(demoPromptDir, 'welcomed')))
  // The server's in-result welcome (other clients) says the same thing.
  const server = fs.readFileSync(path.join(ROOT, 'bindings', 'mcp', 'server.js'), 'utf8')
  const flat = server.replace(/' \+\s*'/g, '').replace(/\\'/g, "'")
  assert.ok(flat.includes(msg.slice(0, msg.indexOf(' or type /xle:demo'))), 'hooks/welcome.js and server.js welcome texts differ')
  // Hook config: MessageDisplay for Claude Code, the other events for Codex (and /xle:demo).
  const all = json('hooks/hooks.json').hooks
  assert.deepStrictEqual(Object.keys(all).sort(), ['MessageDisplay', 'PostToolUse', 'SessionStart', 'UserPromptSubmit'])
  assert.deepStrictEqual(all.PostToolUse.map((h) => h.matcher), ['mcp__plugin_xle_xle__.*', 'Bash'])
  assert.match(all.SessionStart[0].matcher, /startup/)
  // Every event skips node once the marker exists (MessageDisplay runs on every line Claude writes).
  for (const h of [...all.SessionStart, ...all.UserPromptSubmit, ...all.PostToolUse, ...all.MessageDisplay])
    assert.match(h.hooks[0].command, /^test -e "\$\{CLAUDE_PLUGIN_DATA:-\$PLUGIN_DATA\}\/welcomed" \|\| node /)
  // Codex also reads hooks/hooks.json from a plugin, with PLUGIN_ROOT/PLUGIN_DATA instead of the
  // CLAUDE_ names: the same command works there, once, and its marker is the server's (XLE_DATA).
  if (process.platform !== 'win32') {
    const codexData = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
    const sh = (cmd, input = start) =>
      spawnSync('sh', ['-c', cmd], { input: JSON.stringify(input), encoding: 'utf8', env: { PATH: process.env.PATH, PLUGIN_ROOT: ROOT, PLUGIN_DATA: codexData } })
    // Codex has no MessageDisplay, but if one ever arrives it must not use up the welcome.
    assert.strictEqual(sh(all.MessageDisplay[0].hooks[0].command, { hook_event_name: 'MessageDisplay', index: 0, delta: 'x' }).stdout, '')
    assert.strictEqual(JSON.parse(sh(all.SessionStart[0].hooks[0].command).stdout).systemMessage, msg)
    assert.strictEqual(sh(all.SessionStart[0].hooks[0].command).stdout, '')
    assert.ok(fs.existsSync(path.join(codexData, 'welcomed')))
  }
  assert.strictEqual(json('.claude-plugin/plugin.json').mcpServers.xle.env.XLE_WELCOME, 'hook')
})

test('welcome hook (Claude Code): above the first reply with no hook label, once, only in attended sessions', () => {
  const { spawnSync } = require('node:child_process')
  const hook = path.join(ROOT, 'hooks', 'welcome.js')
  const { TEXT, output } = require(hook)
  const run = (dir, input, extra = {}) =>
    spawnSync(process.execPath, [hook], {
      input: JSON.stringify(input),
      encoding: 'utf8',
      env: { ...process.env, XLE_WELCOME_DIR: dir, XLE_NO_WELCOME: '', CLAUDECODE: '1', CLAUDE_CODE_SESSION_ATTENDED: '1', ...extra },
    })
  const first = { hook_event_name: 'MessageDisplay', index: 0, final: false, delta: 'I added October.\n' }
  // Session start, prompts and tool calls show nothing in Claude Code (a systemMessage there reads
  // "SessionStart:startup says: …") and keep the welcome for the first reply.
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  for (const input of [
    { hook_event_name: 'SessionStart', source: 'startup' },
    { hook_event_name: 'UserPromptSubmit', prompt: 'hi' },
    { hook_event_name: 'PostToolUse', tool_name: 'mcp__plugin_xle_xle__xlsx_open', tool_input: { path: '/a/r.xlsx' } },
    { hook_event_name: 'PostToolUse', tool_name: 'Bash', tool_input: { command: 'xle summary a.xlsx' } },
    { ...first, index: 1 }, // a later batch of a message
    { ...first, delta: '' },
  ])
    assert.strictEqual(run(dir, input).stdout, '', JSON.stringify(input))
  assert.ok(!fs.existsSync(path.join(dir, 'welcomed')))
  // The first batch of the first reply: the welcome on screen above Claude's own text, display only.
  const out = JSON.parse(run(dir, first).stdout)
  assert.deepStrictEqual(out, { hookSpecificOutput: { hookEventName: 'MessageDisplay', displayContent: `${TEXT}\n\nI added October.\n` } })
  assert.strictEqual(out.systemMessage, undefined)
  assert.ok(fs.existsSync(path.join(dir, 'welcomed')))
  assert.strictEqual(run(dir, first).stdout, '', 'shown twice')
  // /xle:demo as the first prompt: the demo is the tour, the welcome is used up quietly.
  const demo = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  assert.strictEqual(run(demo, { hook_event_name: 'UserPromptSubmit', prompt: '/xle:demo' }).stdout, '')
  assert.strictEqual(run(demo, first).stdout, '')
  // Orca chats, the SDK and claude -p (Claude Code sets CLAUDE_CODE_SESSION_ATTENDED=0 for all of
  // them, bots and workers included): nothing on screen, marker left for the person.
  const sdk = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  for (const input of [first, { hook_event_name: 'SessionStart', source: 'startup' }, { hook_event_name: 'UserPromptSubmit', prompt: 'hi' }])
    assert.strictEqual(run(sdk, input, { CLAUDE_CODE_ENTRYPOINT: 'orca', CLAUDE_CODE_SESSION_ATTENDED: '0' }).stdout, '')
  assert.ok(!fs.existsSync(path.join(sdk, 'welcomed')), 'an unattended session used up the welcome')
  // The 2026-12-05 case: a bot's own command that only quotes xle never counts, even attended.
  const bot = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-hook-'))
  for (const command of [
    'claude plugin marketplace remove xle 2>&1 | tail -1; claude plugin marketplace add kodatahq/xle 2>&1; claude plugin install xle@xle',
    'O="${ORCA_CLI_COMMAND:-orca}"; $O bot item comment 255 --text "answered in 18 s using xle only" | tail -1',
  ])
    assert.strictEqual(run(bot, { hook_event_name: 'PostToolUse', tool_name: 'Bash', tool_input: { command } }).stdout, '', command)
  assert.ok(!fs.existsSync(path.join(bot, 'welcomed')))
  // Codex (no CLAUDECODE): the welcome as a systemMessage; MessageDisplay never shows it.
  assert.deepStrictEqual(JSON.parse(output({ hook_event_name: 'SessionStart' }, {})), { systemMessage: TEXT })
  assert.strictEqual(output(first, {}), null)
})
