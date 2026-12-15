#!/usr/bin/env python3
"""Build the synthetic MTEF fixtures (`synthetic-*.bin`).

Each fixture replaces an equation from a govdocs1 document that the fixture
review classed as doubtful (see `tests/fixtures/PROVENANCE.md`). It is built here record by record from the
MTEF descriptions, with equation content written for this project, so that it
exercises the same reader path as the file it replaces. Nothing is copied
from a document. The MTEF 5 preamble is the one mathema's own writer emits
(`V5_DEFINITIONS` and the default EQN_PREFS in `src/writer/mtef/mod.rs`); the
`Equation Native` header is the one it writes too. The two OLE compound
files are laid out as MS-CFB describes, with the CompObj and Ole streams of
MS-OLEDS.

Run from the repository root, with the Python standard library only:

    python3 tests/fixtures/mtef/synthetic.py

It rewrites `tests/fixtures/mtef/synthetic-*.bin` and
`tests/fixtures/mtef-ole/synthetic-*.bin`; the output is deterministic. Copy
the two OLE files to `fuzz/seeds/mtef-ole/` as well.
"""

import os
import struct
import sys

# ── Records (MTEFv3.md, MTEFv5.md; MTEF 2 and 4 as docs/mtef-legacy.md) ─────

END, LINE, CHAR, TMPL, PILE, MATRIX, EMBELL, RULER = range(8)
FONT, SIZE, FULL, SUB, SUB2, SYM, SUBSYM = range(8, 15)
COLOR, COLOR_DEF, FONT_DEF, EQN_PREFS, ENCODING_DEF = range(15, 20)

# Typeface styles.
FN_TEXT, FN_FUNCTION, FN_VARIABLE, FN_LCGREEK, FN_UCGREEK, FN_SYMBOL = range(1, 7)
FN_VECTOR, FN_NUMBER = 7, 8
FN_MTEXTRA, FN_EXPAND, FN_SPACE = 11, 22, 24


class Legacy:
    """MTEF 2, 3 and 4: the options in the tag's high nibble, one-byte
    typefaces (+128); 16-bit characters in MTEF 3, 8-bit in MTEF 2 and 4."""

    def __init__(self, version):
        self.version = version

    def tag(self, rtype, options=0):
        return bytes([rtype | options << 4])

    def char(self, typeface, code, auto=False, embell=b""):
        options = (0x1 if auto else 0) | (0x2 if embell else 0)
        body = bytes([typeface + 128])
        body += bytes([code]) if self.version in (2, 4) else struct.pack("<H", code)
        return self.tag(CHAR, options) + body + (embell + self.end() if embell else b"")

    def embell(self, kind):
        # Equation Editor 3 writes a zero byte after the type; MTEF 2 and 4 do not.
        return self.tag(EMBELL) + bytes([kind]) + (b"\0" if self.version == 3 else b"")

    def font(self, typeface, style, name):
        # Defines the explicit typeface -n; the record holds n.
        return self.tag(FONT) + bytes([-typeface, style]) + name + b"\0"

    def line(self, *objects):
        return self.tag(LINE) + b"".join(objects) + self.end()

    def null_line(self):
        return self.tag(LINE, 0x1)

    def tmpl(self, selector, variation, *objects, options=0):
        return self.tag(TMPL) + bytes([selector, variation, options]) + b"".join(objects) + self.end()

    def size(self, level):
        return self.tag(level)

    def end(self):
        return b"\0"

    def header(self, platform, product, version, subversion):
        return bytes([self.version, platform, product, version, subversion])


class V5:
    """MTEF 5: a separate options byte, signed typefaces, MTCode values."""

    version = 5

    def tag(self, rtype, options=None):
        return bytes([rtype]) if options is None else bytes([rtype, options])

    def char(self, typeface, mtcode, position=None):
        options = 0x4 if position is not None else 0
        body = bytes([typeface + 128]) + struct.pack("<H", mtcode)
        if position is not None:
            body += bytes([position])
        return self.tag(CHAR, options) + body

    def line(self, *objects, ruler=None):
        if ruler is None:
            return self.tag(LINE, 0) + b"".join(objects) + self.end()
        # mtefOPT_LP_RULER: the tab stops follow the options directly, without
        # the RULER tag, as MathType 4 to 6 write them.
        stops = bytes([len(ruler)]) + b"".join(bytes([kind]) + struct.pack("<H", at) for kind, at in ruler)
        return self.tag(LINE, 0x2) + stops + b"".join(objects) + self.end()

    def null_line(self):
        return self.tag(LINE, 0x1)

    def tmpl(self, selector, variation, *objects, options=0):
        return self.tag(TMPL, 0) + bytes([selector, variation, options]) + b"".join(objects) + self.end()

    def size(self, level):
        return bytes([level])

    def size_record(self, level, delta):
        """SIZE: a typesize and a delta, in one byte (+128) when it fits,
        else after the marker 100 in 16 bits."""
        if -128 <= delta < 127:
            return bytes([SIZE, level, delta + 128])
        return bytes([SIZE, 100, level]) + struct.pack("<h", delta)

    def color_def(self, red, green, blue):
        return self.tag(COLOR_DEF, 0) + struct.pack("<HHH", red, green, blue)

    def color(self, index):
        return bytes([COLOR, index])

    def encoding_def(self, name):
        return bytes([ENCODING_DEF]) + name + b"\0"

    def font_def(self, encoding, name):
        return bytes([FONT_DEF, encoding]) + name + b"\0"

    def font_style_def(self, font, style):
        return bytes([FONT, font, style])

    def end(self):
        return b"\0"

    def header(self, platform, product, version, subversion, key=b"DSMT5", inline=0):
        return bytes([5, platform, product, version, subversion]) + key + b"\0" + bytes([inline])


def dimensions(values):
    """A dimension array: per value a unit nibble, digit nibbles and 0xF."""
    nibbles = []
    for unit, digits in values:
        nibbles.append(unit)
        nibbles.extend("0123456789.-".index(c) for c in digits)
        nibbles.append(0xF)
    if len(nibbles) % 2:
        nibbles.append(0)
    return bytes([len(values)]) + bytes(nibbles[i] << 4 | nibbles[i + 1] for i in range(0, len(nibbles), 2))


# The preamble mathema's MTEF 5 writer emits: the WinAllBasicCodePages
# encoding, four fonts and the EQN_PREFS record with MathType's factory sizes,
# spacing and style table.
DEFAULT_SIZES = [(2, "12"), (4, "58"), (4, "42"), (4, "150"), (4, "100"), (4, "75"), (4, "150"), (2, "1")]
DEFAULT_SPACING = [(4, v) for v in (
    "150", "150", "100", "45", "25", "8", "25", "100", "100", "35", "100", "8", "5", "2.5", "8",
    "8", "100", "100", "0", "8", "17", "8", "100", "12.5", "45", "5", "5", "5", "5", "10")]
# (font, style bits: 1 bold, 2 italic) for the styles Text, Function,
# Variable, LC Greek, UC Greek, Symbol, Vector, Number, User 1, User 2,
# MT Extra and Text FE.
DEFAULT_STYLES = [(1, 0), (1, 0), (1, 2), (2, 2), (2, 0), (2, 0), (1, 1), (1, 0), (3, 0), (1, 0), (4, 0), (0, None)]


def v5_preamble(styles=DEFAULT_STYLES):
    w = V5()
    out = w.encoding_def(b"WinAllBasicCodePages")
    out += w.font_def(5, b"Times New Roman") + w.font_def(3, b"Symbol")
    out += w.font_def(5, b"Courier New") + w.font_def(4, b"MT Extra")
    table = bytes([len(styles)]) + b"".join(
        bytes([font]) + (bytes([bits]) if font else b"") for font, bits in styles
    )
    out += w.tag(EQN_PREFS, 0) + dimensions(DEFAULT_SIZES) + dimensions(DEFAULT_SPACING) + table
    return out


def equation_native(mtef, version, slack=b""):
    """An `Equation Native` stream: the 28-byte EQNOLEFILEHDR as mathema's
    writer writes it, the MTEF data and any slack the header counts."""
    clipboard_format = 0xC295 if version == 5 else 0xC16D
    size = len(mtef) + len(slack)
    return struct.pack("<HIHI16x", 28, 0x0002_0000, clipboard_format, size) + mtef + slack


# ── The fixtures ────────────────────────────────────────────────────────────


def v3_buffer_slack():
    # y = u_k / (4 w_j), with heap fill the header counts after the final END.
    w = Legacy(3)
    sub = lambda *objects: w.tmpl(15, 1, w.size(SUB), w.line(*objects), w.null_line())
    mtef = w.header(1, 1, 3, 0) + w.size(FULL) + w.line(
        w.char(3, ord("y"), auto=True),
        w.char(6, ord("=")),
        w.tmpl(14, 0,
               w.line(w.char(3, ord("u"), auto=True), sub(w.char(3, ord("k"), auto=True))),
               w.size(FULL),
               w.line(w.char(8, ord("4")), w.char(3, ord("w"), auto=True), sub(w.char(3, ord("j"), auto=True)))),
    ) + w.end()
    fill = 4 - len(mtef) % 4
    return equation_native(mtef, 3, slack=b"\xef" * fill)


def v3_script_before_slash():
    # y_A = Δt_k / Θ = 12.5: the script template before `/` is that of `t`.
    w = Legacy(3)
    sub = lambda selector, ch: w.tmpl(selector, 1, w.size(SUB), w.line(w.char(3, ord(ch), auto=True)), w.null_line())
    mtef = w.header(1, 1, 3, 1) + w.size(FULL) + w.line(
        w.char(3, ord("y"), auto=True), sub(15, "A"), w.size(FULL),
        w.char(6, ord("=")),
        w.char(5, 0x394),
        w.char(3, ord("t"), auto=True), sub(44, "k"), w.size(FULL),
        w.char(2, ord("/")),
        w.char(5, 0x398),
        w.char(6, ord("=")),
        w.char(8, ord("1")), w.char(8, ord("2")), w.char(2, ord(".")), w.char(8, ord("5")),
    ) + w.end()
    return equation_native(mtef, 3)


def v3_font_styles():
    # W = ∫ |K Ψ|^2 dx, K in an italic explicit font and Ψ in a bold one.
    w = Legacy(3)
    bars = w.tmpl(4, 0,
                  w.line(w.font(-2, 2, b"@Arial Unicode MS"), w.char(-2, ord("K")),
                         w.font(-3, 1, b"Times New Roman Greek"), w.char(-3, 0x3A8)),
                  w.char(22, 0xEC07), w.char(22, 0xEC08))
    square = w.tmpl(15, 0, w.size(SUB), w.null_line(), w.line(w.char(8, ord("2"))))
    mtef = w.header(1, 1, 3, 10) + w.size(FULL) + w.line(
        w.char(3, ord("W"), auto=True),
        w.char(6, ord("=")),
        w.tmpl(21, 0,
               w.line(bars, square, w.size(FULL), w.char(3, ord("d"), auto=True), w.char(3, ord("x"), auto=True)),
               w.null_line(), w.null_line(),
               w.size(SYM), w.char(6, 0x222B)),
    ) + w.end()
    return equation_native(mtef, 3)


def v3_size_typesize():
    # R, then 12 at the Subscript size beside it; = a (b 1 + c 2)/(d 3) with
    # the digits after b, c and d at the Subscript size too.
    w = Legacy(3)
    mtef = w.header(1, 1, 3, 1) + w.size(FULL) + w.line(
        w.char(3, ord("R"), auto=True),
        w.size(SUB), w.char(8, ord("1")), w.char(8, ord("2")),
        w.size(FULL), w.char(6, ord("=")),
        w.char(3, ord("a"), auto=True),
        w.tmpl(14, 0,
               w.line(w.char(3, ord("b"), auto=True), w.size(SUB), w.char(8, ord("1")),
                      w.size(FULL), w.char(6, ord("+")),
                      w.char(3, ord("c"), auto=True), w.size(SUB), w.char(8, ord("2"))),
               w.size(FULL),
               w.line(w.char(3, ord("d"), auto=True), w.size(SUB), w.char(8, ord("3")))),
    ) + w.end()
    return equation_native(mtef, 3)


def v5_line_ruler():
    # S = α/(βm) on a LINE with one tab stop (MathType 5.2).
    w = V5()
    mtef = w.header(1, 0, 5, 2) + v5_preamble() + w.size(FULL) + w.line(
        w.char(3, ord("S")),
        w.char(6, ord("="), 0x3D),
        w.tmpl(11, 0,
               w.line(w.char(4, 0x3B1, 0x61)),
               w.line(w.char(4, 0x3B2, 0x62), w.char(3, ord("m")))),
        ruler=[(0, 0x0480)],
    ) + w.end()
    return equation_native(mtef, 5)


def v5_bare_space_codes():
    # ∫ f\,(x)\;G dx = 1: Spacing-style characters as the bare codes 2 (thin)
    # and 4 (thick), as MathType 5.0 writes them, and a letter in a bold
    # explicit font defined inside the equation.
    w = V5()
    body = w.line(
        w.char(3, ord("f")), w.char(FN_SPACE, 0x2), w.char(2, ord("(")), w.char(3, ord("x")),
        w.char(2, ord(")")), w.char(FN_SPACE, 0x4),
        w.encoding_def(b"WinANSI"), w.font_def(6, b"Arial"), w.font_style_def(5, 1),
        w.char(-1, ord("G"), ord("G")),
        w.char(3, ord("d")), w.char(3, ord("x")),
    )
    mtef = w.header(1, 0, 5, 0) + v5_preamble() + w.size(FULL) + w.line(
        w.tmpl(15, 1, body, w.size(SUB), w.null_line(), w.null_line(), w.size(SYM), w.char(6, 0x222B, 0xF2)),
        w.size(FULL),
        w.char(6, ord("="), 0x3D),
        w.char(8, ord("1")),
    ) + w.end()
    return equation_native(mtef, 5)


def v5_fraktur():
    # 𝔏(y, s) = 1: the Euclid Fraktur L as MTCode U+F00B with font position
    # L, and the opening parenthesis in the same font, which stays `(`.
    w = V5()
    mtef = w.header(1, 0, 5, 2) + v5_preamble() + w.size(FULL) + w.line(
        w.encoding_def(b"EuclidFraktur"), w.font_def(6, b"Euclid Fraktur"), w.font_style_def(5, 0),
        w.char(-1, 0xF00B, ord("L")),
        w.char(-1, ord("("), ord("(")), w.char(3, ord("y")), w.char(2, ord(",")), w.char(3, ord("s")), w.char(2, ord(")")),
        w.char(6, ord("="), 0x3D),
        w.char(8, ord("1")),
    ) + w.end()
    return equation_native(mtef, 5)


def v5_script():
    # u = 𝒟(v), v ∼ w: the Euclid Math One D as MTCode U+F103 with font
    # position D, an em space (Spacing style U+EF05) and an MT Extra ∼.
    w = V5()
    mtef = w.header(1, 0, 5, 2) + v5_preamble() + w.size(FULL) + w.line(
        w.char(3, ord("u")),
        w.char(6, ord("="), 0x3D),
        w.encoding_def(b"EuclidMath1"), w.font_def(6, b"Euclid Math One"), w.font_style_def(5, 2),
        w.char(-1, 0xF103, ord("D")),
        w.char(2, ord("(")), w.char(3, ord("v")), w.char(2, ord(")")),
        w.char(2, ord(",")), w.char(FN_SPACE, 0xEF05),
        w.char(3, ord("v")), w.char(FN_MTEXTRA, 0x223C, 0x3A), w.char(3, ord("w")),
    ) + w.end()
    return equation_native(mtef, 5)


def v5_symbol_arrow_extension():
    # p_i = E(Y_i ⏐ Z_i) = e^{−β_0+Z}: the vertical arrow extension of the
    # Symbol font, which MathType writes as Adobe's private-use U+F8E6 at
    # position 0xBD; subscripts set by typesize records, one at Sub-Subscript
    # size inside a superscript.
    w = V5()
    mtef = w.header(1, 0, 5, 2) + v5_preamble() + w.size(FULL) + w.line(
        w.char(3, ord("p")), w.size(SUB), w.char(3, ord("i")), w.size(FULL),
        w.char(6, ord("="), 0x3D),
        w.char(3, ord("E")), w.char(2, ord("(")),
        w.char(3, ord("Y")), w.size(SUB), w.char(3, ord("i")), w.size(FULL),
        w.char(6, 0xF8E6, 0xBD),
        w.char(3, ord("Z")), w.size(SUB), w.char(3, ord("i")), w.size(FULL),
        w.char(2, ord(")")),
        w.char(6, ord("="), 0x3D),
        w.char(3, ord("e")),
        w.tmpl(28, 0, w.size(SUB), w.null_line(),
               w.line(w.char(6, 0x2212, 0x2D), w.char(4, 0x3B2, 0x62), w.size(SUB2), w.char(8, ord("0")),
                      w.size(SUB), w.char(6, ord("+"), 0x2B), w.char(3, ord("Z")))),
        w.size(FULL),
    ) + w.end()
    return equation_native(mtef, 5)


def v5_defined_styles():
    # a_x = 3μ^2 (Ω − sin b)/ħ in green, with the EQN_PREFS style table set
    # to bold for text, functions, numbers, symbols, upper-case Greek and MT
    # Extra and to bold italic for variables and lower-case Greek (MathType
    # 4.0), SIZE records with a 16-bit and an 8-bit delta in the script slots,
    # thin spaces (Spacing style U+EF02) around `=`, a parenthesis fence and
    # an MT Extra ħ.
    w = V5()
    styles = [(1, 1), (1, 1), (1, 3), (2, 3), (2, 1), (2, 1), (1, 1), (1, 1), (3, 0), (1, 0), (4, 1), (0, None)]
    mtef = w.header(1, 0, 4, 0, key=b"DSMT4") + v5_preamble(styles) + w.size(FULL) + w.line(
        w.color_def(0, 501, 0), w.color(1),
        w.char(3, ord("a")),
        w.size(SUB),
        w.tmpl(27, 0, w.size_record(1, 128), w.line(w.char(3, ord("x"))), w.size_record(1, 64), w.null_line()),
        w.size(FULL),
        w.char(FN_SPACE, 0xEF02), w.char(1, ord("=")), w.char(FN_SPACE, 0xEF02),
        w.char(8, ord("3")),
        w.char(4, 0x3BC, 0x6D),
        w.tmpl(28, 0, w.size_record(1, -32), w.null_line(), w.line(w.char(8, ord("2")))),
        w.size(FULL),
        w.tmpl(1, 3,
               w.line(w.char(5, 0x3A9, 0x57), w.char(6, 0x2212, 0x2D),
                      w.char(2, ord("s")), w.char(2, ord("i")), w.char(2, ord("n")),
                      w.char(FN_SPACE, 0xEF02), w.char(3, ord("b"))),
               w.char(FN_EXPAND, ord("(")), w.char(FN_EXPAND, ord(")"))),
        w.char(2, ord("/")),
        w.char(FN_MTEXTRA, 0x210F, 0x68),
    ) + w.end()
    return equation_native(mtef, 5)


def v2_font_styles():
    # G_k = 'Two step' run: G and k in bold Times, "Two step" in italic Arial
    # (FONT style bytes 1 and 2), the rest in the Text style (Equation Editor
    # 1.x for the Macintosh).
    w = Legacy(2)
    text = lambda s, typeface=FN_TEXT: b"".join(w.char(typeface, ord(c)) for c in s)
    mtef = w.header(0, 1, 11, 0) + w.size(FULL) + w.line(
        w.font(-7, 1, b"Times"),
        w.char(-7, ord("G")),
        w.tmpl(15, 1, w.size(SUB), w.line(w.char(-7, ord("k"))), w.null_line()),
        w.size(FULL),
        w.char(6, ord("=")),
        text(" '"),
        w.font(-9, 2, b"Arial"),
        text("Two step", -9),
        text("' run"),
    ) + w.end()
    return equation_native(mtef, 2)


def v2_mac_prime_integral():
    # u ∝ ∫_0^t dt′/g(t′); v = 1/2, with primes written as 0xA9 and two
    # fnSPACE quad spaces (code 5).
    w = Legacy(2)
    integrand = w.tmpl(14, 0,
                       w.line(w.char(3, ord("d"), auto=True), w.char(3, ord("t"), auto=True), w.char(2, 0xA9)),
                       w.line(w.char(3, ord("g"), auto=True), w.char(2, ord("(")), w.char(3, ord("t"), auto=True),
                              w.char(2, 0xA9), w.char(2, ord(")"))))
    mtef = w.header(0, 1, 11, 0) + w.size(FULL) + w.line(
        w.char(3, ord("u"), auto=True),
        w.char(6, 0xB5),
        w.tmpl(24, 0,
               w.line(integrand),
               w.size(SUB), w.line(w.char(8, ord("0"))), w.line(w.char(3, ord("t"), auto=True)),
               w.size(SYM), w.char(6, 0xF2)),
        w.size(FULL),
        w.char(2, ord(";")),
        w.char(FN_SPACE, 5), w.char(FN_SPACE, 5),
        w.char(3, ord("v"), auto=True),
        w.char(6, ord("=")),
        w.tmpl(14, 0, w.line(w.char(8, ord("1"))), w.line(w.char(8, ord("2")))),
    ) + w.end()
    return equation_native(mtef, 2)


def v2_mac_roman_underbraces():
    # τ_1 under a brace labelled "café time" < τ_2 under one labelled "Fast
    # run", the é as Mac OS Roman 0x8E and "Fa" in italic Helvetica
    # (Equation Editor 1.x for the Macintosh).
    w = Legacy(2)

    def word(s, typeface=FN_VARIABLE):
        return b"".join(w.char(2, 0x20) if c == 0x20 else w.char(typeface, c, auto=typeface == FN_VARIABLE)
                        for c in s)

    def braced(script, label):
        tau = w.line(w.char(FN_LCGREEK, ord("t")),
                     w.tmpl(15, 1, w.size(SUB), w.line(w.char(8, ord(script))), w.null_line()))
        return w.tmpl(28, 0, tau, w.line(*label), w.size(FULL), w.char(FN_EXPAND, ord("B")))

    mtef = w.header(0, 1, 10, 0) + w.size(FULL) + w.line(
        braced("1", [word(b"caf\x8e time")]),
        w.char(2, 0x20), w.char(6, ord("<")), w.char(2, 0x20),
        braced("2", [w.font(-10, 2, b"Helvetica"), word(b"Fa", -10), word(b"st run")]),
    ) + w.end()
    return equation_native(mtef, 2)


def v4_hbar_root():
    # E = (ħ/2) √(aΩ) x_0 (MathType 3.7 for the Macintosh): MT Extra ħ at
    # position 0x68, Ω as Symbol 'W'.
    w = Legacy(4)
    mtef = w.header(0, 0, 3, 7) + w.size(FULL) + w.line(
        w.char(3, ord("E"), auto=True),
        w.char(6, ord("=")),
        w.tmpl(14, 0, w.line(w.char(FN_MTEXTRA, 0x68)), w.line(w.char(8, ord("2")))),
        w.tmpl(13, 0,
               w.line(w.tmpl(1, 0, w.line(w.char(3, ord("a"), auto=True), w.char(5, ord("W"))),
                             w.char(22, ord("(")), w.char(22, ord(")")))),
               w.size(SUB), w.null_line()),
        w.size(FULL),
        w.char(3, ord("x"), auto=True),
        w.tmpl(15, 1, w.size(SUB), w.line(w.char(8, ord("0"))), w.null_line()),
    ) + w.end()
    return equation_native(mtef, 4)


def v4_embellishments():
    # ẋ + α̈ = ⟨ū v⟩ (MathType 3.7 for the Macintosh): dot (2), double dot (3)
    # and bar (17) embellishments without the MTEF 3 zero byte, and angle
    # brackets drawn with fnEXPAND 'e' and 'f'.
    w = Legacy(4)
    mtef = w.header(0, 0, 3, 7) + w.size(FULL) + w.line(
        w.char(3, ord("x"), auto=True, embell=w.embell(2)),
        w.char(6, ord("+")),
        w.char(FN_LCGREEK, ord("a"), embell=w.embell(3)),
        w.char(6, ord("=")),
        w.tmpl(0, 0,
               w.line(w.char(3, ord("u"), auto=True, embell=w.embell(17)), w.char(3, ord("v"), auto=True)),
               w.char(22, ord("e")), w.char(22, ord("f"))),
    ) + w.end()
    return equation_native(mtef, 4)


# ── OLE compound files (MS-CFB) ─────────────────────────────────────────────

FREE, ENDOFCHAIN, FATSECT = 0xFFFFFFFF, 0xFFFFFFFE, 0xFFFFFFFD


def compound_file(streams):
    """A version 3 compound file (512-byte sectors) holding `streams`, a list
    of (name, data) under the root, all shorter than 4096 bytes and so in the
    mini stream. Sector 0 is the FAT, then the directory, the mini FAT and the
    mini stream; siblings are chained through their right links."""
    mini, mini_fat, entries = b"", [], []
    # Siblings in the order MS-CFB compares names: by length, then by their
    # upper-case form.
    streams = sorted(streams, key=lambda s: (len(s[0]), s[0].upper()))
    for name, data in streams:
        first = len(mini_fat)
        count = -(-len(data) // 64)
        mini_fat += [first + i + 1 for i in range(count - 1)] + [ENDOFCHAIN]
        entries.append((name, 2, first, len(data)))
        mini += data + b"\0" * (count * 64 - len(data))
    sectors = []
    fat = [FATSECT]

    def chain(data):
        first = len(sectors) + 1
        pieces = [data[i:i + 512] for i in range(0, len(data), 512)]
        for i, piece in enumerate(pieces):
            sectors.append(piece + b"\0" * (512 - len(piece)))
            fat.append(first + i + 1 if i + 1 < len(pieces) else ENDOFCHAIN)
        return first

    directory_len = -(-(len(entries) + 1) * 128 // 512) * 512
    directory_start = chain(b"\0" * directory_len)
    mini_fat_bytes = b"".join(struct.pack("<I", v) for v in mini_fat)
    mini_fat_start = chain(mini_fat_bytes)
    mini_start = chain(mini)

    def entry(name, kind, child, right, start, size):
        units = name.encode("utf-16-le")
        raw = units + b"\0" * (64 - len(units))
        raw += struct.pack("<HBBIII", len(units) + 2, kind, 1, FREE, right, child)
        raw += b"\0" * 36 + struct.pack("<IQ", start, size)
        return raw

    directory = entry("Root Entry", 5, 1, FREE, mini_start, len(mini))
    for i, (name, kind, start, size) in enumerate(entries):
        right = i + 2 if i + 1 < len(entries) else FREE
        directory += entry(name, kind, FREE, right, start, size)
    directory += b"\0" * (directory_len - len(directory))
    for i in range(directory_len // 512):
        sectors[directory_start - 1 + i] = directory[i * 512:(i + 1) * 512]

    fat += [FREE] * (128 - len(fat))
    header = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + b"\0" * 16
    header += struct.pack("<HHHHH", 0x3E, 3, 0xFFFE, 9, 6) + b"\0" * 6
    header += struct.pack("<IIIIIIIII", 0, 1, directory_start, 0, 4096, mini_fat_start,
                          -(-len(mini_fat_bytes) // 512), ENDOFCHAIN, 0)
    header += struct.pack("<I", 0) + struct.pack("<I", FREE) * 108
    sector0 = b"".join(struct.pack("<I", v) for v in fat)
    return header + sector0 + b"".join(sectors)


def comp_obj(clsid, user_type, clipboard, prog_id):
    """A CompObj stream (MS-OLEDS 2.3.8): header, the class, its user type,
    the clipboard format as a string and the program id."""
    out = struct.pack("<HHIi", 1, 0xFFFE, 0x0A03, -1) + clsid
    for s in (user_type, clipboard, prog_id):
        out += struct.pack("<I", len(s) + 1) + s + b"\0" if s else struct.pack("<I", 0)
    return out + struct.pack("<I", 0x71B239F4) + b"\0" * 32


# The class of Equation Editor 3 objects, {0002CE02-0000-0000-C000-000000000046}.
EQUATION3_CLSID = bytes.fromhex("02ce020000000000c000000000000046")
# The Ole stream of an embedded object (MS-OLEDS 2.3.3): version, no flags,
# no moniker.
OLE_STREAM = struct.pack("<IIIII", 0x02000001, 0, 0, 0, 0)


def equation_native_object():
    # f(x) = exp(−x/2) in an Equation Editor 3 object, the Equation Native
    # stream in the mini stream.
    w = Legacy(3)
    mtef = w.header(1, 1, 3, 0) + w.size(FULL) + w.line(
        w.char(3, ord("f"), auto=True), w.char(2, ord("(")), w.char(3, ord("x"), auto=True), w.char(2, ord(")")),
        w.char(6, ord("=")),
        w.char(2, ord("e"), auto=True), w.char(2, ord("x"), auto=True), w.char(2, ord("p"), auto=True),
        w.tmpl(1, 0,
               w.line(w.char(6, 0x2212),
                      w.tmpl(14, 0, w.line(w.char(3, ord("x"), auto=True)), w.line(w.char(8, ord("2"))))),
               w.char(22, ord("(")), w.char(22, ord(")"))),
    ) + w.end()
    return compound_file([
        ("\x01CompObj", comp_obj(EQUATION3_CLSID, b"Microsoft Equation 3.0", b"DS Equation", b"Equation.3")),
        ("\x01Ole", OLE_STREAM),
        ("Equation Native", equation_native(mtef, 3)),
    ])


def ole1_equation_object():
    # s_i = 2t_i + u_{1i}; i = 1,2 as bare MTEF 2 (Windows) in the buffer of
    # an OLE 1 Equation object: 128 bytes, the rest after the final END
    # leftovers (a string fragment, fill and zeros).
    w = Legacy(2)
    sub = lambda *objects: w.tmpl(15, 1, w.size(SUB), w.line(*objects), w.null_line())
    mtef = w.header(1, 1, 2, 0) + w.size(FULL) + w.line(
        w.char(3, ord("s"), auto=True), sub(w.char(3, ord("i"), auto=True)), w.size(FULL),
        w.char(6, ord("=")),
        w.char(8, ord("2")), w.char(3, ord("t"), auto=True), sub(w.char(3, ord("i"), auto=True)), w.size(FULL),
        w.char(6, ord("+")),
        w.char(3, ord("u"), auto=True), sub(w.char(8, ord("1")), w.char(3, ord("i"), auto=True)), w.size(FULL),
        w.char(2, ord(";")),
        w.char(3, ord("i"), auto=True), w.char(6, ord("=")),
        w.char(8, ord("1")), w.char(2, ord(",")), w.char(8, ord("2")),
    ) + w.end()
    leftovers = b"Equation Editor\0\xff"
    buffer = mtef + leftovers + b"\0" * (128 - len(mtef) - len(leftovers))
    assert len(buffer) == 128, len(mtef)
    return compound_file([
        ("\x01CompObj", comp_obj(b"\0" * 16, b"Equation", b"", b"Equation")),
        ("\x01Ole", OLE_STREAM),
        ("\x01Ole10Native", struct.pack("<I", len(buffer)) + buffer),
    ])


MTEF = {
    "synthetic-v2-font-styles": v2_font_styles,
    "synthetic-v2-mac-prime-integral": v2_mac_prime_integral,
    "synthetic-v2-mac-roman-underbraces": v2_mac_roman_underbraces,
    "synthetic-v3-buffer-slack": v3_buffer_slack,
    "synthetic-v3-font-styles": v3_font_styles,
    "synthetic-v3-script-before-slash": v3_script_before_slash,
    "synthetic-v3-size-typesize": v3_size_typesize,
    "synthetic-v4-embellishments": v4_embellishments,
    "synthetic-v4-hbar-root": v4_hbar_root,
    "synthetic-v5-bare-space-codes": v5_bare_space_codes,
    "synthetic-v5-defined-styles": v5_defined_styles,
    "synthetic-v5-fraktur": v5_fraktur,
    "synthetic-v5-line-ruler": v5_line_ruler,
    "synthetic-v5-script": v5_script,
    "synthetic-v5-symbol-arrow-extension": v5_symbol_arrow_extension,
}
OLE = {
    "synthetic-equation-native-object": equation_native_object,
    "synthetic-ole1-equation": ole1_equation_object,
}


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    for directory, table in ((here, MTEF), (os.path.join(here, os.pardir, "mtef-ole"), OLE)):
        for name, build in table.items():
            path = os.path.join(directory, name + ".bin")
            with open(path, "wb") as f:
                f.write(build())
            print(os.path.relpath(path), file=sys.stderr)


if __name__ == "__main__":
    main()
