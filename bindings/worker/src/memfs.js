// In-memory stand-in for node:fs, aliased in wrangler.toml so that
// bindings/mcp/tools.js runs unchanged. It holds only the current request's
// files and is emptied when the request ends (see run.js); nothing is persisted.
const files = new Map()
const written = new Set()

function enoent(p) {
  const e = new Error(`ENOENT: no such file or directory, open '${p}'`)
  e.code = 'ENOENT'
  return e
}

export function readFileSync(p) {
  const b = files.get(p)
  if (!b) throw enoent(p)
  return b
}
export function writeFileSync(p, data) {
  files.set(p, typeof data === "string" ? new TextEncoder().encode(data) : data instanceof Uint8Array ? data : new Uint8Array(data))
  written.add(p)
}
export function existsSync(p) {
  return files.has(p)
}
export function renameSync(from, to) {
  files.set(to, readFileSync(from))
  files.delete(from)
  written.delete(from)
  written.add(to)
}

/** Request plumbing (not part of node:fs). */
export const vfs = {
  put(p, bytes) {
    files.set(p, bytes)
  },
  get(p) {
    return files.get(p)
  },
  written() {
    return [...written].filter((p) => files.has(p))
  },
  clear() {
    files.clear()
    written.clear()
  },
}

export default { readFileSync, writeFileSync, existsSync, renameSync }
