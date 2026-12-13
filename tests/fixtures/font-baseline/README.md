# Font and renderer references

`SHA256SUMS` pins the complete capture at `c1aaa424`. The `integral_triple` formula now draws three integral signs with amsmath spacing. This changes its four PNGs, six SVGs and layout trace. The separately recorded dependency tree reflects the lockfile at that revision. All other renderer records match `0f0e9e83`, which changed only the PNG encoding of `74f35c78` (level 6 DEFLATE without a row filter, with 116 identical decoded images). `c589b329.sha256` pins the pre-switch renderer, captured from the equivalent rebased revision `46783d61`. The font compiler tests check its font records, and both browser modules check its public SVG hashes. `4838687.sha256` preserves the original 448-file capture at `4838687`. The 13 upstream inputs are pinned individually in `inputs.sha256` and `NOTICE-FONTS.txt`.

The capture runs in a temporary export of the specified Git revision. The public judge in `scripts/font-baseline/render.rs` compiles as an external integration test against that revision’s public API. The corpus and options in `cases.rs` are shared with the internal trace adapter.

The adapter emits heap and arena traces for each formula, plus `thresholds.txt` and `font-layout.txt`. Each captured revision selects its adapter with `scripts/font-baseline/traces/VERSION`. Revisions before the split use `v1.rs`. When renderer internals change, add an adapter for the new representation and update the version in the same commit. The capture joins the internal trace to each formula's public geometry, diagnostics and byte-limit records in their frozen order.

Use Python 3.12 or newer, Pillow and NumPy. Run the native CI comparison from the repository root with a scratch directory for the outputs.

```sh
CARGO_TARGET_DIR="$scratch/target-old" python3 scripts/font-baseline/capture.py "$scratch/reference" --pre-switch
python3 scripts/font-baseline/capture.py "$scratch/candidate" --rev HEAD --check-goldens
python3 scripts/font-baseline/compare.py "$scratch/reference" "$scratch/candidate" --aa
```

The first command checks the historical renderer hashes. To regenerate the full manifest, including font records and the dependency tree, use a fresh output directory.

```sh
python3 scripts/font-baseline/capture.py "$scratch/full" --rev HEAD
python3 scripts/font-baseline/capture.py "$scratch/full" --print-manifest > "$scratch/SHA256SUMS"
diff -u tests/fixtures/font-baseline/SHA256SUMS "$scratch/SHA256SUMS"
```

For an intentional baseline change, review the differences, update the manifest and its companion text fixtures, and pin the measured implementation commit as `BASE` in `capture.py`. To verify all original hashes, run `python3 scripts/font-baseline/capture.py "$scratch/original" --rev 4838687`.

Each face dump enumerates every Unicode scalar, records mapped GIDs and raster overrides, and includes each original GID's advance, optional control bounds, y-up command stream and complete y-down SVG path. The Math records keep presence, order, both script targets, variants in both directions and vertical assembly parts. The lookup files cover all 16 logical font IDs.

The renderer snapshots contain heap and arena traces with hexadecimal float bits, public geometry, diagnostics and byte-limit failures. They record variant and assembly choices at each threshold and the two adjacent floats. Complete SVGs exercise standalone and client text, both layout representations, prepared output, metadata and prefixes. The 26 parity formulas are supplemented by style, color, missing-character and fixed-geometry cases. Both PNG scales and backgrounds are decoded in comparisons. JPEG fixtures use the renderer's default quality.

The candidate must reproduce the active raster hashes exactly.
The historical and current `integral_triple` canvases differ in width, so
the AA comparison checks each of those files against its own pinned SHA-256
digest. For the formulas with unchanged layout, the historical comparison
applies same-origin coverage limits to ordinary glyphs. SVG, geometry,
glyph selection, diagnostics, limits and fixed vector pixels compare exactly. Each glyph file holds 15 alpha frames of 192 × 224 pixels in increasing ppem (8, 12.5, 16, 32, 64), then phase (0, 0.375, 0.625). Pooled, nearest-rank p95 and individual union-ink MAE limits are 2.5%, 5.5% and 8%. Peak alpha is limited to 96 and centroid displacement to 0.5 px. Formula limits are 2%, 4.5%, 5% and 64 channel levels, measured separately on white and transparent backgrounds. The fixed geometry fixture is exact in both modes.

The capture also re-encodes the white PNG to check each JPEG's exact color input, quality and encoder output. The AA comparison measures the decoded mixed-content JPEGs separately. `traces/font-layout.txt` fixes upright and italic metrics, script accent attachments, fallback resolution, and transformed recipe paths. `faces/math-coverage.bin` records the nonzero Unicode coverage bitmap independently of the primary cmap.

`sizes.tsv` preserves the original pre-switch Linux x86-64 release binaries and both web modules with Rust 1.98.1 and wasm-bindgen 0.2.130. Regenerate with `bash scripts/font-baseline/build-sizes.sh "$scratch/artifacts"` in the measured checkout and `python3 scripts/font-baseline/sizes.py "$scratch/artifacts"` (Python Brotli). Compression is per file. Native sizes may depend on checkout path and strip tool. Run `node scripts/font-baseline/compare-wasm.mjs "$scratch/artifacts"` to compare standalone and text SVG from both web modules against the native public-API hashes.

## Raster fixture changes

`raster-changes.tsv` gives the reason, frame count, union-ink MAE, worst frame
and peak channel difference for each image or glyph mask whose pixels changed
with the same layout. Each glyph file pools its 15 frames. Pass
`--report "$scratch/raster-changes.tsv"` to the AA comparison above and
omit the four `big_family_bars` rows with zero peak difference. Only their
PNG encoding changed. The layout change and the separate dependency record
are described above.

## Corpus comparison

For a corpus comparison, pass the same read-only input directories to both captures. Each per-input record includes the input digest and parse outcome. Successful inputs contribute both style sizes, heap and arena layout traces, geometry, ordered diagnostics, standalone and text SVG, prepared work counts and bounded output. The vector file records direct RGBA fills of vertical variants and assembly parts at two sizes and in both orientations.

```sh
python3 scripts/font-baseline/capture.py "$scratch/corpus-old" --rev 13f7fed2 --corpus "$corpus/fuzz_layout" --corpus "$corpus/fuzz_latex" --corpus "$corpus/review-controlled-7000-render"
python3 scripts/font-baseline/capture.py "$scratch/corpus-generated" --rev HEAD --corpus "$corpus/fuzz_layout" --corpus "$corpus/fuzz_latex" --corpus "$corpus/review-controlled-7000-render"
diff -rq "$scratch/corpus-old" "$scratch/corpus-generated"
```
