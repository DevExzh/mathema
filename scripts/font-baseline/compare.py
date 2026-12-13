"""Compare two capture directories at their original coordinates (Pillow and NumPy)."""
import argparse
from collections import defaultdict
from hashlib import sha256
from itertools import zip_longest
from math import ceil, hypot
from pathlib import Path

import numpy as np
from PIL import Image


def image(path):
    with Image.open(path) as im:
        expected = {".jpg": "JPEG", ".png": "PNG"}[path.suffix]
        if im.format != expected:
            raise ValueError(f"{path.name}: expected {expected}, found {im.format}")
        return np.asarray(im.convert("RGBA"), dtype=np.int32)


def check_case(name, a, b, group, limits, rows):
    if a.shape != b.shape:
        raise ValueError(f"{name}: canvas changed from {a.shape} to {b.shape}")
    diff = np.abs(a - b)
    ink = np.any((a != 0) | (b != 0), axis=-1)
    count = int(ink.sum())
    error = float(diff.sum()) / a.shape[-1]
    mae = 100 * error / (255 * max(count, 1))
    peak = int(diff.max())
    if mae > limits[2] or peak > limits[3]:
        raise ValueError(f"{name}: {mae:.4f}% MAE, peak {peak}")
    rows[group].append((mae, error, count, peak))


def centroid(a):
    y, x = np.indices(a.shape[:2])
    w = a[:, :, 0]
    if not w.sum():
        return None
    return (float((w * x).sum() / w.sum()), float((w * y).sum() / w.sum()))


GLYPH = (2.5, 5.5, 8.0, 96)
FORMULA = (2.0, 4.5, 5.0, 64)


def compare_glyph(path, other, rows):
    def frames(p):
        return np.frombuffer(p.read_bytes(), np.uint8).reshape(15, 224, 192, 1).astype(np.int32)
    for i, (a, b) in enumerate(zip(frames(path), frames(other), strict=True)):
        name = f"{path.name} frame {i}"
        check_case(name, a, b, "glyph", GLYPH, rows)
        ca, cb = centroid(a), centroid(b)
        if (ca is None) != (cb is None) or (ca and hypot(ca[0]-cb[0], ca[1]-cb[1]) > 0.5):
            raise ValueError(f"{name}: centroid moved from {ca} to {cb}")


def opaque_color_edges(reference):
    # Ink coverage can vary on top of an opaque paint such as a colorbox.
    # Locate those boundaries in the reference alone. Interior paint and
    # isolated solid glyphs on a transparent background still compare exactly.
    opaque = reference[:, :, 3] == 255
    edges = np.zeros(opaque.shape, dtype=bool)
    h, w = opaque.shape
    for dy, dx in [(0, 1), (1, -1), (1, 0), (1, 1)]:
        here = np.s_[0:h-dy, max(0, -dx):w-max(0, dx)]
        near = np.s_[dy:h, max(0, dx):w-max(0, -dx)]
        boundary = opaque[here] & opaque[near] & np.any(reference[here] != reference[near], axis=2)
        edges[here] |= boundary
        edges[near] |= boundary
    return edges


def compare_formula(path, a, b, rows):
    group = "extra-" if path.name.split(".")[0] in {"styles", "metadata"} else ""
    if ".white." in path.name:
        if np.any(a[:, :, 3] != 255) or np.any(b[:, :, 3] != 255):
            raise ValueError(f"{path.name}: expected opaque white background")
        check_case(path.name, 255-a[:, :, :3], 255-b[:, :, :3], group+"white", FORMULA, rows)
        return
    old_alpha, new_alpha = a[:, :, 3:], b[:, :, 3:]
    check_case(path.name, old_alpha, new_alpha, group+"transparent", FORMULA, rows)
    # Final opacity also includes background paint. At opaque color boundaries
    # compare the visible channel error under the same bound as other AA edges.
    solid = (old_alpha[:, :, 0] == 255) & (new_alpha[:, :, 0] == 255)
    clear = (old_alpha[:, :, 0] == 0) & (new_alpha[:, :, 0] == 0)
    exact = clear | (solid & ~opaque_color_edges(a))
    if np.any(a[exact] != b[exact]):
        raise ValueError(f"{path.name}: solid or clear pixels changed")
    for bg in (0, 255):
        def composite(img, alpha):
            return (img[:, :, :3]*alpha + bg*(255-alpha) + 127)//255
        if np.abs(composite(a, old_alpha)-composite(b, new_alpha)).max() > FORMULA[3]:
            raise ValueError(f"{path.name}: visible color error over {bg} exceeds {FORMULA[3]}")


def pooled(rows):
    return 100 * sum(r[1] for r in rows) / (255 * max(1, sum(r[2] for r in rows)))


def check_layout_capture(path, source, manifest):
    """Check bytes at the geometry of the corresponding renderer revision."""
    fixtures = Path(__file__).resolve().parents[2] / "tests/fixtures/font-baseline"
    record = f"{sha256(source.read_bytes()).hexdigest()}  {path.as_posix()}"
    if record not in (fixtures / manifest).read_text().splitlines():
        raise ValueError(f"{source} differs from {manifest}")


def compare(ref, candidate, aa, render_only, report=None):
    groups = defaultdict(list)
    changes = ["path\tframes\tpooled_mae_pct\tworst_frame_pct\tpeak_255\treason"]
    reasons = {
        ".alpha": "4x supersampled glyph coverage",
        ".png": "4x character masks in the composited formula",
        ".jpg": "JPEG encoding of the changed white-background formula",
    }

    def files(root):
        return {p.relative_to(root) for p in root.rglob("*") if p.is_file()
                and (not render_only or p.relative_to(root).parts[0] in {"svg","traces","images"})}
    paths = files(ref)
    if not paths or paths != files(candidate):
        raise ValueError(f"File inventory differs: {sorted(paths ^ files(candidate))[:5]}")
    for path in sorted(paths):
        a, b = ref/path, candidate/path
        samples = defaultdict(list)
        if aa and path == Path("dependencies.txt"):
            graph = b.read_text()
            if "mathema-fonts v" not in graph or "read-fonts v" not in graph or "ttf-parser v" in graph or "fontdue v" in graph:
                raise ValueError("Expected the generated renderer dependency graph")
        elif aa and path.name.startswith("integral_triple."):
            # The old single glyph and the three amsmath signs have different
            # canvas sizes. Require both pinned captures byte for byte.
            check_layout_capture(path, a, "c589b329.sha256")
            check_layout_capture(path, b, "SHA256SUMS")
        elif aa and path.suffix == ".alpha":
            compare_glyph(a, b, samples)
        elif path.suffix in {".jpg", ".png"}:
            p, q = image(a), image(b)
            if p.shape != q.shape:
                raise ValueError(f"{path}: dimensions changed")
            if aa and path.suffix == ".png" and not path.name.startswith("fixed."):
                compare_formula(path, p, q, samples)
            elif aa and path.suffix == ".jpg" and not path.name.startswith("fixed."):
                # capture_renderer independently verifies the exact encoding of the
                # corresponding white PNG. Compare the visible JPEG pixels as well.
                check_case(path.name, 255-p[:, :, :3], 255-q[:, :, :3], "jpeg", FORMULA, samples)
            elif not np.array_equal(p, q):
                raise ValueError(f"{path}: first changed pixel/channel {np.argwhere(p != q)[0]}")
            elif path.suffix == ".jpg" and a.read_bytes() != b.read_bytes():
                # A PNG is its pixels: the encoder's settings may change its
                # bytes, which `capture.py --check-goldens` pins exactly.
                raise ValueError(f"{path}: encoded bytes changed")
        elif a.read_bytes() != b.read_bytes():
            if path.suffix in {".txt", ".svg"}:
                for i, (x,y) in enumerate(zip_longest(a.read_text().splitlines(), b.read_text().splitlines()), 1):
                    if x != y:
                        x, y = str(x), str(y)
                        pos = next((n for n, (l,r) in enumerate(zip(x,y)) if l != r), min(len(x),len(y)))
                        window = slice(max(0,pos-32),pos+48)
                        raise ValueError(f"{path}:{i}:{pos+1}: {x[window]!r} != {y[window]!r}")
            raise ValueError(f"{path}: bytes differ")
        for group, rows in samples.items():
            groups[group].extend(rows)
        if report and samples and a.read_bytes() != b.read_bytes():
            rows = [r for group in samples.values() for r in group]
            changes.append(f"{path}\t{len(rows)}\t{pooled(rows):.6f}\t{max(r[0] for r in rows):.6f}"
                           f"\t{max(r[3] for r in rows)}\t{reasons[path.suffix]}")
    for group, rows in sorted(groups.items()):
        limits = GLYPH if group == "glyph" else FORMULA
        mean = pooled(rows)
        ordered = sorted(r[0] for r in rows)
        p95 = ordered[ceil(0.95*len(rows))-1]
        print(f"{group}: {len(rows)} cases, pooled {mean:.4f}%, p95 {p95:.4f}%, max {ordered[-1]:.4f}%, peak {max(r[3] for r in rows)}")
        if mean > limits[0] or p95 > limits[1]:
            raise ValueError(f"{group} exceeds pooled or percentile limit")
    if report:
        report.write_text("\n".join(changes) + "\n")
    print(f"Compared {len(paths)} files")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--aa", action="store_true", help="apply accepted fontdue coverage tolerances")
    parser.add_argument("--render-only", action="store_true")
    parser.add_argument("--report", type=Path, help="write the per-file AA changes and measurements as TSV")
    args = parser.parse_args()
    if args.report and not args.aa:
        parser.error("--report requires --aa")
    compare(args.reference, args.candidate, args.aa, args.render_only, args.report)
