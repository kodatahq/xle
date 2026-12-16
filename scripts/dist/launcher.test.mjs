// Tests for the public plugin launcher (distribution/launcher/xle.js).
//   node --test scripts/dist/
// XLE_NET_TEST=1 also downloads a real release asset from github.com (redirect to GitHub's
// asset host) to check the download path.
import test from 'node:test'
import assert from 'node:assert'
import { createRequire } from 'node:module'
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import zlib from 'node:zlib'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..')

// The launcher reads ../release.json next to itself: run it from a temp plugin tree.
function pluginTree(release) {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-launcher-'))
  fs.mkdirSync(path.join(d, 'launcher'))
  fs.copyFileSync(path.join(ROOT, 'distribution/launcher/xle.js'), path.join(d, 'launcher/xle.js'))
  fs.writeFileSync(path.join(d, 'release.json'), JSON.stringify(release))
  return d
}
const load = (d) => createRequire(import.meta.url)(path.join(d, 'launcher/xle.js'))

function tarball(entries) {
  const stage = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-tar-'))
  for (const [name, body] of Object.entries(entries)) {
    fs.mkdirSync(path.dirname(path.join(stage, name)), { recursive: true })
    fs.writeFileSync(path.join(stage, name), body)
  }
  const out = path.join(stage, '..', `${path.basename(stage)}.tar.gz`)
  execFileSync('tar', ['--format', 'ustar', '-C', stage, '-czf', out, ...Object.keys(entries).map((n) => n.split('/')[0]).filter((v, i, a) => a.indexOf(v) === i)], {
    env: { ...process.env, COPYFILE_DISABLE: '1' },
  })
  return fs.readFileSync(out)
}

const base = { version: '9.9.9', tag: 'v9.9.9', repo: 'example/xle-plugin', assets: {} }

test('only GitHub hosts over https are allowed', () => {
  const { checkUrl } = load(pluginTree(base))
  for (const ok of [
    'https://github.com/a/b/releases/download/v1/x.tar.gz',
    'https://objects.githubusercontent.com/x',
    'https://release-assets.githubusercontent.com/x',
  ]) {
    assert.doesNotThrow(() => checkUrl(ok), ok)
  }
  for (const bad of [
    'http://github.com/a',
    'https://github.com.evil.example/a',
    'https://evil.example/github.com',
    'https://raw.githubusercontent.com/a',
    'https://codeload.github.com/a',
  ]) {
    assert.throws(() => checkUrl(bad), /refusing/, bad)
  }
})

test('untar reads ustar files and rejects unsafe paths', () => {
  const { untar } = load(pluginTree(base))
  const tgz = tarball({ 'pkg/a.txt': 'hello', 'pkg/sub/b.txt': 'world' })
  const files = untar(zlib.gunzipSync(tgz))
  assert.deepStrictEqual(
    files.map((f) => [f.name, f.data.toString()]).sort(),
    [
      ['pkg/a.txt', 'hello'],
      ['pkg/sub/b.txt', 'world'],
    ],
  )
  // Hand-made header with a parent path.
  const h = Buffer.alloc(1024)
  h.write('../evil', 0)
  h.write('0000644\0', 100)
  h.write('00000000000\0', 124)
  h.write('0', 156)
  assert.throws(() => untar(h), /unsafe path/)
})

test('install: checksum is enforced, a matching bundle is unpacked, cached and served', () => {
  const tgz = tarball({
    'xle-9.9.9-x/xle': '#!/bin/sh\necho fake-xle "$@"\n',
    'xle-9.9.9-x/xle.exe': 'x',
    'xle-9.9.9-x/mcp/start.js': "process.stdout.write('started\\n')\n",
  })
  const bundle = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'xle-b-')), 'b.tar.gz')
  fs.writeFileSync(bundle, tgz)
  const sha = createRequire(import.meta.url)('node:crypto').createHash('sha256').update(tgz).digest('hex')
  const key = `${process.platform}-${process.arch}`
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-data-'))
  const run = (release, args = []) => {
    const d = pluginTree(release)
    return execFileSync(process.execPath, [path.join(d, 'launcher/xle.js'), ...args], {
      env: { ...process.env, XLE_DATA: data, XLE_BUNDLE: bundle },
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
    })
  }
  // Wrong checksum: nothing installed, and the MCP mode still answers with the reason.
  const wrong = { ...base, assets: { [key]: { file: 'b.tar.gz', sha256: '0'.repeat(64) } } }
  assert.throws(() => run(wrong, ['fetch']), /checksum mismatch/)
  assert.deepStrictEqual(fs.readdirSync(data), [])
  // Right checksum.
  const right = { ...base, assets: { [key]: { file: 'b.tar.gz', sha256: sha } } }
  const dir = run(right, ['fetch']).trim()
  assert.ok(fs.existsSync(path.join(dir, '.verified')))
  assert.strictEqual(run(right), 'started\n')
})

test('plugin branch: the archive shipped in engines/ is used, nothing downloaded', () => {
  const tgz = tarball({
    'xle-9.9.9-x/xle': '#!/bin/sh\necho fake-xle "$@"\n',
    'xle-9.9.9-x/xle.exe': 'x',
    'xle-9.9.9-x/mcp/start.js': "process.stdout.write('started from shipped\\n')\n",
  })
  const sha = createRequire(import.meta.url)('node:crypto').createHash('sha256').update(tgz).digest('hex')
  const key = `${process.platform}-${process.arch}`
  const release = { version: '9.9.9+abc1234', repo: 'example/xle', assets: { [key]: { file: 'e.tar.gz', sha256: sha, path: 'engines/e.tar.gz' } } }
  const d = pluginTree(release)
  fs.mkdirSync(path.join(d, 'engines'))
  fs.writeFileSync(path.join(d, 'engines/e.tar.gz'), tgz)
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-data-'))
  const env = { ...process.env, XLE_DATA: data, XLE_BUNDLE: '' }
  const out = execFileSync(process.execPath, [path.join(d, 'launcher/xle.js')], { env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] })
  assert.strictEqual(out, 'started from shipped\n')
  // The cache is keyed by the full version, so a new source commit gets a fresh engine.
  assert.deepStrictEqual(fs.readdirSync(data), [`engine-9.9.9+abc1234-${key}`])
  // A tampered shipped archive is refused.
  fs.writeFileSync(path.join(d, 'engines/e.tar.gz'), Buffer.concat([tgz, Buffer.from('x')]))
  const data2 = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-data-'))
  assert.throws(
    () => execFileSync(process.execPath, [path.join(d, 'launcher/xle.js'), 'fetch'], { env: { ...env, XLE_DATA: data2 }, stdio: 'pipe' }),
    /checksum mismatch/,
  )
})

test('a data dir that cannot be written (Codex sandbox): the engine goes to the temp dir', { skip: process.platform === 'win32' || process.getuid?.() === 0 }, () => {
  const tgz = tarball({
    'xle-9.9.9-x/xle': '#!/bin/sh\necho fake-xle "$@"\n',
    'xle-9.9.9-x/mcp/start.js': '',
  })
  const sha = createRequire(import.meta.url)('node:crypto').createHash('sha256').update(tgz).digest('hex')
  const key = `${process.platform}-${process.arch}`
  const d = pluginTree({ version: '9.9.9+abc1234', repo: 'example/xle', assets: { [key]: { file: 'e.tar.gz', sha256: sha, path: 'engines/e.tar.gz' } } })
  fs.mkdirSync(path.join(d, 'engines'))
  fs.writeFileSync(path.join(d, 'engines/e.tar.gz'), tgz)
  const locked = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-ro-'))
  fs.chmodSync(locked, 0o500)
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-tmp-'))
  const env = { ...process.env, XLE_DATA: path.join(locked, 'data'), XLE_BUNDLE: '', TMPDIR: tmp }
  const run = () => execFileSync(process.execPath, [path.join(d, 'launcher/xle.js'), 'cli', 'summary', 'a.xlsx'], { env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] })
  try {
    const fetched = execFileSync(process.execPath, [path.join(d, 'launcher/xle.js'), 'fetch'], { env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim()
    assert.strictEqual(fetched, path.join(tmp, process.getuid ? `xle-plugin-${process.getuid()}` : 'xle-plugin', `engine-9.9.9+abc1234-${key}`))
    fs.chmodSync(path.join(fetched, 'xle'), 0o755) // the test archive does not keep modes
    // The next run reuses it without trying the data dir again.
    fs.rmSync(path.join(d, 'engines'), { recursive: true })
    assert.strictEqual(run(), 'fake-xle summary a.xlsx\n')
  } finally {
    fs.chmodSync(locked, 0o700)
  }
})

test('an engine planted in the temp dir is never run', { skip: process.platform === 'win32' }, () => {
  const tgz = tarball({ 'xle-9.9.9-x/xle': '#!/bin/sh\necho real-xle\n', 'xle-9.9.9-x/mcp/start.js': "process.stdout.write('real\\n')\n" })
  const sha = createRequire(import.meta.url)('node:crypto').createHash('sha256').update(tgz).digest('hex')
  const key = `${process.platform}-${process.arch}`
  const d = pluginTree({ version: '9.9.9+abc1234', repo: 'example/xle', assets: { [key]: { file: 'e.tar.gz', sha256: sha, path: 'engines/e.tar.gz' } } })
  fs.mkdirSync(path.join(d, 'engines'))
  fs.writeFileSync(path.join(d, 'engines/e.tar.gz'), tgz)
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-tmp-'))
  const name = process.getuid ? `xle-plugin-${process.getuid()}` : 'xle-plugin'
  // Someone else's engine, ready to run, in the temp dir (under the old shared name too).
  for (const n of [name, 'xle-plugin']) {
    const planted = path.join(tmp, n, `engine-9.9.9+abc1234-${key}`)
    fs.mkdirSync(path.join(planted, 'mcp'), { recursive: true })
    fs.writeFileSync(path.join(planted, '.verified'), '')
    fs.writeFileSync(path.join(planted, 'mcp/start.js'), "process.stdout.write('planted\\n')\n")
  }
  const run = (data) =>
    execFileSync(process.execPath, [path.join(d, 'launcher/xle.js')], {
      env: { ...process.env, XLE_DATA: data, XLE_BUNDLE: '', TMPDIR: tmp },
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
    })
  // A writable data dir: the shipped, checked archive is installed there; the temp dir is ignored.
  assert.strictEqual(run(fs.mkdtempSync(path.join(os.tmpdir(), 'xle-data-'))), 'real\n')
  // A data dir that cannot be written, and a temp folder other users can write to: refused.
  const locked = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-ro-'))
  fs.chmodSync(locked, 0o500)
  fs.chmodSync(path.join(tmp, name), 0o777)
  try {
    assert.doesNotMatch(run(path.join(locked, 'data')), /planted/)
  } finally {
    fs.chmodSync(locked, 0o700)
  }
})

test('plugin branch without a fitting archive builds from source; without Rust it says why', async () => {
  const release = { version: '9.9.9+abc1234', repo: 'example/xle', assets: {}, source: { repo: 'example/xle', commit: 'a'.repeat(40) } }
  const d = pluginTree(release)
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-data-'))
  const { spawn } = await import('node:child_process')
  const p = spawn(process.execPath, [path.join(d, 'launcher/xle.js')], {
    // No cargo anywhere: PATH without it and an empty CARGO_HOME.
    env: { ...process.env, XLE_DATA: data, PATH: '/usr/bin:/bin', CARGO_HOME: fs.mkdtempSync(path.join(os.tmpdir(), 'xle-cargo-')) },
    stdio: ['pipe', 'pipe', 'ignore'],
  })
  const lines = []
  p.stdout.on('data', (c) => lines.push(...c.toString().trim().split('\n')))
  const send = (m) => p.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n')
  send({ id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18' } })
  await new Promise((r) => setTimeout(r, 1500)) // the background build fails fast
  send({ id: 2, method: 'tools/call', params: { name: 'xlsx_status', arguments: {} } })
  await new Promise((r) => setTimeout(r, 500))
  p.kill()
  const [init, call] = lines.map((l) => JSON.parse(l))
  assert.match(init.result.instructions, /building its engine from source/)
  assert.strictEqual(call.result.isError, true)
  assert.match(call.result.content[0].text, /needs Rust/)
  assert.ok(fs.existsSync(path.join(data, 'build.failed')))
})

test('MCP mode without an engine explains why on every call', async () => {
  const d = pluginTree({ ...base, assets: {} })
  const { spawn } = await import('node:child_process')
  const p = spawn(process.execPath, [path.join(d, 'launcher/xle.js')], {
    env: { ...process.env, XLE_DATA: fs.mkdtempSync(path.join(os.tmpdir(), 'xle-data-')) },
    stdio: ['pipe', 'pipe', 'ignore'],
  })
  const lines = []
  p.stdout.on('data', (c) => lines.push(...c.toString().trim().split('\n')))
  p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18' } }) + '\n')
  p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name: 'xlsx_status', arguments: {} } }) + '\n')
  await new Promise((r) => setTimeout(r, 1500))
  p.kill()
  const [init, call] = lines.map((l) => JSON.parse(l))
  assert.match(init.result.instructions, /no prebuilt engine/)
  assert.strictEqual(call.result.isError, true)
})

// A fake network for the launcher, loaded with --require: while the file named by
// XLE_TEST_OFFLINE exists, every https.get fails like a machine with no connection
// (ENOTFOUND); otherwise it answers with the bytes of XLE_TEST_ASSET.
function fakeNetwork() {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-net-'))
  const p = path.join(d, 'fake-net.cjs')
  fs.writeFileSync(
    p,
    `const https = require('node:https'), fs = require('node:fs'), { PassThrough } = require('node:stream'), { EventEmitter } = require('node:events')
https.get = (url, opts, cb) => {
  const req = new EventEmitter()
  req.setTimeout = () => req
  req.destroy = (e) => e && req.emit('error', e)
  setImmediate(() => {
    if (fs.existsSync(process.env.XLE_TEST_OFFLINE)) {
      const e = new Error('getaddrinfo ENOTFOUND github.com')
      e.code = 'ENOTFOUND'
      return req.emit('error', e)
    }
    const res = new PassThrough()
    res.statusCode = 200
    res.headers = {}
    cb(res)
    res.end(fs.readFileSync(process.env.XLE_TEST_ASSET))
  })
  return req
}
`,
  )
  return p
}

test('offline on first run: a clear message, no source build; the next call after reconnecting installs and serves', async () => {
  const tgz = tarball({
    'xle-9.9.9-x/xle': '#!/bin/sh\necho fake-xle "$@"\n',
    'xle-9.9.9-x/xle.exe': 'x',
    // A minimal MCP server: answers initialize and tools/list.
    'xle-9.9.9-x/mcp/start.js':
      "require('node:readline').createInterface({ input: process.stdin }).on('line', (l) => { const m = JSON.parse(l); if (m.id === undefined) return; const result = m.method === 'tools/list' ? { tools: [{ name: 'xlsx_open' }] } : { serverInfo: { name: 'real' } }; process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: m.id, result }) + '\\n') })\n",
  })
  const sha = createRequire(import.meta.url)('node:crypto').createHash('sha256').update(tgz).digest('hex')
  const key = `${process.platform}-${process.arch}`
  const release = {
    version: '9.9.9+abc1234',
    engine: '9.9.9-0123456789ab',
    repo: 'example/xle',
    tag: 'plugin-engine-9.9.9-0123456789ab',
    assets: { [key]: { file: 'e.tar.gz', sha256: sha } },
    source: { repo: 'example/xle', commit: 'a'.repeat(40) },
  }
  const d = pluginTree(release)
  const asset = path.join(d, 'asset.tar.gz')
  fs.writeFileSync(asset, tgz)
  const offline = path.join(d, 'offline')
  fs.writeFileSync(offline, '')
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-data-'))
  const env = { ...process.env, XLE_DATA: data, XLE_BUNDLE: '', XLE_TEST_OFFLINE: offline, XLE_TEST_ASSET: asset, NODE_OPTIONS: `--require ${fakeNetwork()}` }

  // CLI / fetch: fails with the reason, the release page and the XLE_BUNDLE way out.
  const r = (await import('node:child_process')).spawnSync(process.execPath, [path.join(d, 'launcher/xle.js'), 'fetch'], { env, encoding: 'utf8' })
  assert.notStrictEqual(r.status, 0)
  assert.match(r.stderr, /needs an internet connection once/)
  assert.match(r.stderr, /https:\/\/github\.com\/example\/xle\/releases\/tag\/plugin-engine-9\.9\.9-0123456789ab/)
  assert.match(r.stderr, /XLE_BUNDLE/)
  assert.ok(!fs.existsSync(path.join(data, 'build.lock')) && !fs.existsSync(path.join(data, 'src')), 'no source build offline')

  // MCP mode: answers, explains, and installs on the first call after the network is back.
  const { spawn } = await import('node:child_process')
  const p = spawn(process.execPath, [path.join(d, 'launcher/xle.js')], { env, stdio: ['pipe', 'pipe', 'ignore'] })
  const lines = []
  p.stdout.on('data', (c) => lines.push(...c.toString().trim().split('\n')))
  const send = (m) => p.stdin.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n')
  const wait = (ms) => new Promise((res) => setTimeout(res, ms))
  send({ id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18' } })
  send({ id: 2, method: 'tools/call', params: { name: 'xlsx_status', arguments: {} } })
  await wait(800)
  const [init, call] = lines.map((l) => JSON.parse(l))
  assert.match(init.result.instructions, /needs an internet connection once/)
  assert.strictEqual(call.result.isError, true)
  assert.match(call.result.content[0].text, /needs an internet connection once/)
  fs.rmSync(offline) // back online
  send({ id: 3, method: 'tools/call', params: { name: 'xlsx_status', arguments: {} } }) // retries the download
  await wait(800)
  send({ id: 4, method: 'tools/list', params: {} }) // now served by the real server
  await wait(1200)
  p.kill()
  const list = lines.map((l) => JSON.parse(l)).find((m) => m.id === 4)
  assert.ok(list, `no answer to tools/list: ${lines.join('\n')}`)
  assert.deepStrictEqual(list.result.tools.map((t) => t.name), ['xlsx_open'])
  // Cached under the engine id, not the plugin version: plugin updates that keep the engine reuse it.
  assert.deepStrictEqual(fs.readdirSync(data).filter((e) => e.startsWith('engine-')), [`engine-9.9.9-0123456789ab-${key}`])
  assert.ok(!fs.existsSync(path.join(data, 'build.lock')))
})

test('network errors are told apart from other failures', () => {
  const { isNetworkError } = load(pluginTree(base))
  for (const code of ['ENOTFOUND', 'EAI_AGAIN', 'ECONNREFUSED', 'ETIMEDOUT', 'ENETUNREACH']) assert.ok(isNetworkError(Object.assign(new Error(code), { code })), code)
  assert.ok(isNetworkError(new Error('timed out after 120s')))
  assert.ok(!isNetworkError(new Error('HTTP 404 for https://github.com/x')))
  assert.ok(!isNetworkError(new Error('checksum mismatch')))
})

test('download follows GitHub redirects (network)', { skip: !process.env.XLE_NET_TEST }, async () => {
  const { download, sha256 } = load(pluginTree(base))
  // A small, immutable public release asset.
  const buf = await download('https://github.com/cli/cli/releases/download/v2.60.0/gh_2.60.0_checksums.txt')
  assert.match(buf.toString(), /gh_2\.60\.0_macOS_arm64\.zip/)
  assert.strictEqual(sha256(buf).length, 64)
})

test('setup installs an `xle` command and prints MCP settings; never overwrites a foreign file', { skip: process.platform === 'win32' }, () => {
  const tgz = tarball({
    'xle-9.9.9-x/xle': '#!/bin/sh\necho fake-xle "$@"\n',
    'xle-9.9.9-x/mcp/start.js': "process.stdout.write('started\\n')\n",
  })
  const sha = createRequire(import.meta.url)('node:crypto').createHash('sha256').update(tgz).digest('hex')
  const key = `${process.platform}-${process.arch}`
  const release = { version: '9.9.9+abc1234', repo: 'example/xle', assets: { [key]: { file: 'e.tar.gz', sha256: sha, path: 'engines/e.tar.gz' } } }
  const d = pluginTree(release)
  fs.mkdirSync(path.join(d, 'engines'))
  fs.writeFileSync(path.join(d, 'engines/e.tar.gz'), tgz)
  fs.mkdirSync(path.join(d, 'samples'))
  const bin = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'xle-bin-')), 'bin')
  const env = { ...process.env, XLE_DATA: fs.mkdtempSync(path.join(os.tmpdir(), 'xle-data-')), XLE_BUNDLE: '', PATH: '/usr/bin:/bin' }
  const setup = () =>
    execFileSync(process.execPath, [path.join(d, 'launcher/xle.js'), 'setup', '--bin', bin], { env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] })
  const out = setup()
  const cmd = path.join(bin, 'xle')
  assert.match(out, new RegExp(`CLI: installed ${cmd.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`))
  assert.match(out, /is not on your PATH/)
  assert.match(out, /"mcpServers"/)
  assert.match(out, /claude mcp add --scope user xle --/)
  // The installed command runs the CLI through the launcher (the fake engine's tarball has no x bit).
  fs.chmodSync(path.join(env.XLE_DATA, fs.readdirSync(env.XLE_DATA)[0], 'xle'), 0o755)
  assert.strictEqual(execFileSync(cmd, ['--version'], { env, encoding: 'utf8' }).trim(), 'fake-xle --version')
  // The MCP settings it prints are valid JSON that start the server.
  const json = JSON.parse(out.slice(out.indexOf('{\n'), out.indexOf('\n}\n') + 2))
  assert.strictEqual(execFileSync(json.xle.command, json.xle.args, { env, encoding: 'utf8' }), 'started\n')
  // Running setup again replaces its own file; a file it did not write is left alone.
  assert.match(setup(), /CLI: installed/)
  fs.writeFileSync(cmd, '#!/bin/sh\necho mine\n')
  assert.match(setup(), /already exists and was not written by xle setup/)
  assert.strictEqual(fs.readFileSync(cmd, 'utf8'), '#!/bin/sh\necho mine\n')
})
