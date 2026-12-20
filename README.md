# Chess Studio (web) v3.9.0

Play against Stockfish and review PGN games in the browser. Written in Rust with egui, compiled to WebAssembly.

**Live:** https://sefa177.github.io/chess-studio-rs-web/

## Features

- Play White or Black, engine strength 1320–3190 ELO
- PGN analysis at depth 18 by default (22 deep) with MultiPV 2, chess.com-style labels and accuracy
- Position-based opening lookup with transpositions and ECO/name from the CC0 Lichess openings data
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

## Review calculations

Scores are converted from White's centipawns to the moving player's perspective; mate scores map to 100%/0%.
Move loss is the non-negative before/after win-percentage difference. Move accuracy is
`clamp(103.1668 * exp(-0.04354 * winLoss) - 3.1669, 0, 100)`. Game accuracy averages the harmonic mean of
move accuracies with a volatility-weighted arithmetic mean; book moves count as 100%. The configurable loss
thresholds, Great/Brilliant/Miss rules and position-volatility window live in `src/review.rs`.

The vendored `data/openings/a.tsv` through `e.tsv` files are CC0 from
[`lichess-org/chess-openings`](https://github.com/lichess-org/chess-openings). `build.rs` compiles their SAN
lines into a sorted compact position table keyed by FEN's first four fields; no runtime network access is used.
The WebAssembly opening index is about 260 KB.

## Review regression snapshots

The regression tests use fixed evaluation sequences, so labels and accuracy do not depend on a Stockfish build:

| PGN | Label counts | White accuracy | Black accuracy |
|---|---|---:|---:|
| `1. e4 e5 2. Nf3 Nc6 3. Bb5` | Book 5 | 100.0% | 100.0% |
| `1. d4 Nf6 2. c4 e6 3. Nc3 Bb4` | Book 6 | 100.0% | 100.0% |
| `1. e4 a6 2. Qh5 h6` | Book 2, Miss 1, Blunder 1 | 49.6% | 29.3% |

## Licenses

- This project: GPL-3.0-or-later (see `LICENSE`)
- Engine: [Stockfish.js](https://github.com/nmrugg/stockfish.js) 19.0.2, GPL-3.0, downloaded at build time
- Font: DejaVu Sans (see `assets/DejaVu-LICENSE.txt`)
- Opening data: [lichess-org/chess-openings](https://github.com/lichess-org/chess-openings), CC0 1.0
