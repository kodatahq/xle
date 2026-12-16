#!/usr/bin/env node
'use strict'
// xle plugin launcher (Claude Code and Codex). No dependencies; Node >= 18.
//
//   node launcher/xle.js            start the xle MCP server (stdio)
//   node launcher/xle.js cli ARGS   run the `xle` command-line tool
//   node launcher/xle.js fetch      install the engine now and print where it is
//   node launcher/xle.js build      build the engine from source now (plugin branch only)
//   node launcher/xle.js setup [--bin DIR]
//                                   use this folder outside Claude Code and Codex: install the
//                                   engine, put an `xle` command in DIR (default ~/.local/bin)
//                                   and print the MCP server settings for any MCP client
//
// On first run it downloads the prebuilt engine archive for this platform from the GitHub
// release named in release.json (`repo`, `tag`), only from github.com and GitHub's own
// release-asset hosts, checks its SHA-256 against the value pinned in release.json (which
// ships with the plugin, so a replaced release asset is refused), unpacks it into the
// plugin data directory and starts it. Later runs start from that cache, offline.
// (release.json `assets.<platform>.path` instead names an archive shipped in the plugin;
// the plugin branch no longer ships any, to stay small for the plugin directories.)
//
// Offline on first run: the MCP server still answers, says the engine needs one download
// and from where, and tries again on the next tool call.
//
// The plugin branch also names its source commit (release.json `source`). If there is no
// archive for this platform, or it cannot be installed (not for lack of network), the
// launcher fetches that commit with git and builds the engine with cargo. The MCP server
// answers while it builds and switches to the real engine when it is ready.
//
// Environment:
//   XLE_DATA        cache directory (default: the plugin data dir, else ~/.cache/xle-plugin)
//   XLE_BUNDLE      path to an archive you downloaded yourself (offline or behind a proxy);
//                   it is checked against the same pinned SHA-256
//   XLE_CWD         directory that relative workbook paths resolve against
//   XLE_SOURCE_URL  git URL to fetch the source from for a build (default: github.com
//                   over HTTPS, then SSH)

const crypto = require('node:crypto')
const fs = require('node:fs')
const https = require('node:https')
const os = require('node:os')
const path = require('node:path')
const zlib = require('node:zlib')
const { spawnSync } = require('node:child_process')

const PLUGIN_ROOT = path.join(__dirname, '..')
const RELEASE = require(path.join(PLUGIN_ROOT, 'release.json'))

// github.com answers the download URL with a redirect to one of GitHub's asset hosts.
const ALLOWED_HOSTS = new Set(['github.com', 'objects.githubusercontent.com', 'release-assets.githubusercontent.com'])
const MAX_BYTES = 200 * 1024 * 1024
const TIMEOUT_MS = 120_000

const unset = (v) => !v || v.includes('${')

let dataFallback = null // set when the data dir cannot be written (see ensureEngine)

function dataDir() {
  if (dataFallback) return dataFallback
  for (const v of [process.env.XLE_DATA, process.env.CLAUDE_PLUGIN_DATA, process.env.PLUGIN_DATA]) {
    if (!unset(v)) return v
  }
  if (process.platform === 'win32' && process.env.LOCALAPPDATA) return path.join(process.env.LOCALAPPDATA, 'xle-plugin')
  return path.join(os.homedir(), '.cache', 'xle-plugin')
}

function platformKey() {
  return `${process.platform}-${process.arch}`
}

function assetFor(key) {
  const a = RELEASE.assets[key]
  if (!a) {
    throw new Error(
      `xle has no prebuilt engine for ${key}. Available: ${Object.keys(RELEASE.assets).join(', ')}.`,
    )
  }
  return a
}

function assetUrl(file) {
  return `https://github.com/${RELEASE.repo}/releases/download/${RELEASE.tag}/${file}`
}

function checkUrl(u) {
  const url = new URL(u)
  if (url.protocol !== 'https:' || !ALLOWED_HOSTS.has(url.hostname)) {
    throw new Error(`refusing to download from ${url.protocol}//${url.hostname} (allowed: ${[...ALLOWED_HOSTS].join(', ')})`)
  }
  return url
}

// GET with redirects; every hop must stay on an allowed host.
function download(u, hops = 0) {
  return new Promise((resolve, reject) => {
    let url
    try {
      url = checkUrl(u)
    } catch (e) {
      return reject(e)
    }
    const req = https.get(url, { headers: { 'user-agent': 'xle-plugin-launcher', accept: 'application/octet-stream' } }, (res) => {
      const { statusCode: code, headers } = res
      if (code >= 300 && code < 400 && headers.location) {
        res.resume()
        if (hops >= 5) return reject(new Error('too many redirects'))
        return resolve(download(new URL(headers.location, url).toString(), hops + 1))
      }
      if (code !== 200) {
        res.resume()
        return reject(new Error(`HTTP ${code} for ${url.origin}${url.pathname}`))
      }
      const chunks = []
      let n = 0
      res.on('data', (c) => {
        n += c.length
        if (n > MAX_BYTES) req.destroy(new Error('download too large'))
        else chunks.push(c)
      })
      res.on('end', () => resolve(Buffer.concat(chunks)))
      res.on('error', reject)
    })
    req.setTimeout(TIMEOUT_MS, () => req.destroy(new Error(`timed out after ${TIMEOUT_MS / 1000}s`)))
    req.on('error', reject)
  })
}

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex')
}

// Minimal ustar reader: regular files and directories only, no links, no absolute or
// parent paths. Returns [{ name, mode, data }].
function untar(buf) {
  const out = []
  let off = 0
  let longName = null
  while (off + 512 <= buf.length) {
    const h = buf.subarray(off, off + 512)
    if (h.every((b) => b === 0)) break
    const str = (a, b) => h.subarray(a, b).toString('utf8').replace(/\0.*$/s, '')
    const size = parseInt(str(124, 136).trim() || '0', 8)
    const type = String.fromCharCode(h[156] || 48)
    const prefix = str(345, 500)
    let name = longName || (prefix ? `${prefix}/${str(0, 100)}` : str(0, 100))
    longName = null
    const mode = parseInt(str(100, 108).trim() || '644', 8)
    const data = buf.subarray(off + 512, off + 512 + size)
    off += 512 + Math.ceil(size / 512) * 512
    if (type === 'x' || type === 'g') continue // pax headers: metadata only
    if (type === 'L') {
      longName = data.toString('utf8').replace(/\0.*$/s, '')
      continue
    }
    name = name.replace(/^\.\//, '')
    if (!name || name.startsWith('/') || /^[A-Za-z]:/.test(name) || name.split('/').includes('..')) {
      throw new Error(`unsafe path in archive: ${name}`)
    }
    if (type === '5') continue
    if (type !== '0') throw new Error(`unsupported entry type ${type} for ${name}`)
    out.push({ name, mode, data })
  }
  return out
}

// The archive holds one top-level directory; strip it.
function unpack(archive, dest) {
  const entries = untar(zlib.gunzipSync(archive))
  for (const e of entries) {
    const rel = e.name.split('/').slice(1).join('/')
    if (!rel) continue
    const p = path.join(dest, ...rel.split('/'))
    fs.mkdirSync(path.dirname(p), { recursive: true })
    fs.writeFileSync(p, e.data, { mode: e.mode & 0o755 })
  }
}

function exeName() {
  return process.platform === 'win32' ? 'xle.exe' : 'xle'
}

// The cache is keyed by the engine build: RELEASE.engine on the plugin branch (version plus
// a hash of the engine's sources), else RELEASE.version. An update that changes the engine
// never reuses an old cache; one that does not keeps working offline.
function installedDir() {
  return path.join(dataDir(), `engine-${RELEASE.engine || RELEASE.version}-${platformKey()}`)
}

// Errors that mean "no network" (or GitHub unreachable), as opposed to a bad archive.
const NET_CODES = new Set(['ENOTFOUND', 'EAI_AGAIN', 'ECONNREFUSED', 'ECONNRESET', 'ETIMEDOUT', 'ENETUNREACH', 'EHOSTUNREACH', 'ENETDOWN', 'EPIPE', 'ECONNABORTED'])
function isNetworkError(e) {
  return Boolean(e && (NET_CODES.has(e.code) || /timed out after/.test(e.message || '')))
}

function releasePage() {
  return `https://github.com/${RELEASE.repo}/releases/tag/${RELEASE.tag}`
}

function offlineError(asset, e) {
  const err = new Error(
    `xle needs an internet connection once, to download its engine for ${platformKey()} (${asset.file}, about 9 MB) ` +
      `from ${releasePage()} (${e.code || e.message}). Connect and try again: after this one download xle works offline. ` +
      `Without a connection on this machine, download ${asset.file} from that page elsewhere and set XLE_BUNDLE to its path.`,
  )
  err.offline = true
  return err
}

function isInstalled(dir) {
  return fs.existsSync(path.join(dir, '.verified')) && fs.existsSync(path.join(dir, 'mcp', 'start.js'))
}

async function readArchive(asset, log) {
  if (!unset(process.env.XLE_BUNDLE)) {
    log(`xle: using ${process.env.XLE_BUNDLE}`)
    return fs.readFileSync(process.env.XLE_BUNDLE)
  }
  if (asset.path) {
    const p = path.join(PLUGIN_ROOT, ...asset.path.split('/'))
    log(`xle: using ${p}`)
    return fs.readFileSync(p)
  }
  const url = assetUrl(asset.file)
  log(`xle: downloading ${url}`)
  try {
    return await download(url)
  } catch (e) {
    throw isNetworkError(e) ? offlineError(asset, e) : e
  }
}

// Moves a finished engine folder into place and drops engines of other versions.
function commit(tmp, dir) {
  try {
    fs.renameSync(tmp, dir)
  } catch (e) {
    fs.rmSync(tmp, { recursive: true, force: true })
    if (!isInstalled(dir)) throw e // another process may have won the race
  }
  for (const e of fs.readdirSync(dataDir())) {
    const p = path.join(dataDir(), e)
    if (e.startsWith('engine-') && p !== dir && !e.includes('.tmp-')) fs.rmSync(p, { recursive: true, force: true })
  }
  // Build leftovers (an interrupted build, or the old build-on-install plugin): ~350 MB.
  if (!buildRunning()) {
    for (const e of ['target', 'src', 'build.failed']) fs.rmSync(path.join(dataDir(), e), { recursive: true, force: true })
  }
}

// Get the prebuilt archive (shipped, XLE_BUNDLE or download), verify, unpack.
async function installPrebuilt(dir, log) {
  const asset = assetFor(platformKey())
  const archive = await readArchive(asset, log)
  const got = sha256(archive)
  if (got !== asset.sha256) {
    throw new Error(`checksum mismatch for ${asset.file}: expected ${asset.sha256}, got ${got}. Nothing was installed.`)
  }
  fs.mkdirSync(dataDir(), { recursive: true })
  const tmp = `${dir}.tmp-${process.pid}`
  fs.rmSync(tmp, { recursive: true, force: true })
  fs.mkdirSync(tmp, { recursive: true })
  unpack(archive, tmp)
  if (!fs.existsSync(path.join(tmp, 'mcp', 'start.js')) || !fs.existsSync(path.join(tmp, exeName()))) {
    fs.rmSync(tmp, { recursive: true, force: true })
    throw new Error(`${asset.file} does not contain the expected files`)
  }
  fs.writeFileSync(path.join(tmp, '.verified'), `${asset.file} ${got}\n`)
  commit(tmp, dir)
  log(`xle: engine ${RELEASE.version} ready at ${dir}`)
  return dir
}

// ---- Fallback: build from source (plugin branch only: release.json has `source`) ----

const buildLock = () => path.join(dataDir(), 'build.lock')
const buildLog = () => path.join(dataDir(), 'build.log')
const buildFailed = () => path.join(dataDir(), 'build.failed')

function canBuild() {
  return Boolean(RELEASE.source && /^[0-9a-f]{40}$/.test(RELEASE.source.commit || ''))
}

function findCargo() {
  const exe = process.platform === 'win32' ? 'cargo.exe' : 'cargo'
  const dirs = (process.env.PATH || '').split(path.delimiter).filter(Boolean)
  dirs.push(path.join(process.env.CARGO_HOME || path.join(os.homedir(), '.cargo'), 'bin'))
  for (const d of dirs) {
    try {
      fs.accessSync(path.join(d, exe), fs.constants.X_OK)
      return path.join(d, exe)
    } catch {}
  }
  return null
}

// A build is running if the lock exists and its owner process is alive.
function buildRunning() {
  let pid
  try {
    pid = Number(fs.readFileSync(path.join(buildLock(), 'pid'), 'utf8'))
  } catch {
    try {
      return Date.now() - fs.statSync(buildLock()).mtimeMs < 30_000 // lock taken, pid not written yet
    } catch {
      return false
    }
  }
  try {
    process.kill(pid, 0)
    return true
  } catch {
    return false
  }
}

function run(cmd, args, opts, what) {
  const r = spawnSync(cmd, args, { encoding: 'utf8', ...opts })
  if (r.status !== 0) {
    const msg = (r.stderr || '').trim().split('\n').slice(-3).join(' ') || (r.error && r.error.message) || `exit ${r.status}`
    throw new Error(`${what} failed: ${msg}`)
  }
  return r
}

// Shallow fetch of the pinned source commit, with the same git access the plugin install
// used: HTTPS (credential helper) first, then SSH. Never prompts.
function fetchSource(src, log) {
  const { repo, commit: sha } = RELEASE.source
  const urls = unset(process.env.XLE_SOURCE_URL)
    ? [`https://github.com/${repo}.git`, `git@github.com:${repo}.git`]
    : [process.env.XLE_SOURCE_URL]
  const env = { ...process.env, GIT_TERMINAL_PROMPT: '0', GIT_SSH_COMMAND: process.env.GIT_SSH_COMMAND || 'ssh -o BatchMode=yes' }
  fs.rmSync(src, { recursive: true, force: true })
  run('git', ['init', '--quiet', src], { env }, 'git init')
  const errors = []
  for (const url of urls) {
    log(`xle: fetching source ${sha.slice(0, 12)} from ${url}`)
    const r = spawnSync('git', ['-C', src, 'fetch', '--quiet', '--depth', '1', url, sha], { encoding: 'utf8', env })
    if (r.status === 0) {
      run('git', ['-C', src, 'checkout', '--quiet', 'FETCH_HEAD'], { env }, 'git checkout')
      return
    }
    errors.push(`${url}: ${(r.stderr || (r.error && r.error.message) || '').trim().split('\n').pop()}`)
  }
  throw new Error(`could not fetch the xle source (${errors.join('; ')}). Check that git can read github.com/${repo}.`)
}

function addonFile() {
  if (process.platform === 'darwin') return 'libxle_node.dylib'
  if (process.platform === 'win32') return 'xle_node.dll'
  return 'libxle_node.so'
}

// Synchronous: fetch, cargo build, assemble the same layout as a prebuilt archive.
function buildFromSource(dir, log) {
  if (!canBuild()) throw new Error('this plugin has no source to build from')
  const cargo = findCargo()
  if (!cargo) throw new Error('building the engine needs Rust (cargo), which is not installed: see https://rustup.rs')
  fs.mkdirSync(dataDir(), { recursive: true })
  const src = path.join(dataDir(), 'src')
  const target = path.join(dataDir(), 'target')
  fetchSource(src, log)
  log(`xle: building the engine with ${cargo} (a few minutes, once)`)
  run(
    cargo,
    ['build', '--release', '--locked', '-p', 'xle-node', '-p', 'xle-agent'],
    {
      cwd: src,
      stdio: ['ignore', 2, 2], // cargo's output goes to stderr (the build log in the background)
      env: { ...process.env, CARGO_TARGET_DIR: target, CARGO_PROFILE_RELEASE_LTO: 'false', CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '16' },
    },
    'cargo build',
  )
  const rel = path.join(target, 'release')
  const tmp = `${dir}.tmp-${process.pid}`
  fs.rmSync(tmp, { recursive: true, force: true })
  fs.mkdirSync(path.join(tmp, 'engine'), { recursive: true })
  fs.mkdirSync(path.join(tmp, 'mcp'), { recursive: true })
  fs.copyFileSync(path.join(rel, exeName()), path.join(tmp, exeName()))
  fs.chmodSync(path.join(tmp, exeName()), 0o755)
  fs.copyFileSync(path.join(rel, addonFile()), path.join(tmp, 'engine', 'xle.node'))
  fs.writeFileSync(path.join(tmp, 'engine', 'native.js'), "'use strict'\nmodule.exports = require('./xle.node')\n")
  fs.copyFileSync(path.join(src, 'bindings', 'node', 'index.js'), path.join(tmp, 'engine', 'index.js'))
  for (const f of ['server.js', 'tools.js', 'package.json']) {
    fs.copyFileSync(path.join(src, 'bindings', 'mcp', f), path.join(tmp, 'mcp', f))
  }
  fs.copyFileSync(path.join(src, 'scripts', 'dist', 'engine-start.js'), path.join(tmp, 'mcp', 'start.js'))
  fs.writeFileSync(path.join(tmp, '.verified'), `built from source ${RELEASE.source.commit}\n`)
  commit(tmp, dir)
  // The build cache is large (hundreds of MB) and keyed to this commit only.
  fs.rmSync(src, { recursive: true, force: true })
  fs.rmSync(target, { recursive: true, force: true })
  log(`xle: engine built from source, ready at ${dir}`)
  return dir
}

// `xle.js build`: one build at a time, result recorded for the MCP server to report.
function buildLocked(log) {
  const dir = installedDir()
  if (isInstalled(dir)) return dir
  fs.mkdirSync(dataDir(), { recursive: true })
  try {
    fs.mkdirSync(buildLock())
  } catch (e) {
    if (e.code !== 'EEXIST') throw e
    if (buildRunning()) throw new Error(`another build is running (log: ${buildLog()})`)
    fs.rmSync(buildLock(), { recursive: true, force: true })
    fs.mkdirSync(buildLock())
  }
  fs.writeFileSync(path.join(buildLock(), 'pid'), String(process.pid))
  try {
    fs.rmSync(buildFailed(), { force: true })
    return buildFromSource(dir, log)
  } catch (e) {
    fs.writeFileSync(buildFailed(), e.message)
    throw e
  } finally {
    fs.rmSync(buildLock(), { recursive: true, force: true })
  }
}

function startBackgroundBuild() {
  if (buildRunning()) return
  fs.mkdirSync(dataDir(), { recursive: true })
  fs.rmSync(buildFailed(), { force: true })
  const out = fs.openSync(buildLog(), 'w')
  const child = require('node:child_process').spawn(process.execPath, [__filename, 'build'], {
    detached: true, // a build survives the session that started it
    stdio: ['ignore', out, out],
    windowsHide: true,
    env: process.env,
  })
  child.unref()
}

// Installed engine, else the prebuilt archive; with `build`, fall back to a source build.
// A sandboxed shell (Codex runs commands with writes limited to the workspace and the temp
// dir) cannot create ~/.cache/xle-plugin: the CLI then keeps its engine in the temp dir.
// The temp dir can be shared by every user of the machine (/tmp on Linux): the folder name
// carries the uid, and it is used only when this user owns it and nobody else can write to
// it, so another user cannot plant an engine there for us to run.
const tmpDataDir = () =>
  path.join(os.tmpdir(), typeof process.getuid === 'function' ? `xle-plugin-${process.getuid()}` : 'xle-plugin')
const unwritable = (e) => ['EPERM', 'EACCES', 'EROFS'].includes(e && e.code)

function trustedTmpDataDir() {
  const dir = tmpDataDir()
  try {
    fs.mkdirSync(dir, { recursive: true, mode: 0o700 })
  } catch {}
  if (typeof process.getuid !== 'function') return true // Windows: %TEMP% is per user
  try {
    const st = fs.lstatSync(dir)
    return st.isDirectory() && st.uid === process.getuid() && (st.mode & 0o022) === 0
  } catch {
    return false
  }
}

// True when the normal data dir can be created and written.
function dataDirWritable() {
  try {
    fs.mkdirSync(dataDir(), { recursive: true })
    fs.accessSync(dataDir(), fs.constants.W_OK)
    return true
  } catch (e) {
    if (unwritable(e)) return false
    throw e
  }
}

async function ensureEngine(log = () => {}, { build = false } = {}) {
  const dir = installedDir()
  if (isInstalled(dir)) return dir
  if (!dataFallback && dataDir() !== tmpDataDir()) {
    const tmpDir = path.join(tmpDataDir(), path.basename(dir))
    // Only when the data dir cannot be written (a sandboxed shell), never in its place.
    if (isInstalled(tmpDir) && !dataDirWritable() && trustedTmpDataDir()) {
      dataFallback = tmpDataDir()
      return tmpDir
    }
  }
  try {
    return await installPrebuilt(dir, log)
  } catch (e) {
    if (unwritable(e) && !dataFallback && dataDir() !== tmpDataDir()) {
      if (!trustedTmpDataDir()) throw new Error(`cannot write ${dataDir()} (${e.code}), and ${tmpDataDir()} is not a private folder of this user`)
      log(`xle: cannot write ${dataDir()} (${e.code}); using ${tmpDataDir()}`)
      dataFallback = tmpDataDir()
      return ensureEngine(log, { build })
    }
    if (!build || !canBuild() || e.offline) throw e // a source build needs the network too
    log(`xle: ${e.message}`)
    log('xle: building the engine from source instead')
    return buildLocked(log)
  }
}

// If the engine cannot be installed, still answer MCP so the agent sees why. With a
// background build running, each call reports its progress; once the engine is ready,
// the next message starts the real server, which takes over the session.
function serveFallback(reason, building, retry = false) {
  const readline = require('node:readline')
  const send = (m) => process.stdout.write(JSON.stringify(m) + '\n')
  const started = Date.now()
  let initParams = null
  let real = null // the real server's stdin once it is running
  let pending = [] // client lines received while the real server initialises

  // Offline on first run: each tool call tries the download again in the background; once the
  // engine is installed, the next message switches to the real server.
  let retrying = null
  const tryAgain = () => {
    if (!retry || retrying) return
    retrying = ensureEngine()
      .catch((e) => {
        reason = e.message
      })
      .finally(() => {
        retrying = null
      })
  }

  const status = () => {
    if (retry) return `xle is not available yet: ${reason}`
    if (!building) return `xle is not available: ${reason}`
    let failed = null
    try {
      failed = fs.readFileSync(buildFailed(), 'utf8')
    } catch {}
    if (failed && !buildRunning()) {
      return `xle is not available: ${reason}. Building it from source also failed: ${failed} (log: ${buildLog()}).`
    }
    const s = Math.round((Date.now() - started) / 1000)
    return (
      `${reason.replace(/\.?$/, '.')} So xle is building its engine from source ` +
      `(a few minutes, once; ${s}s so far; log: ${buildLog()}). Call the tool again in about 30 seconds.`
    )
  }

  const switchToReal = (dir) => {
    const child = require('node:child_process').spawn(process.execPath, [path.join(dir, 'mcp', 'start.js')], {
      stdio: ['pipe', 'pipe', 'inherit'],
    })
    child.on('exit', (code) => process.exit(code === null ? 1 : code))
    readline.createInterface({ input: child.stdout }).on('line', (l) => {
      if (real) return process.stdout.write(l + '\n')
      // Our own initialize: once answered, replay the client's queued lines.
      let m
      try {
        m = JSON.parse(l)
      } catch {
        return
      }
      if (m.id !== 'xle-swap') return
      child.stdin.write(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) + '\n')
      real = child.stdin
      send({ jsonrpc: '2.0', method: 'notifications/tools/list_changed' })
      for (const p of pending) real.write(p + '\n')
      pending = []
    })
    child.stdin.write(
      JSON.stringify({
        jsonrpc: '2.0',
        id: 'xle-swap',
        method: 'initialize',
        params: initParams || { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'xle-launcher', version: '0' } },
      }) + '\n',
    )
  }

  let swapping = false
  const input = readline.createInterface({ input: process.stdin })
  input.on('close', () => {
    if (real) real.end()
  })
  input.on('line', (l) => {
    if (real) return real.write(l + '\n')
    if (!swapping && (building || retry) && initParams && isInstalled(installedDir())) {
      swapping = true
      switchToReal(installedDir())
    }
    if (swapping) {
      let m = null
      try {
        m = JSON.parse(l)
      } catch {}
      // The placeholder tool is gone once the real server runs: answer it here.
      if (m && m.method === 'tools/call' && m.params && m.params.name === 'xlsx_status') {
        send({ jsonrpc: '2.0', id: m.id, result: { content: [{ type: 'text', text: 'The xle engine is ready; the xlsx_* tools are available now.' }] } })
      } else {
        pending.push(l)
      }
      return
    }
    let m
    try {
      m = JSON.parse(l)
    } catch {
      return
    }
    if (m.id === undefined || m.id === null) return
    const reply = (result) => send({ jsonrpc: '2.0', id: m.id, result })
    if (m.method === 'initialize') {
      initParams = m.params || null
      reply({
        protocolVersion: (m.params && m.params.protocolVersion) || '2025-06-18',
        capabilities: { tools: { listChanged: true } },
        serverInfo: { name: 'xle', version: RELEASE.version },
        instructions: status(),
      })
    } else if (m.method === 'tools/list') {
      reply({
        tools: [
          {
            name: 'xlsx_status',
            description: 'Explains why the xle engine is not available yet on this machine, or reports build progress.',
            inputSchema: { type: 'object', properties: {} },
          },
        ],
      })
    } else if (m.method === 'tools/call') {
      reply({ content: [{ type: 'text', text: status() }], isError: true })
      tryAgain()
    } else if (m.method === 'ping') {
      reply({})
    } else {
      send({ jsonrpc: '2.0', id: m.id, error: { code: -32601, message: `unknown method ${m.method}` } })
    }
  })
}

// `xle.js setup`: everything a person needs to use a clone of this folder outside a plugin
// host. Writes one small file (the `xle` command) and prints the rest; never edits shell
// profiles or client configs.
async function setup(args, log) {
  const say = (s = '') => process.stdout.write(s + '\n')
  const i = args.indexOf('--bin')
  const binDir = i >= 0 && args[i + 1] ? path.resolve(args[i + 1]) : path.join(os.homedir(), '.local', 'bin')
  const dir = await ensureEngine(log, { build: true })
  const launcher = path.join(PLUGIN_ROOT, 'launcher', 'xle.js')
  const node = process.execPath
  say(`xle ${RELEASE.version}: engine ready in ${dir}`)
  say()
  const MARK = 'written by `xle.js setup`'
  const win = process.platform === 'win32'
  let cmdPath = path.join(binDir, win ? 'xle.cmd' : 'xle')
  const body = win
    ? `@echo off\r\nrem xle command-line tool, ${MARK}; remove this file to uninstall.\r\n"${node}" "${launcher}" cli %*\r\n`
    : `#!/bin/sh\n# xle command-line tool, ${MARK}; remove this file to uninstall.\nexec "${node}" "${launcher}" cli "$@"\n`
  let existing = null
  try {
    existing = fs.readFileSync(cmdPath, 'utf8')
  } catch {}
  if (existing !== null && !existing.includes(MARK)) {
    say(`CLI: ${cmdPath} already exists and was not written by xle setup; left as is.`)
    say(`     Run the CLI as: "${node}" "${launcher}" cli …, or pass --bin DIR to install it elsewhere.`)
    cmdPath = null
  } else {
    fs.mkdirSync(binDir, { recursive: true })
    fs.writeFileSync(cmdPath, body, { mode: 0o755 })
    fs.chmodSync(cmdPath, 0o755)
    say(`CLI: installed ${cmdPath}`)
    const same = (p) => (win ? path.resolve(p).toLowerCase() === binDir.toLowerCase() : path.resolve(p) === binDir)
    const onPath = (process.env.PATH || '').split(path.delimiter).some((p) => p && same(p))
    if (!onPath) {
      if (win) {
        say(`     ${binDir} is not on your PATH. Add it (Settings > System > About > Advanced system settings >`)
        say('     Environment Variables > Path), then open a new terminal.')
      } else {
        say(`     ${binDir} is not on your PATH. Add this line to ~/.zshrc or ~/.bashrc, then open a new terminal:`)
        say(`       export PATH="${binDir}:$PATH"`)
      }
    }
  }
  const samples = path.join(PLUGIN_ROOT, 'samples')
  if (fs.existsSync(samples)) {
    say(`     Try it: xle summary ${path.join(samples, 'monthly-report.xlsx')}`)
  } else {
    say('     Try it: xle --help')
  }
  say()
  say('MCP server (for Claude Desktop, Cursor, VS Code, Windsurf or any MCP client): add this to the')
  say('client\'s MCP settings file, inside "mcpServers" (see docs/getting-started.md for where each client keeps it):')
  say(JSON.stringify({ xle: { command: node, args: [launcher] } }, null, 2))
  say()
  say('Or from a terminal:')
  say(`  claude mcp add --scope user xle -- "${node}" "${launcher}"`)
  say(`  codex mcp add xle -- "${node}" "${launcher}"`)
  say()
  say('Pass absolute file paths to the MCP tools. Update later with:')
  say(`  git -C "${PLUGIN_ROOT}" fetch --depth 1 origin plugin && git -C "${PLUGIN_ROOT}" reset --hard FETCH_HEAD`)
  return cmdPath
}

async function main() {
  const [cmd, ...args] = process.argv.slice(2)
  const stderr = (s) => process.stderr.write(s + '\n')
  if (cmd === 'cli') {
    const dir = await ensureEngine(stderr, { build: true })
    const r = spawnSync(path.join(dir, exeName()), args, { stdio: 'inherit' })
    if (r.error) throw r.error
    process.exitCode = r.status === null ? 1 : r.status
    return
  }
  if (cmd === 'fetch') {
    console.log(await ensureEngine(stderr, { build: true }))
    return
  }
  if (cmd === 'build') {
    console.log(buildLocked(stderr))
    return
  }
  if (cmd === 'setup') {
    await setup(args, stderr)
    return
  }
  if (cmd === '--help' || cmd === '-h' || cmd === 'help') {
    process.stdout.write(
      'xle launcher. With no argument it starts the xle MCP server (stdio).\n' +
        '  node launcher/xle.js cli ARGS…   the xle command-line tool\n' +
        '  node launcher/xle.js setup       install the `xle` command and print MCP settings\n' +
        '  node launcher/xle.js fetch       install the engine now and print where it is\n',
    )
    return
  }
  if (cmd) {
    stderr('usage: xle.js [cli ARGS… | setup [--bin DIR] | fetch | build]')
    process.exitCode = 2
    return
  }
  const cwd = process.env.XLE_CWD
  if (!unset(cwd) && fs.existsSync(cwd)) process.chdir(cwd)
  let dir
  try {
    dir = await ensureEngine(stderr)
  } catch (e) {
    stderr(`xle: ${e.message}`)
    if (e.offline) return serveFallback(e.message, false, true)
    if (canBuild()) {
      startBackgroundBuild()
      return serveFallback(e.message, true)
    }
    const a = RELEASE.assets[platformKey()]
    const hint =
      a && !a.path && unset(process.env.XLE_BUNDLE)
        ? ` To install by hand, download ${a.file} from ${releasePage()} and set XLE_BUNDLE to its path.`
        : ''
    return serveFallback(e.message + hint, false)
  }
  require(path.join(dir, 'mcp', 'start.js'))
}

if (require.main === module) {
  main().catch((e) => {
    process.stderr.write(`xle: ${e.message}\n`)
    process.exitCode = 1
  })
}

module.exports = { ALLOWED_HOSTS, checkUrl, download, sha256, untar, unpack, ensureEngine, platformKey, dataDir, installedDir, isNetworkError }
