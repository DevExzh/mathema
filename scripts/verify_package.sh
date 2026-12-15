#!/usr/bin/env bash
set -euo pipefail

scratch=$(mktemp -d "${TMPDIR:-/tmp}/mathema-package.XXXXXX")
trap 'rm -rf -- "${scratch:?}"' EXIT
cargo package --locked --list -p mathema >"$scratch/package.list"
if grep -E '^(tests/fixtures|fuzz)/' "$scratch/package.list" >&2; then
    echo 'Test fixtures and fuzzing seeds must stay out of the crate archive' >&2
    exit 1
fi

# Multi-package Cargo stages the macro in a temporary registry before verifying
# the normalized renderer manifest, including the optional renderer dependency.
if ! cargo package --locked --all-features -p mathema-fonts -p mathema >"$scratch/package.log" 2>&1; then
    cat "$scratch/package.log" >&2
    exit 1
fi
if grep -E 'warning: ignoring (example|benchmark)' "$scratch/package.log" >&2; then
    exit 1
fi
cargo metadata --locked --no-deps --format-version 1 >"$scratch/metadata.json"
python3 - "$scratch" "$@" <<'PY'
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tomllib

scratch = Path(sys.argv[1]).resolve()
if sys.argv[2:] not in ([], ["--msrv"]):
    sys.exit("usage: scripts/verify_package.sh [--msrv]")
meta = json.loads((scratch / "metadata.json").read_text())
manifest = Path("Cargo.toml").resolve()
package = next(p for p in meta["packages"] if Path(p["manifest_path"]) == manifest)
prefix = f"{package['name']}-{package['version']}"
target = Path(meta["target_directory"])
archive = target / "package" / (prefix + ".crate")
notices = (
    "LICENSE", "NOTICE", "LICENSE-UNICODE", "LICENSE-W3C", "LICENSE-LATIN-MODERN.txt",
    "LICENSE-LATIN-MODERN-MATH.txt", "LICENSE-LPPL-1.3c.txt",
    "MANIFEST-Latin-Modern.txt", "MANIFEST-Latin-Modern-Math.txt", "NOTICE-FONTS.txt",
    "NOTICE-MATHEMA-FONT-DATA.txt",
)
with tarfile.open(archive) as crate:
    listed = set((scratch / "package.list").read_text().splitlines())
    archived = {member.name.removeprefix(prefix + "/") for member in crate if not member.isdir()}
    if archived != listed:
        sys.exit(f"Archive differs from cargo package --list: {sorted(archived ^ listed)}")
    build_outputs = sorted(path for path in archived if path.startswith(
        ("wasm/pkg", "pkg/", "target/", "dist/", "node_modules/", "3rdparty/")) or path.endswith(".tgz"))
    if build_outputs:
        sys.exit(f"Build outputs in {archive}: {build_outputs}")

    def contents(name):
        member = crate.extractfile(f"{prefix}/{name}")
        if member is None:
            sys.exit(f"Missing file in {archive}: {name}")
        return member.read()

    assert tomllib.loads(contents("Cargo.toml").decode())["package"]["license"] == (
        "Apache-2.0 AND Unicode-3.0 AND LPPL-1.3c AND W3C-20150513")
    for path in notices:
        if contents(path) != Path(path).read_bytes():
            sys.exit(f"Packaged notice differs from source: {path}")
    sums = dict((path, digest) for digest, path in re.findall(
        r"^\s*([0-9a-f]{64})\s+(src/render/fonts/\S+\.otf)$",
        contents("NOTICE-FONTS.txt").decode(), re.MULTILINE))
    source_fonts = {p.as_posix() for p in Path("src/render/fonts").glob("*.otf")}
    archive_fonts = {path for path in archived if path.endswith(".otf")}
    if len(source_fonts) != 13 or set(sums) != source_fonts or archive_fonts != source_fonts:
        sys.exit("Source fonts, archived fonts and NOTICE-FONTS.txt disagree")
    for path, expected in sums.items():
        if hashlib.sha256(contents(path)).hexdigest() != expected:
            sys.exit(f"Packaged font hash differs from NOTICE-FONTS.txt: {path}")
    data_notice = contents("NOTICE-MATHEMA-FONT-DATA.txt").decode()
    inputs = re.findall(r"^([0-9a-f]{64})  (\S+\.otf)$", data_notice, re.MULTILINE)
    if sorted(inputs) != sorted((digest, Path(path).name) for path, digest in sums.items()):
        sys.exit("Generated-data notice differs from the source OTF inventory")
    payload = Path("crates/mathema-fonts/tests/inputs/payload.sha256").read_text().strip()
    if not re.search(rf"^Payload SHA-256 +{payload}$", data_notice, re.MULTILINE):
        sys.exit("Generated-data notice differs from the verified payload digest")
    for name in ("MANIFEST-Latin-Modern.txt", "MANIFEST-Latin-Modern-Math.txt"):
        if f"{hashlib.sha256(contents(name)).hexdigest()}  {name}" not in data_notice.splitlines():
            sys.exit(f"Generated-data notice differs from the upstream inventory: {name}")

subprocess.run(["tar", "-xzf", archive, "-C", scratch], check=True)
# Compile the extracted targets in isolation so Cargo tests this archive.
env = {**os.environ, "CARGO_TARGET_DIR": str(scratch / "target")}
generator = next(p for p in meta["packages"] if p["name"] == "mathema-fonts")
generator_prefix = f"{generator['name']}-{generator['version']}"
generator_archive = target / "package" / (generator_prefix + ".crate")
subprocess.run(["tar", "-xzf", generator_archive, "-C", scratch], check=True)
assert tomllib.loads((scratch / generator_prefix / "Cargo.toml").read_text())["package"]["license"] == "Apache-2.0"
generator_licenses = sorted((scratch / generator_prefix).glob("LICENSE*"))
if [p.name for p in generator_licenses] != ["LICENSE"] or generator_licenses[0].read_bytes() != Path("LICENSE").read_bytes():
    sys.exit("The packaged generator should ship the Apache licence alone")
# Resolve the packaged registry dependency against the exact archive Cargo
# staged. This also exercises examples and tests omitted by Cargo's verifier.
renderer = scratch / prefix
macro = scratch / generator_prefix
lock = renderer / "Cargo.lock"
before = tomllib.loads(lock.read_text())["package"]
entry = next(p for p in before if p["name"] == generator["name"])
assert entry["version"] == generator["version"]
assert entry.pop("checksum") == hashlib.sha256(generator_archive.read_bytes()).hexdigest()
assert entry.pop("source").startswith("registry+")
config = scratch / ".cargo"
config.mkdir()
(config / "config.toml").write_text(
    "[patch.crates-io]\nmathema-fonts = { path = " + json.dumps(str(macro)) + " }\n")
subprocess.run(["cargo", "metadata", "--format-version=1"], cwd=renderer, env=env,
               stdout=subprocess.DEVNULL, check=True)
assert tomllib.loads(lock.read_text())["package"] == before, "other packaged dependencies changed"
subprocess.run(["cargo", "check", "--locked", "--all-features", "--examples", "--benches"],
               cwd=renderer, env=env, check=True)
if sys.argv[2:]:
    subprocess.run(["cargo", "+" + package["rust_version"], "check", "--locked", "--all-features",
                    "--lib"], cwd=renderer, env=env, check=True)
    print(f"Verified the packaged renderer and macro with Rust {package['rust_version']}")
print(f"Verified {archive} with its notices, {len(sums)} fonts, examples and benchmarks")
for name in (prefix, generator_prefix):
    subprocess.run(["cargo", "test", "--locked", "--all-features"], cwd=scratch / name,
                   env=env, check=True)
    print(f"Passed extracted-crate tests for {name}")
PY
