# Mathema Web

A [SvelteKit](https://kit.svelte.dev/) single-page app that serves the
**Mathema** math-formula **renderer** and **format converter** entirely in the
browser via **WebAssembly**. There is no backend — the `mathema` Rust crate is
compiled to `wasm32-unknown-unknown` and runs client-side.

## Features

- **Render** any supported input to an SVG that embeds Latin Modern Math glyph
  outlines, so covered characters look the same everywhere without web fonts;
  characters the fonts do not cover (CJK text, for example) fall back to a
  client font.
- **Convert** between LaTeX, MathML (Presentation **and** Content), OMML,
  UnicodeMath and MTEF.
- Live preview, display/inline toggle, strict/lenient parsing, adjustable font
  size, parse diagnostics, AST node count, and one-click copy of every output.

## Prerequisites

- Rust toolchain with the `wasm32-unknown-unknown` target
  (`rustup target add wasm32-unknown-unknown`)
- [`wasm-pack`](https://rustwasm.github.io/wasm-pack/)
- [Bun](https://bun.sh/) 1.3+ (the preferred package manager / runtime)

## Build & run

```sh
cd web
bun install           # install JS deps

# 1. Build the portable and SIMD WebAssembly packages.
#    Re-run this whenever the Rust crate changes.
bun run wasm

# 2a. Dev server with hot reload
bun run dev

# 2b. Production build (static site in ./build) + local preview
bun run build
bun run preview
```

`bun run wasm` builds two web packages. The portable module is generated in
`src/lib/wasm/` and the SIMD128 module in `src/lib/wasm-simd/`. The loader
checks SIMD support before fetching the matching package. Each package also
receives the licence and Latin Modern font notices (`../wasm/package-notices.mjs`),
which must accompany the embedded fonts. `bun run dev`, `check` and `build` copy
the same notices into `static/notices/` (Git-ignored), so the static site serves
them at `notices/` and its footer links to them; CI checks `build/notices/`. Run this build after
cloning or changing the Rust library. Both output directories are Git-ignored.

## How it works

| Layer | File |
|-------|------|
| WASM bindings | `../src/wasm/converter.rs` (`MathemaConverter`, `ParsedMath`) |
| WASM loader   | `src/lib/mathema.ts` — loads the module once and exposes typed `process()` / `convert()` |
| UI            | `src/routes/+page.svelte` |

`ParsedMath.toSvg(fontSizePx, display)` produces the embedded-outline SVG; the
other `to*` methods produce the textual conversions. Everything is parsed once
per input change and re-serialized to every format without re-parsing.

The app is configured as a fully static site (`adapter-static`,
`ssr = false`), so the output of `bun run build` can be hosted on any static file
server or CDN.
