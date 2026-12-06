#!/usr/bin/env node
// Keeps the newcomer docs honest (runs in CI, no build needed):
//   1. the one-sentence description is the same everywhere a newcomer meets xle, and the
//      Quickstart fits on one screen;
//   2. every CLI command has a section in docs/reference/cli.md;
//   3. docs/reference/mcp-tools.md matches the MCP server's tools;
//   4. relative links and #anchors in docs/ and README.md point at something;
//   5. shell examples never put `!` inside double quotes (bash and zsh expand it).
import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..')
const read = (p) => fs.readFileSync(path.join(ROOT, p), 'utf8')
const problems = []

// 1. The sentence.
export const SENTENCE =
  'xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.'
const mustContain = [
  'README.md',
  'docs/README.md',
  'docs/quickstart.md',
  'docs/getting-started.md',
  'docs/what-xle-does.md',
  'docs/reference/cli.md',
  'docs/reference/mcp-tools.md',
  'docs/faq.md',
  'skills/xle/SKILL.md',
  '.claude-plugin/plugin.json',
  '.claude-plugin/marketplace.json',
  'plugin.json',
  'distribution/README.md',
  'distribution/README-branch.md',
  'bindings/mcp/README.md',
  'scripts/dist/sync-plugin.mjs',
]
for (const f of mustContain) {
  // Long lines may be wrapped in Markdown: compare with whitespace collapsed.
  if (!read(f).replace(/\s+/g, ' ').includes(SENTENCE)) problems.push(`${f}: does not contain the one-sentence description`)
}
if (!read('crates/agent/src/cli.rs').includes(`pub const DESCRIPTION: &str = "${SENTENCE}";`)) {
  problems.push('crates/agent/src/cli.rs: DESCRIPTION differs from the one-sentence description')
}
const server = read('bindings/mcp/server.js')
const desc = /const DESCRIPTION =\s*([\s\S]*?)\nconst /.exec(server)
// eslint-disable-next-line no-new-func
if (!desc || Function(`return ${desc[1]}`)() !== SENTENCE) problems.push('bindings/mcp/server.js: DESCRIPTION differs from the one-sentence description')

// 1b. The Quickstart fits on one screen.
const quick = read('docs/quickstart.md').split('\n').length
if (quick > 50) problems.push(`docs/quickstart.md: ${quick} lines; keep it to one screen (50 lines)`)

// 2. Every CLI command documented.
const cli = read('crates/agent/src/cli.rs')
const usage = cli.slice(cli.indexOf('pub const USAGE'), cli.indexOf('";', cli.indexOf('pub const USAGE')))
const body = usage.slice(usage.indexOf('\nUSAGE\n'))
const commands = new Set([...body.matchAll(/^ {2}xle ([a-z-]+)/gm)].map((m) => m[1]))
for (const c of ['delete-rows', 'insert-cols', 'delete-cols']) commands.add(c)
const ref = read('docs/reference/cli.md')
const headed = new Set(
  [...ref.matchAll(/^### (.+)$/gm)].flatMap((m) => [...m[1].matchAll(/xle ([a-z-]+)/g)].map((x) => x[1])),
)
for (const c of commands) if (!headed.has(c)) problems.push(`docs/reference/cli.md: no "### xle ${c}" section`)

// 3. MCP reference up to date.
const gen = spawnSync(process.execPath, [path.join(ROOT, 'scripts/docs/gen-mcp-reference.mjs'), '--check'], { encoding: 'utf8' })
if (gen.status !== 0) problems.push((gen.stderr || gen.stdout).trim())

// 4. Links.
const slug = (h) =>
  h
    .trim()
    .toLowerCase()
    .replace(/[`*_]/g, (c) => (c === '_' ? '_' : ''))
    .replace(/[^\p{L}\p{N} _-]/gu, '')
    .replace(/ /g, '-')
function anchors(file) {
  const md = fs.readFileSync(file, 'utf8').replace(/```[\s\S]*?```/g, '')
  const seen = new Map()
  const out = new Set()
  for (const m of md.matchAll(/^#{1,6} (.+)$/gm)) {
    const s = slug(m[1])
    const n = seen.get(s) || 0
    seen.set(s, n + 1)
    out.add(n ? `${s}-${n}` : s)
  }
  return out
}
const mdFiles = ['README.md']
;(function walk(d) {
  for (const e of fs.readdirSync(path.join(ROOT, d), { withFileTypes: true })) {
    const rel = path.join(d, e.name)
    if (e.isDirectory()) walk(rel)
    else if (e.name.endsWith('.md')) mdFiles.push(rel)
  }
})('docs')
for (const f of mdFiles) {
  const md = read(f).replace(/```[\s\S]*?```/g, '')
  for (const m of md.matchAll(/\]\(([^)\s]+)\)/g)) {
    const link = m[1]
    if (/^[a-z]+:/.test(link)) continue
    const [p, hash] = link.split('#')
    const target = p ? path.join(path.dirname(path.join(ROOT, f)), p) : path.join(ROOT, f)
    if (!fs.existsSync(target)) {
      problems.push(`${f}: broken link ${link}`)
    } else if (hash && target.endsWith('.md') && !anchors(target).has(hash)) {
      problems.push(`${f}: no heading for #${hash} in ${path.relative(ROOT, target)}`)
    }
  }
}

// 5. `!` in double quotes inside shell examples.
for (const f of mdFiles.filter((f) => f.startsWith('docs/'))) {
  for (const m of read(f).matchAll(/```sh\n([\s\S]*?)```/g)) {
    for (const line of m[1].split('\n')) {
      if (/"[^"']*![^"]*"/.test(line) && !line.trim().startsWith('#')) problems.push(`${f}: "!" inside double quotes: ${line.trim()}`)
    }
  }
}

if (problems.length) {
  for (const p of problems) console.error(`check-docs: ${p}`)
  process.exit(1)
}
console.log(`check-docs: ok (${mustContain.length + 2} files share the description, ${commands.size} CLI commands documented, ${mdFiles.length} Markdown files linked correctly)`)
