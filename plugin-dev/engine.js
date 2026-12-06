'use strict'
// Where the plugin keeps its locally built native engine, and how it builds it.
//
// The plugin ships Rust sources, not binaries (the plugin-dev setup builds from this checkout; nothing is
// published to npm). On first use, `cargo build` compiles the Node addon into the
// plugin's data directory, keyed by a hash of the sources, so a plugin update that
// changes the engine triggers one rebuild and an update that does not reuses it.

const crypto = require('node:crypto')
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')

const ROOT = path.resolve(__dirname, '..')

// Claude Code sets CLAUDE_PLUGIN_DATA; Codex sets PLUGIN_DATA. Both persist across plugin
// updates. The manifests also pass it as XLE_DATA. Fallback for a manual run.
function dataDir() {
  const d =
    process.env.XLE_DATA ||
    process.env.CLAUDE_PLUGIN_DATA ||
    process.env.PLUGIN_DATA ||
    path.join(os.homedir(), '.cache', 'xle-plugin')
  // An unexpanded placeholder means the host did not set it.
  return d.includes('${') ? path.join(os.homedir(), '.cache', 'xle-plugin') : d
}

// Everything that goes into the addon. Python binding and tests are left out.
const SOURCES = ['Cargo.toml', 'Cargo.lock', 'crates/core', 'crates/agent', 'bindings/node/src', 'bindings/node/Cargo.toml', 'bindings/node/build.rs', 'bindings/node/index.js']

function walk(p, out) {
  const st = fs.statSync(p)
  if (st.isDirectory()) {
    for (const e of fs.readdirSync(p).sort()) {
      if (e === 'target' || e === 'tests' || e.startsWith('.')) continue
      walk(path.join(p, e), out)
    }
  } else if (/\.(rs|toml|lock|js)$/.test(p)) out.push(p)
}

function sourceHash() {
  const h = crypto.createHash('sha256')
  const files = []
  for (const s of SOURCES) walk(path.join(ROOT, s), files)
  for (const f of files) {
    h.update(path.relative(ROOT, f).split(path.sep).join('/'))
    h.update('\0')
    h.update(fs.readFileSync(f))
    h.update('\0')
  }
  return h.digest('hex').slice(0, 16)
}

function paths() {
  const data = dataDir()
  const hash = sourceHash()
  return {
    root: ROOT,
    data,
    hash,
    engineDir: path.join(data, `engine-${hash}`),
    targetDir: path.join(data, 'target'),
    lockDir: path.join(data, 'build.lock'),
    log: path.join(data, 'build.log'),
  }
}

function addonFile() {
  if (process.platform === 'darwin') return 'libxle_node.dylib'
  if (process.platform === 'win32') return 'xle_node.dll'
  return 'libxle_node.so'
}

function findCargo() {
  const exe = process.platform === 'win32' ? 'cargo.exe' : 'cargo'
  const dirs = (process.env.PATH || '').split(path.delimiter).filter(Boolean)
  dirs.push(path.join(process.env.CARGO_HOME || path.join(os.homedir(), '.cargo'), 'bin'))
  for (const d of dirs) {
    const p = path.join(d, exe)
    try {
      fs.accessSync(p, fs.constants.X_OK)
      return p
    } catch {}
  }
  return null
}

function isBuilt(p) {
  return fs.existsSync(path.join(p.engineDir, 'index.js'))
}

// A build is running if the lock directory exists and its owner process is alive.
function buildRunning(p) {
  let pid
  try {
    pid = Number(fs.readFileSync(path.join(p.lockDir, 'pid'), 'utf8'))
  } catch {
    // The lock is taken just before its pid is written: treat a fresh lock as live.
    try {
      return Date.now() - fs.statSync(p.lockDir).mtimeMs < 30000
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

module.exports = { ROOT, paths, addonFile, findCargo, isBuilt, buildRunning }
