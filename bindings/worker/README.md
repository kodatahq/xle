# xle on Cloudflare Workers (private trial)

The xle engine compiled to WebAssembly and served as a remote MCP server
(streamable HTTP) from a Cloudflare Worker. It is a feasibility trial, not a
product: see [docs/hosted-trial.md](../../docs/hosted-trial.md) for the numbers
and the go/no-go.

- `wasm/`: a `cdylib` crate that exposes `xle_agent::call_json` (the entry point
  the Node binding uses) through wasm-bindgen. No engine code is forked; the one
  engine change is in `crates/agent/src/calc.rs`, where the evaluator runs inline
  on wasm32 (no threads there) instead of on a thread with a timeout.
- `src/engine.js`: the same `agent` interface as `bindings/node`, backed by wasm.
- `src/memfs.js`: an in-memory `node:fs` (aliased in `wrangler.toml`), so
  `bindings/mcp/tools.js` runs unchanged.
- `src/run.js`: one request is one run. Files go into memory, the tool handlers
  run, outputs are collected, then the file table, the tool sessions and the
  wasm instance are dropped.
- `src/mcp.js`: stateless JSON-RPC over HTTP (`POST /mcp`).
- `src/index.js`: bearer-token check, `POST /mcp`, and `POST /v1/run`
  (multipart upload in, file download out).

## Build and run

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./build.sh                      # -> pkg/ (wasm + JS glue)
echo "XLE_TOKEN=$(openssl rand -hex 32)" > .dev.vars
wrangler dev                    # local; or `wrangler deploy` + `wrangler secret put XLE_TOKEN`
```

Tests (`npm test`) check that the wasm engine gives the same text and
the same bytes as the native engine on `tests/fixtures`. They need the native
Node binding (`cd bindings/node && npm run build`). Benchmarks live in `bench/`:
`bench.mjs` (native vs wasm in Node), `memory.mjs` (wasm heap per op),
`remote.mjs` (the deployed Worker, needs `XLE_URL` and `XLE_TOKEN`).

## Using it

Every route needs `Authorization: Bearer <XLE_TOKEN>`. The server keeps nothing
between calls, so each tool call names its workbooks in `files`:

```json
{"files": {"budget.xlsx": {"url": "https://example.com/budget.xlsx"}},
 "steps": [{"tool": "xlsx_set_cells", "arguments": {"path": "budget.xlsx", "edits": [{"cell": "C5", "value": 3000}]}},
           {"tool": "xlsx_recalc", "arguments": {"path": "budget.xlsx"}},
           {"tool": "xlsx_save", "arguments": {"path": "budget.xlsx", "out_path": "budget-2.xlsx"}}]}
```

That is the `xlsx_run` tool. Every other `xlsx_*` tool takes the same `files`
argument too. Files that a call writes, and edits it stages without saving, come
back as embedded resources. Claude Code saves those to disk. A file can also be
passed as base64 text instead of a URL.

```sh
claude mcp add --transport http xle-hosted https://<worker>/mcp --header "Authorization: Bearer $TOKEN"
curl -H "Authorization: Bearer $TOKEN" -F file=@budget.xlsx \
  -F 'steps=[{"tool":"xlsx_set_cells","arguments":{"path":"budget.xlsx","edits":[{"cell":"C5","value":3000}]}},{"tool":"xlsx_save","arguments":{"path":"budget.xlsx","out_path":"out.xlsx"}}]' \
  -F download=out.xlsx -o out.xlsx https://<worker>/v1/run
```
