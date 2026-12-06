// xle hosted trial: remote MCP (POST /mcp) and a plain upload/download
// endpoint (POST /v1/run). Every route needs `Authorization: Bearer <XLE_TOKEN>`
// (a Worker secret). Workbooks live in memory for one request; nothing is
// stored, cached or logged.
import wasmModule from '../pkg/xle_wasm_bg.wasm'
import { setModule } from './engine.js'
import { mcpPost } from './mcp.js'
import { loadFiles, runSteps, mimeOf, cleanPath } from './run.js'

setModule(wasmModule)

const enc = new TextEncoder()
function authorized(request, env) {
  const want = env.XLE_TOKEN
  if (!want) return false
  const got = (request.headers.get('authorization') || '').replace(/^Bearer\s+/i, '')
  const a = enc.encode(got)
  const b = enc.encode(want)
  if (a.length !== b.length) return false
  return crypto.subtle.timingSafeEqual(a, b)
}

const NO_STORE = { 'cache-control': 'no-store' }

// POST /v1/run: multipart form with one or more `file` parts (the part's file
// name is the path) and/or `files` (JSON, as in MCP), plus `steps` (JSON). With
// `download=<name>` the reply is that file; otherwise JSON with the step texts.
async function restRun(request, env) {
  const maxBytes = Number(env.MAX_FILE_BYTES || 50 << 20)
  const form = await request.formData()
  const files = await loadFiles(form.get('files') ? JSON.parse(form.get('files')) : null, maxBytes)
  for (const part of form.getAll('file')) {
    if (typeof part === 'string') continue
    if (part.size > maxBytes) throw new Error(`${part.name}: over the ${maxBytes}-byte limit`)
    files.set(cleanPath(part.name), new Uint8Array(await part.arrayBuffer()))
  }
  const steps = JSON.parse(form.get('steps') || '[]')
  if (!Array.isArray(steps) || steps.length === 0) throw new Error('steps must be a non-empty JSON array')
  const run = runSteps(files, steps)
  const want = form.get('download')
  if (want) {
    const o = run.outputs.find((x) => x.path === cleanPath(want))
    if (!o) return Response.json({ error: `no output named ${want}`, results: run.results }, { status: 404, headers: NO_STORE })
    return new Response(o.bytes, {
      headers: {
        ...NO_STORE,
        'content-type': mimeOf(o.path),
        'content-disposition': `attachment; filename="${o.path.replace(/"/g, '')}"`,
      },
    })
  }
  return Response.json(
    { results: run.results, outputs: run.outputs.map((o) => ({ path: o.path, bytes: o.bytes.length, staged: !!o.staged })), peak_memory: run.peakMemory },
    { headers: NO_STORE },
  )
}

export default {
  async fetch(request, env) {
    if (!authorized(request, env)) return new Response('unauthorized\n', { status: 401, headers: { 'www-authenticate': 'Bearer' } })
    const { pathname } = new URL(request.url)
    try {
      if (pathname === '/mcp') {
        if (request.method === 'POST') return await mcpPost(request, env)
        return new Response(null, { status: 405, headers: { allow: 'POST' } })
      }
      if (pathname === '/v1/run' && request.method === 'POST') return await restRun(request, env)
      return new Response('not found\n', { status: 404 })
    } catch (e) {
      return Response.json({ error: String(e && e.message) }, { status: 400, headers: NO_STORE })
    }
  },
}
