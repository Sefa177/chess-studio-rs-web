#!/bin/sh
# Builds the static site into dist/
set -eu
cargo build --locked --release --target wasm32-unknown-unknown
rm -rf dist && mkdir -p dist/engine
wasm-bindgen --target web --no-typescript --out-dir dist --out-name app target/wasm32-unknown-unknown/release/chess-studio-web.wasm
tmp=$(mktemp -d)
(cd "$tmp" && npm pack stockfish@19.0.2 --silent >/dev/null && tar xzf stockfish-19.0.2.tgz)
cp "$tmp/package/bin/stockfish-19-lite-single.js" dist/engine/stockfish.js
cp "$tmp/package/bin/stockfish-19-lite-single.wasm" dist/engine/stockfish.wasm
cp "$tmp/package/Copying.txt" dist/engine/
rm -rf "$tmp"
cp index.html dist/
