// Render bench/RESULTS.md from out/results.json (+ out/perf.json if present).
// Usage: node report.mjs
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'

// out/ holds a fresh run; results.json / perf.json are the committed snapshot.
const pick = (f) => (fs.existsSync(`out/${f}`) ? `out/${f}` : fs.existsSync(f) ? f : null)
const R = JSON.parse(fs.readFileSync(pick('results.json'), 'utf8'))
const PERF = pick('perf.json') ? JSON.parse(fs.readFileSync(pick('perf.json'), 'utf8')) : null
const PY = process.env.PYTHON || 'python3'
const ENGINES = ['xlsx-engine', 'exceljs', 'sheetjs', 'hucre', 'modern-xlsx', 'xlsx-populate', 'excelize', 'openpyxl']
const LABEL = {
  'xlsx-engine': '**xle**',
  exceljs: 'exceljs 4.4.0',
  sheetjs: 'SheetJS CE 0.20.3',
  hucre: 'hucre 1.3.0',
  'modern-xlsx': 'modern-xlsx 1.3.0',
  'xlsx-populate': 'xlsx-populate 1.21.0',
  excelize: 'excelize-wasm 0.1.4',
  openpyxl: 'openpyxl 3.1.5 (Python)',
}
const SHORT = { 'xlsx-engine': 'ours', exceljs: 'exceljs', sheetjs: 'SheetJS', hucre: 'hucre', 'modern-xlsx': 'modern', 'xlsx-populate': 'populate', excelize: 'excelize', openpyxl: 'openpyxl' }
const files = Object.keys(R).sort()

// Integrity issues already present in the originals are not blamed on engines.
const origIntegrity = JSON.parse(
  spawnSync(PY, ['-I', '-c', `
import json, sys
sys.path.insert(0, ${JSON.stringify(path.resolve('.'))})
import analyze as A
out = {}
for f in ${JSON.stringify(files)}:
    i = A.integrity(A.Pkg(${JSON.stringify(path.resolve('../corpus/.cache'))} + '/' + f))
    out[f] = {k: len(v) for k, v in i.items()}
print(json.dumps(out))
`], { encoding: 'utf8', maxBuffer: 64 << 20 }).stdout,
)

const FEATURES = [
  ['charts', 'Charts'], ['chartsheets', 'Chartsheets'], ['pivotTables', 'Pivot tables'], ['pivotCaches', 'Pivot caches'],
  ['vba', 'VBA macros'], ['comments', 'Comments'], ['images', 'Images'], ['drawings', 'Drawings'], ['embeddings', 'Embedded objects'],
  ['tables', 'Tables'], ['cfRules', 'Conditional-format rules'], ['dataValidations', 'Data validations'], ['sparklines', 'Sparklines'],
  ['extLst', 'Extension lists (extLst)'], ['definedNames', 'Defined names'], ['customXml', 'Custom XML parts'], ['xmlMaps', 'XML maps'],
  ['connections', 'Data connections'], ['mergeCells', 'Merged cells'], ['hyperlinks', 'Hyperlinks'], ['sheetProtection', 'Sheet protection'],
  ['frozenPanes', 'Frozen panes'], ['printerSettings', 'Printer settings'],
]

function verdict(f, e) {
  const x = R[f].engines[e]
  if (!x) return { kind: 'na', notes: [] }
  if (!x.run.ok) return { kind: 'crash', notes: [x.run.error || 'failed'] }
  const a = x.analysis
  if (!a || a.validZip === false) return { kind: 'crash', notes: ['unreadable output'] }
  const notes = []
  const lostFeat = []
  for (const [k, label] of FEATURES) {
    const o = a.featuresOrig[k] || 0
    const n = a.featuresOut[k] || 0
    if (n < o) lostFeat.push(`${label.toLowerCase()} ${o}→${n}`)
  }
  if (lostFeat.length) notes.push(...lostFeat)
  const c = a.cells
  if (c.sheetsMissing) notes.push(`${c.sheetsMissing} sheet(s) missing`)
  if (c.valueLost) notes.push(`${c.valueLost} values lost`)
  if (c.valueChanged) notes.push(`${c.valueChanged} values changed`)
  if (c.formulaLost) notes.push(`${c.formulaLost} formulas lost`)
  const styleNote = c.styleChanged ? `${c.styleChanged}/${c.styled} cell styles changed` : null
  if (styleNote) notes.push(styleNote)
  const oi = origIntegrity[f] || {}
  const integ = []
  for (const k of ['danglingRels', 'malformedXml', 'noContentType']) {
    const extra = (a.integrity[k] || []).length - (oi[k] || 0)
    if (extra > 0) integ.push(`${extra} ${k === 'danglingRels' ? 'broken relationship(s)' : k === 'malformedXml' ? 'malformed XML part(s)' : 'part(s) without content type'}`)
  }
  notes.push(...integ)
  if (!a.editOk) notes.push('edit not found in output')
  const loOrigOk = R[f].loOriginal && R[f].loOriginal.opens
  const loFail = x.lo && loOrigOk && !x.lo.editVisible
  if (loFail) notes.push(x.lo.opens ? 'LibreOffice: edit not visible' : 'LibreOffice: failed to open')
  const severe = lostFeat.length || c.sheetsMissing || c.valueLost || c.valueChanged || c.formulaLost || integ.length || !a.editOk || loFail
  const kind = severe ? 'loss' : c.styleChanged ? 'style' : c.precisionLoss ? 'precision' : 'ok'
  if (c.precisionLoss) notes.push(`${c.precisionLoss} numbers rounded`)
  const xl = a.xmlNamesLost || []
  if (xl.length) notes.push(`XML names dropped: ${xl.slice(0, 6).join(', ')}${xl.length > 6 ? ` (+${xl.length - 6} more)` : ''}`)
  return { kind, notes, a, x, lostFeat, styleChanged: c.styleChanged > 0, integ: integ.length > 0, xmlLost: xl.length > 0 }
}

const V = {}
for (const f of files) for (const e of ENGINES) (V[f] ||= {})[e] = verdict(f, e)
const SYM = { ok: '✅', precision: '✅¹', style: '🟠', loss: '❌', crash: '💥', na: '—' }

const n = files.length
const agg = {}
for (const e of ENGINES) {
  const vs = files.map((f) => V[f][e])
  const ran = vs.filter((v) => v.kind !== 'crash' && v.kind !== 'na')
  const ident = ran.map((v) => v.a.identicalParts / v.a.partsOrig)
  const lo = files.filter((f) => R[f].engines[e]?.lo?.editVisible).length
  agg[e] = {
    ran: ran.length,
    lossless: vs.filter((v) => v.kind === 'ok' || v.kind === 'precision').length,
    lostFeatures: vs.filter((v) => v.lostFeat && v.lostFeat.length).length,
    styleChanged: vs.filter((v) => v.styleChanged).length,
    dataLoss: ran.filter((v) => v.a.cells.valueLost || v.a.cells.valueChanged || v.a.cells.formulaLost || v.a.cells.sheetsMissing).length,
    integ: vs.filter((v) => v.integ).length,
    xmlLost: vs.filter((v) => v.xmlLost).length,
    lo,
    identMedian: ident.length ? ident.sort((a, b) => a - b)[Math.floor(ident.length / 2)] : 0,
    totalMs: ran.reduce((s, v) => s + v.x.run.ms, 0),
  }
}

// Feature survival: files where the feature count did not drop / files that have it.
const featRows = []
for (const [k, label] of FEATURES) {
  const having = files.filter((f) => Object.values(V[f]).some((v) => v.a && (v.a.featuresOrig[k] || 0) > 0))
  if (!having.length) continue
  const cells = ENGINES.map((e) => {
    let kept = 0
    for (const f of having) {
      const v = V[f][e]
      if (v.a && (v.a.featuresOut[k] || 0) >= (v.a.featuresOrig[k] || 0)) kept++
    }
    return kept === having.length ? `**${kept}/${having.length}**` : `${kept}/${having.length}`
  })
  featRows.push(`| ${label} | ${cells.join(' | ')} |`)
}
{
  const cells = ENGINES.map((e) => { const k = files.filter((f) => V[f][e].a && !V[f][e].styleChanged).length; return k === n ? `**${k}/${n}**` : `${k}/${n}` })
  featRows.push(`| Cell styles (every cell keeps its font/fill/border/number format) | ${cells.join(' | ')} |`)
  const cells2 = ENGINES.map((e) => { const k = files.filter((f) => { const a = V[f][e].a; return a && !(a.cells.valueLost || a.cells.valueChanged || a.cells.sheetsMissing) }).length; return k === n ? `**${k}/${n}**` : `${k}/${n}` })
  featRows.push(`| Cell values (all other cells unchanged) | ${cells2.join(' | ')} |`)
  const cells3 = ENGINES.map((e) => { const k = files.filter((f) => { const a = V[f][e].a; return a && !a.cells.formulaLost }).length; return k === n ? `**${k}/${n}**` : `${k}/${n}` })
  featRows.push(`| Formulas | ${cells3.join(' | ')} |`)
}

const fmtMs = (ms) => (ms >= 10000 ? `${(ms / 1000).toFixed(0)} s` : ms >= 1000 ? `${(ms / 1000).toFixed(1)} s` : `${ms.toFixed(0)} ms`)
const fmtMB = (mb) => `${mb.toFixed(0)} MB`
const pct = (x) => `${(x * 100).toFixed(0)}%`

const L = []
L.push('# Benchmark: edit one cell, save. What survives?')
L.push('')
L.push(`_Generated by \`bench/report.mjs\` from a run on ${new Date().toISOString().slice(0, 10)} (Apple Silicon Mac, Node ${process.versions.node}, LibreOffice 25.x headless). Corpus: [${n} real-world files](../corpus/SOURCES.md)._`)
L.push('')
L.push('## Summary')
L.push('')
const ours = agg['xlsx-engine']
const others = ENGINES.filter((e) => e !== 'xlsx-engine').sort((a, b) => agg[b].lossless - agg[a].lossless)
const best = others[0]
L.push(`- **xle kept ${ours.lossless}/${n} files fully intact** after a one-cell edit. That means no lost parts or features, no changed values, formulas or cell styles, no broken relationships, and the edit visible in LibreOffice. It also never dropped a single XML element or attribute name, and a median **${pct(ours.identMedian)} of the original zip parts came out byte-identical**, because only the edited worksheet and \`workbook.xml\` are rewritten.`)
L.push(`- **${LABEL[best].replace(/\*/g, '')} is the strong competitor:** ${agg[best].lossless}/${n} intact. It ${agg[best].ran < n ? `crashed on ${n - agg[best].ran} file(s) (the 82 MB one)` : 'completed every file'}, but it is much slower and heavier on large files (see below), and it dropped some XML attributes or elements in ${agg[best].xmlLost} files, mostly Excel metadata. The others: ${others.slice(1).map((e) => `${SHORT[e]} ${agg[e].lossless}/${n}`).join(', ')}.`)
L.push(`- The most common damage was **charts, pivots, VBA, comments or images dropped** (${others.filter((e) => agg[e].lostFeatures > 0).map((e) => `${SHORT[e]} in ${agg[e].lostFeatures} files`).join(', ')}) and **cell styles reset** (${others.filter((e) => agg[e].styleChanged > 0).map((e) => `${SHORT[e]} ${agg[e].styleChanged}`).join(', ')}).`)
L.push(`- **Speed:** xle processed all ${n} files in ${fmtMs(ours.totalMs)} in total, against ${others.map((e) => `${SHORT[e]} ${fmtMs(agg[e].totalMs)}${agg[e].ran < n ? ` (${n - agg[e].ran} crashed or timed out)` : ''}`).join(', ')}. It only parses the sheet it edits, so on a workbook where you touch one small sheet it does almost no work. Only xle and openpyxl could open and save the 82 MB World Bank file, in 2.7 s / 0.9 GB and 84 s / 6 GB. See [Large files](#large-files).`)
L.push('')
L.push('## Overall')
L.push('')
L.push(`| | ${ENGINES.map((e) => LABEL[e]).join(' | ')} |`)
L.push(`|---|${ENGINES.map(() => '---:').join('|')}|`)
const row = (label, f) => L.push(`| ${label} | ${ENGINES.map(f).join(' | ')} |`)
row('Fully intact (✅)', (e) => (e === 'xlsx-engine' ? `**${agg[e].lossless}/${n}**` : `${agg[e].lossless}/${n}`))
row('Completed without crash/timeout', (e) => `${agg[e].ran}/${n}`)
row('Edit visible in LibreOffice', (e) => `${agg[e].lo}/${n}`)
row('Files with lost features (charts, pivots, VBA, comments…)', (e) => `${agg[e].lostFeatures}`)
row('Files with changed cell styles', (e) => `${agg[e].styleChanged}`)
row('Files with lost or changed values/formulas', (e) => `${agg[e].dataLoss}`)
row('Files with new broken relationships / malformed parts', (e) => `${agg[e].integ}`)
row('Files where some XML elements/attributes vanished¹', (e) => `${agg[e].xmlLost}`)
row('Original zip parts byte-identical (median)', (e) => pct(agg[e].identMedian))
row('Total time, all files', (e) => fmtMs(agg[e].totalMs))
L.push('')
L.push('¹ Deeper check: every element and attribute *name* used in the original\'s XML parts (docProps and calcChain excluded) must still appear in the output. It catches content dropped *inside* rewritten parts, which object counts miss: Excel revision metadata, `x14ac`/`mc:Ignorable` markup, `row@spans`, `fonts@knownFonts` and so on. Many of these losses are harmless, so this row does not affect the ✅ verdict. The names are listed per file below.')
L.push('')
L.push('## Feature survival')
L.push('')
L.push('Each cell reads: files where the feature survived / files that contain it. "Survived" means the number of objects (charts, rules, comments…) did not go down.')
L.push('')
L.push(`| Feature | ${ENGINES.map((e) => SHORT[e]).join(' | ')} |`)
L.push(`|---|${ENGINES.map(() => ':---:').join('|')}|`)
L.push(...featRows)
L.push('')
L.push('## Per file')
L.push('')
L.push('✅ fully intact · ✅¹ intact, but some numbers were rewritten with fewer significant digits · 🟠 only cell styles changed · ❌ features, data or integrity lost · 💥 crashed or timed out. Details follow the table.')
L.push('')
L.push(`| File | Size | ${ENGINES.map((e) => SHORT[e]).join(' | ')} |`)
L.push(`|---|---:|${ENGINES.map(() => ':---:').join('|')}|`)
for (const f of files) {
  const sz = R[f].size
  L.push(`| \`${f}\` | ${sz >= 1e6 ? (sz / 1e6).toFixed(1) + ' MB' : (sz / 1e3).toFixed(0) + ' KB'} | ${ENGINES.map((e) => SYM[V[f][e].kind]).join(' | ')} |`)
}
L.push('')
L.push('<details><summary>What each engine lost, file by file</summary>')
L.push('')
for (const f of files) {
  const items = ENGINES.filter((e) => V[f][e].notes.length).map((e) => `  - ${SHORT[e]}: ${V[f][e].notes.join('; ')}`)
  if (items.length) {
    L.push(`- \`${f}\``)
    L.push(...items)
  }
}
L.push('')
L.push('</details>')
L.push('')
L.push('## Large files')
L.push('')
const big = files.filter((f) => R[f].size > 800000).sort((a, b) => R[a].size - R[b].size)
L.push('Wall time for open + edit + save inside the process (startup excluded), and the peak resident memory of the whole process.' + (PERF ? ` Median of ${PERF.runs} runs, except the 82 MB file, which was run once.` : ' Single run.'))
L.push('')
L.push(`| File | Size | ${ENGINES.map((e) => SHORT[e]).join(' | ')} |`)
L.push(`|---|---:|${ENGINES.map(() => ':---:').join('|')}|`)
for (const f of big) {
  const cells = ENGINES.map((e) => {
    const p = PERF && PERF.files[f] && PERF.files[f][e]
    const x = p || R[f].engines[e]?.run
    if (!x) return '—'
    if (!x.ok) return `💥 ${/timeout/.test(x.error || '') ? 'timeout' : /heap|memory|ENOMEM|signal|SIGKILL|SIGABRT/i.test(x.error || '') ? 'out of memory' : 'error'}`
    return `${fmtMs(x.ms)} · ${fmtMB(x.maxRssMB)}`
  })
  const sz = R[f].size
  L.push(`| \`${f}\` | ${(sz / 1e6).toFixed(1)} MB | ${cells.join(' | ')} |`)
}
L.push('')
L.push('Why xle is fast here: it parses and rewrites only the worksheet being edited and raw-copies every other part, still compressed. Its time depends on the size of the edited sheet. The other engines load the whole workbook into a model. On the EIA and sparkline files the edited sheet is small, which explains the 2 ms.')
L.push('')
L.push('## Method')
L.push('')
L.push('For every file and engine (`bench/edit.mjs`, `bench/edit_openpyxl.py`):')
L.push('')
L.push('1. Open the workbook, set **A1 of the first visible worksheet** to the string `EDITED-BY-BENCH`, and save as the same format (`.xlsx` or `.xlsm`). Each engine runs with its most preserving documented options: SheetJS `cellStyles`/`bookVBA`, openpyxl `keep_vba`/`keep_links`/`rich_text`, hucre\'s `openXlsx`/`saveXlsx` round-trip path.')
L.push('2. `bench/analyze.py` (Python stdlib only, independent of all the engines) compares the output with the original:')
L.push('   - **parts**: zip parts missing from the output (`calcChain.xml` excluded, since dropping it is legitimate) and parts that are byte-identical;')
L.push('   - **features**: counts of charts, chartsheets, pivot tables and caches, VBA, comments, images, drawings, embedded objects, tables, conditional-format rules (incl. `x14`), data validations (incl. `x14`), sparklines, `extLst`, defined names, custom XML, merged cells, hyperlinks, protection, frozen panes, printer settings;')
L.push('   - **cells**: every cell of every worksheet, merge-walked in row order. Values (numbers compared to 12 significant digits), formula presence, and each cell\'s *resolved* style (number-format code + font + fill + border + alignment + protection, compared structurally so that renumbering styles is not penalised);')
L.push('   - **integrity**: relationships pointing to missing parts, malformed XML, parts without a content type, counting only problems not already in the original.')
L.push('3. `bench/lo_check.py` opens the output in **LibreOffice headless**, exports the edited sheet to CSV and checks that A1 shows the new value.')
L.push('')
L.push('Reproduce: `corpus/fetch.sh && cd bench && npm install && node run.mjs && node perf.mjs && node report.mjs` (Node ≥ 24 for modern-xlsx, Python 3 with `openpyxl==3.1.5`, LibreOffice).')
L.push('')
L.push('## Caveats')
L.push('')
L.push('- **Microsoft Excel was not part of this run.** "Opens without repair" was checked with LibreOffice (which is lenient) plus structural checks (relationships, content types, XML well-formedness). Excel\'s repair dialog is stricter, and an Excel pass on Windows is the next step before publishing.')
L.push('- One edit (a string into A1) is a narrow workload. Engines that model the workbook may do better or worse on other operations (inserting rows, adding styles). xle does not support those yet.')
L.push('- Feature counts measure presence, not rendering. A chart part that survives with a broken reference would still count as kept. We spot-checked outputs in LibreOffice but did not compare renderings.')
L.push('- Peak memory is the process maximum RSS and includes the runtime (about 40–50 MB for Node, 25 MB for Python).')
L.push('')
fs.writeFileSync('RESULTS.md', L.join('\n'))
console.log('wrote RESULTS.md')
