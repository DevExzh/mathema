# MTEF in OLE compound files

OLE compound files (CFB, signature `D0 CF 11 E0`) holding one equation, as
Office embeds them, used by `tests/mtef_ole.rs`. Damaged and hostile
containers are built by that test instead of stored here.

They come from the govdocs1 corpus (Digital Corpora; documents of the U.S.
government, public domain). Each file is one embedded OLE object, unmodified:
for `.docx` and `.pptx` the archive member named below, for `.ppt` the object
PowerPoint stores zlib-compressed in an `ExOleObjStg` record of its
`PowerPoint Document` stream (record at the offset given), decompressed.

| File | Source zip | Member | Object | Equation |
| --- | --- | --- | --- | --- |
| `govdocs-docx-oleobject.bin` | `zipfiles/448.zip` | `448/448024.docx` | `word/embeddings/oleObject2.bin` | `Equation Native` (Equation Editor 3, MTEF 3): `\geq` |
| `govdocs-pptx-oleobject.bin` | `zipfiles/346.zip` | `346/346596.pptx` | `ppt/embeddings/oleObject18.bin` | `Equation Native` (Equation Editor 3, MTEF 3): a Gaussian `I(x)` |
| `govdocs-ppt-ole1-equation.bin` | `zipfiles/197.zip` | `197/197984.ppt` | `ExOleObjStg` at offset 46228 | `\u{1}Ole10Native` of an OLE 1 `Equation` object (`\u{1}CompObj` says `EQUATION`): bare MTEF 2 (Windows) in a 160-byte buffer with 51 bytes of leftovers after the final END |
