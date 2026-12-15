# MTEF fixtures

Binary MathType equations used by `tests/mtef.rs`. `golden.txt` holds the
LaTeX each file converts to (`name: latex`, one line per file).

Files are bare MTEF data unless marked *OLE*, in which case they are complete
`Equation Native` streams that start with the 28-byte `EQNOLEFILEHDR`.
[`../PROVENANCE.md`](../PROVENANCE.md) lists every file with its source and
terms.

## From `trigonometric_ratios.doc`

Extracted from `trigonometric_ratios.doc`, a document authored by the project
owner; no external source, no licence restrictions. Each file is the
`Equation Native` stream of the named OLE storage. Goldens were checked against
a PDF rendering of the same document.

| File | Storage | MTEF | Exercises |
| --- | --- | --- | --- |
| `v3-function-names.bin` (OLE) | `ObjectPool/_1234567890` | 3 | function names, function-style punctuation |
| `v3-fraction-root-script.bin` | `ObjectPool/_1234567964` | 3 | fractions, root with null index, superscripts, MT Extra symbols |
| `v3-brace-matrix.bin` | `ObjectPool/_1234567944` | 3 | left brace with its glyph, matrix, content after the matrix |
| `v3-pile.bin` | `ObjectPool/_1234568171` | 3 | pile as the whole equation |
| `v3-subscripts.bin` | `ObjectPool/_1234568236` | 3 | subscript templates, function-style braces |
| `v3-bars.bin` | `ObjectPool/_1234568347` | 3 | absolute-value bars with private-use glyphs |
| `v3-brace-bar-text.bin` (OLE) | `ObjectPool/_1234568554` | 3 | nested fences, left bar only, Far East text, zero padding after END |
| `v3-over-arrow.bin` | `ObjectPool/_1234568556` | 3 | over-arrow template |
| `v3-function-powers.bin` | `ObjectPool/_1234568093` | 3 | superscript on a function name |
| `v3-equation-system.bin` | `ObjectPool/_1234568099` | 3 | two brace-and-matrix systems |
| `v5-fraction.bin` (OLE) | `ObjectPool/_1234567891` | 5 | definitions, equation preferences, fraction |
| `v5-bars-sqrt.bin` | `ObjectPool/_1234567921` | 5 | bar fence, square root, superscripts |
| `v5-interval.bin` | `ObjectPool/_1234568000` | 5 | interval template `(…]` |
| `v5-parens-functions.bin` | `ObjectPool/_1234568127` | 5 | paren templates, function-start flags, powers of functions |
| `v5-subscript.bin` | `ObjectPool/_1234568366` | 5 | subscript template |
| `v5-explicit-font.bin` | `ObjectPool/_1234568476` | 5 | FONT_STYLE_DEF and explicit-font characters |
| `v5-text-and-fonts.bin` (OLE) | `ObjectPool/_1234568477` | 5 | text and Far East text runs, explicit fonts |
| `v5-degrees-text.bin` | `ObjectPool/_1234568481` | 5 | degree signs, Far East punctuation |
| `v5-nested-fractions.bin` | `ObjectPool/_1234567972` | 5 | fractions inside fractions |
| `v5-plus-minus.bin` | `ObjectPool/_1234567915` | 5 | Symbol-style operators |

## From govdocs1

The `govdocs-*`, `*-govdocs-*` and `v2-win-*` files are complete `Equation
Native` streams (*OLE*, with the 28-byte `EQNOLEFILEHDR`) of equations in
documents of the govdocs1 corpus, copied byte for byte with the slack some
have after the equation. Each covers a MathType or Equation Editor habit that
Strict mode accepts. They are the files that the review described in
[`../PROVENANCE.md`](../PROVENANCE.md) kept: each is either a bare equation of
a few symbols with no third-party notice in its source document, or comes from
a document a U.S. federal agency published under its own name. The others
were replaced by the synthetic files below.

| File | Source zip | Member | Stream | MTEF | Exercises |
| --- | --- | --- | --- | --- | --- |
| `govdocs-v5-buffer-slack.bin` (OLE) | `zipfiles/254.zip` | `254/254031.doc` | `ObjectPool/_1085980190/Equation Native` | 5 | non-zero slack after the final END (MathType 4.0) |
| `govdocs-v3-size-points.bin` (OLE) | `zipfiles/637.zip` | `637/637999.ppt` | PowerPoint OLE object at offset 138953 | 3 | SIZE with an explicit size, 288/32 = 9 pt; the preview picture draws it at 288/32 pt |
| `govdocs-v5-size-points.bin` (OLE) | `zipfiles/723.zip` | `723/723266.pps` | PowerPoint OLE object at offset 253903 | 5 | SIZE with an explicit size, 384/32 = 12 pt; the preview picture draws it at 384/32 pt |
| `govdocs-v5-size-delta.bin` (OLE) | `zipfiles/474.zip` | `474/474123.doc` | `ObjectPool/_1060372244/Equation Native` | 5 | SIZE with a delta, full size - 2 pt |
| `govdocs-v5-size-typesize.bin` (OLE) | `zipfiles/848.zip` | `848/848516.ppt` | PowerPoint OLE object at offset 479105 | 5 | a letter at the Sub-Subscript size; the preview picture draws it at 161/32 pt, 42 % of 12 pt |
| `v3-govdocs-decimal.bin` (OLE) | `zipfiles/424.zip` | `424/424693.ppt` | not recorded | 3 | number with a function-style decimal point |
| `v3-govdocs-tilde.bin` (OLE) | `zipfiles/868.zip` | `868/868817.doc` | not recorded | 3 | ASCII tilde as the similarity relation |
| `v3-govdocs-prime.bin` (OLE) | `zipfiles/090.zip` | `090/090099.doc` | not recorded | 3 | apostrophe as a prime |
| `v3-govdocs-leading-script.bin` (OLE) | `zipfiles/321.zip` | `321/321609.ppt` | not recorded | 3 | leading-script template with nothing to lead |
| `v3-govdocs-bold-accent.bin` (OLE) | `zipfiles/183.zip` | `183/183756.doc` | not recorded | 3 | accent embellishment on a bold letter |
| `v5-govdocs-colour.bin` (OLE) | `zipfiles/700.zip` | `700/700515.ppt` | not recorded | 5 | COLOR_DEF and COLOR records |
| `v2-win-matrix-slack.bin` (OLE) | `zipfiles/773.zip` | `773/773208.ppt` | `ObjectPool/_974258288/Equation Native` (PowerPoint offset 87810) | 2, Windows, Equation Editor 2.1 | fraction, bracketed matrix, slack after the final END |
| `v2-win-mt-extra-slack.bin` (OLE) | `zipfiles/127.zip` | `127/127720.doc` | `ObjectPool/_888210011/Equation Native` | 2, Windows, Equation Editor 2.0 | MT Extra `ℓ` (0x6C), subscript, fraction, 13 bytes of slack; compared with the WMF picture its document stores, showing `L_g = 0.2ℓ(ℓn 155ℓ/d)` |

## Synthetic

The `synthetic-*` files are built record by record by
[`synthetic.py`](synthetic.py) (`python3 tests/fixtures/mtef/synthetic.py`
from the repository root; Python standard library only; deterministic). Their
equations were written for this project, and no bytes are copied from a
document. The MTEF 5 files start with the encoding, font and preference
records mathema's own writer emits, and every file has the `Equation Native`
header that writer writes. Each one replaces a govdocs1 equation that the
review in [`../PROVENANCE.md`](../PROVENANCE.md) classed as doubtful. It keeps
the record layout that the original exercised, as listed below, and the tests
that read the original now read the replacement and check the same behaviour.

| File | MTEF | Exercises | Replaces |
| --- | --- | --- | --- |
| `synthetic-v2-font-styles.bin` (OLE) | 2, Mac, Equation Editor | FONT style bytes 1 (Times) and 2 (Arial): bold `G` and `k`, italic `Two step` | `govdocs-v2-font-styles.bin` |
| `synthetic-v2-mac-prime-integral.bin` (OLE) | 2, Mac, Equation Editor | primes written as 0xA9, integral with limits, fractions, fnSPACE spaces (code 5) | `v2-mac-prime-integral.bin` |
| `synthetic-v2-mac-roman-underbraces.bin` (OLE) | 2, Mac, Equation Editor | Mac OS Roman text (`é` as 0x8E), underbraces with labels (fnEXPAND `B`), an italic Helvetica FONT | `v2-mac-roman-underbraces.bin` |
| `synthetic-v3-buffer-slack.bin` (OLE) | 3, Equation Editor 3.0 | heap fill (`EF`) after the final END, inside the size the header declares (a multiple of 4) | `govdocs-v3-buffer-slack.bin` |
| `synthetic-v3-font-styles.bin` (OLE) | 3, Equation Editor 3.10 | FONT style bytes 1 (Times New Roman Greek, `Ψ`) and 2 (@Arial Unicode MS, `K`) inside absolute-value bars | `govdocs-v3-font-styles.bin` |
| `synthetic-v3-script-before-slash.bin` (OLE) | 3, Equation Editor 3.1 | a subscript template (selector 44) before `/`, which belongs to the letter before it | `govdocs-v3-script-before-slash.bin` |
| `synthetic-v3-size-typesize.bin` (OLE) | 3, Equation Editor 3.1 | typesizes set by hand: digits beside letters at the Subscript size | `govdocs-v3-size-typesize.bin` |
| `synthetic-v4-embellishments.bin` (OLE) | 4, Mac, MathType 3.7 | dot, double-dot and bar embellishments without the MTEF 3 zero byte, angle brackets | `v4-embellishments.bin` |
| `synthetic-v4-hbar-root.bin` (OLE) | 4, Mac, MathType 3.7 | MT Extra `ℏ` (0x68), root, fence, scripts | `v4-hbar-root.bin` |
| `synthetic-v5-bare-space-codes.bin` (OLE) | 5, MathType 5.0 | Spacing-style characters written as the bare codes 2 and 4; an explicit font defined inside the equation | `govdocs-v5-bare-space-codes.bin` |
| `synthetic-v5-defined-styles.bin` (OLE) | 5, MathType 4.0 | EQN_PREFS with bold text, functions, numbers, symbols and upper-case Greek and bold italic variables and Greek; COLOR_DEF and COLOR; SIZE with 16-bit and 8-bit deltas; Spacing-style U+EF02; a parenthesis fence; an MT Extra `ℏ` | `govdocs-v5-defined-styles.bin` |
| `synthetic-v5-fraktur.bin` (OLE) | 5, MathType 5.2 | Euclid Fraktur letter as MTCode U+F00B with font position `L`; a `(` in the same font | `govdocs-v5-fraktur.bin` |
| `synthetic-v5-line-ruler.bin` (OLE) | 5, MathType 5.2 | LINE with `mtefOPT_LP_RULER`, its tab stop written without a RULER tag | `govdocs-v5-line-ruler.bin` |
| `synthetic-v5-script.bin` (OLE) | 5, MathType 5.2 | Euclid Math One letter as MTCode U+F103 with font position `D`; Spacing-style U+EF05; an MT Extra `∼` | `govdocs-v5-script.bin` |
| `synthetic-v5-symbol-arrow-extension.bin` (OLE) | 5, MathType 5.2 | Symbol-font arrow extension written as Adobe's U+F8E6; subscripts set by typesize records | `govdocs-v5-symbol-arrow-extension.bin` |

The pictures of the replaced equations confirmed some of the readings these
files test (bold and italic FONT styles, the drawn sizes of hand-set
typesizes); [`docs/mtef-legacy.md`](../../../docs/mtef-legacy.md) records that
evidence for the corpus as a whole.

## From MIT-licensed test suites

The `upstream-*` files cover structures the document above does not use. They
are the `Equation Native` streams (OLE header removed) of OLE equation objects
from the test suites of two Ruby projects, both
"Copyright (c) 2015 Jure Triglav", MIT License:

| File | Project | Path in the project |
| --- | --- | --- |
| `upstream-v3-limit-sum-embellishment.bin` | `mathtype` | `spec/fixtures/input/mathtype3/lim_embell.bin` |
| `upstream-v5-integrals.bin` | `mathtype_to_mathml` | `spec/fixtures/input/integrals.bin` |
| `upstream-v5-fences.bin` | `mathtype_to_mathml` | `spec/fixtures/input/fences.bin` |
| `upstream-v5-embellishments.bin` | `mathtype_to_mathml` | `spec/fixtures/input/embellishments_roots_long_divisions.bin` |
| `upstream-v5-sumop-limits.bin` | `mathtype_to_mathml` | `spec/fixtures/input/299.bin` |
| `upstream-v5-matrices.bin` | `mathtype_to_mathml` | `spec/fixtures/input/matrices.bin` |

Their goldens were checked against what those projects expect for the same
files: the decoded records (`mathtype`) or the MathML (`mathtype_to_mathml`).

Licence of the `upstream-*` files (identical in both projects):

```text
Copyright (c) 2015 Jure Triglav

MIT License

Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION
WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## Terms of the govdocs1 corpus

The `govdocs-*`, `*-govdocs-*` and `v2-win-*` files come from the govdocs1
corpus published by Digital Corpora
(<https://digitalcorpora.org/corpora/file-corpora/files/>). The files were
collected from public web servers in the `.gov` domain. The publisher
describes its files as "verbatim copies of files downloaded from USG
webservers" and states that the corpus "may be (to the best of our
knowledge) freely redistributed". Its terms of use
(<https://digitalcorpora.org/about-digitalcorpora/terms-of-use/>) place
material made by U.S. Government employees as part of their official duties
under CC0, and state that "any material that explicitly claims a copyright is
not subject to the CC0 license". Not every document on a `.gov` server is the
work of a federal employee: national laboratories, contractors, universities
and foreign institutions publish there too.

Each fixture taken from the corpus was reviewed on 2026-12-15 against its
source document. Fixtures carrying third-party notices, or taken from
documents of non-federal authors with more than a few symbols of content, were
replaced by synthetic ones. The method, the facts recorded for each file and
the result are in [`../PROVENANCE.md`](../PROVENANCE.md). The review records
facts. It is not a legal determination.
