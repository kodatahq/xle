#!/usr/bin/env node
// Replays docs/assets/agent-demo.json (a real Claude Code run with the xle plugin) in a terminal,
// for agent-demo.tape. Text is printed verbatim; long results are cut to their first lines, as
// Claude Code does. Waits are shortened so the whole run fits in about 20 seconds.
import { readFileSync } from 'node:fs';

const run = JSON.parse(readFileSync(new URL('./agent-demo.json', import.meta.url), 'utf8'));
const COLS = Number(process.env.DEMO_COLS || 102);
const sleep = ms => new Promise(r => setTimeout(r, ms));
const out = s => process.stdout.write(s);
// Site palette, mapped by the tape's theme: 24-bit colours from site/src/styles.css (dark).
const C = { accent: '\x1b[38;2;45;212;191m', faint: '\x1b[38;2;125;137;135m', bold: '\x1b[1m', red: '\x1b[38;2;251;146;60m', reset: '\x1b[0m' };

function wrap(line, width) {
  const rows = [];
  while (line.length > width) {
    let cut = line.lastIndexOf(' ', width);
    if (cut <= 0) cut = width;
    rows.push(line.slice(0, cut));
    line = line.slice(cut).trimStart();
  }
  rows.push(line);
  return rows;
}
async function block(text, { prefix = '  ', first = prefix, color = '', max = Infinity, delay = 25 } = {}) {
  let lines = text.replace(/\s+$/, '').split('\n');
  let more = 0;
  if (lines.length > max) {
    more = lines.length - max;
    lines = lines.slice(0, max);
  }
  let i = 0;
  for (const l of lines)
    for (const r of wrap(l, COLS - prefix.length)) {
      out(`${i++ ? prefix : first}${color}${r}${C.reset}\n`);
      await sleep(delay);
    }
  if (more) out(`${prefix}${C.faint}… +${more} lines${C.reset}\n`);
}

// Markdown tables in a reply are shown as aligned columns, as Claude Code renders them.
function tables(text) {
  const lines = text.split('\n');
  const res = [];
  for (let i = 0; i < lines.length; ) {
    if (!lines[i].startsWith('|')) {
      res.push(lines[i++]);
      continue;
    }
    const rows = [];
    while (i < lines.length && lines[i].startsWith('|')) {
      if (!/^\|[-| :]+\|$/.test(lines[i])) rows.push(lines[i].slice(1, -1).split('|').map(c => c.trim()));
      i++;
    }
    const w = rows[0].map((_, k) => Math.max(...rows.map(r => r[k].length)));
    rows.forEach((r, j) => res.push(r.map((c, k) => c.padEnd(w[k])).join('   ').trimEnd() + (j === 0 ? '' : '')));
  }
  return res.join('\n');
}

const short = p => String(p).replace(/^.*\//, '');
function call(e) {
  if (e.name === 'Skill') return `Skill(${e.input.skill})`;
  const tool = e.name.replace(/^mcp__plugin_xle_xle__/, '');
  const args = [short(e.input.path)];
  if (e.input.range) args.push(e.input.range);
  if (e.input.out_path) args.push(`→ ${short(e.input.out_path)}`);
  return `xle · ${tool}(${args.join(', ')})`;
}
const MAX = { xlsx_open: 3, xlsx_read_range: 1, xlsx_diff: 99, xlsx_set_cells: 99, xlsx_save: 2 };

out('\x1b[2J\x1b[H');
await sleep(400);
out(`${C.faint}>${C.reset} `);
for (const ch of run.prompt) {
  out(ch);
  await sleep(22);
}
out('\n\n');
await sleep(500);

for (const e of run.events) {
  if (e.kind === 'say') {
    const final = e === run.events[run.events.length - 1];
    await block(tables(e.text.replace(/\*\*/g, '').replace(/`/g, '')), { first: `${C.bold}●${C.reset} `, delay: final ? 30 : 25 });
    out('\n');
    await sleep(final ? 0 : 350);
    continue;
  }
  out(`${C.accent}●${C.reset} ${C.bold}${call(e)}${C.reset}\n`);
  await sleep(300);
  const tool = e.name.replace(/^mcp__plugin_xle_xle__/, '');
  const res = e.error ? e.result.split('\n')[0] : e.result.replaceAll('/tmp/xle-demo/', '');
  await block(res, { prefix: '     ', first: `  ${C.faint}└${C.reset}  `, color: e.error ? C.red : C.faint, max: e.error ? 1 : MAX[tool] ?? 2 });
  out('\n');
  await sleep(e.error ? 150 : 250);
}
await sleep(5000);
