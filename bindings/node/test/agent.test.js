'use strict'
const test = require('node:test')
const assert = require('node:assert')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { agent } = require('..')

const FIX = path.join(__dirname, '..', '..', '..', 'tests', 'fixtures')
const chart = fs.readFileSync(path.join(FIX, 'WithChartSheet.xlsx'))

test('agent.summary / read / set / diff', () => {
  const s = agent.summary(chart, { file_name: 'WithChartSheet.xlsx' })
  assert.equal(s.result.totals.pivots, 5)
  assert.match(s.text, /^WithChartSheet\.xlsx: 7 sheets/)
  const r = agent.read(chart, { target: 'Sheet1!A1:D2' })
  assert.deepEqual(r.result.rows[0], ['Year', 'Category', 'Cost', 'Revenue'])
  const e = agent.set(chart, [{ cell: 'Sheet1!C2', value: 7 }])
  assert.ok(Buffer.isBuffer(e.bytes))
  const d = agent.diff(chart, e.bytes)
  assert.equal(d.result.lossless, true)
  assert.equal(d.result.cells_changed, 1)
  assert.throws(() => agent.set(chart, [{ cell: 'Nope!A1', value: 1 }]), /no sheet named/)
})

test('xle bin', () => {
  const r = spawnSync(process.execPath, [path.join(__dirname, '..', 'bin', 'xle.js'), 'read', path.join(FIX, 'WithChartSheet.xlsx'), 'Sheet1!A1:B1', '--json'])
  assert.equal(r.status, 0, String(r.stderr))
  assert.deepEqual(JSON.parse(r.stdout).rows, [['Year', 'Category']])
  const bad = spawnSync(process.execPath, [path.join(__dirname, '..', 'bin', 'xle.js'), 'frobnicate'])
  assert.equal(bad.status, 2)
})
