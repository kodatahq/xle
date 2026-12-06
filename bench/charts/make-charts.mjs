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
//   docs/assets/banner-{light,dark}.svg         README banner: mark, wordmark, headline
//   docs/assets/bench-intact-{light,dark}.svg   files left intact after a one-cell edit (README)
//   docs/assets/bench-agents-{light,dark}.svg   agent tasks right and undamaged, per tool (README)
//
// Type is JetBrains Mono, the landing site's font. GitHub shows repo SVGs as images, which cannot
// load web fonts, so text is drawn as outlines from bench/charts/jetbrains-mono-glyphs.json
// (written by make-glyphs.py): each glyph is defined once per file and placed with <use>.
// The <title> and <desc> of each SVG carry the text for screen readers.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const N = JSON.parse(readFileSync(join(repo, 'site/src/numbers.json'), 'utf8'));
const GLYPHS = JSON.parse(readFileSync(join(here, 'jetbrains-mono-glyphs.json'), 'utf8'));
const UPM = GLYPHS.unitsPerEm;
const ADVANCE = 0.6; // every JetBrains Mono glyph is 600/1000 em wide

// Same colours as the landing site (site/src/styles.css): one accent for xle, greys for the rest.
const THEMES = {
  light: { accent: '#0f766e', onAccent: '#ffffff', other: '#a3aeac', track: '#eef1f0', text: '#0b1211', muted: '#5b6664', faint: '#7c8785', rule: '#e1e6e4' },
  dark: { accent: '#2dd4bf', onAccent: '#04201d', other: '#5b6b68', track: '#1b2423', text: '#e6edf3', muted: '#9aa6a3', faint: '#7d8987', rule: '#222b2a' }
};
const W = 720;

const esc = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const num = v => String(Math.round(v * 1000) / 1000);
const width = (s, size, spacing = 0) => s.length * (size * ADVANCE + spacing) - spacing;

// Collects the glyphs a file uses; text() returns the <use> run, defs() the outlines.
function typesetter() {
  const used = new Map();
  return {
    text(x, y, s, { size, weight = 400, fill, anchor = 'start', spacing = 0 }) {
      s = String(s);
      const table = GLYPHS.weights[weight];
      if (!table) throw new Error(`no glyphs for weight ${weight}`);
      const w = width(s, size, spacing);
      const left = anchor === 'end' ? x - w : anchor === 'middle' ? x - w / 2 : x;
      const k = size / UPM;
      const step = UPM * ADVANCE + spacing / k;
      const uses = [];
      [...s].forEach((ch, i) => {
        if (ch === ' ') return;
        if (!table[ch]) throw new Error(`no glyph for ${JSON.stringify(ch)} in "${s}"`);
        const id = `g${weight}-${ch.codePointAt(0).toString(16)}`;
        used.set(id, table[ch][1]);
        uses.push(`<use href="#${id}"${i ? ` x="${num(i * step)}"` : ''}/>`);
      });
      return `<g transform="translate(${num(left)} ${num(y)}) scale(${num(k)})" fill="${fill}">${uses.join('')}</g>`;
    },
    defs() {
      const ids = [...used.keys()].sort();
      return `<defs>${ids.map(id => `<path id="${id}" d="${used.get(id)}"/>`).join('')}</defs>`;
    }
  };
}

function svg({ id, height, title, desc, body, t }) {
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${height}" width="${W}" height="${height}" role="img" aria-labelledby="${id}-t${desc ? ` ${id}-d` : ''}">`,
    `<title id="${id}-t">${esc(title)}</title>`,
    ...(desc ? [`<desc id="${id}-d">${esc(desc)}</desc>`] : []),
    t.defs(),
    ...body,
    '</svg>',
    ''
  ].join('\n');
}

// A footnote longer than the chart is split at its " · " separators.
function footnote(t, c, s, y) {
  const size = 12;
  const lines = [];
  let line = '';
  for (const part of s.split(' · ')) {
    const next = line ? `${line} · ${part}` : part;
    if (line && width(next, size) > W) {
      lines.push(line);
      line = part;
    } else line = next;
  }
  lines.push(line);
  return { height: lines.length * 18, body: lines.map((l, i) => t.text(0, y + i * 18, l, { size, fill: c.faint })) };
}

// Banner: the site's mark and wordmark, then the hero headline on two lines.
function banner(c) {
  const t = typesetter();
  const body = [
    `<rect x="0" y="6" width="44" height="44" rx="9.6" fill="${c.accent}"/>`,
    `<path d="M12.4 18.4l19.2 19.2M31.6 18.4L12.4 37.6" stroke="${c.onAccent}" stroke-width="4.4" stroke-linecap="round"/>`,
    t.text(56, 42, 'xle', { size: 38, weight: 800, fill: c.text, spacing: -1.2 }),
    t.text(0, 124, 'Give your agent', { size: 52, weight: 800, fill: c.text, spacing: -3 }),
    t.text(0, 182, 'Excel superpowers.', { size: 52, weight: 800, fill: c.accent, spacing: -3 })
  ];
  return svg({ id: 'banner', height: 200, title: 'xle: give your agent Excel superpowers.', body, t });
}

function header(t, c, title, sub) {
  return [t.text(0, 22, title, { size: 18, weight: 700, fill: c.text, spacing: -0.4 }), t.text(0, 46, sub, { size: 12.5, fill: c.muted })];
}
const labelWidth = (labels, size) => Math.ceil(Math.max(...labels.map(l => width(l, size)))) + 16;

// Chart 1: of 30 real files, how many each library leaves fully intact after a one-cell edit.
function intactChart(c) {
  const L = N.library;
  const rows = [...L.intact].sort((a, b) => b.n - a.n);
  const t = typesetter();
  const top = 72;
  const rowH = 34, barH = 18, valueW = 62;
  const labelW = labelWidth(rows.map(r => r.label ?? r.name), 14);
  const barW = W - labelW - valueW;
  const body = header(t, c, 'Files left fully intact after a one-cell edit', `${L.files} real-world workbooks, one cell changed and saved by each library`);
  rows.forEach((r, i) => {
    const y = top + i * rowH;
    const ours = !!r.ours;
    const w = Math.round((barW * r.n) / L.files);
    const mid = y + rowH / 2;
    body.push(t.text(0, mid + 5, r.label ?? r.name, { size: 14, weight: ours ? 700 : 400, fill: ours ? c.text : c.muted }));
    body.push(`<rect x="${labelW}" y="${mid - barH / 2}" width="${barW}" height="${barH}" rx="3" fill="${c.track}"/>`);
    if (w > 0) body.push(`<rect x="${labelW}" y="${mid - barH / 2}" width="${w}" height="${barH}" rx="3" fill="${ours ? c.accent : c.other}"/>`);
    body.push(t.text(W, mid + 5, `${r.n}/${L.files}`, { size: 14, weight: ours ? 800 : 400, fill: ours ? c.accent : c.muted, anchor: 'end' }));
  });
  const note = footnote(t, c, L.source, top + rows.length * rowH + 22);
  body.push(...note.body);
  const h = top + rows.length * rowH + note.height + 12;
  return svg({
    t,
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
  const t = typesetter();
  const top = 104, rowH = 40, valueW = 52;
  const labelW = labelWidth(rows.map(r => r.label), 14);
  const x0 = labelW + 8, x1 = W - valueW - 12;
  const X = v => x0 + ((x1 - x0) * v) / 100;
  const body = header(t, c, 'Agent tasks done right without damaging the file', `${T.tasks} hidden SpreadsheetBench Verified tasks, Claude Sonnet, same prompt, one tool per run`);
  // Legend
  const ly = 78;
  body.push(`<circle cx="${6}" cy="${ly - 5}" r="6" fill="${c.text}"/>`);
  const legend1 = 'right answer and file undamaged';
  const lx = 18 + Math.ceil(width(legend1, 12.5)) + 40;
  body.push(t.text(18, ly, legend1, { size: 12.5, fill: c.muted }));
  body.push(`<circle cx="${lx - 12}" cy="${ly - 5}" r="5" fill="none" stroke="${c.text}" stroke-width="1.6"/>`);
  body.push(t.text(lx, ly, 'right answer, damage not counted', { size: 12.5, fill: c.muted }));
  // Gridlines every 25%
  const bottom = top + rows.length * rowH;
  for (const v of [0, 25, 50, 75, 100]) {
    body.push(`<line x1="${X(v)}" y1="${top}" x2="${X(v)}" y2="${bottom}" stroke="${c.rule}" stroke-width="1"/>`);
    body.push(t.text(X(v), bottom + 18, `${v}%`, { size: 11.5, fill: c.faint, anchor: 'middle' }));
  }
  rows.forEach((r, i) => {
    const mid = top + i * rowH + rowH / 2;
    const ours = !!r.ours;
    const col = ours ? c.accent : c.other;
    body.push(t.text(0, mid + 5, r.label, { size: 14, weight: ours ? 700 : 400, fill: ours ? c.text : c.muted }));
    body.push(`<line x1="${X(r.rightUndamaged)}" y1="${mid}" x2="${X(r.correct)}" y2="${mid}" stroke="${col}" stroke-width="3" stroke-opacity="0.45"/>`);
    body.push(`<circle cx="${X(r.correct)}" cy="${mid}" r="5.5" fill="none" stroke="${col}" stroke-width="2"/>`);
    body.push(`<circle cx="${X(r.rightUndamaged)}" cy="${mid}" r="7" fill="${col}"/>`);
    body.push(t.text(W, mid + 5, `${r.rightUndamaged}%`, { size: 14, weight: ours ? 800 : 400, fill: ours ? c.accent : c.muted, anchor: 'end' }));
  });
  const note = footnote(t, c, T.source, bottom + 50);
  body.push(...note.body);
  const h = bottom + 40 + note.height;
  return svg({
    t,
    id: 'agents',
    height: h,
    title: 'Agent tasks done right without damaging the file, per tool',
    desc: rows.map(r => `${r.label}: ${r.rightUndamaged}% right and undamaged, ${r.correct}% right`).join('; ') + '.',
    body
  });
}

const outputs = {
  'docs/assets/banner-light.svg': banner(THEMES.light),
  'docs/assets/banner-dark.svg': banner(THEMES.dark),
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
