# Formats

[Back to README](../README.md)

What each destination keeps, approximates or drops is in the
[fidelity matrix](fidelity.md).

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

The default `MathmlProfile::RoundTrip` output keeps private `data-*`
metadata for Mathema and MathJax round trips and is not the profile for
strict MathML 3 consumers. Use `MathmlOptions::standard()`
(`--mathml-profile standard`) for those; it never writes MathML 4 `intent`.
See [MathML profiles](fidelity.md#mathml-profiles).

## OMML

`to_omml()` writes the **pure** OMML dialect, which drops colour, font size and
bold or italic normal text with a writer diagnostic. Use the `word` or
`drawing` dialect (`OmmlOptions`, or `--omml-dialect` in the CLI) when the
formula goes into a Word or PowerPoint document. See the
[library guide](library.md#converting) for an example.

TeX gives every atom a class that decides the space around it: `{+}` is an
ordinary atom, and `{}` an empty one. Pure OMML keeps such a class in an
`m:box`, so that it reads back as the same formula. Word shows an empty box as
a dotted placeholder and sets no operator spacing around the content of
another, so the `word` and `drawing` dialects write what Word spaces as TeX
does instead:

| LaTeX | OMML for Word |
|---|---|
| `\sin x`, `\lim_{n} a`, `\mathop{\delta} x` | `m:func` with the operator as its name |
| `\int f(x)\,dx`, `\sum_i a_i b_i` | `m:nary` with all the factors in its body, not only the first |
| `\mathbin{\mathrm{mod}}`, `\mathrel{R}`, `\bigcirc` | the content, with TeX's space beside it written as space characters |
| the relation `:`, `\mathrel{\mathop{:}}` | U+2236 RATIO, which Word spaces as a relation |
| `\int f`, `\sum^n` (a limit missing) | U+200B in the missing limit, read back as none |
| `\overgroup`, `\overbracket`, `\underbrace`, `\underbracket` (a bracket over or under a base) | `m:acc`, which Word draws below for `⏟`, `⎵` and `⏝`; an arrow is an `m:groupChr`, and so is a mark under a base that is not flat |
| `a{+}b`, a bond of `\ce`, `\lvert -x\rvert` | the operator as normal text in Cambria Math, which Word does not space |
| `\xrightarrow{abcd}`, `\ce{A -> B}` | an arrow as long as its label, of U+23AF and the arrow (`⎯⎯→`), or the long form of `⇒`, `⇔`, `⇐` and `↦`, as normal text in Cambria Math |
| `\bullet`, `\bigstar` | U+2022, as large as in TeX, and `★` as normal text, as Word has no glyph for it in mathematics |
| `\nabla`, `\sharp`, `\flat`, `\natural`, `\checkmark`, `\circledS`, and bold Greek capitals | an upright run (`m:sty`), as Word would slant them |
| `\begin{aligned}a&=b&c&=d` | an em space between two equations of a row |
| `\colorbox` (only `word`) | `w:shd` on all that is in it. Word gives the background of the first run to the whole formula, so a formula that goes on after such a box starts with U+200B |
| `{x}`, `{}` | the content alone |

Word draws a mark below a base in an `m:acc` higher the taller the base is,
through a script, a fraction or a bracket, and takes the dot of an `i` or `j`
away. A base is flat where it has only Latin and Greek letters, digits and
signs on the line. Any other, as one with Chinese text, has an `m:groupChr`,
right in Word 2024, which Word 2019 draws above a smaller base.

Word 2019 draws the content of an `m:box` with `m:opEmu` and the base of an
`m:groupChr` smaller, and sets the body of an `m:nary` with a hidden limit apart
from the sign, so the dialects write none of these but the `m:groupChr` of the
table. Reading that back gives
function applications, groups, spaces and U+2236 which the source did not
have, and `\int` for `\smallint`; a bracket over a base or under a flat one reads back as
`\overlinesegment` or `\underlinesegment`, a line segment under any other base
as `\underbracket`, and an explicit empty limit (`\int_{}`) as none. A space the
source has beside such an operator stands for the operator's own, so none is
added on that side, and writing the read-back again gives the same OMML.
`OmmlOptions::with_atom_boxes` (`--omml-atom-boxes keep|omit` in the CLI)
chooses for any dialect. The spacing was measured in Word 2024. The reporter of
#30 found what Word 2019 draws smaller in earlier output; PowerPoint is not
checked. Word 2019 does not heed the properties of an `m:groupChr` below its
base, a frame, a strike or a phantom: `\boxed`, `\cancel` and `\phantom` are
wrong there, and `\underrightarrow` probably is.

The two dialects also give a fraction bar, radical, fence, accent, large
operator, brace and frame the colour of `\textcolor`, in `m:ctrlPr`. Bold and
italic text keeps its weight and slant in any text font, but `\textsf` text
has the font of the document, with a writer diagnostic. `\texttt` text is in
Consolas, without weight or slant.

Word shows the same placeholder in any argument that holds nothing, such as
the numerator of `\frac{}{2}` or the body of a lone `\sum_i`. Output without
the boxes puts a zero-width space (U+200B) there, and the OMML reader takes an
argument that holds only that for an empty one.

## Empty limits

TeX sets a present limit even when it is empty. In display style the empty
box under `\sum_{}x` makes it 7pt deeper than `\sum x`. Limits such as
`_{\kern0pt}`, `_{\phantom{}}` and `_{\textcolor{red}{}}` make the same box
as `_{}`. Mathema reads these as an empty group, and also a limit of only
line breaks and style switches (`_{\\}`, `_{\displaystyle}`). A limit that
also has invisible operators (U+2061–U+2064) keeps those operators and
loses its line breaks and style switches: `\sum_{\\}x` with U+2062
INVISIBLE TIMES before the `\\` sets the same box as `\sum_{}x`. This is
a deliberate normalization of every reader's tree, not only LaTeX's: a
MathML `<munder>`, `<msub>` or `<munderover>` limit of a large operator
that holds only `<mspace linebreak="newline"/>` (and invisible operators)
loses the line break when it is read. It is set as the empty limit, and
LaTeX writes it `_{}`. OMML, UnicodeMath and MTEF limits are treated the
same way. A line break in a limit that draws something, or outside a
limit, is kept.

A limit can still take up space without any visible glyphs. In
`\int_{{}\mathop{}}`, TeX inserts space between the ordinary atom and the
operator, so Mathema keeps both.

| Format | An empty limit | An empty script beside an operator (`\max\nolimits_{}`) |
|---|---|---|
| LaTeX | `\sum_{}`, `\intop_{}`, `\lim_{}`, `\mathop{X}_{}`, `\underbrace{x}_{}` | `\max\nolimits_{}`, `\mathop{\underbrace{x}}\nolimits_{}` |
| MathML | `<munder>` or `<munderover>` with an empty `<mrow>` | `<msub>` with an empty `<mrow>` |
| OMML | an `m:sub` or `m:sup` of `m:nary` that `m:subHide`/`m:supHide` does not hide; an empty `m:lim` of `m:limLow`/`m:limUpp` | an empty `m:sub` or `m:sup` of `m:sSub`, `m:sSup` or `m:sSubSup` |
| UnicodeMath | `∑_〖〗`, `lim_〖〗` | `〖max〗_〖〗` |
| MTEF 5 | the limit bits of the big-operator or limit template | dropped: MathType draws nothing for an empty script line |
| MTEF 3 | dropped with a diagnostic: there are no limit bits, and MathType draws nothing for an empty line | dropped with a diagnostic |

Word shows an empty slot as a placeholder while editing. OMML keeps an
empty script on a large operator. In text style a named operator's limits
sit beside it, so OMML writes `\textstyle\lim_{}` as a script, read back as
`\lim\nolimits_{}`. An ordinary base loses an empty script (`x_{}`). The
OMML writer reports when it drops a script that produces no OMML content
(`x_{\text{}}`, `x_{\\}`). A group such as `{\color{red}\sum}` is an
ordinary atom in TeX.

MTEF 3 lacks the limit bits of MTEF 5, so it drops an empty limit with a
diagnostic (`\sum_{}x` is read back as `\sum\limits x`). Both versions
drop an empty script in a script template (`\max\nolimits_{}`) with a
diagnostic. Horizontal braces use a separate label slot.
In both versions `\underbrace{ab}_{}` has a present, empty line in that
slot and `\underbrace{ab}` has a null slot. The label survives a round trip.

The LaTeX reader keeps authored invisible operators (U+2061–U+2064) in
limits, and MathML preserves them. Mathema never inserts U+2061 FUNCTION
APPLICATION. The LaTeX writer spells an individual invisible operator
as `{}` and writes a single empty group for a blank limit. U+2062 INVISIBLE
TIMES as the lower limit of `\lg` gives `\lg_{}`. The same character followed
by `a` gives `\lg_{{}a}`, and as an ordinary subscript on `x` it gives
`x_{{}}`. Zero-width controls (U+200B–U+200D, U+2060 and U+FEFF) stay
literal in LaTeX.

This rule applies to individual symbol nodes. A single MathML token such
as `<mo>&#x2061;&#x2062;</mo>` can reach LaTeX as two literal characters
on the first pass. The UnicodeMath reader can lose an authored U+2061
inside a grouped limit such as `lim_〖…〗`.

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
