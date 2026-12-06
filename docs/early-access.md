# Early-access sign-ups (Cloudflare Worker + D1 + Turnstile)

The landing page (`site/`) is deployed as the Cloudflare **Worker `xlsx-engine`** with static
assets, by Workers Builds (Git integration on `main`). The Worker serves the built page from
`site/dist` and answers one API route, `/api/early-access`. That route validates the input, checks
Cloudflare Turnstile, rate-limits per IP and stores one row per email address in a Cloudflare D1
database. Everything here is on Cloudflare's free plan: static asset requests are free and
unlimited, only `/api/*` runs Worker code (100,000 requests/day free), and D1 and Turnstile are
free. No third-party form service is used.

Until the steps below are done, the page shows **"Sign-ups open soon."** in place of the form, and
the endpoint answers `503 {"error": "not_open"}`. Nothing breaks, and nothing is collected.

| Piece | Where |
| --- | --- |
| Worker config | `site/wrangler.jsonc` (deployed); `site/wrangler.local.jsonc` (local dev only) |
| Worker entry (routing) | `site/worker/index.js` |
| Sign-up logic | `site/server/early-access.js` |
| Database schema | `site/server/schema.sql` |
| Form | `site/src/components/EarlyAccessForm.tsx` |
| Turnstile site key (public) | `SITE_KEY` in `site/src/config.ts` |
| Tests | `site/test/early-access.test.mjs` (`npm test`) |

## Owner setup (one time)

Do the steps in order. Steps 2 and 4 need a small PR (the D1 ID and the Turnstile site key). After
that PR is merged, Workers Builds deploys the new version.

### 1. Workers Builds settings

Workers & Pages > **xlsx-engine** > Settings > **Build** > edit:

| Setting | Value |
| --- | --- |
| Git repository / branch | `kodatahq/xle`, `main` |
| Root directory | `site` |
| Build command | `npm ci && npm run build` |
| Deploy command | `npx wrangler deploy` (the default) |
| Non-production branch builds | Off, or keep the default command (`npx wrangler versions upload`). Preview URLs are off in `wrangler.jsonc`, so branch versions are not reachable. |
| Build variables | `NODE_VERSION` = `22` (any version 20.3 or later works) |

Set these **before** merging the PR that adds `site/wrangler.jsonc`. With the root directory left at
the repo root, Workers Builds does not find the config and deploys the wrong files; that is how
the raw `site/index.html` (unbuilt source, a blank page) went live once.

Why: Workers Builds runs the build and deploy commands in the root directory, and the root
directory must hold the Wrangler config (`site/wrangler.jsonc`). The Worker name in the dashboard
must match `"name"` in that file (`xlsx-engine`), or the build fails. `npx wrangler deploy` uses the
Wrangler version pinned in `site/package.json` (4.86.0).

### 2. Create the D1 database and its tables

1. Storage & Databases > **D1 SQL Database** > Create database.
   Name: `xle-early-access`. Location: automatic. Create.
2. Copy the database's **ID** (shown on its page, or from `npx wrangler d1 list`) into the
   `d1_databases` block of `site/wrangler.jsonc` (done: `xle-early-access` is
   `00000000-0000-0000-0000-000000000000`):

   ```jsonc
   "d1_databases": [
     { "binding": "DB", "database_name": "xle-early-access", "database_id": "<the ID>" }
   ],
   ```

   The `DB` binding lives in `wrangler.jsonc`, not in the dashboard: `wrangler deploy` sets the
   Worker's bindings from that file, so a binding added only in the dashboard disappears on the
   next deploy.
3. Open the database > **Console**. Paste the whole of `site/server/schema.sql` and run it.
   It creates `early_access` (the sign-ups) and `early_access_attempts` (rate-limit counters).
   Or from a terminal in `site/`:

   ```sh
   npx wrangler d1 execute xle-early-access --remote --file=server/schema.sql
   ```

   The Worker also creates these tables on first use if they are missing, and running the file
   twice is safe.

### 3. Create the Turnstile widget

1. Dashboard sidebar > **Turnstile** > Add widget.
2. Widget name: `xle early access`. Hostname: `xle.mrpt.dev`.
   (Local dev uses Cloudflare's test keys, so `localhost` is not needed.)
3. Widget mode: **Managed**. Pre-clearance: No. Create.
4. Copy the **Site key** and the **Secret key**.

### 4. Site key in the code, secret on the Worker

1. Put the site key in `site/src/config.ts` and merge it to `main` (same PR as the D1 ID is fine):

   ```ts
   const SITE_KEY = '0x4AAAA...';
   ```

   The site key is public by design (it is in the page). Alternative without a code change: a
   Workers Builds **build variable** `VITE_TURNSTILE_SITE_KEY` (Settings > Build > Build
   variables) with the site key.
2. Workers & Pages > **xlsx-engine** > Settings > **Variables and Secrets** > Add.
   Type: **Secret**. Name: `TURNSTILE_SECRET`. Value: the Turnstile secret key. Deploy.
   Or from a terminal in `site/`: `npx wrangler secret put TURNSTILE_SECRET`.
   Secrets are kept across `wrangler deploy`; do not add a `vars` entry with the same name in
   `wrangler.jsonc` (that would replace the secret).
3. Optional:
   - `IP_HASH_SALT` (Secret): any long random string. It salts the stored IP hash; without it a
     fixed salt is used.
   - `REQUIRE_TURNSTILE` = `"true"`: closes the token-less API path (see "Agents" below). Add it
     under `"vars"` in `site/wrangler.jsonc`. Plain-text variables set only in the dashboard are
     replaced by the next `wrangler deploy`.

### 5. Custom domain

`site/wrangler.jsonc` declares the custom domain, so every deploy keeps it:

```jsonc
"routes": [{ "pattern": "xle.mrpt.dev", "custom_domain": true }],
"workers_dev": false,
"preview_urls": false,
```

There is no `*.workers.dev` URL and no preview URL; the site is served only on `xle.mrpt.dev`. The
`mrpt.dev` zone must be active in the same Cloudflare account. If the domain was added in the
dashboard (Settings > Domains & Routes), the config simply matches it.

### 6. Check

```sh
curl -s https://xle.mrpt.dev/api/early-access | jq .open   # true once DB + TURNSTILE_SECRET are live
```

Open https://xle.mrpt.dev/#early-access. The form shows the Turnstile check once the site key is
deployed too. Send a test sign-up with your own address, check it arrived (next section), and
delete it if you like.

## Viewing and exporting sign-ups

**Dashboard:** Storage & Databases > D1 SQL Database > `xle-early-access` > Console:

```sql
SELECT created_at, email, name, company, role, agent_stack, use_case, source, verified
FROM early_access
ORDER BY created_at DESC;
```

`source` is `form` (browser, Turnstile passed, `verified = 1`) or `api` (agent sign-up without a
Turnstile token, `verified = 0`). `created_at` is UTC.

**Terminal** (from `site/`, logged in with `npx wrangler login`):

```sh
# Latest 50 as a table
npx wrangler d1 execute xle-early-access --remote \
  --command "SELECT created_at, email, name, company, agent_stack FROM early_access ORDER BY created_at DESC LIMIT 50"

# CSV export
npx wrangler d1 execute xle-early-access --remote --json \
  --command "SELECT created_at, email, name, company, role, agent_stack, use_case, source, verified FROM early_access ORDER BY created_at" \
  | jq -r '.[0].results | (.[0] | keys_unsorted) as $k | ($k | @csv), (.[] | [.[$k[]]] | @csv)' > signups.csv

# Full SQL dump of the table (backup)
npx wrangler d1 export xle-early-access --remote --table early_access --output early_access.sql
```

**Delete someone's data** (on request): run `DELETE FROM early_access WHERE email = 'person@example.com';`
in the Console. Rate-limit rows hold only a salted IP hash and are deleted after 24 hours.

## How the endpoint works

`GET /api/early-access` returns `{"open": true|false, "fields": {...}, "example": {...}}`. The page
calls it on load and shows the form only when `open` is true and a site key is configured.

`POST /api/early-access` accepts JSON (also urlencoded or multipart form bodies):

| Field | Rule |
| --- | --- |
| `email` | required, a valid address, max 254 chars; stored lower-case; one row per address |
| `name`, `company`, `role` | optional, max 100 chars each |
| `use_case` | optional, max 500 chars ("what you'd use xle for") |
| `agent_stack` | optional: `claude-code`, `codex`, `chatgpt`, `custom` or `other` ("Claude Code" etc. accepted) |
| `turnstile_token` | Turnstile token from the page widget (`cf-turnstile-response` also accepted) |

Answers:
- `200 {"ok": true, "message": ...}`, for a new **and** an already-registered email. The endpoint
  does not reveal who signed up, and the first sign-up's details are kept.
- Errors:
  - `400 invalid` (with `fields`), `400 turnstile_failed`, `400 turnstile_required`
  - `413 too_large` (body over 8 KB)
  - `429 rate_limited` (with `Retry-After`)
  - `503 not_open`
  - `405` for other methods, `404` for other `/api/*` paths

Abuse controls:
- Turnstile, verified server-side against `challenges.cloudflare.com/turnstile/v0/siteverify`.
- Per-IP limit: 10 POSTs per hour per IP, any outcome. IPs are stored only as a salted SHA-256.
- A hidden honeypot field: bots that fill it get a success answer, and nothing is stored.

### Agents

An agent can sign up without the browser widget:

```sh
curl -s https://xle.mrpt.dev/api/early-access \
  -H 'content-type: application/json' \
  -d '{"email": "you@example.com", "name": "Ada", "agent_stack": "claude-code", "use_case": "Monthly reporting workbooks"}'
```

Token-less sign-ups are stored with `source = 'api'` and `verified = 0`, and get a tighter limit
(3 per hour per IP). Set `REQUIRE_TURNSTILE` to `"true"` (step 4) to turn this path off.

## Local development

```sh
cd site
npm ci
npm run dev:worker  # builds with Turnstile test keys, runs the Worker + a local D1 on http://localhost:8787
npm test            # Worker tests against a local D1 (validation, dedupe, Turnstile, rate limit, routing)
```

`dev:worker` runs `wrangler dev -c wrangler.local.jsonc` (same Worker, no routes) with:
- a local D1 for the `DB` binding, stored in `site/.wrangler/` (git-ignored);
- Cloudflare's public Turnstile test keys, which always pass: `.env.localdev` holds the site key,
  and `--var TURNSTILE_SECRET:...` passes the secret.

The widget shows "For testing only", which is expected. Add `-- --port N` if 8787 is busy. Plain
`npm run dev` / `npm run preview` have no Worker, so the form shows "Sign-ups open soon". To start
from an empty local database, `rm -rf .wrangler`.

`npx wrangler deploy --dry-run` checks the config and bundle without deploying.

On a Mac with Homebrew's `vips` installed, `npm ci` fails while building `sharp` (a Wrangler
dependency) from source. Run `SHARP_IGNORE_GLOBAL_LIBVIPS=1 npm ci` (CI sets this).
