# Releasing

Everything is built and install-tested by `.github/workflows/release.yml`. Nothing is
published unless someone runs that workflow by hand on `main` with `publish` ticked.

## What gets built

| Artifact | Targets | How |
|---|---|---|
| `@xlehq/node-<platform>` (npm, one `.node` each) | `linux-x64-gnu`, `linux-arm64-gnu` (glibc ≥ 2.17), `linux-x64-musl`, `linux-arm64-musl`, `darwin-arm64`, `darwin-x64`, `win32-x64-msvc` | `napi build` (`--use-napi-cross` for glibc, `-x`/zig for musl); layout from `napi create-npm-dirs` |
| `@xlehq/node` (npm) | all | JS API, generated loader, `xle` bin; `optionalDependencies` on the 7 platform packages, so npm installs only the matching one |
| `@xlehq/mcp` (npm) | all | MCP server; depends on `@xlehq/node` |
| `xle` (npm) | all | `npx xle …` launcher and `npx xle mcp` (MCP server); depends on `@xlehq/node` and `@xlehq/mcp`; carries `mcpName` for the MCP Registry |
| `xle` (PyPI) | manylinux2014 x86_64/aarch64, musllinux_1_2 x86_64/aarch64, macOS x86_64/arm64, Windows x64, + sdist | maturin, abi3 (`cp39-abi3`): one wheel per platform for every CPython ≥ 3.9 |
| `xle-<version>-<target>.tar.gz` / `.zip` | `x86_64`/`aarch64-unknown-linux-musl` (static), `aarch64`/`x86_64-apple-darwin`, `x86_64-pc-windows-msvc` (static CRT) | `cargo build -p xle-agent --bin xle`; attached to a GitHub release **draft** |

`scripts/release/stage-npm.mjs` turns the `.node` files into the npm tarballs (`npm pack`
only). The source `package.json` files keep `"private": true` so `npm publish` from a
checkout fails; the staged copies drop it.

## Dry run (manual `workflow_dispatch` only; see docs/ci.md)

1. Build all of the above (6 jobs: 4 Linux, 1 macOS for both arches, 1 Windows).
2. Pack npm tarballs; build the sdist from source and run it.
3. Install tests (Node 22, Python 3.12), one clean job per OS (macOS arm64, macOS x64, Linux x64, Linux arm64,
   Windows x64). Each job **deletes the Rust toolchain first**, then:
   - `npm install` the tarballs, `npx xle summary`, `require('@xlehq/node')`, and the
     MCP server through `npx @xlehq/mcp`: handshake, `tools/list`, `xlsx_open`
     (`scripts/release/mcp-smoke.mjs`);
   - `pip install --only-binary :all:` the wheel, `xle summary`, `import xle`,
     `uvx xle summary`;
   - the standalone `xle` binary.
   - Linux jobs also run, in containers: Alpine (Node 20 + musl npm package, musllinux wheel, static
     `xle`), Node 18 on Debian bullseye, Python 3.9 on Debian bullseye.
   - Linux x64 also stages the tarballs on a throwaway registry on `127.0.0.1` (verdaccio,
     our names never proxied to npmjs.org) and runs the real thing from an empty directory:
     `npx -y xle`, `npx -y -p @xlehq/node xle`, `npx -y @xlehq/mcp`, `npx -y xle mcp`
     (`scripts/release/npx-registry-smoke.sh`).

Artifacts stay on the workflow run for 7 days (`npm-tarballs`, `wheels-*`, `xle-*`,
`napi-*`): download them to try a build before it is published, e.g.
`npm i ./xlehq-node-darwin-arm64-0.1.0.tgz ./xlehq-node-0.1.0.tgz ./xlehq-mcp-0.1.0.tgz`
or `pip install --find-links wheels/ xle`.

## Publishing (manual, not done yet)

One-time setup, by the owner:

- npm: create the `@xlehq` org (free for public packages; the `@xle` scope is already taken), add an automation token as
  the `NPM_TOKEN` repository secret. The unscoped `xle` name is registered by the first publish.
- PyPI: add a pending trusted publisher for project `xle` → this repo, workflow
  `release.yml`, environment `release`.
- Optional: add required reviewers to the `release` environment.

After npm has `xle`, list it in the MCP Registry, Smithery and the other directories:
step by step in [LISTINGS.md](LISTINGS.md). The `package` job also builds the MCP Bundle
for Smithery (`mcpb` artifact, `scripts/release/build-mcpb.mjs`), and each install test
runs it.

Then: bump `version` in `Cargo.toml` (workspace), `bindings/node/package.json`,
`bindings/mcp/package.json` (and its `@xlehq/node` dependency),
`bindings/xle-npm/package.json` (same), `bindings/python/pyproject.toml` and `server.json`
(both `version` fields); merge; run
**Actions → Release → Run workflow** on `main` with `github_release` and/or `publish`.
The publish jobs only start after every install test passed. The GitHub release is created
as a draft; publish it by hand.

npm provenance is off: npm does not support provenance for private repositories.
