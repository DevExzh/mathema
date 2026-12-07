# Architecture

[Back to README](../README.md)

```
Input string ──Reader──▸ MathExpr (AST) ──Writer──▸ Output string
                              │
                         LayoutBox tree ──emit──▸ SVG       (render)
                              │
                         rasterize ──▸ PNG/JPEG             (raster)
```

The shared AST (`MathExpr` / `MathNode`) models the union of all supported formats. Readers parse format-specific input into the heap AST; writers serialize it back out. `CompactExpr` stores the same expression in an arena, with compact-only helper nodes for table alignment and fenced separators plus side metadata for typesetting attributes and source provenance.

## Rendering

The optional `render` feature applies TeX layout rules for radicals, accents,
fractions and scripts, then emits standalone SVG paths or client-font SVG text.
At compile time, the `mathema-fonts` host macro reads the 13 Latin Modern OTFs
and generates the metrics, MATH records and outlines used by every renderer.
`font-embed` is an alias for `render`. With `raster`, tiny-skia draws ordinary
characters using bounded 4× supersampled masks and fills variants and assembly
parts directly. The PNG and JPEG encoders consume the resulting pixels.

## Feature builds

| Feature | Description |
|---|---|
| `cli` | The `mathema` command-line binary (`clap`, `miette`, `indicatif`) |
| `render` | SVG output via a built-in TeX-style layout engine, including standalone SVG with embedded Latin Modern glyph outlines |
| `raster` | PNG/JPEG output (implies `render`) |
| `font-embed` | Alias of `render` (kept for forward compatibility); standalone embedded-outline SVG is already available under `render` |
| `serde` | Serialize / deserialize the AST |
| `wasm` | WebAssembly bindings (implies `serde`) |

```sh
cargo build --features render          # SVG rendering
cargo build --features raster          # PNG/JPEG rendering
cargo build --features font-embed      # alias for render, including standalone SVG
cargo build --features cli,raster      # the command-line tool with PNG/JPEG
cargo build --all-features             # every optional feature
```

## SIMD

MTEF hexadecimal output and long XML text scans use SIMD on supported targets.
x86-64 selects SSSE3 and AVX2 at runtime, and AArch64 uses NEON when available.
On 32-bit ARM, fixed-size block loops can use NEON when built for a target such
as `thumbv7neon-unknown-linux-gnueabihf`; generic ARM builds also work.
WebAssembly builds select SIMD128 with `-Ctarget-feature=+simd128`. The web
demo selects a compatible module when it loads.
