#!/usr/bin/env bash
# Build, smoke-test and package the mathema CLI for one target.
#
#   scripts/package_release.sh OUTPUT_DIRECTORY [TARGET]
#
# TARGET defaults to the host. The binary is built with the release profile
# overridden here to fat LTO, one codegen unit and no symbol table, so the
# script also packages a tree whose Cargo.toml predates it. Unix targets give a .tar.gz, Windows
# targets a .zip; each archive holds the binary and the licence notices, and
# gets a `<archive>.sha256` file in `sha256sum` format. The binary is run
# once, so TARGET must be runnable on the host.
set -euo pipefail
# Not `realpath -m`: macOS ships the BSD realpath, which lacks it.
mkdir -p -- "${1:?usage: package_release.sh OUTPUT_DIRECTORY [TARGET]}"
out=$(cd -- "$1" && pwd)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/mathema-release.XXXXXX")
trap 'rm -rf -- "${scratch:?}"' EXIT
host=$(rustc -vV | sed -n 's/^host: //p')
target=${2:-$host}
version=$(cargo pkgid -p mathema | sed 's/.*[#@]//')
name="mathema-$version-$target"
target_dir=$(cargo metadata --locked --format-version 1 --no-deps |
  node -e 'let s = ""; process.stdin.on("data", d => s += d).on("end", () => console.log(JSON.parse(s).target_directory))')

# Git Bash on Windows: turn native paths into ones its tools accept.
if command -v cygpath > /dev/null; then target_dir=$(cygpath -u "$target_dir"); fi

exe=mathema
case "$target" in *-windows-*) exe=mathema.exe ;; esac

CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
  CARGO_PROFILE_RELEASE_STRIP=symbols \
  cargo build --release --locked --target "$target" --bin mathema --features cli,raster
binary="$target_dir/$target/release/$exe"

# The binary must start and convert on the runner that built it.
"$binary" --version
converted=$("$binary" convert -f latex -t mathml 'x^2')
case "$converted" in *'<msup>'*) ;; *) echo "::error::$exe convert gave: $converted" >&2; exit 1 ;; esac

node wasm/package-notices.mjs copy "$scratch/$name"
cp -- "$binary" "$scratch/$name/$exe"
chmod 755 "$scratch/$name/$exe"

case "$target" in
  *-windows-*)
    archive="$name.zip"
    # Windows' own bsdtar writes and reads zip archives.
    wintar="$(cygpath -u "${SYSTEMROOT:-C:\\Windows}")/System32/tar.exe"
    (cd "$scratch" && "$wintar" -a -c -f "$archive" "$name")
    mkdir "$scratch/extracted"
    (cd "$scratch/extracted" && "$wintar" -x -f "../$archive")
    ;;
  *)
    archive="$name.tar.gz"
    tar -C "$scratch" -czf "$scratch/$archive" "$name"
    mkdir "$scratch/extracted"
    tar -C "$scratch/extracted" -xzf "$scratch/$archive"
    ;;
esac
node wasm/package-notices.mjs check-dir "$scratch/extracted/$name"
node wasm/package-notices.mjs check-binaries "$scratch/extracted/$name/$exe"

mv -- "$scratch/$archive" "$out/$archive"
digest=$(node -e 'const c = require("crypto"), f = require("fs"); console.log(c.createHash("sha256").update(f.readFileSync(process.argv[1])).digest("hex"))' "$out/$archive")
printf '%s  %s\n' "$digest" "$archive" > "$out/$archive.sha256"
cat "$out/$archive.sha256"
