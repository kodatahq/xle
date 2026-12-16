# xle plugin for Claude Code and Codex

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

The plugin gives your agent:

- the `xle` MCP server: `xlsx_open`, `xlsx_read_range`, `xlsx_set_cells`, `xlsx_create`,
  `xlsx_format`, `xlsx_calc`, `xlsx_inspect`, `xlsx_diff`, `xlsx_save` and more;
- the `xle` skill, which tells the agent how to work on a workbook safely;
- in Claude Code, the `/xle:summary <file>` and `/xle:check <file>` commands and the
  `xle` command-line tool (`node launcher/xle.js cli …`).

This repository holds the plugin files and the prebuilt engine in
[Releases](https://github.com/{{REPO}}/releases). It contains no source code.

## Requirements

- Node.js 18 or later (the MCP server runs on Node).
- macOS (Apple silicon or Intel), Linux x64 or arm64 with glibc 2.17 or later, or Windows x64.
- Internet access to github.com on first use. No Rust, compiler or build step.

## Install in Claude Code

Type in a session (no restart; if it says "Run /reload-plugins", type that):

```text
/plugin marketplace add {{REPO}}
/plugin install xle@xle
```

From a terminal, `claude plugin marketplace add {{REPO}}` and `claude plugin install
xle@xle` do the same; an open session then needs `/reload-plugins`.

Update: `claude plugin marketplace update xle`, then `claude plugin update xle@xle`.
Remove: `claude plugin uninstall xle@xle`, then `claude plugin marketplace remove xle`.

## Install in Codex

In `codex`, type `/plugins`, choose **Add marketplace**, enter `{{REPO}}` and install
`xle` (start a new chat with `/new` if its tools do not show). Update with `codex plugin marketplace upgrade xle`; remove with
`codex plugin marketplace remove xle`.

## What happens on first use

The first time the MCP server starts, `launcher/xle.js`:

1. picks the engine for your platform from `release.json`
   (`xle-{{VERSION}}-<platform>.tar.gz`);
2. downloads it from this repository's GitHub Release. It only follows redirects to
   GitHub's own hosts (`github.com`, `objects.githubusercontent.com`,
   `release-assets.githubusercontent.com`);
3. checks its SHA-256 against the value pinned in `release.json`, and installs nothing if
   it does not match;
4. unpacks it into the plugin data folder and starts the server. Later sessions start
   from that folder without network access.

The download is about 8 MB. When a plugin update changes the engine version, the launcher
downloads the new engine once and deletes the old one.

### Offline, or behind a proxy

The launcher does not use proxy settings. Download the archive for your platform from
[Releases](https://github.com/{{REPO}}/releases) yourself and set `XLE_BUNDLE` to its
path in the environment your agent starts from. The launcher checks it against the same
pinned SHA-256.

You can also check a download by hand against `SHA256SUMS` in the release:

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing
```

### Check the install

```sh
node launcher/xle.js fetch           # downloads the engine, prints where it is
node scripts/smoke.mjs               # one MCP edit end to end, then the CLI
```

## Use

Ask for a task on a workbook, with an absolute path:

> Summarise /Users/me/Downloads/budget.xlsx.
>
> Set B4 on the Inputs sheet of /Users/me/model.xlsx to 1200, show me the diff, then save.

The agent stages edits in memory, checks them with `xlsx_diff`, and writes the file only
with `xlsx_save`.

## Platforms

| Platform | Archive |
|---|---|
| macOS Apple silicon | `xle-{{VERSION}}-darwin-arm64.tar.gz` |
| macOS Intel | `xle-{{VERSION}}-darwin-x64.tar.gz` |
| Linux x64 (glibc ≥ 2.17) | `xle-{{VERSION}}-linux-x64.tar.gz` |
| Linux arm64 (glibc ≥ 2.17) | `xle-{{VERSION}}-linux-arm64.tar.gz` |
| Windows x64 | `xle-{{VERSION}}-win32-x64.tar.gz` |

Each archive holds the `xle` command-line tool, the native engine as a Node addon
(`engine/xle.node`), the MCP server (`mcp/`) and `LICENSE-binary`. Alpine and other musl
Linux distributions are not supported yet.

## Licence

The prebuilt binaries are distributed under the terms in [LICENSE-binary](LICENSE-binary).
