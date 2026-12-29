# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- OMML for Word is closer to what pdfLaTeX draws. `\bullet` has its size,
  `\bigstar` has a glyph, `\nabla`, `\sharp`, `\checkmark` and others are
  upright, an operator that is an ordinary atom (`a{+}b`, a bond of `\ce`) and
  the sign of `\lvert -x\rvert` have no space around them, the arrows of
  `\xrightarrow` and `\ce` are as long as their labels, the equations of a row
  of `aligned` are apart, `rcases` with one column has no gap before its brace,
  `\texttt` is monospaced, and `\colorbox` has its background.
- The content of `\fbox`, `\framebox`, `\colorbox`, `\fcolorbox` and
  `\raisebox` is text, as in LaTeX: `\fbox{ab}` was mathematics. Content that
  LaTeX does not take in text, such as `\fbox{x^2}`, is still read as
  mathematics, and so is content with a command that is not one of text.
- `\boldsymbol{\Gamma}` and `\bm{\Gamma}` are upright in every format.
- `\blacksquare` is U+25A0, and `\heartsuit` and `\diamondsuit` are the hollow
  U+2661 and U+2662, as in TeX. The characters used before are still written as
  these commands.
- OMML for Word and PowerPoint (`OmmlRunProperties::WordprocessingMl` and
  `DrawingMl`) no longer wraps atoms in `m:box` only to keep their TeX class,
  and writes nothing for an empty `{}`. Word showed the empty ones as
  placeholders (`\ce{2H2 + O2}`) and set no space around an operator in one
  (`a{+}b`). An argument that
  would hold nothing (the body of `{\sum_i}`, above the arrow of `\ce{A -> B}`)
  holds U+200B there, as Word draws a dotted box in an empty one; the OMML
  reader takes it for an empty argument. Pure OMML still
  writes them, to read back the same; `OmmlOptions::with_atom_boxes` and the
  CLI's `--omml-atom-boxes` choose either for any dialect (#29).
- OMML output writes `\bmod` with TeX's 5mu on each side, and reads it back as
  `\bmod` (#29).
- A relation or binary operator typed as a character in LaTeX (`∽`, `≲`, `≜`,
  `≔`, `⊞` and about 110 others) has the class of its command, not that of an
  ordinary symbol (#29). MathML `<mo>`, OMML runs and UnicodeMath read those
  signs the same way.
- Read and write an MTEF leading decimal point (`.008`) as Equation Editor
  stores it, and read `.008` in an OMML run as one number.
- OMML output writes `m:sty="i"` for an explicitly italic Greek capital
  (`\mathit{\Gamma}`), which read back upright.
- OMML for Word and PowerPoint has TeX's space around every kind of atom
  (#30). An operator (`\sin x`, `\mathop{\delta} x`) is an `m:func`; a word in
  `\mathbin` or `\mathrel`, and the relation `:`, is in an `m:box` with
  `m:opEmu`; and the body of a sum or an integral holds all its factors, so
  that `\int f(x)\,dx` has no gap after `f`. Reading such output back gives
  function applications that the source did not have, and `\mathbin` for
  `\mathrel`.
- Those dialects color what OMML draws itself (fraction bars, radicals,
  fences, accents, large operators, braces, frames) through `m:ctrlPr`, and
  the OMML reader reads that color (#30).
- Bold and italic inside `\textsf` and `\texttt` are kept in those dialects
  (#30).
- `\overbrace` and other characters over a group keep their base on the line in
  Word. Every OMML dialect writes the `m:vertJc` that this needs.
- `\idotsint` has two large integral signs in Word, as `\int\cdots\int` has.
- A large operator that MathML or OMML input has as a sign alone (`<mo>∑</mo>`)
  is large in Word (`m:nary`). It was a run, which Word shows small. The signs
  stay runs in a formula that has a font size, a bold sign, more than 32
  levels or more than 24 signs in one another. With that many, or
  more than 64 levels, it is written as before, so that it can be read:
  without `m:func`, `m:opEmu` and the colors of drawn parts.
- The OMML reader joins the parts of a function's name that Word split into runs
  when they have a color, too.
- A mark alone as a label of `\xrightarrow[…]{…}` or of a `CD` arrow, such as
  U+0301, is still a label when MathML is read back (RoundTrip MathML says so in
  `data-mathema-accent-decoration="script"`). It became an accent on the second
  round trip. U+034D, U+20EC and U+20ED below a base changed on each trip
  through MTEF, and LaTeX has `\rightharpoondown` and `\leftharpoondown` for
  the harpoons below a base instead of the characters.
  MathML of the Standard profile has no such attribute, and reports in its
  Info diagnostic that it was removed.
- A U+200B that is the name or the argument of a function application is written
  to OMML as an empty one, as it is read back, unless `m:box` elements for atom
  classes are omitted. Numbers or texts after a U+2061 that is itself the
  argument of one before it join at once instead of when they are read back.
- MathML: an operator whose text holds a character XML cannot carry is classed
  by what is written for it, with U+FFFD for that character. A vertical tab or
  form feed was taken for a space, and the operator got another class or class
  marker when it was read back.
- MathML: with `Config::function_intent`, a function beside an operator whose
  class MathML cannot give its text (`<mo separator="true">(</mo>`) is marked as
  an application exactly where it is when that MathML is read back.
- `\overrightarrow` and the other arrows over a base are not drawn through it in
  Word.
- `\mathsfup`, `\mathbfsfup` and `\mathbfsfit` are sans-serif, and LaTeX output keeps
  the weight and slant of sans-serif math letters (`\mathbf{\mathsf{x}}`), with a
  warning that LaTeX has no such font.
- `\textcolor{red}{b}` inside `\text` colors its argument. It printed the name
  of the color.
- OMML for Word and PowerPoint draws every part at its size in Word 2019
  (#30). A word or sign in `\mathbin` or `\mathrel` that Word does not space
  (`\mathbin{\mathrm{mod}}`, `\bigcirc`) is no longer in an `m:box` with
  `m:opEmu`, which Word 2019 draws smaller: TeX's space beside it is written
  as space characters. A colon that is a relation (`:`, `\mathrel{\mathop{:}}`)
  is U+2236 RATIO, which Word spaces as one. A bracket over a base
  (`\overgroup`, `\overlinesegment`, `\overbracket`) is an `m:acc` again, as
  Word 2019 draws the base of an `m:groupChr` smaller; arrows stay group
  characters. A limit that an integral or a sum does not have holds U+200B,
  which the OMML reader reads as none, as Word 2019 set the body of one with a
  hidden limit apart from the sign. An empty `\operatorname{}` holds U+200B
  instead of an empty run, which Word showed as a placeholder. Pure OMML is
  unchanged.
- OMML output writes a rule of no width (`\strut`) as an invisible
  parenthesis of no width, not as a space.
  OMML for Word and PowerPoint writes nothing for it, as Word 2019 drew the
  parenthesis (#30).
- OMML for Word and PowerPoint sets lists and numbers as TeX does (#30). A comma
  of a list that Word took for a decimal comma (`\{0,1\}`) or that is before a
  text (`x,\text{if}`) has U+200B after it, with which Word sets its space;
  the OMML reader drops it. A comma that is no punctuation mark (`0{,}5`) and a
  number that starts with its point (`.5`) are normal text in Cambria Math, in
  which Word sets no space after them, and are read back as what they were.
  Commas in bold and in scripts are written as before.
- In those dialects `\tfrac` is a fraction with a bar, not `1/2` on the line, and
  `\overbrace` is an `m:acc`, whose base Word 2019 draws at full size.
  `\underbrace`, `\underbracket`, `\underlinesegment` and `\undergroup` are
  `m:acc` too where the base is flat (`x+y`), which Word draws below it: Word
  2019 draws an `m:groupChr` above a smaller base, wherever it belongs. Word
  draws such an `m:acc` through a base with a script, a fraction or a bracket,
  and takes the dot of an `i` or `j` away, so those stay `m:groupChr`. A frame,
  a strike, a phantom, a root and a group character write every switch of their
  properties.
  Word 2019 does not heed those of frames, strikes and phantoms: it draws
  `\boxed` and `\cancel` with four strikes and no frame, and shows a `\phantom`
  (#30).
- An XML error in MathML or OMML input that names a prefix without a name
  (`xmlns:=""`) is reported. It was ignored.
- `\ce` reads the label of an arrow as chemistry (`->[H2O]`), or as math or text
  after `M` or `T`, and takes only brackets right after the arrow for labels, as
  mhchem does (#30). `<-->`, `→`, `⟶` and `⇌` are arrows. Letters in a script
  are upright (`Fe^{III}`, `X_{(aq)}`), except single variables (`X^{n+}`).
  `~` is a space (`->[50~K]`), not a bond.
- The OMML reader takes `⏟`, `⎵` and `⏝` in an `m:acc` for marks below the base,
  where Word draws them.

### Added

- `OmmlAtomBoxes` and `OmmlOptions::atom_boxes`.
- `FractionKind::Linear`, a fraction on one line (`lin` in OMML), which was read
  as `FractionKind::Inline` (`\tfrac`). Only OMML output tells them apart.
- LaTeX environments `subarray` (#30), `darray`, `eqnarray`, `displaymath`,
  `math`, `xalignat` and `xxalignat`.
- LaTeX commands that KaTeX or MathJax define and Mathema did not: `\smallint`
  (#30), plain TeX's `\matrix`, `\pmatrix`, `\cases`, `\eqalign`,
  `\displaylines`, `\root…\of`, `\buildrel…\over`, `\raise` and `\lower`,
  `\skew`, `\stackbin`, `\overunderset`, `\overparen`, `\underparen`, `\strut`,
  `\mit`, `\framebox`, `\makebox`, the `\sym…` fonts of unicode-math, KaTeX's
  named shades (`\blueA`) and a few more. The ones still undefined are listed
  with a reason in `tests/fixtures/vocabulary/unsupported.txt`.

## [0.1.0] - 2026-12-15

### API changes

- Caller-built compact ASTs are checked before traversal. Cycles, invalid
  handles and excessive expansion of shared nodes return errors; a tree, or
  a node shared only as a leaf (table padding), always passes the node limit.
  See [limits and entry points](docs/limits.md#application-built-asts).
- `AstArena::add_attrs`, `CompactExpr::to_math_expr`,
  `CompactParseResult::to_parse_result`, `normalize_expr`, `layout_expr`,
  `LayoutBuilder::layout`, `classify_node` and `classify_node_c` now return
  `Result`. Propagate errors with `?`. `normalize_expr` fails only for a
  tree deeper than `MAX_AST_DEPTH`, and normalizes lists of any length.
  `add_attrs` checks only the lists and cells it follows, and gives a node
  reached twice its attributes once. `AstArena::try_node_mut` returns `None`
  for a handle from another arena.
- Visitors: the `visit_node` hooks of `Visitor`, `MutVisitor`,
  `CompactVisitor` and `CompactMutVisitor`, and the `walk_node`-style
  functions, take a single-use `Walk<'_>` argument scoped to the checked
  call. Pass it on with the same node and arena to recurse, as in
  `fn visit_node(&mut self, node: &MathNode, walk: Walk<'_>) {
  walk_node(self, node, walk) }`. `visit_expr` (and `walk_expr`) validate
  the tree and return `Result`. To visit a lone node call `visit_root` (or
  `visit_root_mut`), which validates it first. An override in the old form
  no longer compiles. A mutable walk whose edits deepen the tree past
  `Walk::MAX_DEPTH` levels or leave a dangling compact handle returns an
  error from its entry point.
- `CompactMutVisitor` gains `visit_expr_mut`. Its node and separator hooks
  receive `&mut CompactEdit<'_>` in place of the arena and handle. Inspect
  the node with `edit.node()`, write with `edit.with_mut(|arena, id| …)`,
  and recurse with `walk_compact_node_mut(self, edit, walk)`. The node a
  hook receives is copied on its first write, so each shared occurrence of
  it can be edited independently without copying untouched table padding.
  Children may still be shared: edit them through their own hooks, not
  through a child handle inside `with_mut`, or the write reaches every
  occurrence (`visit_expr_mut` used to copy every shared subtree first).
- `MathExpr` implements `Drop` and drops trees of any depth without deep
  recursion, so its fields cannot be moved out by pattern or field access:
  use `MathExpr::into_nodes()` (or `std::mem::take(&mut expr.nodes)`).
  `MathNode::drop_iteratively` drops a lone deep node. Serde rejects
  excessive depth on output as well as input.

- The low-level `render::layout::layout_expr` and `LayoutBuilder::layout`
  now return `Result<LayoutBox>` and `Result<LayoutBoxId>`. They check AST
  depth before layout and return `Error::LimitExceeded` with
  `LimitKind::Depth` for trees deeper than `MAX_AST_DEPTH`.
- `MathNode::Fraction` and `CompactNode::Fraction` have a new field,
  `thickness: Option<RuleThickness>`, and `MathNode::Boxed` and
  `CompactNode::Boxed` a new field, `shape: BoxShape`. Serialized ASTs carry
  the fields; documents without them still deserialize, as `None` and
  `BoxShape::Auto`.
- Every struct-like variant of `MathNode` and `CompactNode` is
  `#[non_exhaustive]`, so a later release can add a field without breaking
  code. Outside the crate, build one with its constructor, named after the
  variant in snake case with the fields in declaration order
  (`MathNode::subscript(base, sub)`, `MathNode::nary(op, sub, sup, body,
  limits)`, `CompactNode::root(index, radicand)`; `MathNode` constructors
  take nodes by value and box them), plus `MathNode::fraction`,
  `MathNode::fraction_with_thickness` and `MathNode::boxed`; match one with
  `..`. `RuleThickness::Length` and `RuleThickness::Css` are marked the same
  way (build them with `RuleThickness::length` and `RuleThickness::css`).
  These variants are deliberately frozen. In both enums: `Number`,
  `Identifier`, `Space`, `Row`, `Sqrt` and `StyleSwitch` (one value each),
  and `Symbol`, `Text`, `Phantom` and `Styled` (a kind or style and its
  content). In `MathNode` also `Operator` and `SizeSwitch` (one value each)
  and the unit variant `LineBreak`; in `CompactNode` also `Middle`,
  `ColAlign` and `SizeScale` (one value each) and the unit variant
  `Newline`; and `RuleThickness::Relative`. Each payload is complete as it
  is; data such a node needs later goes in a new variant or in `NodeAttrs`
  (`MathNode::Attributed`), and `OperatorAttr`, the payload of `Operator`,
  is itself non-exhaustive.
- The named-field variants of `Error` (`LatexParse`, `MathmlParse`, …,
  `PixelLimit`), of the layout trees `render::layout::BoxKind` and
  `render::arena::ArenaBoxKind` (`Glyph`, `HBox`, `VBox`, `Rule`,
  `Delimiter`, `Color`, `Boxed`, `Reflected`, `TextRun`) and
  `ast::FontSize::Logical` are `#[non_exhaustive]` too, with a constructor
  each named after the variant (`Error::mathml_parse(message)`,
  `BoxKind::rule(thickness)`, `FontSize::logical(level, delta_pt)`): match
  them with `..`. Their tuple and unit variants (`Error::Unsupported`,
  `Error::Io`, `Error::RequestCancelled`, `BoxKind::Kern`,
  `BoxKind::SvgPath`, `BoxKind::Phantom`, `FontSize::Points`) hold complete
  values and stay as they are.
- `ast::Rational` keeps its invariant: its fields are private (read them
  with `Rational::num` and `Rational::den`, build it with `Rational::new` or
  the new `Rational::checked_new`), and deserialization refuses a zero
  denominator and reduces the value, so no writer can meet `1/0` and write
  `inf`.
- More public types are `#[non_exhaustive]`, so later releases can add
  variants and fields without breaking code. Outside the crate, a match on one
  of these enums needs a wildcard arm, and these structs cannot be built with
  a struct expression (or `..Default::default()`) or destructured without `..`:
  - enums: `ast::DisplayStyle`, `ast::AccentPosition`, `ast::MathAtomType`,
    `ast::LimitStyle`, `ast::FencedItem`, `ast::OperatorNameForm`,
    `ast::style::MathStyle`, `Strictness`, `SvgMode`, `ImageFormat`,
    `render::spacing::AtomType`, `OmmlJustification`; the new
    `ast::LengthUnit`, `ast::RuleThickness`, `PngCompression` and `PngFilter`
    are non-exhaustive from the start.
  - structs: `RenderOptions` (build it with `RenderOptions::default()` and
    the new `with_font_size_px`, `with_display_mode`, `with_fg_color` and
    `with_font_family`), `RasterOptions` (`RasterOptions::default()` and the
    new `with_render`, `with_format`, `with_scale`, `with_background`,
    `with_quality` and `with_png_compression`), `ast::OperatorAttr` (the new
    `OperatorAttr::new`), `Diagnostic` (the new `Diagnostic::new`),
    `DiagnosticRecord`, `LocatedError` (`LocatedError::new` and
    `LocatedError::with_span`) and `RenderGeometry`. Their fields stay public
    to read and assign.
  - the layout tree: `render::layout::BoxKind`, `render::arena::ArenaBoxKind`,
    `render::layout::LayoutBox`, `render::arena::ArenaLayoutBox`,
    `render::layout::PositionedBox` (`PositionedBox::new`),
    `render::arena::ArenaPositionedBox` (the new `ArenaPositionedBox::new`),
    and `unicode::operators::OperatorEntry`.
  - `Rational` and `Span` stay exhaustive: they are complete values (a
    fraction in lowest terms, a byte range).

### Added

- npm: `toMathml({ profile: "standard" })` writes schema-oriented MathML 3
  without Mathema's private round-trip metadata, and
  `diagnosticsFor("mathml", { profile: "standard" })` reports what that
  profile drops. `toMathml()` with no argument still writes the round-trip
  profile. `wasm/mathema.d.ts` declares `MathmlOptions` and `MathmlProfile`.
- [Feature support and fidelity](docs/fidelity.md) publishes the loss matrix:
  for representative constructs and each destination (LaTeX, MathML RoundTrip and
  Standard, OMML, MTEF, UnicodeMath), whether it is kept, approximated,
  dropped, rejected, lost on read or changed silently, and which diagnostic
  reports it. `tests/fidelity_matrix.rs` checks every cell, reading each
  kept output back to confirm it draws the same formula. The README, the
  crate documentation and the new `convert_checked` example show the
  diagnostics-returning API and state that a successful conversion is not
  necessarily lossless. The rustdoc of `AstArena`'s indexing accessors,
  `MathNode`/`MathExpr` derived traits and the layout and emit internals
  states their trust preconditions.
- The MathML reader finds embedded `<math>` elements in XML documents and
  fragments, including XHTML and SVG wrappers. It preserves surrounding text
  and reads multiple formulas in document order.
- `RasterOptions::png_compression` (`PngCompression`, `PngFilter`,
  `RasterOptions::with_png_compression`, CLI `--png-compression`) selects the
  PNG DEFLATE level and row filter: `None`, `Fastest`, `Fast`, `Balanced`,
  `High`, or `PngCompression::custom(level, filter)`. The pixels are the same
  at every setting; level 0 stores the rows unfiltered, and a level above 9
  is an error for PNG output only.
- PNG output is smaller: the default, `Balanced`, is now DEFLATE level 6
  without a row filter, instead of the `png` crate's level 6 with adaptive
  filtering (still available as `PngCompression::custom(6,
  PngFilter::Adaptive)`), and `High` is level 9 without a filter. The decoded
  pixels are unchanged; the bytes differ. On 1,582 rendered formulas at 16px
  with a transparent background, the new default wrote 0.811 (scale 1) and
  0.813 (scale 2) of the old default's bytes in 0.939 and 0.928 of its
  encoder instructions (0.854 and 0.884 of the bytes on white), and a second
  sample of 400 formulas gave 12-21% fewer bytes and 4-9% fewer instructions,
  smaller on every image. The `PngCompression` documentation has the full
  table.
- `Config::ignore_color` (`Config::with_ignore_color`, CLI `--ignore-color`)
  discards every color of the input after it is read, whatever the reader:
  `\color`, `\textcolor`, the backgrounds of `\colorbox`, `\fcolorbox` and
  colortbl cells, MathML `mathcolor`, `mathbackground` and `color`, and OMML
  and MTEF colors, so no writer or renderer sees one. What stays is what
  LaTeX's `monochrome` color option keeps: a colored node is its content,
  `\fcolorbox` and a framed MathML box keep their frames uncolored,
  `\colorbox` stays a box as large as before, padded by `\fboxsep` on every
  side (also in a table cell; LaTeX output spells it
  `\colorbox{transparent}`, or `\fbox` with no rule for pdfLaTeX), and a
  colortbl cell background goes with the space it took. Nothing is reported
  about the removed colors, including the MathML reader's warnings about
  backgrounds it cannot draw and unsupported color values, and an
  `mpadded` whose only other loss would be its color keeps the padding it
  can represent. Every reader applies it, also when called
  directly (`LatexReader`, `MathmlReader`, `OmmlReader` including
  `parse_paragraph`, and `MtefReader` for hex text, bytes and OLE
  equations).
- `Config::function_intent` (`Config::with_function_intent`, CLI
  `--function-intent`, off by default) gives screen readers the function
  application that TeX leaves unsaid. U+2061 FUNCTION APPLICATION is still
  kept where the input has it (MathML `&ApplyFunction;`, OMML `m:func`) and
  never invented, so `\sin x` carries none; with the option the MathML writer
  instead groups a named function and its argument in a MathML 4 `intent`
  application, `<mrow intent="$f:function($x)"><mi arg="f">Var</mi><mi
  arg="x">X</mi></mrow>`, which MathCAT reads as "Var of X" (it says "Var X"
  without). `:function` is defined only for the head of an application, so a
  bare `intent=":function"` on the name would do nothing (MathCAT ignores
  it); the `mrow` around both is needed. Only a name a reader does not
  already take for a function is marked (not TeX's `\sin`, `\log`, `\lim` and
  the like, nor `tr`, `sgn`, `rank`, `mod`: MathCAT would then say "sin of x"
  where it says "sine x"), only where nothing before it makes it an infix
  operator, only before a fence or a single operand that what follows ends
  (`\operatorname{foo} 2x` and the product `\operatorname{foo}(x) y` are not
  marked), never around an `mstyle` (`\tfrac`), never beside a U+2061, and
  never so deep that the MathML reader would refuse what it reads without
  the marks. The MathML reader reads exactly such an `mrow`
  (`intent="$f:function($x)"` its only attribute, two children without an
  `intent` of their own: a name the option marks with `arg="f"`, then an
  argument it marks with `arg="x"`) as the two nodes in the row around it, so MathML written with and without the option reads
  back the same expression and LaTeX, marks the same when written again, and
  reads no U+2061 from it; any other `mrow` with that `intent` stays a row
  (`<mrow intent="$f:function($x)"><mo>-</mo><mi>x</mi></mrow>` is a
  negation, and a trailing `<mo arg="x">-</mo>` is postfix). An `arg` attribute no longer keeps an `mrow` from being read as
  a fenced row. Other formats and SVG are unchanged.
- `MathNode::Boxed` and `CompactNode::Boxed` have a `shape`
  (`ast::BoxShape`: `Framed`, `Padded`, `CellBackground`, or `Auto`, the
  default for older documents, which infers it from the colors as before).
  Readers set it: `\boxed`, `\fbox`, `\fcolorbox` and every MathML
  `menclose notation="box"` are framed (a MathML box with only a background
  is no longer drawn without its frame), `\colorbox` is padded, and
  colortbl backgrounds are cell backgrounds, so a `\colorbox` that is all of
  a cell keeps its padding instead of being read as `\cellcolor`. LaTeX
  writes a cell background as `\cellcolor` (inside `\multicolumn`, where it
  is now read, too). MathML writes every unframed box as the padded `mpadded`
  it reads as `\colorbox`, with its background if it has one (so a
  `\colorbox` without its color is never read back framed, also without
  the private marker), and marks the other boxes that are not framed with
  `data-mathema-box`; OMML, MTEF and UnicodeMath report a box they can
  only write framed. The marker only refines what the markup says: on a
  `menclose` it never takes the frame away, and a cell marker without a
  background never takes the padding away. The MathML reader reads an
  inline `style` as CSS does: its tokens (comments, strings, escapes,
  `!important` after a comment) and its declarations, split only at
  semicolons outside blocks and functions; then, for each longhand a
  declaration sets, an invalid declaration is dropped, an `!important` one
  wins, then the last (a later `padding:0px` takes the padding away,
  `background:none` the paint). A valid value the reader does not compute
  (`calc(0em)`, `var(--p)`, `inherit`) wins as well and is reported as not
  represented. A style longer than 64 KiB is not read, and a shorter one
  is read in place. A `\colorbox`'s padding is a cascaded
  padding of 0.3em on every side, in CSS units (`.3em`, `.3em .3em`,
  `3e-1em`; not `mu`), inline colors win over `mathbackground` and
  `mathcolor`, on `mpadded` and `menclose` alike, and the reader keeps
  the padding when no background is a color. A cell background in a
  `\multicolumn` is drawn as one (0.1em past its content), not padded like
  `\colorbox`.
- Fractions keep an explicit rule thickness (`ast::RuleThickness`, with
  `ast::LengthUnit`): `\genfrac`'s third argument, the dimension of
  `\above` and `\abovewithdelims` (both drawn at the default thickness with
  a warning before), and MathML `linethickness` (lengths, percentages,
  unitless multiples, `thin`, `thick` and the MathML 3 named lengths such as
  `thinmathspace`, also set by an `mstyle` around; `medium` is the default
  rule). A TeX dimension (`RuleThickness::Length`: its `em` is the text
  font's, also in a script, and `mu` the current style's math font's) and a
  MathML length (`RuleThickness::Css`: its `em` is the fraction's own font's)
  are kept apart, and every writer converts between them for the fraction's
  style: a TeX `2pt` is `1.99253pt` in MathML and stays physical under a size
  change, `18mu` in a script is `8.197pt` for pdfLaTeX, and MathML's `200%`
  in a script is `0.56pt` in LaTeX. One rule decides whether there is a
  rule: a thickness of zero scaled points is none. A TeX dimension is
  scanned as pdfTeX and XeTeX scan it, rounding its decimal fraction to
  2^-16 before the unit multiplies it, so `\above 0.000001pt`, `0.000001in`,
  `0.000005em` and `0.5sp` are all 0sp; any other thickness is rounded to
  the nearest scaled point at the nominal ten-point size. Readers make a
  fraction with no rule barless (`FractionKind::NoBar`), and writers and the
  renderer treat a hand-built ruled fraction with such a thickness the same
  way. A negative TeX dimension draws no rule but keeps a ruled fraction's
  shifts, as in TeX; MathML keeps it beside `linethickness="0"`, and OMML,
  MTEF and UnicodeMath write the fraction without a rule and report it. A
  negative MathML length is no rule (MathML Core). The LaTeX writer spells a
  thickness as `\genfrac{…}{…}{<dimen>}{…}` in the fraction's own style
  (also a style `\genfrac` forces) and under the text size in force. Every
  writer spells the one width the renderer draws, computed exactly in one
  place: a TeX `em` or `ex` with TeX's quad of the
  size (`\Huge`'s is 24.88pt as TeX scans it), a physical TeX unit as TeX
  scans it (`0.000008in` is 72sp), a TeX `mu` as TeX scans its coefficient
  in the math quad of the style and size, and a MathML length exactly at
  the fraction's own size. LaTeX keeps a TeX dimension's own spelling where
  TeX and KaTeX read it so: a physical one, `mu` where the profile has it,
  and `em` or `ex` at the normal size, where no size command changes the em
  (an em under `\tiny` is another in KaTeX, and `\Large`'s quad in TeX is
  rounded). A MathML length keeps its spelling where TeX scans it to the
  rule's nearest scaled point. Anything else is that scaled point in points,
  the shortest decimal TeX scans back to it (`linethickness=".1em"` under
  `\Huge` is `2.488pt`, `10em` at 144% is `144pt`, `2500em` under
  `\tiny` is `12500pt`, a CSS `2px` is `1.50563pt`). A rule TeX cannot hold
  there (16384 whole units or more, beyond 16383.99998pt, in math units for
  `mu`, so 800em under `\Huge`) is written as the default rule with a
  note. MathML writes `linethickness` as the drawn width to half a scaled
  point (`0.0011pt`; `\Huge`'s `100ex` in ems of the `\Huge` font), with
  the TeX dimension in `data-mathema-linethickness` for the reader. The
  reader scans that dimension as TeX does (17 digits, `0.9999999999sp` is
  0sp) and keeps it only where TeX can hold it at the fraction's size and
  it refines the visible length: both draw no rule (a negative dimension
  beside `0`), or both are lengths of one kind and the same, the length its
  digits name equal to the visible one (`0.1in` beside `9.6px`) or what it
  draws within half a scaled point of it, compared exactly at that size. A
  marker never brings a rule the visible value lacks. OMML, MTEF
  and UnicodeMath have no thickness and report its loss. Rendering follows
  TeXBook Rule 15 for a TeX dimension: the rule is θ thick and clears the
  numerator and denominator by 3θ in display style and θ otherwise, as TeX
  and KaTeX do; a MathML rule clears them by the font's gap minima at the
  fraction's own size, also in scripts, as MathML Core does.
- `Config::with_max_output_bytes` and `Config::with_max_pixels` select service
  budgets. The CLI accepts `--max-output-bytes` on `convert` and `render`
  and `--max-pixels` on raster `render`. Both flags accept `unlimited`.
- `Config::deserialize_ast_slice(bytes, decoder)` checks the encoded length
  before invoking serde and shares custom AST limits across the whole document.
- WebAssembly exposes `MathemaConverter.configure` for reader limits and
  `toSvgWithLimits` and `toSvgTextWithLimits` for per-call SVG byte limits.
  Unknown reader keys and out-of-range values throw an error. Omitted keys
  keep their values. Null restores the default for a key or for all reader limits.
- `RequestControl::fork()` creates an independent counter and cancellation flag
  with the parent's work ceiling. Clones share both across calls and threads.
  Cancelling a parent leaves its forks running. `clear_font_caches()` releases
  the process-wide SVG path cache and assembled fallback paths.
- `SECURITY.md` (private reporting through GitHub), `CONTRIBUTING.md`,
  `deny.toml`, issue templates, and a `documentation` link in `Cargo.toml`.

- The MTEF reader opens the OLE compound file (CFB) that Office embeds an
  equation in (`oleObject1.bin` in a `.docx`, signature `D0 CF 11 E0`): it
  takes the `Equation Native` stream of the root storage or the only one in
  the file, or the MTEF data of an OLE 1 `\u{1}Ole10Native` equation object.
  `MtefReader::ole_equations` lists every equation of a container holding
  several (a `.doc`), `MtefInfo::ole_stream` names the stream read, and a
  container without an equation is an error that names it.
  `OleEquation::read` reads a listed equation as the container would
  (`MtefReader::ole_equations_with`/`_with_control` honour the input limit
  and the request control). An OLE 1 buffer's leftovers after the equation
  are ignored with a warning only when they cannot be equation content;
  otherwise Strict mode refuses them. The bounded
  in-crate reader adds no dependency and refuses looping chains, sizes past
  the input and out-of-range sectors.
- The MTEF writer writes a mathematical alphanumeric symbol beyond 16 bits
  (U+1D400 to U+1D7FF) in a variable or number as its base letter or digit in its style where MTEF
  has one, and the reader reads it back as the same symbol: italic letters
  as variables, bold, italic and bold-italic Latin and Greek letters, bold
  digits, and in MTEF 5 Fraktur letters and script capitals. Double-struck
  (`\Bbbk`), sans-serif, monospace and script lower-case letters remain a
  typed error in Strict mode; Lenient mode writes the plain base character
  with a loss instead of U+FFFD.
- Rendering now defaults to embedded-outline SVG. The text backend remains an
  explicit choice through `to_svg_text`, `SvgMode::Text`, `--svg-mode text`, or
  `toSvgText`. `SvgOptions` can add a title, an ARIA label, and an XML-safe ID
  prefix for composing inline documents. SVG accepts output-byte and cancellation
  limits. Raster can cap pixel allocation and PNG/JPEG encoding separately.
- `RequestControl` adds cooperative work budgets and cancellation to conversion.
  `OutputLimits` bounds UTF-8 and binary output as the writers emit it.
  `release_thread_render_cache()` releases pooled layout storage on the calling thread.
- `Config::with_source_ranges(true)` retains conservative source byte ranges
  through text and binary reads and normalization. Tracking is opt-in.
- Rust and WASM callers can retrieve reader and target diagnostics together
  with stable codes, severity, optional byte spans and read/write phases.
  Rust also exposes located errors for text and binary readers.
- Raw MTEF files and OLE `Equation Native` streams can be read by the CLI with
  `--mtef-binary` or `--binary`; the flag implies `--from mtef` and preserves
  bounded file and stdin reads. MathML round-trip and schema-oriented profiles
  are available from the CLI and Rust APIs.
- Content MathML lowering keeps precedence-sensitive grouping, derivative order,
  and integral qualifiers where the shared AST can represent them. Based
  numerals keep their radix, polar complex numbers keep their angle, and
  authored table rows, cases, and stretch metadata remain available to native
  writers. Irreducible target losses remain explicit writer diagnostics.

- Font sizes as typesetting attributes of nodes (`ast::NodeAttrs`,
  `FontSize`, `MathNode::Attributed`, `AstArena::attrs`): the sizes MTEF
  gives characters where a template does not imply them, MathML absolute
  `mathsize` and OMML `w:sz`. `NodeAttrs::glyph_size` is the size of a node's
  own sign, the operator of an n-ary node or the mark of an accent (MTEF,
  MathML `<mo mathsize>`, OMML `m:ctrlPr`). The MathML, OMML
  (`OmmlRunProperties::WordprocessingMl`) and MTEF writers write them and the
  renderer draws them. The LaTeX writer writes the nearest size command
  within 10 %, and in scripts only `\textstyle`, `\scriptstyle` or
  `\scriptscriptstyle`; other sizes are dropped with an Info diagnostic, as
  are those of signs and of operator names with scripts.
  `Config::typesetting` (`TypesettingPolicy`) selects whether approximated
  sizes, and in UnicodeMath dropped ones, are reported too. `MathExpr::meta`
  holds the size of ordinary text. Not kept: the sizes of delimiters (MTEF
  reports them), of other OMML objects' `m:ctrlPr`, DrawingML `sz`, MathML
  `mathsize` on table rows and cells, and the symbol and
  sub-symbol typesizes of MTEF characters (reported as Info; pictures of
  documents do not settle them, and MTEF 3 does not record their size).
- **Breaking (behavior):** `AstArena::node_mut` removes the typesetting
  attributes of the node it returns, which may become another node.
- **Breaking:** `MathExpr`, `CompactExpr` and `Config` have a new field each
  (`meta`, `meta`, `typesetting`), and `MathNode` a new variant.
- **Breaking (behavior):** MTEF runs of text, digits or function names are
  split where their size changes; absolute MathML sizes are attributes instead
  of being dropped with a warning (accent and operator signs included); OMML
  `w:sz` is no longer a diagnostic and an invalid value is an error in
  `Strictness::Strict`.
- The MTEF reader reads MTEF 2 (Equation Editor 1.x and 2.x, MathType 3.0) and
  MTEF 4 (MathType 3.5), which were errors before. New variants
  `MtefVersion::V2` and `MtefVersion::V4` (the enum is `#[non_exhaustive]`, so
  this is not a breaking change). The writer still writes only MTEF 3 and 5:
  `MtefWriteOptions::from_info` maps an MTEF 2 or 4 equation to MTEF 3
  (Equation Editor 3.0) when Equation Editor generated it, else to MTEF 5
  (MathType 6). `docs/mtef-legacy.md` lists what the reading rests on.
- The TeX primitives `\overwithdelims`, `\atopwithdelims` and
  `\abovewithdelims` (supported by MathJax; KaTeX 0.16 rejects them):
  `{a \overwithdelims() b}`, `{a \atopwithdelims[] b}` and
  `{a \abovewithdelims\{\} 0pt b}` read as the equivalent `\genfrac`
  (fences around a fraction with or without its rule; `.` is the null
  delimiter). They were undefined commands.
- The LaTeX `\displaylimits` placement modifier.
- LaTeX macro definitions take effect in source order. Group-local and global
  definitions, `\let`, `\futurelet`, expanded and protected definitions, and
  delimited parameters preserve token meanings. Declared environments accept
  opening arguments and an optional first default.
- LaTeX branch selectors choose from unexpanded tokens. `\TextOrMath`
  follows text arguments and their inline math, and `\@ifnextchar` can look
  through a macro replacement into the caller's remaining input.
- LaTeX `\@binrel` applies the first argument's binary, relation, or ordinary
  spacing class to the second argument, including when the sample is a group.
- **OMML paragraphs.** `OmmlReader::parse_paragraph` reads an `m:oMathPara`
  as separate equations plus its `m:jc` justification (`OmmlParagraph`,
  `OmmlJustification`); `OmmlWriter::write_paragraph` writes them back.
- **OMML writer options.** `OmmlOptions` selects the host run-property
  dialect (`OmmlRunProperties::None`, the default, `WordprocessingMl` or
  `DrawingMl`) and an optional display block (`m:oMathPara` with `m:jc`).
  Available through `OmmlWriter::write_with_options` and
  `ConvertResult::to_omml_with_options`.

- `Error::MtefWrite`: the MTEF writer refuses output its reader would not
  read back (a writer defect) instead of returning it.
- **Binary MTEF output:** `ConvertResult::to_mtef_bytes` /
  `to_mtef_bytes_with_diagnostics` and `MtefWriter::write_bytes` write MTEF 5
  (MathType, `Equation.DSMT4`) or MTEF 3 (Equation Editor 3.x,
  `Equation.3`), optionally with the 28-byte OLE `EQNOLEFILEHDR`.
  `MtefWriteOptions` selects the version and the header's product identity;
  `MtefWriteOptions::from_info` keeps the kind of an equation read from MTEF.
- **Binary MTEF input:** `from_mtef_bytes` / `from_mtef_bytes_with` read bare
  MTEF data or an OLE `Equation Native` stream (the 28-byte `EQNOLEFILEHDR` is
  detected and validated) and apply the same depth check and normalization as
  `convert`. `ConvertResult::mtef_info` returns an `MtefInfo` with the MTEF
  version, platform, product and version, MTEF 5 application key and inline
  flag, and the OLE header.
- **Resource limits:** `Config::max_nodes` (AST nodes, default 1 000 000) and
  `Config::max_depth` (AST depth, default and ceiling 128), with
  `Error::LimitExceeded` and `LimitKind` naming the limit that was hit
  (`Nodes`, `Depth`, or `ListLength` for a node with more than 65 535
  children). The LaTeX, MTEF and UnicodeMath readers enforce the node limit
  while they build nodes. MTEF and UnicodeMath enforce the depth limit while
  they build nodes, and the depth validators now report `LimitExceeded` instead
  of `Unsupported`. LaTeX proof-tree, XY-diagram and `numcases` builders stop
  promptly when the node limit is reached instead of recovering into more
  nodes.
- Actuarial angles (`\angl` and `\angln`) retain their top and right rules in
  LaTeX, MathML, OMML, MTEF v5, UnicodeMath, and both SVG and raster rendering.
  Text-box arguments preserve upright text and inline math.
- LaTeX `\reflectbox` and `\mathreflectbox` preserve an explicit horizontal
  reflection through the AST and SVG/raster renderers. MathML uses a
  `data-mathema-reflect` marker with a CSS `scaleX(-1)` style so mathema can
  read its own output back.

- **Configurable input-size limit at all reader entry points.** `Config` gains
  a `max_input_bytes` field (default 4 MiB, `None` to disable). Inputs larger
  than the limit are rejected with `Error::InputTooLarge` before any
  tokenization or parsing work is done.
- **`Error::InputTooLarge` and `LatexParseError::ExpansionLimit`** error
  variants.
- **MSRV policy:** the crate now declares `rust-version = "1.88"` (required by
  the `let`-chains it uses) in `Cargo.toml`.
- **Lint gates:** a `[lints]` table plus a CI workflow that runs
  `cargo fmt --check`, `cargo clippy --all-features -- -D warnings`, the test
  suite, and a fuzz smoke job.
- **Publish hygiene:** `Cargo.toml` now declares `repository`, `homepage`,
  `readme`, `keywords`, and `categories`. Early packaging trials cut the file
  count from 172 to 111 by excluding specs, planning docs, demo apps, debug
  examples and test fixtures. The release ships the examples, benchmarks and
  fixture-free tests.
- **CI coverage for the library-only and docs paths:** new jobs run
  `cargo build`/`cargo test --no-default-features` (the common
  `default-features = false` consumer path) and
  `cargo doc --no-deps --all-features` with `-D warnings`.
- **Crate-level `//!` documentation** on `lib.rs` with a runnable quick-start
  example and a feature-flag overview.
- **`wasm32` and `cargo audit` CI jobs:** a new job builds
  `--target wasm32-unknown-unknown --no-default-features --features wasm`, and
  another runs `cargo audit` against the dependency tree.
- **MTEF `tmBOX` and `tmSTRIKE` support (reader + writer).** The reader now maps
  `tmBOX` → `Boxed` and `tmSTRIKE` → `Cancel` (with stroke direction from the
  variation bits) instead of warning-and-flattening, and the writer emits both
  templates for `Boxed`/`Cancel` nodes instead of silently dropping the box /
  cross-out. Reader coverage is now 35 of 38 selectors.
- **Idempotent round-trip proptests for OMML and MTEF**, plus a `fuzz_omml_roundtrip`
  target; the proptest AST generator builds every one of the 44 `MathNode`
  variants and all 14 text styles, so the "writers never panic" properties
  exercise the full AST. A test fails when a new variant has no generator arm
  or recorded exclusion, and conditional properties fail when they check too
  few cases. (UnicodeMath remains a deliberately lossy linear format and is not
  asserted idempotent — see the test note.)
- **Release evidence gates.** Publishing requires a successful `ci.yml` run,
  every job included, for exactly the tagged commit, and a dated
  `CHANGELOG.md` heading for the version; `scripts/check_release.py` runs both
  checks before tagging. Tests whose data is local (third-party corpora,
  `MATHEMA_MTEF_CORPUS`) are ignored rather than passing without it, and
  required data fails closed; `CONTRIBUTING.md` lists each class.
- **`fuzz_cross_roundtrip`** converts LaTeX up to five times through MathML,
  OMML, MTEF and UnicodeMath and back, and MathML, OMML and MTEF through
  themselves. The output must settle by the third trip back to LaTeX and by
  the second within a format; it must not cycle or grow on every trip.
  `tests/cross_roundtrip.rs` runs the same check on fixed shapes.

### Changed

- `MathmlProfile::Standard` never writes MathML 4 `intent`/`arg`
  attributes, so its output stays valid MathML 3. With
  `Config::function_intent` set, the Standard profile ignores the option and
  reports an informational diagnostic. The CLI rejects `--function-intent` with
  `--mathml-profile standard`. The default `RoundTrip` profile still writes
  intent applications. It is documented as the round-trip profile, not the
  one for strict MathML 3 consumers.
- A present limit of a large operator is kept even when it is empty, as
  TeX and KaTeX set it: `\sum_{}x` has an empty box under the sum, 7pt
  deeper than `\sum x` in display style (pdfTeX dp 12.50pt and 5.50pt),
  and `\intop_{}x` is 15.61pt deep where `\intop x` is 8.61pt. The reader
  dropped an empty limit of `\lim`, `\mathop{…}`, `\operatorname*` and a
  movable integral, and the writer dropped one of `\sum`: `\intop_{}x`,
  `\ointop_{}x`, `\sum_{}x` and `\lim_{}x` were written `\int x`, `\oint x`,
  `\sum x` and `\lim x`. The writer uses `{}` for blank limits such as
  `_{\kern0pt}`, `_{\mkern0mu}`, `_{\phantom{}}`, `_{\textcolor{red}{}}`,
  `_{\text{}}` and `_{\\}`. It keeps empty atoms that generate spacing
  (`\int_{{}\mathop{}}`). Layout sets the empty limit within 0.02pt of
  pdfTeX or XeTeX. MathML keeps it as an empty `<mrow>`, OMML as an
  `m:sub`/`m:sup` that `m:subHide`/`m:supHide` does not hide (which the
  reader now keeps, where it read it as no limit) or an empty `m:lim`,
  UnicodeMath as `_〖〗`, and MTEF 5 in the limit bits of the template (which
  the reader now keeps). MTEF 3 has no limit bits and drops the empty limit
  with a diagnostic. OMML retains an empty side script on an
  operator (`\max\nolimits_{}`) and reports dropping one that writes
  nothing beside an ordinary base (`x_{\text{}}`). MTEF drops the empty
  script on `\max\nolimits_{}` with a diagnostic. MTEF 3 and 5 keep empty horizontal
  brace labels (`\underbrace{ab}_{}x`) in a non-null label slot.
  The LaTeX writer keeps corner scripts beside a bare operator glyph
  and distinguishes nested brace labels from movable limits such as
  `\intop^⏞`. A limit made up of individual invisible operator symbols
  (U+2061–U+2064) becomes `_{}` or `^{}` on the first LaTeX pass. MathML
  keeps the original characters. The reader drops line breaks and style
  switches from such a limit, which draw nothing there, so it sets the
  same box as `_{}` before and after the LaTeX pass. The same
  normalization applies to every reader: a MathML, OMML, UnicodeMath or
  MTEF limit of a large operator or horizontal brace that draws nothing
  loses its line breaks and style switches when it is read and
  normalized (`<munder><mo>∑</mo><mrow><mspace linebreak="newline"/></mrow></munder>`
  is set and written as `\sum_{}`). Line breaks in limits that draw
  something, and outside limits, are kept. See [empty limits](docs/formats.md#empty-limits)
  for the scope of this conversion.
- An ordinary atom written `\mathord{…}` takes scripts without another group:
  `{\lvert}_1` is `\mathord{\lvert}_{1}`, not `{\mathord{\lvert}}_{1}`, and
  `\foo{a}^2` (an undefined command) is
  `\mathord{\text{$\backslash$foo}\{a\}}^{2}`. pdfLaTeX sets both spellings
  alike (`a{\lvert}_1b` and `a\mathord{\lvert}_1b` are 16.84pt wide).
  With `UndefinedCommands::Keep` the writer preserves the `\relax`
  separating a live command from a following group inside the atom.
- LaTeX: a second script of one kind on one base is TeX's double
  superscript or subscript even when white space, a line end, a comment,
  `\relax`, `\nonumber` or a prime comes between (`x^1 ^2`, `x_1` then
  `_2` on the next line, `x^1%…` then `^2`, `x^1\relax^2`, `x^1'`, `x^1 '`,
  `{}^1 ^2`, `\sum\limits ^1 ^2`, `\left(x\right)^2'`), as pdfLaTeX reads
  it: none of these adds an atom, so the base is the same. Strict reading
  rejects them with "double superscript" or "double subscript" (so does
  `x^1^2`, which gave "unexpected token"); lenient reading warns and reads
  the second script on an empty base, `x^1{}^2`, as before (`x^1^2` lost
  its base there). An atom still ends the base: `x^1{}^2`, `x^1\,^2`,
  `{x^1}^2` are read as before, and so is a math style change
  (`x^1\displaystyle^2`). An old-style font switch (`\rm`, `\bf`, `\it`,
  `\sf`, `\tt`, `\cal`) adds no atom either, so `x^1\rm^2` and `x'\rm'`
  are double superscripts; one before a script of the other kind still
  ends the base (`x^1\rm_a` is read as `x^1\mathrm{{}_a}`, where TeX sets
  `x^1_{\rm a}`). Primes take a `^` only right after them, as in TeX: a
  space or a line end ends them, so `x' ^1`, `x'' ^1` and `x' '` are double
  superscripts (they were read as `x^{\prime1}`, `x^{\prime\prime1}` and
  `x^{\prime}{}^{\prime}`), while `x'%…` then `^1` is still `x'^1`.
  `\ce` now writes a prime after a superscript into it, as mhchem does
  (`A^{3+}'` is `A^{3+\prime}`), and a script after `{}` that the base
  before has on an empty base (`x^2{}^3`, `_2{}_2`), so it writes no double
  script. `\textsuperscript{2}` is an ordinary atom holding `{}^{2}`, as
  LaTeX's group is (`\mathord{^{2}}`), so it no longer takes the atom
  before it as its base (`x^1\textsuperscript{2}` is valid TeX). A package
  rewrite refused for a double script (`\si{\square\cubic.}`) names it. The
  LaTeX writer writes `{}` for a script base it would otherwise write as
  nothing or white space (a number of spaces, an operator body of no
  width), so the script never joins one of its kind before it.
- LaTeX: a comment eats its line ending and the next line's leading spaces
  and tabs, as TeX's input processor does, instead of leaving the line
  ending as a space. This matters where a space does: after primes
  (`x'%…` then `'` on the next line is `x''`, not a second base), in text
  (`\text{a%…` then ` b}` is `\text{ab}`), in `\ce` and `\SI` arguments
  (`\ce{H2%…` then ` O}` is `\ce{H2O}`) and before the optional argument
  of `\\` (`\\%…` then `[2pt]` sets the row's spacing). A comment right
  after a control word still ends it (`\alpha%…` then `x` is `\alpha x`),
  and a blank line after a comment is still a blank line, read as a space
  with a warning. Diagnostics for input with comments now carry spans in
  the source (they had none), and the span of ignored trailing input is
  in the source instead of the text with comments removed.
- LaTeX: a line ending in math is a space, as in TeX, and math ignores it.
  The reader no longer reads a top-level source line as a unit: a line
  ending after `=`, `<`, `>`, `:` or `;` no longer breaks the line (write
  `\\` for that), and one before a script or a limit modifier no
  longer parts it from its base (`\sum` then `_o` on the next line is
  `\sum_o`, `\overbracket*` then `_o` is `\overbracket*_o`), in old-style
  font switches (`\bf`) too. A blank line, which TeX reads as `\par` and
  refuses in math, is still read as a space, as KaTeX and MathJax read it,
  now with a warning in either mode. In `\SI`, `\si` and `\unit`, a space
  between two unit macros no longer parts them (`\kilo \gram` is kg).
- LaTeX output works in MathJax 3 and 4 as well as KaTeX and pdfLaTeX for
  more input: a backslash, caret and tilde in text are `$\backslash$`
  (`$\boldsymbol{\backslash}$` in roman bold text), `\^{}` and `\~{}` (MathJax 4
  has no `\textbackslash`, `\textasciicircum`, `\textasciitilde`; under T1
  fontenc the last two are the narrower accents),
  a row break before `[` or `*` is `\\[0pt]` instead of `\\ \relax`, a
  combining mark that would join a text box's `$` is a `\char` code instead
  of following `\relax`, `\nsubset`, `\nsupset`, `\nequiv` and `\notni`
  are `\not\subset`, `\not\supset`, `\not\equiv` and `\not\ni`, an
  ordinary dagger is `\mathord{\dagger}` instead of `\dag`, and `\left`,
  `\middle` and `\right` take only TeX's delimiters, 〈〉 written
  `\langle`/`\rangle` (any other character, ⟦⟧ and `→` too, is a
  `\mathopen`/`\mathclose` atom beside a null delimiter). The reader reads
  `$\backslash$` and `$\boldsymbol{\backslash}$` in text,
  `\mathord{\dagger}` and `\not\ni` back. A test pins
  the writer's command vocabulary; `docs/latex-output.md` lists the
  commands that some engine lacks.

- **Breaking (output):** an empty group `{}` is an empty ordinary atom, as
  in TeX, and is kept. `x={}` was written `x=` (the relation lost its space
  after it, 2.78pt), `{}+x` as `+ x` (the `+` became unary, 4.44pt) and
  `\cdots{}\ldots` lost its thin space. The atom is `MathAtom { Ord, Row([])
  }`, the node `\mathord{}` reads as. LaTeX writes it `{}` (also for the
  invisible operators U+2061–U+2064, written `\mathord{}` before), MathML
  `<mrow data-mjx-texclass="ORD"></mrow>` (as MathJax does; an empty `mrow`
  without the class is still nothing), OMML an empty `m:box`, UnicodeMath
  U+200B; MTEF reports it lost. `\relax`, a dropped colour and other empty
  rows add nothing. Empty scripts on nothing (`{}_{}`, `{}^{}`, a doubled
  script) leave that atom, as TeX does: `{}_{}=x` is `{}= x`, was `= x`. In `\ce`, a sign glued to what follows (`(-x)`, `+x`,
  `A -B`) or alone (`\ce{+}`) is an ordinary atom, as mhchem writes it
  (`{-}`), not a binary operator between `{}` atoms; an escaped one
  (`\ce{A\+B}`) stays an operator.
- **Breaking (output):** a brace group around one atom of another class is
  an ordinary atom, as in TeX: `a{\sum x}b`, `a{\sum_1}b`, `a{-}^2b`,
  `a{\left(x\right)}b`, `a{\mathrel{x}}b`, `{\quad}`, `{\relax\times}` and
  `{\relax}` (an empty atom) read as `MathAtom { Ord, … }` and are written
  back with their braces (`\mathord{…}` for a lone symbol or name). Before,
  the braces were dropped and the atom kept its own spacing (1.67pt to
  5.56pt per side). Conversely, an atom of a class of its own takes scripts
  without braces (`\left(x\right)^{2}`, `\mathrel{x}^{2}`, `\in_t`), and an
  operator's body that is glue, a relation, a delimiter, a name or `\left…\right`
  is written without a group (`\sum\to x`, `\sum\,x`, `\sum\max x`), which
  would make it ordinary; a group there is kept (`\sum{\to}x`). The same
  holds for another operator with its body (`\sum\sum\,a`, was written
  `\sum{\sum{\,}}a`), scripts on such an atom (`\sum )^{+}`) and `\colon`.
  An empty group after an operator is its body, the empty atom
  (`\sum{},` keeps its thin space before the comma); an operator with no
  body is written with `{}` before an ordinary atom and `\relax` before
  anything else (`\int\relax(x`, `\int\relax\\`), where `{}` added a thin
  space. Scripts on an inner atom are written on it (`\mathinner{a}^{2}`,
  was `{\mathinner{a}}^{2}`, an ordinary group in TeX), scripts on an
  operator with its body (`{\sum x}^{2}`) are spaced as the ordinary group
  they script, a `\color` switch with nothing after it adds no atom
  (`a+\color{red}` keeps the `+` ordinary), and `\sideset{}{}\sum` keeps
  amsmath's empty box, an ordinary atom, before the operator. `\sideset`
  sets its scripts and operator in the surrounding list rather than in a
  group, and an operator with side scripts or limits is one operator atom
  after that empty box, as amsmath's `\mathop` (`a\sideset{}{'}\sum b` is
  `a{}\mathop{{\sum}^{\prime}}b`, was `a{\sum}^{\prime}b`;
  `x\sideset{_1}{}\sum_1 y` is
  `x{}\mathop{\underset{1}{{}_{1}\sum}}y`, was
  `x{\underset{1}{{}_{1}\sum}y}`, an ordinary atom), unless a line break is
  among them. A
  stack on a relation takes scripts without a group
  (`\overset{a}{=}^{2}`, as amsmath sets it a relation), while scripts on
  another stack or on leading scripts are written on a group
  (`{\overset{a}{\underbrace{x}}}^{2}`, `{{}_{1}\sum}^{2}`) and spaced and
  marked in MathML as the ordinary atom that group is, from any format;
  and a group that
  ends with `\cdots` or `\ldots` is kept, as amsmath sets the dots
  without the space of an inner atom before a closing brace (only a LaTeX
  brace group: a MathML or UnicodeMath list ending with dots opens as
  before).
- MathML writes an ordinary atom around another atom as MathJax does, an
  `<mrow data-mjx-texclass="ORD">` (`{\sum x}`, `{\overset{a}{=}}`, and a
  delimiter `{[}`, which an `<mo>` alone would pair with a `\left` fence),
  and reads it back. OMML boxes a group of leading scripts on an operator
  (`a{{}^{2}+}b`) and reads an `m:d` element as the fence's list, not a
  group in it; UnicodeMath and MTEF, which have no ordinary group, warn.
  UnicodeMath writes leading scripts on a group as the script of an empty
  base before it (`a〖〗^2〖 〗b`, was `a(^2) b`, read back with visible
  parentheses), reads a grouped space as an ordinary atom (`〖 〗`, was an
  inner one), writes a prime on a grouped operator as a superscript
  (`{-}'` is `−^′`) and no longer warns about `{}`, which U+200B keeps.
- **Breaking (output):** UnicodeMath's invisible brackets `〖…〗` are TeX's
  braces, a group, as UTN #28 section 3.18 has them ("an arbitrary
  grouping", not displayed): the reader reads `x〖a+〗y`, `a〖+〗b` and
  `〖∑ a〗` as an ordinary atom (LaTeX `x{a+}y`, `a\mathord{+}b`,
  `{\sum a}`), `〖〗` as TeX's empty atom `{}` and a group around an
  ordinary atom as that atom (`x〖x/x〗y` is `x\frac{x}{x}y`), where it read
  an inner atom (`\mathinner`, 1.67pt wider on each side beside a letter).
  A group around a symbol that takes no prime (`〖′〗′` is TeX `{'}'`) or
  around a bar stays a group. A group in a base, a bound or an n-aryand
  only groups, as before; one around a function's argument is a group as
  anywhere else (`sin⁡〖x+y〗` is `\sin\mathord{x+y}`, the same width as
  before).
  The writer writes an ordinary atom around another atom in `〖…〗` (`{-}'`
  is `〖−〗′`, `\frac{\mathord{-}}{b}` is `〖−〗/b`) instead of warning,
  `\mathinner` with a warning that its class is lost, a prescripted group
  as `(_c)〖xy〗`, which stays one operand under another prescript, and TeX's
  empty atom with a script or an accent as `〖〖〗〗` (`{{}}^f x`), since
  U+200B before a script leads what follows.
  UTN #28 has the brackets "not displayed on build up", and Word builds
  them up to nothing (OMML has no group). TeX's reading agrees with Word's
  where the group holds several ordinary atoms, as Word writes it (an
  n-aryand, a function's argument, `〖10〗^3`), but not where it holds or
  starts or ends with another class: `a〖+〗b` and `a〖=〗b` are an
  ordinary atom in TeX and a binary operator or relation in Word, and
  `x〖sin x〗` and `f〖(x)〗g` are an ordinary atom in TeX and the function
  and the fence in Word.
- **Breaking (output):** quoted text in UnicodeMath is a factor of an
  operand, as UTN #28 section 3.15 writes `"rate"="distance"/"time"`: a
  fraction bar after it takes it as (part of) the numerator (`"t"/b` is
  `\frac{\text{t}}{b}`, `x"t"/b` is `\frac{x\text{t}}{b}`), where the
  reader read the bar and what follows as more text (`\text{t/b}`), and
  sometimes the whole input. Text is still no n-aryand (`∏ 〖"t"_x〗`).
- **Breaking (output):** leading scripts on a binary operator, relation or
  other non-ordinary atom keep its class, as TeX sets `x{}_b+y` (a binary
  `+`, 4.44pt wider than `x{{}_b+}y`): such a node is written without the
  group (`x {}_{b}+ y`), a group around one is kept (`x {{}_{b}+} y`), and
  the renderer spaces it as TeX's two atoms, the scripts on an empty
  ordinary atom and then the operator.
- `\ce{A^2\^3}` (a dropped backslash before a script) no longer fails to
  parse: the script stays open (`\mathrm{A}^{23}`).
- Writing LaTeX fails with `LimitKind::OutputDepth` ("the LaTeX output would
  nest deeper than the LaTeX reader reads") when the groups the writer adds
  (`\mathord{\text{…}}` for an undefined command, `{{}_{b}^{a}\mathord{…}}`
  for leading scripts, `\left(` around a matrix) would take a tree within the
  depth limit past what the LaTeX reader reads. Such a tree, from any reader
  (128 nested UnicodeMath parentheses, say), was written as LaTeX that could
  not be read back. The writer reads deeply nested output back to check; that
  read charges none of a `RequestControl`'s work budget, stops on
  cancellation, and is not bounded by the size and node limits.
- `from_*(..).to_*()` and `convert()` write the same bytes and report the
  same diagnostics for every reader and writer. Text outputs of a parsed
  `ConvertResult` are now normalized for their target as `convert()`
  normalizes them (groups opened, runs merged), so `\SI`, `\ce`, `\num`,
  `\pu` and `\sideset` no longer gain an outer group in LaTeX or an outer
  `<mrow>` in MathML. SVG, PNG and JPEG from `convert()` now set the parsed
  tree as the builder does, keeping a group as one atom as TeX does
  (`x={}`, `a{+b}`).
- Normalization opens a group only if it holds nothing but ordinary atoms
  (letters, digits, ordinary symbols, font changes and scripts of them,
  invisible operators, which LaTeX writes `\mathord{}`) and spaces. Any other
  group is an atom of its own in TeX and stays one in every text output:
  `a{+b}`, `{a+}b`, `{a,}b`, `{x=}a`, `{\sin x}z`, a group holding a line
  break (`\left( a\\ {b\\ c}\right)`) or a `\middle`. A group that is the
  whole formula, all of a group, or all of a fence's body not ending in
  punctuation opens too, as nothing spaces at its edges. MathML, OMML and
  UnicodeMath keep a group of one operator (`<mrow><mo>∑</mo></mrow>`);
  every output still drops an empty group, as before (it also stands for
  `\relax` and a dropped color), except that MathML keeps one after a
  function's name (`\sin{} x` → `<mi>sin</mi><mrow></mrow><mi>x</mi>`),
  where it marks that no argument follows. The public `normalize_expr` now
  normalizes through the compact tree whenever it fits. One width difference
  remains by design: opening a group of ordinary atoms lets a font kern
  apply across its edges, which TeX does not apply across a group boundary
  (`found{found}` → `foundfound` gains the −1.667pt `d`–`f` kern of cmmi10,
  `{FIXTURES}/{name}` the `S`–`/` kern).
- `\sideset{}{}\sum` with nothing on either side is the operator itself, not
  a group of it and what follows.
- The LaTeX writer spells a leading-script base of several atoms as
  `\mathord{…}` instead of `\mathinner{…}` (`{}^{a}\mathord{V+c}`): one
  atom still, ordinary as TeX sets the group `{V+c}`, so it reads back as the
  tree it was written from.
- A parsed `ConvertResult` shares one normalized tree among the targets that
  normalize alike (OMML and UnicodeMath without colors or attributes, and
  every target read from MTEF) instead of building one per target.
- In the CLI, `-o -` writes to stdout, and a lone `-` input reads stdin:
  `mathema convert -` used to convert the expression `-` and now reads stdin.
  Pass `--inline -` to convert the expression `-`, and `./-` to read a file
  named `-`. A `-` among several inputs, or `-o -` for a batch, is an error.
- MathML color conversion accepts CSS names, hex, RGB and HSL. Writers report
  color or opacity that the target cannot represent. LaTeX preserves native
  xcolor names and mixes, and the KaTeX profile keeps math inside color boxes
  when the output is read back.
- Rendering compiles the Latin Modern tables on the host. The public API and
  Cargo feature names are compatible. Standalone and text SVG retain their
  exact bytes. Ordinary PNG/JPEG glyph edges now use 4× supersampled
  antialiasing. On 2,992 fuzz formulas at 16 px and 1× scale, transparent PNGs
  measured 0.494% pooled coverage error and a peak difference of 15/255.
- On x86-64 Linux, the stripped raster CLI is 819,552 bytes smaller. The
  portable and SIMD renderer WASM modules shrink by 646,717 and 642,198 bytes.
  First-render instruction counts for one review formula fell 99.4% for
  standalone SVG and 97.1% for PNG. The original 13 OTF files accompany
  each distribution separately from the linked renderer.

- **Breaking behavior.** Text, SVG and binary MTEF output now have finite
  defaults across library, CLI and WebAssembly entry points, including
  parse-once, prepared and diagnostic output. The byte ceiling is 256 times
  the source length, with a 256 KiB floor and an 8 MiB ceiling. AST and layout
  writers without a source length use 8 MiB. `OutputLimits::default()` and
  `SvgLimits::default()` now mean 8 MiB. Pass an explicit `unlimited()` limit
  or use `Config::with_max_output_bytes(None)` to lift the byte ceiling.
- **Breaking behavior.** The default raster area is now 25,165,824 pixels,
  down from 67,108,864. The default encoded PNG/JPEG budget is eight bytes per
  permitted pixel plus 64 KiB. This also applies to `RasterRequestLimits`
  constructed from a pixel limit. `RasterLimits::unlimited()` lifts both limits.
  The 8,192-pixel per-side maximum still applies. Pixel failures now return
  `Error::PixelLimit { pixels, limit }`. Code that handled them by matching
  `Error::Render` should handle the new variant. Output and pixel errors identify
  the library override or CLI flag.
- **Breaking API.** `render::emit::emit_svg` and `emit_svg_arena` now return
  `Result<String>`. Use `?` to propagate a limit failure. Their
  `*_with_limits` counterparts accept explicit limits.
- **Breaking behavior.** Serde decoding of the heap AST enforces node, depth
  and decoded-payload budgets during construction. Ordinary `Deserialize`
  uses one default budget per top-level AST, including each sibling AST in a
  surrounding collection. Formats can impose their own recursion limit.
  The AST wire representation and unknown-field compatibility are preserved.
- Controlled output charges work during emission, including parse-once MathML
  calls. Text and SVG sinks poll at entry and exit and at least every 4 KiB
  written. An existing work ceiling can therefore stop a different request
  or stop emission at a different point. Outline, metric and script-glyph caches have
  finite entry counts. Each outline cache also caps retained path data at
  4 MiB. Missing glyphs occupy a fixed number of slots.
- No feature is enabled by default: a plain dependency is the library alone.
  The `mathema` binary needs the `cli` feature
  (`cargo install mathema --features cli,raster`).
- The CLI refuses an output that would overwrite an input (through a symbolic
  or hard link, or the file stdin is redirected from), an output that is a
  directory, and batch outputs that are the same file (`a/x.tex` and `b/x.tex`
  with `-o out/`, linked names, or names that differ only in case or Unicode
  normalization, which are refused on every file system), before writing
  anything (exit code 73). A single argument that
  looks like a path but names no file is an error instead of being converted
  as text; `--inline` converts any argument as an expression. `-o <dir>` with
  one input writes `<dir>/<stem>.<ext>`. `render` refuses to write PNG or JPEG
  bytes to a terminal, including `-o /dev/stdout`, unless `--force` is given.
  `docs/cli.md` lists the exit codes.
- CLI outputs are written to a temporary file beside each destination,
  created with the destination's permissions, and renamed into place only
  after every input has converted, so a failed conversion or write leaves
  existing files untouched; directories the run created are removed again.
  SIGINT, SIGTERM and SIGHUP remove the temporary files and then end the
  run by that signal; a signal ignored at startup (`nohup`) stays ignored.
  Publication is atomic per file, not per batch. A destination directory the
  user cannot write to is refused before converting. Outputs are replaced rather than rewritten in place
  (a hard link to an old output keeps the old contents). A batch refuses,
  before writing anything, an output that is a FIFO, socket, device or
  read-only file, a path name over 255 bytes, an output that another needs
  as its directory, and names that differ only in case or Unicode
  normalization; images in a batch therefore never reach a terminal. Hard
  links and stdin are compared by file identity on Windows too.
- The list-length error explains that 65,535 items per row, argument list or
  table is a fixed AST limit and how to stay under it; `docs/limits.md` documents it.
- Both SVG backends embed a TeX annotation by default for LaTeX input. Other
  formats and caller-built ASTs get an image role, title and description.
  To generate a TeX annotation for them, use `SvgOptions::with_source_metadata(true)`,
  the CLI's `--source-metadata tex`, or the WASM SVG methods' final `true` argument.
- UnicodeMath reports the style and layout it cannot express, on every route
  that returns diagnostics: `\dfrac`, `\cfrac`, `\tfrac` and `\sfrac`, math
  style switches, `\substack` and other tables with stretched rows or styled
  cells, wide accents, stretchy brackets other than braces, a fixed
  `\overbar`, delimiters UTN #28 has no character for, unknown operator
  names, a math alphabet on symbols without a styled form, text in a face
  (UnicodeMath has none, so the text keeps its own characters), a symbol read back in another class (`⟌`),
  `\sideset`, line breaks and backgrounds, a `\middle` outside its fence's
  own list, a group that starts or ends with an operator (`{x=}a`), and the
  decimal point of a number in a text face (`\mathbf{0.5}`). Dropped font sizes, including the
  size of the whole equation (MathML `mathsize` on `<math>`, OMML `w:sz`),
  are `Info`; every other loss is a `Warning`.
- UnicodeMath writes what it can express instead (UTN #28): movable limits outside display style as
  scripts (`∑2_i`), `_ ^ " # $ % & @ \ ~ '` and brackets as literal operators
  (`\#`, `\[`, `` \` ``, and a bracket used as a letter), brackets of fixed
  size and TeX's `\bigl`/`\bigr` pairs as `├0(x┤0)` and `├1(x┤1)` (a lone
  `\big(` as `├1(┤ `), a script that stacks as `a_(q┴→)`, mixed and one-sided fences as `├[0,1┤)` and `├ x┤|`,
  `\middle` as `│` or `║‖`, skewed fractions as `a⁄b`, `\cancel` as a masked
  box (`▭(143&x)`), `\color` as `✎(red&x)`, braces as prefix operators
  (`⏞(a+b)`), stretchy arrows as bounds read back as the arrow accent
  (`〖AB〗┴→`), and a styled script base grouped (`〖𝐀𝐁〗^2`). The reader reads
  those, math alphanumeric digits as numbers, combining overlines and
  underlines as `\overline`/`\underline`, parentheses before an accent as
  its group (`(a+b)̂`), and a scripted base in `〖…〗` before a script as that
  base (`〖V_b〗^2` is `{V_b}^2`, not an inner atom), `\〖` and `\〗` as
  literal symbols, and private-use and pictograph characters as symbols.
  A brace without a label is a prefix operator after an operand too
  (`x⏞(a+b)` braces `a+b`; `x⏞` alone still braces `x`, as `⏞x` does), and `\⏞`, `\│` are
  literal symbols. A blank fence side is followed by a second space
  (`├1(┤  a/b`), so a lone sized delimiter stays out of a following fraction;
  a sized blank side is TeX's sized null delimiter (`├1(x┤1 ` is
  `\bigl(x\bigr.`). A stacked operand grouped before a script is that base
  (`〖x┴=〗^2`), math digits go on with a script's run of letters (`x^𝐀𝟏`),
  and an empty group before a bound is an empty base (`〖〗┬b`).
- A request checkpoint outside a controlled request reads one thread-local
  flag instead of borrowing the control cell, which makes parsing and writing
  cheaper.
- A script on nothing no longer leads a closing delimiter, in every format;
  writers lead a plain group's first node, as normalization does.

- MathML round trips preserve the outer fence around a literal opening or
  closing delimiter, including sized delimiters. Explicit spacing classes on
  ASCII operators also survive a write and reread.

- UnicodeMath absorbs balanced grouping parentheses in scripts and radicals
  regardless of the distance to their closing delimiter, preserving long
  expressions on a UnicodeMath round trip.
- UnicodeMath writer diagnostics report when a symbol's spacing class cannot be
  recovered from its written glyph, such as an ordinary braced colon. They also
  report when one MathML operator token splits into multiple UnicodeMath atoms.
- **Breaking (behavior):** letters that are separate in the source stay
  separate. `convert`, `normalize_expr` and `normalize_compact_expr` joined
  neighbouring ASCII letters into one identifier, which MathML draws upright:
  `ab` became `<mi mathvariant="normal">ab</mi>` and is now
  `<mi>a</mi><mi>b</mi>`, as TeX and `from_latex(…).to_mathml()` mean it. OMML
  gets a run per letter and UnicodeMath parentheses where a row of letters is an
  operand (`(ab)/c`). Only the letters of operator names (`\varinjlim`) are
  joined. A list of more than 65,535 letters is refused as any other list of
  that length is, also where groups are opened into one.
- The argument of a function (OMML `m:func`, a MathML `mrow` after U+2061) stays
  one node through normalization: `sin⁡(2x)` written as OMML no longer has `x`
  outside the function, MathML keeps the `mrow`, and UnicodeMath writes
  `sin⁡〖2x〗`. Conversion to LaTeX writes it without a group, as before.
- OMML reader and writer: a function name in several runs (`er`, `f`) is one; what
  a name has above, below or beside it is not joined to a word.
- **Breaking (behavior):** the letters of an italic OMML run (`sty` i, or none,
  which is Word's default) are identifiers of their own; a run of `sty` p is one
  as before, and so is the name of an `m:func`.
- The OMML writer writes an identifier of several letters upright (`sty` p), as
  MathML draws `<mi>kr</mi>`; it wrote it italic. One in an italic style is
  written as an italic run, whose letters come back as identifiers of their own.
- The MathML writer spells the style on the letters of `\mathrm`
  (`<mi mathvariant="normal">`), as MathML Core has no `mathvariant` on
  `mstyle`, and that of a styled word on its `mi`, which was upright.
- The heap normalizer normalizes trees with typesetting attributes as their
  compact form. MTEF SIZE records with nothing added are read as the typesize
  records they spell out.
- `menclose` notations are read as what draws them: `top` and `bottom` as
  `\overline` and `\underline`, `left` and `right` as bars that grow with the
  content (reported), `radical` as `\sqrt`; a notation with no such node
  (`longdiv`, MathML 3's default, `phasorangle`, arrows, unknown names) keeps
  the content with a `reader_interpretation` diagnostic naming it. Only `box`,
  the four sides, and the reported `roundedbox` and `circle` are a box.
- KaTeX's `\Bbb`, `\frak`, `\bold`, `\AA`, `\space`, `\lparen`, `\Doteq`,
  `\backsimeq`, `\backepsilon` and some more names are known commands.
- Bare delimiters (`f(\frac ab)`, `\{x\}`, `\uparrow`) keep their size in
  MathML (`stretchy="false"`), as in TeX; the bars of `|x|` are ordinary
  symbols (`<mi>|</mi>`, as KaTeX writes them) instead of two opening fences
  (readers without TeX's classes, Word and MathJax among them, take them for
  identifiers),
  and `/`, arrows and large operators lose attributes that are the operator
  dictionary's defaults. `/` is an ordinary symbol, as in TeX, so `a/b` has no
  space around it in SVG and PNG.
- MathML output spells TeX's classes: ordinary symbols that MathML spaces as
  operators are `<mi>` (`\infty`, `\partial`, `\%`, `.`), function names are
  `<mi>sin</mi>` with TeX's thin space as margins, and names with movable limits
  have it as operator space. The MathML reader reads the `<mi>` and `<mo>`
  spellings, KaTeX's and MathJax's, alike: `<mi>sin</mi>` is a function (it was
  the letters s, i, n), `<mi>∞</mi>` the symbol. U+2061 is an application, which
  TeX's `\sin 2x` does not say: it is kept from MathML and OMML and not written
  for LaTeX's functions. A name without a LaTeX command is
  `<mi data-mathema-operator="name">`.
- A colon is a relation in LaTeX, MathML and OMML input, as in TeX, and
  `\colon` stays punctuation, with amsmath's 2mu and 6mu, in MathML and LaTeX
  output (it was written `:`). `\minuso` is a binary operator. Adjacent
  relations (`:=`) have no space between them in MathML.
- `\mathrm{d}` is `<mi mathvariant="normal">d</mi>` in MathML, and letters in a
  longer `\mathrm` carry the variant, which MathML Core ignores on `<mstyle>`.
- `\iff`, `\implies` and `\impliedby` have their `\;` on each side (`\iff` is
  read as `\;\Longleftrightarrow\;`); `\bmod` is a binary operator and is
  written back as such; `\pmod`, `\pod` and `\mod` are spaced as in amsmath and
  `\pod{n}` no longer gains a "mod"; the comma of `1{,}000` is ordinary.
- Greek capitals from TeX (`\Gamma`) are upright in MathML
  (`mathvariant="normal"`) and OMML (`m:sty p`), as in TeX, KaTeX and MathJax;
  a lone `<mi>Γ</mi>`, which MathML draws italic, an OMML run of `m:sty i`
  and MTEF's italic style of capitals are read as `\varGamma`. An OMML run
  without `m:sty` keeps its capitals upright, as Word draws them.
  `\mathit{\Gamma}` is italic in SVG, PNG and UnicodeMath.
- `\smash` is visible in MathML and UnicodeMath (it was written as a phantom),
  `\hphantom` and `\vphantom` lose the other dimension in MathML
  (`<mpadded>`, as MathJax and KaTeX write it), and `\rule` has its ink
  (`mathbackground`) and reads back as a rule. UnicodeMath's horizontal
  phantom is `⬄` (U+2B04), as in UTN #28; `⬌`, which was written for it, is
  the note's horizontal smash.
- A bracket after `\\` and a space is content in amsmath's environments
  (`\begin{matrix} a \\ [b] \end{matrix}`), as in TeX; it was dropped. In
  `array`, where LaTeX skips the space, only a length is the row spacing, and
  `\cr` takes no bracket.
- SVG, PNG, JPEG and the render geometry size the canvas by the ink, so a
  smashed `\smash{-}` or `\smash[b]{g}` at the edge is no longer clipped away;
  the box metrics used for layout are unchanged.
- MathML `<mpadded>` follows MathML 3: an unsigned value sets a dimension and
  a signed one (even `+0em`) changes it. A smashed or raised rule, ours or
  KaTeX's and MathJax's, reads back as the rule; `width` and `lspace` padding
  becomes space, kerns in points and in ems kept apart so the box is the same
  at every size, a rule's width shrinking in ems at most to zero and an
  unsigned negative width read as zero, with a diagnostic; any other
  attribute that cannot be kept (a decrement of unknown width or in points,
  a width set in points, `mathcolor`, `mathbackground`, `style`) is named in
  a diagnostic.
- `menclose` horizontal and vertical strikes are written to LaTeX as the
  diagonal `\cancel` with a writer diagnostic (LaTeX's cancel package, KaTeX
  and MathJax have no straight strike); `roundedbox circle` reports each
  notation. Past the reader's 100 interpretations, a summary counts the ones
  not listed, by kind.
- Authored MathML operator properties are kept: `stretchy="true"` brackets
  are paired as growing fences; any other operator its author made stretchy
  (an unpaired bracket, a bar, a slash, an arrow, a large operator, also with
  scripts) keeps the stretch as the new `NodeAttrs::stretchy`, which MathML
  writes back as `<mo stretchy="true">`, and a reader diagnostic says the
  other formats give it its natural size. A separator `|` in a fence of bars
  stays content, and a sign only a package names (mathtools' `≔`) has that
  package's class. A
  zero-spaced `:` stays ordinary, one with other authored spaces keeps them
  as spaces, and `<mi>∣</mi>` and `<mi>∥</mi>` keep their code points,
  upright too.
- `\mod` takes its argument as amsmath does, unbraced: `\mod{a+b}^2` puts the
  exponent on `b`, `\mod{{a+b}}^2` on `a+b`, and `\pmod{n}^2` on the closing
  parenthesis.
- UnicodeMath's horizontal smash `⬌` (U+2B0C) reads as its operand with a
  diagnostic; it was an unknown character.
- A replaced character (U+FFFD from `\char65535`) is the same element on every
  read, and writers produce output that reads back as itself in more cases:
  unlisted large operators carry `largeop`, empty rows add no braces or
  spaces, and UnicodeMath puts no separator after an opening bracket.
- The scripts of `\underbrace`, `\overbrace`, `\underbracket` and
  `\overbracket` are their labels in every format (`munder`, `m:limLow`, LaTeX
  `\underbrace{x}_n`, MTEF brace templates); they were subscripts of a group,
  `{\underbrace{x}}_n`, which TeX and KaTeX set beside the brace. A label on
  the other side is written `\overset{n}{\underbrace{x}}`. The scripts of a
  braced `{\underbrace{x}}` are now set beside it.
- A brace, overline or underline over `\mathop{…}` keeps its command, and a
  lone `⏞`/`⏟` over or under something is written `\overbrace`/`\underbrace`.
- Rendering: an operator without an operand has no thin space after it.
- A `/` is an ordinary symbol and a `:` a relation, as in TeX and KaTeX, in
  every reader; they were a binary operator and an ordinary symbol. `a/b` is
  written without a space, an ordinary colon `{:}` and a punctuation one `\colon`.
- Rendering: `{…}`, `\frac`, `\boxed` and accents are ordinary atoms and the dots
  on the line inner ones, spaces do not hide the atoms on their sides from each
  other, what follows a big operator is spaced against its operand, `\middle`
  has no space around it, `\colon` has amsmath's, `!` and `?` close,
  `\underbrace` and its like are operators, and a binary operator at the end of a
  list or before a relation or a closing is ordinary.
- Rendering: scripts are drawn with the script designs of Latin Modern Math (OpenType
  `ssty`), in the sizes and widths of XeTeX; TeX's space after scripts and beside
  fractions does not shrink in scripts.
- Rendering: fractions in text are spaced as scripts are, without spaces around
  operators and relations.
- Rendering: the invisible operators U+2061 to U+2064 take no space, so a function
  applied to a parenthesis has none.
- Rendering: labels of `\overset`, `\underset`, `\stackrel` and the arrows are as far
  away as TeX's, with its space outside of them.
- LaTeX: a relation, binary operator or punctuation in braces among other symbols
  (`1{,}000`, `a{=}b`) stays an ordinary atom, without spaces; the output spells it
  `\mathord{=}`.
- Rendering: a displayed large operator is the font's variant at the size of the text;
  it was scaled up to 1.6 or 2 times, wider than its box, and an operator in text
  larger than 1.2 used it too.
- Rendering: the box of `\sum` and the other displayed operators is that of the drawn
  glyph, so their limits are as close as TeX sets them with the font; scripts at
  their side stay where pdfTeX puts them.
- Rendering: the delimiters of `\binom` and `\genfrac` have TeX's two sizes and do not
  grow with what is inside.
- LaTeX: `\pod{6}` is `(6)`; it was read as `\pmod{6}`.
- Rendering: the left-aligned columns of `aligned`, `align`, `split` and the like
  start with an ordinary atom, as in amsmath: `a &= b` has a space before `=`.
- Rendering: an arrow or equals sign is drawn at its natural width under or over
  a label that fits (`\overset{!}{=}`, `\xrightarrow{f}`), not 2.25em wide; an
  equals sign under one up to twice as wide (`\overset{\text{def}}{=}`).
  Angle brackets past the largest glyph are that glyph.
- Rendering: `\boxed`, `\fbox`, `\colorbox` and `\fcolorbox` have the padding of
  TeX (3pt, and 0.4pt of frame, drawn inside the box), not 1pt, and a
  `\colorbox` or cell colour has no frame.
- Rendering: the delimiters of `\left…\right`, `\binom` and matrices and the
  radical sign are the font's glyphs at their own size, as TeX takes them, not
  the next ones scaled to fit; there is no padding inside the delimiters, a null
  one has its space, and matrix columns are 1em apart. A superscript in a
  cramped style (`\sqrt{x^2}`) is as low as in TeX.
- Rendering: a letter's box includes its italic correction, as in TeX, so `T)`,
  `f_1` and `\frac{V}{Y}` no longer collide. A superscript (primes too) follows
  the correction, a subscript does not, and that of an integral sits under its
  slope. Advances are those of the drawn Latin Modern Math glyph (most Greek
  letters, `\infty`, `\forall`, the dots and the integrals were too narrow), and
  an accent is centred on the font's attachment point (`\hat d`, `\vec V_1`) and
  as narrow over a wide letter. The bar of a fraction is inside its null
  delimiters.
- `\textcolor{red}{\sum}`, `\colorbox` and `\fcolorbox` with just an operator
  in braces are read like the operator token (`\textcolor{red}\sum`).
- LaTeX output spells more combining accents as commands (`\overline`,
  `\underline`, `\overleftarrow`, `\overrightharpoon`, …), and the rest of
  U+0300–U+036F by code (`\overset{\char779 }{a}`), which KaTeX accepts. The
  UnicodeMath reader sets the marks that belong below (U+0323, U+0327, U+0331,
  …) below, and the OMML reader reads them back.
- UnicodeMath: the label of `\overbracket{x}^n` is written `〖x┴⎴〗┴n`, and the
  reader accepts quoted text as a script or bound (`x_"max"`).
- An operator token in a fence is written with its body, as in a row.
- `\sideset{_1}{}\sum x` and other operators with leading scripts are written
  with an empty operand, `{{}_{1}\sum}{}x`, where the next node would be read as
  theirs.
- `{\sum}x` is read as the ordinary atom braces make (`\mathord{\sum}x`), without
  the space an operator has.
- UnicodeMath groups an accented base under a bracket or accent
  (`〖x┴⎴〗┴⎴`).
- Normalization reaches every nesting level the depth limit accepts; converted
  output of deep tables and proofs no longer changes on a second pass, where the
  reader takes it back (nearly 64 nested tables are at its limit). `normalize_expr`
  also drops zero-width spaces.
- Text with many style groups is read in linear time.
- A character other than ASCII after `@` in `CD` no longer panics.
- Deeply nested tables and scripts of sizing commands are refused before they
  overflow the stack.
- LaTeX output keeps a script without a base before a literal closing
  delimiter where it is (``\left/ {}^{\prime} \middle. \mathclose{\char`\~}
  \right.``), and dropped or empty text in a text box no longer splits or loses
  what is around it.
- An empty `array` preamble is read as the preamble, so a rule after it
  (`\begin{array}{}\hline …`) is kept; it was read as the first cell.
- A sizing command before something that is no delimiter (`\big\alpha`) leaves
  it in its own size in every output, as TeX does; LaTeX output already did.
- Scripts on both sides of a `\middle` delimiter stay beside it
  (`\left( {}_{a} \middle| {}_{b} \right)`); they moved the delimiter into a
  group, where TeX rejects it.
- In a text box, text in one face around dropped characters is written as one,
  and a combining mark no longer joins a math shift or brace of inline math.
- A space after `\reflectbox{…}` or `\verb|…|` in a text box is kept, as in TeX.
- LaTeX output of a lone combining mark set over or under something that is no
  accent (`\xrightarrow{…}`), of `\sideset` without an operator, of
  `\overset{}{\mathop{…}}` and of scripts beside `\mathop{\max}` reads back as
  written.
- `normalize_expr` flattens groups in the content of a fence, as the compact
  normalizer does. It keeps `\idotsint` in one piece, and a `\middle` below
  the fence's own list becomes the symbol it names.
- A chain of commands that take each other without braces (`\hat\hat…`,
  `\big\big…`, `\sum\sum…`) has a depth limit in the reader; a long one
  overflowed the stack.
- MTEF 2 to 4 do not record the full size of an equation: sizes in points are
  kept and drawn relative to an assumed 12 pt.
- Rendering: a leading script is placed by its nucleus alone, as TeX sets
  `{}_a t_b`; trailing scripts pushed it further down or up.
- MTEF 5 reader: the bold and italic an equation's preferences define for the
  text, function, variable, Greek, symbol, number and first user styles are
  read, as the pictures of equations draw them: `\mathbf{x}`, `\boldsymbol{x}`,
  `\mathrm{x}`, `\textbf{…}`, `\mathbf{\sin}`, `\mathbf{12}`, `\boldsymbol{+}`.
  Function names with limits and other symbols stay plain. The MTEF 5 writer
  defines bold or italic text, function names and upper-case Greek where all of
  an equation have it (punctuation, in the Function style otherwise, then has a
  font of its own), and reports a loss otherwise; it had written them plain,
  function names without a word.
- MTEF reader and writer: digits, and the symbols `+ - = < > ( ) [ ] / , . : ; ! * | %`,
  in a bold explicit font are bold (`\mathbf{1}`, `\boldsymbol{+}`), as the
  pictures of equations draw them. MTEF is written so for `\mathbf` around a
  number of several digits and for `\boldsymbol` around these symbols.
- MTEF writer: smashed content (`\smash`, `\smash[b]`, `\smash[t]`) is written,
  with an `Info` diagnostic that its height is not kept; it was dropped. A
  dropped `\vphantom`, which draws nothing, is an `Info` and no longer a warning.
- MTEF 2 and 3 reader: bold and italic of explicit fonts were read the wrong way
  round. The description of MTEF 3 has the two bits swapped; the pictures stored
  with equations show it (`docs/mtef-legacy.md`). MTEF 4 and 5 are unchanged, and
  so is MTEF 3 this crate wrote, which has only upright and bold italic fonts.
- MTEF reader and writer: rewriting settles after one pass in more equations.
  A limit template without limits, and coloured parts of a template, join
  their line; a prime belongs to the nucleus in its colour whatever the colours
  of the scripts between (`x_a'` with a black `a`); an embellished prime is the
  glyph and as many primes; leading scripts of nothing are scripts on nothing.
  Trees as read, before normalization, have fewer zero spaces and groups.
- MTEF reader: leading scripts and scripts on scripts in other colours keep
  them; primes drawn by many templates are joined in linear time.
- MTEF writer: `'s` before a letter is written with a zero space that keeps the
  apostrophe.
- Pure OMML: colors are dropped before runs are joined, by `convert` and
  `ConvertResult` alike, so text and numbers that only a color kept apart are
  one run, as they read back: neighbouring digit groups told apart only by
  their colors become one number (`16`, `10`, `16` are written `161016`).
  WordprocessingML and DrawingML output keeps the colors and keeps them apart.
- MTEF writer: stretchy bar accents over several letters no longer warn as
  narrow accents, and MTEF 5 writes a strike under an accent in its own
  direction.
- The MTEF writer writes an accent on one styled letter (`\tilde{\mathbf A}`,
  also over `\mathfrak`, `\mathcal` capitals and `\boldsymbol`) or on a struck
  letter as the character's embellishment, as on a plain letter; it came back
  as the wide accent in MTEF 5 and as a limit in MTEF 3, mostly silently. A
  narrow accent over more than one character, which MTEF has only as a wide
  one, is now a reported loss.
- Rewriting MTEF settles after one pass in more cases: an INTOP or SUMOP
  template without limits is read as loose items of its line (so a prime it
  draws is the prime of what precedes it), slots that hold only a zero space
  are empty, and a lone point after a number is kept apart from the digits
  after it. MTEF 5 colour is no longer lost on a base with both leading and
  trailing scripts.
  A prime or script after such a template is its last item's, a prime is not
  the script of an empty leading script, a zero space before it does not come
  between, and scripts on nothing lead the first item of a coloured run. Trees
  nested too deeply for normalization, and some scripts on nothing next to
  another colour, can still take a second pass.
  Near the depth limit, the MTEF writer refuses a tree whose reading could
  not be written again.
- The MTEF reader accepts more real MathType output in `Strictness::Strict`:
  the short buffer slack after the final END of an `Equation Native` stream
  (an error before; unless it decodes as equation content), MTEF 5 tab stops
  written without a RULER tag, and Spacing-style characters written as bare
  codes. In Lenient mode that slack is now an Info diagnostic instead of a
  Warning.
- The MTEF reader reads Fraktur letters and script capitals in Euclid Fraktur
  and Euclid Math One, and Adobe's private-use Symbol pieces, as what they
  are (kept as private-use characters with a warning before). The MTEF 5
  writer writes `\mathfrak` letters and `\mathcal` capitals in those fonts
  (written as plain variables before); small script letters and MTEF 3 stay
  a reported loss.
- In MTEF, leading scripts stay outside the trailing scripts of the same base
  (`{}_a b_c`), and limits that draw nothing are dropped at once, with a
  writer warning, instead of one nesting level per write.
- MTEF labelled double arrows (`⇌`, `⇄`) keep both arrows; the reader kept
  only the first. Rewriting MTEF no longer adds zero-width spaces before some
  leading scripts.

- UnicodeMath: a bar pair, bra, ket or `⟨⟩ ⌈⌉ ⌊⌋` group is a whole operand
  (`|x|/|y|`, `√|x|`, `x_|a|`, `∑|a+b|/c`); a bar that pairs with nothing is
  a delimiter (`P(A|B/C)` is `A|\frac{B}{C}`); Unicode script characters are
  scripts (`x²`, `a₁`, `10⁻³`), `'` is a prime, U+2061 binds a function's
  argument, `½` is an operand, `√abc` takes the whole operand, and a point that is
  not a decimal point is punctuation (`a.b`). `x_(a)b`
  no longer takes `b` into the subscript. `■(@)` keeps an empty last row.
- MathML: the leading scripts of a big operator are on the operator, not on
  its operand.
- UnicodeMath: every math character has its Unicode math class where no
  LaTeX command gives one (`a≉b/c` is `a≉\frac{b}{c}`); `\not` writes the
  struck character (`≉`, `≐̸`); fence content is separated like any list
  (`\left(a\frac{b}{c}\right)` read back as `(\frac{ab}{c})`); `|` and `‖`
  open, close, divide or are script bases by UTN 28 section 3.1 (`|x/y|` is
  `|\frac{x}{y}|`), and `|ψ⟩` and `⟨ψ|` are kets and bras; wide accents are
  written as combining marks in every context; `√(n&x)` no longer turns what follows into
  text, and `∜x` is read.

- **Security:** LaTeX output writes a color argument only for text that is a
  color (a name, `#hex`, an xcolor expression). `\colorbox{\input{a}}{x}` was
  written back verbatim.
- **Security:** `UndefinedCommands::Keep` no longer writes any engine primitive
  (except those that only typeset in place), any kernel command that defines,
  hooks, loads or ends something, `\begin` and `\end`, or more package
  commands live. It is still not a sandbox.
- **Breaking (behavior):** a color that is none is dropped from LaTeX output: a
  `\textcolor` or a box that only had that background becomes its content.
  Braced names (`\colorbox{{red}}{x}`) count as none. The other formats keep
  such colors: normalization no longer drops `#f00`, `#rrggbbaa`, `hsl(…%)`, ….
  `LatexWriter::write*` given an expression directly writes such a node as the
  atom `\mathord{…}`.
- **Breaking (behavior):** `\verb` is written as `\texttt` with character codes,
  since it is unsafe in an argument.
- **Breaking (behavior):** characters that are LaTeX syntax are escaped
  everywhere in LaTeX output (large operators, numbers, delimiters, names).
  Control characters in text and function names are dropped, and
  `ConvertResult::to_latex_with_diagnostics` reports them. A raw backtick in
  LaTeX math is the opening quote `‘`, as in TeX and KaTeX, and a raw `"` is
  read and written as itself (under babel's german, where `"` is active, use
  `\shorthandoff{"}`).
- **Breaking (behavior):** `\hbar`, `\hslash`, `\ell`, `\Re`, `\Im`, the
  Hebrew letters, `\imath`, `\jmath` and `\eth` are identifiers (MathML
  `<mi>`, as KaTeX and MathJax write them) instead of ordinary symbols.
- **Breaking (behavior):** MTEF equations convert more faithfully. Each
  variable-style letter is its own identifier (`dt` was one upright `<mi>`);
  decimals are one number; the ASCII hyphen, tilde, apostrophe and backslash
  become `−`, `∼`, a prime and `∖` outside text; empty scripts and limits are
  dropped; a leading script with nothing to lead becomes a script of the item
  before it, also before a fence template or function name. Colours (MTEF 5) and dashed partition lines are read and
  written; dotted lines are read as dashed. Colours are kept as they are:
  equations from dark slides may be pure white, which is invisible on a white
  page. OMML output drops colour by default, as before, with a diagnostic;
  `OmmlRunProperties` keeps it on text runs. The diagnostic about colour
  moved from reading to the writers that drop it. An apostrophe before a lone
  `s` (`ν_e's`) stays an apostrophe; the hyphen of a compound typed as math
  (`S-wave`) is read as a minus sign.
- The MTEF writer reports identifiers of several characters (MathML
  `<mi>rate</mi>`), which it writes as separate variables, and `convert` no
  longer joins letters (`dx`) on the way to MTEF. OMML output reports colour
  it drops from delimiters, operators, rules and accents.
- MathML `<mo>` holding one of those letter-like symbols (`<mo>ℜ</mo>`) is
  read as the letter.
- The LaTeX writer no longer braces a font command that carries a script
  (`\mathbf{F}_{x}`).

- **Breaking (behavior):** the UnicodeMath reader follows more of Unicode
  Technical Note 28. A script operand is the whole run of letters and
  digits (section 2.2): `a_ij` is `a_{ij}` (was `a_i j`) and `x^2y` is
  `x^{2y}`, ending at a function name (`x^2sin x` is `x^{2}\sin x`, and
  `x_max` is `x_{\max}`); a sign starts one (appendix A `soperand`): `e^-x` is
  `e^{-x}` (was `e^{-}x`) and `x^-1` is `x^{-1}`. `·` (U+00B7), `•` and
  `*` are binary operators (table 3.1), so `a·b/c` and `a*b/c` no longer
  fall back to text. `/` before an operator negates it (section 4.1):
  `a/=b` is `a≠b`, `a/∈B` is `a∉B` (was a fraction). In an n-aryand a
  function name takes its argument after a space (section 3.5): `∑ log k`
  sums `log k` (was `log`), and a space before the differential ⅆ does
  not end an integrand (`∫ sin x ⅆx`). The space characters of section
  3.16 (U+2009, U+2005, U+2003, …) are kept as spaces everywhere (they were
  dropped outside brackets, so `x`, U+2009, `dx` read as the word `xdx`). The
  UnicodeMath writer writes such script operands without parentheses
  (`a_ij`, `e^-x`), writes LaTeX spaces with the character of their width
  (`\;` is U+2005, `\:` U+205F; the negative `\!` is the zero-width space
  U+200B, read back as an empty atom), keeps a sign-only script apart from
  an operand after it (`x^- y`), and breaks a word that would read as a
  function name (`i nf`). A script run goes on through a span of letters
  that only ends in a function name (`x_kmax`, `x_max1`). The minus
  sign U+2212 is a binary operator, as `-` is: `a−b/c` is `a-\frac{b}{c}`
  (was `\frac{a-b}{c}`, which LaTeX `a-\frac{b}{c}` became). Every
  operator, relation, arrow and delimiter a LaTeX command spells has its
  class (`a≲b/c` was `(a≲b)/c`, `⟹` was text). Accents and
  scripts on words, fractions, scripted atoms and n-ary operators group
  them, and a script that is a radical or is parenthesized is written in
  parentheses.

- **Breaking:** the public AST enums `CompactNode`, `ColumnAlign`,
  `FractionKind`, `StrokeKind`, `PhantomKind`, `SpaceBasis`, `MatrixKind`,
  `TextStyle` and `SymbolKind` and the structs `MathExpr` and `CompactExpr`
  are now `#[non_exhaustive]`, so later releases can add variants to these
  enums and fields to these structs. Code outside the crate must add a
  wildcard arm (`_ => …`) to a `match` on these enums, and build
  `MathExpr` / `CompactExpr` with their constructors (`MathExpr::new`,
  `MathExpr::inline`, `MathExpr::block`, `CompactExpr::new`,
  `CompactExpr::from_math_expr`) instead of a struct literal; their fields
  stay public to read, and a struct pattern needs `..`. The fields of each
  variant, `FencedItem`, `OperatorAttr`, `OperatorNameForm`,
  `MathAtomType`, `LimitStyle`, `DisplayStyle` and `AccentPosition` stay
  exhaustive: a change to them is still breaking.
- **Breaking (behavior):** `MathNode` has two new variants,
  `MathNode::SizeSwitch(u8)` (`\tiny` … `\Huge`, MathML `mathsize`) and
  `MathNode::LineBreak` (`\\`, `<mspace linebreak="newline"/>`).
  `ConvertResult::expr()`, `into_expr()` and serde output now carry them
  where they produced an empty `Row` and a zero-width `Space` before, so
  the heap AST no longer loses text sizes and line breaks
  (`CompactExpr::from_math_expr` and `to_math_expr` convert them both
  ways).
- **Breaking (behavior):** `\above` and `\abovewithdelims` need a
  dimension, as in TeX ("Missing number") and MathJax ("Missing
  dimension"): `{a \above b}` is now an error under `Strictness::Strict`
  ("missing dimension after \above"); `Strictness::Lenient` warns and draws
  the default rule. As in KaTeX and MathJax the dimension may be braced
  (`\above{1pt}`); a number without a unit (`\above 1`) is an error like
  TeX's "Illegal unit of measure" (lenient: read as points). A length
  register named like one (`\fboxrule`, `\arrayrulewidth`, `\jot`, …) is a
  dimension: drawn at the default thickness with a warning, where it was
  left in the denominator; a structural command (`\end`, `\right`, `\\`)
  never is. A missing `\…withdelims` delimiter is a specific strict error
  ("missing delimiter after \overwithdelims"); lenient, it is the null
  delimiter, as TeX inserts `.`. An infix fraction command where one atom
  is required (`x^\over y`, `\sqrt\over`, `\frac\over b`) is a strict error
  ("misplaced \over") and a lenient warning; it was dropped silently. This
  follows TeX: KaTeX accepts `\frac\over b`, reading its argument as a
  group.
- **Breaking (behavior):** a second infix fraction command in one list
  (`a \over b \over c`) is a strict error ("ambiguous \over after \over:
  you need another { and }"), as in TeX and KaTeX. Lenient warns and, as
  before, lets it divide the denominator (`\frac{a}{\frac{b}{c}}`).
- **Breaking (behavior):** a second infix fraction command after a
  `\color` switch read inside another is now also that error
  (`\color{red} a \over b \color{blue} c \over d`, or one on each side
  of a `\middle`), as in TeX and KaTeX; it was accepted silently as a
  nested fraction.

- **Breaking (behavior):** the LaTeX reader takes exactly one TeX token or
  one brace group as a script argument, as TeX, KaTeX and MathJax do. A
  number is no longer one token: `x^22` now reads as `x^{2}2` (was
  `x^{22}`) and `x^2.5` as `x^{2}.5` (was `x^{2.5}`); in MathML `x^22` is
  `<msup><mi>x</mi><mn>2</mn></msup><mn>2</mn>`. This applies to every
  script argument: after `^`/`_`, after primes (`x'^22`), on `\limits`
  operators (`\sum_10^20` is `\sum_{1}` with body `0^{2}`, then `0`), in
  `\sideset` groups and prescripts. A control sequence is one token
  together with the arguments it reads (`x^\frac12` is
  `x^{\frac{1}{2}}`, `x^\alpha\beta` is `x^{\alpha}\beta`). Write the
  braced form (`x^{22}`) for the whole number. `Strictness::Strict` still
  accepts `x^22` (it is valid TeX); `Strictness::Lenient` adds a warning
  such as "only the first digit `2` is the superscript; write `^{22}` to
  raise the whole number" (at most 100, then a summary). A `\sideset`
  group may hold material after its scripts: as in amsmath,
  `\sideset{_12}{}\sum` is prescript `1`, then `2`, then the operator, and
  the right group's leftover follows the operator (`\sideset{_a b}{}\sum`,
  rejected before, now reads the same way). The mhchem and siunitx
  rewrites brace the scripts they generate (`\ce{C6H12O6}`,
  `\SI{3}{m^{22}}` are unchanged), and `\pu` now braces a `^(-?\d+)`
  exponent as mhchem does: `\pu{123 m^22}` keeps `m^{22}`, and
  `\pu{kJ mol^-1}` reads as `mol^{-1}` (it was `mol^{-}1`).

- **Breaking (behavior):** a script after an explicit empty group keeps that
  group as its base, as in TeX, KaTeX and MathJax. `x{}_1` is x followed by an
  empty atom carrying the subscript; normalization attached a trailing one to
  the node before it and the LaTeX writer wrote every such script onto the
  node before it, so `x{}_1`, `x{}^2`, `x{}'` and `x {}_1^2` became `x_{1}`,
  `x^{2}`, `x^{\prime}` and `x_{1}^{2}` in every format and in layout (also
  `x\sideset{_1 {}_2}{}\sum`, whose `_1` moved onto x). They are now written
  `x{}_{1}`, and so on; MathML keeps `<mi>x</mi><msub><mrow></mrow><mn>1</mn></msub>`.
  A script after white space (`x '`) still attaches to the atom before it,
  as in TeX, and an empty-base script before a node (`{}_1 x`) is still its
  leading script. After a big operator or a function name the empty group
  is an atom of its own too, as in TeX: `\lim{}_x`, `\max{}^2` and
  `\operatorname{f}{}_1` keep their empty base (`\lim{}_{x}`; pdfLaTeX sets
  it 19.57pt wide, `\lim_x` 13.89pt) in every format and in layout, and so
  do MathML `<mo>lim</mo><msub><mrow/>…</msub>` and an OMML `m:sSub` with an
  empty base after a function name, which are drawn that way; they were made
  the operator's limit. So MathML `<mo>∫</mo><msub><mrow/><mi>C</mi></msub>`,
  as some converters write `\int_C`, is no longer read as `\int_C`: it is
  `\int {}_{C}`, a subscript on an empty base after the integral sign, as
  MathML Core draws it. Write `<msub><mo>∫</mo><mi>C</mi></msub>` for a
  limit. The OMML reader no longer marks such a function name `\nolimits`. `\relax`, `\nonumber` and `\notag`, which add
  nothing to TeX's list, are skipped before a script: `\lim\relax_x` is
  `\lim_x`, `\int\relax_a^b` is `\int_a^b` and `a\relax_b` is `a_b`. The
  UnicodeMath writer spells an empty base as the empty
  invisible group `〖〗` (it wrote `()`, which reads back as visible
  parentheses), and the reader reads `x〖〗_1` back as `x{}_1`.

- `\big`, `\Big`, `\bigg` and `\Bigg` delimiters render with the OpenType
  MATH table's pre-designed size variants (or an extensible assembly) at TeX's
  1.2/1.8/2.4/3.0 em instead of a scaled base glyph, centred on the math axis,
  and stay text-size inside scripts as in TeX and KaTeX. **Breaking:** the
  public `render::layout::BoxKind::Delimiter` gains a `scale` field (the font
  size its glyph is chosen at), so exhaustive pattern matches on it must add
  `..` or the field.

- An undefined LaTeX control sequence is kept as itself instead of becoming
  identifier letters that merge with what follows (`\foo x` used to give
  `foox`). It is the new `MathNode::UndefinedCommand` (and
  `CompactNode::UndefinedCommand`), holding its spelling and the brace groups
  written directly after it, which may be its arguments (`\foo{a}{}`).
  Like KaTeX with `throwOnError: false` it renders upright in KaTeX's error
  colour (`#cc0000`); LaTeX output spells it as inert text by default (see
  below), MathML writes MathJax's
  `<merror><mtext>\foo</mtext><mrow>a</mrow>…</merror>`, which the MathML
  reader reads back, and OMML, UnicodeMath (arguments in parentheses) and
  MTEF write it as text. Each
  name is reported once as an `undefined control sequence \foo` warning, in
  strict and lenient mode alike (the first 100 names, then one summary).
  `\right`, `\end`, `\multicolumn`, `\cellcolor`, `\rowcolor` and
  `\columncolor` outside their context are reported as misplaced and written
  in braces. Text mode (`\text{\foo}`) is unchanged, and a builtin macro met
  where the preprocessor did not run (inside some rewritten `\ce` text) keeps
  its identifier spelling with a `control sequence \tr is not expanded here`
  warning. `CompactNode` gains a variant, so code matching it exhaustively
  needs an arm.
- LaTeX output never contains an unknown command as live LaTeX by default.
  With the default `Config::undefined_commands` (`UndefinedCommands::Escape`)
  the LaTeX writer spells an undefined command as visible, inert text with
  its groups as literal braces, `\mathord{\text{\textbackslash{}foo}\{a\}}`,
  which reads back stably (before, it was the identifier letters `fooa`).
  `Config::with_undefined_commands(UndefinedCommands::Keep)` writes it back
  live (`\foo{a}`); that mode is best effort and not safe for untrusted
  input compiled with file, Lua or shell access. In both modes, as defence
  in depth only, a fixed list of dangerous primitives (`\input`,
  `\write`, `\immediate`, `\catcode`, `\usepackage`, `\directlua`,
  `\lstinputlisting`, the `\def`/`\let` family and others; see
  `ast::undefined`) is never written live: it is spelled like the default
  inert text in both modes (`\mathord{\text{\textbackslash{}input}\{x\}}`)
  and reported with a `control sequence \input is not allowed and was kept
  as text` warning. The MathML reader
  reads `<merror><mtext>\foo</mtext>…` as an undefined command only for a
  name the LaTeX reader itself keeps as undefined, and the writers write a
  node built through the API or serde with any other name as text. The AST
  node, diagnostics, MathML and rendering are the same in both modes.
- A `#RRGGBB` colour in `\textcolor`/`\color` is stored in lower case, the way
  its `\textcolor[HTML]{…}` spelling reads back, so it round-trips stably.

- LaTeX script arguments reuse canonical token grouping for mapped Unicode
  symbols, keeping preferred control words such as `\Re` stable across writes.

- CLI parsing keeps LaTeX source whitespace intact, including a trailing `\ `
  control-space command, while retaining trimming for other input formats.

- SVG and raster rendering reject non-finite or non-positive `font_size_px`
  values; raster rendering applies the same validation to its `scale` factor.

- MTEF writer rewritten to follow `MTEFv5.md` and `MTEFv3.md` and the layout
  MathType and Equation Editor write: header, MathType's default encoding,
  font and EQN_PREFS definitions (MTEF 5), typesize records where the size
  changes, script templates after their base, roots with the radicand before
  the index, big operators with main, lower and upper slots, the 0x10 / 0x20
  limit bits and their operator characters, fence, arrow and accent
  characters after template slots, piles and matrices, embellishments, and
  the final END. Leading scripts are written before their base, Far East
  text in the Far East text style with its font, and MT Extra font
  positions only where real files confirm them. Its output reads back in
  Strict mode; `to_mtef` still returns MTEF 5 as hex.

- **Breaking: list builders are fallible.** `AstArena::push_children`,
  `CompactExpr::from_math_expr`, `CompactParseResult::from_parse_result` and
  `normalize_compact_expr` return `Result` and refuse a node with more than
  `AstArena::MAX_CHILDREN` (65 535) children with `LimitKind::ListLength`.
  Parsers that cannot return an error where they build a list use
  `AstArena::push_children_deferred` and report it through
  `AstArena::check_limits`, which also reports `LimitKind::ArenaSize` when
  nodes, child references or string bytes would outgrow 32-bit indices.
- `from_latex_with`, `from_mathml_with`, `from_omml_with` and
  `from_unicode_math_with` now check `Config::max_depth`.
- **The OMML reader is strict.** In Strict mode malformed XML (mismatched or
  missing end tags, unclosed comments, truncated input, undeclared entities,
  duplicate attributes), unknown math elements, invalid property values and
  duplicated arguments are errors naming the element. Lenient mode skips them
  with a warning. Valid properties without an AST equivalent, including host
  run properties such as `w:sz` or `a:latin`, are dropped with an `Info`
  diagnostic naming them. Element nesting, child counts and matrix sizes are
  bounded, and the padding of short matrix rows and declared columns beyond
  the widest row are limited across the whole input in proportion to its
  length.
- **The OMML reader keeps more structure.** `m:eqArr` reads as an `Array`
  with `add_jot`: `&` alignment points in its rows become right/left
  alternating columns, rows without them a single centred column; `m:box` as a `MathAtom` (`Op` with `m:opEmu`);
  `m:nor` runs as `Text` with their whitespace; `m:func` as
  `Row[name, U+2061, argument]` (a plain `sin` run stays an operator);
  explicit `m:sty="p"` as upright `Styled`; `w:color` and DrawingML
  `a:solidFill` as color; math alphanumeric letters (as PowerPoint stores
  them) as base letters with a style. On/off properties without a value now
  mean "on", `m:phant` content is shown unless `m:show` is off (so Word's
  `\smash` stays visible), an empty `m:nary` character is refused instead of
  becoming an integral, and the `m:bar` and `m:d` defaults follow the schema.
- **The OMML writer output follows the schema.** `m:scr` precedes `m:sty`,
  `m:dPr` children are in schema order, required arguments are always
  present, `m:eqArr` (with `&` alignment points for aligned columns) and
  `m:box` are written back, `m:show` is written only to hide phantom content, operators are plain
  upright runs, text keeps its whitespace (`xml:space="preserve"`), and
  cancellations hide the box sides. Color is written only into the host run
  properties and never into `m:rPr`; without a host dialect it is reported as
  lost. Loss diagnostics now come from the writer itself.
- **`#RRGGBB` colors reach LaTeX** as `\textcolor[HTML]{RRGGBB}` instead of
  being dropped during normalization.
- **UnicodeMath matrices no longer drop content silently.** In Strict mode a
  `■(…)` matrix with content that is not an element (for example the `#` in
  `■(a#b)` or an unclosed `(`) is not read as a matrix, so the input from
  there on is kept as text, like other content the reader cannot parse.
  Lenient mode still skips such content and reports it with one warning per
  matrix (the number of skipped runs and their span), at most 32 warnings
  plus a summary. Whitespace between cells is still ignored. Matrix cells
  count towards `Config::max_nodes` as they are read, and a matrix whose
  padded rows would exceed 65 535 cells is refused with
  `LimitKind::ListLength`.
- **Invisible operators** (U+2061–U+2064) are written as zero-width
  `\\mathord{}` atoms in LaTeX and dropped in MTEF instead of being emitted
  as raw characters.

- `from_mtef` / `from_mtef_with` (hex input) now go through the binary path
  above, so they also accept `Equation Native` streams, normalize the AST and
  report `mtef_info`.
- MTEF reader rewritten to follow `MTEFv3.md` and `MTEFv5.md`: MTEF 3 and
  MTEF 5 template selectors are decoded with their own tables, script
  templates attach to the preceding item, function names become one operator,
  text and digit runs become one node, and fences, roots, big operators with
  limits (stored main, lower, upper), limit templates, matrices, piles,
  embellishments, arrows, braces, intervals, Dirac brackets, strikes and boxes
  map onto the AST. Fonts, sizes, nudges, rulers and colours are read and not
  kept.

- **The SVG compact render path uses the arena layout engine.**
  `render_to_svg_compact` (and therefore `convert(.., Svg)`) builds layout
  through the arena `LayoutBuilder` (now over a pooled, reused arena — see
  **Performance**). The `~1.25–1.77×` figure reported by the `layout` benchmark
  is **layout-only**; because SVG emit dominates end-to-end render time, the
  full-pipeline speedup is small regardless. Output is unchanged (guarded by a
  byte-equality test against the heap path).
- **Raster shares the SVG arena layout.** PNG/JPEG (`to_png()` / `to_jpeg()`,
  `render_to_image_compact`) now lay out through the same compact arena
  `LayoutBuilder` as SVG (see **Performance**), rather than a separate
  compact→heap engine. The parse/convert pipeline's compact speedups (parse
  `~1.88×`, writers `2.5–4.7×`) are unaffected and measured
  separately.

### Deprecated

- `render_to_svg` and its `_with_limits`, `_with_diagnostics`, `_compact`,
  `_compact_with_limits`, `_compact_with_diagnostics` and `_compact_arena`
  variants are the client-font text backend, although the name read as the
  default renderer. They are renamed `render_to_svg_text*`; the old names remain
  as deprecated aliases with the same output. The embedded-outline default is
  `render_to_svg_standalone*`, as used by `ConvertResult::to_svg()`.

### Fixed

- npm: the TypeScript declarations match what the package returns.
  `NodeAttrs` declares `stretchy` (set by `<mo stretchy="true">`), and the
  diagnostic code union includes `render_downscaled`. The kind, code and
  phase unions are exported as `DiagnosticKind`, `DiagnosticCode` and
  `DiagnosticPhase`, and `DisplayStyle` as a named type. `Diagnostic.span` is
  declared `span?: Span | undefined`, since every record has the key, so the
  types compile with `exactOptionalPropertyTypes`. CI now compares every
  field and variant of the declared AST, attribute, diagnostic and option
  types with the Rust source, and type-checks sample values against the
  generated declaration.
- WASM documentation: the rustdoc example initializes the module through the
  generated glue (`await wasmInit()`, then `init()` for the panic hook)
  instead of importing classes from the `.wasm` file, and the Node.js
  example installs the panic hook. AST serialization is described as building
  a JavaScript object tree without a JSON string intermediate, not as
  zero-copy.
- Losses that conversions used to make without a diagnostic are kept or
  reported. RoundTrip MathML marks a table with `\jot` row spacing
  (`aligned`, `gathered`, `cases`) with `data-mathema-jot` and a `\cfrac`
  with `data-mathema-fraction="continued"`, so both read back unchanged. MTEF
  reports row spacing it cannot write, and writes the limits of an inline
  large operator beside it, where TeX sets them, instead of above and below.
  OMML reports an `\operatorname` name that it writes as upright text, and
  UnicodeMath reports movable limits on an `munderover` operator such as `∫`.
- SVG and raster output keep the operand at the maximum accepted AST depth
  (128, counting the root as zero). Both layout engines used to replace
  nodes at that depth with empty space, so UnicodeMath with 128 pairs of
  parentheses around `x` lost the `x`. Layout now uses the AST depth check,
  which also accounts for attributes on heap nodes. Nested arrays with
  attributes or multiline cells fit the same stack budget. Attributes also
  preserve the spacing of deeply nested relations.
- Rendering an undefined LaTeX command with thousands of arguments no
  longer overflows the stack. Compact layout places the arguments side
  by side in a single horizontal box.
- Both UnicodeMath writers check the reader's 65,535-item limit per
  list, including letters in inline rows and font runs, and the cells
  added when padding a ragged matrix. A short LaTeX input with repeated
  `\SIlist` units could previously produce an unreadable list. For a
  plain outer list (ASCII letters, digits, text, blanks, `+`, `-`, `=`)
  the writer can keep existing row or font boundaries with `〖…〗`,
  provided no number or function name changes. Otherwise it returns
  `Error::LimitExceeded` with `LimitKind::ListLength`; this includes an
  operator name whose own UnicodeMath matrix syntax would exceed the
  limit. Other output whose lists all fit is unchanged. The writer
  bounds each list while writing and reads back only a list whose bound
  passes the limit, so it never reports the reader's node, depth or
  work limits. Extra delimiters count toward the normal output limit.
  Large outputs cost the same as before; small formulas cost a few
  percent more to write (about 2–5% in the Criterion UnicodeMath writer
  benchmarks). The warning about operator spacing now describes the
  risk of writing a group inline.
- A fence side that is no delimiter (`\right\&`, `\right"`, `\left@`)
  is written as an escaped symbol after `├` or `┤` (`┤\&`). Written bare
  it split a matrix cell or row, or paired with the next quote and read
  following text as math; a side that starts with a digit 0–4 is set
  apart with a blank so it is not read as a size. An undefined command
  name (API only) ending in a backslash doubles it, so it no longer
  escapes its own closing quote.
- Direct PNG and JPEG rendering under `RequestControl::scope` now charges
  the AST before layout and the resulting boxes and child references before
  diagnostics or painting, just like preparing and emitting the same image.
  Previously, a direct render could succeed with too little work left for
  layout. Raster request cancellation is checked before both passes.
- An ordinary atom of an opening or closing bar (`\mathord{\lvert}`,
  `\mathord{\rvert}`) is written `\mathord{\lvert}`. It was written as a
  group, `{\lvert}`, which the reader reads back as the bar itself where the
  group is the whole formula or argument, so `\frac{\mathord{\lvert}}{2}`
  was written `\frac{{\lvert}}{2}` and then `\frac{\lvert}{2}` (a
  `fuzz_latex_roundtrip` input). In a longer list it is now
  `a\mathord{\lvert}b` rather than `a{\lvert}b`, the same atom.
- A limit of `\intop` (or `\int\displaylimits`) that is only zero-width
  glue, such as `\intop_{\mkern0mu}` or a `\mkern` whose dimension is
  missing and is read as zero, reads as the empty limit `\intop_{}`, which
  TeX sets alike. The LaTeX writer wrote such a limit as nothing, so
  `\intop_{\mkern0mu}` was written `\intop_{}` and then `\int` (a
  `fuzz_latex_roundtrip` input, `d\intop_\mkern-\de\i`); it is now
  `\intop_{}` on every pass (`\intop_{\kern0pt}^b` is `\intop_{}^b`).
- The two rules for an empty limit (the writer's and the `\mathop` reader's)
  disagreed on `\textcolor{red}{}`, so `\ointop_{\textcolor{red}{}}` was
  written `\mathop{\oint}_{\textcolor{red}{}}` and then `\mathop{\oint}`.
  One rule now decides whether a limit draws nothing.
- A movable integral in text style (`\textstyle\intop_a^b`) is laid out
  with its limits beside the sign as TeX sets them, 10.44pt high as in
  pdfTeX, where it was 8.53pt: the under/over node was set as scripts
  without the integral's script shifts.
- An ordinary atom of a large operator's glyph under a script
  (`\char`\∲'`) is written `{\varointclockwise}^{\prime}`, the group the
  reader reads it as. It was written `{\mathord{\varointclockwise}}^{\prime}`
  and then `{\varointclockwise}^{\prime}` (a `fuzz_latex_roundtrip` input).
- MTEF: an empty script that MathType does not draw is dropped by the writer,
  as the reader drops it, so an operator's primes after an empty subscript
  (`\operatorname{f}_{}'`) are written as the prime embellishment on the
  first pass too.
- A `\middle` delimiter outside `\left…\right` (TeX's "Extra \middle",
  which the reader keeps as a symbol) whose command is of another class is
  now read as the ordinary atom it is written as: `\middle>` is
  `\mathord{\rangle}` and `\middle\bigcap` is `\mathord{\bigcap}`. It was an
  ordinary symbol that no LaTeX reads back, so after an n-ary operator
  `\int\middle>` was written `\int {\mathord{\rangle}}` and then
  `\int {\rangle}` (a `fuzz_latex_roundtrip` input), and `\int\middle\bigcap_1`
  changed the same way. MathML, OMML, UnicodeMath, MTEF and SVG now write it
  as they write `\mathord{\rangle}` (`<mrow data-mjx-texclass="ORD">`,
  `〖⟩〗`); a delimiter whose command is ordinary (`\middle|`, `\middle\|`,
  `\middle/`) is written as before.
- The OMML reader keeps a function whose name is an n-ary operator without a
  body. Word and other tools write such a name as
  `<m:fName><m:nary>…<m:e/></m:nary></m:fName>` (an empty, missing or
  blank `m:e`, which Word shows as an empty placeholder); normalization gave
  the operator the next node as its body, and that was the U+2061 between
  name and argument, so the function was lost: OMML wrote the U+2061 into the
  operator's `m:e` and the argument after the operator, and MathML read
  `<mo>∑</mo><mo>⁡</mo><mi>x</mi>`. Such an operator now has the empty body
  `{}`, as our writer writes it (`<m:e><m:box><m:e/></m:box></m:e>`) and
  LaTeX's `\sum{}⁡x` reads, so the name, U+2061 and argument stay apart. An
  operator followed by more of the name takes that as its body as before.
- UnicodeMath keeps leading scripts on an operator, a delimiter or a
  function name in their group as an n-ary operator's n-aryand. `∫〖_2,〗`
  (TeX's `\int{{}_2,}`) is one ordinary atom, but it was written bare,
  `∫ (_2),`, which reads back as the scripts on nothing for the n-aryand and
  the comma after it; `∫〖〗′sin` and `∑_i〖^n_½⟨〗` did the same (fuzz
  inputs of `fuzz_unicode_math_roundtrip`). They are now written in their
  group (`∫ 〖(_2),〗`); bare leading scripts are written bare as before.
- UnicodeMath keeps a group that ends with a script on nothing apart from
  what follows it. `〖_2 ^n〗∑_i` (TeX's `{{}_2{}^n}\sum_i`) was written
  `〖〗_2〖〗^n∑_i`, where the `^n` reads back as a leading script of the sum.
  Such a group is now written in its group before anything a script on
  nothing would lead (`〖〖〗_2〖〗^n〗∑_i`), but for a letter, digit or name
  after it in the operand of an n-ary function, which the space ending the
  n-aryand sets apart (`∫ sin x〖〗_2〖〗^n y`). An n-aryand with a group
  ending in a script on nothing is grouped, as one ending in the script is
  (`∫ 〖sin x〖〗_2〖〗^n〗 y`).
- UnicodeMath writes an apostrophe superscript as a superscript. `h^\'` was
  written `h\'`, as a prime would be (`h′`), but the escaped apostrophe reads
  back as an apostrophe beside `h`.
- UnicodeMath breaks letters before a function name so that no new name is
  made. The reader takes the function name a run of letters ends with, so
  the writer breaks such a name in letters after its first letter (the
  letters `Hmin` as `Hm in`); the letters before the break were not checked
  again, and `HliminPr` was written `Hlim in Pr`, whose `lim` reads back as a
  function. The letters are now broken as few times as leave no run ending
  in a name, in time linear in the run (`Hlimi n Pr`, `cosecoseco s`).
- UnicodeMath keeps a run of operator glyphs made one ordinary atom whose
  plain group reads back otherwise. `\mathord{\mathord{=}\partial}` (and
  `〖〖=〗∂〗`) is the one ordinary symbol `=∂`, but `〖=∂〗` reads as a
  relation spaced from `∂`, and it was written bare, `=∂`, with no loss
  reported (a fuzz input of `fuzz_unicode_math_roundtrip`). Each glyph of
  such a run that is not an ordinary symbol of its own is now written in a
  group of its own inside the run's group (`〖〖=〗∂〗`).
- UnicodeMath reads an accent after primes as a script as the last
  prime's accent, as it does after primes on their own and in parentheses.
  `x_′̂` was read as `x_′` followed by the combining hat as text, though `′̂`
  and `x_(′̂)` put the accent on the prime, so `-┬(′̂)`, written `-┬′̂`, read
  back as an accent over `-┬′` (a fuzz input of
  `fuzz_unicode_math_roundtrip`). Primes after a base (`x′̂`) still take no
  accent: the hat there is text.
- UnicodeMath breaks a letter from a letter with a script after it where
  the two make a function name. `l{n}_{n}` was written `ln_n`, which reads
  back as the function `ln` with a subscript, with no loss reported; it is
  now written `l n_n`, as a longer run of letters was already broken.
- UnicodeMath reports the loss of an n-aryand that is one ordinary run of
  operator glyphs. The reader takes a group around an n-aryand for grouping
  only, so `\prod\mathord{==}`, written `∏ 〖==〗`, read back as two
  relations with no loss reported, and no spelling reads back as the run
  there. A run whose glyphs need groups of their own is written bare, as
  before (`∫ =∂`).
- UnicodeMath keeps a prime in a run of operator glyphs made one ordinary
  atom. `〖! ′ †〗` is the one ordinary symbol `!′†`, but in `〖!′†〗` the prime
  is a superscript on `!`, and it was written bare, `!′†`, with no loss
  reported (a fuzz input of `fuzz_unicode_math_roundtrip`). A prime in such
  a run is now written in a group of its own (`〖!〖′〗〖†〗〗`).
- UnicodeMath keeps primes in a superscript whose rest is an n-ary operator
  on a space. `x'^{\int\,}` was written `x′^(∫ \u{2009})`, which reads back
  with the operator and the space in a group of their own and is written
  `x′^〖∫ \u{2009}〗` the next time; it is now written `x^(′∫ \u{2009})`,
  which reads back as it was.
- siunitx units, numbers and quantities read as siunitx v3 prints them
  with its standard settings. Every unit macro siunitx defines is known:
  `\square\metre` is m², `\hour` h, `\tonne` t, `\electronvolt` eV,
  `\kilogram` kg, `\decibel` dB, with the prefixes `\quecto` to `\quetta`,
  the binary prefixes, `\bit`, `\byte` and the abbreviations (`\km`,
  `\MHz`, `\kWh`; `\pm` is a picometre inside a unit). They printed their
  names as words before. `\per` gives a negative power, as siunitx's
  default `per-mode = power` does: `\metre\per\second` is m s⁻¹, not m/s.
  `\cubic`, `\tothe`, `\raiseto`, `\of` (a subscript), `\cancel` and
  `\highlight` work. A unit with anything but unit macros is literal, as in
  siunitx: spaces are ignored (`\si{k g}` and `\si{k \gram}` are kg, not
  k g), `.` and `~` are thin spaces, `/` stays, `^` and `_` take one token
  (`s^-1` is s⁻ then 1, as TeX reads it; write `s^{-1}`), digits are text
  (`m2` is m2), and other commands keep their meaning, so `m\cdot s` is a
  centred dot, not "cdot"; unit macros inside a group or a script are
  units too (`\si{\kilogram\per{\metre\cubed}}` is kg/m³). An unknown
  command in a unit is an undefined command with its warning, as in other
  math, not its name as text. The errors siunitx reports and recovers from
  (a prefix, power or `\per` with no unit, a part given twice, a power
  before the first unit) are warnings, in either mode (100, then a
  summary); as in siunitx, a
  prefix with no unit at all is printed (`\si{\kilo}` is k) and one after
  the last unit is dropped (`\si{\metre\kilo}` is m).
  gensymb's `\degree`, `\micro`, `\ohm`, `\celsius` and KaTeX's `\N` act
  as siunitx's unit macros inside a unit (`\si{\N}` is newtons, not ℕ).
  `\degreeCelsius` is siunitx's °C rather than ℃. A quantity of `\degree`,
  `\arcminute` or `\arcsecond` takes no space (`\qty{30}{\degree}` is 30°).
  A range is `1 to 10` with the unit on both ends (`\qtyrange{1}{10}{\metre}`
  is 1 m to 10 m); it was `1–10 m`. Numbers group a decimal part of five or
  more digits (`0.123\,456`), print a `\pm` uncertainty compactly
  (`\num{1.2\pm0.1}` is `1.2(1)`), drop a zero exponent (`1.2e0` is 1.2) and
  an explicit trailing decimal marker, read `d`/`D` exponents, read
  `\num{e3}` as 10³ (it was `×10³`), ignore spaces and braces between
  digits (`2E{3}` is 2×10³), drop leading zeros (`0822.5` is 822.5) and the
  sign of a negative zero. A `\pm` inside braces no longer splits a number.
- UnicodeMath keeps a run of operator glyphs that is one ordinary atom as
  one. `〖==〗` is TeX's `{==}`, read as one ordinary symbol (MathML
  `<mo data-mjx-texclass="ORD">==</mo>`, LaTeX `\mathord{==}`), but it was
  written bare, `==`, which reads back as two relations; `〖<=〗`, `〖:=〗`,
  `〖+-〗`, `〖!!〗` and `〖≈≈〗` did the same, with no loss reported (a fuzz
  input of `fuzz_unicode_math_roundtrip`). Such a run is now written in its
  group (`〖〖==〗〗^2` as a base, `〖〖==〗〗̂` under an accent), from
  UnicodeMath, LaTeX and MathML alike, and no longer reported as lost. A run
  that even its group does not read back as one symbol (`<mo>..</mo>`, two
  spaced punctuation marks in UnicodeMath) is written as before and reported.
- Writing UnicodeMath after an escaped backslash (`\\`) no longer takes its
  second backslash as an escape of what follows. Before a math digit
  (`x\\𝟿\\`) that stepped one byte into the digit and panicked; before
  an ASCII number it joined the next number in (`\\9 1′` read back as
  `91′`).
- The name and the argument of a function application (U+2061) no longer
  take in the text or number beside them. Normalization joins neighbouring
  texts, numbers and the letters of a name, and an application is held flat
  as `[name, U+2061, argument]`, so `\text{ab}\text{cd}⁡x` applied `abcd`,
  `12 3⁡x` applied `123`, `f⁡\text{a}\text{b}` had the argument `ab`, and
  `\SS\I⁡d` the name `\SS\I` (a fuzz input whose OMML did not settle). The
  same happened to MathML (`<mtext>ab</mtext><mtext>cd</mtext><mo>⁡</mo>`,
  `<mn>12</mn><mn>3</mn><mo>⁡</mo>`) and to OMML read from elsewhere, where a
  run before an `m:func` joined its `m:fName` and one after it its `m:e`. A
  node just before U+2061 or just after it now joins no other; runs away from
  an application still join, and a number read as one (`f⁡23`) stays one.
  In LaTeX input, digits parted only by white space (line endings too)
  beside U+2061 are one number, as TeX ignores spaces in math: `f⁡2 3`
  applies `f` to `23` and `12 3⁡x` applies `123`. A real space (`\,`, `~`,
  `\ `), a brace (`2{}3`), a second decimal point (`1.5 2.5`) or a script
  on the next digits (`2 3^n`) still parts them, and spaced digits away from
  U+2061 read and render as before. LaTeX itself has no application
  (U+2061 is written `{}`), so LaTeX and MTEF output join the parts as
  before (`\text{abcd}{}x`), and what is written converts to itself. An
  n-ary operator with no body in a function's name
  (`\int\text{}⁡\text{a}\text{b}`) is written to OMML with an empty box
  for its body, as the reader would otherwise take U+2061 for the body and
  join the argument to the name's text.
- `\intop` keeps its limits above and below in display style. TeX's `\int`
  is `\intop\nolimits`, but the reader took `\intop` for `\int`, so
  `\displaystyle\intop_a^b x` was written `\int_a^b x`, about 4pt wider in
  pdfLaTeX with the limits beside the sign. `\intop`, `\ointop` (no longer an
  undefined command) and `\displaylimits` after an integral (which was
  dropped) now read as MathML's movable `munderover`, the form MathJax gives
  `\intop`. The LaTeX writer spells that node `\intop_a^b`, which pdfLaTeX,
  KaTeX and MathJax all read so, where MathML input gave
  `\underset{a}{\overset{b}{\int}}`; other integrals, which have no such
  command in KaTeX or MathJax, are `\mathop{\oint}_a^b`,
  `\mathop{\iint}_a^b` (`\ointop`, `\iint\displaylimits` with the
  pdfLaTeX profile). OMML and MTEF, whose limits do not move, write it as
  an n-ary placed as the style at that node places it, with a diagnostic,
  where they wrote a stack around a plain integral sign. MTEF version 5
  now sets n-ary limits in script style, as version 3 did, so an integral
  in a limit is placed as a script's.
- mathtools' optional arguments of `\overbracket` and `\underbracket`
  (`\overbracket[1pt][3pt]{x}`: rule thickness and bracket height) are read.
  The first `[` was taken for the bracket's argument, so `\overbracket[1pt]{x}`
  was written `\overbracket{[}1pt]x`. The AST draws the bracket at its
  default size, so the arguments are dropped with a diagnostic; neither
  changes the width. An unclosed bracket, or one with no argument after
  it, is refused when strict, as TeX refuses it; lenient reading takes the
  `[` for the argument, as before.

- A function application (U+2061) whose name or argument writes nothing in
  OMML (`\\`, `\text{}`, `\!`, `\mbox{}`) no longer changes what is applied
  on the way through OMML. The writer wrote an empty `m:fName`, which the
  reader dropped, so the node before the function became its name (`>\\⁡;`
  gave `func(>, ;)`); it now writes an empty box there, the form of `{}`,
  and the reader reads an empty or missing `m:fName` as `{}`, as Word shows
  a placeholder for it. An empty argument is an empty box too: an empty
  `m:e` is the form of a name alone, so `a⁡` and `a⁡\\b` became
  `\operatorname*{a}`, dropping U+2061. U+2061 that ends its container is
  written as a run after its name, and a style switch between a name and
  U+2061 is passed over, as in MathML. Applications in a row (`f⁡g⁡x`) are
  written nested, as the reader reads an `m:func` before a U+2061 run, and
  U+2061 that starts a group after something has an empty box for its name
  rather than taking the node before the group. The body of a large
  operator that is empty or writes nothing (`\int\\x`, `\int\mbox{}b`) is
  an empty box where something follows the operator, which the reader then
  does not take for the body; at the end of its list it stays empty.
  Normalization pairs `{}` and a chained application with the U+2061 after
  them, and passes over a style switch, as the OMML writer does, so the
  argument after them stays one.
- The LaTeX writer writes scripts beside a horizontal brace or bracket as
  the operator it is, in `\mathop` with `\nolimits`
  (`\mathop{\overbracket{x}}\nolimits_o`), and no longer in a group
  (`{\overbracket{x}}_o`), which is an ordinary atom: it lost the
  operator's spacing, and a group around it (`K{\overbracket{x}\nolimits_o.}`)
  was dropped on the second write. KaTeX takes `\nolimits` only after an
  operator command, and pdfLaTeX sets `\mathop{\overbrace{x}}\nolimits_o`
  as the same box as `\overbrace{x}\nolimits_o`, so both LaTeX profiles
  write it so. The LaTeX reader reads `\nolimits` with a script after it on
  a brace in `\mathop` as on the brace itself, and the classifiers that
  judge spacing and grouping give the brace with scripts beside it the
  operator class. With no script, `\mathop{\overbrace{x}}\nolimits` stays
  in `\mathop` (written `\mathop{\overbrace{x}}`): KaTeX sets a bare brace
  as an inner atom, not with the operator's spacing.
- The MathML reader reads the thin spaces the writer gives an operator name
  of a colon (`\operatorname{:}`, `<mo data-mathema-operator="name"
  lspace="0.1667em" rspace="0.1667em">:</mo>`) as the name's own, as it does
  for `\operatorname{=}`. It read them as an author's spaces around the
  colon, so each trip through MathML added two `\hspace{0.1667em}`. A
  colon between other spaces still keeps them.
- The MTEF reader reads bboldx's ⅀ (`\bbsum`, `\mathop{⅀}`) in MTEF 5's
  general big-operator template as the large operator the LaTeX reader
  reads, as it reads `\sum` (it read an ordinary ⅀ beside its body, which
  lost the operator's spacing and centring, and a group of leading scripts
  after it changed on three trips through MTEF before it settled).
- An `<mo>` of several operator glyphs that no package names as one symbol
  (`≈≈`, `::=`, `−−`) is written to LaTeX as its class atom around each
  glyph's command (`\mathrel{\approx\approx}`, `\mathrel{::=}`,
  `\mathbin{--}`, was `\mathrel{≈≈}`, raw Unicode pdfLaTeX rejects, or a
  row that read back as separate atoms), each glyph braced as an ordinary
  atom when TeX would space it from its neighbour (`\mathrel{{=}{+}}`). A
  glyph with no canonical command is spelled by the command of its class
  (`\upuparrows`, `\circledast`). Brackets, large operators, combining
  marks and variation selectors make no such run. The LaTeX reader reads a
  class atom of glyphs TeX sets side by side back as one symbol of that
  class, and the MathML writer marks the run with its class
  (`<mo data-mjx-texclass="REL">≈≈</mo>`), as MathJax classes an unlisted
  `<mo>` by its first glyph's range. An ordinary run of
  TeX specials is no operator name (`<mo>##</mo>` is `\mathord{\#\#}`, was
  `\operatorname{\#\#}`). A run the operator dictionary does not list has
  the class of its first glyph alone (`<mo>∶≈≈</mo>` is
  `\mathrel{\vcentcolon\approx\approx}`, was an ordinary atom). Layout
  draws every glyph of a symbol of several (it drew the first one only),
  without room for a variation selector (`&lvertneqq;`), a relation
  mathtools composes (`\colonapprox`) with its glyphs 1.2mu closer, as
  mathtools sets them. Zero `lspace` and `rspace` make such an `<mo>`
  ordinary whichever glyph comes first (`<mo lspace="0" rspace="0">≈∶</mo>`
  was a relation, `∶≈` ordinary).
- An empty atom after a large operator with an empty body is written once:
  `\sum^x{}a` gained a `{}` on every trip through MathML.
- A large operator with no body takes the node after it as its body when
  it is normalized, as the LaTeX reader reads `\sum_{1}a` and as TeX sets
  the two alike (`\sum_{1}\relax a` is as wide), and the LaTeX writer
  writes the pair so: MathML's `<munder>∑…</munder><mi>a</mi>` is
  `\sum_{1} a` (was `\sum_{1}{}a`, which gained an `<mrow/>` through
  MathML), and `a{b{\int\relax{}}}` is `ab{\int{}}`, the ordinary atom
  `{\int{}}` is (was `a{b{\int{}}}`, then `ab{\int{}}`). No `\relax` is
  written, which MathJax does not define. Before a literal closing
  delimiter, which would be read as the body, the body is an empty closing
  atom (`\mathclose{}`), which TeX spaces as the delimiter. The MathML
  writer marks an ordinary atom around a list that holds the ORD row of an
  operator with its body as one too (`\mathord{{\sum x}1}`), which the
  reader would otherwise open. MathML's operators settle in one trip:
  under leading scripts and in rows the bare `<mo>∑</mo>` takes its body
  too, a run of them is written as the reader nests it (`\int \int x`,
  was `\int {\int x}`, also before a script on nothing), an ORD row of an
  operator and one node is that operator with its body (`{\prod a}`, was
  `\mathord{\prod a}` after one trip), digits or text after a body join it
  as MathML joins them (`\sum {1}1` is `\sum {11}`; adjacent `\text` runs
  join too, `\sum {\text{f}}\text{i}` is `\sum {\text{fi}}`, as they
  already join elsewhere), and a binary body written `\mathbin{=}` is not
  braced. Leading scripts on a sign after an operator without a body stay
  outside it: the scripts on nothing are the body and the sign follows,
  keeping its class (`\sum_1\relax{}_2=x` is `\sum_{1} {{}_{2}}= x`). An
  `\idotsint` body is written bare, an operator as TeX sets it
  (`\int \idotsint x`), and one in a group stays an ordinary atom
  (`\int {\idotsint}`, an ORD row in MathML). A group that is one operator with its
  body only once bodies are attached or joined keeps its braces, an ordinary
  atom as TeX sets it (`x{\oint {1}1}y` is `x{\oint {11}}y`, not
  `x\oint {11}y`), and OMML boxes a group that ends with an operator without
  a body (`{\lim\iint}\prod`), so the next node is not read as its body.
- An ASCII operator glyph of a class its bare spelling is not read with is
  written as its class atom (`\mathbin{"}`, `\mathrel{-}`, was `"` and
  `-`, an ordinary atom and a binary operator).
- A script on nothing after a large operator is its braced body on every
  route (`\sum{{}_1}` read from MathML is `\sum {{}_{1}}`, was
  `\sum\relax{}_{1}`), unless a second operator follows, which stays the
  first one's body (`\sum {\int}{}^{2}`).
- With `Config::function_intent`, an inner atom after a named function
  (`\operatorname{s}\mathinner{x}`) is its argument as the content MathML
  writes it as, so a second marked write equals the first.

- The LaTeX reader reads every dimension pdfTeX reads, with TeX's value
  (TeX: The Program, §448-§458), in `\kern`, `\hskip`, `\mkern`, `\mskip`,
  `\hspace`, `\mspace`, `\rule`, `\raisebox`, `\genfrac`, `\above` and
  `\\[…]`: `true` before a physical unit (`1truein`), a decimal comma
  (`0,5pt`), a lone point (`.pt` is 0pt), octal, hexadecimal and character
  constants (`'17pt`, `"Apt`, `` `Apt``), keywords in any case, and glue
  keywords after spaces (`1 fil l`, `PLUS 2 true pt`). It used to read
  `1pt` and leave the rest as text, drop the dimension, or reject it when
  strict. A fraction of a scaled point is dropped from a spacing width
  (`1.9sp` is 1sp). Writers spell these dimensions as KaTeX and pdfLaTeX
  both read them (`72.27pt`, `0.5pt`).
- A dimension too large for TeX is a strict error in every spelling, as in
  TeX ("Dimension too large"). The reader used to read some as an empty
  kern and the rest of the dimension as text: `\kern"4000pt`, `\kern'177777pt`,
  `\kern"7FFFFFFFsp`, `\kern'17777777777sp`, and constants past 2^31-1
  (`\kern"80000000sp`). An em or ex is checked at pdfLaTeX's em
  (10.00002pt), so `\kern1638.4em` is too large, as in pdfLaTeX, and a
  width too large in ems there is written in points (`\hspace{16383.99999pt}`
  was written as `\hspace{1638.399999em}`, which pdfLaTeX rejects).
- LaTeX round trips settle: leading scripts on a space
  (`\prescript{a}{b}{~}`) are written `{}_{b}^{a}\ ` with the spacing of an
  empty-base script, after a function name too (`\sin{}_{b}^{a}\ `); and the
  space after leading scripts whose base is written `\mathord{…}` is decided
  as after an ordinary atom.
- A `\genfrac` delimiter is what TeX takes as one: a character with a
  delimiter code (`( ) [ ] < > / |`, `.` for none) or a control sequence
  defined by `\delimiter` (LaTeX's, amsmath's `\lvert` family, amssymb's
  corners, `\arrowvert`, `\bracevert`, stmaryrd's `\llbracket`), plus what
  KaTeX draws on that side (`\lparen`, and its Unicode brackets, opening ones
  on the left and closing ones on the right); `\relax` before it is skipped.
  Anything else (`\textdagger`, `\textregistered`, `\textquoteright`,
  `\textdegree`, `\textquotesingle`, `+`, `\mid`, a large operator, …),
  which pdfLaTeX reports as "Missing delimiter (. inserted)" and KaTeX drops,
  is read as no delimiter with a warning, in strict mode too; it was kept.
  `\arrowvert`, `\Arrowvert` and `\bracevert` were dropped. A `\genfrac`
  with one null delimiter is written with `.` for it (`\genfrac{(}{.}…`): an
  empty group there is no argument to amsmath's `\genfrac`, and
  `\genfrac{(}{}{}{}{a}{b}` does not typeset.
- A `\genfrac` between delimiters (`\genfrac(){1em}{}ab`, also with the
  default rule), whose delimiters TeX sizes as a fraction's, stays one
  through MathML: the writer marks its `mfrac` with
  `data-mathema-fraction="delimited"`, which the Standard profile drops. It
  was read back as the taller `\left(`…`\right)`.
- A generalized fraction's delimiters are its own, which TeX sizes by Rule
  15e, and the LaTeX writer keeps them so: a barless one between any
  delimiters `\genfrac` takes is written `\genfrac{(}{]}{0pt}{}{a}{b}` (it
  was `\left( \genfrac{}{}{0pt}{}{a}{b} \right]`, sized by Rule 19), and the
  ruled infix `\overwithdelims` and `\abovewithdelims` are `\genfrac`s with
  a rule, as in pdfLaTeX, in the SVG and in LaTeX (`\genfrac{(}{)}{}{}{a}{b}`
  for `{a \overwithdelims() b}`; they were `\left(`…`\right)`). A barless
  fraction alone in `\left`…`\right` (`\left(a\atop b\right]`, also in a
  paired delimiter such as `\abs`) stays there, in a group the normalizer
  keeps; it was written as `\binom` or the `\genfrac`, and drawn so.
- The SVG sizes a fraction's delimiters as pdfLaTeX does in every style:
  `delim2` is cmsy's of the style (10.1pt, 8.1pt, 7.1pt; the script sizes
  were amsmath's XeTeX factors), and they are centred on the axis of the
  style (they were on the text axis). `\genfrac(){0pt}{2}{a}{b}` is
  11.65pt wide and 6.73pt + 3.23pt tall, as in pdfLaTeX (11.65pt, 6.75pt +
  3.25pt; it was 12.31pt and 7.97pt + 2.97pt). The variant is the smallest
  of Latin Modern Math's at least that size, as TeX takes cmex's, and
  Latin Modern's chains start lower than cmex's (`\lgroup` has a 1.025em
  variant, cmex's least is 1.8em; `/` in display is 2.945em where cmex has
  2.4em): about 6% of the fractions whose size changed (542 of 8,503 in a
  test corpus) end further from pdfLaTeX, while the total error is halved.
- `\arrowvert`, `\Arrowvert` and `\bracevert` are math characters anywhere
  (`|`, `\Vert`, the brace extension, as TeX sets their small variants),
  not undefined commands, also as a `\genfrac` argument. As a delimiter
  `\Arrowvert` is kept apart from `\|` in LaTeX (written `\Arrowvert`, the
  parallel sign U+2225 in the tree): its larger variants are wider in
  pdfLaTeX (`\big\Arrowvert` 7.78pt, `\big\|` 5.56pt). MathML, OMML,
  MTEF and UnicodeMath have one double bar, and write it as `\|` (U+2016),
  as before; they read U+2225 as `\parallel`. A `\left\parallel` is
  written `\left\Arrowvert`, and like a stretchy ∥ fence read from MathML
  it is the double bar ‖ in those formats (it was written as ∥ there).
- `\delimiter` with the code of one of LaTeX's delimiters (`"4266308`,
  octal and decimal codes too) is that delimiter after `\left`, `\big` and
  in `\genfrac`, and a math character of its class elsewhere; the null code
  is the null delimiter. Other codes, and those past 27 bits (TeX's "Bad
  delimiter code"), stay undefined.
- A `\relax` after a `\genfrac` delimiter is skipped as one before it is
  (`\genfrac{\lbrace\relax}{)}…` keeps its brace; it was the null delimiter),
  and the style argument is read as amsmath's `\ifcase` reads it: any
  integer, past `2` (or negative) scriptscript style.
- A framed box with a fully transparent fill and no border color keeps its
  frame, drawn in the text's color, in pdfLaTeX, OMML, MTEF and UnicodeMath
  output (`<menclose notation="box" mathbackground="transparent">` was
  written as its bare content); only an explicitly transparent border makes
  a frame invisible. pdfLaTeX writes an invisible `\colorbox` as an
  `\fbox` without a rule, keeping its padding.
- `ConvertResult::to_png_with`, `to_jpeg_with` and their
  `_with_options_and_diagnostics` forms write the format they name whatever
  `RasterOptions::format` says, as `PreparedRender::to_png` and `to_jpeg`
  already did: `to_jpeg_with(&RasterOptions::default())` wrote PNG, and could
  fail on a PNG compression setting. `to_image_with_*` still follows
  `format`.
- MathML resolves namespace bindings before interpreting element names.
  Foreign children keep their argument positions in fractions, scripts and
  Content MathML. Lenient recovery ignores an invalid binding and keeps
  valid bindings on the same element.
- MathML token and row colors stay scoped to their contents. Backgrounds on
  tokens, rows and styles preserve the formula's geometry, and a colored
  large operator keeps its limit placement. Standard MathML retains visible
  rule ink, and transparent rules keep their dimensions.
- Explicitly upright MathML words remain a single identifier. Horizontal
  arrow accents stretch across their base and round-trip to the corresponding
  LaTeX command.
- On Unix, an interrupted CLI batch cleans up its staged files even when the
  environment restricts socket operations.
- MathML resolves `&NewLine;` and `&Tab;` to line feed and tab, and
  `&epsilon;` and `&varepsilon;` to U+03B5 and U+03F5, as defined by W3C.
- The crate archive excludes `tests/fixtures/` and the test targets that read
  them. `scripts/verify_package.sh` checks the file list, builds the extracted
  examples and benchmarks, and runs the packaged tests with all features.
- The `@devexzh/mathema` npm package selects the portable or SIMD128 binary at runtime.
  Its wasm-bindgen entry and TypeScript declarations support both. It ships `NOTICE-FONTS.txt`, the
  Latin Modern and LPPL licences, the upstream manifests, `LICENSE-UNICODE`,
  `LICENSE-W3C` and the mhchem `NOTICE`
  (CI checks the packed tarball), and the static
  web site serves them under `notices/`.
- LaTeX: an empty symbol (`<mo/>`) is written `\mathclose{}`, the closing
  atom `?` is in TeX without its glyph, instead of a stand-in `?`
  (`1<mo/>2` is `1\mathclose{}2`), so it keeps its place and spacing. Before
  a combining diacritical mark (U+0300–U+036F, U+1AB0–U+1AFF, U+1DC0–U+1DFF,
  U+20D0–U+20FF, U+FE20–U+FE2F) it is still `?`, which the mark can follow;
  any other mark follows `\mathclose{}`. (XeLaTeX and LuaLaTeX with
  unicode-math make `?` ordinary, so there the empty atom can differ from `?`
  in its spacing next to an operator, relation or inner atom.)
- LaTeX: KaTeX's text symbols `\textbraceleft`, `\textbraceright` and
  `\textunderscore` keep their characters in text instead of being dropped:
  `\text{a\textunderscore b}` is `\text{a\_b}`. One in an accent's
  argument is dropped as before, unless a text command of its own holds it
  (`\'{\textbf{\textbraceleft}}` keeps `\{` after the accent).
- LaTeX output of a combining mark after a control symbol in text
  (`\text{\_\char769}`) spells the mark by its code, `\text{\_\char769{}}`;
  as itself it joined the control symbol, which KaTeX rejects.
- LaTeX: a line break (`\\`, `\newline`, `\cr`) anywhere in a `\sideset`
  group, a script or fraction in it included, gets a warning (TeX draws
  nothing for it). Strict mode rejects what TeX stops at: `\\` in a table
  cell, and `\cr` anywhere.
- LaTeX: a `\color` switch or a line break as an unbraced script argument
  (`x^\color{red}a b`, `x^\\`) is an error in Strict mode, as in KaTeX; Lenient
  mode warns, colours the one argument after it and keeps the line break in
  the list. A chain of such switches is read without recursion, so thousands
  of them end at a limit instead of overflowing the stack.
- LaTeX: a large operator is no `\genfrac` delimiter, bare or in a group
  (`\genfrac\intop{}{}{}{a}{b}` and `\genfrac{}{\int}{}{}ab` are
  `\frac{a}{b}`, with a warning), so the output reads back the same.
- Colour boxes keep their meaning across targets: a fully transparent fill is
  omitted when the target can only draw a frame, an unfilled xcolor frame keeps
  the surrounding ink on reread, and MathML writes uniform colour-box padding
  as CSS `padding` on `<mpadded>`.
- MathML and SVG: a character XML 1.0 cannot carry (a C0 control other than tab, line
  feed and carriage return, or U+FFFE/U+FFFF; from `\char'23` for one) is written as
  U+FFFD, with a diagnostic in MathML; the output was not well-formed XML. OMML
  drops it with a diagnostic, as before.
- Rendering: `to_svg_text` draws a displayed large operator at the size of the glyph
  the other outputs draw, in its box; it was 1.6 or 2 times the text glyph,
  over its limits and what followed.
- LaTeX: scripts before a word (an identifier of several letters, as MathML's
  `<mmultiscripts><mi>va</mi>…`) are written on its first letter, as they are read
  back; the rewritten text changed from pass to pass.
- Rendering: limits of large operators and labels of `\overset`, `\underset` and the
  arrows have the gaps of Latin Modern Math's MATH table, as in XeTeX; a fraction
  above `\sum` sat 0.09em low.
- LaTeX: `\bbsum`, which is written `\mathop{⅀}` for KaTeX, is read back as the
  operator, with its scripts and operand; the rewritten text differed from pass
  to pass next to primes, scripts and groups. `left=` and `right=` of empheq are
  math of its own (`left={f(x)=\empheqlbrace}`), where only empheq's
  `\empheqlbrace`, … are delimiters as tall as the display, as in pdfTeX; they
  were literal text, and `left=(` was a tall parenthesis. A compound symbol as a delimiter of `\genfrac` is a null
  one, with a warning.
- Security: a control word of the LaTeX output no longer takes in letters that
  follow it when what was between them writes nothing: the base of a leading
  script made `\int` + `eractionmode` into `\interactionmode`. A space is put
  there whatever was written in between, and before `@`, a letter to KaTeX,
  and letters and marks outside ASCII, which XeTeX and LuaTeX take as part of
  the name (`\partialΧ`).
- The MathML writer no longer drops size declarations: `\large` writes
  `<mstyle mathsize="120%">` around the content it scales, inside the
  `mstyle` of a math-style switch, again after a line break and across a
  `\middle`. MathML sizes are relative to the inherited size and TeX's are
  not, so `\small` inside `\large` is `75%`, and a physical kern
  (`\kern10pt`) keeps its width. An operator at the edge of the element
  has `form="infix"`, and a group (`{\large +}`) an `mrow`. The MathML
  reader maps the `mathsize` of `mstyle`, `math`, `mi`, `mn`, `mtext` and
  `ms`, given as a percentage, a unitless multiple, an `em`/`ex` length or
  `small`/`normal`/`big`, back to the declaration. A size between two
  declarations takes the nearer one with a warning; an absolute size
  (`mathsize="12pt"`), an invalid one, and one on another element are
  dropped with a warning.
- A space that is a TeX length (`\kern3pt`) keeps it through MathML, in
  `data-mathema-kern="3pt"` on its `mspace`, used as long as the `width`
  is still the kern's; it read back as `\hspace{0.3em}`.
- Rendering applies a size declaration inside `\left…\right`, inside font
  commands (`\mathbf{\large x}`) and after a line break, as KaTeX does.
- The heap UnicodeMath writer brackets a physical space in a fraction as
  the compact one does.
- The LaTeX reader scopes size declarations as TeX does: `{\large}a` sizes
  nothing, `\int \large x` and `\int \scriptstyle x` apply to `x` (the
  declaration was taken as the integrand), and `\mathbf{\large \begin{matrix}…\end{matrix}b}` sizes the
  table and `b`.
- Normalization no longer opens a group holding a size declaration:
  `convert` read `{\large x}y` as `\large xy`.
- Rendering a heap `MathExpr` applies size declarations and stacks the
  lines of a row with line breaks, as rendering the compact AST does.
- The MathML reader reads every `mspace` width unit: `ex`, the absolute
  `pt`, `px`, `pc`, `in`, `cm` and `mm` (CSS units, kept as physical
  widths that do not shrink in scripts), the TeX unit `mu`, and the MathML
  3 named spaces from `veryverythinmathspace` to `veryverythickmathspace`
  and their `negative…` forms. Only `em` was read before; any other width
  became zero. A percentage or unitless width is, per MathML 3, a multiple
  of the default width 0; CSS numbers (`+1em`, `1e1em`),
  valid in MathML Core, are accepted. A width that is not a length
  (`1 em`, `wide`) is read as 0 with a warning; `Strictness::Lenient`
  recovers `1 em`.

- A `\color` switch in a `\left…\right` list stays in force across
  `\middle` to the end of the fence, as in TeX and KaTeX:
  `\left( \color{red} a \middle| c \right)` left `c` uncolored.
  The `\middle` delimiter itself keeps the default color (TeX and KaTeX
  color it). An infix command after nested color switches divides the
  whole list, as in TeX: `x \color{red} a \color{blue} b \over c` left `x`
  outside the fraction. The LaTeX writer keeps the `\left…\right` pair of
  a barless fraction whose part holds a `\middle` anywhere (inside a
  color, a prescript's base or an array cell), instead of writing a
  `\binom` that does not read back.
- Infix fraction commands (`\over`, `\atop`, `\above`, `\choose`,
  `\brace`, `\brack`, `\…withdelims`) no longer leak an internal marker:
  `\operatorname{a \over b}` was `<mi>__infix_over__</mi>` in MathML and
  `\char`\_\char`\_infix…` in LaTeX; it is now a fraction, as in TeX and
  MathJax. The reader records these commands in a parser-private table
  instead of as identifiers, and every math list resolves them, including
  `\operatorname` arguments, `CD` and `\xymatrix` cells, after a
  `\color` switch (`\color{red}a \over b` lost the fraction), `\ce`/`\pu`
  rewrites and `\braket`. Scripts after one start the denominator
  (`a \over^2 b` is `\frac{a}{{}^2 b}`; the fraction was lost), and a
  large operator before one is the numerator (`\sum\over b`,
  `\sum \bf \over`, `\sum_i \color{red} a \over b`). `\color` opens no
  group, so like an old-style font switch it no longer confines a later
  infix command: `a \color{red} b \over c` is `\frac{a\color{red}b}{c}`, as
  in TeX and KaTeX. Warnings about these commands are no longer repeated by
  speculative re-parses, and a long chain of them cannot overflow the
  stack.
- The LaTeX writer no longer folds a barless fraction whose part holds a
  `\middle` into `\binom`: `\left( a \atop b \middle| c \right)` keeps its
  `\left…\right` pair (it was written `\binom{a}{b\middle|c}`, which did
  not read back the same).
- The LaTeX writer keeps `\overline`/`\overset`/`\underbrace`… around
  `\mathop` of a named operator: `\overline{\mathop\lim}` was written
  `\mathop{\lim}\limits^{‾}`, which reads back as `\lim\limits^{‾}`, so
  the round trip was not stable.
- A barless fraction no longer gains a bar. The LaTeX writer spelled
  `FractionKind::NoBar` as `\frac`: `{a \atop b}` now writes
  `\genfrac{}{}{0pt}{}{a}{b}`, `{a \brace b}` writes
  `\genfrac\{\}{0pt}{}{a}{b}` and `{a \brack b}` writes
  `\genfrac[]{0pt}{}{a}{b}` (`\binom` is unchanged), forms KaTeX and
  MathJax both read and that cannot capture the rest of a row as a bare
  `\atop` would. UnicodeMath writes and reads the barless stack as `a¦b`
  (it wrote `a/b`). The LaTeX reader keeps `\genfrac`'s thickness and
  style: a zero thickness in any unit (`0pt`, `0em`, `0`) is barless (its
  MathML now has `linethickness="0"`), an empty one keeps the default rule,
  and a style of `0`–`3` forces display/text/script/scriptscript style
  (`\genfrac{}{}{}{0}{a}{b}` is `\dfrac{a}{b}`). A nonzero thickness such
  as `2pt` is drawn at the default thickness, with a warning, as the AST
  has no rule thickness. `\above 0pt` reads as `\atop`, and the MathML
  reader reads any zero `linethickness` (`0px`, `0em`) as barless, not just
  `0`.
- `\genfrac` reads a `.` delimiter as the null delimiter, as `\left.` does:
  `\genfrac.){}{}{a}{b}` is `\left. \frac{a}{b} \right)` and
  `\genfrac{.}{.}{}{}{a}{b}` is `\frac{a}{b}` (it drew a literal period
  fence). `\above` with a nonzero thickness (`{a \above 2pt b}`) now warns
  that the rule is drawn at the default thickness, as `\genfrac` does.
- The LaTeX writer keeps `\mathop{...}` around an accent: `\mathop{\hat x}`
  (a TeX Op atom) was written as `\hat{x}`, an ordinary atom, so the operator
  class was lost and nested `\mathop`s did not round-trip stably.
- `\binom` arguments with several nodes are no longer wrapped in a second
  brace pair (`\binom{Y+}{z}` was written `\binom{{Y+}}{z}`).
- Symbols missing from the bundled Latin Modern fonts no longer render as
  silent gaps. The renderer substitutes equivalent in-font characters (MathML
  `&OverBar;`, presentation-form braces `︷︸︵︶`), draws from a Latin Modern
  text face (`ƒ`), or composes the glyph from in-font outlines (`\Coloneqq`,
  `\bigstar`, `\pitchfork`, `\subseteqq`, `\precneqq`, `\lBrace`,
  `\lmoustache`, `\Game`, `\Finv`, `\digamma`, `\circledS`, dashed arrows,
  small triangles, …) in math and in text runs. Any other uncovered character
  is still emitted as `<text>` in SVG output (rendered by the viewer's fonts)
  and drawn as a hollow box in PNG/JPEG output. Untabled ASCII punctuation
  (`^ _ ~ * @ …`) now uses real font metrics, so `\textasciicircum` is no
  longer clipped.
- Decorated and mixed-content LaTeX operator names now retain their upright
  letters, nested styles and limit placement through LaTeX and MathML export.
  The public AST exposes their content and form in `MathNode::StructuredOperator`.
  Plain named operators keep their existing string representation.
- LaTeX parsing and export preserve the mathtools smallmatrix family, including
  starred alignment options, fence spacing, and environment names supplied by macros.
  The public heap AST now represents parsed matrices and small matrices with
  `MathNode::Matrix`. Consumers that inspect table cells should handle both
  `Matrix` and `Array`. Generic arrays and previously serialized array records
  retain their `MathNode::Array` representation.
- `\limsup`, `\liminf`, `\injlim`, and `\projlim` now render as movable
  operators with a thin space between their words. `\plim` uses the KaTeX
  expansion for an operator with forced limits.
- Table normalization preserves explicit spaces and signed kerns at both cell
  edges, including native spacing in imported MathType equations.

- Fixed-size `\braket` and `\set` and scalable `\Braket` and `\Set` now retain
  the package's separator spacing and nested scopes. An explicitly doubled bar
  in `\Braket` uses native LaTeX double-bar semantics.
- MathML reimport preserves foreground colors in `mstyle` scopes and fixed
  interior bars inside explicitly marked bra and ket delimiters. The additive
  `MathNode::Color` variant keeps those foreground scopes when compact input is
  materialized as the public heap AST.

- Named LaTeX operators and compound `\mathop` expressions retain their
  side, movable, or fixed limits in MathML and canonical LaTeX. In inline
  output and nested script arguments, movable compound bounds use side scripts.
  Inline MathML now carries `display="inline"` through a default-config reimport.

- MathML groups an operator and its operand when they fill one fraction,
  root, or script argument. For example, the numerator of
  `\frac{\sum_i^n x}{2}` keeps the sum and its `x` together.

- MathML output preserves TeX's movable default limits. Sum and product-family
  operators use movable under/over elements, while integral-family operators
  keep side limits and explicit `\limits`/`\nolimits` remain distinct.
- LaTeX macro expansion now charges queued replacements, discarded selector
  branches, macro-body evaluation and token processing against a work budget.
  Queue accounting follows consumed and rolled-back source tokens without
  repeatedly scanning unread input. Recursive depth and work exhaustion use
  distinct typed expansion errors, and intermediate token vectors avoid
  reserving their full source-byte length. Ordinary reusable macros retain
  their existing behavior within the bounded budget.
- LaTeX spacing primitives preserve their natural widths through LaTeX, MathML,
  and SVG, including fractional math units and scaled points. In scripts,
  `\hskip` follows the text font and `\mskip` follows the math symbol font. A
  complete stretch or shrink component produces a diagnostic when its natural
  width is used. Explicitly sized input uses the additive `MathNode::ExplicitSpace`
  variant in the heap AST. Generic `MathNode::Space` values retain local-em semantics.
- LaTeX math accepts KaTeX’s Unicode superscript and subscript characters.
  Mixed forms such as `X_i²`, `x'₂`, and `\sumₙ²` attach to one base. A script
  character in an argument position stays literal, as in `x^²`. Operator
  placement controls can also appear between or after script fields.
- MathML import recovers matching structural fences and middle delimiters from
  explicitly fenced operator rows. Reimporting a fraction between delimiters
  preserves scalable brackets, literal interior bars, and invisible middles.
  Explicit MathML operator roles also preserve absolute values, half-open
  intervals, and one-sided LaTeX delimiters.
- LaTeX math style declarations are scoped to their group. MathML, SVG, OMML,
  MTEF, and UnicodeMath select the active `\mathchoice` branch in scripts,
  fractions, roots, and table cells. LaTeX export retains all four branches.
- `\dbinom` and `\tbinom` keep their barless fraction and locally force display
  or text style. UnicodeMath indexed radicals now round-trip their index and
  radicand through `√(index&radicand)`.
- The legacy LaTeX declarations `\rm`, `\sf`, `\tt`, `\bf`, `\it`, and
  `\cal` apply to the remainder of their group or table cell. Infix fractions
  keep their numerator and denominator in scope, and a nested matrix lets each
  cell establish its own font before the outer declaration resumes.
- `\\argmin` and `\\argmax` retain the thin mathematical space used by
  their canonical `\\operatorname*{arg\\,min/max}` forms through LaTeX,
  MathML, and rendering.
- Normalization treats empty styled or colored script arguments as transparent,
  so later scripts attach to the surviving base consistently across AST paths.
- LaTeX serialization drops invisible prescript markers while preserving
  any remaining valid prescript and the operator's surrounding spacing.
- LaTeX output writes ordinary control characters through bounded numeric
  `\\char` tokens, preserving C0, C1, and DEL symbols when the result is
  parsed and written again.

- MathML text preserves supported `mathvariant` values. Both writers encode
  significant leading, trailing, and repeated spaces using nonbreaking spaces.
  The reader collapses ordinary XML whitespace in tokens.
- LaTeX text commands accept a single token, including in radicals and
  scripts. A bare macro's replacement stays in the text argument. Literal
  text characters and repeated hyphens or quotes survive LaTeX conversion.
- Operator names escape LaTeX comment and grouping characters, including
  percent signs, braces, and literal backslashes. Unclosed operator-name
  arguments now fail instead of consuming the remainder of the input.
- Negating a scalar large operator keeps the following operand separate on
  LaTeX round-trip. Negated integrals retain their bounds and bodies.

- Malformed old-style LaTeX font switches (`\\rm`, `\\sf`, and related
  commands) no longer retry an unconsumed scoped argument until the AST grows
  without bound; recoverable failures now reach lenient recovery.
- LaTeX array preambles no longer expand an unbounded `*{n}{pattern}` repeat;
  oversized, overflowing, or deeply nested specifications fail promptly with
  a typed resource-limit error in both strict and lenient modes.
- Leading scripts kept their base only until normalization, which attached
  them to the atom before (`x={}^{14}_{6}C` became `x=^{14}_{6}`-style
  scripts on `=`, and MathML `mprescripts`, OMML `m:sPre` and MTEF leading
  scripts moved the same way). An empty-base script now becomes a leading
  script of the node after it; a script the LaTeX parser finds without a base
  after white space (`x '`) still attaches to the atom before it, and one
  after a big operator or a limit function (`<mo>∫</mo><msub><mrow/><mi>C</mi></msub>`)
  stays its limit, as one after a function name (`\sin {}^2 x`) stays its
  script.
- The LaTeX writer wrote a word symbol such as MathML `<mo>lim</mo>` as its
  first letter; it now writes the LaTeX command for the names LaTeX and
  amsmath define (`\lim`) and `\operatorname{…}` (`\operatorname*{…}` for
  limit-taking names) otherwise, also for names such as lcm that have no
  command.
- LaTeX invisible operators (U+2061–U+2064) no longer leave trailing
  whitespace or merge adjacent identifiers on a second write; the writer uses
  a stable zero-width `\mathord{}` atom to preserve their ordinary-token
  boundary.
- Literal Unicode minus signs retain their ordinary class when adjacent to
  ASCII minus operators, so LaTeX round-trips do not change `−-B` into a
  different binary-operator sequence.
- Text daggers in math expressions keep their ordinary spacing through LaTeX
  conversion. The writer uses `\dag` and `\ddag` for the ordinary forms and
  `\dagger` and `\ddagger` for the binary operators.
- LaTeX math accepts `\>`, `\enskip`, and the positive and negative named
  thin, medium, and thick spaces. Their widths survive conversion back to LaTeX.
- Literal Unicode math spaces survive LaTeX conversion at either end of a
  formula. U+2004 and U+2005 keep their one-third and one-quarter em widths.
- A script on `ℜ` or `ℓ` keeps the same grouping when its glyph is written
  as `\Re` or `\ell` and parsed again.
- Literal backslash symbols are written as `\textbackslash` rather than a raw
  backslash that could become a newline or control space when followed by
  another command.
- Repeated LaTeX limits and nolimits modifiers are consumed in order, with the
  last modifier determining placement for n-ary and named operators. Explicit
  placement is preserved when writing named operators back to LaTeX.
- `\text{\int}` lost its content; symbol commands in text keep their
  characters.
- UnicodeMath writes leading scripts as `(_sub^sup)base` (UTN #28 section
  3.3) and reads that form back; they were written as postscripts of the
  item before.

- Normalization merged runs of letters, digits or text quadratically (65 000
  letters used about 2 GB) and 32-bit string offsets could wrap; runs are now
  merged in linear time and arena growth past 32 bits is refused.
- Lenient OMML reported resource limits as an empty result with a warning;
  limits now fail in every mode.
- Lists longer than 65 535 nodes were silently truncated by every reader
  and by normalization (for example two OMML `m:e` of 40 000 runs flattened
  into one delimiter): they are now refused with `LimitKind::ListLength`.
- `CompactExpr::from_math_expr` no longer splits array rows that are wider
  than the column-alignment list.

- MTEF 5 equations decoded to an empty expression: EQN_PREFS was read with
  the wrong layout and definition records were given an options byte they do
  not have.
- MTEF 3 templates lost their structure: fence and operator characters after a
  template's slots ended the parent line early, and MTEF 5 selector numbers
  were applied to MTEF 3 data.
- MTEF record layouts: SIZE, PILE, MATRIX, RULER, FONT, COLOR_DEF, CHAR and
  MTEF 3 EMBELL (which carries a padding byte) are now read in full.
- Strict mode refuses unknown records, templates, embellishments and
  typefaces, truncated data, a missing final END and data after it instead of
  skipping them; Lenient mode reports each recovery as a warning. The MTEF
  writer does not yet write the final END, so its output reads in Lenient
  mode only.

- **Silent corruption: unbraced infix `\over`/`\atop`/`\above`/`\choose` leaked
  a `__infix_*__` sentinel into output.** `check_infix_fraction` was only called
  inside braced groups, so top-level plain-TeX like `a \over b` emitted
  `<mi>__infix_over__</mi>` instead of an `<mfrac>`. It is now applied to the
  top-level node list and recurses into numerator/denominator, so chained
  operators (`1 \over 2 \over 3`) also resolve without leaking. Regression tests
  added (`reader/latex.rs`, `tests/find_unsupported.rs`).
- **`AstArena` unchecked `unsafe fn` accessors are no longer public API.**
  `node_unchecked`/`children_unchecked`/`str_unchecked` are now `pub(crate)`
  (they had no external callers); a `miri` CI job validates the arena's
  `unsafe` blocks for UB.
- **MTEF parse errors are distinguishable.** New `Error::MtefParse` /
  `Error::UnicodeMathParse` variants replace the previous generic
  `Error::Unsupported` for malformed MTEF/UnicodeMath input.
- **MTEF writer data loss is now observable.** `Writer::write_compact_with_diagnostics`
  reports `DiagnosticKind::Warning` for nodes the MTEF writer drops (Rule, color,
  `Scaled`/`RaiseBox`/`MathChoice`/`MathAtom`, box colors), matching the reader.
- **`find_unsupported` gained honest output-level gates** that the AST heuristic
  cannot provide (`__infix_*__` sentinel detection; wrapper commands preserve
  visible content).
- **`cargo fmt --check` is clean** (cleared the `glyph_variants.rs` drift); stale
  "26 AST variants" corrected to 30 in `tests/round_trip.rs`.
- **Legacy and arena layout engines now render every corpus formula
  byte-identically (28 → 0 divergences).** A regression gate
  (`legacy_vs_arena_render_divergence_baseline`) renders the KaTeX + small
  corpora through both engines; reconciling them fixed a series of real
  arena-engine (default `convert(.., Svg)`/compact path) bugs:
  - **Math-alphabet double-italic:** `\mathit{x}` / `\mathnormal{x}` (and
    italic-fallback letters in `\mathbb`/`\mathcal`/… groups) were remapped to
    the italic Unicode codepoint (𝑥, U+1D465) *and* given `font-style="italic"`,
    double-slanting an already-italic glyph; the styled path now decides
    faux-italic like the normal identifier path.
  - **Styled-group child duplication:** `layout_styled_arena` held the shared
    children buffer open across composite sub-layouts, so e.g. `\mathbb{\breve a}`
    rendered its content twice; switched to the normal HBox two-phase pattern.
  - **Missing inter-atom spacing** in styled groups (e.g. the medium space
    around the binary `+` in `\mathbb{\imath+}`).
  - **Over/under decoration heights:** `\underline` rules were too thick, and
    `\overbrace`/`\underbrace`/`\overbracket` used wrong heights; unified all
    over/under-script sites on a shared `stretchy_overunder_deco_h` table
    (brace 0.548, bracket 0.44, overline 0.08).
  - **Invisible struts:** zero-area rules (e.g. `\\[1em]` row struts) are no
    longer emitted as `width="0.000"` rects.
  - **`\cr` row separator:** array/matrix cells now stop at `\cr` (previously it
    was swallowed as a `Space`, collapsing rows/columns).
  - **Stretchy-delimiter target height** is quantized to a 1e-9 grid so the two
    engines' f64 accumulation order cannot flip a 4-decimal path coordinate.
- **AST variant count corrected from 27 to 30.** The `MathNode` doc comment,
  `README`, and the constructibility test (`all_27_variants_constructible`) all
  understated the enum, omitting `Rule`, `RaiseBox`, and `MathAtom`. The count
  is now 30 and the renamed `all_30_variants_constructible` test constructs all
  of them.
- **UnicodeMath now absorbs parenthesized arguments after `√`/`∛`/scripts.** Per
  UTN#28, `√(x+y)` and `x^(a+b)` use the parentheses as a grouping delimiter;
  the reader previously kept them as a literal `Fenced`, so re-serializing
  double-wrapped them (`√(x)` → `√((x))`). The parentheses are now absorbed.
- **`fuzz_mtef` feeds raw bytes** through `parse_bytes` instead of requiring
  valid UTF-8, so the fuzzer exercises the binary parser rather than mostly the
  hex-decode error path.
- **`render_to_svg_compact` rustdoc** no longer advertises the bare
  `~1.25–1.77×` figure; it now matches the CHANGELOG's corrected, scoped wording
  (layout-only, warm-arena-only; the default cold-arena path gains little).
- **The infallible `preprocess` is now `pub(crate)`** (removed from the public
  API) with a doc note that it is not DoS-safe and that untrusted input must use
  the fallible `preprocess_cow`.
- **MTEF reader no longer silently drops template-based accents and limits.**
  The `tmHAT`, `tmTILDE`, `tmVEC` (vector, incl. direction/harpoon/under
  variations), `tmARC`, `tmLIM` (lim with lower/upper limit slots), and
  `tmDIRAC` (bra/ket/bra-ket) templates now map to the corresponding AST nodes
  instead of being flattened into a bare row. Any *still*-unsupported template
  selector now emits a `DiagnosticKind::Warning` (content is still preserved by
  flattening) so structural loss is observable rather than silent.
- **Clippy lint gate is green again.** The
  `#[allow(clippy::too_many_arguments)]` was attached to the zero-argument
  `partial_deslant_skew()` instead of the 8-argument `draw_glyph`, so
  `cargo clippy --all-features --all-targets -- -D warnings` failed; the
  annotation is now on the function that actually needs it.
- **OMML phantom subtypes are no longer collapsed to `Full`.** `<m:phant>`
  honors `m:show`/`m:zeroAsc`/`m:zeroDesc`/`m:zeroWid` to round-trip
  `Horizontal`/`Vertical`/`Full` phantoms.
- **MTEF writer no longer flattens `PreScripts` into full-size inline nodes;**
  pre-subscripts/superscripts are now emitted through the MTEF sub/sup script
  template on an empty base, preserving their positioning. `Phantom` and
  `MathChoice` (which have no MTEF template) keep their content/display branch
  instead of being dropped.
- **UnicodeMath/MathML style round-trips recover all 13 text styles.**
  `unstyled_char` now reverses BoldItalic, Script, BoldScript, Fraktur,
  BoldFraktur, and every SansSerif variant in addition to the original four.
- The UnicodeMath writer sets apart what the reader's number lexer would
  read as one number across two nodes: a number that starts with its
  decimal point after a digit (`0 .1′`, `2 .5_3`, which the reader joined
  into one number with the script), a number ending in its point before
  digits (`2. 5′`), and a point of punctuation before a number or a
  number before one (`b. .5′`, `.5 .(2)`). An ordinary point still goes
  into a number with the digits next to it, which TeX draws the same
  (`x=.25`, `1.5` of MathML `<mn>1</mn><mo>.</mo><mn>5</mn>`), but not
  digits under a bound or an accent (`2. 2┬x`).
- The UnicodeMath writer puts a bound above or below that starts with an
  arrow in parentheses (`α┴(→̂)`), not only a bare arrow: the reader takes an
  arrow first after `┴` or `┬` as a stretchy accent, and an accent after it
  as that accent's (`α┴→̂` is `\hat{\overrightarrow{α}}`).
- An OMML function name written in many runs (`m:fName` of one-letter
  `m:r`) is read and written in linear time and memory. The reader
  interned a new copy of the whole name for each run it joined, and the
  writer rewrote the whole run for each letter node it added to a name.
  65,535 one-letter runs (1.5 MB) took about 1.5 s and 4 GB to read,
  normalize and write; they now take about 20 ms and 16 MB. The same name
  in Greek letters used to fail with `LimitKind::ArenaSize`. Writing
  `\operatorname{a\mathit{b}…}` of 64,000 letters as OMML took 1.9 s and
  now takes 3 ms. Output is unchanged.

### Performance

- PNG now undoes alpha premultiplication in the raster canvas. JPEG packs
  RGB into the same buffer. At the default pixel ceiling this saves a
  96 MiB copy for PNG and a 72 MiB buffer for JPEG. Both encoders initially
  reserve up to 64 KiB for output and grow that buffer as needed.
- The MathML reader caches the active request control and skips namespace
  setup for ordinary unprefixed MathML. Style lookup borrows attribute values
  and repeated style warnings reuse the recorded diagnostic text.
- **The default compact SVG path now reuses a pooled layout arena.**
  `render_to_svg_compact` / `render_to_svg_standalone_compact` (and therefore
  `convert(.., Svg)`) borrow a per-thread `LayoutArena` instead of allocating a
  fresh cold arena per call, so the default public API captures the
  allocation-reuse benefit that previously required callers to manage their own
  arena via `render_to_svg_compact_arena`. Output is byte-identical (guarded by
  `render_to_svg_compact_arena_matches_heap`).
- **PNG/JPEG rasterization now uses the arena layout engine.**
  `render_to_image_compact` (and therefore `to_png()` / `to_jpeg()`) lays out
  through the compact `LayoutBuilder` + `LayoutArena` and rasterizes directly
  from the arena (`rasterize_layout_arena` / `emit_raster_box_arena`), instead
  of the separate compact→heap `layout_expr_c` engine. Raster and SVG now share
  a single layout pass, eliminating the SVG/raster layout-divergence risk; the
  compact→heap layout engine is now production-dead (retained only for
  `#[cfg(test)]` heap-vs-arena equality guards). Output is byte-identical to the
  old heap raster path (guarded by `arena_raster_matches_heap_quadratic`).
- **Discoverability of the zero-copy fast path.** `ConvertResult::expr()` /
  `into_expr()` now document that they materialize a full legacy `MathExpr`
  heap tree (~60% of a parse) and steer throughput-sensitive callers to
  `compact_expr()` + the `*_compact` writers/renderers.
- **Removed the dead compact→heap layout engine.** Now that raster lays out
  through the arena, the compact→heap layout engine (`layout_expr_c` /
  `layout_node_c` and ~30 `*_c` helpers) had no production callers, so it was
  deleted — shrinking `src/render/layout.rs` from 13,035 to ~10,324 lines and
  removing one of the three near-isomorphic layout families (a maintenance and
  binary-size liability flagged by the assessment). The `#[cfg(test)]`
  heap-vs-arena byte-equality guards now use the legacy `MathExpr→heap` engine
  (`layout_expr`) as the reference, which is what real `&MathExpr` callers use.
  No production layout/emit/raster behavior changed (test counts unchanged:
  default 736, all-features 1532, no-default 711).
- **Known render shortcomings (documented, not yet fixed):** end-to-end SVG is
  *emit-bound* (SVG emit is ~73% of render time, so the arena layout win is
  small end-to-end); and the compact UnicodeMath writer is ~30% slower than its
  (trivial) legacy counterpart due to the fixed arena-indirection floor.
  Profiling/optimizing SVG emit is tracked as a dedicated follow-up.
- **Legacy and arena layout engines reconciled (retirement now unblocked).** A
  new gate, `legacy_vs_arena_render_divergence_baseline` (`tests/render_svg.rs`),
  renders every formula in the KaTeX + small corpora through both the legacy
  `MathExpr→heap` engine and the arena engine (via `from_math_expr`). It began at
  **28 of 135** diverging *complex* formulas (a pre-existing gap between the two
  production engines, not introduced by the compact→heap removal); all 28 were
  reconciled to **0** by the arena-engine fixes listed under **Fixed**. The two
  engines now produce byte-identical SVG everywhere, so `render_to_svg`/
  `render_to_svg_standalone` can be re-implemented on the arena engine and the
  legacy `layout_node` engine retired (the remaining step toward a single layout
  engine); the gate guards against any regression.

### Security

- The LaTeX reader took time exponential in `\pu` (or `\ce`) bodies nested in
  a `//` fraction: mhchem writes the fraction four times, once per style, and
  a `\pu` copied into it was rewritten and read again in each copy, so every
  level of `\pu{a//\pu{a//…}}` read four times the text of the one below.
  Text that adds no node (`\rm`) kept the node limit from stopping it: under
  a kilobyte of input took 30 s in a fuzzing build and 12 s optimized, with
  each level four times longer. The reader now reads such a fraction once
  and copies its tree into the other three styles, so the text read is
  linear and the output is unchanged (still four copies, as KaTeX writes
  them, which `Config::max_nodes` bounds as before); a warning in the
  fraction is given once instead of four times.
  siunitx lists copy their unit once per item, eightfold a level when
  nested, so the package rewrites of one formula (`\pu`, `\ce`, siunitx,
  physics) now also read at most 64 times the source (at least 256 KiB),
  past which reading fails with "package rewrites … exceeded size limit".
- The LaTeX reader took time quadratic in a run of numbers parted only by
  white space (`1 2 3 …`, with tabs or line endings too): each number looked
  ahead to the end of the run for a U+2061 FUNCTION APPLICATION after it, then
  kept only itself, so the next looked again. 16,000 numbers took 0.4 s and
  the most `Config::max_nodes` allows over an hour. A run of the commands TeX
  adds nothing to the list for (`\relax`, `\nonumber`, `\notag`), which each
  looked ahead for a script after the run, did the same. Both are now read in
  linear time (64,000 numbers in 4 ms), with the same output.
- A MATRIX record could make the MTEF reader allocate every declared cell
  without reading input (a 128 KiB input used about 1.9 GB). Cells are now
  only created for records that are present, and node count and nesting depth
  are bounded by `Config`.
- The UnicodeMath writer took time cubic in a run of points written one by
  one (`....`, LaTeX `{.}{.}`, MathML `<mo>.</mo><mo>.</mo>`) and quadratic in
  one after a digit or a run of backslashes: after each node it asked whether
  the reader would read a number across, reading every number from the start
  of the run again, point by point. 1,080 points took 20 s in a fuzzing build
  and 1,600 took 1.2 s optimized; the input limit allowed hours. It now looks
  back only as far as the number that could go on, and remembers the runs of
  points and backslashes it has found, so the work is linear (20,000 points:
  under a millisecond). Output is unchanged.
- The UnicodeMath reader backtracked exponentially: an unclosed bracket under
  a script, n-ary operator, radical or matrix was parsed again by every
  fallback at every nesting level (an 830-byte input used 10 GB and nested
  box operators could overflow the stack), and every enclosing unclosed
  matrix re-read the rest of the input (126 nested `■(` before 2 MB took
  18 s). It now parses in linear time and
  enforces `Config::max_nodes` and `Config::max_depth`, failing with
  `Error::LimitExceeded` in Strict and Lenient mode; nesting that used to fail
  with `Error::UnicodeMathParse` now reports `LimitKind::Depth`.
- The UnicodeMath reader did not count a parenthesized denominator
  (`1/(1/(1/(…`) as a level of nesting, so about 19 KB of input overflowed
  an 8 MiB stack. It now counts the fraction above such a denominator, and
  the n-ary operator above its n-aryand, as levels of the tree, and stops
  reading past the depth limit (`1/(∑▒(1/(∑▒(…` stops after 64 of each).
  Chains it reads in a loop (`1/1/1/…`, `a¦b¦c…`, a base with stacked
  accents `x̂̂̂…` or forced bounds) built trees deeper than
  `Config::max_depth`, which `UnicodeMathReader::parse` then overflowed the
  stack converting, and that reader returned trees past the limit
  (65 nested `■(` matrices, 129 nested `1/(`) that `from_unicode_math`
  refused. Both now fail with `Error::LimitExceeded` of `LimitKind::Depth`,
  `UnicodeMathReader::parse` exactly where `from_unicode_math` does, and a
  chain of accents no longer recurses once per accent. Every input
  `from_unicode_math` accepted is still accepted.
- The deepest nesting each reader accepts now converts to every format and
  renders on a quarter less than 2 MiB of stack (the default of a spawned
  thread) in an unoptimized build, and on a quarter less than 1 MiB (the
  WebAssembly default) in an optimized one, and so does input nested far
  past the limit, which is refused. Unoptimized builds used up to 4.3 MiB
  writing MathML at the limit, about 2.1 MiB reading LaTeX, normalizing or
  refusing `∑▒(∑▒(…`, and 1.9 MiB laying out nested accents
  (`\hat{\hat{…}}`) for `write_expr`; the most is now 1.33 MiB.
  `tests/stack_budget.rs` fails with the name of the input and stage when a
  change takes the margin away; CI runs it unoptimized and optimized.
- The UnicodeMath writer took time doubling with each level of a row holding
  only a row: it asked such a row for the edges it starts and ends with, and
  each question asked the inner row both again. Nested style switches
  (`\textstyle{` 31 deep took 21 s, from LaTeX or MathML `<mstyle>`) and, in
  `write_expr`, MathML `<apply>`, `<lambda>` or `<mlongdiv>` nested in `<mrow>`
  (110 s at 32 deep) could keep a conversion running for hours within the
  default depth limit. Such a row is now asked once for both edges, so the
  work grows with the square of the nesting at most (depth 64: under a
  millisecond). Output is unchanged.
- The LaTeX writer took time doubling with each level of an n-ary operator
  whose body it writes as a group of its own (`\sum {{}_{c}…}`): it wrote the
  body, found that it began with a group, and wrote it again inside one. In
  `write_expr`, MathML `<mrow>` with `<mo>∑</mo>` in `<apply><power/>` in
  `<mmultiscripts>` with `<mprescripts/>` took 71 s at 28 levels (3.5 KB),
  and `to_latex` of `<munder>` in `<mmultiscripts>` in `<apply><int/>` took
  15 ms at 16 levels, doubling up to the 31 the reader accepts. The body is
  now written once and the group put around it, so the work grows linearly
  with the nesting (under 0.1 ms at 32 levels). Output is unchanged. Past
  the 100 reported messages, the LaTeX writer's diagnostics now count each
  further message once ("1 more colors or characters were dropped"), as
  below them, where writing a body again had counted it again at every
  level.

- **Fixed a stack-overflow denial-of-service in the MTEF reader.** Deeply
  nested MTEF input (PILE/template/line recursion) had no parse-depth limit and
  could abort the process with a stack overflow before the post-parse
  `validate_compact_depth` ran — a ~70 KB input (well inside the 4 MiB budget)
  was enough. The reader now enforces `MAX_PARSE_DEPTH = 128` during parsing,
  matching the other four readers, and rejects deeper input with an error.
- **`MtefReader::parse_bytes` now honors `Config::max_input_bytes`.** The public
  raw-bytes entry point previously bypassed the input-size limit; oversized byte
  slices are now rejected with `Error::InputTooLarge`.
- **Fixed a remotely-triggerable denial-of-service in macro expansion.**
  `\newcommand`/`\def` bodies that expand to a self-replicating macro (e.g.
  `\newcommand{\a}{\a\a}\a`) previously grew the working string exponentially —
  the 64-iteration cap did not bound output size, so a ~30-byte input could
  exhaust memory and CPU. Expansion output is now capped (per input, at least
  1 MiB) and exceeding it returns a `LatexParse` error instead of hanging.
