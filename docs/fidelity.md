# Feature support and fidelity

[Back to README](../README.md)

Mathema converts a broad **subset** of each format through one shared AST. It
does not promise lossless conversion. Each format can express things the
others cannot, so a conversion keeps a construct, approximates it, drops it or
fails. **A successful conversion is not necessarily lossless**. When the
output must say what the input said, treat the diagnostics as part of the
result.

## Using diagnostics

`convert` and the plain `to_*` methods return only the output. Use a route
that also returns diagnostics:

```rust
use mathema::{DiagnosticCode, DiagnosticKind, Format};

let (umath, records) = mathema::convert_with_diagnostic_records(
    r"\colorbox{yellow}{$x$}",
    Format::LaTeX,
    Format::UnicodeMath,
)
.unwrap();
// A production caller decides what each loss means for it, for example
// quarantining output whenever a writer dropped or approximated something
// visible. Some real losses (a dropped font size) are `Info`, so a
// caller that needs every construct checks those too.
let lossy = records.iter().any(|record| {
    record.code == DiagnosticCode::TargetLoss && record.kind == DiagnosticKind::Warning
});
assert!(lossy, "UnicodeMath drops the box colour: {umath}");
```

For parse-once conversions, use `ConvertResult::diagnostics_for(format)` (reader
and writer records) or the `to_*_with_diagnostics` methods. For MathML profiles
use `to_mathml_with_options_and_diagnostics`, and for OMML dialects
`to_omml_with_options`. The CLI always prints warnings to stderr, and
`--diagnostics` adds the informational ones. Every record
has a stable `code` and a `Read` or `Write` phase:

| Code | Phase | Meaning |
|---|---|---|
| `reader_recovery` | Read | Lenient mode repaired malformed input |
| `reader_interpretation` | Read | The reader accepted a construct the AST models only partly, for example `\tag`, `\href` or a MathML annotation. The lost part is gone for every destination |
| `undefined_command` | Read | A LaTeX control sequence that nothing defines. It is kept as an `UndefinedCommand` node, without its meaning |
| `target_loss` | Write | The destination writer dropped or approximated something |
| `render_*` | Write | SVG, PNG or JPEG fallbacks: missing glyphs, paints and downscaling. See [Rendering](rendering.md) |

Severity is a hint. `Warning` marks a change to what the formula shows or
says. `Info` marks a change to typesetting or metadata, such as a font size
the destination has no command for, or the private metadata that the MathML
Standard profile removes. If fidelity matters, check both.

## What each format covers

| Surface | Scope |
|---|---|
| LaTeX input | Common mathematics and a curated set of packages ([architecture](architecture.md)). It is not a TeX engine: complete documents, `\def`-level programming and arbitrary packages are out of scope. An unknown command is kept as an `UndefinedCommand` without its semantics |
| LaTeX output | A math fragment for KaTeX/MathJax or pdfLaTeX. See [LaTeX output](latex-output.md) |
| Presentation MathML | Read and written. Writing offers two profiles; see [below](#mathml-profiles) |
| Content MathML | Read only. It is lowered to Presentation markup on read, and its semantics are not kept. No writer emits Content MathML |
| OMML | Common mathematical objects, written in pure, WordprocessingML or DrawingML dialects. Host styling and several typesetting and table properties are dropped or approximated |
| MTEF | Reads MTEF 2–5 and OLE containers. Writes MTEF 3 or 5 for a controlled subset, rebuilding records instead of preserving the original objects. There is no general OLE/CFB writer |
| UnicodeMath | A deliberately lossy linear notation. Do not use it as a canonical exchange format |
| SVG / PNG / JPEG | Common Latin mathematical notation. Bidi text, complex-script shaping and emoji sequences are outside the text model ([Rendering](rendering.md#text-layout)) |

Explicit non-goals: complete TeX documents and macro packages, Content MathML
output, full OLE/CFB rewriting, PDF output, automatic page layout and line
breaking, and complex-script shaping.

## MathML profiles

`MathmlProfile` selects who the MathML is written for:

- **RoundTrip**, the default, is *not* the strict-interoperability profile. It
  adds private `data-mathema-*` attributes and MathJax `data-*` metadata (TeX
  spacing classes, sizes, table provenance, operator names), so that Mathema
  or MathJax can read the document back as the same tree. Browsers ignore
  these attributes, but the MathML 3 schema does not allow them. With
  `Config::function_intent` it also writes MathML 4 `intent`/`arg`
  applications for assistive technology.
- **Standard** (`MathmlOptions::standard()`, `--mathml-profile standard`) is for
  consumers that validate against the MathML 3 schema. It removes the private
  metadata, canonicalizes colours outside the MathML 3 colour grammar, drops
  unrecognized ones, and moves `scriptlevel` to where MathML 3 allows it. Each
  removal is reported. CI validates Standard output against the W3C MathML 3
  XSD (`scripts/external_compat.sh`).

Standard output is always MathML 3, so it **never writes `intent`**. With
`Config::function_intent` set, the Standard profile ignores the option and
reports it at `Info` level (`standard MathML profile writes MathML 3, which has no
intent attribute; Config::function_intent was ignored`). The CLI rejects
`--function-intent` together with `--mathml-profile standard`. Mathema treats
the option as a request and does not fail a library conversion because of
it: the formula is still correct MathML 3 and the note shows what was left
out. Use the default profile when you want the intent applications.

## Loss matrix

One representative input per row, read in Strict mode with the default
`Config` and converted to each destination's default output:

- **LaTeX** uses the KaTeX profile.
- **OMML** uses the pure dialect from `to_omml()`.
- **MTEF** writes MTEF 5.

The notes below the table cover the other profiles and versions. Each cell
describes what happens to the row's example. A construct that behaves
differently in another form gets a row of its own, so read the example as
part of the row's name.

- **kept**: written with no writer diagnostic, and Mathema reads the output
  back as the same formula. With the `render` feature the read-back draws the
  same SVG as the source. MathML RoundTrip and LaTeX also read back as the
  same MathML tree.
- **approx.**: written differently, with a writer diagnostic. Mathema's own
  reader may still restore the construct, but another consumer of the format
  sees the approximation.
- **dropped**: left out, with a writer diagnostic. The read-back no longer has
  the construct.
- **rejected**: the conversion fails with an error.
- **read**: lost by the reader before any writer runs, with a
  `reader_interpretation` diagnostic. It is the same for every destination.
- **silent**: changed with no diagnostic. These are listed so that you can
  plan for them.
- **n/a**: the construct does not apply to that destination.

A kept cell allows these equivalent spellings in the read-back:

- a named colour read back as its RGB value (`red` as `#ff0000`);
- a styled letter read back as its Unicode math alphanumeric (`\mathbb{R}` as
  `ℝ`);
- a space read back as several spaces of the same total width;
- limits fixed where the source's style places them (a display `\sum` read
  back with `\limits`, an inline one with `\nolimits`);
- MTEF's base font size written on the root.

A kept **MathML Standard** cell is the RoundTrip document with its private
`data-*` metadata removed. When there was metadata to remove, the cell
carries the profile's `Info` diagnostic (`removed N private round-trip
attribute(s)`). The metadata is what lets Mathema read some constructs back
exactly, such as an `\operatorname` name or a table's provenance, so a
consumer of Standard output sees only the plain MathML 3 markup.

Severity is the writer's choice, so read `Info` diagnostics as well as
warnings when fidelity matters.

`tests/fidelity_matrix.rs` reads this table and checks every cell against the
library, including the read-back. If a writer adds, removes or rewords a loss,
or loses something new without saying so, that test fails until this table is
updated.

<!-- fidelity-matrix:start -->
| Construct | Example | LaTeX | MathML RoundTrip | MathML Standard | OMML | MTEF | UnicodeMath |
|---|---|---|---|---|---|---|---|
| **Colour** | | | | | | | |
| Text colour | `\color{red}{x}` | kept | kept | kept | dropped¹ | kept² | kept |
| Colour with partial alpha | `\textcolor{#ff000080}{x}` | kept³ | kept | approx. | approx. | approx. | kept |
| Unrecognized colour value | `\color{not a color}x` | kept⁴ | dropped | dropped | dropped | dropped | dropped |
| Box background and border colour | `\colorbox{yellow}{$x$}` | kept | kept | kept | dropped | dropped | dropped |
| **Fonts and variants** | | | | | | | |
| Math alphabets | `\mathfrak{A}+\mathbb{R}+\mathcal{C}` | kept | kept | kept | kept | approx. | kept |
| Sans-serif alphabet | `\mathsf{x}` | kept | kept | kept | kept | approx. | silent⁵ |
| Upright identifier | `\mathrm{d}x` | kept | kept | kept | kept | kept | approx. |
| Bold or italic text | `\text{\textbf{bold}}` | kept | kept | kept | dropped¹ | kept | dropped |
| Mixed text styles | `\text{\textit{it}-\textbf{bf}}` | kept | kept | kept | dropped¹ | approx. | dropped |
| Monospace text | `\texttt{code}` | kept | kept | kept | approx. | approx. | dropped |
| LaTeX size switch | `{\large x}` | kept | kept | kept | dropped | dropped | dropped |
| Absolute font size | `<mstyle mathsize="13pt">` | dropped | kept | kept | dropped¹ | kept | dropped |
| **Math style** | | | | | | | |
| Math style switch | `\displaystyle\frac12` | kept | kept | kept | dropped | approx. | dropped |
| Style choice | `\mathchoice{a}{b}{c}{d}` | kept | approx. | approx. | approx. | approx. | approx. |
| Inline mode | `<math display="inline">` | silent⁶ | kept | kept | silent⁶ | kept | kept |
| Display mode | `<math display="block">` | kept | kept | kept | kept | kept | silent⁶ |
| **Environments** | | | | | | | |
| Array rules | `\begin{array}{cc}a&b\\\hline c&d\end{array}` | kept | kept | kept | dropped | kept | dropped |
| Mixed column alignment | `\begin{array}{@{}rl@{}}a&=b\\c&=d\end{array}` | kept | kept | kept | kept | approx. | approx. |
| Row spacing | `\begin{gathered}a\\b\end{gathered}` | kept | kept | dropped | dropped | approx. | approx. |
| Script-style cells | `\begin{smallmatrix}a&b\\c&d\end{smallmatrix}` | kept | kept | kept | dropped | approx. | dropped |
| Line break | `a\\b` | kept | kept | kept | dropped | dropped | dropped |
| **Tags and labels** | | | | | | | |
| Equation tag | `x\tag{1}` | read | read | read | read | read | read |
| Equation label | `x\label{eq:a}` | read | read | read | read | read | read |
| MathML labelled row | `<mlabeledtr>` | read | read | read | read | read | read |
| **N-ary operators and limits** | | | | | | | |
| N-ary limits | `\sum_{i=1}^n x_i+\int_a^b f+\int\limits_a^b g` | kept | kept | kept | kept | kept | kept |
| Inline n-ary limits | `<math display="inline"><munderover><mo>∑</mo>…` | kept | kept | kept | kept | kept | kept |
| Movable integral limits | `<munderover><mo movablelimits="true">∫</mo>…` | kept | kept | kept | approx. | approx. | approx. |
| Empty limit | `\sum_{}x` | kept | kept | kept | kept | kept² | kept |
| Empty script beside an operator | `\max\nolimits_{}x` | kept | kept | kept | kept | dropped | kept |
| **Accents** | | | | | | | |
| Accents | `\hat{x}+\vec{v}+\bar{y}+\dot{z}` | kept | kept | kept | kept | kept | kept |
| Other accents | `\check{x}+\acute{y}+\grave{z}` | kept | kept | kept | kept | approx. | kept |
| Wide accent | `\widehat{xyz}` | kept | kept | kept | approx. | kept | approx. |
| Accent below | `\utilde{x}` | kept | kept | kept | approx. | kept | kept |
| Ring accent | `\mathring{A}` | kept | kept | kept | kept | approx. | kept |
| Labelled brace | `\overbrace{abc}^{n}` | kept | kept | kept | approx. | kept | kept |
| **Fractions and delimiters** | | | | | | | |
| Continued fraction | `\cfrac{1}{2}` | kept | kept | kept | approx. | approx. | approx. |
| Fraction rule thickness | `\genfrac{}{}{2pt}{}{a}{b}` | kept | kept | kept | approx. | approx. | approx. |
| Binomial | `\binom{n}{k}` | kept | kept | kept | kept | approx. | kept |
| Sized delimiters | `\bigl(x\bigr)` | kept | kept | kept | dropped | dropped | kept |
| Middle delimiter | `\left(x\middle/y\right)` | kept | kept | kept | kept | approx. | kept |
| **Spacing and boxes** | | | | | | | |
| Positive space | `a\,b\;c\quad d\qquad e` | kept | kept | kept | kept | kept | kept |
| Other space widths | `a\ b\hspace{1cm}c\kern2pt d` | kept | kept | kept | approx. | approx. | approx. |
| Negative space | `a\!b` | kept | kept | kept | dropped | dropped | approx. |
| Atom spacing class | `a\mathrel{x}b` | kept | dropped | dropped | dropped | dropped | dropped |
| Raised box | `\raisebox{1em}{$x$}` | kept | dropped | dropped | dropped | dropped | dropped |
| Phantom | `\phantom{x}y` | kept | kept | kept | kept | dropped | kept |
| Rule | `\rule{1em}{1pt}` | kept | kept | kept | approx. | dropped | dropped |
| Horizontal strike | `\sout{x}` | approx. | kept | kept | kept | kept² | kept |
| Frame and diagonal strike | `\boxed{x}+\cancel{y}` | kept | kept | kept | kept | kept² | approx. |
| **Commands** | | | | | | | |
| Operator name | `\operatorname{foo} x` | kept | kept | kept | approx. | kept | approx. |
| Undefined command | `\foo{x}` | approx.⁷ | kept⁷ | kept⁷ | approx.⁷ | approx. | approx. |
| **Intent and metadata** | | | | | | | |
| Function intent | `\operatorname{foo} x` with `Config::function_intent` | n/a | kept | dropped | n/a | n/a | n/a |
| MathML intent on input | `<mi intent="velocity">v</mi>` | silent | silent | silent | silent | silent | silent |
| MathML round-trip metadata | `\begin{matrix}a&b\end{matrix}` | n/a | kept | dropped | n/a | n/a | n/a |
| Hyperlink | `\href{https://example.com}{x}` | read | read | read | read | read | read |
| **Characters** | | | | | | | |
| Characters outside the BMP | `\Bbbk+😀` | kept | kept | kept | kept | rejected⁸ | kept |
| **MathType** | | | | | | | |
| MathType nudge | MTEF character with a nudge | read | read | read | read | read | read |
| **MathML input** | | | | | | | |
| Content MathML | `<apply><plus/><ci>a</ci><cn>2</cn></apply>` | silent⁹ | silent⁹ | silent⁹ | silent⁹ | silent⁹ | silent⁹ |
| Content MathML symbol | `<csymbol cd="foo">f</csymbol>` | read | read | read | read | read | read |
| MathML annotation | `<semantics>…<annotation>` | read | read | read | read | read | read |
| MathML action | `<maction actiontype="toggle">` | read | read | read | read | read | read |
<!-- fidelity-matrix:end -->

Notes:

1. **OMML dialects.** Pure OMML has no run properties. The WordprocessingML
   and DrawingML dialects (`OmmlOptions::with_run_properties`, or
   `--omml-dialect word|drawing` in the CLI) keep text colour, absolute font
   sizes and bold or italic normal text in host run properties. Use one of
   them when the formula goes into a Word or PowerPoint document. They also
   keep the colour of the bars, fences, operators and frames that OMML draws.
   In place of the boxes with which pure OMML keeps atom classes (`{+}`,
   `\mathop{x}`), they write what Word spaces as TeX does, with an Info note
   ([Formats](formats.md#omml)): an operator Word does not space has TeX's
   space written beside it, a colon that is a relation is U+2236 RATIO, and a
   limit an n-ary operator does not have holds U+200B. Only a relation next
   to one Word spaces (`=\mathrel{R}`) has a space that TeX does not set. LaTeX size
   switches and the other OMML losses apply to every dialect. An opaque box
   background is shading in WordprocessingML, which reads back without it, and
   `\texttt` is in Consolas and reads back.
2. **MTEF 3** (`MtefWriteOptions::new(MtefVersion::V3)`) loses more than
   MTEF 5. It has no colours, no box template, no strike over more than one
   character and no limit bits, so it drops these with diagnostics. See
   [Formats](formats.md#empty-limits) for empty limits.
3. **pdfLaTeX profile.** `LatexProfile::PdfLaTeX` writes partial alpha as an
   opaque colour and omits zero alpha, with a diagnostic. It also reports
   literal non-ASCII characters that need an input definition. See
   [LaTeX output](latex-output.md).
4. The LaTeX writer writes a colour it cannot parse exactly as given
   (`\textcolor{not a color}{x}`). A TeX engine may reject it.
5. UnicodeMath writes `\mathsf{x}` as the math sans-serif letter `𝗑`, which
   is drawn from the math font instead of the sans-serif text face.
6. **Display mode belongs to the host.** Only MathML says whether a formula
   is inline or displayed. LaTeX and OMML output read back as display math,
   and UnicodeMath as inline math. MTEF keeps the mode. Pass the mode
   explicitly when you place or render the output.
7. **Undefined commands.** The reader's `undefined_command` warning is the
   only report for LaTeX and OMML. By default (`UndefinedCommands::Escape`)
   LaTeX writes the command as inert text, and `UndefinedCommands::Keep`
   writes it back live. MathML writes `<merror><mtext>\foo</mtext>…</merror>`,
   which Mathema reads back as the same command. OMML writes the name as
   normal text. A dangerous command is never written live; see
   [the architecture notes](architecture.md).
8. **Rejected in Strict mode.** MTEF character values have 16 bits. In Lenient
   mode the writer writes U+FFFD instead and reports it.
9. **Content MathML** is lowered to Presentation markup on read. `a+2` keeps
   its appearance, but the content semantics are gone and no writer emits
   Content MathML.

Other constructs follow the same rules:

- The OMML, MTEF and UnicodeMath writers report the cell spans, per-cell rules
  and outer table padding that they cannot keep.
- `\sideset`, `\mathop` and fence classes are annotated in MathML, and spacing
  may differ in native renderers.
- MathType templates with no AST counterpart (long division, Dirac brackets)
  are read as composed notation. MathType template options, line spacing and
  tab stops are reported as read losses like nudges.
- Empty limits are described in [Formats](formats.md#empty-limits).

## Rendering

SVG, PNG and JPEG output is drawn from the same AST, so it also loses
everything marked **read** above. Characters that the embedded fonts do not
cover are substituted, drawn from recipes or shown as missing-glyph boxes, and
`render_missing_glyph` reports them. `render_color_fallback`,
`render_host_paint` and `render_unrecognized_paint` report paint fallbacks,
and `render_downscaled` reports a raster image scaled to fit. See
[Rendering](rendering.md).
