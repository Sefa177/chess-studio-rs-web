# Opening data

The `a.tsv` through `e.tsv` files are vendored from
[`lichess-org/chess-openings`](https://github.com/lichess-org/chess-openings),
which releases the opening data under CC0 1.0.

`build.rs` parses these files and compiles the SAN lines into a sorted,
position-keyed binary table. The application does not access the network.
