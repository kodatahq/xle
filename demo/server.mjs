// Private demo server: upload a workbook, apply the same cell edits with
// xle and exceljs, compare what survived, download both results.
//
// Usage: node server.mjs            (listens on 127.0.0.1:PORT, default 8787)
// Env:   PORT, HOST (default 127.0.0.1), PYTHON (default python3)
//
// Files stay on this machine, in $TMPDIR/xle-demo/<job>; jobs are
// deleted 30 minutes after their last use.
import fs from 'node:fs'
import http from 'node:http'
import os from 'node:os'
import path from 'node:path'
import crypto from 'node:crypto'
import { execFile } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const xe = require('@xlehq/node')

const HERE = path.dirname(fileURLToPath(import.meta.url))
const PORT = Number(process.env.PORT || 8787)
const HOST = process.env.HOST || '127.0.0.1'
const PY = process.env.PYTHON || 'python3'
const WORK = path.join(os.tmpdir(), 'xle-demo')
const MAX_UPLOAD = 100 * 1024 * 1024
const JOB_TTL = 30 * 60 * 1000
const EDIT_TIMEOUT = 3 * 60 * 1000
const ENGINES = ['xlsx-engine', 'exceljs']

const SAMPLE_DIRS = [path.join(HERE, 'samples'), path.join(HERE, '..', 'corpus', '.cache')]
const SAMPLES = [
  { file: 'poi_cities_pivot_chart.xlsx', title: 'Cities: pivot table + pivot chart' },
  { file: 'poi_57181_macros_charts.xlsm', title: 'Macros (VBA), charts, comments, images' },
  { file: 'poi_45544_chart_comments.xlsx', title: 'Chart + comments' },
  { file: 'demo_chart_styles.xlsx', title: 'Styled sales table, 2 charts, formulas, comments, color rules' },
]
const samplePath = (f) => SAMPLE_DIRS.map((d) => path.join(d, f)).find((p) => fs.existsSync(p))

fs.mkdirSync(WORK, { recursive: true })

// ------------------------------------------------------------------ jobs

const jobDir = (id) => path.join(WORK, id)
const validId = (id) => typeof id === 'string' && /^[a-f0-9]{24}$/.test(id)

function newJob(name, buf) {
  const id = crypto.randomBytes(12).toString('hex')
  const ext = /\.xlsm$/i.test(name) ? '.xlsm' : '.xlsx'
  const safe = path.basename(name).replace(/\.xls[xm]$/i, '').replace(/[^\w.\- ]+/g, '_').slice(0, 80) || 'workbook'
  fs.mkdirSync(jobDir(id))
  fs.writeFileSync(path.join(jobDir(id), 'original' + ext), buf)
  fs.writeFileSync(path.join(jobDir(id), 'meta.json'), JSON.stringify({ name: safe, ext }))
  return id
}

function jobMeta(id) {
  if (!validId(id) || !fs.existsSync(jobDir(id))) return null
  const now = new Date()
  fs.utimesSync(jobDir(id), now, now)
  return JSON.parse(fs.readFileSync(path.join(jobDir(id), 'meta.json'), 'utf8'))
}

function sweep() {
  for (const id of fs.readdirSync(WORK)) {
    const p = path.join(WORK, id)
    try {
      if (Date.now() - fs.statSync(p).mtimeMs > JOB_TTL) fs.rmSync(p, { recursive: true, force: true })
    } catch {}
  }
}
setInterval(sweep, 5 * 60 * 1000).unref()
sweep()

function sheetsOf(buf) {
  const wb = xe.open(buf)
  return wb.sheets.map((s) => ({ name: s.name, kind: s.kind, visible: s.state === 'visible' }))
}

// ------------------------------------------------------------------ run

function runJson(cmd, args, timeout) {
  return new Promise((resolve) => {
    execFile(cmd, args, { cwd: HERE, timeout, maxBuffer: 64 << 20, encoding: 'utf8' }, (err, stdout, stderr) => {
      const line = (stdout || '').trim().split('\n').pop()
      try {
        return resolve(JSON.parse(line))
      } catch {}
      resolve({ ok: false, error: err && err.killed ? 'took too long (stopped after 3 minutes)' : `crashed: ${(stderr || String(err || '')).trim().split('\n').slice(-2).join(' ').slice(0, 300)}` })
    })
  })
}

function normalizeEdits(raw, sheets) {
  const worksheets = sheets.filter((s) => s.kind === 'worksheet')
  const first = worksheets.find((s) => s.visible) || worksheets[0]
  if (!first) throw new Error('This workbook has no worksheet to edit.')
  if (!Array.isArray(raw) || !raw.length) throw new Error('Add at least one edit.')
  if (raw.length > 20) throw new Error('At most 20 edits.')
  return raw.map((e) => {
    const sheet = e.sheet && worksheets.some((s) => s.name === e.sheet) ? e.sheet : first.name
    const cell = String(e.cell || '').trim().toUpperCase()
    if (!/^[A-Z]{1,3}[1-9]\d{0,6}$/.test(cell)) throw new Error(`"${e.cell}" is not a cell address (try B2).`)
    const v = String(e.value ?? '')
    if (v.startsWith('=') && v.length > 1) return { sheet, cell, kind: 'f', value: v.slice(1) }
    if (/^-?\d+(\.\d+)?$/.test(v.trim())) return { sheet, cell, kind: 'n', value: Number(v.trim()) }
    return { sheet, cell, kind: 's', value: v }
  })
}

async function runJob(id, rawEdits) {
  const meta = jobMeta(id)
  if (!meta) throw new Error('This upload has expired. Pick the file again.')
  const dir = jobDir(id)
  const orig = path.join(dir, 'original' + meta.ext)
  const origBuf = fs.readFileSync(orig)
  const edits = normalizeEdits(rawEdits, sheetsOf(origBuf))
  const editsPath = path.join(dir, 'edits.json')
  fs.writeFileSync(editsPath, JSON.stringify(edits))
  const results = await Promise.all(
    ENGINES.map(async (engine) => {
      const out = path.join(dir, `${engine}${meta.ext}`)
      fs.rmSync(out, { force: true })
      const run = await runJson(process.execPath, [path.join(HERE, 'edit.mjs'), engine, orig, out, editsPath], EDIT_TIMEOUT)
      let analysis = null
      if (run.ok) analysis = await runJson(PY, ['-I', path.join(HERE, 'analyze_edits.py'), orig, out, editsPath], 10 * 60 * 1000)
      return { engine, run, size: run.ok ? fs.statSync(out).size : null, summary: summarize(run, analysis) }
    }),
  )
  return { id, name: meta.name, ext: meta.ext, sizeBefore: origBuf.length, edits, results }
}

// ------------------------------------------------------------------ plain-language summary

// [key(s) in analyze.py features, singular label, plural label]
const FEATURES = [
  [['charts'], 'Chart', 'Charts'],
  [['chartsheets'], 'Chart sheet', 'Chart sheets'],
  [['pivotTables'], 'Pivot table', 'Pivot tables'],
  [['images'], 'Image', 'Images'],
  [['comments'], 'Comment', 'Comments'],
  [['vba'], 'Macros (VBA)', 'Macros (VBA)'],
  [['cfRules'], 'Conditional format', 'Conditional formats'],
  [['dataValidations'], 'Dropdown / data validation', 'Dropdowns / data validations'],
  [['tables'], 'Excel table', 'Excel tables'],
  [['sparklines'], 'Sparkline', 'Sparklines'],
  [['embeddings'], 'Embedded object', 'Embedded objects'],
  [['slicers'], 'Slicer', 'Slicers'],
  [['definedNames'], 'Named range', 'Named ranges'],
  [['mergeCells'], 'Merged cells', 'Merged cells'],
  [['hyperlinks'], 'Hyperlink', 'Hyperlinks'],
  [['frozenPanes'], 'Frozen panes', 'Frozen panes'],
  [['connections'], 'Data connections', 'Data connections'],
  [['xmlMaps', 'customXml'], 'Custom XML', 'Custom XML'],
  [['sheetProtection'], 'Sheet protection', 'Sheet protection'],
]

const N = (x) => Number(x).toLocaleString('en')

function summarize(run, a) {
  if (!run.ok) return { verdict: 'failed', headline: `It could not edit this file (error: ${run.error}). Nothing to download.`, rows: [] }
  if (!a || a.validZip === false) return { verdict: 'failed', headline: 'The saved file is not a valid workbook.', rows: [] }
  const rows = []
  const sum = (f, keys) => keys.reduce((s, k) => s + (f[k] || 0), 0)
  for (const [keys, one, many] of FEATURES) {
    const o = sum(a.featuresOrig, keys)
    const n = sum(a.featuresOut, keys)
    if (!o) continue
    rows.push({ label: o === 1 ? one : many, ok: n >= o, detail: n >= o ? `kept (${N(o)})` : n === 0 ? `lost (${N(o)} → 0)` : `partly lost (${N(o)} → ${N(n)})` })
  }
  const c = a.cells
  if (c.styled) {
    const kept = c.styled - c.styleChanged
    rows.push({ label: 'Cell formatting (fonts, colors, borders, number formats)', ok: !c.styleChanged, detail: c.styleChanged ? `${N(c.styleChanged)} of ${N(c.styled)} formatted cells changed look` : `all ${N(c.styled)} formatted cells unchanged` })
  }
  {
    const total = c.cells
    const formulasLost = c.formulaLost
    rows.push({ label: 'Formulas', ok: !formulasLost, detail: formulasLost ? `${N(formulasLost)} formulas lost (only the last result was kept, or nothing)` : 'all kept' })
    const lost = c.valueLost + c.valueChanged
    rows.push({ label: 'Other cell values', ok: !lost && !c.sheetsMissing, detail: c.sheetsMissing ? `${c.sheetsMissing} sheet(s) missing` : lost ? `${N(lost)} of ${N(total)} cells lost or changed` : `all ${N(total)} cells unchanged${c.precisionLoss ? ` (${c.precisionLoss} numbers written with fewer digits, same value)` : ''}` })
  }
  const extra = (k) => Math.max(0, (a.integrity[k] || 0) - (a.integrityOrig[k] || 0))
  const broken = extra('danglingRels') + extra('malformedXml') + extra('noContentType')
  if (broken) rows.push({ label: 'File structure', ok: false, detail: `${broken} broken internal link(s) or part(s): Excel may ask to repair the file` })
  const editsOk = a.edits.filter((e) => e.ok).length
  rows.unshift({ label: 'Your edits', ok: editsOk === a.edits.length, detail: editsOk === a.edits.length ? `all ${a.edits.length} applied` : `${editsOk} of ${a.edits.length} applied` })
  const otherLost = a.lostParts.filter((p) => !/^xl\/(charts|chartsheets|drawings|media|pivotTables|pivotCache|tables|embeddings|comments|threadedComments|slicers)/i.test(p) && !/vbaProject|customXml|xmlMaps|connections/i.test(p))
  const bad = rows.filter((r) => !r.ok)
  const verdict = bad.length ? 'loss' : 'ok'
  const untouched = a.partsOrig ? Math.round((a.identicalParts / a.partsOrig) * 100) : 0
  return {
    verdict,
    headline: bad.length ? `Lost or changed: ${bad.map((r) => r.label.split(' (')[0].toLowerCase()).join(', ')}.` : 'Everything in the file survived the edit.',
    rows,
    untouched,
    partsOrig: a.partsOrig,
    otherPartsLost: otherLost.length,
  }
}

// ------------------------------------------------------------------ http

function send(res, status, body, headers = {}) {
  const data = typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body)
  res.writeHead(status, { 'Cache-Control': 'no-store', 'Content-Type': typeof body === 'object' && !Buffer.isBuffer(body) ? 'application/json' : 'text/plain; charset=utf-8', ...headers })
  res.end(data)
}

function readBody(req, limit) {
  return new Promise((resolve, reject) => {
    const chunks = []
    let n = 0
    req.on('data', (c) => {
      n += c.length
      if (n > limit) {
        reject(new Error(`File too large (limit ${limit >> 20} MB).`))
        req.destroy()
      } else chunks.push(c)
    })
    req.on('end', () => resolve(Buffer.concat(chunks)))
    req.on('error', reject)
  })
}

function opened(id, buf) {
  const meta = jobMeta(id)
  return { id, name: meta.name + meta.ext, size: buf.length, sheets: sheetsOf(buf) }
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x')
  try {
    if (req.method === 'GET' && (url.pathname === '/' || url.pathname === '/index.html')) {
      return send(res, 200, fs.readFileSync(path.join(HERE, 'public', 'index.html')), { 'Content-Type': 'text/html; charset=utf-8' })
    }
    if (req.method === 'GET' && url.pathname === '/api/samples') {
      return send(res, 200, SAMPLES.filter((s) => samplePath(s.file)).map((s) => ({ ...s, size: fs.statSync(samplePath(s.file)).size })))
    }
    if (req.method === 'POST' && url.pathname === '/api/sample') {
      const s = SAMPLES.find((x) => x.file === url.searchParams.get('file'))
      const p = s && samplePath(s.file)
      if (!p) return send(res, 404, { error: 'Unknown sample.' })
      const buf = fs.readFileSync(p)
      return send(res, 200, opened(newJob(s.file, buf), buf))
    }
    if (req.method === 'POST' && url.pathname === '/api/upload') {
      const name = url.searchParams.get('name') || 'workbook.xlsx'
      const buf = await readBody(req, MAX_UPLOAD)
      if (buf.length < 4 || buf.readUInt32LE(0) !== 0x04034b50) return send(res, 400, { error: 'This is not an .xlsx/.xlsm file (old .xls files are not supported).' })
      let sheets
      try {
        sheets = sheetsOf(buf)
      } catch (e) {
        return send(res, 400, { error: `Could not open this workbook: ${e.message}` })
      }
      const id = newJob(name, buf)
      return send(res, 200, { id, name: jobMeta(id).name + jobMeta(id).ext, size: buf.length, sheets })
    }
    if (req.method === 'POST' && url.pathname === '/api/run') {
      const body = JSON.parse((await readBody(req, 1 << 20)).toString('utf8') || '{}')
      return send(res, 200, await runJob(body.id, body.edits))
    }
    const dl = url.pathname.match(/^\/download\/([a-f0-9]{24})\/(xlsx-engine|exceljs)$/)
    if (req.method === 'GET' && dl) {
      const meta = jobMeta(dl[1])
      const p = meta && path.join(jobDir(dl[1]), dl[2] + meta.ext)
      if (!p || !fs.existsSync(p)) return send(res, 404, 'This file has expired. Run the comparison again.')
      const fname = `${meta.name} (edited by ${dl[2]})${meta.ext}`
      const type = meta.ext === '.xlsm' ? 'application/vnd.ms-excel.sheet.macroEnabled.12' : 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'
      return send(res, 200, fs.readFileSync(p), {
        'Content-Type': type,
        'Content-Disposition': `attachment; filename="${fname.replace(/[^\x20-\x7e]/g, '_').replace(/"/g, '')}"; filename*=UTF-8''${encodeURIComponent(fname)}`,
      })
    }
    send(res, 404, 'Not found')
  } catch (e) {
    send(res, 400, { error: String((e && e.message) || e) })
  }
})

server.listen(PORT, HOST, () => console.log(`xle demo on http://${HOST}:${PORT}  (work dir ${WORK})`))
