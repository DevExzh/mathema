// Included in the generated ES module at the default URL used by wasm-bindgen.
function mathemaDefaultWasmUrl() {
  // (module (func (drop (i8x16.splat (i32.const 0)))))
  const simd = globalThis.MATHEMA_FORCE_SIMD ?? WebAssembly.validate(Uint8Array.of(
    0, 97, 115, 109, 1, 0, 0, 0, 1, 4, 1, 96, 0, 0, 3, 2, 1, 0,
    10, 9, 1, 7, 0, 65, 0, 253, 15, 26, 11
  ));
  return simd
    ? new URL('./mathema_simd128_bg.wasm', import.meta.url)
    : new URL('./mathema_bg.wasm', import.meta.url);
}
