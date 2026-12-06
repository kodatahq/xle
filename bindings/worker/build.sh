#!/bin/sh
# Build the engine as WebAssembly for the Worker: cargo (wasm32-unknown-unknown)
# -> wasm-bindgen (--target web) -> wasm-opt if installed. Output in pkg/.
set -eu
cd "$(dirname "$0")"
ROOT=$(cd ../.. && pwd)
# The evaluator recurses deeply (native runs it on a 64 MB thread stack); wasm's
# default stack is 1 MB. 16 MB keeps headroom inside the Worker's 128 MB.
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C link-arg=-zstack-size=16777216" \
  cargo build --manifest-path "$ROOT/Cargo.toml" -p xle-wasm --target wasm32-unknown-unknown --release
rm -rf pkg
wasm-bindgen --target web --out-dir pkg --no-typescript \
  "$ROOT/target/wasm32-unknown-unknown/release/xle_wasm.wasm"
# Let the Worker drop the instance (fresh heap per request, recovery after a trap).
printf '\nexport function __xle_reset() { wasm = undefined; }\n' >> pkg/xle_wasm.js
if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue \
    -o pkg/xle_wasm_bg.opt.wasm pkg/xle_wasm_bg.wasm && mv pkg/xle_wasm_bg.opt.wasm pkg/xle_wasm_bg.wasm
fi
ls -l pkg/xle_wasm_bg.wasm
printf 'gzip: '; gzip -9c pkg/xle_wasm_bg.wasm | wc -c
