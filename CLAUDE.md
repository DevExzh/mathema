# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Build & Test Commands

```sh
cargo build                          # core library (no optional features)
cargo build --features render        # with SVG rendering
cargo build --features raster        # with PNG/JPEG rendering (implies render)
cargo build --features font-embed     # SVG with embedded font paths (standalone)
cargo build --features "render,serde,wasm"  # all optional features

cargo test                           # unit + integration tests (core only)
cargo test --features render         # include SVG render tests
cargo test --features raster         # include raster render tests
cargo test --features font-embed     # include font embedding tests
cargo test --test round_trip         # single integration test file
cargo test convert::tests::latex_to_mathml  # single test by name

cargo clippy --all-targets --features raster,serde  # lint with all compilable features
cargo bench                          # criterion benchmarks
```

Fuzz targets live in `fuzz/` (one per reader): `cargo +nightly fuzz run fuzz_latex`, etc.

## Architecture

```
Input string ──Reader──▶ MathExpr (AST) ──Writer──▶ Output string
                              │
                         LayoutBox tree ──emit──▶ SVG   (feature: render)
                              │
                         rasterize ──▶ PNG/JPEG         (feature: raster)
```

**AST** (`src/ast/mod.rs`): `MathExpr` holds `Vec<MathNode>` + `DisplayStyle`. `MathNode` is a 30-variant enum covering the union of all formats. `normalize.rs` canonicalizes the AST between parse and write. `visit.rs` provides a visitor trait.

**Caller-built ASTs** ([entry points](docs/limits.md#application-built-asts)): every public entry point that follows caller-supplied handles calls exactly one check first: `validate_compact_graph` (caller-owned arena: handles, cycles, and depth/node/byte limits on the expansion, one pass over the stored nodes, memoised in the arena until a mutable access or an append), `validate_trusted_depth` (reader output) or `validate_ast_depth` (heap trees). The node limit is `max(min(max_nodes, 1M), stored size)` and the byte limit `max(4 MiB, stored text)`, so a tree, and the readers' shared empty-row table padding, always pass; debug builds assert that every reader result passes the public check. Use `tree_for_rewrite` before changing shared links. Visitor hooks take a single-use `Walk<'_>` borrowed from the checked call (`visit_expr`, `visit_root`, or their `_mut` forms). Pass it to `walk_*` with the same node and arena. Start another checked call to visit a different tree. In a compact mutable hook, inspect the `CompactEdit` first and call `with_mut` only for a write, using the handle it supplies. This keeps unedited table padding shared. `MathExpr` drops with bounded recursion (`detach_deep_subtrees`); a lone `MathNode` drops recursively.

**Reader trait** (`src/reader/mod.rs`): `fn parse(input: &str, config: &Config) -> Result<ParseResult>`. One implementation per format in `src/reader/{latex,mathml,omml,mtef,unicode_math}.rs`. LaTeX and UnicodeMath use `nom` combinators; MathML and OMML use `quick-xml`.

The MathML reader handles **both Presentation and Content MathML**. Content forms (`<apply>`, `<ci>`, `<cn>`, `<plus/>`, `<sin/>`, `<int/>`, `<matrix>`, `<piecewise>`, …) are lowered to the same presentation AST by `src/reader/mathml/content.rs` (a submodule of `mathml`, so it reuses the parser's private arena/helpers). Named character references (`&alpha;`, `&InvisibleTimes;`, the full ~2100-entry W3C set) resolve via `src/unicode/entities.rs` (auto-generated `phf` map) through `unicode::resolve_entity`; the reader's `unescape_text`/`unescape_attr` apply it to text and attributes. Math "invisible" operators (U+2061–2064, zero-width controls) render as zero-width kerns — see `render::layout::is_invisible_char`. U+2061 FUNCTION APPLICATION is kept where the input has it and never synthesized (TeX's `\sin x` has none); `Config::function_intent` (off by default) instead makes the MathML writer group an unfamiliar named function and its plain argument in `<mrow intent="$f:function($x)">` with `arg="f"`/`arg="x"` (`writer/mathml.rs`, "Function application intent"), which the reader splices back into the surrounding row only in exactly that shape (no other attribute; a head the writer marks with `arg="f"`, then an operand or fence with `arg="x"`; no `intent` on either child, neither an `mo`/`mtext`/`mspace`); `fit_applications` drops applications that would nest past the reader's `MAX_PARSE_DEPTH`; `MathmlProfile::Standard` (MathML 3) never writes intent and warns when the option is set. Use `cargo run --example mathml_audit --features render -- <dir>` to audit a corpus (e.g. the W3C `testsuite`). Likewise `cargo run --release --example mtef_audit --features render -- <dir> <out.tsv>` audits a directory of MTEF `*.bin` files (bare MTEF, OLE `Equation Native` streams, or OLE compound files holding one equation; the bounded CFB reader is `src/reader/mtef/ole.rs`): it prints counts of versions, Strict results, Lenient diagnostics and MTEF→MTEF / →LaTeX / →OMML round trips (compared by MathML), and writes one TSV row per file.

**Writer trait** (`src/writer/mod.rs`): `fn write(expr: &MathExpr, config: &Config) -> Result<String>`. Mirror structure in `src/writer/`. Both UnicodeMath paths use `src/writer/unicode_math/lists.rs` to bound lists as emitted. Inline rows and styles share their parent list. A closed group counts as one operand after its own list has been checked. Matrix padding counts toward the 65,535-cell limit.

**Render pipeline** (`src/render/`, feature-gated):
- `style.rs` — TeX math styles (Display/Text/Script/ScriptScript)
- `params.rs` — TeX typesetting constants from the TeXBook
- `font_data.rs` expands `mathema_fonts::include_fonts!`. The host generator reads the 13 original OTFs and emits immutable glyph, cmap, MATH and outline tables. Font parsing finishes at compile time.
- `metrics.rs` and `fonts_registry.rs` select the physical glyph and its metrics for each logical `FontId`. `\text` and `\mathrm` use Roman, `\mathbf` uses Roman bold, `\mathsf` uses sans and `\mathtt` uses mono. Script, fraktur and double-struck use the Math character map. Math also supplies constants, stretchy delimiters, operator variants and italic corrections.
- `layout.rs` — recursive layout producing a `LayoutBox` tree (TeXBook Rules 11-18)
- `spacing.rs` — inter-atom spacing per Knuth's spacing table
- `emit.rs` — SVG serialization from positioned layout boxes
- `glyph_fallback.rs` — characters no embedded face covers (O(1) coverage bitset, checked when glyph boxes and text runs are laid out): substitute in-font code point → Latin Modern text face → data-driven `RECIPES` (transformed/composed in-font outlines, emitted as a filled `SvgPath` so all backends match) → notdef (SVG keeps `<text>`, raster draws a hollow box). Add a missing symbol by adding one recipe row
- `glyph_variants.rs` — OpenType MATH-table size variants (stretchy delimiters, display large operators); shared by the raster and embedded-SVG emitters so both draw the same glyphs
- `font_embed.rs` / `subset.rs` — format compiled outline commands and gather the glyphs used by standalone SVG
- `svg_writer.rs` — standalone SVG with embedded `<path>` glyph outlines (under `render`)
- `raster.rs` — tiny-skia fills bounded 4× character masks and direct variant paths for the PNG and JPEG encoders

**SVG output modes:** `ConvertResult::to_svg()` produces a **standalone, embedded-outline SVG** (Latin Modern Math glyph outlines as `<path>`/`<use>`), so it renders identically everywhere and **visually matches the PNG/JPEG output** (the shared layout pass + identical outlines + identical MATH-table variant glyphs). `ConvertResult::to_svg_text()` produces the older `<text>`-based SVG that depends on client-side fonts. SVG↔PNG parity is guarded by `tests/svg_png_parity.rs` (rasterizes the SVG with `resvg` and pixel-compares against the PNG).

**Render performance notes:**
- SVG path strings (radical, scaled KaTeX accents) are built during layout with `layout::fmt_fixed4` / `fmt_fixed4_trim` — manual fixed-point formatters that avoid `core::fmt`'s `{:.4}` float path (~300 ns/value). This cut `\sqrt` layout ~12× and wide accents (`\widehat`/`\widetilde`) ~6×.
- `font_embed.rs` shares formatted SVG paths by physical face and glyph ID. The cache allows 3,968 paths, 128 misses and 4 MiB of retained path strings. `clear_font_caches()` releases this storage and the assembled fallback paths.
- The LaTeX parser pre-sizes its arena from the input length and borrows the input on the common no-macro path (`preprocess_cow`).

**Unicode tables** (`src/unicode/`): `symbols.rs` and `operators.rs` are `phf` perfect-hash maps for symbol/operator lookup. `fonts.rs` has embedded font metrics.

**LaTeX package support** (`src/latex/`): a curated set of LaTeX packages (MathJax-style) is supported via three seams:
- `packages/` — a per-package registry (`mod.rs` aggregates one file per package). Each file exports `MACROS: &[(name, nargs, body)]` (builtin macros seeded into the preprocessor before parsing; user `\newcommand` overrides them) and `SYMBOLS: &[(name, unicode, SymbolClass)]` (consulted by the parser's unknown-command fallback after the core PHF tables miss). Macro/symbol packages live entirely here: amsfonts, amssymb, bbm, bboldx, braket, dsfont, extpfeil, gensymb, mathtools, physics, textcomp, units, upgreek (`amsbsy` and `centernot` are placeholder stubs whose behavior is implemented in `parse.rs`). Add a package by filling one stub file.
- `mhchem.rs` / `siunitx.rs` — mini-language translators (`\ce`/`\pu`, `\SI`/`\num`/`\si`/`\ang`/`\qty`/`\unit`) that rewrite their argument into standard LaTeX and re-parse it. One dispatch arm each in `parse.rs` (`parse_package_translation`); a rewrite that does not re-parse (mhchem itself writes `\pu{m_2}` as `\mathrm{m_^{2}}`) is an error when strict and a warning plus the source kept as text when lenient. `\pu` is a port of mhchem's `pu`/`pu-2`/`pu-9,9` machines (`mhchem/pu.rs`, byte-for-byte KaTeX 0.16.47 output: numbers with powers/uncertainty/exponent first, then unit text where a number after a unit is its exponent and `_`/`^` are TeX scripts). `\ce` gives a base at most one sub- and one superscript (a further one goes on `{\vphantom{X}}`, a bare charge after a superscript merges into it), so it never writes a double script.
- New environments/commands in `parse.rs` that **compose existing `CompactNode` variants** (no new variant): amscd `CD`, cases `numcases`/`subnumcases`, `empheq`, colortbl (`\cellcolor`/`\rowcolor`/`\columncolor` → `Boxed` cell backgrounds), bussproofs `prooftree` (→ `Array`+`Rule`), xypic `\xymatrix`, and real `color`/`xcolor` (`\color` switch, `\definecolor`, `red!50!blue` mixing → resolved into the existing `Color`/`Boxed` nodes; resolution helpers in `render/css_colors.rs`).

**Fidelity contract** (`docs/fidelity.md`): the construct × destination loss matrix. `tests/fidelity_matrix.rs` parses its table and checks every cell (kept / approx. / dropped / rejected / read / silent) against the writers' diagnostics and, for kept cells, against the read-back (same SVG under `render`; RoundTrip MathML and LaTeX also the same MathML tree; Standard = RoundTrip minus `data-*`, with its Info note). Dropped cells name a marker that must be gone. A writer change that adds, removes or rewords a loss, or loses something new silently, must update the table; each cell describes its row's example, so split a row whose family is not uniform.

**Config** (`src/error.rs`): `Strictness::Strict` (default) rejects malformed input; `Strictness::Lenient` recovers and collects diagnostics.

**Undefined LaTeX commands** (`src/ast/undefined.rs`): a control word no table, package or macro defines falls through `dispatch_command` to `undefined_command`, which builds `CompactNode::UndefinedCommand { name, arguments }` (`MathNode::UndefinedCommand`), taking the brace groups directly after it as `Row` arguments unless the command is itself a single-token argument (`\frac\foo{a}{b}`: `parse_single_token` sets `single_token`, so no group is parsed and discarded). It reports one warning per name (`undefined control sequence \foo`, `misplaced control sequence \end` for context commands, capped at 100 names plus a summary; spans are found in the source when preprocessing rewrote it). A builtin macro name reaching the fallback (text the preprocessor never saw) keeps the old identifier spelling instead. The LaTeX writer, by default (`Config::undefined_commands = UndefinedCommands::Escape`), writes it as inert text `\mathord{\text{\textbackslash{}foo}\{a\}}`; with `UndefinedCommands::Keep` it spells it back live (context commands other than `\end` braced with their groups). MathML writes/reads `<merror><mtext>\foo</mtext><mrow>…</mrow></merror>`; layout draws the name in `#cc0000`. Dangerous commands (`is_dangerous_command`, lists in `src/ast/dangerous.rs`: engine primitives, kernel and package commands, `\begin`/`\end`) never become a live command in either mode (defence in depth: `Keep` is not a sandbox), and every writer writes a name as a command only if `writes_as_command` (= `latex::parse::reads_as_undefined_command`, the shared predicate the MathML reader also uses) holds. The writer's `LatexBuffer::finish` puts `\relax`/a space after each live command whose next emitted character is `{`/a letter. Text mode (`\text{\foo}`) still drops such commands silently.

**Public API** (`src/convert.rs`): `convert()` one-liner and `from_latex()` / `from_mathml()` / etc. builder pattern returning `ConvertResult` for multi-format output.

**WASM bindings** (`src/wasm/`, feature `wasm`): `MathemaConverter`/`ParsedMath` expose `toLatex`/`toMathml`/`toOmml`/`toUnicodeMath`/`toMtef` plus, under `wasm,render`, `toSvg(fontSizePx, display)` (standalone embedded-outline SVG) and `toSvgText(...)`. Build both binaries and the shared ES module with `node wasm/build-npm.mjs`.

**Web app** (`web/`): a static, **TypeScript** SvelteKit single-page app (`adapter-static`, `ssr=false`) that serves the renderer + converter entirely client-side via the WASM package. `web/src/lib/mathema.ts` loads the module once; `web/src/routes/+page.svelte` (`<script lang="ts">`) is the UI. See `web/README.md` for build/run steps (`bun install && bun run wasm && bun run dev`). The generated `wasm/pkg/` is a build artifact (git-ignored).

## Feature Flags

| Feature  | Gate                | Deps added                            |
|----------|---------------------|---------------------------------------|
| `render` | SVG output                            | `mathema-fonts` (host macro), `unicode-width`   |
| `raster` | PNG/JPEG output     | `tiny-skia`, `png`, `jpeg-encoder` (implies `render`) |
| `font-embed` | Alias of `render`, including standalone SVG | — |
| `serde`  | AST serialization   | `serde`                               |
| `wasm`   | WASM bindings       | `wasm-bindgen`                        |

## Rust Edition

Edition 2024 — builds on stable Rust 1.88+ (the MSRV declared in `Cargo.toml`); nightly is only required for `cargo fuzz`.
