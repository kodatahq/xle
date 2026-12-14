#!/usr/bin/env node
// Build the MCP Bundle (.mcpb) that Smithery lists for local stdio servers
// (`smithery mcp publish xle.mcpb -n kodatahq/xle`). Packs only; never publishes.
//
//   node scripts/release/build-mcpb.mjs --tarballs DIR --out FILE [--allow-missing]
//
// DIR holds the npm tarballs from stage-npm.mjs (the release workflow's `npm-tarballs`
// artifact). The bundle carries the `xle` launcher, @xlehq/mcp, @xlehq/node and the native
// engine for every platform in PLATFORMS, so it runs with no network and no npm.
// musl Linux is left out to stay under Smithery's 25 MiB bundle limit; those users run
// `npx -y xle mcp`.
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..')
const MCPB_CLI = '@anthropic-ai/mcpb@2.1.2'
const MAX_BYTES = 25 * 1024 * 1024
const PLATFORMS = ['darwin-arm64', 'darwin-x64', 'linux-x64-gnu', 'linux-arm64-gnu', 'win32-x64-msvc']

const args = process.argv.slice(2)
const opt = (name) => {
  const i = args.indexOf(name)
  return i >= 0 ? args[i + 1] : undefined
}
const die = (msg) => {
  console.error(`build-mcpb: ${msg}`)
  process.exit(1)
}
const tarballs = path.resolve(opt('--tarballs') ?? die('--tarballs DIR is required'))
const out = path.resolve(opt('--out') ?? die('--out FILE is required'))
const allowMissing = args.includes('--allow-missing')
const isWin = process.platform === 'win32'
const run = (cmd, argv, cwd) => execFileSync(cmd, argv, { cwd, stdio: ['ignore', 'pipe', 'inherit'], shell: isWin, encoding: 'utf8' })

const version = JSON.parse(fs.readFileSync(path.join(ROOT, 'bindings', 'xle-npm', 'package.json'), 'utf8')).version
const tgz = (name) => {
  const p = path.join(tarballs, `${name}-${version}.tgz`)
  return fs.existsSync(p) ? p : null
}
const main = ['xle', 'xlehq-mcp', 'xlehq-node'].map((n) => tgz(n) ?? die(`missing ${n}-${version}.tgz in ${tarballs}`))
const engines = []
for (const p of PLATFORMS) {
  const t = tgz(`xlehq-node-${p}`)
  if (t) engines.push(t)
  else if (!allowMissing) die(`missing xlehq-node-${p}-${version}.tgz in ${tarballs}`)
  else console.error(`build-mcpb: no engine for ${p}, left out`)
}

const stage = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-mcpb-'))
const server = path.join(stage, 'server')
fs.mkdirSync(server)
fs.writeFileSync(path.join(server, 'package.json'), JSON.stringify({ name: 'xle-mcpb', version, private: true }, null, 2) + '\n')
// --force: install every platform's engine, not only this machine's (npm skips the others).
run('npm', ['install', '--no-audit', '--no-fund', '--no-package-lock', '--omit=dev', '--force', ...main, ...engines], server)
fs.rmSync(path.join(server, 'package.json'))
fs.writeFileSync(
  path.join(server, 'index.js'),
  "#!/usr/bin/env node\n'use strict'\n// MCP server (stdio): the same as `npx xle mcp`.\nprocess.argv.splice(2, 0, 'mcp')\nrequire('xle/xle.js')\n",
)

const tmpl = JSON.parse(fs.readFileSync(path.join(ROOT, 'distribution', 'mcpb', 'manifest.json'), 'utf8'))
tmpl.version = version
fs.writeFileSync(path.join(stage, 'manifest.json'), JSON.stringify(tmpl, null, 2) + '\n')
fs.copyFileSync(path.join(ROOT, 'LICENSE'), path.join(stage, 'LICENSE'))
if (tmpl.icon) fs.copyFileSync(path.join(ROOT, 'distribution', 'mcpb', tmpl.icon), path.join(stage, tmpl.icon))
fs.writeFileSync(path.join(stage, '.mcpbignore'), '')

run('npx', ['-y', MCPB_CLI, 'validate', path.join(stage, 'manifest.json')], stage)
fs.mkdirSync(path.dirname(out), { recursive: true })
run('npx', ['-y', MCPB_CLI, 'pack', stage, out], stage)
fs.rmSync(stage, { recursive: true, force: true })
const size = fs.statSync(out).size
console.log(`${out} (${(size / 1048576).toFixed(1)} MiB)`)
// A warning, not a failure: the bundle is for Smithery only and must not hold up an npm/PyPI release.
if (size > MAX_BYTES) console.log(`::warning::${path.basename(out)} is over Smithery's 25 MiB bundle limit; drop a platform from PLATFORMS in build-mcpb.mjs`)
