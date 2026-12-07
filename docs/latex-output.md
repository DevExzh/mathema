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
