#!/usr/bin/env bash
# Builds the prebuilt xle engine archives for the public plugin repo, on a Mac:
# macOS natively, Linux (glibc >= 2.17) and Windows cross-compiled with cargo-zigbuild.
# No GitHub-hosted runner, no Microsoft SDK.
#
#   scripts/dist/build-binaries.sh [--out DIR] [--only PLATFORM]...
#
# PLATFORM is one of darwin-arm64 darwin-x64 linux-x64 linux-arm64 win32-x64 (Node's
# process.platform-process.arch). Default out: target/dist/v<version>.
# Writes xle-<version>-<platform>.tar.gz per platform and SHA256SUMS. Each archive holds:
#   xle[.exe]                      the CLI
#   engine/xle.node, index.js ...  the Node addon and its JS API
#   mcp/start.js, server.js ...    the MCP server
#   LICENSE-binary
#
# Needs: rustup targets (added on demand), zig + cargo-zigbuild for Linux/Windows
# (brew install zig; cargo install cargo-zigbuild --locked).
# On a Linux host, the host platform alone (CI: --only linux-x64) builds with plain cargo,
# no zig; that archive is for tests only (its glibc floor is the build machine's).
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$PWD
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out="target/dist/v$version"
only=()
while [ $# -gt 0 ]; do
  case "$1" in
    --out) out=$2; shift 2 ;;
    --only) only+=("$2"); shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
all=(darwin-arm64 darwin-x64 linux-x64 linux-arm64 win32-x64)
[ ${#only[@]} -eq 0 ] && only=("${all[@]}")

triple() {
  case "$1" in
    darwin-arm64) echo aarch64-apple-darwin ;;
    darwin-x64) echo x86_64-apple-darwin ;;
    linux-x64) echo x86_64-unknown-linux-gnu ;;
    linux-arm64) echo aarch64-unknown-linux-gnu ;;
    win32-x64) echo x86_64-pc-windows-gnu ;;
    *) echo "unknown platform $1" >&2; exit 2 ;;
  esac
}

# windows-gnu links the addon against node.exe's N-API exports. Node ships no MinGW
# import library, so generate one from the symbol list in napi-sys (no download).
libnode_stub() {
  local dir="target/dist/libnode-stub"
  if [ ! -f "$dir/libnode.a" ]; then
    mkdir -p "$dir"
    local napi_sys
    napi_sys=$(cargo metadata --format-version 1 --locked | node -e '
      const m = JSON.parse(require("fs").readFileSync(0, "utf8"));
      const p = m.packages.find((p) => p.name === "napi-sys");
      console.log(require("path").dirname(p.manifest_path))')
    { printf 'LIBRARY node.exe\nEXPORTS\n'
      grep -ohE '\b(napi|node_api)_[a-z0-9_]+\s*\(' "$napi_sys/src/functions.rs" | tr -d '( ' | sort -u
    } > "$dir/node.def"
    zig dlltool -m i386:x86-64 -d "$dir/node.def" -l "$dir/libnode.a" -D node.exe
    : > "$dir/libnode.dll" # napi-build only checks that this file exists
  fi
  echo "$ROOT/$dir"
}

host_triple=$(rustc -vV | sed -n 's/^host: //p')
# bsdtar (macOS) writes AppleDouble files unless told not to; GNU tar has no such flags.
if tar --version 2>/dev/null | grep -q bsdtar; then
  tar_mac_flags=(--no-xattrs --no-mac-metadata)
else
  tar_mac_flags=()
fi

mkdir -p "$out"
stage="target/dist/stage"
rm -rf "$stage"
for plat in "${only[@]}"; do
  t=$(triple "$plat")
  rustup target add "$t" >/dev/null
  case "$plat" in
    darwin-*)
      cargo build --release --locked -p xle-node -p xle-agent --target "$t"
      addon=libxle_node.dylib exe=xle ;;
    linux-*)
      if [ "$(uname -s)" = Linux ] && [ "$t" = "$host_triple" ]; then
        cargo build --release --locked -p xle-node -p xle-agent --target "$t"
      else
        cargo zigbuild --release --locked -p xle-node -p xle-agent --target "$t.2.17"
      fi
      addon=libxle_node.so exe=xle ;;
    win32-*)
      LIBNODE_PATH=$(libnode_stub) cargo zigbuild --release --locked -p xle-node -p xle-agent --target "$t"
      addon=xle_node.dll exe=xle.exe ;;
  esac
  rel="target/$t/release"
  name="xle-$version-$plat"
  d="$stage/$name"
  mkdir -p "$d/engine" "$d/mcp"
  cp "$rel/$exe" "$d/$exe"
  cp "$rel/$addon" "$d/engine/xle.node"
  printf "'use strict'\nmodule.exports = require('./xle.node')\n" > "$d/engine/native.js"
  cp bindings/node/index.js "$d/engine/index.js"
  cp bindings/mcp/server.js bindings/mcp/tools.js "$d/mcp/"
  cp scripts/dist/engine-start.js "$d/mcp/start.js"
  printf '{ "name": "xle-mcp", "version": "%s", "private": true }\n' "$version" > "$d/mcp/package.json"
  cp distribution/LICENSE-binary "$d/LICENSE-binary"
  chmod 755 "$d/$exe" "$d/engine/xle.node"
  # ustar, no macOS metadata: the launcher's tar reader accepts only plain files.
  COPYFILE_DISABLE=1 tar --format ustar ${tar_mac_flags[@]+"${tar_mac_flags[@]}"} -C "$stage" -czf "$out/$name.tar.gz" "$name"
  echo "built $out/$name.tar.gz"
done
(cd "$out" && shasum -a 256 xle-*.tar.gz > SHA256SUMS && cat SHA256SUMS)
