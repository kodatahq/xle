# Quickstart

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.

## Install it from your agent

**Claude Code**: type these two lines in a session. xle works right away, no restart
(if Claude Code says "Run /reload-plugins", type that). A one-line welcome then confirms
it is ready: on your next message, or when your next session starts.

```text
/plugin marketplace add kodatahq/xle
/plugin install xle@xle
```

**Codex**: type `/plugins`, press → to the **Add Marketplace** tab, Enter, type
`kodatahq/xle`, Enter. Then press Enter on **xle** and choose **Install plugin**. About
30 seconds in all; xle works in the same chat, no restart. Codex asks you before xle
writes a file: choose **Always allow** to stop the question.

You need Node.js 18+. Nothing else (no GitHub account): the engine comes prebuilt and starts in under a second.

## Ask in plain words

Give the path to your file; you do not need to say "xle".

- "What's in ~/Downloads/report.xlsx?"
- "Fix the totals in ~/Documents/budget.xlsx"
- "Compare ~/v1.xlsx and ~/v2.xlsx"

Or type `/xle:demo` (Claude Code) for a one-minute tour on a sample workbook.

## What it does, and does not

It reads, edits, formats, calculates, audits and compares workbooks, adds rows, columns,
sheets and charts, and saves to a new file unless you ask to overwrite. Everything you did
not ask to change stays byte-for-byte. It runs on your machine: no Excel, no network, no
account.

It does not open password-protected files, run macros, refresh pivot tables, or edit
`.xls`/`.ods` in place (it converts them to `.xlsx`). Full list:
[what xle does](what-xle-does.md).

**Next**: [Examples](use-cases/README.md) · [Reference](reference/mcp-tools.md) ·
[Other ways to install](getting-started.md) (terminal, Claude Desktop, Cursor…) ·
[Troubleshooting](troubleshooting.md)
