// Remote MCP over streamable HTTP, stateless: every POST carries one JSON-RPC
// message (or a batch) and gets a JSON reply. No session id, no SSE stream.
import { tools, loadFiles, runSteps, b64encode, mimeOf } from './run.js'

const SERVER = { name: 'xle-hosted', version: '0.1.0-trial' }
const PROTOCOLS = ['2025-11-25', '2025-06-18', '2025-03-26', '2024-11-05']
const INSTRUCTIONS =
  'Lossless Excel editing (hosted trial). Nothing is stored: each call receives its workbooks in `files` ' +
  '({"book.xlsx": {"url": "https://..."}} or base64) and returns what it writes as downloads. Use xlsx_run to chain ' +
  'xlsx_open → xlsx_set_cells / xlsx_fill_template → xlsx_recalc → xlsx_diff → xlsx_save in one call. Everything you do ' +
  'not edit (charts, pivots, macros, styles, other cells) is kept byte-for-byte.'

function toolResult(run, download) {
  const content = run.results.map((r) => ({
    type: 'text',
    text: run.results.length > 1 ? `## ${r.tool}${r.isError ? ' (failed)' : ''}\n${r.text}` : r.text,
  }))
  for (const o of run.outputs) {
    const note = o.staged ? 'unsaved staged edits' : 'written'
    content.push({ type: 'text', text: `download: ${o.path} (${o.bytes.length} bytes, ${note})` })
    if (download !== false)
      content.push({ type: 'resource', resource: { uri: `xle:///${encodeURI(o.path)}`, mimeType: mimeOf(o.path), blob: b64encode(o.bytes) } })
  }
  return { content, isError: run.results.some((r) => r.isError) }
}

async function callToolRemote(name, args, env) {
  args = args || {}
  const maxBytes = Number(env.MAX_FILE_BYTES || 50 << 20)
  const files = await loadFiles(args.files, maxBytes)
  const steps = name === 'xlsx_run' ? args.steps : [{ tool: name, arguments: args }]
  if (!Array.isArray(steps) || steps.length === 0) throw new Error('steps must be a non-empty array')
  return toolResult(runSteps(files, steps), args.download)
}

async function handle(msg, env) {
  const { id, method, params } = msg || {}
  const isRequest = id !== undefined && id !== null
  const ok = (result) => (isRequest ? { jsonrpc: '2.0', id, result } : null)
  const fail = (code, message) => (isRequest ? { jsonrpc: '2.0', id, error: { code, message } } : null)
  switch (method) {
    case 'initialize': {
      const asked = params && params.protocolVersion
      return ok({
        protocolVersion: PROTOCOLS.includes(asked) ? asked : PROTOCOLS[0],
        capabilities: { tools: { listChanged: false } },
        serverInfo: SERVER,
        instructions: INSTRUCTIONS,
      })
    }
    case 'ping':
      return ok({})
    case 'tools/list':
      return ok({ tools })
    case 'tools/call':
      try {
        return ok(await callToolRemote(params && params.name, params && params.arguments, env))
      } catch (e) {
        return ok({ content: [{ type: 'text', text: `error: ${e.message}` }], isError: true })
      }
    case 'resources/list':
      return ok({ resources: [] })
    case 'prompts/list':
      return ok({ prompts: [] })
    default:
      if (method && method.startsWith('notifications/')) return null
      return fail(-32601, `method not found: ${method}`)
  }
}

export async function mcpPost(request, env) {
  let body
  try {
    body = await request.json()
  } catch {
    return Response.json({ jsonrpc: '2.0', id: null, error: { code: -32700, message: 'parse error' } }, { status: 400 })
  }
  const batch = Array.isArray(body)
  const replies = []
  for (const m of batch ? body : [body]) {
    try {
      const r = await handle(m, env)
      if (r) replies.push(r)
    } catch (e) {
      if (m && m.id !== undefined) replies.push({ jsonrpc: '2.0', id: m.id, error: { code: -32603, message: String(e && e.message) } })
    }
  }
  if (replies.length === 0) return new Response(null, { status: 202 })
  return Response.json(batch ? replies : replies[0])
}
