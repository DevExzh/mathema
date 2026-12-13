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
    -dict=fuzz/dict/latex.dict -max_len=2048 -timeout=10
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

Every target except `fuzz_unicode_math_roundtrip` reads with
`fuzz/support/limits.rs`'s `config()`: the default
`Config` with the node limit lowered from 1,000,000 to 100,000. A kilobyte of
nested `\pu`, `\SIlist` or `\qtylist` legitimately builds a tree as large as
the node limit allows. That takes under a second in a release build, but 6 to
35 seconds in a fuzzing build (ASan), so it shows up as a timeout and slows
the campaign. A smaller limit still reaches the same shapes, and reaches them
quickly. `fuzz_controlled_convert` checks output caps, diagnostics,
cancellation and work budgets, none of which depend on the node limit.
`fuzz_unicode_math_roundtrip` builds its input from a small grammar, so its
trees stay small at the default limits.

Large trees at the default limits are timed in ordinary builds by
`tests/mhchem_nesting_time.rs` (nested `\pu`/`\ce`/siunitx up to the node
limit and the rewrite cap), `tests/number_runs_time.rs`,
`tests/latex_spaced_runs_time.rs` and `tests/writer_nesting_time.rs`.

The round trips (`fuzz_latex_roundtrip`, `fuzz_omml_roundtrip`,
`fuzz_cross_roundtrip`, `fuzz_mtef`) read back what they wrote. A large tree
can write output that is over a size limit the input was under. Such an
input is skipped only when both of these hold (`tests/support/limits.rs`):

- the error is `InputTooLarge`, `OutputLimit`, or `LimitExceeded` for nodes,
  list length or output bytes;
- the first read held at least a quarter of the node limit (25,000 nodes
  under the fuzz configuration).

A small tree whose output reaches a size limit has grown, and that still
fails. So does every other error, depth included.

On the first conversion, `fuzz_cross_roundtrip` skips unreadable LaTeX,
resource and output limits, and known MTEF restrictions. MTEF stores at
most 255 rows and 255 columns per matrix. Strict writing also refuses
non-whitespace control characters and characters without a 16-bit MTEF
representation. Other writer errors on readable input are faults, including
unexpected `Unsupported` errors.

On read-back, a route may still change its output up to the trip it must
settle by (`Route::settles_by`). If the outputs kept growing on every trip
past that point until the size limit, the check reports the growth.

The original nested `\SIrange` and `\qtylist` example is pinned by
`unicode_math_refuses_an_unrepresentable_list_on_the_first_write` in
`tests/cross_roundtrip.rs`. The UnicodeMath writer now refuses it on the
first trip, before it could produce a list the reader cannot store.
