#!/usr/bin/env bash
# Build a throwaway crate that depends on mathema with default features, as a
# library user would, and check that none of the CLI dependencies come along.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/mathema-consumer.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT

mkdir "$scratch/src"
cat >"$scratch/Cargo.toml" <<TOML
[package]
name = "mathema-consumer"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
mathema = { path = "$root" }

[workspace]
TOML
cat >"$scratch/src/main.rs" <<'RS'
fn main() {
    let mathml = mathema::convert("x^2", mathema::Format::LaTeX, mathema::Format::MathML).unwrap();
    assert!(mathml.contains("<msup>"));
}
RS
# Start from the repository's lock file so the consumer resolves the same versions.
cp "$root/Cargo.lock" "$scratch/Cargo.lock"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}/consumer"
cargo run --quiet --manifest-path "$scratch/Cargo.toml"
tree=$(cargo tree --manifest-path "$scratch/Cargo.toml" --edges normal --prefix none)
if grep -E '^(clap|miette|indicatif|same-file|unicode-normalization|caseless|signal-hook|libc) ' <<<"$tree"; then
    echo "a default-features dependency on mathema pulls in CLI crates" >&2
    exit 1
fi
echo "library-only consumer builds with $(sort -u <<<"$tree" | wc -l) normal dependencies, no CLI crates"
