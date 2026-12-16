#!/usr/bin/env node
// Assembles a plugin-only tree (no source code) from this repo, in one of two modes:
//
//   node scripts/dist/sync-plugin.mjs --branch --release DIR --out DIR
//       The `plugin` branch of this repo (scripts/dist/publish-branch.sh), what the
//       marketplace installs:
//       the archives are committed in engines/, so nothing is downloaded, and release.json
//       names this repo's HEAD commit so the launcher can build from source as a fallback.
//   node scripts/dist/sync-plugin.mjs --repo OWNER/NAME --release DIR --out DIR
//       A separate plugin-only repo: the launcher downloads the archives from that repo's
//       Releases (scripts/dist/publish.sh; not used at the moment).
//
// --release  a folder made by scripts/dist/build-binaries.sh (archives + SHA256SUMS);
//            their checksums are pinned into release.json, which the launcher checks.
// --out      the folder to (re)write. Files the sync owns are replaced; .git is kept.
// --partial  allow platforms missing from SHA256SUMS (CI test builds of one platform only;
//            never publish such a tree).
//
// What goes public: marketplace manifests for Claude Code and Codex, plugin manifests,
// MCP configs, the skill and slash commands, the welcome hook, the launcher, bin/ wrappers, README,
// LICENSE-binary and a smoke-test workflow. Nothing from crates/ or bindings/.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { execFileSync } from 'node:child_process'

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..')
const SOURCE_REPO = 'kodatahq/xle'

function arg(name) {
  const i = process.argv.indexOf(name)
  return i > 0 ? process.argv[i + 1] : undefined
}
const priv = process.argv.includes('--branch')
const repo = priv ? SOURCE_REPO : arg('--repo')
const releaseDir = arg('--release')
const out = arg('--out')
const partial = process.argv.includes('--partial')
// Plugin branch: the GitHub release of this repo that holds the engine archives (made by
// scripts/dist/publish-branch.sh), and the engine build id the launcher keys its cache by.
const tag = arg('--tag')
const engine = arg('--engine')
if (!repo || !releaseDir || !out || !/^[\w.-]+\/[\w.-]+$/.test(repo) || (priv && (!tag || !engine))) {
  console.error('usage: sync-plugin.mjs (--branch --tag TAG --engine ID | --repo OWNER/NAME) --release DIR --out DIR')
  process.exit(2)
}
if (!priv && repo.toLowerCase() === SOURCE_REPO) {
  console.error(`refusing: ${repo} is the source repo (use --branch for its plugin branch)`)
  process.exit(2)
}

const version = fs.readFileSync(path.join(ROOT, 'Cargo.toml'), 'utf8').match(/^version = "(.+)"/m)[1]
// The plugin branch is versioned per source commit: Claude Code updates an installed plugin
// when its version changes, and the launcher keys its engine cache by it.
const commit = priv ? execFileSync('git', ['-C', ROOT, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim() : null
const pluginVersion = priv ? `${version}+${commit.slice(0, 7)}` : version
const PLATFORMS = ['darwin-arm64', 'darwin-x64', 'linux-x64', 'linux-arm64', 'win32-x64']

// Pinned checksums, from the build's SHA256SUMS.
const sums = new Map(
  fs
    .readFileSync(path.join(releaseDir, 'SHA256SUMS'), 'utf8')
    .trim()
    .split('\n')
    .map((l) => l.trim().split(/\s+\*?/))
    .map(([h, f]) => [f, h]),
)
const assets = {}
for (const p of PLATFORMS) {
  const file = `xle-${version}-${p}.tar.gz`
  const sha256 = sums.get(file)
  if (!sha256) {
    if (partial) continue
    throw new Error(`${file} missing from ${releaseDir}/SHA256SUMS`)
  }
  // Downloaded from the release on first run, never shipped: the plugin stays small.
  assets[p] = { file, sha256 }
}

// User-facing texts, shared with the manifests at the root of this repo.
// SENTENCE is the one-sentence description used everywhere (scripts/docs/check-docs.mjs).
const SENTENCE =
  'xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.'
const description = `${SENTENCE} Try /xle:demo.`
const marketplaceDescription = SENTENCE
const author = { name: 'kodatahq' }
const keywords = ['excel', 'xlsx', 'spreadsheet', 'mcp', 'lossless']
const LICENSE = priv ? 'AGPL-3.0-only' : 'SEE LICENSE IN LICENSE-binary'
const url = `https://github.com/${repo}`

const release = priv
  ? { version: pluginVersion, engine, repo, tag, assets, source: { repo, commit } }
  : { version, tag: `v${version}`, repo, assets }

const files = {
  'release.json': release,

  // Claude Code
  '.claude-plugin/marketplace.json': {
    name: 'xle',
    description: marketplaceDescription,
    owner: author,
    plugins: [
      {
        name: 'xle',
        source: './',
        description,
        version: pluginVersion,
        repository: url,
      },
    ],
  },
  '.claude-plugin/plugin.json': {
    name: 'xle',
    displayName: 'xle',
    version: pluginVersion,
    description,
    author,
    homepage: url,
    repository: url,
    license: LICENSE,
    keywords,
  },
  '.mcp.json': {
    mcpServers: {
      xle: {
        command: 'node',
        args: ['${CLAUDE_PLUGIN_ROOT}/launcher/xle.js'],
        // XLE_WELCOME=hook: hooks/welcome.js shows the first-run welcome, not the server.
        env: { XLE_DATA: '${CLAUDE_PLUGIN_DATA}', XLE_CWD: '${CLAUDE_PROJECT_DIR}', XLE_WELCOME: 'hook' },
      },
    },
  },

  // Codex (portable manifest at the root, MCP config in mcp.json)
  '.agents/plugins/marketplace.json': {
    name: 'xle',
    interface: { displayName: 'xle' },
    plugins: [
      {
        name: 'xle',
        source: { source: 'local', path: './' },
        policy: { installation: 'AVAILABLE', authentication: 'ON_INSTALL' },
        category: 'Productivity',
      },
    ],
  },
  'plugin.json': {
    $schema: 'https://agent-plugins.org/schemas/1.0.0/plugin.schema.json',
    name: 'xle',
    version: pluginVersion,
    description,
    author,
    repository: url,
    license: LICENSE,
    keywords,
    extensions: {
      'com.openai': {
        interface: {
          displayName: 'xle',
          // The OpenAI plugin directory caps the subtitle at 30 characters.
          shortDescription: 'Edit Excel without breaking it',
          longDescription: SENTENCE,
          developerName: 'kodatahq',
          websiteURL: 'https://xle.mrpt.dev/',
          privacyPolicyURL: 'https://github.com/kodatahq/xle/blob/main/docs/privacy.md',
          composerIcon: './assets/icon.png',
          logo: './assets/icon.png',
          category: 'Productivity',
          capabilities: ['Read', 'Write'],
          defaultPrompt: [
            'Create a small sample workbook in a temp folder with xle, change an input, recalculate and show me the diff.',
            'Summarise the workbook at /path/to/file.xlsx.',
            'Set B4 on the Inputs sheet of /path/to/model.xlsx to 1200 and show me the diff.',
          ],
        },
      },
    },
  },
  'mcp.json': {
    $schema: 'https://agent-plugins.org/schemas/1.0.0/mcp.schema.json',
    mcpServers: {
      xle: {
        type: 'stdio',
        command: 'node',
        args: ['${PLUGIN_ROOT}/launcher/xle.js'],
        env: { XLE_DATA: '${PLUGIN_DATA}' },
      },
    },
  },
}

// The skill, with the install notes that only apply to a source checkout replaced.
function publicSkill() {
  const src = fs.readFileSync(path.join(ROOT, 'skills/xle/SKILL.md'), 'utf8')
  const start = src.indexOf('- **CLI** `xle`')
  const end = src.indexOf('\n## Workflow')
  if (start < 0 || end < start) throw new Error('skills/xle/SKILL.md: CLI/MCP setup bullets not found; update sync-plugin.mjs')
  const replacement = [
    '- **CLI** `xle` (no root) comes with this plugin. In this guide `xle` stands for',
    '  `node "${CLAUDE_PLUGIN_ROOT}/launcher/xle.js" cli` (in Codex, put the plugin\'s folder in',
    '  place of `${CLAUDE_PLUGIN_ROOT}`); if `xle` is on the PATH (`xle.js setup`), use that.',
    '  Add `--json` for machine-readable output. The first run downloads the engine (about',
    '  9 MB, checksum-pinned) from the xle GitHub release; after that it works offline.',
    '- **MCP server**: this plugin starts it. Pass absolute workbook paths: the server\'s',
    '  working directory depends on the host.',
    '',
  ].join('\n')
  const skill = src.slice(0, start) + replacement + src.slice(end)
  for (const bad of ['npx -y xle', '@xlehq/', 'docs/install-plugin.md', 'xlsx-engine']) {
    if (skill.includes(bad)) throw new Error(`public skill still mentions ${bad}`)
  }
  return skill
}

function readme() {
  return fs
    .readFileSync(path.join(ROOT, priv ? 'distribution/README-branch.md' : 'distribution/README.md'), 'utf8')
    .replaceAll('{{REPO}}', repo)
    .replaceAll('{{VERSION}}', version)
    .replaceAll('{{PLUGIN_VERSION}}', pluginVersion)
    .replaceAll('{{COMMIT}}', commit || '')
    .replaceAll('{{TAG}}', tag || `v${version}`)
}

// Write the tree.
fs.mkdirSync(out, { recursive: true })
for (const e of fs.readdirSync(out)) {
  if (e !== '.git') fs.rmSync(path.join(out, e), { recursive: true, force: true })
}
const write = (rel, content, mode) => {
  const p = path.join(out, rel)
  fs.mkdirSync(path.dirname(p), { recursive: true })
  const raw = typeof content === 'string' || Buffer.isBuffer(content)
  fs.writeFileSync(p, raw ? content : JSON.stringify(content, null, 2) + '\n')
  if (mode) fs.chmodSync(p, mode)
}
for (const [rel, obj] of Object.entries(files)) write(rel, obj)
write('skills/xle/SKILL.md', publicSkill())
for (const c of fs.readdirSync(path.join(ROOT, 'commands'))) {
  write(`commands/${c}`, fs.readFileSync(path.join(ROOT, 'commands', c), 'utf8'))
}
write('README.md', readme())
// Listing icon: the Claude plugin directory reads .claude-plugin/icon.png (512 to 2048 px square PNG),
// the agent-plugins manifest points at assets/icon.png.
for (const rel of ['.claude-plugin/icon.png', 'assets/icon.png']) write(rel, fs.readFileSync(path.join(ROOT, 'distribution', 'icon.png')))
// Claude Code hooks: the one-time welcome after install (same files as the dev plugin).
for (const rel of ['hooks/hooks.json', 'hooks/welcome.js']) write(rel, fs.readFileSync(path.join(ROOT, rel)))
// No bin/ folder: claude.ai's plugin directory refuses one. The skill runs the CLI by path.
const copied = ['launcher/xle.js', 'scripts/smoke.mjs', '.gitignore']
// The smoke workflow and LICENSE-binary are for the separate plugin repo only.
if (!priv) copied.push('LICENSE-binary', '.github/workflows/smoke.yml')
for (const rel of copied) {
  const src = path.join(ROOT, 'distribution', rel)
  write(rel, fs.readFileSync(src), fs.statSync(src).mode & 0o777)
}
// Sample workbooks for the guides in docs/ (`xle.js setup` and the README point at them).
for (const f of fs.readdirSync(path.join(ROOT, 'docs/samples'))) {
  if (/\.(xlsx|csv|json)$/.test(f)) write(`samples/${f}`, fs.readFileSync(path.join(ROOT, 'docs/samples', f)))
}
if (priv) {
  write('LICENSE', fs.readFileSync(path.join(ROOT, 'LICENSE')))
  // Plugin directories (e.g. the Codex plugin catalogue) require a security policy next to the plugin.
  write('SECURITY.md', fs.readFileSync(path.join(ROOT, 'SECURITY.md')))
}

// Guard: nothing that looks like source code goes out.
const listed = []
;(function walk(d) {
  for (const e of fs.readdirSync(d)) {
    if (e === '.git') continue
    const p = path.join(d, e)
    if (fs.statSync(p).isDirectory()) walk(p)
    else listed.push(path.relative(out, p))
  }
})(out)
const forbidden = listed.filter((f) => /\.(rs|toml|lock|py|ts|tsx|node)$/.test(f) || /^(crates|bindings|corpus|bench)\//.test(f))
if (forbidden.length) throw new Error(`refusing to publish source files: ${forbidden.join(', ')}`)
// The Claude plugin directory refuses a bin/ folder and files over 5 MiB; keep the whole
// plugin under 5 MB so installs stay quick (the engine is downloaded on first run).
const MAX_TOTAL = 5 * 1000 * 1000
if (listed.some((f) => f.split(path.sep)[0] === 'bin')) throw new Error('the plugin must not have a bin/ folder')
const total = listed.reduce((n, f) => n + fs.statSync(path.join(out, f)).size, 0)
if (total > MAX_TOTAL) throw new Error(`the plugin is ${total} bytes, over ${MAX_TOTAL}`)
console.log(`wrote ${listed.length} files (${(total / 1e6).toFixed(2)} MB) to ${out} for ${repo} ${priv ? 'plugin branch ' : ''}v${pluginVersion}`)
for (const f of listed.sort()) console.log(`  ${f}`)
