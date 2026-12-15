# MTEF in OLE compound files

OLE compound files (CFB, signature `D0 CF 11 E0`) holding one equation, as
Office embeds them, used by `tests/mtef_ole.rs`. Damaged and hostile
containers are built by that test instead of stored here.
`fuzz/seeds/mtef-ole/` holds copies of these files.

| File | Source | Streams | Equation |
| --- | --- | --- | --- |
| `govdocs-docx-oleobject.bin` | govdocs1: `zipfiles/448.zip`, member `448/448024.docx`, archive member `word/embeddings/oleObject2.bin`, unmodified | `\u{1}CompObj`, `\u{1}Ole`, `\u{3}ObjInfo`, `Equation Native` | Equation Editor 3, MTEF 3: `\geq` |
| `synthetic-equation-native-object.bin` | built by `../mtef/synthetic.py` | `\u{1}CompObj` (`Microsoft Equation 3.0`, `Equation.3`), `\u{1}Ole`, `Equation Native` in the mini stream | Equation Editor 3, MTEF 3: `f(x)= \exp \left( -\frac{x}{2} \right)` |
| `synthetic-ole1-equation.bin` | built by `../mtef/synthetic.py` | `\u{1}CompObj` (`Equation`), `\u{1}Ole`, `\u{1}Ole10Native` | an OLE 1 `Equation` object: bare MTEF 2 (Windows) in a 128-byte buffer with 41 bytes of leftovers (a string fragment, fill and zeros) after the final END |

## Licensing

`govdocs-docx-oleobject.bin` comes from the govdocs1 corpus published by
Digital Corpora. The corpus files were collected from public `.gov` web
servers (see "Terms of the govdocs1 corpus" in `../mtef/README.md`). This file
was reviewed on 2026-12-15 together with the other govdocs1 fixtures. Its
source document is a National Park Service Natural Resource Report whose
document properties name the National Park Service as the company. The
document shows no third-party notice, and the object holds only `\geq`.

The two synthetic files replace `govdocs-pptx-oleobject.bin` and
`govdocs-ppt-ole1-equation.bin`. Those files held equations from conference
presentations whose document properties name a national laboratory and a
private company, so the review classed them as doubtful. The synthetic files
were written for this project and contain no document bytes. They keep the
container shapes the tests need: an `Equation Native` stream, and an OLE 1
buffer with leftovers after the equation. The review method and the facts
recorded for each file are in [`../PROVENANCE.md`](../PROVENANCE.md).
