#!/usr/bin/env node
'use strict'
// `npx xle …`: the CLI lives in @xlehq/node (prebuilt native addon per platform, picked by
// npm through optionalDependencies); its bin also handles `xle mcp` (the MCP server from
// @xlehq/mcp), so this launcher and that bin behave the same whichever one npm links.
require('@xlehq/node/bin/xle.js')
