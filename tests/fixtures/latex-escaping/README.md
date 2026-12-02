# LaTeX escaping fixtures

MTEF inputs for `mtef_fuzz_inputs` in `tests/latex_escaping.rs`. Both were
written for this project by mathema's own MTEF writer; neither is taken from a
document or another project. The CLI writes MTEF as hexadecimal text; where it
is used, the file is that output decoded to bytes.

## `mtef-brace-operator.bin`

An n-ary operator whose character, `}`, has no LaTeX command, with a lower and
an upper limit and an empty body, as the whole superscript of `x`: it decodes
to `Superscript { base: x, sup: Nary { op: '}', sub: t, sup: 2, body: [],
limits: SubSup } }` and reads back as `x^{\mathop{\}}\nolimits_t^{2}}`. The
LaTeX writer before commit `1e7a6142` wrote the operator bare, so this script
argument was not one TeX token and its debug assertion failed (checked by
running `mtef_fuzz_inputs` against `49c822ed`).

The file is MTEF 3, written without edits by mathema's MTEF writer (the MTEF 3
writer puts the operator in a general `tmSUMOP` template, which reads back as
the same n-ary operator; MTEF 5 does not). Source, `brace.omml`:

```xml
<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup><m:nary><m:naryPr><m:chr m:val="}"/><m:limLoc m:val="subSup"/></m:naryPr><m:sub><m:r><m:t>t</m:t></m:r></m:sub><m:sup><m:r><m:t>2</m:t></m:r></m:sup><m:e/></m:nary></m:sup></m:sSup></m:oMath>
```

The CLI has no option for MTEF 3, so it was written through the library:

```rust
let read = mathema::from_omml(&std::fs::read_to_string("brace.omml")?)?;
let options = mathema::MtefWriteOptions::new(mathema::MtefVersion::V3);
std::fs::write("mtef-brace-operator.bin", read.to_mtef_bytes(&options)?)?;
```

## `mtef-relation-in-script.bin`

A relation with no LaTeX command (U+1C11) as the whole upper limit of a sum,
which reads back as `\sum\limits_i^{\mathrel{ᰑ}} y`. The writer only writes
an arrow template for an arrow, so the file is the writer's output for an
arrow with an empty label, with two edits:

```sh
mathema convert -f latex -t mtef '\sum\limits_{i}^{\xrightarrow{}} y' | xxd -r -p > arrow.bin
```

then, in `arrow.bin`, the byte sequence (it occurs once)

    0c 01 00 00 01 01 0b 02 00 96 92 21

is replaced by

    0c 01 01 01 01 0b 02 00 96 11 1c

The first edit turns the empty label line (`LINE`, no options, `END`) into a
null line, so the arrow has no label; the second replaces the arrow's
character U+2192 with U+1C11.

`mtef-relation-in-script.bin` was made with the writer at commit `dd97796` and
`mtef-brace-operator.bin` at `0d11d4cc`; a later writer may
write different bytes for the same source.
