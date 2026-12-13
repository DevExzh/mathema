# LaTeX output

[Back to README](../README.md)

LaTeX output is a math fragment. The default profile keeps the existing
KaTeX-oriented spelling.

## pdfLaTeX profile

Select `LatexProfile::PdfLaTeX` with `Config::with_latex_profile` when
compiling with pdfLaTeX. It protects colored box bodies with `\ensuremath` and
emits hexadecimal colors with xcolor models. The portable baseline for
ordinary formulas, colors, and the writer's common structures is:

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

## Optional packages

Some optional writer features require additional packages. `cancel` enables
cancel marks, `graphicx` enables reflection, `mathtools` enables selected
bracket accents, and `arydshln` enables dashed table rules. Add those packages
only when the corresponding constructs are present. Hexadecimal box colors
are emitted with xcolor's `HTML` model, so they remain valid in this profile.

External tool checks for this profile are described in
[External compatibility checks](compatibility.md).

## MathJax, KaTeX and pdfLaTeX

The default profile's output is meant to work unchanged in MathJax 3 and 4
with their default TeX input, in KaTeX, and in pdfLaTeX with the packages
above. `tests/latex_vocabulary_fixtures.rs` pins every command and environment the
writer was seen to emit: a new one fails that test until it is checked in
these engines and listed. The writer's choices for portability:

- In text, a backslash is `$\backslash$` (in roman bold text
  `$\boldsymbol{\backslash}$`), a caret `\^{}` and a tilde `\~{}`: MathJax
  4's text macros have no `\textbackslash`, `\textasciicircum` or
  `\textasciitilde`. In LaTeX's default OT1 font encoding these have the
  widths of the commands they replace. Under `\usepackage[T1]{fontenc}`,
  `\^{}` and `\~{}` are the accents, each 1.11pt narrower than the ASCII
  glyphs, and KaTeX, like OT1 LaTeX, draws them raised.
- A row break before `[` or `*` is `\\[0pt]`, which in TeX is the same as
  `\\`. No output uses `\relax` as a separator, except undefined commands
  written with `UndefinedCommands::Keep`; MathJax has no `\relax`, so
  define it there as an empty macro (`tex: {macros: {relax: ''}}`) if you
  use that mode.
- Scripts beside a horizontal brace (`\overbrace`, `\underbrace`,
  `\overbracket`, `\underbracket`), an operator whose scripts are
  otherwise limits, are `\mathop{\overbrace{x}}\nolimits_o` in both
  profiles: KaTeX rejects `\overbrace{x}\nolimits_o` ("Limit controls must
  follow a math operator"), and pdfLaTeX sets both as the same box. A
  brace in `\mathop` with no script stays `\mathop{\overbrace{x}}`, which
  KaTeX spaces as an operator and not as the inner atom it makes of a
  bare brace. The
  writer puts `\limits` and `\nolimits` only after an operator command or
  the argument of `\mathop` or `\operatorname`.
- An integral whose limits go above and below in display style and beside
  it otherwise (MathML's movable `munderover`) is `\intop_a^b`, which
  pdfLaTeX, KaTeX and MathJax all read so; `\int` is `\intop\nolimits`,
  and `\int\limits` keeps the limits above and below in text style too.
  Other integrals have no such command in KaTeX or MathJax (`\ointop` is
  only MathJax 4's, `\displaylimits` neither's), so they are
  `\mathop{\oint}_a^b`, `\mathop{\iint}_a^b`: pdfLaTeX and MathJax move
  those limits with the style, KaTeX sets them beside the sign. In
  pdfLaTeX `\mathop{\oint}` is 0.82pt wider in text style (it loses the
  sign's italic correction), and under amsmath's `\iint` a wide lower limit
  is placed differently in display style. The pdfLaTeX profile writes the
  exact `\ointop_a^b` and `\iint\displaylimits_a^b`.
- The writer keeps present limits, including empty ones (`\sum_{}`).
  An argument such as `_{\kern0pt}`, `_{\phantom{}}` or `_{\textcolor{red}{}}`
  becomes `_{}`. Empty atoms that generate spacing stay in the limit
  (`\int_{{}\mathop{}}`). For corner scripts on a bare operator glyph,
  `\mathop{\sum}\nolimits_{}` keeps the empty script beside the operator.
  See [empty limits](formats.md#empty-limits) for the other formats.
- Negated relations without a command in all engines are `\not\subset`,
  `\not\supset`, `\not\equiv` and `\not\ni`. An ordinary dagger is
  `\mathord{\dagger}` (LaTeX's `\dag` in math, which MathJax lacks).
- `\left`, `\middle` and `\right` take only TeX's delimiters (with
  amssymb's corners); 〈 and 〉 (U+2329, U+232A, U+3008, U+3009) are
  `\langle` and `\rangle`. Other fence characters, such as `,`, `→`, `∣`
  or MathType's double brackets ⟦ ⟧, are written as `\mathopen{…}`,
  `\middle. \mathord{…}` and `\mathclose{…}` atoms beside a null
  delimiter `.`, so they do not stretch. stmaryrd's `\llbracket` does
  stretch after `\left` in pdfLaTeX, but KaTeX and MathJax reject it there.

Some commands have no portable spelling of the same meaning and width. The
writer keeps TeX's and KaTeX's, and these constructs depend on the engine:

| Commands | Missing in | Remedy |
|---|---|---|
| `\coloneqq`, `\Coloneqq`, `\eqqcolon`, `\coloneq`, `\eqcolon`, `\dblcolon`, `\colonapprox`, `\colonsim` and their capitals, `\approxcolon`, `\simcolon`, `\vcentcolon`; `\overbracket`, `\underbracket`; `dcases`, `dcases*`, `rcases`, `rcases*`, `drcases`, `matrix*`, `smallmatrix*` | MathJax default; pdfLaTeX without `mathtools` | MathJax's `mathtools` extension (`[tex]/mathtools`; it lacks `\vcentcolon`, and MathJax 3's lacks `\approxcolon`, `\simcolon`); `\usepackage{mathtools}`. KaTeX lacks `smallmatrix*`. |
| `\cancel`, `\bcancel`, `\xcancel`, `\boldsymbol`, `\textcolor`, `\colorbox`, `\fcolorbox` | MathJax with only `base` and `ams` | The default configuration autoloads them. |
| `\copyright`, `\pounds` | MathJax | |
| `\degree` | MathJax default; pdfLaTeX without `gensymb` | MathJax's `gensymb` extension; `\usepackage{gensymb}`. |
| `\char`, `\footnotesize`, `\oiint`, `\oiiint` | MathJax 3 (`\oiint`, `\oiiint`: pdfLaTeX without `esint`) | MathJax 4 has them. |
| `\ointop`, `\displaylimits` (pdfLaTeX profile only) | `\ointop`: KaTeX 0.16.47, MathJax 3; `\displaylimits`: KaTeX, MathJax | The default profile writes `\mathop{\oint}_a^b`, `\mathop{\iint}_a^b`. |
| `\iddots` | MathJax 3, KaTeX, pdfLaTeX without `mathdots` | |
| `\Arrowvert`, `\arrowvert`, `\bracevert`, `\iiiint`, `\idotsint`; the corners `\ulcorner`, `\urcorner`, `\llcorner`, `\lrcorner` after `\left`, `\middle` or `\right` | KaTeX 0.16.47 | |
| `\angl`, `\Overrightarrow`, `\overgroup`, `\undergroup`, `\overleftharpoon`, `\overrightharpoon`, `\overlinesegment`, `\underlinesegment`, `\utilde`, `\widecheck`, `\llbracket`, `\rrbracket`, `\lBrace`, `\rBrace`, `\imageof`, `\origof`, `\minuso`, `\approxcoloncolon`, `\simcoloncolon` | MathJax; pdfLaTeX without a package that defines them | KaTeX extensions; stmaryrd defines `\llbracket`, `\rrbracket`, `\lBrace` and `\rBrace`, the others have no standard package. |
| `\centernot`, `\cellcolor`, `\multicolumn`, `\reflectbox`, `\mathreflectbox`, `\raisebox`, `\mapsfrom`, `\varointclockwise`, `\ointctrclockwise` | Varies: MathJax and KaTeX lack most; `\centernot` and `\cellcolor` are MathJax extensions (`centernot`, `colortbl`) | `centernot`, `colortbl`, `graphicx`, `stmaryrd`, `esint` in pdfLaTeX. |

Other limits: MathJax 3 without its `textmacros` extension shows the
contents of `\text{…}` verbatim apart from `$…$`, so text-mode spellings
such as `\^{}` appear as typed; MathJax 4 loads `textmacros` by default.
The writer braces large operators in scripts (`x_{\sum}`, `x_{\idotsint}`)
so that amsmath's macro expansions stay inside the script. KaTeX also
requires braces around a large operator in a script and rejects a combining
mark directly after `$` or `{` in text.

These results are from MathJax 3.2.2 (`mathjax-full`) and 4.1.3
(`@mathjax/src`) with the `input/tex` component's default packages
(autoload, noundefined, newcommand, require, configmacros; textmacros in 4)
and separately with only `base` and `ams`, from KaTeX 0.16.47
(`throwOnError`, strict warnings recorded), and from pdfLaTeX (TeX Live)
with `amsmath`, `amssymb`, `xcolor` and the optional packages above. See
[External compatibility checks](compatibility.md).
