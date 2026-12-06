# Troubleshooting

Problems people hit when they start with xle, and what to do. Most of them come from the
[first-run walkthrough](first-run-walkthrough.md).

## Installing

### `Failed to add marketplace … HTTPS authentication failed` or `Repository not found`

The repo is public, so git needs no credential. Check that git reaches GitHub on its own:

<!-- norun -->
```sh
GIT_TERMINAL_PROMPT=0 git ls-remote https://github.com/kodatahq/xle.git HEAD   # must print one line
```

If that fails, a proxy, a firewall or a stale credential helper is in the way: an old
GitHub token stored in the keychain can make git fail even for a public repo. Remove it
(`git credential reject` with `host=github.com`, or the keychain entry) and try again.

### The marketplace add or a `git clone` hangs, then `Git clone timed out after 120s`

On macOS, git asks the keychain for GitHub credentials first (the `osxkeychain` helper
that comes with Xcode's git). If the keychain is locked or a permission dialog is waiting
behind other windows, git waits silently. Look for a keychain dialog and allow it, or
unlock the keychain (`security unlock-keychain`). To check git on its own:

<!-- norun -->
```sh
GIT_TERMINAL_PROMPT=0 git ls-remote https://github.com/kodatahq/xle.git HEAD   # should answer within a second or two
```

### `npm error 404 Not Found - GET https://registry.npmjs.org/xle` (or `@xlehq/mcp`, or `pip install xle` finds nothing)

The npm and PyPI packages are prepared but **not published**. Install from the GitHub
repo instead: the [plugin](getting-started.md#claude-code) or
[the command-line tool](getting-started.md#the-xle-command-line-tool).

### `/xle:demo` is not a known command, or the `xlsx_*` tools are missing

Type `/reload-plugins` (or start a new session): a session that was open when the plugin
was installed from a terminal loads it only then. Check the plugin is there and enabled:

<!-- norun -->
```sh
claude plugin list          # shows xle@xle, enabled
claude mcp list             # shows plugin:xle:xle … connected
```

If the server is listed but not connected, run its launcher by hand to see the error:

<!-- norun -->
```sh
node ~/.claude/plugins/cache/xle/xle/*/launcher/xle.js fetch
```

### Only one tool, `xlsx_status`, is available

The engine is not ready on this machine. Call `xlsx_status` (or ask the agent to) to see
why. On the supported systems (macOS, Linux x64/arm64 with glibc, Windows x64) this means
the prebuilt archive did not verify; on others (Alpine/musl, FreeBSD) the plugin builds
the engine from source, which needs Rust (https://rustup.rs) and takes a few minutes. The
tools appear by themselves when the build finishes.

### `node: command not found`, or a syntax error from `launcher/xle.js`

The plugin and the MCP server need Node.js 18 or later. Check with `node --version` and
install the LTS version from https://nodejs.org.

### `xle: command not found` after `setup`

`setup` installs the command in `~/.local/bin`. If that folder is not on your PATH, setup
printed a line to add to `~/.zshrc` or `~/.bashrc`:

<!-- norun -->
```sh
export PATH="$HOME/.local/bin:$PATH"
```

Open a new terminal afterwards. Or install the command elsewhere:
`node ~/.xle/launcher/xle.js setup --bin /usr/local/bin`.

### The MCP server does not start in Claude Desktop, Cursor or VS Code

- Use the exact settings `node ~/.xle/launcher/xle.js setup` prints: they contain the full
  path to `node`, because desktop apps often start without your shell's PATH.
- Restart the app after editing its settings file. Check the file is valid JSON (a missing
  comma is the usual cause).
- VS Code uses `"servers"`, not `"mcpServers"`, and each entry needs `"type": "stdio"`.

## Using it

### `no file at /some/folder/report.xlsx (the relative path … was resolved against the server's working directory …)`

The MCP tools resolve relative paths against the folder the server runs in: your project
in Claude Code, the plugin folder in Codex, often your home or `/` in desktop apps. Pass
absolute paths (`/Users/you/Documents/report.xlsx`).

### `not an Excel workbook: .xlsx and .xlsm files are zip packages and this file is not one`

The file is a CSV, a text file, or something else with an `.xlsx` name. Import a CSV first:

```sh
xle import sales-2026-q3.csv -o sales.xlsx
```
<!-- expect: imported 61 rows -->

### `this is a legacy .xls file or a password-protected workbook`

- An old `.xls`: convert it with `xle import old.xls -o new.xlsx` (formatting, charts and
  macros are not carried over; the conversion lists what was left out).
- A password-protected workbook: remove the password in Excel (File > Info > Protect
  Workbook > Encrypt with Password, clear it) and save, then try again.

### `cannot open the workbook: the file is damaged or incomplete`

The download or copy was cut short, or the file is not really a workbook. Open it in
Excel: if Excel offers to repair it, save the repaired copy and use that.

### `set needs -o OUT or --in-place (or --dry-run)`

Write commands never overwrite the input unless you say so. `-o new.xlsx` writes a copy;
`--in-place` overwrites the file; `--dry-run` shows what would change:

```sh
xle set price-list-v1.xlsx --dry-run 'Prices!D2=31'
```
<!-- expect: dry run: nothing written -->

### `resolves to Data!A2:A6 (5 cells); pass an array`

A single value was given for a range. Give one value per cell as a JSON array, or one
formula for the whole range with `==`:

```sh
xle set price-list-v1.xlsx -o out.xlsx 'Prices!F2:F4=[1,2,3]' 'Prices!G2:G6==D2*2'
```
<!-- expect: Prices!F3 (via Prices!F2:F4): (empty) → 2 -->

### `event not found` (bash or zsh) or a target that loses its sheet name

Shells treat `!` inside double quotes specially. Put every target in **single quotes**:
`'Data!B2'`, `'By region!A1:B5'`. A sheet name with spaces needs nothing more.

### `cannot resolve "Revenu" (not a table, defined name, sheet or A1 range)`

The name is misspelled or does not exist. The error lists the tables, names and sheets the
file has; `xle summary FILE` shows them too.

### `unknown command "sumary"; did you mean xle summary?`

A typo. `xle --help` lists the commands; `xle COMMAND --help` explains one.

### `not computed …` in a report

xle stores a formula's result only when it can trust it. "not computed" lines say which
formulas it left alone and why (a function its calculator does not implement, a circular
reference, a value it could not reproduce). Nothing is wrong with the file: Excel
calculates those formulas when it opens it. To see values from a tool that does not
calculate (pandas, a preview), open and save the file in Excel once.

### `ATTENTION` instead of `Nothing else changed.`

The check found a difference outside the cells you edited. After an xle edit this should
not happen: keep the original, and please report it with the command you ran. When you
compare two files edited by people (`xle diff a.xlsx b.xlsx`), additions (a new sheet, name,
chart, notes or rule) are listed without `ATTENTION`, and `ATTENTION` lists what was already
there and changed (a restyled chart, a name pointing elsewhere, rewritten styles).

### Excel says "We found a problem with some content"

Please report it: run `xle diff original.xlsx edited.xlsx` and send the output with the
command you ran. Keep using the original meanwhile; xle never changes the input file
unless you pass `--in-place` (or save over it with `xlsx_save`).

### A pivot table shows old numbers

xle does not compute pivot tables. When their source data changes it marks them to refresh
when Excel opens the file; if your Excel has that disabled, use Data > Refresh All.

### A refusal: `refused: …`

xle refuses changes it cannot make without breaking the file (copying a sheet with a
chart, deleting a sheet that formulas use, inserting columns inside a table, editing part
of an array formula). The message says why and, when there is one, the alternative. It
never half-applies a change.
