# oxidot

**Graphviz `dot` as one small, dependency-free Rust binary and crate.**

Graphviz is a C codebase with a stack of native libraries (cairo, pango,
expat, gd, ...): painful to install in CI images, impossible to embed in a
browser, and slow on big graphs. oxidot reimplements the `dot` engine in
safe Rust with **zero dependencies** (not even dev-dependencies).

## Development

Everything runs inside the flake shell (`nix develop`): Rust, clippy, rustfmt,
hyperfine, the reference Graphviz, `rsvg-convert` and ImageMagick.

```sh
cargo test                                   # unit + end-to-end tests (std only)
cargo clippy --all-targets -- -D warnings
```

## Clean room

oxidot is written from the published papers (Gansner, Koutsofios, North,
Vo: *A Technique for Drawing Directed Graphs*, 1993; Brandes and Köpf: *Fast
and Simple Horizontal Coordinate Assignment*, 2001), the public DOT language
and attribute documentation, and black-box comparison with `dot` output. No
Graphviz source code was read or ported. The color tables are generated from
the public color documentation page by `scripts/gen_colors.py`.

## License

MIT
