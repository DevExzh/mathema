"""Build independent consumers and check payloads, Cargo tracking and literal spans."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import time
import tomllib

ROOT = Path(__file__).resolve().parents[2]
GEN = ROOT / "crates/mathema-fonts"
DIGEST = (GEN / "tests/inputs/payload.sha256").read_text().strip()
SHADOWS = """
#[allow(unused_macros)]
macro_rules! include_bytes { ($($arg:tt)*) => { b"" }; }
#[allow(unused_macros)]
macro_rules! concat { ($($arg:tt)*) => { "wrong path" }; }
#[allow(unused_macros)]
macro_rules! env { ($($arg:tt)*) => { "wrong manifest directory" }; }
"""
PROBE = """
#[unsafe(no_mangle)]
pub extern "C" fn mathema_data_len() -> usize { MATHEMA_FONT_DATA.len() }
#[unsafe(no_mangle)]
pub extern "C" fn mathema_data() -> *const u8 { MATHEMA_FONT_DATA.as_ptr() }
pub fn write_data() {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    out.write_all(MATHEMA_FONT_DATA).unwrap();
}
"""


def setup(scratch, name, reverse):
    copy = scratch / name
    copy.mkdir()
    shutil.copytree(GEN / "src", copy / "generator/src")
    shutil.copyfile(GEN / "Cargo.toml", copy / "generator/Cargo.toml")
    shutil.copyfile(ROOT / "Cargo.lock", copy / "Cargo.lock")
    for package in ["consumer", "unrelated"]:
        (copy / package / "src").mkdir(parents=True)
        manifest = f'[package]\nname = "{package}"\nversion = "0.0.0"\nedition = "2024"\nrust-version = "1.88"\n'
        if package == "consumer":
            manifest += '[lib]\ncrate-type = ["cdylib", "rlib"]\n[dependencies]\nmathema-fonts = {path = "../generator"}\n'
        (copy / package / "Cargo.toml").write_text(manifest)
    (copy / "Cargo.toml").write_text('[workspace]\nmembers = ["generator","consumer","unrelated"]\nresolver = "3"\n')
    src = copy / "consumer/src"
    invocation = (GEN / "tests/inputs/family.rs").read_text().replace("../../src/render/fonts/", "fonts/")
    if reverse:
        lines = invocation.splitlines()
        invocation = "\n".join([lines[0], *reversed(lines[1:-1]), lines[-1]]) + "\n"
    (src / "lib.rs").write_text(SHADOWS + invocation + PROBE)
    (src / "main.rs").write_text("fn main() { consumer::write_data(); }\n")
    (copy / "unrelated/src/lib.rs").write_text("pub const VALUE: u32 = 1;\n")
    shutil.copytree(ROOT / "src/render/fonts", copy / "consumer/fonts")
    return copy


def run(copy, target, label, *args, toolchain="+1.88.0", fail=False, logs=None):
    env = {**os.environ, "CARGO_TARGET_DIR": str(target), "CARGO_TERM_COLOR": "never"}
    start = time.monotonic()
    proc = subprocess.run(["cargo", toolchain, *args], cwd=copy, env=env,
                          capture_output=True, text=True, timeout=600)
    elapsed = time.monotonic() - start
    ((logs or copy) / f"{label}.log").write_text(proc.stdout + proc.stderr)
    print(f"{label}: {elapsed:.3f}s, exit {proc.returncode}", flush=True)
    if (proc.returncode != 0) != fail:
        raise RuntimeError(proc.stderr[-3000:])
    return proc


def no_inputs(artifact, fonts):
    data = artifact.read_bytes()
    for p in fonts.glob("*.otf"):
        if p.read_bytes() in data:
            raise AssertionError(f"{artifact.name} contains {p.name}")


def native(target):
    return subprocess.check_output([target/"debug/consumer"], timeout=30)


def main(scratch):
    scratch.mkdir(parents=True, exist_ok=True)
    core = run(ROOT, scratch/"target-core", "workspace-default-members", "build", "--locked",
               "--no-default-features", "--message-format=json", logs=scratch)
    artifacts = {msg["target"]["name"] for line in core.stdout.splitlines()
                 if (msg := json.loads(line))["reason"] == "compiler-artifact"}
    assert "mathema" in artifacts and not {"read_fonts", "mathema_fonts"} & artifacts
    first = setup(scratch, "first", False)
    second = setup(scratch, "second", True)
    target = scratch / "target-first"
    opts = ["build", "--locked", "--timings", "-v", "-p", "consumer", "-p", "unrelated"]
    # Prune the copied repository lock to this standalone fixture, retaining the selected versions.
    for copy in (first, second):
        run(copy, target, "resolve", "metadata", "--format-version", "1")
    run(first, target, "cold", *opts)
    base = native(target)
    assert hashlib.sha256(base).hexdigest() == DIGEST
    fonts = first / "consumer/fonts"
    no_inputs(target/"debug/consumer", fonts)
    inputs = sorted(fonts.glob("*.otf"))
    assert len(inputs) == 13
    deps = (target/"debug/libconsumer.d").read_text()
    for path in inputs:
        assert str(path).replace(" ", "\\ ") in deps, f"missing dependency: {path}"
    run(first, target, "release-rlib", "build", "--release", "--lib", "--locked", "-p", "consumer")
    for profile in ["debug", "release"]:
        rlib = target/profile/"libconsumer.rlib"
        no_inputs(rlib, fonts)
        print(f"{profile} rlib: {rlib.stat().st_size} bytes, 0 embedded OTFs")
    fresh = run(first, target, "fresh", *opts)
    assert "Fresh consumer " in fresh.stderr
    other = first/"unrelated/src/lib.rs"
    other.write_text(other.read_text().replace("= 1", "= 2"))
    unrelated = run(first, target, "unrelated-edit", *opts)
    assert "Fresh consumer " in unrelated.stderr and "Compiling unrelated " in unrelated.stderr
    roman = fonts/"lmroman10-regular.otf"
    original = roman.read_bytes()
    # Edit a real advance in the scratch source. The expected change is exactly that row.
    tables = {tag: start for tag, _, start, _ in struct.iter_unpack(">4sIII", original[12:12+16*int.from_bytes(original[4:6],"big")])}
    changed = bytearray(original)
    struct.pack_into(">H", changed, tables[b"hmtx"], struct.unpack_from(">H", changed, tables[b"hmtx"])[0]+1)
    roman.write_bytes(changed)
    edit = run(first, target, "font-only-edit", *opts)
    assert "Compiling consumer " in edit.stderr
    expected = bytearray(base)
    faces, rows = struct.unpack_from("<II", base, 8)
    start = rows + struct.unpack_from("<I", base, faces+24+4)[0]
    struct.pack_into("<H", expected, start, struct.unpack_from("<H", base, start)[0]+1)
    assert native(target) == expected
    roman.write_bytes(original)
    run(first, target, "restored", *opts)
    assert native(target) == base
    run(second, scratch/"target-second", "independent-clean", *opts)
    assert native(scratch/"target-second") == base
    graph = run(first, target, "wasm-tree", "tree", "--locked", "-p", "consumer", "--target",
                "wasm32-unknown-unknown", "-e", "normal,build")
    manifest = tomllib.loads((GEN / "Cargo.toml").read_text())
    version = manifest["package"]["version"]
    read_fonts = manifest["dependencies"]["read-fonts"].lstrip("=")
    assert f"mathema-fonts v{version} (proc-macro)" in graph.stdout and f"read-fonts v{read_fonts}" in graph.stdout
    target_graph = run(first, target, "wasm-target-tree", "tree", "--locked", "-p", "consumer",
                       "--target", "wasm32-unknown-unknown", "-e", "normal,build,no-proc-macro")
    assert "read-fonts" not in target_graph.stdout
    run(first, target, "wasm", "build", "--lib", "--locked", "-p", "consumer", "--target",
        "wasm32-unknown-unknown", toolchain="+stable")
    wasm = target/"wasm32-unknown-unknown/debug/consumer.wasm"
    no_inputs(wasm, fonts)
    js = """
const fs = require('node:fs');
const {instance:{exports:e}} = await WebAssembly.instantiate(fs.readFileSync(process.argv[1]));
const size=e.mathema_data_len();
process.stdout.write(Buffer.from(e.memory.buffer,e.mathema_data(),size));
"""
    # An async function keeps the probe usable on CommonJS Node versions.
    wasm_data = subprocess.check_output(["node", "-e", "(async()=>{"+js+"})().catch(e=>{console.error(e);process.exit(1)})", wasm], timeout=60)
    assert wasm_data == base

    lib = first/"consumer/src/lib.rs"
    invocation = lib.read_text()
    def error_at_path(label, literal, needle):
        proc = run(first, target, label, "check", "-p", "consumer", "--locked",
                   "--message-format=json", fail=True)
        errors = [json.loads(l)["message"] for l in proc.stdout.splitlines() if json.loads(l)["reason"]=="compiler-message"]
        for err in errors:
            if needle in err["message"] and literal in err["message"]:
                for span in err["spans"]:
                    if span["is_primary"] and span["file_name"].endswith("src/lib.rs"):
                        text = span["text"][0]
                        if text["text"][text["highlight_start"]-1:text["highlight_end"]-1] == f'"{literal}"':
                            return
        raise AssertionError(f"{label}: expected {needle} at {literal}: {errors}")
    path = "fonts/lmroman10-regular.otf"
    roman.unlink()
    error_at_path("missing-file", path, "RomanRegular (text)")
    roman.write_bytes(b"not a font")
    error_at_path("malformed-file", path, "OTTO")
    roman.write_bytes(original)
    lib.write_text(invocation.replace("RomanRegular => text(", "RomanRegular => math("))
    error_at_path("wrong-role", path, "wrong face role")
    lib.write_text(invocation)
    print(f"13 tracked inputs, 0 embedded originals in native/WASM; {len(base)} payload bytes; sha256 {DIGEST}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scratch", type=Path, help="empty directory for the two checkouts and build outputs")
    main(parser.parse_args().scratch.resolve())
