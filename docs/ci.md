# CI

Everyday CI runs on GitHub-hosted runners, which are free for public repositories.

| Workflow | Trigger | Runs on |
|---|---|---|
| `ci.yml`: cloudns guard, Rust fmt/clippy/tests + smoke, Node binding, MCP server tests, Worker trial (wasm build + parity with native), Python binding, site `check-numbers` + build, plugin launcher + host engine archive smoke | every push to `main`, every PR | `ubuntu-latest` |
| `plugin-branch.yml`: build the engine for 5 platforms into a `plugin-engine-*` pre-release (or reuse it if the engine sources did not change), assemble the plugin, smoke test the real download, force-push the `plugin` branch (see [install-plugin.md](install-plugin.md#how-it-is-packaged)) | push to `main` touching the engine or plugin files; manual | `macos-latest` |
| `plugin-smoke.yml`: install the published `plugin` branch as a user would (engine downloaded from the release), one MCP edit and the CLI; on Linux also offline from the cache and the offline first-run message | after each `plugin-branch.yml` run; manual | Linux x64/arm64 (Node 18, 22), macOS arm64/Intel, Windows |
| `plugin-release.yml`: the same build for a separate plugin-only repo with Releases (see [plugin-distribution.md](plugin-distribution.md)) | manual (`workflow_dispatch`) only | `macos-latest` |
| `cla.yml`: contributor licence agreement check; signatures are committed to `signatures/cla.json` on the `cla-signatures` branch. Uses `pull_request_target` and never checks out PR code (see [CONTRIBUTING.md](../CONTRIBUTING.md#contributor-licence-agreement-one-time)) | every PR (except PRs opened by admins and bots), and a signing comment | `ubuntu-latest` |
| `ci-cross-os.yml`: Rust on Linux, Node binding on Linux/macOS/Windows, Python on Linux | manual (`workflow_dispatch`) only | GitHub-hosted |
| `release.yml`: build/package matrix (Linux, macOS, Windows), install tests, publish to npm and PyPI | manual (`workflow_dispatch`) only | GitHub-hosted |
| `pages.yml`: site deploy to GitHub Pages | manual, and disabled (the site is on Cloudflare) | GitHub-hosted |

`ci.yml` runs on Linux, not macOS: GitHub-hosted macOS jobs often sit queued until GitHub
gives up after about 15 minutes ("The job was not acquired by Runner of type hosted even
after multiple attempts"), and every job waits on the guard job. Nothing in `ci.yml` needs
macOS; run `ci-cross-os.yml` for a macOS check.

`ci.yml` has `concurrency: ci-<ref>` with `cancel-in-progress: true`: a new push to a branch
or PR cancels its older run.

## Self-hosted runners

`ci.yml`, `plugin-branch.yml` and `plugin-release.yml` pick their runner from the
repository's visibility: GitHub-hosted (`ubuntu-latest` for `ci.yml`, `macos-latest` for
the two plugin builds, which cross-compile every platform from a Mac) when the repository
is public, a
self-hosted Mac with the labels `self-hosted`, `macOS`, `xle-mac` when it is private (for
a private fork that wants free CI on its own machine). A public repository never sends
jobs to a self-hosted runner: a self-hosted runner executes every PR's code on that
machine, and GitHub advises never to use one with a public repository. In a private
repository `ci.yml` also skips its jobs for PRs from forks.

A self-hosted Mac needs on its `PATH`: rustup with the stable toolchain (`rustfmt`,
`clippy`), Node 20 or later, `uv`, and Homebrew (`zig` for the cross-builds). Jobs check
out with `clean: false`, so `target/` and `node_modules/` stay between runs as a build
cache.

## Fetches

Jobs only fetch from real hosts: github.com (and objects.githubusercontent.com for release
assets), crates.io, registry.npmjs.org, pypi.org. CI fails on any `cloudns[.]ch` mirror
domain in the tree.
