#!/usr/bin/env bash
# Builds the prebuilt engine on this Mac and publishes the plugin to the PUBLIC
# distribution repo: a GitHub Release with the archives + SHA256SUMS, then the plugin
# files (no source code) on its main branch.
#
#   scripts/dist/publish.sh --repo OWNER/NAME          # dry run: build, assemble, smoke test
#   scripts/dist/publish.sh --repo OWNER/NAME --yes    # also publish (needs gh auth with
#                                                      # write access to that repo)
#   --skip-build   reuse target/dist/v<version> from an earlier run
#
# The release is created before the plugin files are pushed, so a user can never install
# a release.json whose archives do not exist yet. Bump `version` in Cargo.toml for each
# release: Claude Code updates a plugin when its version changes.
set -euo pipefail
cd "$(dirname "$0")/../.."
repo="" yes=false build=true
while [ $# -gt 0 ]; do
  case "$1" in
    --repo) repo=$2; shift 2 ;;
    --yes) yes=true; shift ;;
    --skip-build) build=false; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ -n "$repo" ] || { echo "--repo OWNER/NAME is required" >&2; exit 2; }
case "$(echo "$repo" | tr 'A-Z' 'a-z')" in
  kodatahq/xle) echo "refusing: $repo is the private source repo" >&2; exit 2 ;;
esac
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rel="target/dist/v$version"
plugin="target/dist/plugin"

$build && scripts/dist/build-binaries.sh --out "$rel"
node scripts/dist/sync-plugin.mjs --repo "$repo" --release "$rel" --out "$plugin"

host=$(node -p 'process.platform + "-" + process.arch')
echo "== smoke test ($host) from the assembled plugin"
XLE_BUNDLE="$PWD/$rel/xle-$version-$host.tar.gz" node "$plugin/scripts/smoke.mjs"

if ! $yes; then
  echo
  echo "Dry run done. To publish v$version to https://github.com/$repo, run again with --yes."
  exit 0
fi

visibility=$(gh repo view "$repo" --json visibility -q .visibility)
[ "$visibility" = PUBLIC ] || { echo "$repo is $visibility, expected PUBLIC" >&2; exit 1; }
tag="v$version"
if gh release view "$tag" --repo "$repo" >/dev/null 2>&1; then
  echo "$repo already has release $tag. Bump the version in Cargo.toml." >&2
  exit 1
fi

echo "== release $tag on $repo"
gh release create "$tag" "$rel"/xle-"$version"-*.tar.gz "$rel/SHA256SUMS" --repo "$repo" --title "xle $version" \
  --notes "Prebuilt xle engine for the plugin (CLI, Node addon, MCP server). Checksums in SHA256SUMS; the plugin launcher checks them against release.json."

echo "== plugin files on $repo main"
clone="target/dist/public-clone"
rm -rf "$clone"
gh repo clone "$repo" "$clone" -- --quiet
node scripts/dist/sync-plugin.mjs --repo "$repo" --release "$rel" --out "$clone" >/dev/null
src=$(git rev-parse --short HEAD)
(
  cd "$clone"
  git checkout -B main --quiet
  git add -A
  if git diff --cached --quiet; then echo "no plugin file changes"; exit 0; fi
  git commit --quiet -m "xle $version" -m "Plugin files synced from the source repo at $src."
  git push --quiet origin main
)
echo "Published xle $version: https://github.com/$repo"
