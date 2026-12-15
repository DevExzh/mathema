# mathema WASM

WebAssembly bindings for the mathema math format converter.

## Build the npm package

From the repository root, build the publishable directory and check the tarball.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-pack --version 0.15.1 --locked
node wasm/build-npm.mjs
node wasm/package-notices.mjs check wasm/pkg
(cd wasm/pkg && npm pack --dry-run)
```

The output is `wasm/pkg/`, or the directory passed to `build-npm.mjs`.
The `@devexzh/mathema` package contains the ES module `mathema.js`, its TypeScript
declarations, and two Wasm assets. The default initializer uses
`WebAssembly.validate` to select `mathema_simd128_bg.wasm` on SIMD128
engines and `mathema_bg.wasm` elsewhere. It fetches only the selected asset.
Both binaries use the same wasm-bindgen glue. The build checks this before
assembling the package.

The tarball includes the 13 original Latin Modern OTFs in `fonts/` and their
licences and notices at its root. The package check compares these files with
their sources, scans both binaries and exercises both variants from the archive.

## Usage

```javascript
import wasmInit, { init, convert, convertSvg, MathemaConverter } from '@devexzh/mathema';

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
console.log(result.toMathml()); // round-trip profile
console.log(result.toMathml({ profile: 'standard' })); // schema-oriented MathML 3
console.log(result.toOmml());
console.log(result.toUnicodeMath());

// Set a byte ceiling for one SVG. Both methods also accept fontSizePx and display.
const boundedSvg = result.toSvgWithLimits({ maxBytes: 32768 });
const boundedText = result.toSvgTextWithLimits({ maxBytes: 32768 });

// AST inspection. serde-wasm-bindgen builds the JS object tree directly,
// without a JSON string in between.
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

Applications hosting a specific binary can pass its URL to
`await wasmInit({ module_or_path: url })`. The same argument accepts bytes, a
`Response` or a compiled `WebAssembly.Module`. For synchronous initialization,
import `initSync` and call `initSync({ module: bytesOrModule })`.
For tests, set `globalThis.MATHEMA_FORCE_SIMD` to `false` (portable) or `true`
(SIMD128) before the first default initialization. A forced SIMD128 binary
requires a SIMD-capable engine. Delete the override for automatic selection.

In Node.js, read the installed portable module and pass its bytes to the
default initializer.

```javascript
import { readFile } from 'node:fs/promises';
import wasmInit, { init, convert } from '@devexzh/mathema';

const bytes = await readFile(new URL(import.meta.resolve('@devexzh/mathema/mathema_bg.wasm')));
await wasmInit({ module_or_path: bytes });
init();
console.log(convert('x^2', 'latex', 'mathml'));
```

## MathML profiles

`toMathml()` writes Presentation MathML in one of two profiles, as the Rust
`MathmlProfile` does:

- `"round-trip"`, the default, keeps Mathema and MathJax private metadata
  (`data-*` attributes and similar) that recovers TeX spacing classes, sizes
  and table provenance when Mathema reads the MathML back.
- `"standard"` removes that metadata and canonicalizes colors outside the
  MathML 3 color grammar, for schema-oriented MathML 3 consumers. It can lose
  formatting details that round-trip output keeps.

```javascript
const roundTrip = result.toMathml(); // same as { profile: 'round-trip' }
const standard = result.toMathml({ profile: 'standard' });
// Write diagnostics for the chosen profile, such as dropped private metadata.
const losses = result.diagnosticsFor('mathml', { profile: 'standard' });
```

Use `"standard"` when MathML goes to a validator or another product, and the
default when Mathema reads it again. The package does not enable MathML 4
function `intent`, so both profiles write MathML 3 markup. An options argument
that is not an object, an unknown option or an unknown profile throws.
`diagnosticsFor()` accepts the options only with the `"mathml"` target.

## Demo

```sh
node wasm/build-npm.mjs
python3 -m http.server 8080 --directory wasm
# Open http://localhost:8080/example/ or http://localhost:8080/bench/
```

## TypeScript

wasm-pack generates `pkg/mathema.d.ts` with types for all exported functions
and classes. For AST object shapes (returned by `toAst()`), diagnostic and
span types, see `mathema.d.ts` in this directory. The generated declaration
types `parseAsync()` as `Promise<ParsedMath>`. Include `"ESNext"` and `"DOM"`
in `compilerOptions.lib` for the generated disposal, fetch and WebAssembly types.

`parseAsync()` wraps synchronous parsing for Promise-based callers. It does
not move work off the WebAssembly thread. Use a Web Worker when parsing must
not block the browser main thread.

The repository's web CI runs `wasm/check-generated-types.mjs` against the
wasm-pack declaration. That check reads the Rust types `mathema.d.ts` mirrors:
the AST (`src/ast/mod.rs`, `attrs.rs`, `length.rs`), the diagnostic kinds,
codes and phases (`src/error.rs`) and the binding's option objects
(`src/wasm/converter.rs`). It fails when a field, variant, tuple arity or
field type is missing, extra or different, and it checks the generated method
signatures. `wasm/type-smoke.ts` type-checks sample values against the
generated declaration, and `wasm/smoke.mjs` exercises the generated package.
The same checks can be run locally after a build:

```bash
node wasm/check-generated-types.mjs wasm/pkg/mathema.d.ts
(cd web && bun install && bunx tsc -p ../wasm/tsconfig.json)
node wasm/smoke.mjs wasm/pkg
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
