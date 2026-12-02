"""Exercise the color and coverage invariants on a transparent PNG canvas."""
from collections import defaultdict
from pathlib import Path
import unittest

import numpy as np
from compare import compare_formula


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


if __name__ == "__main__":
    unittest.main()
