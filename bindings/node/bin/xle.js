#!/usr/bin/env node
'use strict'
// `xle`: lossless Excel reads/edits from the command line. The CLI itself is
// implemented in Rust (crates/agent/src/cli.rs); this is a thin launcher.
// `xle mcp` starts the MCP server (stdio) from @xlehq/mcp. The `xle` npm package depends
// on both, and both packages declare an `xle` bin, so either one may be the one npm links:
// they must behave the same.
if (process.argv[2] === 'mcp') {
  let server
  try {
    server = require.resolve('@xlehq/mcp/server.js')
  } catch {
    process.stderr.write('xle mcp: the MCP server is not installed. Run it with `npx -y xle mcp`, or install the `xle` or `@xlehq/mcp` package.\n')
    process.exit(1)
  }
  process.argv.splice(2, 1)
  require(server)
} else {
  const { cliRun } = require('../native.js')
  const r = cliRun(process.argv.slice(2))
  process.stdout.write(r.stdout)
  process.stderr.write(r.stderr)
  process.exitCode = r.code
}
