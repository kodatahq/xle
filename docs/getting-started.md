# Getting started

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

Most people install it from inside their agent: see the [Quickstart](quickstart.md). This
page has every way to install it, with checks. Pick the one that matches where you work:

| You use | Install | You get |
|---|---|---|
| [Claude Code](#claude-code) | the xle plugin | `/xle:demo`, `/xle:summary`, `/xle:check`, the MCP tools, the skill and the `xle` command |
| [Codex](#codex) | the xle plugin | the MCP tools and the skill |
| [A terminal or scripts](#the-xle-command-line-tool) | the `xle` command | `xle summary`, `xle set`, `xle diff` and 40 more commands |
| [Another AI app](#the-mcp-server-in-another-app) (Claude Desktop, Cursor, VS Code, Windsurf…) | the MCP server | the `xlsx_*` tools |

Nothing is on npm or PyPI yet. Every path below installs from the GitHub repo
`kodatahq/xle`; no GitHub account or git credentials are needed.

## Before you start (all paths)

**Node.js 18 or later.** Check with `node --version`. If it is missing, install it from
https://nodejs.org (the LTS version).

Supported systems: macOS (Apple silicon and Intel), Linux x64 and arm64 (glibc), Windows
x64. No Rust and no build step: the engine comes prebuilt.

## Claude Code

Type these two lines in a Claude Code session:

```text
/plugin marketplace add kodatahq/xle
/plugin install xle@xle
```

The first registers the marketplace, the second installs the plugin. xle is active
in the same session: no restart. If Claude Code answers "Run /reload-plugins to apply",
type `/reload-plugins`.

From a terminal instead (for scripts or several machines), the same two steps:

<!-- norun -->
```sh
claude plugin marketplace add kodatahq/xle
claude plugin install xle@xle
```

A session that is already open says "Plugins changed. Run /reload-plugins to activate."

**Check it works:** type `/xle:demo`. Claude builds a small workbook in a temp folder,
changes one cell, shows you the diff ("Nothing else changed") and saves a copy. It takes
about 30 seconds. Once the plugin is installed, Claude Code shows a short welcome with things
to try, once per machine, above its next reply.

Then ask about your own files in plain words, with their paths: "What's in
~/Downloads/report.xlsx?", "Fix the totals in ~/Documents/budget.xlsx". Or:

- `/xle:summary /path/to/workbook.xlsx`: what the workbook holds, sheet by sheet.
- `/xle:check /path/to/model.xlsx`: formula errors and likely bugs, without changing it.

The plugin also brings the `xle` command-line tool, which Claude runs through the plugin's
launcher (`node <plugin folder>/launcher/xle.js cli …`). To use `xle` in your own terminal,
see [the command-line tool](#the-xle-command-line-tool).

Update: `claude plugin marketplace update xle && claude plugin update xle@xle`.
Remove: `claude plugin uninstall xle@xle && claude plugin marketplace remove xle`.

## Codex

In `codex`, type `/plugins`, press → to the **Add Marketplace** tab, press Enter, type
`kodatahq/xle` and press Enter (about 15 seconds: Codex clones the repo). Codex then says
"xle installed successfully": that is the marketplace, the plugin is not
installed yet. Press Enter on **xle**, choose **Install plugin** (another 15 seconds). The
tools work in the same chat, no `/new` or restart (Codex CLI 0.174). Codex runs xle's
read and edit tools without asking and asks before `xlsx_save` writes a file (**Always allow** stops the question). From a
terminal instead:

<!-- norun -->
```sh
codex plugin marketplace add kodatahq/xle
codex plugin add xle@xle
```

The marketplace points Codex at the prebuilt `plugin` branch, so nothing is compiled.

**Check it works:** ask "Show me an xle demo in a temp folder: create a small workbook,
change an input and show me the diff." Codex has no slash commands for plugins; you ask in
plain words. Pass absolute file paths: the server's working folder is the plugin folder,
not your project.

Update: `codex plugin marketplace upgrade xle`. Remove: `codex plugin remove xle@xle &&
codex plugin marketplace remove xle`.

## The `xle` command-line tool

<!-- norun -->
```sh
git clone --depth 1 --branch plugin https://github.com/kodatahq/xle.git ~/.xle
node ~/.xle/launcher/xle.js setup
```

The clone is about 80 MB on disk (the prebuilt engine for every platform; about 4 seconds on a fast connection). `setup` unpacks the
engine for your machine (about a second), writes a small `xle` command into
`~/.local/bin`, and tells you if that folder is not on your PATH yet, with the line to add
to your shell profile. It also prints the MCP settings used in the next section.

**Check it works** (open a new terminal first if setup asked you to change your PATH):

<!-- norun -->
```sh
xle --version
xle summary ~/.xle/samples/monthly-report.xlsx
```

`xle --help` lists every command; `xle set --help` (any command) explains one. The guides
use the files in `~/.xle/samples`; copy them somewhere to experiment:

<!-- norun -->
```sh
cp -r ~/.xle/samples ~/xle-samples && cd ~/xle-samples
```

```sh
xle summary monthly-report.xlsx
xle set monthly-report.xlsx -o october.xlsx 'Data!B11=48200' 'Data!C11=39100'
```
<!-- expect: monthly-report.xlsx: 2 sheets, 1 tables, 1 charts, 1 names -->
<!-- expect: Nothing else changed. -->
<!-- expect: wrote october.xlsx -->

The second command writes a copy with two new numbers, lists every cell that changed
(including the formulas that depend on them), and ends with `Nothing else changed.`: the
proof that the chart, the table and the formatting were not touched. Edits never change the
input file unless you pass `--in-place`.

Update: `git -C ~/.xle fetch --depth 1 origin plugin && git -C ~/.xle reset --hard FETCH_HEAD`.
Remove: `rm -rf ~/.xle ~/.local/bin/xle ~/.cache/xle-plugin`.

On Windows, run the same two install commands in PowerShell; `setup` writes `xle.cmd` to
`%USERPROFILE%\.local\bin` and tells you if that folder is not on your PATH yet.

## The MCP server in another app

Do the two install commands of [the command-line tool](#the-xle-command-line-tool) first.
`node ~/.xle/launcher/xle.js setup` ends with the exact settings for your machine, for
example:

<!-- norun -->
```json
{
  "xle": {
    "command": "/usr/local/bin/node",
    "args": ["/Users/you/.xle/launcher/xle.js"]
  }
}
```

Paste that entry inside the `"mcpServers"` object of your app's MCP settings file, then
restart the app:

| App | Settings file |
|---|---|
| Claude Desktop | macOS `~/Library/Application Support/Claude/claude_desktop_config.json`, Windows `%APPDATA%\Claude\claude_desktop_config.json` (or Settings > Developer > Edit Config) |
| Cursor | `~/.cursor/mcp.json` (all projects) or `.cursor/mcp.json` (one project) |
| Windsurf | `~/.codeium/windsurf/mcp_config.json` |
| VS Code (Copilot) | `.vscode/mcp.json`; there the object is called `"servers"` and each entry also needs `"type": "stdio"` |
| Claude Code without the plugin | run the `claude mcp add` line that setup prints |
| Codex without the plugin | run the `codex mcp add` line that setup prints |

If the file does not exist yet, create it with `{ "mcpServers": { …the entry… } }`.

**Check it works:** ask the app "Use the xle tools to summarise
~/.xle/samples/monthly-report.xlsx" (write the full path; some apps do not expand `~`).
You should see a call to `xlsx_open` and an overview: 2 sheets, a table, a chart and a
named cell.

The settings use the full path of `node` because desktop apps often start without your
shell's PATH. Use absolute file paths with the tools: relative paths resolve against the
folder the app starts the server in, which is rarely the one you expect.

## From a source checkout (developers)

Needs Rust (https://rustup.rs). From a clone of the `main` branch:

<!-- norun -->
```sh
cargo build --release -p xle-agent                                # the CLI, about a minute
./target/release/xle summary docs/samples/monthly-report.xlsx
cd bindings/node && npm ci && npm run build && cd ../..           # the MCP server's engine
claude mcp add xle -- node "$PWD/bindings/mcp/server.js"
```

`claude --plugin-dir .` loads the plugin straight from the checkout and builds the engine
on first use.

## Next

- [What xle does and does not do](what-xle-does.md)
- [Use cases](use-cases/README.md): six step-by-step examples on the sample files
- [CLI reference](reference/cli.md) and [MCP tools reference](reference/mcp-tools.md)
- [Troubleshooting](troubleshooting.md) and [FAQ](faq.md)
