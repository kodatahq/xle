#!/usr/bin/env bash
# Publishes the plugin: the `plugin` branch of this repo (kodatahq/xle), which holds only
# the plugin files (well under 5 MB, no bin/ folder, as the Claude plugin directory
# requires). The engine is not in the branch: it goes to a GitHub release of this repo,
# `plugin-engine-<version>-<key>`, where <key> hashes the engine's sources. On first run the
# plugin's launcher downloads the archive for its platform from that release, checks the
# SHA-256 pinned in release.json and caches it; after that it runs offline.
#
#   scripts/dist/publish-branch.sh            # dry run: build, assemble, smoke test
#   scripts/dist/publish-branch.sh --yes      # also create the engine release if new, smoke
#                                             # test the real download, force-push the branch
#   --skip-build   reuse target/dist/v<version> from an earlier run (same commit only)
#   --branch NAME  push to another branch (default: plugin), e.g. to test an install
#
# When the engine sources have not changed since the last publish, its release already
# exists: the archives are reused (not rebuilt), so installed plugins keep their cached
# engine. The release is a pre-release and never "Latest"; the newest 10 engine releases are
# kept, older ones deleted. The branch is one orphan commit, replaced on each publish.
# Its release.json also names this repo's HEAD, which the launcher fetches to build from
# source if no archive fits; so HEAD must be clean and pushed. The commit is made by a
# neutral identity (XLE_PUBLISH_NAME / XLE_PUBLISH_EMAIL to override), never the local git
# user. Nothing else is published: no registry.
set -euo pipefail
cd "$(dirname "$0")/../.."
yes=false build=true branch=plugin
while [ $# -gt 0 ]; do
  case "$1" in
    --yes) yes=true; shift ;;
    --skip-build) build=false; shift ;;
    --branch) branch=$2; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
case "$branch" in main|master) echo "refusing to overwrite $branch" >&2; exit 2 ;; esac
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rel="target/dist/v$version"
plugin="target/dist/branch-plugin"
head=$(git rev-parse HEAD)
repo=kodatahq/xle
# Everything that goes into an engine archive (scripts/dist/build-binaries.sh).
key=$(git ls-tree -r HEAD -- crates/core crates/agent bindings/node/src bindings/node/build.rs bindings/node/Cargo.toml \
  bindings/node/index.js bindings/mcp/server.js bindings/mcp/tools.js Cargo.toml Cargo.lock \
  scripts/dist/build-binaries.sh scripts/dist/engine-start.js distribution/LICENSE-binary | git hash-object --stdin | cut -c1-12)
tag="plugin-engine-$version-$key"
host=$(node -p 'process.platform + "-" + process.arch')

if $yes; then
  [ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "commit your changes first: the branch must match HEAD" >&2; exit 1; }
  if [ -z "${GITHUB_ACTIONS:-}" ]; then # in CI, HEAD is the pushed commit
    git fetch --quiet origin
    [ -n "$(git branch -r --contains "$head")" ] || { echo "push $head first: the launcher's source fallback fetches it" >&2; exit 1; }
  fi
fi

exists=false
if gh release view "$tag" --repo "$repo" >/dev/null 2>&1; then exists=true; fi
if $exists; then
  echo "== engine release $tag exists (engine sources unchanged): reusing its archives"
  rm -rf "$rel" && mkdir -p "$rel"
  gh release download "$tag" --repo "$repo" --dir "$rel" --pattern SHA256SUMS --pattern "xle-$version-$host.tar.gz"
  (cd "$rel" && grep " xle-$version-$host.tar.gz\$" SHA256SUMS | shasum -a 256 -c -)
elif $build; then
  scripts/dist/build-binaries.sh --out "$rel"
fi
node scripts/dist/sync-plugin.mjs --branch --tag "$tag" --engine "$version-$key" --release "$rel" --out "$plugin"
du -sh "$plugin"

echo "== smoke test ($host) from the assembled plugin, engine from $rel (XLE_BUNDLE)"
XLE_BUNDLE="$PWD/$rel/xle-$version-$host.tar.gz" node "$plugin/scripts/smoke.mjs"

if ! $yes; then
  echo
  echo "Dry run done. To publish branch $branch of kodatahq/xle, run again with --yes."
  exit 0
fi

if ! $exists; then
  echo "== creating engine release $tag (pre-release, not Latest)"
  gh release create "$tag" "$rel"/xle-"$version"-*.tar.gz "$rel/SHA256SUMS" --repo "$repo" --target "$head" \
    --prerelease --latest=false --title "xle plugin engine $version ($key)" \
    --notes "Engine archives for the xle Claude Code / Codex plugin (branch \`plugin\`), built from ${head:0:7}. Not a product release: the plugin downloads the archive for its platform on first run and checks the SHA-256 pinned in its release.json. Product releases: the v* tags."
fi
echo "== smoke test ($host): the real first-run download from release $tag"
node "$plugin/scripts/smoke.mjs"

root=$PWD
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp -R "$plugin/." "$tmp/"
(
  cd "$tmp"
  git init --quiet -b "$branch"
  git add -A
  name=${XLE_PUBLISH_NAME:-xle} email=${XLE_PUBLISH_EMAIL:-noreply@xle.invalid}
  TZ=UTC git -c user.name="$name" -c user.email="$email" -c commit.gpgsign=false \
    commit --quiet -m "xle plugin $version from ${head:0:7}" -m "Generated by scripts/dist/publish-branch.sh from $head. Do not edit by hand."
  # Hand the commit to this repo, then push from here (uses this checkout's credentials).
  git push --quiet --force "$root" "HEAD:refs/xle/plugin-publish"
)
git push --quiet --force origin "refs/xle/plugin-publish:refs/heads/$branch"
git update-ref -d refs/xle/plugin-publish
echo "Published branch $branch of kodatahq/xle (plugin from ${head:0:7}, engine $tag)"

# Keep the newest 10 engine releases (a plugin that has not updated in a while can still
# install its engine); delete older ones with their tags.
gh release list --repo "$repo" --limit 200 --json tagName,createdAt \
  -q '[.[] | select(.tagName | startswith("plugin-engine-"))] | sort_by(.createdAt) | reverse | .[10:] | .[].tagName' |
  while read -r old; do
    [ "$old" = "$tag" ] && continue
    echo "deleting old engine release $old"
    gh release delete "$old" --repo "$repo" --yes --cleanup-tag
  done
