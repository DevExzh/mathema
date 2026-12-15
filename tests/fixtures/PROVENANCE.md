# Fixture provenance

This file lists every file under `tests/fixtures/` and `fuzz/seeds/` by
source, with the terms that source states. The licence expression of the
crate (`Apache-2.0 AND Unicode-3.0 AND LPPL-1.3c AND W3C-20150513`, see
[`docs/licensing.md`](../../docs/licensing.md)) covers the code and data that
ship in the crate. It does not relicense these files. The files are in the
source repository only: `Cargo.toml` excludes `tests/fixtures/` and `fuzz/`
from the crate archive, and `scripts/verify_package.sh` checks that exclusion.
Each directory's README gives the details for its files.

## Inventory

| Directory | Files | Source | Terms |
| --- | --- | --- | --- |
| `font-baseline/` | `SHA256SUMS`, `*.sha256`, `*.tsv`, `dependencies.txt`, `README.md` | Hashes, sizes and records produced by this project's `scripts/font-baseline/` from its own renderer | Project files (Apache-2.0) |
| `latex-escaping/` | 2 `.bin` | Written by mathema's MTEF writer, one with documented byte edits | Project files (Apache-2.0) |
| `latex-vocabulary/` | `inputs.tsv` | Written for this project | Project files (Apache-2.0) |
| `mtef/` | 20 `v3-*`, `v5-*` (no `govdocs` in the name) | `trigonometric_ratios.doc`, a document by the project owner | Project files (Apache-2.0) |
| `mtef/` | 13 `govdocs-*`, `*-govdocs-*`, `v2-win-*` | govdocs1 corpus (Digital Corpora); reviewed file by file, [below](#govdocs1-review) | See below |
| `mtef/` | 15 `synthetic-*`, `synthetic.py` | Built by `synthetic.py` for this project | Project files (Apache-2.0) |
| `mtef/` | 6 `upstream-*` | Test suites of the Ruby projects `mathtype` and `mathtype_to_mathml` | MIT, "Copyright (c) 2015 Jure Triglav" (text in `mtef/README.md`) |
| `mtef/` | `golden.txt`, `README.md` | Written for this project | Project files (Apache-2.0) |
| `mtef-ole/` | `govdocs-docx-oleobject.bin` | govdocs1 corpus; reviewed, [below](#govdocs1-review) | See below |
| `mtef-ole/` | 2 `synthetic-*` | Built by `mtef/synthetic.py` | Project files (Apache-2.0) |
| `mtef-sizes/` | 16 `.bin` | Fuzzer mutations (`01`–`10`, `15`, `16`) and mathema writer output (`11`–`14`) | Project files (Apache-2.0) |
| `mtef-writer/` | 3 `upstream-*` | The same Ruby test suites as `mtef/upstream-*` | MIT, "Copyright (c) 2015 Jure Triglav" |
| `mtef-writer/` | `fuzz-nested-piles.bin` | Fuzzer find | Project files (Apache-2.0) |
| `omml/` | `word_paragraph.omml`, `powerpoint_paragraph.omml`, `nary_function_names.omml` | Written by hand from ECMA-376 | Project files (Apache-2.0) |
| `omml/` | `nary_function_name_55803174.omml` | Fuzzer input | Project files (Apache-2.0) |
| `omml/` | 3 `plurimath_*` | plurimath at commit `24732092` | BSD-2-Clause, "Copyright Ribose" (text in `omml/README.md`) |
| `unicode_math/` | 17 `.txt` | Fuzzer finds | Project files (Apache-2.0) |
| `fuzz/seeds/latex/`, `mathml/`, `omml/` | 59, 10, 9 files | Written by hand for this project | Project files (Apache-2.0) |
| `fuzz/seeds/mtef-ole/` | 3 `.bin` | Copies of the `mtef-ole/` fixtures | As `mtef-ole/` |

The fuzzer inputs in `mtef-sizes/` and `mtef-writer/` started from the MTEF
fixtures. Their longest byte runs shared with the replaced govdocs1 files
were checked on 2026-12-15: no shared run goes beyond header fields, zero
padding, fill bytes and MathType preference values (apart from runs of zeros
or `FF`, the longest is 34 bytes). They contain no equation content.

## govdocs1 review

govdocs1 (<https://digitalcorpora.org/corpora/file-corpora/files/>) is a
corpus of about a million documents. The files were collected from public web
servers in the `.gov` domain. Digital Corpora's terms of use place material
made by U.S. Government employees as part of their official duties under CC0,
and exclude "any material that explicitly claims a copyright". A document on a
`.gov` server is not necessarily a federal work. National laboratories run by
contractors, contractors' reports, university staff, conference speakers and
foreign institutions all publish there.

Each fixture taken from govdocs1 was reviewed on 2026-12-15. The review
records facts about each file and its source document. It is not a legal
determination of copyright status.

### Method

For each of the 31 files:

1. The source document was extracted from the corpus archive named in the
   fixture README. Its document ID was confirmed through the corpus's
   `govdocs1-first512-first4096-docid.txt`. Its download URL was looked up
   in the corpus's `dump.sql`.
2. The document's own properties were read: the OLE `SummaryInformation` and
   `DocumentSummaryInformation` title, author and company for `.doc`, `.ppt`
   and `.pps` files, and `docProps/core.xml` and `app.xml` for `.docx` and
   `.pptx` files.
3. The document's ASCII and UTF-16 text was searched for copyright notices
   (`©`, `(c)`, "Copyright", "All rights reserved"), reproduction and
   permission notices, preprint and journal references, contract notices
   ("Contract No.", "DE-AC", "prepared by", "prepared for", "operated by",
   "managed by") and "public domain". Copyright strings in embedded image
   data (ICC colour profiles from Hewlett-Packard, Apple and Adobe, and an
   image "Copyright Flag" field) were set aside as not being notices about
   the document.
4. The fixture itself was checked: its strings and OLE stream names, and the
   bytes after the equation (slack, leftovers). Its equation was decoded.
   Only one fixture held text beyond its equation, font names and OLE class
   names: four bytes, `este`, in the OLE 1 leftovers of
   `govdocs-ppt-ole1-equation.bin`.
   No fixture held a document summary or a notice.

### Classes

- **A, kept.** Either the source document was published by a U.S. federal
  agency under its own name, its properties or text name that agency and no
  contractor, and it shows no third-party notice; or the fixture is a bare
  equation of a few symbols (no words, no formula of several terms) and its
  source document shows no third-party notice, whoever wrote the document.
- **B, replaced.** The source document carries a third-party notice, or it is
  by a non-federal author (a contractor, a contractor-operated laboratory, a
  university, a company or a foreign institution) or its authorship could
  not be verified, and the fixture holds more than a few symbols: a formula,
  words or labels. Each B file was replaced by a `synthetic-*` file that
  exercises the same reader path (see `mtef/README.md` and
  `mtef-ole/README.md`). The tests that read it now read the replacement.
  No B file had to be removed without a replacement.

Result: 14 A, 17 B.

### Files

"Properties" quotes the company or organisation the document's properties or
title page give. Individuals' names are left out. "Host" is the host of the
download URL in `dump.sql`. "Equation" shows the content of a kept file and
only describes that of a replaced one. The replaced files remain in the
repository's history before this review.

| Fixture | Source member | Host | Document (properties) | Equation | Class | Now |
| --- | --- | --- | --- | --- | --- | --- |
| `mtef/govdocs-v3-buffer-slack.bin` | `231/231818.doc` | www.fhwa.dot.gov | FHWA hydraulic engineering circular; company "Parsons Brinckerhoff" (a contractor) | a fraction with subscripted letters | B: contractor, formula | `synthetic-v3-buffer-slack.bin` |
| `mtef/govdocs-v3-script-before-slash.bin` | `127/127291.doc` | d0server1.fnal.gov | Fermilab detector design report; company "Fermilab - Particle Physics Division" (contractor-operated laboratory) | a subscripted variable equal to a ratio and a decimal number | B: contractor laboratory, formula | `synthetic-v3-script-before-slash.bin` |
| `mtef/govdocs-v5-buffer-slack.bin` | `254/254031.doc` | www1.va.gov | VA survey methodology report "prepared by Westat" (a contractor) | `v(θ̂)` | A: bare equation, no notice | kept |
| `mtef/govdocs-v5-line-ruler.bin` | `816/816303.ppt` | www.phenix.bnl.gov | talk given in Frankfurt; company "NNBt." | a variable equal to a fraction of Greek letters | B: non-federal author, formula | `synthetic-v5-line-ruler.bin` |
| `mtef/govdocs-v5-bare-space-codes.bin` | `802/802059.ppt` | fire.pppl.gov | workshop talk citing an EFDA-JET preprint (European institution) | an integral of a word and a styled letter, equal to zero | B: foreign institution, formula with words | `synthetic-v5-bare-space-codes.bin` |
| `mtef/govdocs-v5-fraktur.bin` | `302/302170.ppt` | www.cs.sandia.gov | workshop talk; company "MPDC" (a university research group) | a Fraktur function of four arguments, equal to zero | B: university, formula | `synthetic-v5-fraktur.bin` |
| `mtef/govdocs-v5-script.bin` | `456/456574.doc` | genomics.lbl.gov | supplementary information to a research article; no organisation given | a statistical model with a script-letter distribution | B: authorship not verified, formula | `synthetic-v5-script.bin` |
| `mtef/govdocs-v5-symbol-arrow-extension.bin` | `871/871082.doc` | www.ed.gov | Department of Education report prepared under contract by RAND and AIR; "in the public domain with the exception of the cover photo, which is © 2007 JupiterImages Corp." | a conditional probability equal to a logistic expression | B: third-party notice, contractor, formula | `synthetic-v5-symbol-arrow-extension.bin` |
| `mtef/govdocs-v2-font-styles.bin` | `208/208232.ppt` | stm.arm.gov | science team meeting talk; no organisation given | a bold subscripted letter equal to a phrase of text | B: authorship not verified, words | `synthetic-v2-font-styles.bin` |
| `mtef/govdocs-v3-font-styles.bin` | `303/303614.ppt` | cnls.lanl.gov | talk; company "Center for Nonlinear Studies", Los Alamos (contractor-operated laboratory) | an integral of the squared modulus of a product of functions | B: contractor laboratory, formula | `synthetic-v3-font-styles.bin` |
| `mtef/govdocs-v5-defined-styles.bin` | `559/559481.ppt` | t8web.lanl.gov | workshop talk; company "UCR" (a university) | a physical relation with Greek letters and ħ, all bold | B: university, formula | `synthetic-v5-defined-styles.bin` |
| `mtef/govdocs-v3-size-points.bin` | `637/637999.ppt` | www-physics.lbl.gov | colloquium talk; company "Physics Department - Oxford University" | `↑` | A: one symbol, no notice | kept |
| `mtef/govdocs-v5-size-points.bin` | `723/723266.pps` | neutrons.ornl.gov | workshop talk; company "University of Michigan" | `r` | A: one letter, no notice | kept |
| `mtef/govdocs-v5-size-delta.bin` | `474/474123.doc` | www.cebaf.gov | Jefferson Lab advisory committee report (laboratory managed by SURA, Inc.) | `H` | A: one letter, no notice | kept |
| `mtef/govdocs-v3-size-typesize.bin` | `832/832299.ppt` | www-cdf.fnal.gov | collaboration talk; no organisation given | a force law with hand-sized digit subscripts | B: authorship not verified, formula | `synthetic-v3-size-typesize.bin` |
| `mtef/govdocs-v5-size-typesize.bin` | `848/848516.ppt` | astrogravs.gsfc.nasa.gov | workshop talk; company "California Institute of Technology" | `o` | A: one letter, no notice | kept |
| `mtef/v3-govdocs-decimal.bin` | `424/424693.ppt` | femci.gsfc.nasa.gov | NASA workshop talk; company "NASA Code 552" | `1.0` | A: bare number, no notice | kept |
| `mtef/v3-govdocs-tilde.bin` | `868/868817.doc` | www.nrel.gov | Colorado School of Mines subcontract report to NREL | `τ∼` | A: two symbols, no notice | kept |
| `mtef/v3-govdocs-prime.bin` | `090/090099.doc` | www.cs.sandia.gov | Sandia report SAND 2000-1436 (contractor-operated laboratory) | `p′` | A: two symbols, no notice | kept |
| `mtef/v3-govdocs-leading-script.bin` | `321/321609.ppt` | beamdocs.fnal.gov | talk; company "Fermilab \| Accelerator Division" | `Z_o` | A: two symbols, no notice | kept |
| `mtef/v3-govdocs-bold-accent.bin` | `183/183756.doc` | www-bdnew.fnal.gov | article, "Work supported by the US DOE under contract #DE-AC05-84ER40150"; company "Robert Kelly Associates" | bold `Ξ̂` | A: one symbol, no notice | kept |
| `mtef/v5-govdocs-colour.bin` | `700/700515.ppt` | p25ext.lanl.gov | talk; company "Los Alamos National Laboratory" | coloured `τ_0` | A: two symbols, no notice | kept |
| `mtef/v2-mac-prime-integral.bin` | `822/822775.ppt` | online04.lbl.gov | conference talk; no organisation given | a relation and a proportionality to an integral with primes | B: authorship not verified, formula | `synthetic-v2-mac-prime-integral.bin` |
| `mtef/v2-mac-roman-underbraces.bin` | `990/990293.ppt` | trotsky.arc.nasa.gov | workshop talk; no legible organisation | a chain of inequalities between time scales with text labels | B: authorship not verified, words | `synthetic-v2-mac-roman-underbraces.bin` |
| `mtef/v2-win-matrix-slack.bin` | `773/773208.ppt` | www.cpc.ncep.noaa.gov | NOAA workshop presentation; company "National Weather Service", slides name its Climate Services Division | `(1/8)` times a 3×3 matrix | A: federal agency, no notice | kept |
| `mtef/v2-win-mt-extra-slack.bin` | `127/127720.doc` | www.usda.gov | RUS Bulletin 1751F-810 of the Rural Utilities Service, "Office of primary interest: … Telecommunications Standards Division" | `L_g = 0.2ℓ(ℓn 155ℓ/d)` | A: federal agency, no notice | kept |
| `mtef/v4-hbar-root.bin` | `802/802062.ppt` | www.aps.anl.gov | conference talk; company "Naval Research Laboratory / IREAP-UMD" (federal and university) | an inequality with ħ, a square root and subscripts | B: joint authorship not verified, formula | `synthetic-v4-hbar-root.bin` |
| `mtef/v4-embellishments.bin` | `983/983458.ppt` | www-astro-theory.fnal.gov | conference talk; company "nd" (a university) | a differential equation with dotted and barred Greek letters | B: university, formula | `synthetic-v4-embellishments.bin` |
| `mtef-ole/govdocs-docx-oleobject.bin` | `448/448024.docx` | science.nature.nps.gov | National Park Service Natural Resource Report; company "National Park Service" | `≥` | A: federal agency, one symbol, no notice | kept |
| `mtef-ole/govdocs-pptx-oleobject.bin` | `346/346596.pptx` | replicator.phenix.bnl.gov | talk; company "BNL" (contractor-operated laboratory) | a Gaussian function of one variable | B: contractor laboratory, formula | `synthetic-equation-native-object.bin` |
| `mtef-ole/govdocs-ppt-ole1-equation.bin` | `197/197984.ppt` | projects.fnal.gov | talk; company "Quantum Research Services" (a private company) | a subscripted difference with an index range | B: private company, formula | `synthetic-ole1-equation.bin` |

The copies of the two replaced `mtef-ole/` files in `fuzz/seeds/mtef-ole/`
were replaced by copies of the synthetic files.
