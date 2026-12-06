#!/usr/bin/env node
'use strict'
// Builds the native engine for the plugin: `cargo build` of the Node addon into the
// plugin data directory. The MCP launcher starts it in the background on first use;
// you can also run it by hand to build ahead of time:
//
//   node plugin-dev/build-engine.js            # prints the build output
//
// Needs a Rust toolchain (https://rustup.rs). About 1.5 minutes on an M-series Mac.

const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { paths, addonFile, findCargo, isBuilt, buildRunning } = require('./engine.js')

const p = paths()
const background = process.argv.includes('--background')

function log(msg) {
  if (background) fs.appendFileSync(p.log, msg + '\n')
  else process.stderr.write(msg + '\n')
}

function lock() {
  fs.mkdirSync(p.data, { recursive: true })
  for (let i = 0; i < 2; i++) {
    try {
      fs.mkdirSync(p.lockDir)
      fs.writeFileSync(path.join(p.lockDir, 'pid'), String(process.pid))
      return true
    } catch (e) {
      if (e.code !== 'EEXIST') throw e
      if (buildRunning(p)) return false
      fs.rmSync(p.lockDir, { recursive: true, force: true }) // stale lock
    }
  }
  return false
}

function main() {
  if (isBuilt(p)) {
    log(`xle: engine already built at ${p.engineDir}`)
    return 0
  }
  if (!lock()) {
    log('xle: another build is already running')
    return 0
  }
  try {
    if (background) fs.writeFileSync(p.log, '')
    const cargo = findCargo()
    if (!cargo) {
      log('xle: cargo not found. Install Rust from https://rustup.rs, then start a new session.')
      fs.writeFileSync(path.join(p.data, 'build.failed'), 'cargo not found')
      return 1
    }
    log(`xle: building the native engine (${p.hash}) with ${cargo}`)
    const out = background ? fs.openSync(p.log, 'a') : 'inherit'
    const r = spawnSync(cargo, ['build', '--release', '--locked', '-p', 'xle-node'], {
      cwd: p.root,
      stdio: ['ignore', out, out],
      env: {
        ...process.env,
        CARGO_TARGET_DIR: p.targetDir,
        // Faster first build; the engine's speed is not the bottleneck for an agent.
        CARGO_PROFILE_RELEASE_LTO: 'false',
        CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '16',
      },
    })
    if (r.status !== 0) {
      log(`xle: cargo build failed (exit ${r.status}${r.error ? ', ' + r.error.message : ''})`)
      fs.writeFileSync(path.join(p.data, 'build.failed'), `cargo build failed, see ${p.log}`)
      return 1
    }
    const tmp = `${p.engineDir}.tmp-${process.pid}`
    fs.rmSync(tmp, { recursive: true, force: true })
    fs.mkdirSync(tmp, { recursive: true })
    fs.copyFileSync(path.join(p.targetDir, 'release', addonFile()), path.join(tmp, 'xle.node'))
    fs.writeFileSync(path.join(tmp, 'native.js'), "'use strict'\nmodule.exports = require('./xle.node')\n")
    fs.copyFileSync(path.join(p.root, 'bindings', 'node', 'index.js'), path.join(tmp, 'index.js'))
    if (isBuilt(p)) fs.rmSync(tmp, { recursive: true, force: true })
    else fs.renameSync(tmp, p.engineDir)
    fs.rmSync(path.join(p.data, 'build.failed'), { force: true })
    // Engines built from older sources are no longer used.
    for (const e of fs.readdirSync(p.data)) {
      if (e.startsWith('engine-') && !e.includes('.tmp-') && path.join(p.data, e) !== p.engineDir) fs.rmSync(path.join(p.data, e), { recursive: true, force: true })
    }
    log(`xle: engine ready at ${p.engineDir}`)
    return 0
  } finally {
    fs.rmSync(p.lockDir, { recursive: true, force: true })
  }
}

process.exitCode = main()
