#!/usr/bin/env bash
# Real `npx -y @xlehq/mcp` / `npx -y xle` / `npx -y xle mcp` from an empty directory, against a throwaway
# registry on localhost that holds the dry-run tarballs. Nothing is published anywhere else.
#   scripts/release/npx-registry-smoke.sh TARBALL_DIR FIXTURE
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tarballs=$(cd "$1" && pwd)
fixture=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
work=$(mktemp -d)
cp "$here/verdaccio.yaml" "$work/config.yaml"
port=4873
reg="http://127.0.0.1:$port/"
(cd "$work" && npx -y verdaccio@6.11.4 --config ./config.yaml --listen "127.0.0.1:$port" >"$work/verdaccio.log" 2>&1) &
pid=$!
trap 'kill $pid 2>/dev/null || true; cat "$work/verdaccio.log" | tail -20' EXIT
for _ in $(seq 60); do curl -fs "${reg}-/ping" >/dev/null 2>&1 && break; sleep 1; done
curl -fs "${reg}-/ping" >/dev/null
npmrc="$work/npmrc"
printf '//127.0.0.1:%s/:_authToken=dry-run-local-only\nregistry=%s\n' "$port" "$reg" >"$npmrc"
export NPM_CONFIG_USERCONFIG="$npmrc" NPM_CONFIG_CACHE="$work/cache"
# Platform packages first, like a real release.
for t in "$tarballs"/xlehq-node-*-*.tgz "$tarballs"/xlehq-node-[0-9]*.tgz "$tarballs"/xlehq-mcp-*.tgz "$tarballs"/xle-*.tgz; do
  npm publish "$t" --registry "$reg" --access public --provenance=false >/dev/null 2>&1
  echo "staged on localhost: $(basename "$t")"
done
empty=$(mktemp -d)
cd "$empty"
echo "--- npx -y xle summary"
npx -y --registry "$reg" xle summary "$fixture" | head -3
echo "--- npx -y -p @xlehq/node xle summary"
npx -y --registry "$reg" -p @xlehq/node xle summary "$fixture" | head -3
echo "--- npx -y @xlehq/mcp"
node "$here/mcp-smoke.mjs" "$fixture" -- npx -y --registry "$reg" @xlehq/mcp
echo "--- npx -y xle mcp"
node "$here/mcp-smoke.mjs" "$fixture" -- npx -y --registry "$reg" xle mcp
