#!/usr/bin/env bash
# Run from the checkout being measured. Supply a scratch output directory.
set -euo pipefail
out=$(realpath -m "${1:?usage: build-sizes.sh OUTPUT}")
mkdir -p "$out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/target}"
cdylib=$(rustc --print file-names --crate-name mathema --crate-type cdylib - </dev/null)
for features in cli render raster font-embed; do
    cargo build --release --locked --bin mathema --lib --features "cli,$features"
    cp "$CARGO_TARGET_DIR/release/mathema" "$out/native-$features"
    strip -o "$out/native-$features.stripped" "$out/native-$features"
    node wasm/package-notices.mjs check-binaries "$out/native-$features" "$out/native-$features.stripped" \
        "$CARGO_TARGET_DIR/release/libmathema.rlib" "$CARGO_TARGET_DIR/release/$cdylib"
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
    node wasm/package-notices.mjs check-binaries "$out/$build/mathema_bg.wasm" \
        "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/mathema.wasm" \
        "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/libmathema.rlib"
done
