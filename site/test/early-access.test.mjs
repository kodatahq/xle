// Tests for the early-access Worker (/api/early-access) against a real local D1 (Miniflare via wrangler).
// Run: npm test
import { after, before, beforeEach, describe as group, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { getPlatformProxy } from 'wrangler';
import { AGENT_STACKS, LIMITS, MESSAGES, SITEVERIFY_URL, ensureSchema, handlePost, validate } from '../server/early-access.js';
import worker, { handle } from '../worker/index.js';

const SECRET = 'test-secret';
const GOOD_TOKEN = 'good-token';

let proxy;
let db;

before(async () => {
  proxy = await getPlatformProxy({ configPath: new URL('./wrangler.test.jsonc', import.meta.url).pathname, persist: false });
  db = proxy.env.DB;
  await ensureSchema(db);
});
after(async () => proxy?.dispose());
beforeEach(async () => {
  await db.batch([db.prepare('DELETE FROM early_access'), db.prepare('DELETE FROM early_access_attempts')]);
});

/** Fake Turnstile siteverify: only GOOD_TOKEN with SECRET passes. Records calls. */
function turnstile() {
  const calls = [];
  const fetch = async (url, init) => {
    assert.equal(url, SITEVERIFY_URL);
    const body = new URLSearchParams(init.body);
    calls.push(Object.fromEntries(body));
    const success = body.get('secret') === SECRET && body.get('response') === GOOD_TOKEN;
    return new Response(JSON.stringify({ success }), { headers: { 'content-type': 'application/json' } });
  };
  return { fetch, calls };
}

const env = (extra = {}) => ({ DB: db, TURNSTILE_SECRET: SECRET, ...extra });

function post(body, { ip = '203.0.113.7', type = 'application/json' } = {}) {
  const payload = typeof body === 'string' ? body : type.includes('json') ? JSON.stringify(body) : new URLSearchParams(body).toString();
  return new Request('https://xle.mrpt.dev/api/early-access', {
    method: 'POST',
    headers: { 'content-type': type, 'cf-connecting-ip': ip },
    body: payload
  });
}

async function rows() {
  const { results } = await db.prepare('SELECT * FROM early_access ORDER BY id').all();
  return results;
}

group('validation', () => {
  test('requires an email', () => {
    const r = validate({});
    assert.equal(r.ok, false);
    assert.match(r.errors.email, /Enter your email/);
  });

  test('rejects malformed emails', () => {
    for (const email of ['nope', 'a@b', 'a b@c.io', '<a@b.io>', 'a@b.c', `${'x'.repeat(250)}@b.io`]) {
      assert.equal(validate({ email }).ok, false, email);
    }
  });

  test('normalises email, trims text, maps stack labels', () => {
    const r = validate({ email: '  Ada@Example.COM ', name: '  Ada\n Lovelace ', agent_stack: 'Claude Code', company: '' });
    assert.equal(r.ok, true);
    assert.deepEqual(r.value, {
      email: 'ada@example.com',
      name: 'Ada Lovelace',
      company: null,
      role: null,
      use_case: null,
      agent_stack: 'claude-code'
    });
    for (const s of AGENT_STACKS) assert.equal(validate({ email: 'a@b.io', agent_stack: s }).value.agent_stack, s);
    assert.equal(validate({ email: 'a@b.io', agent_stack: 'ChatGPT' }).value.agent_stack, 'chatgpt');
  });

  test('rejects unknown stacks and over-long fields', () => {
    const r = validate({ email: 'a@b.io', agent_stack: 'cursor-but-fake', use_case: 'x'.repeat(501), name: 'n'.repeat(101) });
    assert.equal(r.ok, false);
    assert.deepEqual(Object.keys(r.errors).sort(), ['agent_stack', 'name', 'use_case']);
  });
});

group('POST /api/early-access', () => {
  test('browser form with a valid Turnstile token is stored as verified', async () => {
    const t = turnstile();
    const res = await handlePost(
      post({ email: 'Ada@Example.com', name: 'Ada', company: 'Analytical', role: 'CTO', use_case: 'Board packs', agent_stack: 'codex', turnstile_token: GOOD_TOKEN }),
      env(),
      { fetch: t.fetch }
    );
    assert.equal(res.status, 200);
    assert.deepEqual(await res.json(), { ok: true, message: MESSAGES.ok });
    assert.equal(t.calls.length, 1);
    assert.equal(t.calls[0].remoteip, '203.0.113.7');
    const [row] = await rows();
    assert.equal(row.email, 'ada@example.com');
    assert.equal(row.agent_stack, 'codex');
    assert.equal(row.source, 'form');
    assert.equal(row.verified, 1);
    assert.match(row.created_at, /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z$/);
  });

  test('dedupes by email, case-insensitively, and answers the same way', async () => {
    const t = turnstile();
    const a = await handlePost(post({ email: 'dup@example.com', name: 'First', turnstile_token: GOOD_TOKEN }), env(), t);
    const b = await handlePost(post({ email: 'DUP@example.com', name: 'Second', turnstile_token: GOOD_TOKEN }, { ip: '198.51.100.2' }), env(), t);
    assert.equal(a.status, 200);
    assert.equal(b.status, 200);
    assert.deepEqual(await a.json(), await b.json());
    const all = await rows();
    assert.equal(all.length, 1);
    assert.equal(all[0].name, 'First');
  });

  test('a failed Turnstile check is rejected and nothing is stored', async () => {
    const res = await handlePost(post({ email: 'bot@example.com', turnstile_token: 'forged' }), env(), turnstile());
    assert.equal(res.status, 400);
    assert.equal((await res.json()).error, 'turnstile_failed');
    assert.equal((await rows()).length, 0);
  });

  test('agents can sign up with plain JSON (no token): stored as unverified api', async () => {
    const t = turnstile();
    const res = await handlePost(post({ email: 'agent@example.com', agent_stack: 'custom' }), env(), t);
    assert.equal(res.status, 200);
    assert.equal(t.calls.length, 0);
    const [row] = await rows();
    assert.equal(row.source, 'api');
    assert.equal(row.verified, 0);
  });

  test('REQUIRE_TURNSTILE=true closes the token-less path', async () => {
    const res = await handlePost(post({ email: 'agent@example.com' }), env({ REQUIRE_TURNSTILE: 'true' }), turnstile());
    assert.equal(res.status, 400);
    assert.equal((await res.json()).error, 'turnstile_required');
    assert.equal((await rows()).length, 0);
  });

  test('invalid input returns field errors and stores nothing', async () => {
    const res = await handlePost(post({ email: 'nope', agent_stack: 'zzz', turnstile_token: GOOD_TOKEN }), env(), turnstile());
    assert.equal(res.status, 400);
    const body = await res.json();
    assert.equal(body.error, 'invalid');
    assert.deepEqual(Object.keys(body.fields).sort(), ['agent_stack', 'email']);
    assert.equal((await rows()).length, 0);
  });

  test('accepts urlencoded form posts (cf-turnstile-response field)', async () => {
    const res = await handlePost(
      post({ email: 'form@example.com', 'cf-turnstile-response': GOOD_TOKEN }, { type: 'application/x-www-form-urlencoded' }),
      env(),
      turnstile()
    );
    assert.equal(res.status, 200);
    assert.equal((await rows())[0].verified, 1);
  });

  test('JSON sent with curl -d (labelled urlencoded) is read as JSON', async () => {
    const res = await handlePost(post('{"email":"curl@example.com"}', { type: 'application/x-www-form-urlencoded' }), env(), turnstile());
    assert.equal(res.status, 200);
    assert.equal((await rows())[0].email, 'curl@example.com');
  });

  test('bad JSON and oversized bodies are rejected', async () => {
    assert.equal((await handlePost(post('{not json'), env(), turnstile())).status, 400);
    assert.equal((await handlePost(post('[1,2]'), env(), turnstile())).status, 400);
    const big = await handlePost(post({ email: 'a@b.io', use_case: 'x'.repeat(9000) }), env(), turnstile());
    assert.equal(big.status, 413);
  });

  test('honeypot submissions get a success answer but are not stored', async () => {
    const res = await handlePost(post({ email: 'bot@example.com', website: 'http://spam', turnstile_token: GOOD_TOKEN }), env(), turnstile());
    assert.equal(res.status, 200);
    assert.equal((await rows()).length, 0);
  });

  test('rate-limits per IP, and token-less sign-ups sooner', async () => {
    const t = turnstile();
    let now = 1_800_000_000_000;
    const deps = { fetch: t.fetch, now: () => now };

    // Token-less: the first LIMITS.unverifiedPerWindow pass, the next is limited.
    for (let i = 0; i < LIMITS.unverifiedPerWindow; i++) {
      assert.equal((await handlePost(post({ email: `api${i}@example.com` }, { ip: '192.0.2.1' }), env(), deps)).status, 200);
    }
    const limited = await handlePost(post({ email: 'api-x@example.com' }, { ip: '192.0.2.1' }), env(), deps);
    assert.equal(limited.status, 429);
    assert.ok(limited.headers.get('retry-after'));

    // Same IP with Turnstile tokens: allowed up to LIMITS.perWindow attempts in total.
    const used = LIMITS.unverifiedPerWindow + 1;
    for (let i = used; i < LIMITS.perWindow; i++) {
      assert.equal((await handlePost(post({ email: `f${i}@example.com`, turnstile_token: GOOD_TOKEN }, { ip: '192.0.2.1' }), env(), deps)).status, 200);
    }
    const over = await handlePost(post({ email: 'f-x@example.com', turnstile_token: GOOD_TOKEN }, { ip: '192.0.2.1' }), env(), deps);
    assert.equal(over.status, 429);

    // Another IP is unaffected.
    assert.equal((await handlePost(post({ email: 'other@example.com' }, { ip: '192.0.2.99' }), env(), deps)).status, 200);

    // After the window, the first IP can sign up again; old attempt rows get pruned.
    now += LIMITS.keepMs + 1;
    assert.equal((await handlePost(post({ email: 'later@example.com' }, { ip: '192.0.2.1' }), env(), deps)).status, 200);
    const { results } = await db.prepare('SELECT COUNT(*) AS n FROM early_access_attempts').all();
    assert.equal(results[0].n, 1);
  });

  test('stores a salted hash of the IP, never the IP', async () => {
    await handlePost(post({ email: 'h@example.com' }, { ip: '203.0.113.50' }), env(), turnstile());
    const { results } = await db.prepare('SELECT ip_hash FROM early_access_attempts').all();
    assert.match(results[0].ip_hash, /^[0-9a-f]{64}$/);
    assert.ok(!results[0].ip_hash.includes('203.0.113.50'));
  });
});

group('not set up yet (no DB or TURNSTILE_SECRET)', () => {
  for (const [label, e] of [
    ['no bindings', {}],
    ['DB only', { DB: 'x' }],
    ['secret only', { TURNSTILE_SECRET: 's' }]
  ]) {
    test(`${label}: GET says closed, POST answers 503 "sign-ups open soon"`, async () => {
      const g = await worker.fetch(new Request('https://xle.mrpt.dev/api/early-access'), e);
      assert.equal(g.status, 200);
      const info = await g.json();
      assert.equal(info.open, false);
      assert.equal(info.message, MESSAGES.closed);

      const p = await worker.fetch(post({ email: 'a@b.io' }), e);
      assert.equal(p.status, 503);
      assert.deepEqual(await p.json(), { ok: false, error: 'not_open', message: MESSAGES.closed });
    });
  }

  test('GET says open once both exist, and documents the fields for agents', async () => {
    const info = await (await worker.fetch(new Request('https://xle.mrpt.dev/api/early-access'), env())).json();
    assert.equal(info.open, true);
    assert.ok(info.fields.email.startsWith('required'));
    assert.ok(AGENT_STACKS.every(s => info.fields.agent_stack.includes(s)));
  });
});

group('worker routing', () => {
  const assets = { fetch: async req => new Response(`asset:${new URL(req.url).pathname}`) };

  test('POST through the worker stores a sign-up', async () => {
    const res = await handle(post({ email: 'routed@example.com', turnstile_token: GOOD_TOKEN }), { ...env(), ASSETS: assets }, turnstile());
    assert.equal(res.status, 200);
    assert.equal((await rows())[0].email, 'routed@example.com');
  });

  test('other methods get 405, unknown /api paths 404, everything else goes to the assets', async () => {
    const e = { ...env(), ASSETS: assets };
    const put = await handle(new Request('https://xle.mrpt.dev/api/early-access', { method: 'PUT' }), e);
    assert.equal(put.status, 405);
    assert.equal(put.headers.get('allow'), 'GET, POST, OPTIONS');
    assert.equal((await handle(new Request('https://xle.mrpt.dev/api/nope'), e)).status, 404);
    assert.equal(await (await handle(new Request('https://xle.mrpt.dev/index.html'), e)).text(), 'asset:/index.html');
  });

  test('an unexpected error answers 500 JSON, not a crash', async () => {
    const broken = { prepare() { throw new Error('boom'); }, batch() { throw new Error('boom'); } };
    const res = await handle(post({ email: 'x@example.com' }), { DB: broken, TURNSTILE_SECRET: SECRET }, turnstile());
    assert.equal(res.status, 500);
    assert.equal((await res.json()).error, 'server_error');
  });
});

group('schema', () => {
  test('server/schema.sql and the built-in schema create the same tables', async () => {
    const sql = await readFile(new URL('../server/schema.sql', import.meta.url), 'utf8');
    const statements = sql
      .split('\n')
      .map(l => l.replace(/--.*$/, ''))
      .join('\n')
      .split(';')
      .map(s => s.trim())
      .filter(Boolean);
    const describeTables = async () => {
      const out = {};
      for (const t of ['early_access', 'early_access_attempts']) {
        out[t] = (await db.prepare(`PRAGMA table_info(${t})`).all()).results.map(c => [c.name, c.type, c.notnull, c.dflt_value, c.pk]);
      }
      out.indexes = (await db.prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name NOT LIKE 'sqlite_%' ORDER BY name").all()).results;
      return out;
    };
    const builtIn = await describeTables();
    await db.batch([db.prepare('DROP TABLE early_access'), db.prepare('DROP TABLE early_access_attempts')]);
    await db.batch(statements.map(s => db.prepare(s)));
    assert.deepEqual(await describeTables(), builtIn);
  });
});
