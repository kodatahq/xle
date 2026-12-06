// @ts-check
// Early-access sign-up endpoint: the logic behind /api/early-access (routed by worker/index.js).
//
// Plain JavaScript (checked with // @ts-check) so the tests run on Node without a build step;
// wrangler bundles it into the Worker at deploy time.
//
// Bindings (site/wrangler.jsonc + Worker secrets): DB (D1), TURNSTILE_SECRET (secret).
// Optional variables: REQUIRE_TURNSTILE ("true" closes the token-less API path),
// IP_HASH_SALT (salt for the stored IP hash).
// Until DB and TURNSTILE_SECRET exist, GET reports open:false and POST answers 503, and the
// page shows "Sign-ups open soon".

export const AGENT_STACKS = /** @type {const} */ (['claude-code', 'codex', 'chatgpt', 'custom', 'other']);

/** Free-text fields: name in the API -> max length. */
export const TEXT_FIELDS = /** @type {const} */ ({ name: 100, company: 100, role: 100, use_case: 500 });

export const EMAIL_MAX = 254;
export const BODY_MAX_BYTES = 8 * 1024;

/** Per-IP limits on POST attempts (any outcome counts). */
export const LIMITS = {
  windowMs: 60 * 60 * 1000,
  /** Attempts per window for any request. */
  perWindow: 10,
  /** Sign-ups per window without a Turnstile token (the agent/API path). */
  unverifiedPerWindow: 3,
  /** Attempt rows older than this are deleted. */
  keepMs: 24 * 60 * 60 * 1000
};

export const SITEVERIFY_URL = 'https://challenges.cloudflare.com/turnstile/v0/siteverify';

export const MESSAGES = {
  ok: "Thanks, you're on the list. We'll email you about xle early access.",
  closed: 'Sign-ups open soon.'
};

// Same statements as server/schema.sql (a test checks they produce the same tables).
const SCHEMA = [
  `CREATE TABLE IF NOT EXISTS early_access (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    email TEXT NOT NULL UNIQUE COLLATE NOCASE,
    name TEXT,
    company TEXT,
    role TEXT,
    use_case TEXT,
    agent_stack TEXT,
    source TEXT NOT NULL,
    verified INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
  )`,
  `CREATE TABLE IF NOT EXISTS early_access_attempts (
    ip_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL
  )`,
  `CREATE INDEX IF NOT EXISTS early_access_attempts_ip ON early_access_attempts (ip_hash, created_at)`
];

/**
 * @typedef {{ prepare(sql: string): any, batch(statements: any[]): Promise<any> }} D1Like
 * @typedef {{ DB?: D1Like, TURNSTILE_SECRET?: string, REQUIRE_TURNSTILE?: string, IP_HASH_SALT?: string }} Env
 * @typedef {{ fetch?: typeof fetch, now?: () => number }} Deps
 */

/** @type {WeakSet<object>} databases whose tables this isolate already created */
const ready = new WeakSet();

/** @param {D1Like} db */
export async function ensureSchema(db) {
  if (ready.has(db)) return;
  await db.batch(SCHEMA.map(sql => db.prepare(sql)));
  ready.add(db);
}

/** @param {Env} env */
export function isOpen(env) {
  return Boolean(env && env.DB && env.TURNSTILE_SECRET);
}

/**
 * @param {number} status
 * @param {unknown} body
 * @param {Record<string, string>} [headers]
 */
export function json(status, body, headers = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store', ...headers }
  });
}

/**
 * @param {number} status
 * @param {string} error
 * @param {string} message
 * @param {Record<string, string>} [fields]
 * @param {Record<string, string>} [headers]
 */
function fail(status, error, message, fields, headers) {
  return json(status, { ok: false, error, message, ...(fields ? { fields } : {}) }, headers);
}

/** GET: whether sign-ups are open, and how to sign up (for agents reading the endpoint). */
/** @param {Env} env */
export function describe(env) {
  return json(200, {
    open: isOpen(env),
    message: isOpen(env) ? 'POST JSON here to request xle early access.' : MESSAGES.closed,
    method: 'POST',
    content_type: 'application/json',
    fields: {
      email: 'required, your email address',
      name: `optional, up to ${TEXT_FIELDS.name} characters`,
      company: `optional, up to ${TEXT_FIELDS.company} characters`,
      role: `optional, up to ${TEXT_FIELDS.role} characters`,
      use_case: `optional, what you'd use xle for, up to ${TEXT_FIELDS.use_case} characters`,
      agent_stack: `optional, one of: ${AGENT_STACKS.join(', ')}`,
      turnstile_token: 'Turnstile token from the form on the page; leave it out when an agent signs up through the API'
    },
    example: { email: 'you@example.com', name: 'Ada', agent_stack: 'claude-code', use_case: 'Monthly reporting workbooks' },
    privacy: 'We store what you send plus a hashed IP for rate limiting, and use it only to contact you about xle.'
  });
}

/** Lower-cases and maps human labels ("Claude Code", "ChatGPT") to the stored values. */
/** @param {string} raw */
export function normaliseStack(raw) {
  const s = raw.trim().toLowerCase().replace(/[\s_]+/g, '-');
  if (!s) return '';
  if (s === 'claude' || s === 'claudecode') return 'claude-code';
  if (s === 'openai-codex') return 'codex';
  if (s === 'chat-gpt') return 'chatgpt';
  return s;
}

const EMAIL_RE = /^[^\s@<>()[\]\\,;:"]+@[^\s@<>()[\]\\,;:"]+\.[^\s@<>()[\]\\,;:"]{2,}$/;

/**
 * Validates a submission. Returns the cleaned record or field errors.
 * @param {Record<string, unknown>} input
 */
export function validate(input) {
  /** @type {Record<string, string>} */
  const errors = {};
  const str = (/** @type {unknown} */ v) => (typeof v === 'string' ? v : v == null ? '' : String(v));

  const email = str(input.email).trim().toLowerCase();
  if (!email) errors.email = 'Enter your email address.';
  else if (email.length > EMAIL_MAX || !EMAIL_RE.test(email)) errors.email = 'Enter a valid email address, like you@example.com.';

  /** @type {Record<string, string | null>} */
  const text = {};
  for (const [field, max] of Object.entries(TEXT_FIELDS)) {
    // Collapse whitespace runs and drop control characters.
    const v = str(input[field]).replace(/[\u0000-\u001f\u007f]+/g, ' ').replace(/\s+/g, ' ').trim();
    if (v.length > max) errors[field] = `Keep this under ${max} characters.`;
    text[field] = v || null;
  }

  const stack = normaliseStack(str(input.agent_stack));
  if (stack && !(/** @type {readonly string[]} */ (AGENT_STACKS).includes(stack))) {
    errors.agent_stack = `Choose one of: ${AGENT_STACKS.join(', ')}.`;
  }

  if (Object.keys(errors).length) return { ok: /** @type {const} */ (false), errors };
  return {
    ok: /** @type {const} */ (true),
    value: { email, name: text.name, company: text.company, role: text.role, use_case: text.use_case, agent_stack: stack || null }
  };
}

/** @param {Request} request */
async function readBody(request) {
  const declared = Number(request.headers.get('content-length') || 0);
  if (declared > BODY_MAX_BYTES) return { tooLarge: true };
  const raw = await request.text();
  if (new TextEncoder().encode(raw).length > BODY_MAX_BYTES) return { tooLarge: true };

  const type = (request.headers.get('content-type') || '').toLowerCase();
  // `curl -d '{...}'` labels a JSON body as urlencoded; treat a body that starts with { as JSON.
  const looksJson = raw.trimStart().startsWith('{');
  if (type.includes('application/x-www-form-urlencoded') && !looksJson) {
    return { data: Object.fromEntries(new URLSearchParams(raw)) };
  }
  if (type.includes('multipart/form-data')) {
    const form = await new Response(raw, { headers: { 'content-type': type } }).formData();
    /** @type {Record<string, string>} */
    const data = {};
    form.forEach((v, k) => {
      if (typeof v === 'string') data[k] = v;
    });
    return { data };
  }
  // Default: JSON, so `curl -d '{"email":...}'` works without a content-type header.
  try {
    const data = JSON.parse(raw);
    if (!data || typeof data !== 'object' || Array.isArray(data)) return { bad: true };
    return { data };
  } catch {
    return { bad: true };
  }
}

/**
 * @param {string} ip
 * @param {string} salt
 */
async function hashIp(ip, salt) {
  const bytes = new TextEncoder().encode(`${salt}:${ip}`);
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  return [...new Uint8Array(digest)].map(b => b.toString(16).padStart(2, '0')).join('');
}

/**
 * @param {string} token
 * @param {string} secret
 * @param {string} ip
 * @param {typeof fetch} fetchImpl
 */
async function verifyTurnstile(token, secret, ip, fetchImpl) {
  try {
    const body = new URLSearchParams({ secret, response: token });
    if (ip) body.set('remoteip', ip);
    const res = await fetchImpl(SITEVERIFY_URL, { method: 'POST', body });
    const out = /** @type {{ success?: boolean }} */ (await res.json());
    return out.success === true;
  } catch {
    return false;
  }
}

/**
 * POST: validate, check Turnstile, rate-limit per IP, store (deduped by email).
 * @param {Request} request
 * @param {Env} env
 * @param {Deps} [deps]
 */
export async function handlePost(request, env, deps = {}) {
  const fetchImpl = deps.fetch || fetch;
  const now = deps.now ? deps.now() : Date.now();

  if (!isOpen(env) || !env.DB || !env.TURNSTILE_SECRET) {
    return fail(503, 'not_open', MESSAGES.closed);
  }
  const db = env.DB;

  const body = await readBody(request);
  if (body.tooLarge) return fail(413, 'too_large', 'That request is too large.');
  if (body.bad || !body.data) return fail(400, 'bad_request', 'Send a JSON object, for example {"email": "you@example.com"}.');
  const data = /** @type {Record<string, unknown>} */ (body.data);

  // Honeypot: a hidden field people never fill. Answer as if it worked, store nothing.
  if (typeof data.website === 'string' && data.website.trim() !== '') return json(200, { ok: true, message: MESSAGES.ok });

  await ensureSchema(db);

  const ip = request.headers.get('cf-connecting-ip') || '';
  const ipHash = await hashIp(ip || 'unknown', env.IP_HASH_SALT || 'xle-early-access');
  const since = now - LIMITS.windowMs;

  // Count, record this attempt, and prune old rows in one round trip.
  const [countRes] = await db.batch([
    db.prepare('SELECT COUNT(*) AS n FROM early_access_attempts WHERE ip_hash = ?1 AND created_at > ?2').bind(ipHash, since),
    db.prepare('INSERT INTO early_access_attempts (ip_hash, created_at) VALUES (?1, ?2)').bind(ipHash, now),
    db.prepare('DELETE FROM early_access_attempts WHERE created_at < ?1').bind(now - LIMITS.keepMs)
  ]);
  const previous = Number(countRes?.results?.[0]?.n ?? 0);
  const retryAfter = { 'retry-after': String(Math.ceil(LIMITS.windowMs / 1000)) };
  if (previous >= LIMITS.perWindow) {
    return fail(429, 'rate_limited', 'Too many attempts from your network. Try again in an hour.', undefined, retryAfter);
  }

  const checked = validate(data);
  if (!checked.ok) return fail(400, 'invalid', 'Check the highlighted fields.', checked.errors);

  const tokenRaw = data.turnstile_token ?? data['cf-turnstile-response'];
  const token = typeof tokenRaw === 'string' ? tokenRaw.trim() : '';
  let verified = false;
  if (token) {
    verified = await verifyTurnstile(token, env.TURNSTILE_SECRET, ip, fetchImpl);
    if (!verified) return fail(400, 'turnstile_failed', 'The verification check failed. Reload the page and try again.');
  } else if (env.REQUIRE_TURNSTILE === 'true') {
    return fail(400, 'turnstile_required', 'Complete the verification check on the page, then send the form again.');
  } else if (previous >= LIMITS.unverifiedPerWindow) {
    // Token-less (agent/API) sign-ups get a tighter limit.
    return fail(429, 'rate_limited', 'Too many sign-ups from your network. Try again in an hour.', undefined, retryAfter);
  }

  const v = checked.value;
  await db
    .prepare(
      `INSERT INTO early_access (email, name, company, role, use_case, agent_stack, source, verified, created_at)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
       ON CONFLICT (email) DO NOTHING`
    )
    .bind(v.email, v.name, v.company, v.role, v.use_case, v.agent_stack, verified ? 'form' : 'api', verified ? 1 : 0, new Date(now).toISOString())
    .run();

  // Same answer for a new and an existing address, so the endpoint does not reveal who signed up.
  return json(200, { ok: true, message: MESSAGES.ok });
}
