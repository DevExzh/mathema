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
BASE = "c589b329237af691e81c8f725911311635c31953"
ORIGINAL = "4838687f6bd44c307b215da332a27ebc64dc706b"
FROZEN = ROOT / "tests/fixtures/font-baseline"


def manifest(directory):
    return "".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(directory)}\n"
                   for p in sorted(directory.rglob("*")) if p.is_file())


def checkout_revision(checkout, rev, generated):
    checkout.mkdir(parents=True)
    with tempfile.TemporaryFile(dir=checkout.parent) as archive:
        subprocess.run(["git", "-C", ROOT, "archive", rev], stdout=archive, check=True)
        archive.seek(0)
        with tarfile.open(fileobj=archive) as source:
            source.extractall(checkout, filter="data")
    if generated:
        # Only the disposable consumer has a generator dependency and sets the
        # cfg. Even --all-features on the source package uses the shipping path.
        manifest = checkout / "Cargo.toml"
        text = manifest.read_text()
        text = text.replace('[dependencies]\n', '[dependencies]\nmathema-fonts = { path = "crates/mathema-fonts", optional = true }\n', 1)
        text = text.replace('"dep:ttf-parser"', '"mathema-fonts"').replace('"dep:fontdue", ', '')
        text = re.sub(r'^(?:ttf-parser|fontdue) = .*\n', '', text, flags=re.MULTILINE)
        manifest.write_text(text)
        (checkout / "build.rs").write_text(
            'fn main() {\n    println!("cargo::rerun-if-changed=build.rs");\n'
            '    if std::env::var_os("CARGO_FEATURE_MATHEMA_FONTS").is_some() {\n'
            '        println!("cargo::rustc-cfg=mathema_font_tables");\n    }\n}\n')
        subprocess.run(["cargo", "metadata", "--format-version=1"],
                       cwd=checkout, stdout=subprocess.DEVNULL, check=True)


def capture(output, rev, render_only, generated):
    if output.exists() and any(output.iterdir()):
        raise SystemExit(f"Capture directory must be empty: {output}")
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="font-reference-", dir=output.parent) as tmp:
        tmp = Path(tmp)
        checkout = tmp / "reference"
        checkout_revision(checkout, rev, generated)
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
                source = "generated.rs" if generated else "legacy.rs"
                shutil.copyfile(HERE / source, render / "font_baseline_records.rs")
                shutil.copyfile(HERE / "font-records.rs", render / "font-records.rs")
                mod.write('\n#[cfg(all(test, feature = "raster"))]\nmod font_baseline_records;\n')
        trace_dir = tmp / "internal-traces"
        trace_dir.mkdir()
        env = {**os.environ, "MATHEMA_BASELINE_DIR": str(output),
               "MATHEMA_INTERNAL_TRACE_DIR": str(trace_dir),
               "CARGO_TARGET_DIR": os.getenv("CARGO_TARGET_DIR", str(output.parent / "target")),
               "CARGO_BUILD_JOBS": os.getenv("CARGO_BUILD_JOBS", "8")}
        subprocess.run(["cargo", "test", "--locked", "--lib", "--test", "font_baseline_public", "--features", "raster",
                        "--config", "profile.test.package.ttf-parser.opt-level=2",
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
                                            "--features", "raster,serde"], cwd=checkout, env=env, text=True)
            (output / "dependencies.txt").write_text(graph.replace(str(checkout), "."))


def corpus_capture(output, rev, generated, corpora):
    output.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="font-corpus-", dir=output.parent) as tmp:
        checkout = Path(tmp) / "source"
        checkout_revision(checkout, rev, generated)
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
    parser.add_argument("--rev", default=BASE)
    parser.add_argument("--render-only", action="store_true", help="exercise a later renderer without its old font APIs")
    parser.add_argument("--corpus", type=Path, action="append", help="snapshot all inputs in this read-only corpus (repeatable)")
    parser.add_argument("--generated", action="store_true", help="use the generated-table comparison renderer")
    parser.add_argument("--checkout-only", action="store_true", help="prepare a standalone checkout for Cargo gates and measurements")
    parser.add_argument("--print-manifest", action="store_true", help="hash an existing capture for review")
    args = parser.parse_args()
    directory = args.directory.resolve()
    if args.print_manifest:
        print(manifest(directory), end="")
        return
    rev = subprocess.check_output(["git", "-C", ROOT, "rev-parse", "--verify",
                                   f"{args.rev}^{{commit}}"], text=True).strip()
    if args.corpus:
        corpus_capture(directory, rev, args.generated, args.corpus)
        return
    if args.checkout_only:
        checkout_revision(directory, rev, args.generated)
        return
    capture(directory, rev, args.render_only, args.generated)
    pinned = {BASE: "SHA256SUMS", ORIGINAL: "4838687.sha256"}.get(rev)
    if pinned:
        expected = (FROZEN / pinned).read_text().splitlines()
        if args.render_only:
            expected = [line for line in expected if re.search(r"  (images|svg|traces)/", line)]
        got = manifest(directory).splitlines()
        if expected != got:
            raise SystemExit("Frozen manifest differs: " + str(sorted(set(expected) ^ set(got))[:4]))
        print(f"Verified {len(got)} frozen files")


if __name__ == "__main__":
    main()
