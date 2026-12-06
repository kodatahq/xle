# Contributing to xle

Thanks for your interest. Bug reports, reproductions and feature requests are welcome as
GitHub issues. Pull requests are welcome too, with one condition explained below.

## Reporting a bug

Open an issue with:

- the command or the agent prompt you ran, and the full error;
- `xle --version` (or the plugin version from `/plugin`);
- your OS and Node.js version.

Attach the workbook only if it holds nothing confidential. A small workbook that shows the
problem is best. For a security issue, do not open an issue: see [SECURITY.md](SECURITY.md).

## Licence and contributor agreement

xle is dual-licensed: [AGPL-3.0-only](LICENSE) for everyone, and a commercial licence for
companies that cannot meet the AGPL's terms. To offer both, the project must hold the
rights to every line it ships. So **outside contributions need a signed contributor
licence agreement (CLA)** before a pull request can be merged.

The CLA is not set up yet. Until it is, please open an issue (or a draft pull request) to
discuss a change; we will not merge outside code before the agreement exists and you have
signed it.

## Working on the code

The repository layout, the tests and how the edit stays lossless are in
[docs/developers.md](docs/developers.md). The checks CI runs (`.github/workflows/ci.yml`):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p xle-core -p xle-agent
node scripts/docs/check-docs.mjs
(cd bindings/node && npm ci && npm run build && npm test)
(cd bindings/mcp && npm test)
```

Keep changes small and focused, add a test for each fix, and write docs and messages in
plain words.
