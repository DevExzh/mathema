# mathema WASM

WebAssembly bindings for the mathema math format converter.

## Build

```bash
# Install the CI-tested wasm-pack release (one-time)
cargo install wasm-pack --version 0.15.1 --locked

# Build for browser (ES module)
wasm-pack build --target web --no-default-features --features wasm

# Build for Node.js
wasm-pack build --target nodejs --no-default-features --features wasm

# Build for bundler (webpack/vite/etc)
wasm-pack build --target bundler --no-default-features --features wasm
```

Output goes to `pkg/`. Every npm package ships the 13 original Latin Modern
OTFs in `fonts/`, alongside the licence files and both font notices. Stage the
files before packing. The check opens an actual npm tarball, verifies the
originals, and scans its linked WebAssembly modules for all 13 byte strings.

```sh
node wasm/package-notices.mjs add pkg
node wasm/package-notices.mjs check pkg
```

The web demo's `bun run wasm` does this for both of its packages. To build a SIMD128 variant with the same public API,
enable the WebAssembly target feature and give it its own output directory.

```sh
RUSTFLAGS="-Ctarget-feature=+simd128" wasm-pack build --target web --out-dir pkg-simd \
  -- --no-default-features --features wasm,render
```

This accelerates MTEF hexadecimal output and long XML scans. Load this module
in engines that support SIMD128. The [web demo](../web/README.md) also builds a
portable module and selects the appropriate variant before loading the bindings.

Note: `wasm-opt` is disabled in `Cargo.toml` to avoid requiring the binary at
build time. To produce an optimized (smaller) `.wasm` file, remove the
`[package.metadata.wasm-pack.profile.release]` section and ensure `wasm-opt`
is installed.

## Usage

```javascript
import wasmInit, { init, convert, convertSvg, MathemaConverter } from './pkg/mathema.js';

// Initialize WASM module
await wasmInit();
init(); // Set up panic hook for better error messages

// Simple conversion
const mathml = convert('x^2', 'latex', 'mathml');
const svg = convertSvg('x^2', 'latex');
const textSvg = convertSvg('x^2', 'latex', true);
const privateSvg = convertSvg('x^2', 'latex', false, false);

// Builder pattern (parse once, write many)
const conv = new MathemaConverter('latex');
// Supply integer limits. Null resets an individual field or the whole patch.
conv.configure({ maxInputBytes: 65536, maxNodes: 10000, maxDepth: 48 });
const result = conv.parse('\\frac{1}{2}');
console.log(result.toMathml());
console.log(result.toOmml());
console.log(result.toUnicodeMath());

// Set a byte ceiling for one SVG. Both methods also accept fontSizePx and display.
const boundedSvg = result.toSvgWithLimits({ maxBytes: 32768 });
const boundedText = result.toSvgTextWithLimits({ maxBytes: 32768 });

// AST inspection (zero-copy via serde-wasm-bindgen)
const ast = result.toAst();
console.log(JSON.stringify(ast, null, 2));

// Async parsing (for Promise composition; parsing still runs on this thread)
const asyncResult = await conv.parseAsync(largeFormula);

// Standalone SVG is the default. Use options for metadata and compositing.
const labelledSvg = asyncResult.toSvgWithOptions(
  16,
  false,
  'Equation',
  'A labelled equation',
  'equation_1_',
);

// Native diagnostic objects, including source byte spans when available.
const diagnostics = result.diagnosticsStructured();

// Clean up WASM memory
result.free();
conv.free();
```

## Demo

```bash
# From the repo root, after building:
wasm-pack build --target web --no-default-features --features wasm
cd wasm
python3 -m http.server 8080
# Open http://localhost:8080/example/ for the live demo
# Open http://localhost:8080/bench/ for benchmarks
```

## TypeScript

wasm-pack generates `pkg/mathema.d.ts` with types for all exported functions
and classes. For AST object shapes (returned by `toAst()`), diagnostic and
span types, see `mathema.d.ts` in this directory. The generated declaration
types `parseAsync()` as `Promise<ParsedMath>`.

`parseAsync()` wraps synchronous parsing for Promise-based callers. It does
not move work off the WebAssembly thread. Use a Web Worker when parsing must
not block the browser main thread.

The repository's web CI runs `wasm/check-generated-types.mjs` against the
wasm-pack declaration. That check reads the Rust `MathNode` and `MathExpr`
models, verifies their serde-visible variants and fields, and checks the
generated method signatures. `wasm/smoke.mjs` exercises the generated package.
The same checks can be run locally with `node` after a build:

```bash
node wasm/check-generated-types.mjs web/src/lib/wasm/mathema.d.ts
node wasm/smoke.mjs web/src/lib/wasm
```

toSvg() returns standalone embedded-outline SVG. toSvgText() explicitly
selects the client-font text backend. toSvgWithOptions() accepts optional
font size, display mode, title, ARIA label, and an XML-safe ID prefix.

The optional final boolean of `convertSvg`, `toSvg`, `toSvgText` and
`toSvgWithOptions` controls source metadata. By default, LaTeX input supplies
the SVG title and TeX annotation. Other formats get a generic title and
description. Pass `true` to generate TeX for those formats, for example
`convertSvg(mathml, 'mathml', false, true)`. Pass `false` to omit automatic
metadata. Explicit titles and ARIA labels are retained.
