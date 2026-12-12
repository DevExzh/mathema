# Fuzzing

One target per reader, plus round trips and rendering (`cargo +nightly fuzz list`).
The corpora (`fuzz/corpus/`) and artifacts are not committed.

`fuzz_arena_graph` constructs compact graphs directly. It reserves handles
before filling the nodes so edges can point in any direction. Prefix bytes
`F0 nn` and `F1 nn` build a unary chain or a doubled row chain of length
`nn`. The target runs consumers under separate work limits, including heap
conversion, serde, normalization, visitors, writing, layout and rendering.

The LaTeX targets (`fuzz_latex`, `fuzz_latex_roundtrip`,
`fuzz_cross_roundtrip`, `fuzz_layout`, `fuzz_svg_embed`, `fuzz_render_paths`)
have a dictionary and seeds, which libFuzzer needs to reach
environments and packages it would not spell by chance:

`fuzz_controlled_convert` uses the same LaTeX dictionary and seeds while
checking controlled one-shot output caps, diagnostics, cancellation and work
budgets. Its MTEF branch replays successful hex output through the binary
reader route.

```sh
mkdir -p fuzz/corpus/fuzz_latex
cargo +nightly fuzz run fuzz_latex fuzz/corpus/fuzz_latex fuzz/seeds/latex -- \
    -dict=fuzz/dict/latex.dict -max_len=2048
```

New finds go to the first directory. With `-fork=N`, run the built binary with
one corpus directory: merge the seeds into it first (`-merge=1 corpus
fuzz/seeds/latex`).

- `fuzz/dict/latex.dict` is generated from the reader's sources:
  `python3 scripts/gen_latex_dict.py`, after adding commands or environments.
- `fuzz/dict/unicode_math.dict` is generated in the same way
  (`python3 scripts/gen_unicode_math_dict.py`). `fuzz_unicode_math` reads its
  input as UnicodeMath; `fuzz_unicode_math_roundtrip` does after a first byte
  0xFF, besides the pieces its bytes pick (as after any odd first byte; even
  ones build LaTeX).
- `fuzz/seeds/latex/` is written by hand, one construct or package per file;
  `tests/latex_fuzz_seeds.rs` checks that every environment of the dictionary is
  in one, and that each is read and stable.
- `fuzz/seeds/mtef-ole/` (for `fuzz_mtef_ole`) holds the OLE compound files
  of `tests/fixtures/mtef-ole/`; the target puts the CFB signature on every
  input so that mutations reach the container reader's FAT, DIFAT, directory
  and mini-stream handling.
- `fuzz/seeds/mathml/` and `fuzz/seeds/omml/` (for `fuzz_mathml`, `fuzz_omml` and
  `fuzz_omml_roundtrip`) have operators next to letters and to nodes that draw
  nothing: what the LaTeX writer must set apart from a control word.
