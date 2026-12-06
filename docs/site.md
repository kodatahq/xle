# Landing site (xle.mrpt.dev)

The landing page (`site/`) is served as the Cloudflare **Worker `xlsx-engine`**, static assets
only: `site/wrangler.jsonc` points at the built page in `site/dist` and runs no Worker code.
Static asset requests are free and unlimited on Cloudflare's free plan.

## Deploy

From `site/`, logged in with `npx wrangler login`:

```sh
npm ci            # on a Mac with Homebrew vips: SHARP_IGNORE_GLOBAL_LIBVIPS=1 npm ci
npm run build
npx wrangler deploy
```

`npx wrangler deploy --dry-run` checks the config without deploying. `npx wrangler deploy` uses
the Wrangler version pinned in `site/package.json`.

If Workers Builds (the Git integration) is reconnected, use these settings in Workers & Pages >
**xlsx-engine** > Settings > **Build**:

| Setting | Value |
| --- | --- |
| Git repository / branch | `kodatahq/xle`, `main` |
| Root directory | `site` |
| Build command | `npm ci && npm run build` |
| Deploy command | `npx wrangler deploy` (the default) |
| Build variables | `NODE_VERSION` = `22` (any version 20.3 or later works) |

The root directory must be `site`: it holds the Wrangler config. With the repo root instead,
Workers Builds deploys the wrong files (the raw `site/index.html`, a blank page). The Worker name
in the dashboard must match `"name"` in `site/wrangler.jsonc` (`xlsx-engine`).

## Custom domain

`site/wrangler.jsonc` declares the custom domain, so every deploy keeps it:

```jsonc
"routes": [{ "pattern": "xle.mrpt.dev", "custom_domain": true }],
"workers_dev": false,
"preview_urls": false,
```

There is no `*.workers.dev` URL and no preview URL; the site is served only on `xle.mrpt.dev`.

## Retired: sign-up form

Before the repo was public, the page had a sign-up form backed by a Worker route, a D1 database
and Turnstile. The page, the route and the bindings are gone. Left in the Cloudflare account,
unused, for the owner to keep or delete:

- the D1 database `xle-early-access` (tables `early_access` and `early_access_attempts`);
- the Turnstile widget for `xle.mrpt.dev`. (Its `TURNSTILE_SECRET` Worker secret went away with the
  first assets-only deploy.)

The code is in the git history before the commit that removed it.
