# Formats

[Back to README](../README.md)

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

Format names on the CLI: `latex` (`tex`), `mathml` (`mml`), `omml`, `mtef`,
`unicodemath` (`um`), `svg`, `png`, `jpeg` (`jpg`).

## LaTeX

LaTeX output is a math fragment. Profiles and required packages are described
in [LaTeX output](latex-output.md).

## MathML

Input accepts both Presentation and Content MathML (Content is lowered to
Presentation on read); output emits **Presentation MathML only**.

## OMML

`to_omml()` writes the **pure** OMML dialect, which drops colour, font size and
bold or italic normal text with a writer diagnostic. Use the `word` or
`drawing` dialect (`OmmlOptions`, or `--omml-dialect` in the CLI) when the
formula goes into a Word or PowerPoint document. See the
[library guide](library.md#converting) for an example.

## MTEF (MathType)

`from_mtef_bytes` reads MTEF 2–5, including streams with a 28-byte OLE
`Equation Native` header and OLE compound files (the
`word/embeddings/oleObject1.bin` of a `.docx`) that hold one equation;
`MtefReader::ole_equations` lists every equation of a container that holds
several, such as a `.doc`. `ConvertResult::mtef_info()` returns the version
and header details. Supported character styles, sizes and v5 RGB colors
survive conversion. Reader diagnostics identify dropped features such as
positional nudges and tab stops. To write the supported source version family
and header form, pass `MtefWriteOptions::from_info` the parsed stream
information.

On the CLI, MTEF input is UTF-8 hex text by default; see
[CLI guide](cli.md#mtef-input) for binary input.

Notes on the older MTEF 2 and 4 formats: [MTEF legacy notes](mtef-legacy.md).
