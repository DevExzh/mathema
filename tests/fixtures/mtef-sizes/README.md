# Nested MTEF sizes

Inputs the `fuzz_mtef` target found while font sizes were being added: they
nest typesizes in operator slots, primes and fences, and once took more than
one rewrite to settle. Each is stable without sizes as well. They are fuzzer
mutations, not documents.

## Ancestry

The fuzzer started from the fixtures in `../mtef` and `../mtef-writer` and its
own corpus, which is not kept, so the exact seed of each file is not
recorded. What the bytes show (longest common run with any fixture in
`../mtef` or `../mtef-writer`):

| Files | Longest shared run | With |
| --- | --- | --- |
| `01.bin`–`10.bin` | 14–63 bytes | files in `../mtef` |
| `11.bin`, `13.bin` | 120 and 171 bytes | `../mtef-writer/upstream-v5-leading-scripts-sums.bin` (MIT, see `../mtef/README.md`) |
| `12.bin` | 205 bytes | `../mtef-writer/upstream-v5-leading-scripts-sums.bin` (MIT) |

Runs of about 100 bytes shared with other MathType files are MathType's
standard equation-preference and font-definition block, which every MathType
5 equation of the same version starts with. If a file is found to derive from
material that may not be redistributed, replace it with an input written by
mathema's MTEF writer that exercises the same records, as
`../latex-escaping/README.md` does.
