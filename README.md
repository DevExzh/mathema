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

// One-liner conversion with reader and writer diagnostics
let (umath, diagnostics) = mathema::convert_with_diagnostics(
    r"\color{red}{x}",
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

// OMML for Word keeps colour, size and bold/italic text in `w:rPr`
// (`OmmlRunProperties::DrawingMl` does the same for PowerPoint)
let word = mathema::OmmlOptions::default()
    .with_run_properties(mathema::OmmlRunProperties::WordprocessingMl);
let (word_omml, _diagnostics) = result.to_omml_with_options(&word).unwrap();
```

`to_omml()` writes the **pure** OMML dialect, which drops colour, font size and
bold or italic normal text with a writer diagnostic. Use the `word` or
`drawing` dialect (`--omml-dialect` in the CLI) when the formula goes into a
Word or PowerPoint document.

## Supported formats

| Format | Read | Write |
|---|---|---|
| LaTeX | Yes | Yes |
| MathML | Yes (Presentation + Content) | Yes (Presentation only) |
| Office MathML (OMML) | Yes | Yes |
| UnicodeMath | Yes | Yes |
| MathType (MTEF 2 to 5) | Yes (MTEF 2, 3, 4 or 5; binary or hex; bare, OLE `Equation Native`, or the OLE compound file `oleObject*.bin` itself) | Yes (MTEF 3 or 5; binary or hex; bare or OLE `Equation Native`) |
| SVG | -- | Yes (`render`) |
| PNG | -- | Yes (`raster`) |
| JPEG | -- | Yes (`raster`) |

> **MathML note:** input accepts both Presentation and Content MathML (Content
> is lowered to Presentation on read); output emits **Presentation MathML only**.

> **MTEF note:** `from_mtef_bytes` reads MTEF 2–5, including streams with a
> 28-byte OLE `Equation Native` header and OLE compound files (the
> `word/embeddings/oleObject1.bin` of a `.docx`) that hold one equation;
> `MtefReader::ole_equations` lists every equation of a container that holds
> several, such as a `.doc`. `ConvertResult::mtef_info()` returns
> the version and header details. Supported character styles, sizes and v5
> RGB colors survive conversion. Reader diagnostics identify dropped features
> such as positional nudges and tab stops. To write the supported source
> version family and header form, pass `MtefWriteOptions::from_info` the
> parsed stream information.

To discard every color of the input (`\color`, `\textcolor`, the backgrounds
of `\colorbox`, `\fcolorbox` and colortbl cells, MathML `mathcolor` and
`mathbackground`, OMML and MTEF colors) for every output, read it with
`Config::default().with_ignore_color(true)` (`--ignore-color` on the CLI).
What stays is what LaTeX's `monochrome` color option keeps: `\fcolorbox`'s
frame and `\colorbox`'s `\fboxsep` kerns.

For editing-oriented clients, opt into conservative source byte ranges with
`Config::default().with_source_ranges(true)`. Read ranges from
`CompactExpr::source_range(node_id)`. Ranges are retained through supported
normalization passes, while synthesized or merged nodes can have no range.
They use decoded MTEF byte offsets for binary input and raw XML event offsets
for MathML.

For editor diagnostics, `convert_with_diagnostic_records` returns the output
and records with a stable `code`, a `Read` or `Write` phase, severity,
message, and optional byte span. After parsing once, `diagnostics_for(target)`
returns both phases. `convert_with_location` keeps the underlying typed error
and the reader's original byte range when available. MTEF offsets refer to the
decoded wire bytes for both binary and hex input.

Readers enforce `Config` limits on untrusted input: `max_input_bytes`
(default 4 MiB), `max_nodes` (default 1,000,000) and `max_depth` (default 128).
One limit is structural and cannot be configured: a single row, argument list
or table holds at most **65,535** items (cells, for a table), because the AST stores child
counts in 16 bits. A wide flat formula, such as a sum of 40,000 terms, fails
with `Error::LimitExceeded { kind: LimitKind::ListLength, .. }`. Plain brace
groups and `<mrow>` are flattened into their row and do not help; split the
formula, or wrap parts in a construct that is kept, such as `\mathord{...}`.

A service can give one conversion a work ceiling and an output-byte limit.
Clones of the request control share the counter and cancellation flag. A
worker can call `cancel()` on its clone to stop the request at a checkpoint.
Use `fork()` for an independent request with a fresh counter and the same ceiling.
Cancelling the parent leaves existing forks running. Text and SVG sinks check
cancellation at entry, exit and at least once per 4 KiB emitted. MTEF polls
at node and glyph boundaries.

```rust
use mathema::{Config, Format, OutputLimits, RequestControl, convert_with_control_and_limits};

let request = RequestControl::with_max_work(50_000);
let mathml = convert_with_control_and_limits(
    "x^2", Format::LaTeX, Format::MathML, &Config::default(),
    &request, &OutputLimits::with_max_bytes(4096),
)?;
Ok::<(), mathema::Error>(())
```

With the `serde` feature, ordinary `Deserialize` calls use `Config::default()`
to bound AST nodes, nesting depth and decoded payload. Each top-level AST gets
its own budget, including sibling expressions in a user-defined struct or list.
Use `Config::deserialize_ast_slice(bytes, serde_json::from_slice)` (or a slice
decoder for your format) to apply one budget to the whole document, customize
its limits, and check the original encoded length before decoding.

Text, MTEF and SVG conversions allow 256 output bytes per input byte, with a
256 KiB minimum and an 8 MiB maximum. Writers given an AST without a source
length use the 8 MiB ceiling. Raster output defaults to 25,165,824 pixels
(96 MiB of RGBA pixels), with an encoded budget of eight bytes per allowed
pixel plus 64 KiB. Set `Config::with_max_output_bytes(Some(n))` for a fixed
budget or pass `None` for unlimited bytes. Explicit per-call limits take
precedence. The low-level layout emitters `emit_svg` and `emit_svg_arena`
return `Result<String>`.

Set the raster area with `Config::with_max_pixels(n)` or
`RasterLimits::with_max_pixels(n)`. `RasterLimits::unlimited()` lifts the
area and encoded-byte budgets. A finite per-call pixel limit preserves any
explicit byte ceiling set on the configuration. The hard 8,192-pixel per-side ceiling applies
to every raster request. The CLI accepts `--max-output-bytes N` on `convert`
and `render`, and `--max-pixels N` on raster-enabled `render`. Both accept
`unlimited`.

Long-lived workers can call `release_thread_render_cache()` to release their
layout scratch and raster bitmaps (up to 4,096 cached bitmaps and 8 MiB per
thread). `clear_font_caches()` releases the process-wide SVG path cache and
assembled fallback paths. The cache shares paths by physical face and glyph
ID and holds up to 3,968 paths, 128 misses and 4 MiB of path strings. Metrics,
script alternates and outline commands reside in immutable tables.

## CLI

The command-line tool is behind the `cli` feature, so library users do not
build its dependencies:

```sh
cargo install mathema --locked --features cli,raster   # or --features cli,render for SVG only
cargo build --release --features cli,raster   # from a checkout

# Convert between text formats
mathema convert -f latex -t mathml "x^2"
echo "x^2" | mathema convert -f latex -t omml

# Read a raw MTEF or Equation Native stream from a file or stdin
mathema convert -f mtef --mtef-binary -t latex equation.bin
cat equation.bin | mathema convert -f mtef --mtef-binary -t mathml

# Keep conversion output on stdout; conversion warnings are shown on stderr
mathema convert -f latex -t unicodemath "\\colorbox{red}{x}"
# Select the host dialect when writing OMML (`pure`, `word`, or `drawing`)
mathema convert -f latex -t omml --omml-dialect word "\\color{red}{x}"
# Add informational diagnostics too (and recover where possible)
mathema convert --lenient --diagnostics -f latex -t unicodemath "\\colorbox{red}{x}"
# Discard every color of the input
mathema convert --ignore-color -f latex -t mathml "\\color{red}{x}"

# Render to SVG, PNG, or JPEG
mathema render -f latex "x^2"                              # standalone SVG to stdout
mathema render -f latex --svg-mode text "x^2"              # explicit client-font SVG text
mathema render -f latex --format png -o out.png "x^2"      # PNG (requires raster)
mathema render -f latex --format jpeg -o out.jpeg "x^2"    # JPEG (requires raster)
mathema render -f latex --font-size 24 --color black "x^2" # custom options
mathema render -f latex --format png --png-compression 6:none -o out.png "x^2" # smaller PNG

# Validate input
mathema validate -f latex "x^2"
mathema validate --lenient -f latex "\\unknowncommand{x}"

# Batch processing (pass multiple files)
mathema convert -t mathml -o out/ *.tex
mathema render --format png -o out/ *.tex
```

The `--from` / `-f` flag is optional; the format is auto-detected from file extension or content when omitted.
A single argument is read as a file when one of that name exists, and as an
expression otherwise. An argument that looks like a path but names no file is
an error rather than an expression: it starts with `./`, `../` or `~/`, has a
file extension such as `.tex` or `.mml`, is an absolute path with at least two
components such as `/data/eq`, or sits in an existing directory and contains no
whitespace. Two kinds of missing path are therefore still read as expressions:
an absolute path with a single component (`/no_such_file`, which is also valid
LaTeX), and a relative path without an extension that contains whitespace
(`here/no such file`). Pass `--inline` to convert any argument as an
expression. A bare word such as `x2` is still read as an expression when no
file of that name exists.

A lone `-` reads stdin (`mathema convert -t mathml - < eq.tex`), and `-o -`
writes to stdout. To convert the expression `-` itself, pass `--inline -`; to
read a file named `-`, write `./-`. A `-` among several inputs, or `-o -` with
several inputs, is an error.

`-o <dir>` with a single input writes `<dir>/<stem>.<ext>` (`formula.<ext>` for
an expression or stdin). Before anything is written, every output is checked:

- none may be an input (the same path, a symbolic or hard link to it, or the
  file stdin is redirected from);
- each must be a writable regular file or not exist yet, in a directory the
  user may create files in; a FIFO, socket or device is accepted only as the
  one output of a single-input run (such as `-o /dev/stdout`), never in a
  batch;
- its file name must fit in 255 bytes, and no file may stand where a parent
  directory is needed;
- no two outputs of a batch may be the same file (`a/x.tex` and `b/x.tex` with
  `-o out/`, or two names linked to one file), and no output may be the
  directory another output needs. Names that differ only in case or Unicode
  normalization (`Straße` and `STRASSE`, composed and decomposed `é`) count as
  the same file on every file system, since a case- or
  normalization-insensitive one would make them one; such a batch is refused
  with exit code 73. Planning reads the file system but changes nothing.

Each output is then written to a temporary file in its destination directory,
created with the destination's permissions (or the default ones for a new
file) before any data is written, and renamed over the destination only after
every input has converted. A failed conversion or write before that point
(exit code 65 or 74, a full disk, a file-size limit) therefore leaves existing
files as they were and writes no output, and output directories the run
created are removed again. On SIGINT, SIGTERM or SIGHUP the CLI removes its
temporary files and the empty directories it created, then ends by that
signal (a shell reports 130, 143 or 129, and a shell loop stops as it would
for any program). A signal the CLI was started with ignored, as under `nohup`,
stays ignored. Each rename is atomic, but a batch is not: outputs already
renamed when a later rename fails (exit code 74) or a signal arrives stay in
place. SIGKILL, or a SIGXFSZ whose default action
is not ignored, can leave a `.mathema-<pid>-<n>.tmp` file behind. On Windows
an interrupted run may leave its temporary files.

Outputs are replaced, not rewritten in place: an existing output becomes a new
file with the old permission bits, so another hard link to it keeps the old
contents, and extended attributes, ACLs and ownership are not carried over.
A symbolic link given as an output is followed, and the file it points to is
replaced. A FIFO, socket or device given as the single output is written in
place. Hard links and stdin are compared by file identity on Unix and Windows.
The check cannot see a file created or linked by another program while the
run is in progress.

`render --format png|jpeg` refuses to write image bytes to a terminal, through
stdout or an explicit `-o /dev/stdout`; give `-o <file>`, redirect stdout, or
pass `--force`. A batch writes only regular files, so its images never reach a
terminal, with or without `--force`.

Exit codes follow sysexits(3):

| Code | Meaning |
|---|---|
| 0 | success |
| 2 | invalid command-line arguments |
| 64 | unsupported option combination, undetectable format, or image output to a terminal |
| 65 | the input is invalid or exceeds a limit |
| 66 | an input file does not exist |
| 70 | rendering failed |
| 73 | an output would overwrite an input or another output, or cannot be a regular file; nothing was written |
| 74 | reading or writing a file failed; no output was changed, unless the failure came while renaming outputs into place, when those already renamed stay |
MTEF file arguments are treated as UTF-8 hex text by default. Pass
`--mtef-binary` (or its `--binary` alias) to read raw MTEF bytes, including an
OLE `Equation Native` header or a whole OLE object such as a `.docx`'s
`oleObject1.bin`. The flag implies `--from mtef`, though an
explicit `--from` may still be used. The binary mode accepts files and stdin,
including streams that are not valid UTF-8. File and stdin reads are bounded
by the library's configured input-size limit before parsing starts.

SVG output is **self-contained** for characters covered by the embedded Latin Modern Math faces: those glyph outlines are emitted as `<path>`/`<use>` elements. Characters without embedded coverage remain visible as `<text>` fallbacks and may depend on a client font. The diagnostic render routes report these fallbacks. SVG preserves CSS paint values for browser interpretation. PNG and JPEG accept named sRGB colors, 3/4/6/8-digit hex, and RGB or HSL functions with optional alpha. Raster diagnostics flag other paint values when the renderer substitutes black. SVG and PNG/JPEG share layout and covered glyph outlines, while rasterizer and fallback differences can affect pixel comparisons, so exact parity depends on the formula, scale, and renderer.

Text layout runs left to right. It uses the bundled face’s horizontal advances
when available. An uncovered wide CJK or emoji character receives a 1 em
advance. SVG can use a viewer font for it, and raster draws a hollow box.
Bidirectional reordering and shaping of complex scripts or emoji sequences
are outside the renderer’s text model.

PNG and JPEG measure the padded canvas at the requested scale. If its width
exceeds 8,192 pixels (or a smaller `RasterLimits::with_max_width`), they fit
it proportionally to that width first. If needed, they shrink it further until
the whole-pixel dimensions fit both the 8,192-pixel side ceiling and
`max_pixels`. The smallest readable fit is 25% of the requested scale. An
image already within the width limit keeps its scale and must fit the budgets
at that size. Pixel checks happen before allocation. The encoder then applies
the pixel-derived or explicitly configured byte cap. The CLI and diagnostic
render methods report the final fitted width. Use `mathema render --scale 0.5`
for half-size output or `--scale 2` for double resolution.

Format names: `latex` (`tex`), `mathml` (`mml`), `omml`, `mtef`, `unicodemath` (`um`), `svg`, `png`, `jpeg` (`jpg`).

Conversion and render commands use embedded-outline SVG by default. The builder
method `to_svg_text` and the WASM method `toSvgText` select the client-font
text backend. Both mark the SVG as an image and include a title and description.
LaTeX input also supplies the title text and a MathML `application/x-tex`
annotation from the original spelling, with TeX comments stripped and XML
characters escaped. Other input formats and caller-built ASTs get a generic
title and description. The MathML reader reports discarded source annotations.

To generate a TeX title and annotation from these inputs, pass
`--source-metadata tex` to `mathema render` or `mathema convert`, use
`SvgOptions::with_source_metadata(true)` in Rust, or pass `true` as the final
source-metadata argument to the WASM SVG methods. Use `--no-source-metadata`
or pass `false` to omit automatic metadata. Explicit titles, ARIA labels and
glyph ID prefixes still apply.

### LaTeX output profile

LaTeX output is a math fragment. The default profile keeps the existing
KaTeX-oriented spelling. Select `LatexProfile::PdfLaTeX` with
`Config::with_latex_profile` when compiling with pdfLaTeX. It protects colored
box bodies with `\ensuremath` and emits hexadecimal colors with xcolor models.
The portable baseline for ordinary formulas, colors, and the writer's common
structures is:

```tex
\documentclass{article}
\usepackage{amsmath,amssymb,xcolor}
\begin{document}
$ x^2 + y^2 = z^2 $
\end{document}
```

Replace the sample expression between the dollar signs with the generated
fragment.

Select this profile in the CLI with `mathema convert -f unicodemath -t latex
--latex-profile pdflatex`. It spells supported mathematical Unicode alphabets
using TeX commands. Writer diagnostics identify any remaining literal Unicode
characters that depend on the document's input definitions or fonts.

Some optional writer features require additional packages. `cancel` enables
cancel marks, `graphicx` enables reflection, `mathtools` enables selected
bracket accents, and `arydshln` enables dashed table rules. Add those packages
only when the corresponding constructs are present. Hexadecimal box colors
are emitted with xcolor's `HTML` model, so they remain valid in this profile.

## Features

No feature is enabled by default: a plain dependency is the conversion library
alone.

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

MTEF hexadecimal output and long XML text scans use SIMD on supported targets.
x86-64 selects SSSE3 and AVX2 at runtime, and AArch64 uses NEON when available.
On 32-bit ARM, fixed-size block loops can use NEON when built for a target such
as `thumbv7neon-unknown-linux-gnueabihf`; generic ARM builds also work.
WebAssembly builds select SIMD128 with `-Ctarget-feature=+simd128`. The web
demo selects a compatible module when it loads.

## WASM

Install the WebAssembly package with `npm install @devexzh/mathema`. It includes TypeScript declarations and selects a portable or SIMD128 binary at runtime. [Build instructions and examples](wasm/README.md)

## Architecture

```
Input string ──Reader──▸ MathExpr (AST) ──Writer──▸ Output string
                              │
                         LayoutBox tree ──emit──▸ SVG       (render)
                              │
                         rasterize ──▸ PNG/JPEG             (raster)
```

The shared AST (`MathExpr` / `MathNode`) models the union of all supported formats. Readers parse format-specific input into the heap AST; writers serialize it back out. `CompactExpr` stores the same expression in an arena, with compact-only helper nodes for table alignment and fenced separators plus side metadata for typesetting attributes and source provenance.

The optional `render` feature applies TeX layout rules for radicals, accents,
fractions and scripts, then emits standalone SVG paths or client-font SVG text.
At compile time, the `mathema-fonts` host macro reads the 13 Latin Modern OTFs
and generates the metrics, MATH records and outlines used by every renderer.
`font-embed` is an alias for `render`. With `raster`, tiny-skia draws ordinary
characters using bounded 4× supersampled masks and fills variants and assembly
parts directly. The PNG and JPEG encoders consume the resulting pixels.

## License

The Rust crate and npm package declare
`Apache-2.0 AND Unicode-3.0 AND LPPL-1.3c AND W3C-20150513`.
The source code uses Apache 2.0, including the adaptation of the MathJax
mhchem parser. The math-class table comes from Unicode's MathClassEx revision
15. [Apache licence](LICENSE) · [mhchem attribution](NOTICE) · [Unicode licence](LICENSE-UNICODE)

Test fixtures under `tests/fixtures/` have their own provenance and licence
notices. They are available in the source repository and excluded from the Rust crate archive.

`scripts/gen_entities.py` generates the MathML named references from W3C's
expanded HTML MathML entity set. W3C made this data available under its 2015
Software and Document License. MathML follows the W3C mappings for
`&epsilon;` (U+03B5) and `&varepsilon;` (U+03F5).
[W3C entity definitions, Appendix A.1](https://www.w3.org/TR/xml-entity-names/#epsilon) ·
[W3C relicensing announcement](https://www.w3.org/news/2015/w3c-adopts-new-software-and-document-license/) ·
[W3C licence](LICENSE-W3C)

The renderer links compiled Latin Modern font tables. The 13 original fonts
ship as separate files with the crate, npm package, website and native release
archives. Their GUST licences refer to LPPL 1.3c. See the upstream notices and
the description of the generated data. [Font notices](NOTICE-FONTS.txt) ·
[Compiled font data](NOTICE-MATHEMA-FONT-DATA.txt) ·
[Text font licence](LICENSE-LATIN-MODERN.txt) ·
[Math font licence](LICENSE-LATIN-MODERN-MATH.txt) · [LPPL](LICENSE-LPPL-1.3c.txt)
