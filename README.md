# oxidot

**Graphviz `dot` as one small, dependency-free Rust binary and crate.**

Graphviz is a C codebase with a stack of native libraries (cairo, pango,
expat, gd, ...): painful to install in CI images, impossible to embed in a
browser, and slow on big graphs. oxidot reimplements the `dot` engine in
safe Rust with **zero dependencies** (not even dev-dependencies): its own DOT
parser, layered layout, embedded font metrics and SVG writer.

```sh
oxidot -Tsvg graph.gv -o graph.svg      # drop-in for the common dot invocation
```

## Usage

```sh
oxidot -Tsvg in.gv -o out.svg        # file to file
cat in.gv | oxidot > out.svg         # stdin to stdout
oxidot -O a.gv b.gv                  # writes a.gv.svg, b.gv.svg
oxidot -Tjson in.gv                  # positions as JSON (points, y down)
oxidot -Tplain in.gv                 # Graphviz "plain" text format
oxidot -Grankdir=LR -Nshape=box in.gv
```

Accepted flags: `-T{svg,json,plain}`, `-o FILE`, `-O`, `-Kdot` (other engines
warn and fall back to dot), `-Gname=value`, `-Nname=value`, `-Ename=value`,
`-q` (no warnings), `-V`. Several input files and several graphs per file are
rendered in order. Malformed input fails with a position:

```text
$ printf 'digraph {\n  a -> ;\n}' | oxidot
Error: <stdin>:2:8: syntax error: expected an identifier, found ';'
```

Unknown shapes, colors or engines produce `Warning:` lines on stderr (like dot)
and rendering continues.

PNG, PDF and other raster/vector formats are out of scope for a zero-dependency
build: render the SVG with any SVG tool (`rsvg-convert`, a browser, resvg).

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
