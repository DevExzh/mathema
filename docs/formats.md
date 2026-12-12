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

## Empty limits

TeX sets a limit of a large operator that is present, even an empty one:
`\sum_{}x` has an empty box under the sum, 7pt deeper than `\sum x` in
display style, and every limit that draws nothing (`_{\kern0pt}`,
`_{\phantom{}}`, `_{\textcolor{red}{}}`) makes the same box as `_{}`. KaTeX
agrees. Mathema reads such a limit as the empty group, lays it out as TeX
does and writes it in each format where the format can hold it:

| Format | An empty limit | An empty script beside an operator (`\max\nolimits_{}`) |
|---|---|---|
| LaTeX | `\sum_{}`, `\intop_{}`, `\lim_{}`, `\mathop{X}_{}`, `\underbrace{x}_{}` | `\max\nolimits_{}`, `\mathop{\underbrace{x}}\nolimits_{}` |
| MathML | `<munder>` or `<munderover>` with an empty `<mrow>` | `<msub>` with an empty `<mrow>` |
| OMML | an `m:sub` or `m:sup` of `m:nary` that `m:subHide`/`m:supHide` does not hide; an empty `m:lim` of `m:limLow`/`m:limUpp` | an empty `m:sub` or `m:sup` of `m:sSub`, `m:sSup` or `m:sSubSup` |
| UnicodeMath | `∑_〖〗`, `lim_〖〗` | `〖max〗_〖〗` |
| MTEF 5 | the limit bits of the big-operator or limit template | dropped: MathType draws nothing for an empty script line |

OMML has one rule for an empty slot: it is kept where its base is a large
operator, whose limit or script TeX sets even when it is empty, and it is no
script elsewhere. Word shows any empty slot as a placeholder while the
equation is edited, so a placeholder is what an empty limit looks like
there. Beside another base an empty script is no script in every format (the
readers and writers drop `x_{}`); the OMML writer drops one that writes
nothing in OMML (`x_{\text{}}`, `x_{\\}`), with a diagnostic, since it would
be read back as no script. MTEF 3 has no limit bits, so an empty limit is
dropped there, and MTEF drops an empty script and an empty label of a
horizontal brace, with a diagnostic. In text
style a named operator's limits sit beside it, so OMML writes
`\textstyle\lim_{}` as a script, read back as `\lim\nolimits_{}`. A
horizontal brace is a large operator (`\underbrace` is a `\mathop`), whose
labels are its limits. A coloured operator in a group (`{\color{red}\sum}_{}`)
is an ordinary atom in TeX, whose scripts are no limits.

The readers and MathML writer preserve invisible operators (U+2061–U+2064)
even in limits. They never insert U+2061 FUNCTION APPLICATION. The LaTeX
writer spells each invisible operator `{}`. If that leaves the entire limit
blank, it writes a single empty group. For example, U+2062 INVISIBLE TIMES
as the lower limit of `\lg` gives `\lg_{}`. The same character followed by
`a` gives `\lg_{{}a}`, and as an ordinary subscript on `x` it gives `x_{{}}`.
Zero-width controls (U+200B–U+200D, U+2060 and U+FEFF) stay literal in LaTeX.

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
