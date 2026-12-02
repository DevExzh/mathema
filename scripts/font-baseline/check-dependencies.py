"""Check the renderer's target and host dependency trees for native and wasm32."""
import re
import subprocess

LEGACY = {"ttf-parser", "fontdue"}
FONTS = {"mathema-fonts", "read-fonts"}
FEATURES = ["", "cli", "serde", "wasm", "render", "font-embed", "raster", "wasm,render", "wasm,raster", "all"]


def tree(target, features, edges):
    args = ["cargo", "tree", "-p", "mathema", "--locked", "--no-default-features",
            "-e", edges, "--prefix", "depth", "--no-dedupe"]
    if target:
        args.extend(["--target", target])
    if features == "all":
        args.append("--all-features")
    elif features:
        args.extend(["--features", features])
    graph = subprocess.check_output(args, text=True)
    print(f"$ {' '.join(args)}\n{graph}")
    stack = []
    names = set()
    for line in graph.splitlines():
        depth, name = re.match(r"^(\d+)([^ ]+) ", line).groups()
        stack[int(depth):] = [name]
        names.add(name)
        if name == "read-fonts" and stack[-2:-1] != ["mathema-fonts"]:
            raise ValueError(f"Unexpected font reader edge: {stack}")
        if name == "mathema-fonts" and "(proc-macro)" not in line:
            raise ValueError(f"Expected host macro: {line}")
    return names


for target in [None, "wasm32-unknown-unknown"]:
    for features in FEATURES:
        runtime = tree(target, features, "normal,no-proc-macro")
        assert not runtime & (LEGACY | FONTS), (target, features, runtime & (LEGACY | FONTS))
        host = tree(target, features, "normal,build")
        assert not host & LEGACY, (target, features, host & LEGACY)
        render = features in {"render", "font-embed", "raster", "wasm,render", "wasm,raster", "all"}
        assert (host & FONTS) == (FONTS if render else set()), (target, features, host & FONTS)
