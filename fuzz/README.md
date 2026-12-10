# Fuzzing

One target per reader, plus round trips and rendering (`cargo +nightly fuzz list`).
The corpora (`fuzz/corpus/`) and artifacts are not committed.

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

## Limits

The targets read with `fuzz/support/limits.rs`'s `config()`: the default
`Config` with the node limit lowered from 1,000,000 to 100,000. A kilobyte of
nested `\pu`, `\SIlist` or `\qtylist` legitimately builds a tree as large as
the node limit allows. That takes under a second in a release build, but 6 to
30 seconds in a fuzzing build (ASan), so it shows up as a timeout and slows
the campaign. A smaller limit still reaches the same shapes, and reaches them
quickly. Two places keep the defaults:

- `fuzz_controlled_convert` checks the limits and budgets themselves;
- `fuzz_unicode_math_roundtrip` builds its input from a small grammar, so its
  trees stay small anyway.

Large trees at the default limits are timed in ordinary builds by
`tests/mhchem_nesting_time.rs` (nested `\pu`/`\ce`/siunitx up to the node
limit and the rewrite cap), `tests/number_runs_time.rs`,
`tests/latex_spaced_runs_time.rs` and `tests/writer_nesting_time.rs`.

The round trips (`fuzz_latex_roundtrip`, `fuzz_omml_roundtrip`,
`fuzz_cross_roundtrip`, `fuzz_unicode_math_roundtrip`, `fuzz_mtef`) read back
what they wrote. That output can be over a size limit the input was under,
for example LaTeX longer than the 4 MiB input limit, or a UnicodeMath row
that reads back as more than 65,535 items. In that case the target skips the
input. Every other read-back error still fails. `tests/support/limits.rs`
says which errors count as size limits: `InputTooLarge`, `OutputLimit`, and
`LimitExceeded` for nodes, arena size, list length, output bytes or work, but
not for depth.
