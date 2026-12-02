#!/usr/bin/env bash
# Run from the checkout being measured. Supply a scratch output directory.
set -euo pipefail
out=$(realpath -m "${1:?usage: build-sizes.sh OUTPUT}")
mkdir -p "$out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/target}"
for features in cli render raster font-embed; do
    cargo build --release --locked --bin mathema --features "cli,$features"
    cp "$CARGO_TARGET_DIR/release/mathema" "$out/native-$features"
    strip -o "$out/native-$features.stripped" "$out/native-$features"
done
for build in wasm wasm-simd wasm-core; do
    flags=-relaxed-simd,-simd128
    features=wasm,render
    if [[ $build == wasm-simd ]]; then flags=+simd128; fi
    if [[ $build == wasm-core ]]; then features=wasm; fi
    RUSTFLAGS="-Ctarget-feature=$flags" cargo build --release --locked --lib \
        --target wasm32-unknown-unknown --no-default-features --features "$features"
    "${WASM_BINDGEN:-wasm-bindgen}" --target web --typescript --out-dir "$out/$build" \
        --out-name mathema "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/mathema.wasm"
done
