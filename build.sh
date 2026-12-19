#!/bin/sh
# Builds bentobox.wasm and, with "install", copies it to the test server's plugins folder.
set -e
cd "$(dirname "$0")"
cargo build -p bentobox-plugin --target wasm32-wasip3 --release
OUT=target/wasm32-wasip3/release/bentobox.wasm
ls -l "$OUT"
if [ "$1" = "install" ]; then cp "$OUT" ../pumpkin-server/plugins/bentobox.wasm; echo "installed"; fi
