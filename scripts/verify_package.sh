#!/usr/bin/env bash
set -euo pipefail

scratch=$(mktemp -d "${TMPDIR:-/tmp}/mathema-package.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
if ! cargo package --locked -p mathema -p mathema-fonts >"$scratch/package.log" 2>&1; then
    cat "$scratch/package.log" >&2
    exit 1
fi
if grep -E 'warning: ignoring (example|benchmark)' "$scratch/package.log" >&2; then
    exit 1
fi
cargo metadata --locked --no-deps --format-version 1 >"$scratch/metadata.json"
python3 - "$scratch" <<'PY'
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile

scratch = Path(sys.argv[1]).resolve()
meta = json.loads((scratch / "metadata.json").read_text())
manifest = Path("Cargo.toml").resolve()
package = next(p for p in meta["packages"] if Path(p["manifest_path"]) == manifest)
prefix = f"{package['name']}-{package['version']}"
target = Path(meta["target_directory"])
archive = target / "package" / (prefix + ".crate")
notices = (
    "LICENSE", "LICENSE-UNICODE", "LICENSE-LATIN-MODERN.txt",
    "LICENSE-LATIN-MODERN-MATH.txt", "LICENSE-LPPL-1.3c.txt",
    "MANIFEST-Latin-Modern.txt", "MANIFEST-Latin-Modern-Math.txt", "NOTICE-FONTS.txt",
    "NOTICE-MATHEMA-FONT-DATA.txt",
)
with tarfile.open(archive) as crate:
    def contents(name):
        member = crate.extractfile(f"{prefix}/{name}")
        if member is None:
            sys.exit(f"Missing file in {archive}: {name}")
        return member.read()

    for path in notices:
        if contents(path) != Path(path).read_bytes():
            sys.exit(f"Packaged notice differs from source: {path}")
    sums = dict((path, digest) for digest, path in re.findall(
        r"^\s*([0-9a-f]{64})\s+(src/render/fonts/\S+\.otf)$",
        contents("NOTICE-FONTS.txt").decode(), re.MULTILINE))
    source_fonts = {p.as_posix() for p in Path("src/render/fonts").glob("*.otf")}
    archive_fonts = {p.removeprefix(prefix + "/") for p in crate.getnames() if p.endswith(".otf")}
    if not source_fonts or set(sums) != source_fonts or archive_fonts != source_fonts:
        sys.exit("Embedded fonts, archived fonts and NOTICE-FONTS.txt disagree")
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
# Tests use env!("CARGO_MANIFEST_DIR") for fixtures. A binary reused from a
# previous temporary extraction would still point at that deleted directory.
env = {**os.environ, "CARGO_TARGET_DIR": str(scratch / "target")}
subprocess.run(["cargo", "check", "--locked", "--all-features", "--examples", "--benches"],
               cwd=scratch / prefix, env=env, check=True)
print(f"Verified {archive} with its notices, {len(sums)} fonts, examples and benchmarks")

generator = next(p for p in meta["packages"] if p["name"] == "mathema-fonts")
generator_prefix = f"{generator['name']}-{generator['version']}"
generator_archive = target / "package" / (generator_prefix + ".crate")
subprocess.run(["tar", "-xzf", generator_archive, "-C", scratch], check=True)
for license_file in ("LICENSE", "LICENSE-UNICODE"):
    if (scratch / generator_prefix / license_file).read_bytes() != Path(license_file).read_bytes():
        sys.exit(f"Packaged generator license differs from the root: {license_file}")
for name in (prefix, generator_prefix):
    subprocess.run(["cargo", "test", "--locked", "--all-features"], cwd=scratch / name,
                   env=env, check=True)
    print(f"Passed extracted-crate tests for {name}")
PY
