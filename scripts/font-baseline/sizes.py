"""Measure the release artifacts built by build-sizes.sh (requires python3-brotli)."""
import gzip
from pathlib import Path
import sys
import brotli

directory = Path(sys.argv[1])
fonts = [p.read_bytes() for p in (Path(__file__).resolve().parents[2]/"src/render/fonts").glob("*.otf")]
print("artifact\tbytes\tgzip9\tbrotli11\totf_copies")
for p in sorted(directory.rglob("*")):
    if p.is_file() and (p.name.startswith("native-") or p.name in {"mathema.js", "mathema_bg.wasm"}):
        data = p.read_bytes()
        print(p.relative_to(directory), len(data), len(gzip.compress(data, 9, mtime=0)),
              len(brotli.compress(data, quality=11)), sum(data.count(f) for f in fonts), sep="\t")
