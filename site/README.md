# xle landing site

One-page site for xle: Vite + React + TypeScript, static build. Not published.

```sh
cd site
npm ci
npm run dev            # http://localhost:5173
npm run build          # static files in site/dist (relative paths, works under any URL)
npm run check-numbers  # every number on the page still matches its source doc
npm test               # early-access Worker tests
```

## Numbers

Every figure on the page comes from `src/numbers.json`. Each one is backed by an entry in its
`evidence` list: a repo file and a quote from it. `npm run check-numbers` (also run in CI) fails
when a quote is no longer in its doc, so a re-run of the benchmarks cannot silently leave stale
numbers on the site. Sources: `docs/benchmark-results.md`, `docs/agent-eval.md`,
`docs/agent-eval-arms.md`, `bench/agent/results/r3-gap.md`, `bench/RESULTS.md`.

"Hidden test tasks" are the held-out splits (nobody tuned on them); "practice tasks" are the dev
splits used while building xle. Every result on the page carries one of the two labels.

## Page structure

Concrete first, proof second. Hero ("Give your agent Excel superpowers.", one plain sentence on what
xle is, the install commands), a worked example (agent chat next to a
spreadsheet mock: changed cells highlighted, new total row, chart and pivot untouched), "What your
agent can do with xle" (seven everyday Excel tasks with a sample request and result), proof (same
model with and without xle), comparison table of open-source tools, install,
early-access sign-up + licence. Caveats and method live in
one "How we measured" section at the bottom, linked from every proof.

The worked example and the sample requests are illustrations, not benchmark results: they only
describe things the CLI and MCP server do (see the repo README). Benchmark figures stay in
`numbers.json`.

Claim wording rules: "best of the open-source Excel tools we tested" and "the only one both
accurate and safe" (accurate = at least 80% correct, safe = at least 95% of files undamaged,
thresholds in `App.tsx`); never "best on SpreadsheetBench".

## Early access

The install commands are in the hero and the closing section; the hero's "Request early
access" button jumps to a sign-up form in the closing section. The form posts to `/api/early-access`, answered by the Cloudflare Worker
that serves this site (`wrangler.jsonc`, `worker/index.js`, logic in `server/early-access.js`). It
stores sign-ups in D1 behind Turnstile and a per-IP rate limit. Agents can sign up with plain JSON.
Until the owner finishes the Cloudflare setup, the form shows "Sign-ups open soon". Setup, local
dev and how to export sign-ups: `docs/early-access.md`.

```sh
npm run dev:worker     # site + Worker + local D1, Turnstile test keys (http://localhost:8787)
npm test               # Worker tests against a local D1
```

## React Bits

`src/components/reactbits/` holds two components copied unmodified from
[React Bits](https://github.com/DavidHDev/react-bits) (commit `249231e`, TS variants):
BlurText (hero headline) and CountUp (proof numbers). The 2026-12 redesign dropped DotGrid,
ShinyText and SpotlightCard as decoration. They are under **MIT + Commons Clause**,
not the AGPL: see `src/components/reactbits/LICENSE.md`, which must stay next to them. The licence
allows using them as part of a website, including commercially; it forbids selling or
redistributing the components themselves (alone, in a bundle or ported). Each file has a header
naming its source. The footer credits React Bits.

## Deploying

Target: the Cloudflare Worker `xlsx-engine` with static assets (`wrangler.jsonc`, assets from
`dist/`), deployed by Workers Builds from `main` with root directory `site`, build
`npm ci && npm run build`, deploy `npx wrangler deploy`. The config declares the custom domain
`xle.mrpt.dev` and turns off `*.workers.dev` and preview URLs. The owner's dashboard steps are in
`docs/early-access.md`.

`.github/workflows/pages.yml` (GitHub Pages) is manual-only and unused: it runs from the Actions tab
and only when you type `publish`, and GitHub Pages is not turned on. It has no Worker, so the form
would show "Sign-ups open soon" there.
