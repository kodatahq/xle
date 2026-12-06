-- Early-access sign-ups for the xle landing page (Cloudflare D1, binding DB).
-- Run once on the remote database:
--   npx wrangler d1 execute xle-early-access --remote --file=server/schema.sql
-- Safe to run again: every statement is IF NOT EXISTS. The function also creates
-- these tables on first use, so a missed step does not lose sign-ups.

CREATE TABLE IF NOT EXISTS early_access (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  email       TEXT    NOT NULL UNIQUE COLLATE NOCASE, -- stored lower-case; one row per address
  name        TEXT,
  company     TEXT,
  role        TEXT,
  use_case    TEXT,                                   -- "what you'd use xle for"
  agent_stack TEXT,                                   -- claude-code | codex | chatgpt | custom | other
  source      TEXT    NOT NULL,                       -- form (browser, Turnstile passed) | api (no Turnstile token)
  verified    INTEGER NOT NULL DEFAULT 0,             -- 1 when the Turnstile check passed
  created_at  TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) -- UTC, ISO 8601
);

-- One row per POST, for the per-IP rate limit. Holds a salted SHA-256 of the IP, never the IP.
-- Rows older than a day are deleted by the function.
CREATE TABLE IF NOT EXISTS early_access_attempts (
  ip_hash    TEXT    NOT NULL,
  created_at INTEGER NOT NULL -- Unix time in milliseconds
);

CREATE INDEX IF NOT EXISTS early_access_attempts_ip ON early_access_attempts (ip_hash, created_at);
