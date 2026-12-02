# MTEF writer fixtures

Equations with leading scripts (in `450.bin` one holds only a no-break space) (`tmSUB` / `tmSUP` / `tmSUBSUP` with
`tvSU_PRECEDES`) used by the MTEF writer tests. Each file is the
`Equation Native` stream (OLE header removed) of an OLE equation object
written by MathType 6, from the test suites of two Ruby projects, both
"Copyright (c) 2015 Jure Triglav", MIT License (licence text in
`../mtef/README.md`):

| File | Project | Path in the project |
| --- | --- | --- |
| `upstream-v5-leading-scripts.bin` | `mathtype` | `spec/fixtures/input/mathtype5/equation13.bin` |
| `upstream-v5-leading-scripts-sums.bin` | `mathtype_to_mathml` | `spec/fixtures/input/424.bin` |
| `upstream-v5-leading-space-script.bin` | `mathtype_to_mathml` | `spec/fixtures/input/450.bin` |

`mathtype_to_mathml` renders both with `mmultiscripts` and `mprescripts`
(its `spec/fixtures/expected/equation13.xml`, `424.xml` and `450.xml`): the scripts
belong to the item after them.

`fuzz-nested-piles.bin` was found by the `fuzz_mtef` target (minimized;
its seed is not recorded; its longest run shared with any fixture in
`../mtef` is 19 bytes): read leniently it gives a subscript holding about 65
nested one-column arrays, which the reader rebuilds deeper than the AST it
was written from.
