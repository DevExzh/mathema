#!/usr/bin/env bash
# Build and verify a native CLI archive for the current host.
set -euo pipefail
out=$(realpath -m "${1:?usage: package_release.sh OUTPUT_DIRECTORY}")
mkdir -p "$out"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/mathema-release.XXXXXX")
trap 'rm -rf -- "${scratch:?}"' EXIT
host=$(rustc -vV | sed -n 's/^host: //p')
version=$(cargo pkgid -p mathema | sed 's/.*[#@]//')
name="mathema-$version-$host"
target=$(cargo metadata --locked --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
cargo build --release --locked --target "$host" --bin mathema --features cli,raster
node wasm/package-notices.mjs copy "$scratch/$name"
install -m 755 "$target/$host/release/mathema" "$scratch/$name/mathema"
tar -C "$scratch" -czf "$scratch/$name.tar.gz" "$name"
mkdir "$scratch/extracted"
tar -C "$scratch/extracted" -xzf "$scratch/$name.tar.gz"
node wasm/package-notices.mjs check-dir "$scratch/extracted/$name"
node wasm/package-notices.mjs check-binaries "$scratch/extracted/$name/mathema"
mv -- "$scratch/$name.tar.gz" "$out/$name.tar.gz"
echo "$out/$name.tar.gz"
