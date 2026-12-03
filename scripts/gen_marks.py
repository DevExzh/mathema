#!/usr/bin/env python3
"""Generate the table of src/unicode/marks.rs.

usage: gen_marks.py

Prints the rows of `MARKS`: the ranges of the characters whose General
Category is Mn (nonspacing mark) or Me (enclosing mark) in this Python's
`unicodedata` (the table in the tree: Unicode 16).
"""
import sys
import unicodedata

ranges = []
for code in range(0x80, 0x110000):
    if unicodedata.category(chr(code)) not in ("Mn", "Me"):
        continue
    if ranges and ranges[-1][1] == code - 1:
        ranges[-1][1] = code
    else:
        ranges.append([code, code])

line = "   "
for first, last in ranges:
    item = f" (0x{first:X}, 0x{last:X}),"
    if len(line) + len(item) > 100:
        print(line)
        line = "   "
    line += item
print(line)
print(f"// {len(ranges)} ranges, Unicode {unicodedata.unidata_version}", file=sys.stderr)
