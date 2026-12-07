# Separate plugin repo with Releases (not used)

This repo is public, and the plugin installs from its `plugin` branch, with the engines
committed there: see [install-plugin.md](install-plugin.md#how-it-is-packaged). This page
describes an alternative prepared earlier, when the source repo was private: a separate
plugin-only repo whose launcher downloads the engines from that repo's GitHub Releases.
It reuses the same pieces (build script, launcher, sync script).

Status: prepared and tested locally, never published. It would also need a binary licence
(see "Before the first publish").

## How it works

A separate **public** repo (proposed: `kodatahq/xle-plugin`; alternative `xlehq/xle`
under a new org) holds only plugin files, never source code:

| Path | What |
|---|---|
| `.claude-plugin/marketplace.json`, `.claude-plugin/plugin.json`, `.mcp.json` | Claude Code marketplace, plugin manifest, MCP server |
| `.agents/plugins/marketplace.json`, `plugin.json`, `mcp.json` | Codex marketplace, portable manifest, MCP server |
| `skills/xle/SKILL.md`, `commands/*.md` | the skill and slash commands, copied from this repo (the skill's install notes are rewritten for the public plugin) |
| `launcher/xle.js` | dependency-free Node launcher: download, verify, cache, start |
| `bin/xle`, `bin/xle.cmd` | the `xle` CLI; Claude Code puts `bin/` on the Bash tool's PATH |
| `release.json` | version, release tag, and the pinned SHA-256 of each platform archive |
| `README.md`, `LICENSE-binary` (TODO), `scripts/smoke.mjs`, `.github/workflows/smoke.yml` | docs, licence placeholder, end-to-end check, free GitHub-hosted smoke test on 5 OSes |

Its **GitHub Releases** hold `xle-<version>-<platform>.tar.gz` for `darwin-arm64`,
`darwin-x64`, `linux-x64`, `linux-arm64` (glibc ≥ 2.17) and `win32-x64`, plus
`SHA256SUMS`. Each archive holds the `xle` CLI, the Node addon (`engine/xle.node` +
`index.js`), the MCP server JS (`mcp/`) and `LICENSE-binary`. About 8 MB each.

On first start, `launcher/xle.js` picks the archive for `process.platform-process.arch`,
downloads it from `https://github.com/<repo>/releases/download/<tag>/<file>`, follows
redirects only to `github.com`, `objects.githubusercontent.com` and
`release-assets.githubusercontent.com` (where GitHub serves release assets today; checked
on 2026-12-03), checks the SHA-256 pinned in `release.json`, unpacks it into the plugin
data dir and starts the MCP server. A checksum mismatch installs nothing. If the engine
cannot be installed, the server still answers MCP and every tool call returns the reason.
`XLE_BUNDLE=/path/to/archive` installs from a file downloaded by hand (still verified).

The pinned checksums ship in the plugin itself, so a replaced release asset is refused
even though it comes from the same repo.

## Building on the Mac (no GitHub-hosted runner)

`scripts/dist/build-binaries.sh` builds all five archives on the owner's Mac in
about 6 minutes from a cold cache (about 1 minute per platform):

| Platform | How | Tested here |
|---|---|---|
| macOS arm64 | `cargo build` | yes: MCP edit through Claude Code, smoke test, CLI |
| macOS x64 | `cargo build --target x86_64-apple-darwin` | CLI under Rosetta (`xle --version`); no x64 Node on this Mac |
| Linux x64 / arm64 | `cargo zigbuild --target <triple>.2.17` (glibc 2.17) | built only (no Docker on this Mac) |
| Windows x64 | `cargo zigbuild --target x86_64-pc-windows-gnu`; the addon links against an import library generated with `zig dlltool` from napi-sys's N-API symbol list, so no Microsoft SDK and no `cargo-xwin` | built only; imports are `node.exe` plus Windows system DLLs (UCRT, kernel32) |

Toolchain: `brew install zig` (0.17.1) and `cargo install cargo-zigbuild --locked`
(0.24.1), both installed on the Mac. The rustup targets are added on demand.

Linux and Windows are covered by the public repo's `smoke.yml`, which runs
`scripts/smoke.mjs` on GitHub-hosted macOS arm64/Intel, Ubuntu x64/arm64 and Windows
runners (free for public repos), plus Node 18 on Linux. It downloads the real release
assets through the launcher, so it runs only after the first publish.

## Scripts and workflows (this repo)

```sh
scripts/dist/build-binaries.sh [--only PLATFORM]...   # archives + SHA256SUMS in target/dist/v<version>
node scripts/dist/sync-plugin.mjs --repo OWNER/NAME --release target/dist/v<version> --out DIR
scripts/dist/publish.sh --repo OWNER/NAME             # dry run: build, assemble, smoke test
scripts/dist/publish.sh --repo OWNER/NAME --yes       # + release, then push the plugin files
node --test scripts/dist/*.test.mjs                           # launcher tests (XLE_NET_TEST=1: real GitHub download)
```

`publish.sh` refuses the private source repo as a target, refuses a repo that is not
public, and refuses an existing release tag. It creates the release before pushing the
plugin files, so `release.json` never points at a missing archive.

- `ci.yml`, job `plugin-dist` (every PR, Linux runner): launcher tests, host-platform
  archive, assembled plugin, one MCP edit through the launcher.
- `plugin-release.yml` (manual, Mac runner): `publish.sh` dry run for all platforms; with
  `publish` ticked, publishes using the `DIST_REPO_TOKEN` secret (fine-grained token,
  Contents read/write on the public repo only).

## End-to-end test done on 2026-12-03 (macOS arm64)

1. Built all five archives; assembled the plugin into `target/dist/plugin`.
2. `claude plugin validate target/dist/plugin`: passed.
3. Clean Claude Code config (`CLAUDE_CONFIG_DIR` set to an empty temp dir):
   `claude plugin marketplace add <dist folder>` and `claude plugin install xle@xle`
   succeeded; `claude mcp list` showed `plugin:xle:xle … ✔ Connected`, with the engine
   verified and unpacked into that config's plugin data dir.
4. That clean config has no login, so the agent run used the logged-in config with
   `--plugin-dir <dist folder>` (Sonnet, subscription): the agent opened
   `WithChartSheet.xlsx`, set `Sheet1!A1`, checked `xlsx_diff` and saved a copy.
   `xle diff` (from the plugin's `bin/`) showed exactly one changed cell.
5. Uninstalled the plugin, removed the marketplace, deleted the temp config and the
   plugin data dir.

Not tested: Codex (CLI not installed on this Mac), and running the Linux and Windows
archives (first run will be the public repo's `smoke.yml`).

## Before the first publish (owner)

1. Choose the public repo name. The scripts take it as `--repo`; the site reads it from
   `PUBLIC_PLUGIN_REPO` in `site/src/config.ts`.
2. Replace `distribution/LICENSE-binary` (TODO placeholder) with the binary licence.
   The archives and plugin manifests point to it (`"license": "SEE LICENSE IN LICENSE-binary"`).
3. Create the empty public repo, then run `scripts/dist/publish.sh --repo OWNER/NAME --yes`
   (or `plugin-release.yml` with `publish`).
4. Run the public repo's `Smoke` workflow; once it is green on all five OSes, set
   `PUBLIC_PLUGIN_REPO` in `site/src/config.ts` so the site shows the public commands.
