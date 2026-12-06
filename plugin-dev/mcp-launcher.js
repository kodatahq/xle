#!/usr/bin/env node
'use strict'
// MCP entry point for the xle plugin (Claude Code and Codex).
//
// Starts the stdio MCP server from bindings/mcp right away. If the native engine has not
// been built yet for these sources, it starts `plugin-dev/build-engine.js` in the background
// and every tool call returns a clear "building, retry in a minute" message until the
// engine is ready; then the same server session picks it up, no restart needed.
//
// Environment:
//   XLE_NODE  path to a ready @xlehq/node binding (skips the build)
//   XLE_DATA  where to build and keep the engine (default: the plugin data dir)
//   XLE_CWD   directory that relative workbook paths resolve against

const fs = require('node:fs')
const path = require('node:path')
const { spawn } = require('node:child_process')
const { ROOT, paths, isBuilt, buildRunning } = require('./engine.js')

const cwd = process.env.XLE_CWD
if (cwd && !cwd.includes('${') && fs.existsSync(cwd)) process.chdir(cwd)

const tools = require(path.join(ROOT, 'bindings', 'mcp', 'tools.js'))

if (process.env.XLE_NODE) {
  tools.setEngineLoader(() => require(path.resolve(process.env.XLE_NODE)))
} else {
  const p = paths()
  const startBuild = () => {
    fs.mkdirSync(p.data, { recursive: true })
    const child = spawn(process.execPath, [path.join(__dirname, 'build-engine.js'), '--background'], {
      detached: true, // a build survives the session that started it
      stdio: 'ignore',
      windowsHide: true,
    })
    child.unref()
  }
  if (!isBuilt(p) && !buildRunning(p)) startBuild()
  const started = Date.now()
  tools.setEngineLoader(() => {
    if (isBuilt(p)) return require(p.engineDir)
    let failed = null
    try {
      failed = fs.readFileSync(path.join(p.data, 'build.failed'), 'utf8')
    } catch {}
    if (failed && !buildRunning(p)) {
      throw new Error(
        `xle could not build its native engine: ${failed}. Log: ${p.log}. ` +
          'Fix the cause (usually: install Rust from https://rustup.rs), then run ' +
          `\`node "${path.join(__dirname, 'build-engine.js')}"\` or start a new session.`,
      )
    }
    if (!buildRunning(p)) startBuild()
    const s = Math.round((Date.now() - started) / 1000)
    throw new Error(
      `xle is compiling its native engine on first use (about 2 minutes, ${s}s so far; log: ${p.log}). ` +
        'This happens once per engine version. Wait about 30 seconds and call the tool again.',
    )
  })
}

require(path.join(ROOT, 'bindings', 'mcp', 'server.js'))
