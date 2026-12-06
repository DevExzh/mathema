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
BASE = "0f0e9e834f30cc7f2281bbc295cd9112db2c3d00"
PRE_SWITCH = "46783d6162d3471eaf5b910d1167bb6aae5a2f80"
ORIGINAL = "4838687f6bd44c307b215da332a27ebc64dc706b"
FROZEN = ROOT / "tests/fixtures/font-baseline"


def manifest(directory):
    return "".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(directory)}\n"
                   for p in sorted(directory.rglob("*")) if p.is_file())


def checkout_revision(checkout, rev):
    checkout.mkdir(parents=True)
    with tempfile.TemporaryFile(dir=checkout.parent) as archive:
        subprocess.run(["git", "-C", ROOT, "archive", rev], stdout=archive, check=True)
        archive.seek(0)
        with tarfile.open(fileobj=archive) as source:
            source.extractall(checkout, filter="data")


def capture(output, rev, render_only):
    if output.exists() and any(output.iterdir()):
        raise SystemExit(f"Capture directory must be empty: {output}")
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="font-reference-", dir=output.parent) as tmp:
        tmp = Path(tmp)
        checkout = tmp / "reference"
        checkout_revision(checkout, rev)
        render = checkout / "src/render"
        public = checkout / "tests/font_baseline_public"
        internal = render / "font_baseline_trace"
        for module in [public, internal]:
            module.mkdir()
            for source in ["cases.rs", "formulas.tsv"]:
                shutil.copyfile(HERE / source, module / source)
        shutil.copyfile(HERE / "render.rs", public / "main.rs")

        # Each revision chooses its own internal adapter. The frozen renderer
        # predates these scripts and uses the original v1 adapter.
        adapters = checkout / "scripts/font-baseline/traces"
        if adapters.is_dir():
            version = int((adapters / "VERSION").read_text())
            adapter = adapters / f"v{version}.rs"
        else:
            adapter = HERE / "traces/v1.rs"
        shutil.copyfile(adapter, internal / "mod.rs")
        with (render / "mod.rs").open("a") as mod:
            mod.write('\n#[cfg(all(test, feature = "raster"))]\nmod font_baseline_trace;\n')
            if not render_only:
                # Pre-switch revisions expose the parser-backed capture adapter.
                source = checkout / "scripts/font-baseline/records.rs"
                if not source.exists():
                    source = HERE / "legacy.rs"
                shutil.copyfile(source, render / "font_baseline_records.rs")
                shutil.copyfile(HERE / "font-records.rs", render / "font-records.rs")
                mod.write('\n#[cfg(all(test, feature = "raster"))]\nmod font_baseline_records;\n')
        trace_dir = tmp / "internal-traces"
        trace_dir.mkdir()
        env = {**os.environ, "MATHEMA_BASELINE_DIR": str(output),
               "MATHEMA_INTERNAL_TRACE_DIR": str(trace_dir),
               "CARGO_TARGET_DIR": os.getenv("CARGO_TARGET_DIR", str(output.parent / "target")),
               "CARGO_BUILD_JOBS": os.getenv("CARGO_BUILD_JOBS", "8")}
        profile = [] if (checkout / "scripts/font-baseline/records.rs").exists() else [
            "--config", "profile.test.package.ttf-parser.opt-level=2"]
        subprocess.run(["cargo", "test", "--locked", "--lib", "--test", "font_baseline_public", "--features", "raster",
                        *profile,
                        "font_baseline_", "--", "--test-threads=1"], cwd=checkout, env=env, check=True)
        # The frozen per-formula files start with private layout nodes and end
        # with geometry, diagnostics and errors obtained through the public API.
        traces = output / "traces"
        for public_trace in traces.glob("*.txt"):
            public_trace.write_bytes((trace_dir / public_trace.name).read_bytes() + public_trace.read_bytes())
        for name in ["thresholds.txt", "font-layout.txt"]:
            shutil.copyfile(trace_dir / name, traces / name)
        if not render_only:
            fonts = checkout / "src/render/fonts"
            (output / "inputs.sha256").write_text(manifest(fonts))
            graph = subprocess.check_output(["cargo", "tree", "--locked", "-e", "normal",
                                            "--features", "raster,serde"], cwd=checkout,
                                           env={**env, "CARGO_TERM_COLOR": "never"}, text=True)
            (output / "dependencies.txt").write_text(graph.replace(str(checkout), "."))


def corpus_capture(output, rev, corpora):
    output.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="font-corpus-", dir=output.parent) as tmp:
        checkout = Path(tmp) / "source"
        checkout_revision(checkout, rev)
        render = checkout / "src/render"
        internal = render / "font_baseline_trace"
        internal.mkdir()
        adapters = checkout / "scripts/font-baseline/traces"
        version = int((adapters / "VERSION").read_text())
        shutil.copyfile(adapters / f"v{version}.rs", internal / "mod.rs")
        for name in ["cases.rs", "formulas.tsv", "corpus.rs"]:
            shutil.copyfile(HERE / name, internal / name)
        shutil.copyfile(HERE / "vectors.rs", render / "raster/font_baseline_vectors.rs")
        for path, decl in [(internal / "mod.rs", "mod corpus;"),
                           (render / "mod.rs", "mod font_baseline_trace;"),
                           (render / "raster.rs", "mod font_baseline_vectors;")]:
            with path.open("a") as target:
                target.write(f"\n#[cfg(test)]\n{decl}\n")
        manifest = checkout / "Cargo.toml"
        manifest.write_text(manifest.read_text().replace('[dev-dependencies]', '[dev-dependencies]\nsha2 = "0.10"'))
        subprocess.run(["cargo", "metadata", "--format-version=1"], cwd=checkout,
                       stdout=subprocess.DEVNULL, check=True)
        args = ["cargo", "test", "--locked", "--lib", "--features", "raster",
                "--config", "profile.test.opt-level=2"]
        env = {**os.environ, "MATHEMA_VECTOR_SNAPSHOT": str(output / "vectors.tsv")}
        subprocess.run([*args, "vector_comparison"], cwd=checkout, env=env, check=True)
        for corpus in corpora:
            snapshot = output / (corpus.name + ".tsv")
            subprocess.run([*args, "corpus_comparison"], cwd=checkout, check=True,
                           env={**env, "MATHEMA_FONT_CORPUS": str(corpus.resolve()),
                                "MATHEMA_FONT_SNAPSHOT": str(snapshot)})
            print(f"{corpus.name}: {len(snapshot.read_bytes().splitlines())} input records", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    revision = parser.add_mutually_exclusive_group()
    revision.add_argument("--rev", default=BASE)
    revision.add_argument("--pre-switch", dest="rev", action="store_const", const=PRE_SWITCH,
                          help="reproduce the frozen parser-backed capture")
    parser.add_argument("--check-goldens", action="store_true",
                        help="check this revision against the active output hashes")
    parser.add_argument("--render-only", action="store_true", help="capture only formula images, SVG and layout traces")
    parser.add_argument("--corpus", type=Path, action="append", help="snapshot all inputs in this read-only corpus (repeatable)")
    parser.add_argument("--print-manifest", action="store_true", help="hash an existing capture for review")
    args = parser.parse_args()
    directory = args.directory.resolve()
    if args.print_manifest:
        print(manifest(directory), end="")
        return
    rev = subprocess.check_output(["git", "-C", ROOT, "rev-parse", "--verify",
                                   f"{args.rev}^{{commit}}"], text=True).strip()
    if args.corpus:
        corpus_capture(directory, rev, args.corpus)
        return
    capture(directory, rev, args.render_only)
    pinned = {BASE: "SHA256SUMS", PRE_SWITCH: "c589b329.sha256", ORIGINAL: "4838687.sha256"}.get(rev)
    if args.check_goldens:
        pinned = "SHA256SUMS"
    if pinned:
        expected = (FROZEN / pinned).read_text().splitlines()
        if args.render_only:
            expected = [line for line in expected if re.search(r"  (images|svg|traces)/", line)]
        got = manifest(directory).splitlines()
        if args.check_goldens and rev != BASE:
            # Dependency updates are checked by the runtime graph gate.
            expected = [line for line in expected if not line.endswith("  dependencies.txt")]
            got = [line for line in got if not line.endswith("  dependencies.txt")]
        if expected != got:
            raise SystemExit("Frozen manifest differs: " + str(sorted(set(expected) ^ set(got))[:4]))
        print(f"Verified {len(got)} frozen files")


if __name__ == "__main__":
    main()
