# Licensing

[Back to README](../README.md)

The Rust crate and npm package declare
`Apache-2.0 AND Unicode-3.0 AND LPPL-1.3c AND W3C-20150513`.

## Source code

The source code uses Apache 2.0, including the adaptation of the MathJax
mhchem parser. The math-class table comes from Unicode's MathClassEx revision
15. [Apache licence](../LICENSE) · [mhchem attribution](../NOTICE) · [Unicode licence](../LICENSE-UNICODE)

## Test fixtures

Test fixtures under `tests/fixtures/` and fuzzing seeds under `fuzz/seeds/`
have their own provenance and licence notices. The licence expression above
does not cover them. They are available in the source repository and excluded
from the Rust crate archive. [Fixture provenance](../tests/fixtures/PROVENANCE.md)
lists every file by source and terms: project files (Apache 2.0), MIT and
BSD-2-Clause test-suite files, and a few equations from the govdocs1 corpus.
Each govdocs1 file was reviewed against its source document, and doubtful ones
were replaced by synthetic equations.

## MathML entities

`scripts/gen_entities.py` generates the MathML named references from W3C's
expanded HTML MathML entity set. W3C made this data available under its 2015
Software and Document License. MathML follows the W3C mappings for
`&epsilon;` (U+03B5) and `&varepsilon;` (U+03F5).
[W3C entity definitions, Appendix A.1](https://www.w3.org/TR/xml-entity-names/#epsilon) ·
[W3C relicensing announcement](https://www.w3.org/news/2015/w3c-adopts-new-software-and-document-license/) ·
[W3C licence](../LICENSE-W3C)

## Fonts

The renderer links compiled Latin Modern font tables. The 13 original fonts
ship as separate files with the crate, npm package, website and native release
archives. Their GUST licences refer to LPPL 1.3c. See the upstream notices and
the description of the generated data. [Font notices](../NOTICE-FONTS.txt) ·
[Compiled font data](../NOTICE-MATHEMA-FONT-DATA.txt) ·
[Text font licence](../LICENSE-LATIN-MODERN.txt) ·
[Math font licence](../LICENSE-LATIN-MODERN-MATH.txt) · [LPPL](../LICENSE-LPPL-1.3c.txt)
