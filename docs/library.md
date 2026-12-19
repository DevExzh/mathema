# Library guide

[Back to README](../README.md)

## Converting

```rust
use mathema::{convert, Format};

// One-liner conversion
let mathml = convert("x^2 + y^2 = z^2", Format::LaTeX, Format::MathML).unwrap();

// One-liner conversion with reader and writer diagnostics
let (umath, diagnostics) = mathema::convert_with_diagnostics(
    r"\colorbox{red}{x}",
    Format::LaTeX,
    Format::UnicodeMath,
).unwrap();
assert!(!umath.is_empty());
assert!(!diagnostics.is_empty());

// Builder API — parse once, write to multiple formats
let result = mathema::from_latex(r"\frac{1}{2}").unwrap();
let mathml = result.to_mathml().unwrap();
let omml   = result.to_omml().unwrap(); // pure OMML: no host colour or font size
let umath  = result.to_unicode_math().unwrap();

// OMML for Word keeps colour, size and bold/italic text in `w:rPr`, and
// leaves out the `m:box` around TeX atoms that Word draws badly
// (`OmmlRunProperties::DrawingMl` does the same for PowerPoint)
let word = mathema::OmmlOptions::default()
    .with_run_properties(mathema::OmmlRunProperties::WordprocessingMl);
let (word_omml, _diagnostics) = result.to_omml_with_options(&word).unwrap();
```

`to_omml()` writes the **pure** OMML dialect, which drops colour, font size and
bold or italic normal text with a writer diagnostic. Use the `word` or
`drawing` dialect (`--omml-dialect` in the CLI) when the formula goes into a
Word or PowerPoint document.

## Ignoring color

To discard every color of the input (`\color`, `\textcolor`, the backgrounds
of `\colorbox`, `\fcolorbox` and colortbl cells, MathML `mathcolor` and
`mathbackground`, OMML and MTEF colors) for every output, read it with
`Config::default().with_ignore_color(true)` (`--ignore-color` on the CLI).
What stays is what LaTeX's `monochrome` color option keeps: `\fcolorbox`'s
frame and `\colorbox`'s `\fboxsep` kerns.

## Source ranges

For editing-oriented clients, opt into conservative source byte ranges with
`Config::default().with_source_ranges(true)`. Read ranges from
`CompactExpr::source_range(node_id)`. Ranges are retained through supported
normalization passes, while synthesized or merged nodes can have no range.
They use decoded MTEF byte offsets for binary input and raw XML event offsets
for MathML.

## Diagnostics

A successful conversion is not necessarily lossless. The
[fidelity matrix](fidelity.md) lists, for each construct and destination,
what is kept, approximated, dropped or rejected, and which diagnostic reports
it. `examples/convert_checked.rs` (`cargo run --example convert_checked`)
shows a policy that rejects output when a writer reports a visible loss.

For editor diagnostics, `convert_with_diagnostic_records` returns the output
and records with a stable `code`, a `Read` or `Write` phase, severity,
message, and optional byte span. After parsing once, `diagnostics_for(target)`
returns both phases. `convert_with_location` keeps the underlying typed error
and the reader's original byte range when available. MTEF offsets refer to the
decoded wire bytes for both binary and hex input.

## Related

- [Limits and resources](limits.md) for untrusted input and services
- [Feature support and fidelity](fidelity.md) for what each destination keeps
- [Formats](formats.md) for per-format behaviour
- [Rendering](rendering.md) for SVG, PNG and JPEG output
