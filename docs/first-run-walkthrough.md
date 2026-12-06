# First-run walkthrough

Round 2 (2026-12-05) made the in-agent install the main path and measured how often a fresh
agent picks xle on its own. Round 1 (2026-12-04, below it) fixed the install paths and the
newcomer docs.

## Round 3 (2026-12-06): edit replies

Three things seen in real sessions on `monthly-report.xlsx` ("Add October …: revenue 48,200,
costs 39,100"): the agent also changed the report month in `Summary!B1` on its own; the Codex
reply did not say that nothing else changed; and in Claude Code the first calls of
`xlsx_find`, `xlsx_set_cells` and `xlsx_save` used guessed argument names (tool schemas load
on demand there). Changes:

- **Only what was asked.** The server instructions, the skill (a short "Every edit" block at
  the top) and the `xlsx_set_cells` / `xlsx_fill_template` descriptions say to change only the
  cells asked for and to ask before touching any other.
- **The proof, in one line.** The diff now builds the line to end a reply with ("Only Data!B11
  and Data!C11 changed (plus 8 formula result(s) that depend on them); everything else is
  byte-identical."). `xlsx_save` and `xlsx_diff` return it, and every CLI write prints it as
  `in one line (end your reply with it): …`; Codex mostly edits through the CLI.
- **Argument names.** The instructions list the arguments of the most used tools; common
  guesses are accepted (`file_path`, `query`, `cells`, `output_path`, `range`, `{cell: value}`
  maps, `address`); a missing argument names what the tool takes and what it got.

Eight fresh sessions per arm, same eight prompts (three times the October prompt, then a new
month, two budget edits, a price change and a correction), copies of the samples in a temp folder:

| | Claude Code `-p` before → after | Claude Code terminal before → after | Codex `exec` before → after |
|---|---|---|---|
| sessions with an unasked edit | 3 → 0 | 3 → 0 | 3 → 0 |
| reply ends with the one-line check | 0 → 8 | 1 → 8 | 0 → 7 |
| reply says nothing else changed, in any words | 8 → 8 | 8 → 8 | 0 → 7 |
| first calls with wrong argument names | 0 → 0 | 0 → 0 | 0 → 0 |

The wrong-name first calls did not happen in these 48 sessions (Claude loaded the schemas
first each time); the guesses from the real session are covered by `server.test.js`.

## Round 2 (2026-12-05): install from inside the agent, ready to go

Claude Code 2.1.333 (Opus 5.5, Claude subscription), Codex CLI 0.174 (plugin plumbing only,
no Codex model). Installs ran in a fresh, empty `HOME` with only a git credential helper
(what `gh auth setup-git` gives), against the real private repo. The interactive `/plugin`
screens could not be driven there (no login in a sandboxed `HOME`), so the in-session
behaviour below comes from Claude Code's own messages and the timings from the equivalent
`claude plugin …` commands, which do the same work.

### Steps and time to first success

| | Before | After |
|---|---|---|
| **Claude Code**: where | a terminal, outside the agent | in the session |
| steps | leave the agent, 2 commands (`marketplace add … --sparse .claude-plugin`, `plugin install`), start a new session, ask | type 2 lines (`/plugin marketplace add kodatahq/xle`, `/plugin install xle@xle`), ask |
| waits | 3.3 s + 5.8 s, then a restart | 5.0 s + 5.4 s, no restart: Claude Code activates a plugin installed from `/plugin` ("The installed plugin is now active"), or says "Run /reload-plugins to apply" when it holds the reload |
| **Codex**: where | a terminal | `/plugins` in the session, or a terminal |
| steps | 2 commands, the first with `--ref plugin`, new session, ask | `/plugins` → Add marketplace → `kodatahq/xle` → install, ask (or the 2 commands with no flags) |
| trap | `/plugins` → Add marketplace has no ref field: it installed the source repo, which compiles the engine with Rust (minutes; fails without Rust). So did the CLI without `--ref plugin`. | `main` now has a Codex marketplace pointing at the prebuilt `plugin` branch: every way in gets the prebuilt engine |
| waits | 9.6 s + 0.1 s | 7.4 s + 8.8 s (the plugin is cloned at install instead of at add) |
| **Both**: engine on first use | 0.37 s to the first `xlsx_open` result, no setup command | same |
| first task in a fresh session | 14–26 s (median 17 s) | 14–28 s (median 17 s) |
| first-run welcome | none | once per machine (below) |

Time to first success is about 10 s of install plus the first task (median 17 s); the restart
and the Rust trap are gone. Plain `/plugin marketplace add kodatahq/xle` clones `main`
(101 MB) where `--sparse .claude-plugin` cloned 1.8 MB; `/plugin` has no sparse option, and
a one-line install matters more. (`kodatahq/xle#plugin` would take 4.4 s, but it is a
harder line to read.)

### Unprompted pick-up

Five vague prompts that never mention xle ("fix the totals in …/budget.xlsx", "add a Q3
column to this report: …", "what's in this spreadsheet? …", "make a chart of sales by month
in …", "compare these two versions: … and …"), 3 fresh `claude -p` sessions each, in the
owner's normal environment (160+ tools, other plugins, and Anthropic's own `xlsx` skill
competing), from a folder whose path says nothing about xle. The plugin under test was
loaded with `--plugin-dir` and the installed one turned off for the session. Script:
[`scripts/eval/pickup.py`](../scripts/eval/pickup.py); success is checked on the saved
files (totals fixed, Q3 column with the chart kept, a chart added) or the answer (sheets
and chart named; the price, discount and new row in the comparison).

| 15 sessions per arm | Before (`main`) | After: wording | After: + welcome in result | After: + welcome hook | Final: hook also on `xle` in Bash |
|---|---|---|---|---|---|
| picked xle unprompted | 15 | 15 | 15 | 15 | **15** |
| task succeeded | 15 | 15 | 15 | 15 | **15** |
| detour through Python/openpyxl or `unzip` | 4 (all 3 "compare" runs opened both files with openpyxl first) | 1 | 0 | 0 | **0** |
| first-run welcome reached the user | – | 10 (model relays it) | 9 | 14 | **15** |
| median time per task | 17 s | 19 s | 19 s | 18 s | 17 s |

Pick-up was already complete before this round, so the work went into doing it cleanly:
the skill description now names the everyday asks (what is in a file, fix totals, add a
column, chart, compare versions) and says to prefer xle over openpyxl/pandas and other
spreadsheet skills; the server instructions point "compare two files" at `xlsx_diff` and
charts/validation at `xlsx_features` instead of unzipping; `xlsx_diff` starts with "Compare
two versions of a workbook". In Claude Code the MCP tools are deferred behind tool search;
every session found them with one search, guided by the skill.

**28 tools.** Not regrouped: in Claude Code the schemas are loaded on demand and pick-up and
success were 100%, so fewer, bigger tools would buy nothing measurable and would cost every
existing prompt, test and reference. In clients that load every schema up front (Codex,
Claude Desktop) the 28 tools are about 41 KB of JSON (~10k tokens); worth measuring when a
Codex model can be run.

### First-run welcome

Right after install, the user sees one line: what xle does, three things to ask, and
`/xle:demo`. In Claude Code a `MessageDisplay` hook puts it on screen above Claude's first
reply after install, in a new session or one that was already open (Claude Code has no
install event). It is display only (`displayContent`): the model never sees it, and it has no
label. A `systemMessage` from `SessionStart` or `UserPromptSubmit`, used before, always shows
as `SessionStart:startup says: Welcome to xle: …`. Before that, it waited for the first xle
tool call, so a user who had just installed saw nothing. Asking the model to relay a note in
the tool result reached the user in 9–10 of 15 sessions (it gets dropped after multi-step
edits). The other hooks only notice `/xle:demo` (the tour itself) and use the welcome up
quietly. Codex reads the same `hooks/hooks.json` from a plugin
(with `PLUGIN_ROOT`/`PLUGIN_DATA`, which the commands fall back to), but it runs a plugin's
hooks only after the user trusts them in `/hooks` and has no install event either; until then
Codex, like other clients, gets the note at the top of the first tool result. Hook and server
share the marker, so it still shows once. A marker in the plugin data folder makes it once per machine; `XLE_NO_WELCOME=1`
turns it off.

Two things must not use the welcome up before the person sees it. Through Bash, the hook
counts only commands where `xle` is the program run (first word, after `|`, `&&`, `;`…, or a
path ending in `/xle`), not a word in the arguments: a bot's `gh pr list -R kodatahq/xle`
once set the marker on the owner's machine. And headless sessions (`claude -p`, the SDK,
bots; Claude Code sets `CLAUDE_CODE_SESSION_ATTENDED=0`) show nothing and leave the marker
alone. That includes chats in SDK hosts such as Orca (`CLAUDE_CODE_ENTRYPOINT=orca`): there a
person's chat looks the same to the hook as a bot or a worker, and the host does not print
`systemMessage`, so the welcome waits for the first terminal or IDE session. On 2026-12-05 an
Orca bot used it up anyway: the bot's session still had the hooks of an older plugin version
loaded (from before the Bash and headless checks), and a session keeps the hooks it started
with even after the plugin is updated.

Where it is shown, the hook also adds one line for the model (`additionalContext`: the plugin
was just installed, suggest `/xle:demo`), since `systemMessage` reaches only the screen.
Checked in a real `claude` terminal session (pty, sandbox `HOME`, a local stub API): the
welcome prints at startup as `SessionStart:startup says: Welcome to xle: …`, the model line
reaches the first API request, a second session shows nothing, and `claude -p` (plain and
with entrypoint `orca`) prints nothing and leaves the marker unset.

### Friction removed

| # | Friction | Fix |
|---|---|---|
| 1 | Install meant leaving the agent for a terminal | Two lines typed in the session (Claude Code), `/plugins` (Codex) |
| 2 | "Start a new session" after installing | No restart: Claude Code activates the plugin or asks for `/reload-plugins`; docs say so |
| 3 | Codex in-app install (and the CLI without `--ref plugin`) built the engine from source with Rust | `main`'s Codex marketplace points at the prebuilt branch |
| 4 | No sign of what xle is the first time it runs | One-time welcome |
| 5 | Agents compared versions with openpyxl and checked charts with `unzip` before using xle | Skill trigger, server instructions, `xlsx_diff` description |
| 6 | No one-screen start: README opened with a four-row install table and a 196-line guide | `docs/quickstart.md` (CI keeps it under 50 lines); README and docs index lead with it, then Examples, then Reference |
| 7 | "What xle does not do" said tables, names, notes, links and pictures were unsupported | Corrected |

### Left

- Drive the interactive `/plugin` and `/plugins` screens with a logged-in throwaway
  account, to confirm the in-session activation message on a first install.
- Codex: confirm whether a plugin installed from `/plugins` is usable in the same chat
  (the Quickstart says to use `/new` if its tools do not show), and measure pick-up with a
  Codex model.
- The plugin branch gets the hook, the new skill text and the server changes when this is
  merged (the `Plugin branch` workflow rebuilds it).

## Round 1 (2026-12-04)

A brand-new user's install and first steps on each path, timed, before and after the
newcomer work (getting-started guide, use cases, references, CLI and MCP message fixes,
`launcher/xle.js setup`). Everything ran in a fresh, empty `HOME` (no `~/.claude`,
`~/.codex`, git config or SSH keys), on an Apple-silicon Mac with a fast connection,
Claude Code 2.1.333 and Codex CLI 0.174. Claude Code ran on a Claude subscription; no
Codex model was called (only its plugin and MCP plumbing).

Git access to the private repo was given the way the guide now says (a credential helper,
as `gh auth setup-git` installs). The "after" plugin was built from this branch and served
from a local copy of the repo; network timings for "after" use the real GitHub repo, which
holds a plugin branch of the same size.

### Timings

| Path | Before | After |
|---|---|---|
| **Claude Code plugin**: marketplace add | 4.0 s (90 MB clone of `main`) | 2.8 s (`--sparse .claude-plugin`, 1.6 MB) |
| plugin install | 5.0 s | 5.2 s |
| `/xle:demo` (create, edit, recalc, diff, save) | 24 s, worked | 22 s, worked |
| **Codex plugin**: marketplace add + plugin add | 8.7 s | 8.7 s (same commands, now documented with checks) |
| first MCP call (engine unpacked) | 0.3 s | 0.3 s |
| **`xle` CLI on its own** | README's `npx -y xle`, `pip install xle`, "binary from GitHub releases": all fail (not published, no releases). Only working way: clone `main` (12 s) + `cargo build` (68 s, needs Rust; add ~1 min to install Rust) = **80 s+, Rust required** | `git clone --depth 1 --branch plugin` (4.0 s) + `node ~/.xle/launcher/xle.js setup` (< 1 s) = **~5 s, no Rust** |
| **MCP server in another client** (Claude Code via `--mcp-config`, standing in for Claude Desktop/Cursor) | README's `npx -y @xlehq/mcp`: npm 404. From source: clone + `cargo build` + `npm ci && npm run build` = **144 s, Rust required**, then hand-written config; first summary 12 s | same 5 s install as the CLI; `setup` prints the exact JSON; first summary **8 s** |

Before, two of the four paths had no working documented install at all; the working
fallback took 2.5 minutes and a Rust toolchain. After, every path installs in under 15
seconds of commands, plus reading.

### Friction log (before), and what changed

| # | Where | What happened | Fix |
|---|---|---|---|
| 1 | README | The first install commands shown (`npx -y xle`, `claude mcp add xle -- npx -y @xlehq/mcp`, `pip install xle`) fail with npm 404 / nothing found: the packages are not published. The working plugin install is a link at the end of a table. | README leads with a four-row install table that works today; the unpublished packages are in their own section, marked as not working yet. |
| 2 | README | No one-sentence answer to "what is this?": it starts with "Lossless round-trip XLSX editing" and the internal mechanics. | One plain sentence, used verbatim in the README, docs, plugin manifests, skill, `xle --help` and the MCP server instructions; CI checks it stays identical. |
| 3 | README | "Known limitations" said: no new sheets, no row insertion, no style authoring, no formula evaluation. All four exist. | Rewritten; full list in docs/what-xle-does.md. |
| 4 | Plugin install | Without a git credential, `marketplace add` fails (clear message from Claude Code). The doc said a credential "such as the one `gh auth login` stores", but `gh auth login` alone does not always set up git. | Getting started: `gh auth login` **and** `gh auth setup-git`, plus a one-line check (`git ls-remote …`). |
| 5 | Plugin install (macOS) | When the macOS keychain helper is blocked (locked keychain, hidden dialog), git hangs silently and Claude Code reports `Git clone timed out after 120s`. | Troubleshooting entry with the cause and a check. |
| 6 | Codex | `xlsx_save` without `out_path` answered `error: path is required` although `path` was given. | `out_path is required: where to write the edited workbook. Pass a new file name to keep the original…`; a workbook made with `xlsx_create` now saves at its own path when `out_path` is omitted. |
| 7 | Codex / desktop apps | A relative path resolves against the server's folder (the plugin folder in Codex) and failed with a bare `ENOENT`. | `no file at …/report.xlsx (the relative path "report.xlsx" was resolved against the server's working directory, …; pass an absolute path). To make a new workbook, use xlsx_create.` |
| 8 | CLI | No standalone install; the plugin's own `bin/xle` was undocumented outside Claude Code. | `node ~/.xle/launcher/xle.js setup` installs an `xle` command, says if the folder is not on PATH, and prints MCP settings for any client. |
| 9 | CLI | `xle --help` is ~100 dense lines with no starting point; `xle set --help` printed the same 100 lines. | `--help` opens with the sentence and a START HERE block; `xle COMMAND --help` (and `xle help COMMAND`) prints only that command, its notes and the TARGET/ASSIGN/STYLE notes it uses. |
| 10 | CLI | A typo (`xle sumary`) gave `unknown command`. | Adds `did you mean xle summary?`. |
| 11 | CLI | A CSV passed by mistake gave `zip error: invalid Zip archive: Could not find EOCD`. | `not an Excel workbook: … A CSV or text file has to be imported first (xle import FILE.csv -o FILE.xlsx …)`; a truncated file says `damaged or incomplete`. |
| 12 | CLI | No way to fill a range from the command line (`'A2:A6=…'` said "pass an array" but only `--edits` JSON could). | `'A2:A6=[2027,2028,2029,2030,2031]'` and `'A1:B2=[[1,2],[3,4]]'` work. |
| 13 | CLI (bug) | `xle add-sheet … 'B2:B5==SUMIF(…)'` wrote the formulas without results, so a chart of the new sheet was refused ("no numbers to plot") and reads showed blanks. The note also said the sheet was added "(empty)". | `add-sheet` computes and stores results like `set`; the note no longer says "(empty)". |
| 14 | CLI/MCP (bug) | A circular formula (`B2==UPPER(B2)`, `F2==F2+1`) stored the calculator's internal `#CIRC!` as an error value, which is not an Excel error code (Excel may offer to repair the file); `--as-values` even wrote it as the cell's value. | Such results are "not computed: circular reference …"; nothing invalid is stored; `--as-values` refuses. Regression test added. |
| 15 | CLI | `xle find` showed dates as serial numbers (`46208`) while `read` shows `2026-07-05`. | `find` shows date-formatted cells as ISO dates. |
| 16 | CLI | `xle check` printed `raised 10% (0 → 1)` and `Forecast!D2 "" ← …`. | `raised 10% (an input of 0 is set to 1)`; empty labels are left out. |
| 17 | MCP | `xlsx_create` with cells printed `set 0 cell(s)` then `set 1 cell(s)`. | Only the real count is shown, and where `xlsx_save` will write. |
| 18 | Docs | Examples quoted sheet names with spaces in double quotes (`"'By region'!A1"`), which bash and zsh expand (`event not found`) in an interactive shell. | Guides use `'By region!A1'` (works without inner quotes); CI rejects `!` inside double quotes in examples. |
| 19 | Docs | No guide for any everyday task, no sample files, no troubleshooting page. | docs/: getting started, what xle does/does not do, six use cases on shipped samples, CLI and MCP references, troubleshooting, FAQ. Every shell example runs in CI. |
| 20 | MCP README | Said "Formula results are not recalculated", the opposite of current behaviour. | Corrected. |

### What is left

- The plugin branch gets the new launcher (`setup`), README and `samples/` when this
  change is merged (the `Plugin branch` workflow rebuilds it). Until then the CLI path in
  the guide works with the older launcher only as `~/.xle/bin/xle`.
- Codex was not driven by a model (Claude subscription only); its plugin install and the
  MCP server it starts were tested directly.
- Windows was not walked through.
