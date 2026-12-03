"""Exercise the color and coverage invariants on a transparent PNG canvas,
and the exact comparison of the fixed images."""
from collections import defaultdict
from pathlib import Path
import tempfile
import unittest

import numpy as np
from PIL import Image
from compare import compare, compare_formula


class OpaquePaintTest(unittest.TestCase):
    def test_opaque_colorbox_edges_and_interiors(self):
        old = np.zeros((6, 8, 4), dtype=np.int32)
        old[1:5, 1:7] = (255, 255, 0, 255)
        old[2:4, 4] = (130, 130, 0, 255)
        new = old.copy()

        def compare():
            compare_formula(Path("colorbox.1.transparent.png"), old, new, defaultdict(list))

        new[2, 4, :2] += 8
        compare()
        new[2, 2, 0] -= 1
        with self.assertRaisesRegex(ValueError, "solid or clear"):
            compare()
        new[2, 2] = old[2, 2]
        new[0, 0, 1] = 1
        with self.assertRaisesRegex(ValueError, "solid or clear"):
            compare()
        new[0, 0] = old[0, 0]
        new[2, 4, 0] += 64
        with self.assertRaisesRegex(ValueError, "visible color error"):
            compare()



class FixedImageTest(unittest.TestCase):
    """A fixed image keeps its exact pixels; a PNG may change its encoding."""

    def setUp(self):
        self.pixels = np.zeros((5, 7, 4), dtype=np.uint8)
        self.pixels[1:4, 2:5] = (10, 20, 30, 255)

    def run_compare(self, reference, candidate):
        with tempfile.TemporaryDirectory() as root:
            ref, cand = Path(root, "ref"), Path(root, "cand")
            for directory, (pixels, level) in ((ref, reference), (cand, candidate)):
                (directory / "images").mkdir(parents=True)
                Image.fromarray(pixels, "RGBA").save(
                    directory / "images/fixed.1.transparent.png", compress_level=level)
            same_bytes = (ref / "images/fixed.1.transparent.png").read_bytes() == (
                cand / "images/fixed.1.transparent.png").read_bytes()
            compare(ref, cand, aa=True, render_only=False)
            return same_bytes

    def test_encoding_only_change_passes(self):
        self.assertFalse(self.run_compare((self.pixels, 0), (self.pixels, 9)))

    def test_one_changed_pixel_fails(self):
        changed = self.pixels.copy()
        changed[2, 3, 0] += 1
        with self.assertRaisesRegex(ValueError, "first changed pixel"):
            self.run_compare((self.pixels, 9), (changed, 9))


if __name__ == "__main__":
    unittest.main()
