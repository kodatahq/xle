# Privacy

xle runs on your own computer. It collects nothing about you and sends nothing anywhere.

- **Your files stay on your machine.** xle reads and writes the workbooks you point it at, on
  your disk. It never uploads them, and it has no server of its own.
- **No telemetry, no analytics, no account.** xle does not record or report how you use it.
- **Network use.** The xle engine makes no network calls. Installing it does: npm, PyPI or
  GitHub serve the package, and the Claude Code / Codex plugin downloads the engine for your
  platform from the xle GitHub releases on first start and checks its SHA-256 before using
  it. Those services handle the download under their own privacy policies.
- **Local data.** xle keeps the downloaded engine and a one-line "welcome shown" marker in the
  plugin's data folder (or `~/.cache/xle`). Delete that folder to remove them.
- **Your AI agent.** When an agent such as Claude or ChatGPT uses xle, the cell values and
  summaries xle returns become part of your conversation with that agent, and that
  provider's privacy policy applies to them. xle returns only what the agent asked for.

Questions: open an issue at https://github.com/kodatahq/xle/issues, or see
[SECURITY.md](../SECURITY.md) to report a security problem privately.
