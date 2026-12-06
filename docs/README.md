# xle documentation

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

## Start here

1. [Quickstart](quickstart.md): install from inside Claude Code or Codex, three things to
   ask, what xle does and does not do. One screen.
2. [Examples](use-cases/README.md): six step-by-step tasks on sample files.
   - [Update a monthly report without breaking its chart](use-cases/monthly-report.md)
   - [Fill a template](use-cases/fill-template.md)
   - [Build a model from scratch](use-cases/build-a-model.md)
   - [Audit a workbook for errors](use-cases/audit-a-workbook.md)
   - [Import a CSV and format it](use-cases/import-csv.md)
   - [Compare two versions](use-cases/compare-versions.md)

## Reference

- [Other ways to install](getting-started.md): from a terminal, the `xle` command line, and
  other AI apps (Claude Desktop, Cursor, VS Code…) through MCP.
- [What xle does and does not do](what-xle-does.md): the problem it solves and its limits.
- [CLI reference](reference/cli.md): every `xle` command, with an example.
- [MCP tools reference](reference/mcp-tools.md): every tool the AI agent can call.
- [Troubleshooting](troubleshooting.md): error messages and what to do.
- [FAQ](faq.md)

Every shell example in these pages runs in CI (`scripts/docs/run-examples.mjs`), and the
sample files are in [samples/](samples/).

## Project notes (for contributors)

- [First-run walkthrough](first-run-walkthrough.md): a new user's install and first steps,
  timed, before and after the newcomer docs.
- Installing and packaging the plugin: [install-plugin.md](install-plugin.md),
  [plugin-distribution.md](plugin-distribution.md), [RELEASING.md](RELEASING.md),
  [ci.md](ci.md).
- Evaluations and benchmarks: [agent-eval.md](agent-eval.md),
  [agent-eval-arms.md](agent-eval-arms.md), [agent-eval-complete.md](agent-eval-complete.md),
  [agent-surfaces.md](agent-surfaces.md), [benchmark-results.md](benchmark-results.md),
  [ssb-v1-official.md](ssb-v1-official.md),
  [competitors.md](competitors.md).
- Launch and site: [early-access.md](early-access.md), [hosted-trial.md](hosted-trial.md).
