// One request = one run: the request's workbooks go into an in-memory file
// table, the bindings/mcp tool handlers run on them unchanged, the files they
// write (and any unsaved staged edits) are collected, then everything is
// dropped: file table, tool sessions and the engine instance itself.
import toolsMod from '../../mcp/tools.js'
import { agent, resetEngine, engineMemory } from './engine.js'
import { vfs } from './memfs.js'

const { tools: baseTools, callTool, sessions, setEngineLoader } = toolsMod
setEngineLoader(() => ({ agent }))

export const WORK = '/work'
const NAME_RE = /^[A-Za-z0-9][A-Za-z0-9 ._()+-]{0,120}$/

export function cleanPath(p) {
  if (typeof p !== 'string') throw new Error('file names must be strings')
  const s = p.replace(/^\.?\/+/, '').replace(/^work\//, '')
  if (!NAME_RE.test(s) || s.includes('..')) throw new Error(`bad file name ${JSON.stringify(p)}: use a plain name like "report.xlsx"`)
  return s
}

const MIME = {
  xlsx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
  xlsm: 'application/vnd.ms-excel.sheet.macroEnabled.12',
  xltx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.template',
  csv: 'text/csv',
}
export function mimeOf(p) {
  return MIME[p.split('.').pop().toLowerCase()] || 'application/octet-stream'
}

function b64decode(s) {
  const bin = atob(s.replace(/^data:[^,]*,/, '').replace(/\s+/g, ''))
  const out = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i)
  return out
}
export function b64encode(bytes) {
  let s = ''
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000))
  return btoa(s)
}

/**
 * Resolve `{name: base64 | {base64} | {url}}` into `{name: Uint8Array}`.
 * URLs must be https; bodies over `maxBytes` are refused.
 */
export async function loadFiles(spec, maxBytes) {
  const out = new Map()
  if (!spec) return out
  if (typeof spec !== 'object' || Array.isArray(spec)) throw new Error('files must be an object {name: base64 | {url}}')
  for (const [name, v] of Object.entries(spec)) {
    const p = cleanPath(name)
    let bytes
    if (v instanceof Uint8Array) bytes = v
    else if (typeof v === 'string') bytes = b64decode(v)
    else if (v && typeof v.base64 === 'string') bytes = b64decode(v.base64)
    else if (v && typeof v.url === 'string') bytes = await fetchUrl(v.url, maxBytes)
    else throw new Error(`files.${name}: pass base64 text, {"base64": "..."} or {"url": "https://..."}`)
    if (bytes.length > maxBytes) throw new Error(`files.${name}: ${bytes.length} bytes is over the ${maxBytes}-byte limit`)
    out.set(p, bytes)
  }
  return out
}

async function fetchUrl(u, maxBytes) {
  let url
  try {
    url = new URL(u)
  } catch {
    throw new Error(`not a URL: ${u}`)
  }
  if (url.protocol !== 'https:') throw new Error('only https URLs are fetched')
  const r = await fetch(url, { redirect: 'follow', cf: { cacheTtl: 0, cacheEverything: false } })
  if (!r.ok) throw new Error(`fetching ${url.host}: HTTP ${r.status}`)
  const len = Number(r.headers.get('content-length') || 0)
  if (len > maxBytes) throw new Error(`${url.host}: ${len} bytes is over the ${maxBytes}-byte limit`)
  return new Uint8Array(await r.arrayBuffer())
}

const FILES_PROP = {
  type: 'object',
  description:
    'Hosted server: the workbooks this call works on, keyed by the name you then use as `path` (e.g. {"book.xlsx": {"url": ' +
    '"https://..."}} or {"book.xlsx": "<base64>"}). Nothing is kept between calls: each call starts from the files it is given, ' +
    'and files it writes (xlsx_save, xlsx_export_csv) or edits it stages are returned as downloads. Chain several steps in one ' +
    'call with xlsx_run.',
  additionalProperties: true,
}

export const RUN_TOOL = {
  name: 'xlsx_run',
  description:
    'Run several xle tools in order on the same in-memory workbooks, in one call (the hosted server keeps nothing between calls). ' +
    'Typical: xlsx_open → xlsx_set_cells → xlsx_recalc → xlsx_diff → xlsx_save. Stops at the first failing step. Files written ' +
    'by the steps (and unsaved staged edits) are returned as downloads.',
  inputSchema: {
    type: 'object',
    properties: {
      files: FILES_PROP,
      steps: {
        type: 'array',
        description: 'Steps: [{"tool": "xlsx_set_cells", "arguments": {"path": "book.xlsx", "edits": [...]}}, ...].',
        items: {
          type: 'object',
          properties: { tool: { type: 'string' }, arguments: { type: 'object' } },
          required: ['tool'],
        },
      },
      download: { type: 'boolean', description: 'Return written files as embedded downloads (default true).' },
    },
    required: ['steps'],
  },
  annotations: { title: 'Run steps', readOnlyHint: false, destructiveHint: false },
}

export const tools = [
  ...baseTools.map((t) => ({
    ...t,
    inputSchema: {
      ...t.inputSchema,
      properties: {
        ...t.inputSchema.properties,
        files: FILES_PROP,
        download: { type: 'boolean', description: 'Return written files as embedded downloads (default true).' },
      },
    },
  })),
  RUN_TOOL,
]

/**
 * Run `steps` ([{tool, arguments}]) on `files` (Map name → bytes). Synchronous
 * from start to end, so no other request interleaves with the shared file table.
 */
export function runSteps(files, steps) {
  const t0 = Date.now()
  const results = []
  let outputs = []
  let peak = 0
  try {
    vfs.clear()
    sessions.clear()
    for (const [p, b] of files) vfs.put(`${WORK}/${p}`, b)
    for (const st of steps) {
      if (!st || typeof st.tool !== 'string') throw new Error('each step needs a tool name')
      if (st.tool === 'xlsx_run') throw new Error('xlsx_run cannot be nested')
      const { files: _f, download: _d, ...args } = st.arguments || {}
      const r = callTool(st.tool, args, { cwd: WORK })
      peak = Math.max(peak, engineMemory())
      results.push({ tool: st.tool, text: r.content.map((c) => c.text).join('\n'), isError: !!r.isError })
      if (r.isError) break
    }
    const written = vfs.written()
    outputs = written.map((abs) => ({ path: abs.slice(WORK.length + 1), bytes: vfs.get(abs) }))
    for (const s of sessions.values()) {
      if ((s.edits > 0 || s.created) && !outputs.some((o) => o.bytes === s.current)) {
        outputs.push({ path: s.path.slice(WORK.length + 1), bytes: s.current, staged: true })
      }
    }
  } finally {
    vfs.clear()
    sessions.clear()
    resetEngine()
  }
  return { results, outputs, peakMemory: peak, ms: Date.now() - t0 }
}
