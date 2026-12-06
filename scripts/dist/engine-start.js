'use strict'
// Entry point of the prebuilt engine archive: the xle MCP server wired to the bundled
// native addon. The plugin launcher requires this file after verifying the archive.
const path = require('node:path')
const tools = require('./tools.js')
tools.setEngineLoader(() => require(path.join(__dirname, '..', 'engine', 'index.js')))
require('./server.js')
