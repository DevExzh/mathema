//! TypeScript type documentation for the WASM API.
//!
//! This module contains no runtime code. It documents the shape of
//! JavaScript objects produced by `serde-wasm-bindgen` serialization
//! of Rust types, for reference when maintaining `wasm/mathema.d.ts`.
//!
//! ## AST Serialization Schema
//!
//! The serde representation uses **externally-tagged** enums:
//! - `MathNode::Number("42")` -> `{ "Number": "42" }`
//! - `MathNode::Superscript { base, sup }` -> `{ "Superscript": { "base": ..., "sup": ... } }`
//! - `MathNode::Symbol(kind, text)` -> `{ "Symbol": ["Ordinary", "+"] }`
//!
//! `Option<T>` maps to `undefined` in JavaScript when it is empty, as a
//! missing key where serde skips it and as a present key otherwise.
//! `Box<T>` is transparent (serializes as `T`).
//! `char` serializes as a single-character string.
//!
//! ## Keeping types in sync
//!
//! When changing a serde-visible type (the AST in `src/ast/`, diagnostic codes
//! in `src/error.rs`, or the option objects in `converter.rs`):
//! 1. Update `wasm/mathema.d.ts` to match
//! 2. Build the package and run `node wasm/check-generated-types.mjs
//!    wasm/pkg/mathema.d.ts`, which compares every declared field and
//!    variant with the Rust source
//! 3. Run `cargo test --features wasm` to verify serde roundtrip
