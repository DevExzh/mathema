# Font and renderer references

`SHA256SUMS` pins the complete capture at `c589b329`. The font compiler tests check its font records, and both browser modules check its public SVG hashes. `4838687.sha256` preserves the original 448-file capture at `4838687`. The 13 upstream inputs are pinned individually in `inputs.sha256` and `NOTICE-FONTS.txt`.

The capture runs in a temporary export of the specified Git revision. The public judge in `scripts/font-baseline/render.rs` compiles as an external integration test against that revision’s public API. The corpus and options in `cases.rs` are shared with the internal trace adapter.

The adapter emits heap and arena traces for each formula, plus `thresholds.txt` and `font-layout.txt`. Each captured revision selects its adapter with `scripts/font-baseline/traces/VERSION`. Revisions before the split use `v1.rs`. When renderer internals change, add an adapter for the new representation and update the version in the same commit. The capture joins the internal trace to each formula's public geometry, diagnostics and byte-limit records in their frozen order.

Use Python 3.12 or newer, Pillow and NumPy. Run the native CI comparison from the repository root with a scratch directory for the outputs.

```sh
python3 scripts/font-baseline/capture.py "$scratch/reference" --render-only
python3 scripts/font-baseline/capture.py "$scratch/candidate" --rev HEAD --render-only
python3 scripts/font-baseline/compare.py "$scratch/reference" "$scratch/candidate" --render-only
```

The first command checks the active renderer hashes. To regenerate the full manifest, including font records and the dependency tree, use a fresh output directory.

```sh
python3 scripts/font-baseline/capture.py "$scratch/full" --rev HEAD
python3 scripts/font-baseline/capture.py "$scratch/full" --print-manifest > "$scratch/SHA256SUMS"
diff -u tests/fixtures/font-baseline/SHA256SUMS "$scratch/SHA256SUMS"
```

For an intentional baseline change, review the differences, update the manifest and its companion text fixtures, and pin the measured implementation commit as `BASE` in `capture.py`. To verify all original hashes, run `python3 scripts/font-baseline/capture.py "$scratch/original" --rev 4838687`.

Each face dump enumerates every Unicode scalar, records mapped GIDs and raster overrides, and includes each original GID's advance, optional control bounds, y-up command stream and complete y-down SVG path. The Math records keep presence, order, both script targets, variants in both directions and vertical assembly parts. The lookup files cover all 16 logical font IDs.

The renderer snapshots contain heap and arena traces with hexadecimal float bits, public geometry, diagnostics and byte-limit failures. They record variant and assembly choices at each threshold and the two adjacent floats. Complete SVGs exercise standalone and client text, both layout representations, prepared output, metadata and prefixes. The 26 parity formulas are supplemented by style, color, missing-character and fixed-geometry cases. Both PNG scales and backgrounds are decoded in comparisons. JPEG fixtures use the renderer's default quality.

The default comparison is exact. For a later raster cutover, `--aa` enables the owner's same-origin coverage limits on the former fontdue sample. Each glyph file holds 15 alpha frames of 192 × 224 pixels in increasing ppem (8, 12.5, 16, 32, 64), then phase (0, 0.375, 0.625). Pooled, nearest-rank p95 and individual union-ink MAE limits are 2.5%, 5.5% and 8%. Peak alpha is limited to 96 and centroid displacement to 0.5 px. Formula limits are 2%, 4.5%, 5% and 64 channel levels, measured separately on white and transparent backgrounds. The fixed geometry fixture is exact in both modes.

The capture also re-encodes the white PNG to check each JPEG's exact color input, quality and encoder output. The AA comparison measures the decoded mixed-content JPEGs separately. `traces/font-layout.txt` fixes upright and italic metrics, script accent attachments, fallback resolution, and transformed recipe paths. `faces/math-coverage.bin` records the nonzero Unicode coverage bitmap independently of the primary cmap.

`sizes.tsv` measures the pinned Linux x86-64 release binaries and both web modules with Rust 1.98.1 and wasm-bindgen 0.2.130. Regenerate with `bash scripts/font-baseline/build-sizes.sh "$scratch/artifacts"` in the measured checkout and `python3 scripts/font-baseline/sizes.py "$scratch/artifacts"` (Python Brotli). Compression is per file. Native sizes may depend on checkout path and strip tool. Run `node scripts/font-baseline/compare-wasm.mjs "$scratch/artifacts"` to compare standalone and text SVG from both web modules against the native public-API hashes.

## Generated-renderer comparison

The comparison uses a disposable source export. Its manifest enables the optional host macro for rendering. Its package build script sets the internal `mathema_font_tables` cfg when that dependency is enabled. Setting the cfg through `RUSTFLAGS` in the shipping checkout produces a compile error. To run arbitrary Cargo checks there, pass `--generated --checkout-only --rev HEAD` to `capture.py` with a new directory.

```sh
python3 scripts/font-baseline/capture.py "$scratch/old"
python3 scripts/font-baseline/capture.py "$scratch/generated" --rev HEAD --generated
python3 scripts/font-baseline/compare.py "$scratch/old" "$scratch/generated" --generated --aa
```

For a corpus comparison, pass the same read-only input directories to both captures. Each per-input record includes the input digest and parse outcome. Successful inputs contribute both style sizes, heap and arena layout traces, geometry, ordered diagnostics, standalone and text SVG, prepared work counts and bounded output. The vector file records direct RGBA fills of vertical variants and assembly parts at two sizes and in both orientations.

```sh
python3 scripts/font-baseline/capture.py "$scratch/corpus-old" --rev 3013ffb4 --corpus "$corpus/fuzz_layout" --corpus "$corpus/fuzz_svg_embed" --corpus "$corpus/review-controlled-7000-render"
python3 scripts/font-baseline/capture.py "$scratch/corpus-generated" --rev HEAD --generated --corpus "$corpus/fuzz_layout" --corpus "$corpus/fuzz_svg_embed" --corpus "$corpus/review-controlled-7000-render"
diff -rq "$scratch/corpus-old" "$scratch/corpus-generated"
```
