// Fails if a number on the site no longer matches the repo doc it was taken from.
// Each entry in src/numbers.json `evidence` names a file (relative to the repo root) and a quote
// that must still appear in it. Whitespace is normalised so table padding does not matter.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, '..', '..');
const data = JSON.parse(readFileSync(join(here, '..', 'src', 'numbers.json'), 'utf8'));
const norm = s => s.replace(/\s+/g, ' ').trim();

let failed = 0;
for (const { file, quote } of data.evidence) {
  const text = norm(readFileSync(join(repo, file), 'utf8'));
  if (!text.includes(norm(quote))) {
    failed++;
    console.error(`MISSING in ${file}: ${quote}`);
  }
}
console.log(`${data.evidence.length - failed}/${data.evidence.length} quotes found in their source docs`);
process.exit(failed ? 1 : 0);
