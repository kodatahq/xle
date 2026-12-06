#!/usr/bin/env node
// Draws the README's benchmark charts from site/src/numbers.json (the landing site draws the same
// data with its own components, from the same file).
// Every number in that file is tied to a quote in its source doc (`cd site && npm run check-numbers`),
// so a chart cannot show a number the benchmark docs no longer say.
//
//   node bench/charts/make-charts.mjs           write the SVGs
//   node bench/charts/make-charts.mjs --check   fail if a committed SVG is out of date (CI)
//
// Outputs:
//   docs/assets/bench-intact-{light,dark}.svg   files left intact after a one-cell edit (README)
//   docs/assets/bench-agents-{light,dark}.svg   agent tasks right and undamaged, per tool (README)
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const N = JSON.parse(readFileSync(join(repo, 'site/src/numbers.json'), 'utf8'));

// Same colours as the landing site (site/src/styles.css): one accent for xle, greys for the rest.
const THEMES = {
  light: { accent: '#0f766e', other: '#a3aeac', track: '#eef1f0', text: '#0b1211', muted: '#5b6664', faint: '#7c8785', rule: '#e1e6e4' },
  dark: { accent: '#2dd4bf', other: '#5b6b68', track: '#1b2423', text: '#e6edf3', muted: '#9aa6a3', faint: '#7d8987', rule: '#222b2a' }
};
const FONT = `-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, sans-serif`;
const W = 720;

const esc = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const text = (x, y, s, attrs = '') => `<text x="${x}" y="${y}"${attrs ? ' ' + attrs : ''}>${esc(s)}</text>`;

function svg({ id, height, title, desc, body }) {
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${height}" width="${W}" height="${height}" role="img" aria-labelledby="${id}-t ${id}-d" font-family="${FONT}">`,
    `<title id="${id}-t">${esc(title)}</title>`,
    `<desc id="${id}-d">${esc(desc)}</desc>`,
    ...body,
    '</svg>',
    ''
  ].join('\n');
}

function header(c, title, sub) {
  return [text(0, 22, title, `font-size="19" font-weight="700" fill="${c.text}"`), text(0, 46, sub, `font-size="14" fill="${c.muted}"`)];
}

// Chart 1: of 30 real files, how many each library leaves fully intact after a one-cell edit.
function intactChart(c) {
  const L = N.library;
  const rows = [...L.intact].sort((a, b) => b.n - a.n);
  const top = 72;
  const rowH = 34, barH = 18, labelW = 150, valueW = 56;
  const barW = W - labelW - valueW;
  const body = header(c, 'Files left fully intact after a one-cell edit', `${L.files} real-world workbooks, one cell changed and saved by each library`);
  rows.forEach((r, i) => {
    const y = top + i * rowH;
    const ours = !!r.ours;
    const w = Math.round((barW * r.n) / L.files);
    const mid = y + rowH / 2;
    body.push(text(0, mid + 5, r.label ?? r.name, `font-size="15" fill="${ours ? c.text : c.muted}"${ours ? ' font-weight="700"' : ''}`));
    body.push(`<rect x="${labelW}" y="${mid - barH / 2}" width="${barW}" height="${barH}" rx="3" fill="${c.track}"/>`);
    if (w > 0) body.push(`<rect x="${labelW}" y="${mid - barH / 2}" width="${w}" height="${barH}" rx="3" fill="${ours ? c.accent : c.other}"/>`);
    body.push(text(W, mid + 5, `${r.n}/${L.files}`, `text-anchor="end" font-size="15" font-variant-numeric="tabular-nums" fill="${ours ? c.accent : c.muted}"${ours ? ' font-weight="700"' : ''}`));
  });
  const h = top + rows.length * rowH + 30;
  body.push(text(0, h - 8, L.source, `font-size="12.5" fill="${c.faint}"`));
  return svg({
    id: 'intact',
    height: h,
    title: `Files left fully intact after a one-cell edit, out of ${L.files} real-world workbooks`,
    desc: rows.map(r => `${r.label ?? r.name}: ${r.n} of ${L.files}`).join('; ') + '.',
    body
  });
}

// Chart 2: agent tasks, per tool. Filled dot: right and undamaged. Open dot: correct answer, damage ignored.
function agentsChart(c) {
  const T = N.tools;
  const rows = [...T.rows].sort((a, b) => b.rightUndamaged - a.rightUndamaged);
  const top = 104, rowH = 40, labelW = 236, valueW = 52;
  const x0 = labelW + 8, x1 = W - valueW - 12;
  const X = v => x0 + ((x1 - x0) * v) / 100;
  const body = header(c, 'Agent tasks done right without damaging the file', `${T.tasks} hidden SpreadsheetBench Verified tasks, Claude Sonnet, same prompt, one tool per run`);
  // Legend
  const ly = 78;
  body.push(`<circle cx="${6}" cy="${ly - 5}" r="6" fill="${c.text}"/>`);
  body.push(text(18, ly, 'right answer and file undamaged', `font-size="13.5" fill="${c.muted}"`));
  body.push(`<circle cx="${252}" cy="${ly - 5}" r="5" fill="none" stroke="${c.text}" stroke-width="1.6"/>`);
  body.push(text(264, ly, 'right answer, damage not counted', `font-size="13.5" fill="${c.muted}"`));
  // Gridlines every 25%
  const bottom = top + rows.length * rowH;
  for (const v of [0, 25, 50, 75, 100]) {
    body.push(`<line x1="${X(v)}" y1="${top}" x2="${X(v)}" y2="${bottom}" stroke="${c.rule}" stroke-width="1"/>`);
    body.push(text(X(v), bottom + 18, `${v}%`, `text-anchor="middle" font-size="12" fill="${c.faint}"`));
  }
  rows.forEach((r, i) => {
    const mid = top + i * rowH + rowH / 2;
    const ours = !!r.ours;
    const col = ours ? c.accent : c.other;
    body.push(text(0, mid + 5, r.label, `font-size="15" fill="${ours ? c.text : c.muted}"${ours ? ' font-weight="700"' : ''}`));
    body.push(`<line x1="${X(r.rightUndamaged)}" y1="${mid}" x2="${X(r.correct)}" y2="${mid}" stroke="${col}" stroke-width="3" stroke-opacity="0.45"/>`);
    body.push(`<circle cx="${X(r.correct)}" cy="${mid}" r="5.5" fill="none" stroke="${col}" stroke-width="2"/>`);
    body.push(`<circle cx="${X(r.rightUndamaged)}" cy="${mid}" r="7" fill="${col}"/>`);
    body.push(text(W, mid + 5, `${r.rightUndamaged}%`, `text-anchor="end" font-size="15" font-variant-numeric="tabular-nums" fill="${ours ? c.accent : c.muted}"${ours ? ' font-weight="700"' : ''}`));
  });
  const h = bottom + 58;
  body.push(text(0, h - 8, T.source, `font-size="12.5" fill="${c.faint}"`));
  return svg({
    id: 'agents',
    height: h,
    title: 'Agent tasks done right without damaging the file, per tool',
    desc: rows.map(r => `${r.label}: ${r.rightUndamaged}% right and undamaged, ${r.correct}% right`).join('; ') + '.',
    body
  });
}

const outputs = {
  'docs/assets/bench-intact-light.svg': intactChart(THEMES.light),
  'docs/assets/bench-intact-dark.svg': intactChart(THEMES.dark),
  'docs/assets/bench-agents-light.svg': agentsChart(THEMES.light),
  'docs/assets/bench-agents-dark.svg': agentsChart(THEMES.dark)
};

if (process.argv.includes('--check')) {
  let stale = 0;
  for (const [file, content] of Object.entries(outputs)) {
    let current = '';
    try {
      current = readFileSync(join(repo, file), 'utf8');
    } catch {}
    if (current !== content) {
      stale++;
      console.error(`OUT OF DATE: ${file} (run: node bench/charts/make-charts.mjs)`);
    }
  }
  console.log(`${Object.keys(outputs).length - stale}/${Object.keys(outputs).length} charts match site/src/numbers.json`);
  process.exit(stale ? 1 : 0);
}
for (const [file, content] of Object.entries(outputs)) {
  mkdirSync(dirname(join(repo, file)), { recursive: true });
  writeFileSync(join(repo, file), content);
  console.log(`wrote ${file}`);
}
