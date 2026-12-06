# Contributing to xle

Pull requests are welcome: bug fixes, tests, docs, new formula functions, better error
messages. Small, focused pull requests are the easiest to review and the quickest to merge.
For a large change (a new feature, a new command or MCP tool, a change to the file format
handling), please open an issue first so we can agree on the approach before you write it.

## Reporting a bug

Open an issue (there is a template) with:

- the command or the agent prompt you ran, and the full error;
- `xle --version` (or the plugin version from `/plugin`);
- your OS and Node.js version.

Attach the workbook only if it holds nothing confidential. A small workbook that shows the
problem is best. For a security issue, do not open an issue: see [SECURITY.md](SECURITY.md).

## Building and testing

You need Rust (stable, with `rustfmt` and `clippy`), Node.js 20 or later, and for the
Python binding [uv](https://docs.astral.sh/uv/) or Python 3.12 with `maturin`. The
repository layout and how the edit stays lossless are in
[docs/developers.md](docs/developers.md).

```sh
cargo build --release -p xle-agent                # the xle CLI, in target/release/xle
cargo test -p xle-core -p xle-agent               # core and agent tests
cd bindings/node && npm ci && npm run build && npm test
cd bindings/mcp && npm test                       # drives the MCP server over stdio
```

## What CI runs

Every pull request, including one from a fork, runs [`ci.yml`](.github/workflows/ci.yml)
on GitHub-hosted runners. It needs no secrets. Run the parts you touched before you push:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p xle-core -p xle-agent
node scripts/docs/check-docs.mjs                  # docs consistency, links
node scripts/docs/run-examples.mjs --xle target/release/xle   # every example in docs/ runs
(cd bindings/node && npm ci && npm run build && npm test)
(cd bindings/mcp && npm test)
(cd bindings/python && maturin develop --release && pytest -q tests)
(cd site && npm ci && npm run check-numbers && npm run build)
```

CI also builds the wasm engine and checks it gives the same results as the native one, and
builds the plugin and runs one edit through it. The full list is in [docs/ci.md](docs/ci.md).
A first pull request from a new contributor may wait for a maintainer to approve the CI run.

## Contributor licence agreement (one time)

xle is dual-licensed: [AGPL-3.0-only](LICENSE) for everyone, and a commercial licence for
companies that cannot meet the AGPL's terms. To ship your code under both, we ask every
contributor to sign the [contributor licence agreement](CLA.md) (CLA) once.

- You keep the copyright on your contribution.
- You give the maintainers of xle a permanent licence to use it, including under the
  commercial licence, and a patent licence for it.

To sign, open your pull request. The **CLA** check posts a comment with a link to the
agreement. Read it, then reply on the pull request with exactly this sentence:

```text
I have read the CLA Document and I hereby sign the CLA
```

That is all. The signature is recorded once, for all your future pull requests. The CLA
check looks at the GitHub account linked to each commit's email address, so commit with an
email that is on your GitHub account. If a commit is from someone else, they sign too.

## Pull request checklist

- One change per pull request; keep the diff small.
- Add a test for each fix, and update the docs when behaviour changes.
- Write docs, messages and errors in plain words.
- Fill in the pull request template: what changed, why, and how you tested it.
