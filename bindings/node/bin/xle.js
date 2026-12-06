#!/usr/bin/env node
'use strict'
// `xle`: lossless Excel reads/edits from the command line. The CLI itself is
// implemented in Rust (crates/agent/src/cli.rs); this is a thin launcher.
const { cliRun } = require('../native.js')
const r = cliRun(process.argv.slice(2))
process.stdout.write(r.stdout)
process.stderr.write(r.stderr)
process.exitCode = r.code
