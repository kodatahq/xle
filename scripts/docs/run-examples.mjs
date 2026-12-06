#!/usr/bin/env node
// Runs every shell example in the guides, so the docs never show a command that fails.
//
//   node scripts/docs/run-examples.mjs [--xle path/to/xle] [docs/some-guide.md ...]
//
// Rules for the Markdown files (default: docs/getting-started.md, docs/use-cases/*.md,
// docs/reference/cli.md, docs/troubleshooting.md):
//   - each ```sh block runs with bash (set -euo pipefail) in a fresh folder per file that
//     holds a copy of docs/samples/; blocks of one file run in order and share that folder,
//     so later blocks see the files earlier blocks wrote;
//   - <!-- norun --> on the line before a block skips it (installs, placeholders);
//   - <!-- expect: TEXT --> lines right after a block require TEXT in its output
//     (stdout + stderr); <!-- fails --> before a block expects a non-zero exit.
// `xle` on the PATH is --xle, $XLE_BIN, or target/release/xle.
import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..')
const args = process.argv.slice(2)
let xle = process.env.XLE_BIN || path.join(ROOT, 'target', 'release', process.platform === 'win32' ? 'xle.exe' : 'xle')
const files = []
for (let i = 0; i < args.length; i++) {
  if (args[i] === '--xle') xle = path.resolve(args[++i])
  else files.push(path.resolve(args[i]))
}
if (!fs.existsSync(xle)) {
  console.error(`run-examples: no xle binary at ${xle}; build it with \`cargo build --release -p xle-agent\` or pass --xle`)
  process.exit(2)
}
if (files.length === 0) {
  const docs = path.join(ROOT, 'docs')
  files.push(path.join(docs, 'getting-started.md'), path.join(docs, 'troubleshooting.md'), path.join(docs, 'reference', 'cli.md'))
  for (const f of fs.readdirSync(path.join(docs, 'use-cases')).sort()) {
    if (f.endsWith('.md')) files.push(path.join(docs, 'use-cases', f))
  }
}

// A bin folder whose `xle` is the binary under test.
const bin = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-docs-bin-'))
fs.symlinkSync(xle, path.join(bin, path.basename(xle)))
const env = { ...process.env, PATH: `${bin}${path.delimiter}${process.env.PATH}`, NO_COLOR: '1' }

/** Code blocks of a Markdown file with their directives. */
function blocks(md) {
  const lines = md.split('\n')
  const out = []
  for (let i = 0; i < lines.length; i++) {
    const m = /^```(\S*)\s*$/.exec(lines[i])
    if (!m) continue
    const lang = m[1]
    const start = i + 1
    let j = start
    while (j < lines.length && !/^```\s*$/.test(lines[j])) j++
    const code = lines.slice(start, j).join('\n')
    const before = lines[i - 1] || ''
    const expect = []
    let k = j + 1
    while (k < lines.length && /^<!-- expect: .* -->$/.test(lines[k])) {
      expect.push(lines[k].replace(/^<!-- expect: /, '').replace(/ -->$/, ''))
      k++
    }
    out.push({ lang, code, line: start, norun: before.includes('<!-- norun -->'), fails: before.includes('<!-- fails -->'), expect })
    i = j
  }
  return out
}

let failures = 0
let ran = 0
for (const file of files) {
  const rel = path.relative(ROOT, file)
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'xle-docs-'))
  for (const f of fs.readdirSync(path.join(ROOT, 'docs', 'samples'))) {
    if (!f.endsWith('.py')) fs.copyFileSync(path.join(ROOT, 'docs', 'samples', f), path.join(work, f))
  }
  for (const b of blocks(fs.readFileSync(file, 'utf8'))) {
    if (b.lang !== 'sh' || b.norun) continue
    ran++
    const r = spawnSync('bash', ['-c', `set -euo pipefail\n${b.code}`], { cwd: work, env, encoding: 'utf8', timeout: 120_000 })
    const output = (r.stdout || '') + (r.stderr || '')
    const problems = []
    if (b.fails ? r.status === 0 : r.status !== 0) problems.push(b.fails ? 'expected a non-zero exit, got 0' : `exit code ${r.status}`)
    for (const e of b.expect) if (!output.includes(e)) problems.push(`output does not contain ${JSON.stringify(e)}`)
    if (problems.length) {
      failures++
      console.log(`FAIL ${rel}:${b.line}: ${problems.join('; ')}`)
      console.log(b.code.replace(/^/gm, '  $ '))
      console.log(output.trimEnd().replace(/^/gm, '  | '))
    } else if (process.env.VERBOSE) {
      console.log(`ok   ${rel}:${b.line}`)
    }
  }
  if (!failures) fs.rmSync(work, { recursive: true, force: true })
}
fs.rmSync(bin, { recursive: true, force: true })
console.log(`${ran - failures} of ${ran} doc examples passed (${files.length} files)`)
process.exit(failures ? 1 : 0)
