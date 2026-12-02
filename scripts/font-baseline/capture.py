"""Recreate pinned fixtures in a disposable checkout. Run from any directory."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
BASE = "4838687f6bd44c307b215da332a27ebc64dc706b"
FROZEN = ROOT / "tests/fixtures/font-baseline"


def manifest(directory):
    return "".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(directory)}\n"
                   for p in sorted(directory.rglob("*")) if p.is_file())


def capture(output, rev, render_only):
    if output.exists() and any(output.iterdir()):
        raise SystemExit(f"Capture directory must be empty: {output}")
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="font-reference-", dir=output.parent) as tmp:
        tmp = Path(tmp)
        checkout = tmp / "reference"
        checkout.mkdir()
        archive = tmp / "reference.tar"
        subprocess.run(["git", "-C", ROOT, "archive", "-o", archive, rev], check=True)
        with tarfile.open(archive) as source:
            source.extractall(checkout, filter="data")
        render = checkout / "src/render"
        shutil.copyfile(HERE / "formulas.tsv", render / "formulas.tsv")
        with (render / "mod.rs").open("a") as mod:
            for name in (["render"] if render_only else ["render", "legacy"]):
                shutil.copyfile(HERE / f"{name}.rs", render / f"baseline_{name}.rs")
                mod.write(f"\n#[cfg(all(test, feature = \"raster\"))]\nmod baseline_{name};\n")
        env = {**os.environ, "MATHEMA_BASELINE_DIR": str(output),
               "CARGO_TARGET_DIR": os.getenv("CARGO_TARGET_DIR", str(output.parent / "target")),
               "CARGO_BUILD_JOBS": os.getenv("CARGO_BUILD_JOBS", "8")}
        subprocess.run(["cargo", "test", "--locked", "--lib", "--features", "raster",
                        "--config", "profile.test.package.ttf-parser.opt-level=2",
                        "render::baseline_", "--", "--test-threads=1"], cwd=checkout, env=env, check=True)
        if not render_only:
            fonts = checkout / "src/render/fonts"
            (output / "inputs.sha256").write_text(manifest(fonts))
            graph = subprocess.check_output(["cargo", "tree", "--locked", "-e", "normal",
                                            "--features", "raster,serde"], cwd=checkout, env=env, text=True)
            (output / "dependencies.txt").write_text(graph.replace(str(checkout), "."))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--rev", default=BASE)
    parser.add_argument("--render-only", action="store_true", help="exercise a later renderer without its old font APIs")
    parser.add_argument("--print-manifest", action="store_true", help="hash an existing capture for review")
    args = parser.parse_args()
    directory = args.directory.resolve()
    if args.print_manifest:
        print(manifest(directory), end="")
        return
    capture(directory, args.rev, args.render_only)
    if args.rev == BASE and (FROZEN / "SHA256SUMS").exists():
        expected = (FROZEN / "SHA256SUMS").read_text().splitlines()
        if args.render_only:
            expected = [line for line in expected if re.search(r"  (images|svg|traces)/", line)]
        got = manifest(directory).splitlines()
        if expected != got:
            raise SystemExit("Frozen manifest differs: " + str(sorted(set(expected) ^ set(got))[:4]))
        print(f"Verified {len(got)} frozen files")


if __name__ == "__main__":
    main()
