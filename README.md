# mathema

Convert math formulas between **LaTeX**, **MathML**, **OMML**, **MTEF**, and **UnicodeMath** via a shared AST. Optionally render to **SVG**, **PNG**, or **JPEG**.

## Quick start

```sh
cargo add mathema
```

```rust
use mathema::{convert, Format};

// One-liner conversion
let mathml = convert("x^2 + y^2 = z^2", Format::LaTeX, Format::MathML).unwrap();

// Builder API — parse once, write to multiple formats
let result = mathema::from_latex(r"\frac{1}{2}").unwrap();
let omml  = result.to_omml().unwrap();
let umath = result.to_unicode_math().unwrap();
```

A successful conversion is **not necessarily lossless**: each format keeps,
approximates or drops constructs the others cannot express. In production,
use a diagnostics-returning route and decide what each loss means for you:

```rust
use mathema::{DiagnosticCode, DiagnosticKind, Format};

let (umath, records) = mathema::convert_with_diagnostic_records(
    r"\colorbox{yellow}{x}",
    Format::LaTeX,
    Format::UnicodeMath,
).unwrap();
for record in &records {
    // Stable codes: `target_loss` is a writer loss, `undefined_command`,
    // `reader_interpretation` and `reader_recovery` come from the reader.
    eprintln!("{} {:?}: {}", record.code.as_str(), record.kind, record.message);
}
// Warnings mark visible losses. Some real losses (a dropped font size)
// are `Info`, so a caller that needs every construct checks those too.
let lossy = records
    .iter()
    .any(|r| r.code == DiagnosticCode::TargetLoss && r.kind == DiagnosticKind::Warning);
assert!(lossy, "the box colour of {umath} was dropped");
```

The [fidelity matrix](docs/fidelity.md) lists what each destination keeps,
approximates or drops. More examples, including OMML for Word or PowerPoint,
are in the [library guide](docs/library.md).

## Supported formats

| Format | Read | Write |
|---|---|---|
| LaTeX | Yes | Yes |
| MathML | Yes (Presentation + Content) | Yes (Presentation only) |
| Office MathML (OMML) | Yes | Yes |
| UnicodeMath | Yes | Yes |
| MathType (MTEF) | Yes (MTEF 2 to 5) | Yes (MTEF 3 or 5) |
| SVG | -- | Yes (`render`) |
| PNG | -- | Yes (`raster`) |
| JPEG | -- | Yes (`raster`) |

Details for each format are in [Formats](docs/formats.md). Read and write
support is for a broad subset of each format, not lossless conversion; see
[Feature support and fidelity](docs/fidelity.md). Default MathML output keeps
private round-trip metadata; use the Standard profile
(`MathmlOptions::standard()`) for consumers that validate MathML 3.

## Features

No feature is enabled by default: a plain dependency is the conversion library
alone.

| Feature | Description |
|---|---|
| `cli` | The `mathema` command-line binary |
| `render` | SVG output from a built-in TeX-style layout engine |
| `raster` | PNG/JPEG output (implies `render`) |
| `font-embed` | Alias of `render` |
| `serde` | Serialize / deserialize the AST |
| `wasm` | WebAssembly bindings (implies `serde`) |

Build commands and per-feature details are in [Architecture](docs/architecture.md#feature-builds).

## Command line

```sh
cargo install mathema --locked --features cli,raster

mathema convert -f latex -t mathml "x^2"
mathema render -f latex --format png -o out.png "x^2"
```

See the [CLI guide](docs/cli.md) for every option, batch output and exit codes.

## WebAssembly

Install the WebAssembly package with `npm install @devexzh/mathema`. It
includes TypeScript declarations and selects a portable or SIMD128 binary at
runtime. [Build instructions and examples](wasm/README.md)

## Documentation

- [Library guide](docs/library.md): conversion API, diagnostics, colors, source ranges
- [Feature support and fidelity](docs/fidelity.md): what each destination keeps, approximates or drops; MathML profiles
- [Formats](docs/formats.md): MathML, MTEF and OMML details
- [Limits and resources](docs/limits.md): input limits, request control, output budgets, caches
- [CLI guide](docs/cli.md): commands, file handling, exit codes
- [Rendering](docs/rendering.md): SVG and raster output, metadata, scaling
- [LaTeX output](docs/latex-output.md): KaTeX and pdfLaTeX profiles, required packages
- [Architecture](docs/architecture.md): AST, readers, writers, render pipeline
- [Licensing](docs/licensing.md): licences and third-party notices
- [External compatibility checks](docs/compatibility.md) and [MTEF legacy notes](docs/mtef-legacy.md)

## License

`Apache-2.0 AND Unicode-3.0 AND LPPL-1.3c AND W3C-20150513`. The source code
is Apache 2.0; bundled data and fonts carry their own licences. See
[Licensing](docs/licensing.md).
