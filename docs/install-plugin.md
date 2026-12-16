# Install the xle plugin (Claude Code, Codex)

xle lets your agent open, read, edit, calculate, audit and diff Excel workbooks
(`.xlsx`, `.xlsm`) without breaking them. The plugin gives your agents the `xle` MCP server
(`xlsx_open`, `xlsx_read_range`, `xlsx_set_cells`, … `xlsx_diff`, `xlsx_save`) and the
`xle` skill. Claude Code also gets three slash commands, `/xle:demo`, `/xle:summary <file>`
and `/xle:check <file>`, and the `xle` CLI, which the skill runs through the plugin's
launcher.

The plugin installs from this repo (`kodatahq/xle`), which is public: no GitHub account or
git credentials are needed. Nothing is published to npm, PyPI or a plugin directory yet.

You need Node.js 18 or later. **No Rust**: the engine comes prebuilt for macOS (Apple silicon and
Intel), Linux x64/arm64 (glibc ≥ 2.17) and Windows x64.

## Claude Code

```text
/plugin marketplace add kodatahq/xle
/plugin install xle@xle
```

Type them in a session: the plugin is active right away (Claude Code says "Run
/reload-plugins to apply" when it holds the reload; then type that). Then run
**`/xle:demo`**. It creates a small workbook in a temp
folder, edits a cell, recalculates, shows the diff and saves a copy, explaining each step.

From a terminal, the same two steps:

```sh
claude plugin marketplace add kodatahq/xle
claude plugin install xle@xle
```

An open session then says "Plugins changed. Run /reload-plugins to activate." To keep the
marketplace clone small (it only needs `.claude-plugin/`), add `--sparse .claude-plugin`
to the first command. The plugin itself is cloned over HTTPS (with your git credential helper), so
installs and updates work without a GitHub SSH key or host key.

Update: `claude plugin marketplace update xle`, then `claude plugin update xle@xle`.

### What to try

- `/xle:demo`: the one-minute tour above.
- `/xle:summary /path/to/workbook.xlsx`: what the workbook is for, sheet by sheet.
- `/xle:check /path/to/model.xlsx`: formula errors and likely bugs, without changing it.
- "In /path/to/model.xlsx, set Inputs!B4 to 1200, show me the diff, then save a copy."
- "Add a By Region sheet to /path/to/sales.xlsx that sums Sales[Amount] per region."
- "Import /path/to/data.csv into a new workbook with a bold header and a frozen top row."

Pass absolute workbook paths. In Claude Code, relative paths resolve against the project
directory; in Codex the server's working directory is the plugin folder.

## Codex

In `codex`, type `/plugins`, press → to the **Add Marketplace** tab, Enter, type
`kodatahq/xle`, Enter; then Enter on **xle**, **Install plugin**. The tools work in the same
chat. From a terminal:

```sh
codex plugin marketplace add kodatahq/xle
codex plugin add xle@xle
```
 Refresh with `codex plugin marketplace upgrade xle`. Codex has no slash
commands for plugins; the skill and MCP server are the same (ask: "Create a sample workbook
with xle in a temp folder, change an input and show me the diff").

What Codex does differently:

- **Approvals.** Codex asks before an MCP call unless the tool is read-only, or neither
  destructive nor open-world (`requires_mcp_tool_approval` in Codex). Every xle tool sets
  `openWorldHint: false` and only `xlsx_save` and `xlsx_export_csv` are destructive, so Codex
  asks only before a file is written. `codex exec` cannot ask, so it cancels those two; the
  agent then saves with the CLI.
- **CLI.** The plugin has no `bin/` folder (the Claude plugin directory refuses one). The
  skill points the agent at `node <plugin folder>/launcher/xle.js cli …`
  (`~/.codex/plugins/cache/xle/xle/<version>/launcher/xle.js`).
  Codex's sandbox lets commands write only the workspace and the temp folder, so when
  `~/.cache/xle-plugin` cannot be written the CLI unpacks its engine into
  `$TMPDIR/xle-plugin-<uid>`, a folder only you can write to (about a second, once per
  version); an engine found there is used only when `~/.cache/xle-plugin` cannot be
  written. The MCP server uses Codex's
  plugin data folder (`~/.codex/plugins/data/`).

Tested with Codex CLI 0.174 in a fresh HOME without SSH: `owner/repo` clones over HTTPS, and
`marketplace add --ref plugin`, `plugin add` and `marketplace upgrade` work. Codex clones the
whole repo before checking out the branch, so the first add downloads more than the plugin.
`main` holds a Codex marketplace (`.agents/plugins/marketplace.json`) whose `xle` entry is
a `url` source with `"ref": "plugin"`, so the plain `kodatahq/xle` (and the **Add
marketplace** box in `/plugins`, which has no ref field) installs the prebuilt branch.
`--ref plugin` on the first command still works.

## How it is packaged

The marketplace lives on `main` (`.claude-plugin/marketplace.json`); its `xle` entry points
at the **`plugin` branch** of the same repo:

```json
"source": { "source": "url", "url": "https://github.com/kodatahq/xle.git", "ref": "plugin" }
```

It is a `url` source, not `{"source": "github", "repo": …}`: Claude Code clones a `github`
plugin source over SSH on `claude plugin update` (unless `CLAUDE_CODE_PLUGIN_PREFER_HTTPS=1`),
which fails on machines without a GitHub host key (`No ED25519 host key is known for
github.com`). The https URL always clones over HTTPS.

Codex adds the marketplace with `--ref plugin`: it clones `main`, then runs `git checkout
plugin`. That is why `main` has no top-level `plugin` path (the developer launcher lives in
`plugin-dev/`): with one, git cannot tell the branch from the folder and the install fails.

That branch holds only what the plugin needs, no source code:

| Path | What |
|---|---|
| `.claude-plugin/`, `.agents/plugins/`, `plugin.json`, `.mcp.json`, `mcp.json` | manifests (Claude Code, Codex) |
| `skills/xle/SKILL.md`, `commands/*.md` | the skill and the slash commands |
| `hooks/hooks.json`, `hooks/welcome.js` | Hooks: a one-line welcome once per machine after install. Claude Code shows it above Claude's first reply (`MessageDisplay`, so it has no hook label); Codex at the first session start, prompt or xle run; other clients get it in the first tool result. `XLE_NO_WELCOME=1` turns both off |
| `launcher/xle.js` | the MCP launcher and the CLI (`node launcher/xle.js cli …`); Node, no dependencies |
| `release.json` | the release that holds the engine (`tag`), the SHA-256 of each platform's archive, the engine build id and the source commit |

The branch is about 0.2 MB and has no `bin/` folder, as the Claude plugin directory
requires. The engine is not in it: each engine build is a pre-release of this repo,
`plugin-engine-<version>-<key>` (`<key>` hashes the engine's sources), with one archive per
platform (darwin-arm64, darwin-x64, linux-x64, linux-arm64, win32-x64; about 9 MB each) and
`SHA256SUMS`.

On the first MCP start, `launcher/xle.js` downloads the archive for this OS and CPU from
that release (only from github.com and GitHub's release-asset hosts), checks its SHA-256
against the value pinned in `release.json` (shipped with the plugin, so a replaced asset is
refused), unpacks it into the plugin data folder (`~/.claude/plugins/data/xle-xle/`, about
20 MB) and starts the server: a few seconds, once. Later sessions start from the data
folder, offline; a plugin update that does not change the engine keeps it. With no network
on first start, the tools answer with a message that says the engine needs one download
and from where, and try again on the next call; `XLE_BUNDLE=/path/to/archive` installs an
archive downloaded elsewhere (still checked against the pinned SHA-256).

**Fallback: build from source.** On a platform without an archive (e.g. Alpine/musl,
FreeBSD), or if the archive does not verify, the launcher fetches the source commit named
in `release.json` with git (HTTPS, then SSH; never prompts) and
runs `cargo build` in the background (a few minutes, needs Rust from https://rustup.rs). The
MCP server answers meanwhile: each tool call reports progress, and when the engine is
ready the server switches to it in the same session. `node <plugin>/launcher/xle.js build`
runs the same build in the foreground; the log is `build.log` in the data folder.

The branch is generated, never edited by hand. `scripts/dist/publish-branch.sh --yes`
reuses the engine release if the engine sources did not change, or builds the five
archives on macOS (`scripts/dist/build-binaries.sh`, ~6 minutes cold) and creates the
release (a pre-release, never "Latest"; the newest 10 are kept). It then assembles the tree
(`scripts/dist/sync-plugin.mjs --branch`, which refuses a `bin/` folder or a tree over
5 MB), runs one MCP edit from it with the local archive and again through the real
download, and force-pushes the branch as a single orphan commit by a neutral `xle`
identity. The workflow `plugin-branch.yml` runs it on a macOS runner after each push to
`main` that touches the engine or the plugin files, and on demand; `plugin-smoke.yml` then
installs the published plugin as a user would on Linux (x64, arm64, Node 18 and 22), macOS
(arm64, Intel) and Windows, and on Linux also checks the cached engine with no network and
the first-run message with no network. The plugin version is
`<Cargo version>+<source commit>`, so every publish is an update for Claude Code.

### Why the engine is downloaded from a release

| Option | For | Against |
|---|---|---|
| **Engines as assets of a GitHub release, downloaded by the launcher (chosen)** | The plugin is ~0.2 MB with no `bin/`, as the Claude plugin directory requires; one ~9 MB download, checksum-pinned; offline after that; the release is reused while the engine does not change | Needs the network once, on first start |
| Engines committed on the plugin branch (until 2026-12) | Nothing to fetch at runtime | Each install carried all five archives (~40 MB); files over 5 MB, which the Claude plugin directory refuses |
| Build on first use (before this change) | No binaries to manage | Needs Rust, which most users do not have; 1.5 to 3 minutes; the install copied the whole 70 MB repo |

## Developer setup (engine built from this checkout)

`claude --plugin-dir /path/to/xle` loads the plugin straight from a checkout
(`.claude-plugin/plugin.json` at the repo root). There, `plugin-dev/mcp-launcher.js` builds the
engine from the checkout's sources with `cargo` on first use (into the plugin data dir),
and rebuilds when the sources change. To use an engine you already built (e.g.
`bindings/node` after `npm run build`), set `XLE_NODE=/path/to/xle/bindings/node`.

## Uninstall

```sh
claude plugin uninstall xle@xle && claude plugin marketplace remove xle
codex plugin remove xle@xle && codex plugin marketplace remove xle
```

The engine in `~/.claude/plugins/data/xle-xle/` is deleted with the plugin.

## Names

The MCP server is called `xle` (in Claude Code its tools appear as
`mcp__plugin_xle_xle__xlsx_*`), and the environment variables are `XLE_NODE`, `XLE_DATA`
and `XLE_CWD`.
