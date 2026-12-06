#!/usr/bin/env node
'use strict'
// Claude Code hook that shows the user a short welcome once per machine (Claude Code prints
// `systemMessage` itself, so it does not depend on the model relaying it). hooks.json runs it:
//   - SessionStart: the first session after the plugin is installed, before any Excel task;
//   - UserPromptSubmit: the next prompt in a session that was already open at install time
//     (Claude Code fires no event at install, and SessionStart has already run there);
//   - PostToolUse on the xle MCP tools and on `xle` through Bash: fallback.
// Once the welcome is shown, hooks.json skips node with a file test. A marker file in the plugin
// data folder makes it once only; during /xle:demo the marker is set without a message. Any
// failure: silent. Other MCP clients get the same welcome inside the first tool result
// (bindings/mcp/server.js).
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')

const TEXT =
  'Welcome to xle: it edits Excel files without breaking them, changes only the cells you ask for and shows what ' +
  'changed. Try "what\'s in ~/report.xlsx?", "fix the totals in ~/budget.xlsx" or "compare v1.xlsx and v2.xlsx", ' +
  'or type /xle:demo for a one-minute tour.'
// The model gets one line too (systemMessage goes to the screen only), so it can point to the demo.
const MODEL_NOTE =
  'The xle plugin was just installed and the user was shown a one-line welcome. If they ask what xle does or ' +
  'how to start, suggest /xle:demo (a one-minute tour) or asking about one of their .xlsx files.'
const EVENTS = new Set(['SessionStart', 'UserPromptSubmit', 'PostToolUse'])

// What the hook prints: the welcome for the person (systemMessage, which Claude Code prints in the
// terminal and IDE) and, in Claude Code when the event allows it, a line for the model
// (additionalContext). Codex, which runs the same hooks.json, gets the systemMessage only.
function output(call, env = process.env) {
  const out = { systemMessage: TEXT }
  if (env.CLAUDECODE === '1' && EVENTS.has(call.hook_event_name)) out.hookSpecificOutput = { hookEventName: call.hook_event_name, additionalContext: MODEL_NOTE }
  return JSON.stringify(out) + '\n'
}

// True when `xle` is a program the shell command runs: the first word of a simple command (after
// |, ||, &&, ;, &, a newline, ( or $( and any VAR=value or sudo/env/time/exec… prefix), as `xle`
// or a path ending in /xle. Never a word inside arguments: `gh pr list -R kodatahq/xle`,
// `git clone …/xle.git`, `cat notes-xle.md` or a quoted "… xle …" do not count.
const WRAPPERS = new Set(['sudo', 'env', 'time', 'command', 'exec', 'nohup', 'nice', 'xargs', 'then', 'do', 'else', '!'])
function runsXle(command) {
  const unquoted = String(command || '').replace(/'[^']*'|"(?:[^"\\]|\\.)*"/g, ' Q ')
  for (const part of unquoted.split(/\|\|?|&&?|;|\n|\$\(|`|\(|\)/)) {
    const words = part.trim().split(/\s+/)
    let i = 0
    let wrapped = false // a wrapper's own flags (sudo -E, env -i, nice -n 5 …) come before the program
    for (; i < words.length; i++) {
      const w = words[i]
      if (WRAPPERS.has(w)) wrapped = true
      else if (!/^[A-Za-z_][A-Za-z0-9_]*=/.test(w) && !(wrapped && /^-/.test(w))) break
    }
    const prog = words[i] || ''
    if (prog === 'xle' || /\/xle$/.test(prog)) return true
  }
  return false
}

function main(input) {
  try {
    if (process.env.XLE_NO_WELCOME) return
    // Only a session a person watches (terminal, IDE) shows it and sets the marker. Claude Code sets
    // CLAUDE_CODE_SESSION_ATTENDED=0 for claude -p and every SDK host, Orca chats included: a bot or
    // worker there looks the same as a person, and those hosts do not print systemMessage. So: nothing
    // shown, no line for the model, marker untouched. (Codex sets no such variable: attended.)
    if (process.env.CLAUDE_CODE_SESSION_ATTENDED === '0') return
    let call = {}
    try {
      call = JSON.parse(input)
    } catch {}
    if (call.tool_name === 'Bash' && !runsXle((call.tool_input || {}).command)) return
    // Typing /xle:demo as the very first thing: the demo is the tour, no welcome needed.
    const demo = /xle-demo\./.test(JSON.stringify(call.tool_input || {})) || /^\s*\/xle:demo\b/.test(String(call.prompt || ''))
    const dir = process.env.XLE_WELCOME_DIR || process.env.CLAUDE_PLUGIN_DATA || process.env.PLUGIN_DATA || path.join(os.homedir(), '.cache', 'xle')
    fs.mkdirSync(dir, { recursive: true })
    fs.closeSync(fs.openSync(path.join(dir, 'welcomed'), 'wx')) // throws when already welcomed
    if (!demo) process.stdout.write(output(call))
  } catch {}
}

if (require.main === module) {
  let input = ''
  process.stdin.on('data', (d) => (input += d))
  process.stdin.on('end', () => main(input))
} else {
  module.exports = { runsXle, output, TEXT, MODEL_NOTE }
}
