{
  description = "A fast Graphviz dot renderer in Rust, with no dependencies";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "aarch64-darwin" "x86_64-linux" "aarch64-linux" ];
      each = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      devShells = each (pkgs: {
        default = pkgs.mkShell {
          # graphviz is the reference only; rsvg-convert renders SVGs to PNG for side-by-side checks.
          # python3 runs the generator scripts in scripts/. imagemagick builds comparison sheets.
          # lld links the wasm32-unknown-unknown build; nodejs runs scripts/wasm-smoke.mjs.
          packages = with pkgs; [ cargo rustc clippy rustfmt rust-analyzer hyperfine graphviz librsvg python3 imagemagick lld nodejs ];
          CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER = "wasm-ld";
          # A valid fontconfig setup for dot and rsvg-convert (system fonts plus the
          # metric-compatible Liberation fonts that scripts/gen_font_metrics.py reads).
          FONTCONFIG_FILE = pkgs.makeFontsConf { fontDirectories = [ pkgs.liberation_ttf ]; };
          LIBERATION_FONTS = "${pkgs.liberation_ttf}/share/fonts/truetype";
        };
      });
    };
}
