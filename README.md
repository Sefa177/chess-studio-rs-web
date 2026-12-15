# Chess Studio (web)

Play against Stockfish and review PGN games in the browser. Written in Rust with egui, compiled to WebAssembly.

**Live:** https://sefa177.github.io/chess-studio-rs-web/

## Features

- Play White or Black, engine strength 1320–3190 ELO
- PGN analysis with move classification and accuracy
- Undo, play from a reviewed position, retry your mistakes
- FEN copy, FEN / PGN paste, hint arrow, sounds
- Keys: `F` flip, `M` mute, `H` hint, arrows / Home / End in review

## Build

Needs Rust, Node.js (npm) and a POSIX shell.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./build.sh
python3 -m http.server -d dist 8080
```

The `wasm-bindgen-cli` version must match `wasm-bindgen` in `Cargo.lock`.

## Deploy

Pushing to `main` builds and publishes to GitHub Pages. Set **Settings → Pages → Source** to **GitHub Actions** once.

## Licenses

- This project: GPL-3.0-or-later (see `LICENSE`)
- Engine: [Stockfish.js](https://github.com/nmrugg/stockfish.js) 19.0.2, GPL-3.0, downloaded at build time
- Font: DejaVu Sans (see `assets/DejaVu-LICENSE.txt`)
