// Every tool once through the deployed Worker's MCP endpoint, on small files,
// one request per tool (paced: the free plan throttles bursts). Prints a table.
// Needs XLE_URL and XLE_TOKEN. Usage: node bench/coverage.mjs
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..')
const b64 = (p) => readFileSync(path.join(root, p)).toString('base64')
const budget = b64('corpus/.cache/poi_monthly_budget.xlsx')
const xlsm = b64('tests/fixtures/57181.xlsm')
const xls = b64('tests/fixtures/legacy/SampleSS.xls')
const csv = Buffer.from('Region,Q1,Q2\nNorth,10,12\nSouth,7,9\n').toString('base64')
const S = 'Simple Monthly Budget'
const B = { 'b.xlsx': budget }
const cases = [
  ['xlsx_open', B, { path: 'b.xlsx' }],
  ['xlsx_read_range', B, { path: 'b.xlsx', target: 'tblIncome', styles: true }],
  ['xlsx_set_cells', B, { path: 'b.xlsx', edits: [{ cell: 'C5', value: 3000 }] }],
  ['xlsx_fill_template', B, { path: 'b.xlsx', values: { 'tblIncome[Amount]': [1, 2, 3] } }],
  ['xlsx_fill_down', B, { path: 'b.xlsx', target: 'J5:J7', formula: '=C5*2' }],
  ['xlsx_add_sheet', B, { path: 'b.xlsx', name: 'Notes', edits: [{ cell: 'A1', value: 'hi' }] }],
  ['xlsx_insert_rows', B, { path: 'b.xlsx', at: `'${S}'!6`, count: 1 }],
  ['xlsx_format', B, { path: 'b.xlsx', targets: ['C5:C7'], style: { bold: true, number_format: '#,##0' } }],
  ['xlsx_create', {}, { path: 'new.xlsx', sheets: ['Data'], edits: [{ cell: 'A1', value: 1 }] }],
  ['xlsx_create', { 's.csv': csv }, { path: 'fromcsv.xlsx', from: 's.csv' }],
  ['xlsx_create', { 'old.xls': xls }, { path: 'fromxls.xlsx', from: 'old.xls' }],
  ['xlsx_export_csv', B, { path: 'b.xlsx', out_path: 'b.csv' }],
  ['xlsx_layout', B, { path: 'b.xlsx', action: 'freeze', cell: 'A4' }],
  ['xlsx_rules', B, { path: 'b.xlsx', kind: 'validation', targets: ['C5:C7'], decimal: '>=0' }],
  ['xlsx_chart', B, { path: 'b.xlsx', type: 'column', data: 'B4:C7', title: 'Income' }],
  ['xlsx_define_name', B, { path: 'b.xlsx', name: 'FirstIncome', refers_to: `'${S}'!C5` }],
  ['xlsx_note', B, { path: 'b.xlsx', cell: `'${S}'!C5`, text: 'Checked' }],
  ['xlsx_table', B, { path: 'b.xlsx', target: `'${S}'!L1:M3` }],
  ['xlsx_rename_sheet', B, { path: 'b.xlsx', sheet: S, name: 'Budget' }],
  ['xlsx_delete_sheet', { 'm.xlsm': xlsm }, { path: 'm.xlsm', sheet: 'General', force: true }],
  ['xlsx_features', { 'm.xlsm': xlsm }, { path: 'm.xlsm' }],
  ['xlsx_xml', B, { path: 'b.xlsx' }],
  ['xlsx_calc', B, { path: 'b.xlsx', targets: ['E9'], edits: [{ cell: 'C5', value: 3000 }], sheet: S }],
  ['xlsx_recalc', B, { path: 'b.xlsx' }],
  ['xlsx_find', B, { path: 'b.xlsx', terms: ['Income'] }],
  ['xlsx_inspect', B, { path: 'b.xlsx', what: 'audit' }],
  ['xlsx_inspect', B, { path: 'b.xlsx', what: 'check' }],
  ['xlsx_inspect', B, { path: 'b.xlsx', what: 'precedents', target: `'${S}'!G9` }],
  ['xlsx_inspect', B, { path: 'b.xlsx', what: 'goal_seek', target: `'${S}'!G9`, to: 2000, changing: `'${S}'!C5` }],
  ['xlsx_diff', { 'b.xlsx': budget, 'm.xlsm': xlsm }, { path: 'b.xlsx', against: 'm.xlsm', max_cells: 5 }],
  ['xlsx_save', B, { path: 'b.xlsx', out_path: 'copy.xlsx' }],
]
let id = 0
console.log('| tool | args | result |')
console.log('|---|---|---|')
for (const [tool, files, args] of cases) {
  await new Promise((r) => setTimeout(r, 3000))
  const body = { jsonrpc: '2.0', id: ++id, method: 'tools/call', params: { name: tool, arguments: { ...args, files, download: false } } }
  const r = await fetch(`${process.env.XLE_URL}/mcp`, {
    method: 'POST',
    headers: { authorization: `Bearer ${process.env.XLE_TOKEN}`, 'content-type': 'application/json' },
    body: JSON.stringify(body),
  })
  const shown = JSON.stringify(args).replace(/\|/g, '\\|').slice(0, 70)
  if (r.status !== 200) {
    console.log(`| ${tool} | ${shown} | HTTP ${r.status} |`)
    continue
  }
  const j = await r.json()
  const text = j.result.content.map((c) => c.text || '').join(' ').replace(/\s+/g, ' ').replace(/\|/g, '\\|')
  console.log(`| ${tool} | ${shown} | ${j.result.isError ? 'ERROR ' : 'ok: '}${text.slice(0, 110)} |`)
}
