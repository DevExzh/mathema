# Rendering

[Back to README](../README.md)

Rendering needs the `render` feature for SVG and `raster` for PNG and JPEG.

## SVG

SVG output is **self-contained** for characters covered by the embedded Latin Modern Math faces: those glyph outlines are emitted as `<path>`/`<use>` elements. Characters without embedded coverage remain visible as `<text>` fallbacks and may depend on a client font. The diagnostic render routes report these fallbacks.

Conversion and render commands use embedded-outline SVG by default. The builder
method `to_svg_text` and the WASM method `toSvgText` select the client-font
text backend.

## Colors and parity

SVG preserves CSS paint values for browser interpretation. PNG and JPEG accept named sRGB colors, 3/4/6/8-digit hex, and RGB or HSL functions with optional alpha. Raster diagnostics flag other paint values when the renderer substitutes black. SVG and PNG/JPEG share layout and covered glyph outlines, while rasterizer and fallback differences can affect pixel comparisons, so exact parity depends on the formula, scale, and renderer.

## SVG metadata

Both SVG backends mark the SVG as an image and include a title and description.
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

## Text layout

Text layout runs left to right. It uses the bundled face’s horizontal advances
when available. An uncovered wide CJK or emoji character receives a 1 em
advance. SVG can use a viewer font for it, and raster draws a hollow box.
Bidirectional reordering and shaping of complex scripts or emoji sequences
are outside the renderer’s text model.

## Raster size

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

The pixel and byte budgets themselves are described in
[Limits and resources](limits.md#output-budgets).
