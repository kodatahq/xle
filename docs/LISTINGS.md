# Listings: npm, PyPI, MCP Registry, Smithery, mcp.so, Claude and OpenAI directories

Everything here is prepared and tested; nothing has been published or submitted. Do the
steps in order: npm comes first, because the MCP Registry, Smithery's bundle and mcp.so
all point at `npx -y xle mcp`.

Already listed: Glama (`glama.json`) and awesome-codex-plugins.

| # | Listing | What you do | Waits on |
|---|---|---|---|
| 1 | npm `xle` (+ `@xlehq/*`) | create the `xlehq` org and a token, run the Release workflow | nothing |
| 2 | PyPI `xle` | add a pending trusted publisher (same workflow run as npm) | nothing |
| 3 | MCP Registry | `mcp-publisher login` + `publish` | 1 |
| 4 | Smithery | download the bundle, `smithery mcp publish` | 1 (same workflow run) |
| 5 | mcp.so | paste the repository URL in a form | 1 |
| 6 | Claude plugin directory | submit in the portal | the first `plugin` branch publish after this change (automatic on main) |
| 7 | OpenAI plugin directory (ChatGPT + Codex) | later: needs an OpenAI contact to allowlist the org | an OpenAI contact |

## What is in the packages

- **npm `xle`**: `npx -y xle mcp` starts the MCP server (stdio); `npx xle summary f.xlsx`
  etc. is the CLI. It depends on `@xlehq/node` (the engine, a native addon) and
  `@xlehq/mcp` (the server). `@xlehq/node` pulls in exactly one of 7 prebuilt per-platform
  packages (`@xlehq/node-darwin-arm64`, `-darwin-x64`, `-linux-x64-gnu`, `-linux-arm64-gnu`,
  `-linux-x64-musl`, `-linux-arm64-musl`, `-win32-x64-msvc`) through `optionalDependencies`,
  the way esbuild, Biome and SWC ship binaries: no postinstall script, no download from
  GitHub at install time, works with `--ignore-scripts` and behind npm mirrors.
  `package.json` carries `"mcpName": "io.github.kodatahq/xle"` for the MCP Registry.
- **PyPI `xle`**: one abi3 wheel per platform (CPython ≥ 3.9) with the engine compiled in,
  plus an sdist. `uvx xle summary f.xlsx` and `pip install xle` give the CLI and the Python
  API. It has no MCP server: see follow-up F1. Its README carries the
  `mcp-name: io.github.kodatahq/xle` marker (in an HTML comment) in case it is listed later.
- **`server.json`** (MCP Registry): npm package `xle` 0.1.0, stdio, argument `mcp`.
  `mcp-publisher validate` passes against the live registry.
- **MCP Bundle** `xle-0.1.0.mcpb` (Smithery): manifest from `distribution/mcpb/manifest.json`,
  the npm packages and the engines for macOS arm64/x64, Linux x64/arm64 (glibc) and
  Windows x64. Built by the Release workflow (`mcpb` artifact); every install-test job
  starts it and runs `tools/list` and `xlsx_open`.

Tested on this Mac (arm64) before the pull request: `npm pack` of all four packages,
install from the tarballs into an empty project, `npx xle summary`, `npx xle mcp`
(initialize + `tools/list`: 28 tools + `xlsx_open`); a real `npx -y xle mcp` from an empty
directory against a throwaway registry on 127.0.0.1; the wheel built with maturin and
installed in a fresh venv (`xle summary`, `import xle`, `uvx xle summary`); the `.mcpb`
validated with `mcpb validate`, unpacked and started (`tools/list`).

## 1. npm

1. Sign in at https://www.npmjs.com (create the account if needed). Turn on two-factor
   authentication: https://www.npmjs.com/settings/~/tfa (an authenticator app or a
   security key). npm requires it to publish.
2. Create the free organization **xlehq**: https://www.npmjs.com/org/create (plan:
   "Unlimited public packages", free). The `@xle` scope is taken; the scripts and package
   names already use `@xlehq`. If `xlehq` is taken by the time you do this, stop and see D1.
3. Check that the names are still free (they were on 2026-12-14):
   ```sh
   npm view xle            # must print "404 Not Found"
   npm view @xlehq/node    # same
   ```
4. Create a granular access token at https://www.npmjs.com/settings/~/tokens/granular-access-tokens/new:
   name `xle-release`, expiration 7 days, **Bypass two-factor authentication** ticked
   (the workflow cannot answer a 2FA prompt), Packages and scopes: **Read and write**,
   **All packages** (the packages do not exist yet, so they cannot be picked one by one),
   Organizations: `xlehq` read and write. Copy the token; do not paste it anywhere else.
5. Store it as the `NPM_TOKEN` secret of the `release` environment (you are prompted for the
   value, so it never lands in your shell history):
   ```sh
   gh secret set NPM_TOKEN --repo kodatahq/xle --env release
   ```
6. Do step 2 (PyPI) now, so one workflow run publishes both.
7. Run the Release workflow on `main` with **publish** ticked (and **github_release** left
   unticked: v0.1.0 is already released, and `main` has no engine change since v0.1.0):
   ```sh
   gh workflow run release.yml --repo kodatahq/xle --ref main -f publish=true -f github_release=false
   gh run watch --repo kodatahq/xle $(gh run list --repo kodatahq/xle --workflow release.yml --limit 1 --json databaseId -q '.[0].databaseId')
   ```
   The publish jobs start only after every install test (5 OSes, Alpine, Node 18,
   Python 3.9, the `npx -y` registry smoke and the MCP Bundle) has passed. Platform packages
   are published first, then `@xlehq/node`, `@xlehq/mcp`, `xle`. If the npm job fails
   halfway, the versions already published cannot be published again: publish the remaining
   tarballs by hand from the run's `npm-tarballs` artifact (`gh run download RUN_ID -n npm-tarballs`,
   then `npm publish FILE --access public` for each one not yet on npm).
8. Check, from an empty folder:
   ```sh
   npx -y xle --version
   npx -y xle mcp --help
   ```
9. Delete the token (https://www.npmjs.com/settings/~/tokens) and the secret
   (`gh secret delete NPM_TOKEN --repo kodatahq/xle --env release`), or keep them for the next
   release. Optional later: npm trusted publishing (no token) can be set per package at
   https://docs.npmjs.com/trusted-publishers once the packages exist.

## 2. PyPI

1. Sign in at https://pypi.org (create the account if needed; PyPI requires 2FA:
   https://pypi.org/manage/account/two-factor/).
2. Add a pending trusted publisher at https://pypi.org/manage/account/publishing/
   (section "Add a new pending publisher", tab GitHub):
   - PyPI Project Name: `xle`
   - Owner: `kodatahq`
   - Repository name: `xle`
   - Workflow name: `release.yml`
   - Environment name: `release`

   No token is involved: the workflow proves its identity to PyPI with GitHub's OIDC token.
3. The workflow run in step 1.7 publishes the wheels and the sdist. Check:
   ```sh
   uvx xle --version
   ```

## 3. Official MCP Registry

`server.json` is ready (name `io.github.kodatahq/xle`, npm package `xle` with argument
`mcp`). The registry checks that the npm package's `mcpName` matches, so npm must be
published first.

1. Install the publisher: `brew install mcp-publisher`.
2. You must be an **Owner** of the `kodatahq` GitHub org (plain membership is no longer
   enough). The browser/device login cannot publish to an org namespace today
   (https://github.com/modelcontextprotocol/registry/issues/1468), so use a token:
   create a classic personal access token with only the `read:org` scope at
   https://github.com/settings/tokens/new (expiration 7 days), then:
   ```sh
   cd xle                      # a checkout of main
   mcp-publisher validate      # ✅ server.json is valid
   mcp-publisher login github --token "$(pbpaste)"   # copy the token first; it is not echoed
   mcp-publisher publish
   ```
3. Check: https://registry.modelcontextprotocol.io/v0/servers?search=io.github.kodatahq/xle
4. Delete the token at https://github.com/settings/tokens.

For each later release: bump both `version` fields in `server.json` (step in RELEASING.md),
then `mcp-publisher publish` again.

## 4. Smithery

Smithery lists local stdio servers as MCP Bundles (`.mcpb`); `smithery.yaml` is no longer
used for this (the current CLI publishes "an MCP server URL or .mcpb bundle" only). The bundle
is built and tested by the same Release run (artifact `mcpb`, kept 7 days).

1. Download the bundle from the run of step 1.7:
   ```sh
   gh run download RUN_ID --repo kodatahq/xle -n mcpb   # → xle-0.1.0.mcpb (the run shows a warning if it is over Smithery's 25 MiB limit)
   ```
2. Install the CLI and sign in (opens the browser):
   ```sh
   npm install -g smithery@1.2.0     # needs Node 20+
   smithery auth login
   smithery namespace list           # your namespace; create/choose one on https://smithery.ai if asked
   ```
3. Publish under the `kodatahq` namespace (create it on https://smithery.ai when you sign
   in if `smithery namespace list` does not show it, then `smithery namespace use kodatahq`):
   ```sh
   smithery mcp publish ./xle-0.1.0.mcpb -n kodatahq/xle
   ```
   The namespace is only in this command: the bundle (`distribution/mcpb/manifest.json`)
   names the server `xle` and needs no Smithery-specific file.
4. Check the page at `https://smithery.ai/servers/kodatahq/xle` and fill in anything the
   form asks for from the texts below ("Short description", "Long description").

## 5. mcp.so

Free submission, reviewed before it goes live (a $69 "paid submission" skips the review; not
needed). Open https://mcp.so/submit?type=server, sign in if asked, and enter:

- **Repository URL**: `https://github.com/kodatahq/xle`
- **Name**: `xle`

The site fetches the details; review them and replace what it shows with:

- **Description**: the short description below.
- **Server config**:
  ```json
  { "mcpServers": { "xle": { "command": "npx", "args": ["-y", "xle", "mcp"] } } }
  ```
- **Tags** (if asked): excel, xlsx, spreadsheet, office, productivity, local

## 6. Claude plugin directory

Portal: https://claude.ai/directory/manage (needs a Pro, Max, Ultra, Team or Enterprise
plan; on Team/Enterprise an Owner submits). Docs: https://claude.com/docs/plugins/submit and
https://claude.com/docs/plugins/pre-submission-checklist.

The `plugin` branch fits the directory's rules: no `bin/` folder and well under 5 MB
(about 0.2 MB). It holds no engine: on first run the launcher downloads the archive for the
user's OS and CPU from the matching `plugin-engine-<version>-<key>` pre-release of
kodatahq/xle, checks it against the SHA-256 pinned in `release.json`, caches it in the
plugin data folder and runs offline from then on. Offline on first run, the tools answer
with a message that says why and where the engine comes from, and retry on the next call.
`plugin-branch.yml` publishes the branch and the release on each push to main;
`plugin-smoke.yml` then installs it the way a user does on Linux, macOS and Windows.

1. Run `claude plugin validate <plugin folder>`; fix anything blocking.
2. Portal: **Submit new** → **Plugin bundle**.
   - Repository: `kodatahq/xle`
   - Branch or tag: `plugin` (`main` is the default branch, so set it)
   - Plugin path: leave empty (the plugin is at the root of that branch)
   - **Validate**; listing details are read from `.claude-plugin/plugin.json` and the README.
3. **Data handling** answers:
   - Reads or stores personal data? It reads the Excel files the user names, on the user's
     machine; it stores nothing besides the engine and a "welcome shown" marker in the
     plugin data folder.
   - Sends data to services other than its declared connectors? No. The only network use is
     the one-time engine download (about 9 MB) from the GitHub releases of kodatahq/xle
     (checksum pinned); no user data is sent.
   - Retention: none; edits are held in memory until the user saves.
   - Intended for people under 18? No.
4. **Compliance**: the contact email Mathieu gives in the form; tick the four acknowledgements.
5. **Review and submit**: GitHub push webhook (default), then **Submit for review**.

## 7. OpenAI plugin directory (ChatGPT and Codex): later

Not now: there is no OpenAI contact yet. OpenAI accepts local (stdio) MCP plugins only from
partners it has allowlisted ("Desktop only" plugins, installed from the ChatGPT desktop app),
and the request goes through an OpenAI representative. xle is already in
awesome-codex-plugins, and Codex users can add the marketplace `kodatahq/xle`.

When there is a contact: portal https://platform.openai.com/plugins; docs
https://developers.openai.com/codex/submit-plugins,
https://developers.openai.com/plugins/deploy/submission and
https://developers.openai.com/plugins/deploy/desktop-only.

1. Verify the organization (individual or business) at
   https://platform.openai.com/settings/organization/general. The developer name shown in the
   directory comes from this verification; an unverified name is rejected.
2. Copy the organization ID from the same page and send the allowlisting request below to
   the OpenAI contact. Wait for confirmation.
3. Give yourself the Apps Management write permission (`api.apps.write`) at
   https://platform.openai.com/settings/organization/roles if you are not an Owner.
4. Build the ZIP from the plugin branch, without the Claude-only parts the portal rejects
   (hooks, commands, the Claude manifest):
   ```sh
   git clone --depth 1 -b plugin https://github.com/kodatahq/xle.git xle-openai
   cd xle-openai && rm -rf .git .claude-plugin .mcp.json hooks commands
   zip -r ../xle-openai.zip . && cd ..
   ```
   The root `plugin.json` (agent-plugins format, OpenAI fields under
   `extensions.com.openai`) and `mcp.json` (`node ${PLUGIN_ROOT}/launcher/xle.js`) are what
   the portal reads. The ZIP is well under 1 MB: the engine is downloaded on first run.
5. **Create plugin** → **Skills only** (the path for an approved local MCP plugin) →
   **Upload ZIP**. Fill in the fields from the texts below, add the test cases, and give the
   contact email Mathieu gives in the form; submit for review.

### Allowlisting request (paste)

> Subject: Local MCP plugin allowlisting request: xle (organization ID: ORG_ID)
>
> Hello, we would like to submit xle to the plugin directory as a desktop-only plugin with a
> local MCP server. xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes
> only the cells the user asks for, keeps charts, pivot tables, macros and formatting exactly
> as they were, and shows what changed. It has to run locally because it reads and writes
> the user's own files on disk; it has no server and sends no data anywhere. It is open
> source (AGPL-3.0) at https://github.com/kodatahq/xle and already ships as a Codex plugin
> (https://github.com/kodatahq/xle, branch `plugin`). Could you allowlist organization
> ORG_ID for local MCP submissions? Thank you, Mathieu Ripert

### Test cases (paste)

Positive (prompt → tools → expected):

1. "Create a small sample workbook in a temp folder with xle, change an input, recalculate
   and show me the diff." → `xlsx_create`, `xlsx_set_cells`, `xlsx_diff`, `xlsx_save` → a new
   workbook is saved; the reply lists only the changed input and the formulas that depend
   on it, and says everything else is byte-identical.
2. "What's in /path/monthly-report.xlsx?" (sample: https://github.com/kodatahq/xle/raw/main/docs/samples/monthly-report.xlsx)
   → `xlsx_open` → sheets Summary and Data, the table Monthly, one chart, one name.
3. "Add October to monthly-report.xlsx: revenue 48,200 and costs 39,100, and show me what
   changed." → `xlsx_open`, `xlsx_read_range`, `xlsx_set_cells`, `xlsx_diff`, `xlsx_save` → a
   new row in the Monthly table; profit and margin computed; the chart and other parts are
   unchanged.
4. "Check budget-with-mistakes.xlsx for formula mistakes. Don't change anything."
   (https://github.com/kodatahq/xle/raw/main/docs/samples/budget-with-mistakes.xlsx) →
   `xlsx_inspect` → lists the typed-in total and the range that stops short; no file
   written.
5. "Compare price-list-v1.xlsx and price-list-v2.xlsx." (same folder) → `xlsx_diff` with
   `against` → the changed prices, cell by cell.

Negative (xle should not be used):

1. "What is the capital of Australia?"
2. "Write a short poem about spreadsheets."
3. "Convert this Word document to PDF."

## Texts

**Name**: xle

**Subtitle (30 characters max)**: Edit Excel without breaking it

**Short description (under 100 characters)**: Edit Excel files (.xlsx, .xlsm) without breaking them: only the cells you ask for change.

**Long description**:

> xle lets your AI agent open, read, edit, calculate and create Excel files without breaking
> charts, formulas or macros. It changes only the cells you ask for, keeps charts, pivot
> tables, macros and formatting exactly as they were, and shows you what changed: every edit
> ends with a diff that lists the changed cells and checks that nothing else moved.
>
> - Understand a workbook in a few hundred tokens: sheets, tables, names, formulas, charts, pivots.
> - Edit safely: set cells, fill templates, add rows, columns, sheets, tables, charts, notes and links.
> - Compute: recalculate, run what-ifs without writing anything.
> - Check a model for errors, typed-in totals and ranges that stop short.
> - Create workbooks from scratch or from CSV; import .xls, .xlsb and .ods; export CSV.
> - Compare two versions cell by cell.
>
> Runs locally: no Excel, no account, and your files never leave your machine. On
> SpreadsheetBench, 84% of tasks done right with the file left intact with xle, against 68%
> with Python + openpyxl (same agent and model). Open source (AGPL-3.0) with a commercial
> licence available.

**Install line**: `npx -y xle mcp` (any MCP client), or in Claude Code
`/plugin marketplace add kodatahq/xle` then `/plugin install xle@xle`.

**Links**: website https://xle.mrpt.dev/ · source https://github.com/kodatahq/xle ·
support https://github.com/kodatahq/xle/issues · privacy https://github.com/kodatahq/xle/blob/main/docs/privacy.md ·
licence https://github.com/kodatahq/xle/blob/main/LICENSE

**Category**: Productivity. **Keywords**: excel, xlsx, spreadsheet, lossless, mcp.

**Icon**: `distribution/icon.png` (512 × 512, the site's favicon mark).

## Decisions for you

- **D1. npm scope.** The packages use `@xlehq` (`@xle` is taken). If the `xlehq` org
  cannot be created, pick another scope; renaming touches `bindings/*/package.json`,
  `scripts/release/stage-npm.mjs` and the docs.
- **Settled**: the Claude plugin downloads its engine from the GitHub release (no `bin/`,
  under 5 MB); Smithery namespace `kodatahq`; the reviewer contact email is the one Mathieu
  gives in each form (not written in the repo); the OpenAI directory waits for a contact.
- **D6. Privacy page.** `docs/privacy.md` is a draft written from what the code does (no
  telemetry, no network calls besides installs and the checksum-pinned engine download).
  Read it before the Claude submission links to it.

## Follow-ups (not started)

- **F1. Python-native MCP server**, so `uvx xle mcp` works without Node and PyPI can be
  listed in `server.json` too. Today the MCP tools live in `bindings/mcp/tools.js` (Node);
  the Python package already has the same engine entry point (`xle.agent_call`).
- npm provenance (`--provenance`) now that the repo is public; npm trusted publishing
  instead of a token.
