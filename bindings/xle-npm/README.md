# xle

xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you
ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows
you what changed.

## MCP server

Register it with any MCP client as a stdio server:

```sh
npx -y xle mcp
```

For example `claude mcp add xle -- npx -y xle mcp`, or in a client's JSON config:

```json
{ "mcpServers": { "xle": { "command": "npx", "args": ["-y", "xle", "mcp"] } } }
```

## Command line

```sh
npx xle summary report.xlsx
npx xle read report.xlsx 'Sales!A1:F20'
npx xle set report.xlsx -o out.xlsx 'Inputs!B4=1200'
```

Prebuilt for macOS (arm64, x64), Linux (x64, arm64; glibc and musl) and Windows (x64);
no Rust toolchain needed: npm installs only the engine for your platform
(`@xlehq/node-<platform>`, through `optionalDependencies`). Also available as
`pip install xle` / `uvx xle` and as a standalone binary on the
[GitHub releases page](https://github.com/kodatahq/xle/releases).

Source, docs and licence: https://github.com/kodatahq/xle (AGPL-3.0-only, or a commercial
licence).

<!-- MCP Registry ownership marker -->
mcp-name: io.github.kodatahq/xle
