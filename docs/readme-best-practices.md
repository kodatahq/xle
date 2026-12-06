# README best practices

_What well-loved developer-tool READMEs do, read on github.com on 2026-12-06, and how the xle
README applies each point. Repos read: astral-sh/uv, astral-sh/ruff, BurntSushi/ripgrep,
oven-sh/bun, sharkdp/bat, charmbracelet/gum, tldraw/tldraw, modelcontextprotocol/servers,
microsoft/playwright-mcp, github/github-mcp-server, anthropics/claude-code._

1. **One sentence says what it is and for whom, right under the name.** "An extremely fast
   Python package and project manager, written in Rust." (uv, ruff). No slogan before it.
2. **A visual on the first screen that shows the product working, not a logo.** gum and
   claude-code put a terminal GIF right after the hero line; uv and ruff a benchmark chart
   with a one-line caption saying what was measured.
3. **The visual is reproducible.** gum's GIF comes from a script in the repo ("running from a
   single shell script ([source])"), recorded with vhs. Our GIF has its `.tape` next to it.
4. **Install appears within the first screen, as commands to copy.** claude-code shows the
   install command before any feature list; uv's "Installation" is the second section.
5. **One install path first, the rest behind a link.** claude-code: "For more installation
   options … see the setup documentation". ripgrep keeps its long platform list at the bottom.
6. **Badges are few and true.** ruff and uv show version, licence, Python versions, CI. No
   vanity counters. We show only homepage, licence, platforms and MCP until there is a release, in the site accent colour.
7. **Highlights are short bullets with a link to the proof.** uv: "10-100x faster than pip"
   links to BENCHMARKS.md. Every number we state links to `bench/RESULTS.md`.
8. **Say what it replaces, by name.** uv: "A single tool to replace pip, pip-tools, pipx,
   poetry …". ripgrep compares itself with grep, ag and ack in the open.
9. **Be honest about limits.** ripgrep has a "Why shouldn't I use ripgrep?" section. We link
   to "what xle does and does not do" instead of hiding it.
10. **Show usage as real examples, not an API list.** bun and gum show commands with their
    output; playwright-mcp lists tasks. Ours are prompts you can paste into an agent.
11. **For agent tools, say which clients and how to add it there.** playwright-mcp lists its
    clients under "Requirements" (VS Code, Cursor, Windsurf, Claude Desktop, …) before a
    config snippet; github-mcp-server puts one-click "Install in VS Code" buttons on top. Ours: Claude Code and Codex in-agent, other MCP apps behind a link.
12. **Long reference lives in docs, linked from a short list of quick links.** ripgrep's
    "Documentation quick links", tldraw's "Docs · Examples · Starter kits" line,
    modelcontextprotocol/servers' "Learn more". The README is the front door, not the manual.
13. **Plain tone, no hype filler.** ripgrep and uv state facts and measurements; adjectives
    are earned by a number or not used.
14. **Licence and contributing are one short section each at the end.** uv, servers and
    claude-code close with Contributing and License, each a few lines and a link.
15. **Keep the first screen short.** tldraw (139 lines) and claude-code (72 lines) reach the
    install step in about 40 lines; the 1,000+ line READMEs (bat, playwright-mcp,
    github-mcp-server) bury it. We aim for about 100 lines in total.
