# Hosted trial: xle on Cloudflare Workers as a remote MCP server

Private feasibility trial, 2026-12-04. The engine (xle-core, xle-agent, IronCalc evaluator) was compiled to
WebAssembly and served from a Worker as a remote MCP server (streamable HTTP). It was deployed to the owner's
account on the free plan, behind a bearer token, and tested from Claude Code. Code: `bindings/worker/`. Nothing
is public. The Worker runs on a workers.dev host that is not linked anywhere, every route needs the token, and
the token is a Worker secret that was never printed or committed.

## Verdict

- **The engine runs on Workers.** It compiled to `wasm32-unknown-unknown` with one small engine change and no
  forked behaviour. On every fixture and corpus file tested, the wasm build gives the same text and the same
  output bytes as the native engine, at 1.2–2.6× native time. All 23 MCP tools work remotely, plus the new
  `xlsx_run`. Claude Code completed an edit end to end and saved the output file it got back.
- **Free plan: no-go**, except as a demo. Its CPU limit lets small workbooks (up to about 0.65 MB) through,
  including recalc. From about 1 MB, even opening a file fails with error 1102 (resource limits) more often than
  not. After a burst of heavy calls, the limit is enforced strictly and cheap calls start failing too.
- **Workers Paid: a conditional go for small and medium workbooks.** It costs $5/month, with up to 5 minutes of
  CPU per request. This trial did not test it: the free-plan-only rule means it was not enabled. CPU would
  stop being the limit. Memory would not: a Worker isolate gets 128 MB on every plan. From the measurements,
  open, read and edit fit up to about 3 MB of xlsx, and recalc and diff up to about 1.5 MB. The 6.9 MB corpus
  file needs 130 MiB just to open, so it can never run on Workers. Bigger files need a container or a VM.
- **The real obstacle is file transport, not compute.** A hosted server cannot read the user's disk. Files
  must arrive as a URL or as base64 text, and base64 goes through the model's context: a 1 MB workbook is about
  1.3 MB of text. So hosting suits workbooks that already live at a URL, such as a cloud drive link. For
  Claude Code users the local stdio server stays better on every axis: native speed, no size limit, and the
  files never leave the machine.

**Recommendation:** do not launch a hosted version on the free plan. If a hosted version is wanted for clients
that cannot run a local binary (claude.ai web, mobile, other agent platforms), build it on Workers Paid, cap
inputs at about 2 MB, and solve file transport first. The options are OAuth connectors to cloud drives, or a
direct-upload endpoint whose file never enters the model's context. Send larger files to a container. The
customer-deployed option (see Data handling) needs no further engine work.

## 1. Compiling to WebAssembly

Target: `wasm32-unknown-unknown` via wasm-bindgen 0.2.130 (`--target web`). The crate in
`bindings/worker/wasm/` exposes `xle_agent::call_json`, the entry point the Node binding already uses. Every
dependency compiled as it is, including zip, IronCalc, calamine, chrono and quick-xml. The problems were at run
time:

| Issue on wasm32 | Effect | Fix |
|---|---|---|
| No threads: `std::thread::spawn` returns an error | calc, recalc, check and goal seek failed with "cannot start the evaluator" | `calc.rs`: one helper, `isolated()`, owns the thread, stdout silencing, `catch_unwind` and timeout. On wasm32 it runs the closure inline. Native behaviour is unchanged. |
| `std::time::Instant::now()` panics | sensitivity checks (`inspect check`) would trap | the `web-time` crate on wasm32 only (it maps to the JS clock); `std::time::Instant` elsewhere |
| No wall-clock timeout (no thread to abandon) | an evaluation that never ends runs until the host's CPU limit kills the request | none in the engine. On Workers the CPU limit is the timeout. The request then fails with HTTP 503 (error 1102) instead of a tool error. |
| Panics abort (`catch_unwind` cannot catch them) | a panic traps the instance (`unreachable`) | the JS layer catches the `RuntimeError`, returns the panic message (kept by a panic hook) as the tool error, and drops the instance |
| `std::env::var` always fails | `XLE_CALC_TIMEOUT` is ignored | n/a |
| Stack: 1 MB by default; native runs the evaluator on a 64 MB thread | risk of stack overflow on deep formula chains | linked with a 16 MB stack (`-zstack-size`) |
| stdout silencing (libc / Win32) | already behind `cfg(unix)` / `cfg(windows)` | n/a |
| getrandom (pulled in by zip), chrono `now()` | compile. Never called / uses JS `Date` | n/a |
| IronCalc timezone code | ships a JS snippet that uses `Intl.DateTimeFormat`, which Workers support | n/a |

No filesystem access was needed in the engine: it already works on bytes in and bytes out.
`bindings/mcp/tools.js` (the stdio server's tool handlers) runs **unchanged** on the Worker. `node:fs` is
aliased to an in-memory table that lives for one request, and the engine loader points at the wasm build.

**Parity.** `bindings/worker/test/parity.test.mjs` runs summary, read, audit, set, recalc, calc and diff on the
fixtures, through both the native engine and the wasm engine, and requires identical text and identical bytes.
It is in CI (job "Worker trial"). The benchmark below compared 9 corpus files the same way (open, read, set,
recalc, diff): every output matched, including the cases where both engines fail the same way.

## 2. The Worker

`bindings/worker/src/`:

- `POST /mcp`: stateless streamable HTTP. One JSON-RPC message (or a batch) per POST, a JSON reply, no session
  id and no SSE.
- `POST /v1/run`: a multipart upload (`file` parts, `steps` as JSON). It returns the step texts, or one output
  file as a download (`download=<name>`).
- Every route returns 401 without `Authorization: Bearer <XLE_TOKEN>`, compared in constant time.
  `wrangler.toml` turns observability (logs, traces) off.

The tools are the stdio server's 28 tools. Each also takes `files`
(`{"book.xlsx": {"url": "https://…"}}` or base64), plus one new tool, `xlsx_run`, which runs several steps on
the same in-memory workbooks in one call. Edits cannot be staged across calls, because the server keeps
nothing between requests. Files a call writes come back as MCP embedded resources (base64 blobs), and so do
edits it stages without saving. Claude Code saves those to disk by itself.

## 3. Numbers

Machine: Apple-silicon Mac (native and local wasm runs, Node 20 / V8). Remote: Worker on the free plan, called
from France (PoP MRS). Corpus: `corpus/` (see `corpus/SOURCES.md`).

### Size and startup

| | Raw | gzip | Free-plan limit | Paid limit |
|---|---:|---:|---:|---:|
| `xle_wasm_bg.wasm` | 7.35 MB | 2.33 MB | | |
| Worker upload (wasm + JS) | 7.12 MiB | **2.26 MiB** | 3 MiB gzip | 10 MiB gzip |
| with `wasm-opt -Oz` (not used) | 6.03 MB | 2.21 MB | | |

`wasm-opt` saves 18% raw but only 5% gzipped, and takes about 4 minutes, so the build skips it when it is not
installed. Worker startup time reported by wrangler: **4–8 ms**. Compiling the module in Node takes 5 ms, and
instantiating it plus a first call takes 9–12 ms.

**Cold start.** Over three fresh deploys, the first request (upload 19 KB, set, recalc) took 260–320 ms wall
time, and the next requests 125–610 ms. Cold and warm cannot be told apart: TLS takes about 20 ms, and the rest
is network plus work. Every request builds a fresh wasm instance on purpose (see Data handling). That adds
about 40 ms to the first evaluation of each request: IronCalc's one-time setup, which a native process pays
once.

### Time per call: native vs wasm (same machine, same files, outputs byte-identical)

Best of 3 for files under 2 MB, otherwise one run. Times in ms.

| File | Size | open | read | set | recalc | diff |
|---|---:|---|---|---|---|---|
| poi_monthly_budget | 0.02 MB | 0.1 → 0.3 | 0.2 → 0.3 | 0.2 → 0.7 | 2.4 → 3.2 | 0.7 → 1.3 |
| poi_formula_eval | 0.07 MB | 1.2 → 2.1 | 1.2 → 2.0 | 2.4 → 3.7 | 42 → 50 | 9.6 → 17 |
| poi_structured_refs | 0.33 MB | 5.5 → 9.0 | 1.0 → 1.2 | 0.9 → 1.4 | native times out (60 s); wasm has no timeout | 3.1 → 4.3 |
| poi_cf_samples | 0.65 MB | 1.7 → 2.8 | 0.5 → 0.9 | 0.7 → 1.4 | 18 → 21 | 2.2 → 2.4 |
| gov_us_census_cities_pop | 0.91 MB | 16 → 29 | 17 → 30 | 53 → 90 | 183 → 273 | 194 → 344 |
| gov_us_eia_steo | 1.10 MB | 18 → 31 | 0.9 → 1.4 | 1.1 → 2.7 | 242 → 371 | 3.2 → 4.3 |
| gov_fr_insee_unites_urbaines | 1.44 MB | 36 → 65 | 10 → 16 | 14 → 24 | 741 → 1242 | 47 → 80 |
| poi_lo_big_pivot | 2.86 MB | 47 → 107 | 47 → 93 | 155 → 258 | 703 → 1061 | 769 → 1582 |
| gov_us_bls_qcew_large | 6.90 MB | 139 → 284 | 123 → 237 | 538 → 827 | 1644 → 2590 | 1818 → 4660 |

wasm costs 1.2–2.6× native. These times are close to the CPU time the Worker would use: V8 runs the same wasm.
Scripts: `bindings/worker/bench/bench.mjs` (parity and timing) and `bench/memory.mjs`.

### Memory: wasm heap per op (fresh instance per op, MiB)

The heap includes the 16 MiB stack. A Worker isolate has **128 MB on every plan**, shared with the JS heap and
the request and response bodies.

| File | Size | open | read | set | recalc | diff | Fits in 128 MB? |
|---|---:|---:|---:|---:|---:|---:|---|
| poi_monthly_budget | 0.02 MB | 17 | 17 | 17 | 17 | 17 | yes |
| poi_cf_samples | 0.65 MB | 18 | 18 | 19 | 22 | 21 | yes |
| gov_us_census_cities_pop | 0.91 MB | 31 | 31 | 31 | 50 | 71 | yes |
| gov_us_eia_steo | 1.10 MB | 24 | 19 | 20 | 40 | 23 | yes |
| gov_fr_insee_unites_urbaines | 1.44 MB | 52 | 26 | 26 | 121 | 40 | yes, except recalc (borderline) |
| poi_lo_big_pivot | 2.86 MB | 59 | 58 | 58 | 190 | 232 | edits only; not recalc or diff |
| gov_us_bls_qcew_large | 6.90 MB | 130 | 130 | 130 | 312 | 529 | no |

**Largest file that works:** about 3 MB of xlsx for open, read and edits, and about 1.5 MB for recalc and diff
(memory bound, any plan). On the free plan the CPU limit is lower: see below.

### On the deployed Worker (free plan)

Wall time measured by the caller, including uploading the file. "ok" counts successful calls. Every failure was
HTTP 503, error 1102 ("Worker exceeded resource limits").

| File | Size | Back to back (5 calls per op) | Paced (one call per op, 20 s apart) |
|---|---:|---|---|
| poi_monthly_budget | 0.02 MB | 30/30 ok; 21–81 ms | n/a |
| poi_formula_eval | 0.07 MB | 30/30 ok; recalc 228 ms | n/a |
| poi_cf_samples | 0.65 MB | recalc 3/5, diff 2/5 | 6/6 ok; recalc 359 ms |
| poi_structured_refs | 0.33 MB | open 2/5, recalc 0/5 | 5/6 (recalc fails: it never ends, as natively) |
| gov_us_eia_steo | 1.10 MB | open 0/5, set 0/5 | 6/6 ok; recalc 1.1 s |
| gov_us_census_cities_pop | 0.91 MB | 0/5 for every op | read only |
| gov_fr_insee_unites_urbaines | 1.44 MB | 0/5 for every op | open only |
| poi_lo_big_pivot | 2.86 MB | 0/5 for every op | nothing |
| gov_us_bls_qcew_large | 6.90 MB | 0/5 | nothing (too much memory as well) |

The free plan enforces its CPU limit loosely: a 370 ms recalc on a 1.1 MB file passed, while a 29 ms open on a
0.9 MB file failed. After a burst of heavy calls it becomes strict, and even small calls fail for a while. That
is not dependable for users. Script: `bindings/worker/bench/remote.mjs` (`REPS`, `PAUSE_MS`).

### Tools

`bindings/worker/bench/coverage.mjs` calls every tool once through `POST /mcp` on small files. **28 of 28 cases
pass**: all 23 tools, `xlsx_create` blank, from CSV and from a legacy `.xls`, and `xlsx_inspect` in audit,
check, precedents and goal seek modes. What fails or differs:

- **Long evaluations.** An evaluation that does not end (natively it stops after 60 s) gets no timeout on
  wasm, so the request dies with 503 instead of a clear tool error. A hosted version should add an evaluation
  budget inside IronCalc's evaluation loop (a step count) so wasm can stop cleanly.
- **One trap, not reproduced.** Once, during a run of heavy requests on the free plan, `xlsx_recalc` on a
  19 KB file trapped (`unreachable`). This was before the panic message was captured. The same call passed 6
  times alone and in two later full coverage passes. The likely cause is the isolate hitting its memory limit
  while old instances wait for garbage collection, which aborts an allocation. This needs a look before any
  launch.
- **Staged edits across calls do not exist.** The `xlsx_set_cells` → `xlsx_diff` → `xlsx_save` flow must run in
  one `xlsx_run` call, or the staged workbook must be passed back in. Tool descriptions written for the local
  server still talk about local paths and "staged in memory until save".
- **Paths are names, not files on disk.** `xlsx_save` and `xlsx_export_csv` return downloads.

### From Claude Code

The server was added with `claude mcp add --transport http xle-hosted <url>/mcp --header "Authorization: Bearer
…"`, in a scratch directory with local scope. Claude Code reported "✔ Connected". Task, with Sonnet, using
only the hosted tools: open the POI monthly budget from its GitHub URL, set "Income 1" to 3000, recalc, diff,
and save as `budget-2.xlsx`.

The run took 4 turns and 17 s. Claude first used a read-only `xlsx_run` (open, find) to locate the cell (C5),
then one `xlsx_run` with open → set → recalc → diff → save → read. It reported the new total income (4,250, was
3,750) and a diff of 4 cells: C5 plus 3 recalculated cached values, with 22 of 24 parts byte-identical.
Claude Code saved the returned 16,109-byte `budget-2.xlsx` to its tool-results folder. Running `xle diff`
natively on that file against the original gives the same 4 cells.

## 4. Data handling

The trial keeps workbooks in memory for the duration of one request only:

- No R2, KV, D1, Durable Objects or Cache API. URL inputs are fetched with caching off. No `console` output, and
  observability, logs and traces are off in `wrangler.toml`. The server writes no file contents or cell values
  anywhere.
- After each request `run.js` empties the in-memory file table and the tool sessions, and drops the wasm
  instance. The next request starts with a fresh heap, so no bytes of one workbook remain in engine memory.
  Garbage collection reclaims the old instance's memory later. JS strings and buffers from the request are
  unreachable once the response is sent.
- Transport is HTTPS (TLS terminated by Cloudflare). The token is a Worker secret.

What a hosted product would need on top of this:

1. **Memory-only processing and no retention, written down and testable.** The same design as here, plus a
   test that fails if code adds a storage binding or a log call.
2. **An EU region option.** Workers run at the edge nearest the user by default. Cloudflare's Data Localization
   Suite (regional services, customer metadata boundary) can keep processing and TLS termination in the EU. It
   is an Enterprise add-on, so pricing must be checked before promising it.
3. **Encryption in transit** (TLS 1.2+ only, HSTS). Nothing sits at rest, so there is nothing to encrypt there.
   If an async or upload flow is ever added, the files must be encrypted at rest with a deletion deadline
   measured in minutes.
4. **Audit.** Log who called which tool, when, input size, duration and result status. Never log file names
   that could be sensitive, cell values or contents. Keep the logs per customer for a set period, and publish
   the list of subprocessors (Cloudflare).
5. **Authentication per user.** OAuth (MCP authorization spec, e.g. Cloudflare's `workers-oauth-provider`) or
   Cloudflare Access instead of one shared bearer token, plus rate limits per user.
6. **No URL fetches to internal hosts.** URL inputs are https-only here. A product also needs a size cap before
   download and an allowlist or SSRF checks.

**The alternative that avoids most of this:** customers deploy the same Worker to **their own Cloudflare
account** (`wrangler deploy` of `bindings/worker`, their own secret or their own Access policy), or run it as a
**self-hosted container**. The engine is already a plain wasm module and the MCP layer is plain JS, so it would
run on Node or workerd in a container without a Cloudflare account. Files then never leave the customer's
infrastructure, they choose the region, and their own security team owns the audit. The local stdio server
(`bindings/mcp`) is the extreme case of this: nothing leaves the user's machine at all.

## 5. What a hosted version would take

1. Workers Paid ($5/month, CPU limit raised to minutes) for the Worker. Inputs capped at about 2 MB. A
   container (Cloudflare Containers, or any VM running the native binary) for larger files and for recalc on
   big models.
2. File transport outside the model's context: OAuth connectors (Google Drive, OneDrive, SharePoint) or a
   short-lived signed upload/download URL. The upload/download route would contradict "nothing stored" unless
   it streams straight into the call.
3. An evaluation budget in the engine, so wasm stops cleanly instead of being killed (see Tools).
4. Find the cause of the one trap. Consider reusing the instance and resetting it only above a heap threshold,
   which would also save about 40 ms per recalc call. The trade-off is that freed heap memory of the previous
   request stays in the instance, so do this only within one tenant.
5. Hosted-specific tool descriptions: files by URL, no staged state, `xlsx_run` as the default.
6. Auth, rate limits, audit and region, as in section 4.

## Reproduce

```sh
cd bindings/worker
./build.sh                                   # needs wasm32-unknown-unknown + wasm-bindgen-cli 0.2.130
npm test                                    # parity with native (needs bindings/node built)
node bench/bench.mjs                         # native vs wasm, corpus files (corpus/fetch.sh first)
node bench/memory.mjs ../../corpus/.cache/*.xlsx
XLE_URL=… XLE_TOKEN=… REPS=5 node bench/remote.mjs ../../corpus/.cache/poi_monthly_budget.xlsx
XLE_URL=… XLE_TOKEN=… node bench/coverage.mjs
```
