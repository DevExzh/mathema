# Limits and resources

[Back to README](../README.md)

## Input limits

Readers enforce `Config` limits on untrusted input: `max_input_bytes`
(default 4 MiB), `max_nodes` (default 1,000,000) and `max_depth` (default 128).
One limit is structural and cannot be configured: a single row, argument list
or table holds at most **65,535** items (cells, for a table), because the AST stores child
counts in 16 bits. A wide flat formula, such as a sum of 40,000 terms, fails
with `Error::LimitExceeded { kind: LimitKind::ListLength, .. }`. Plain brace
groups and `<mrow>` are flattened into their row and do not help; split the
formula, or wrap parts in a construct that is kept, such as `\mathord{...}`.

## Application-built ASTs

An editor may reuse a compact subtree. The LaTeX and MathML readers do this
for empty padding slots in spanning table cells. Each use, including repeated roots,
counts toward a ceiling of 1,000,000 expanded nodes. A smaller writer
`Config::max_nodes` also applies. The count includes fence separators,
alignment descriptors and missing rectangular table slots. Expanded text
may occupy up to 4 MiB or the size of the arena's string pool, whichever is
larger. Validation also bounds the cost of overlapping lists to the number
of stored child slots plus 1,000,000. A request control charges for expanded
visits even when validation has already run. Use `RequestControl::scope`
to supply a smaller work budget.

All stored nodes must be acyclic and have valid references. Only reachable
nodes count toward depth and expansion. An operation on one node validates
the subtree starting there. Out-of-range handles and cycles return
`Error::Unsupported`, excessive text returns `Error::InputTooLarge`, and
depth or node limits return `Error::LimitExceeded`. Handles are local indices.
An in-range index copied from another arena names the local entry.

### Public entry points

The following families include module paths and crate-root re-exports.
Each listed suffix applies to the corresponding base name.

| Surface | Operations accepting caller-owned data |
| --- | --- |
| `ast` | `validate_ast_depth`, `validate_ast_depth_with`, `validate_compact_depth`, `validate_compact_depth_with`, `AstArena::add_attrs`, `normalize::{normalize_expr, normalize_compact_expr}` |
| Bridges | `CompactExpr::{from_math_expr, to_math_expr}`, `error::CompactParseResult::{from_parse_result, to_parse_result}` |
| `ast::visit` | `Visitor::{visit_expr, visit_node}`, `MutVisitor::{visit_expr_mut, visit_node_mut}`, `CompactVisitor::{visit_expr, visit_node}`, `CompactMutVisitor::visit_node_mut`, `walk_expr`, `walk_node`, `walk_expr_mut`, `walk_node_mut`, `walk_compact_expr`, `walk_compact_node`, `walk_compact_node_mut` |
| `convert` | `write_expr`, `write_compact_expr`, both also with `_with_diagnostics` |
| `writer` | `Writer::{write, write_compact, write_compact_with_diagnostics}` on `LatexWriter`, `MathmlWriter`, `OmmlWriter`, `UnicodeMathWriter` and `MtefWriter`. All five also have `write_compact_with_limits` and `write_compact_with_diagnostics_and_limits` |
| Format options | `MathmlWriter::write_with_options`, `OmmlWriter::{write_with_options, write_paragraph}`, `MtefWriter::write_compact_with_control`, `MtefWriter::write_bytes` and its `_with_diagnostics`, `_with_limits`, `_with_diagnostics_and_limits`, `_with_control` forms |
| `render` | `layout::layout_expr`, `layout::LayoutBuilder::layout`, `spacing::{classify_node, classify_node_c}`, `prepare_render`, `prepare_render_compact` |
| SVG | `render_to_svg_text`, `render_to_svg_standalone` and deprecated `render_to_svg`, each with heap and `_compact` forms, with or without `_with_limits` or `_with_diagnostics`, plus each `_compact_arena` form. Both `render_to_svg` and `render_to_svg_text` have heap and compact `_with_options` forms. `render_to_svg` also has both `_with_options_and_limits` forms |
| `render::raster` | `render_to_image` and `render_to_image_compact`, each with or without `_with_diagnostics`, and each combination with ordinary or request limits (`_with_limits`, `_with_request_limits`, `_with_diagnostics_and_limits`, `_with_diagnostics_and_request_limits`) |
| `serde` | `Serialize` and `Deserialize` for `MathExpr`, `MathNode` and `FencedItem`, plus `Config::deserialize_ast_slice`. The wire format contains owned trees. Compact handles have no serde representation |

Constructors for nodes, expressions, parse results and `OmmlParagraph` store
their arguments without traversing them. `RenderOptions::is_display` reads
only the display mode. The arena's indexing methods `node`, `node_mut`,
`children` and `str_val` require valid indices. For unverified handles use
`try_node`, `try_node_mut`, `try_node_mut_in_place`, `try_children` and
`try_str_val`. Metadata lookups return `Option`. A `ConvertResult` holds an
immutable reader result. Its methods cannot accept an edited expression.

## Request control

A service can give one conversion a work ceiling and an output-byte limit.
Clones of the request control share the counter and cancellation flag. A
worker can call `cancel()` on its clone to stop the request at a checkpoint.
Use `fork()` for an independent request with a fresh counter and the same ceiling.
Cancelling the parent leaves existing forks running. Text and SVG sinks check
cancellation at entry, exit and at least once per 4 KiB emitted. MTEF polls
at node and glyph boundaries.

```rust
use mathema::{Config, Format, OutputLimits, RequestControl, convert_with_control_and_limits};

let request = RequestControl::with_max_work(50_000);
let mathml = convert_with_control_and_limits(
    "x^2", Format::LaTeX, Format::MathML, &Config::default(),
    &request, &OutputLimits::with_max_bytes(4096),
)?;
Ok::<(), mathema::Error>(())
```

## Serde

With the `serde` feature, ordinary `Deserialize` calls use `Config::default()`
to bound AST nodes, nesting depth and decoded payload. Each top-level AST gets
its own budget, including sibling expressions in a user-defined struct or list.
Use `Config::deserialize_ast_slice(bytes, serde_json::from_slice)` (or a slice
decoder for your format) to apply one budget to the whole document, customize
its limits, and check the original encoded length before decoding.

## Output budgets

Text, MTEF and SVG conversions allow 256 output bytes per input byte, with a
256 KiB minimum and an 8 MiB maximum. Writers given an AST without a source
length use the 8 MiB ceiling. Raster output defaults to 25,165,824 pixels
(96 MiB of RGBA pixels), with an encoded budget of eight bytes per allowed
pixel plus 64 KiB. Set `Config::with_max_output_bytes(Some(n))` for a fixed
budget or pass `None` for unlimited bytes. Explicit per-call limits take
precedence. The low-level layout emitters `emit_svg` and `emit_svg_arena`
return `Result<String>`.

Set the raster area with `Config::with_max_pixels(n)` or
`RasterLimits::with_max_pixels(n)`. `RasterLimits::unlimited()` lifts the
area and encoded-byte budgets. A finite per-call pixel limit preserves any
explicit byte ceiling set on the configuration. The hard 8,192-pixel per-side ceiling applies
to every raster request. The CLI accepts `--max-output-bytes N` on `convert`
and `render`, and `--max-pixels N` on raster-enabled `render`. Both accept
`unlimited`.

How images are fitted to these limits is described in
[Rendering](rendering.md#raster-size).

## Caches

Long-lived workers can call `release_thread_render_cache()` to release their
layout scratch and raster bitmaps (up to 4,096 cached bitmaps and 8 MiB per
thread). `clear_font_caches()` releases the process-wide SVG path cache and
assembled fallback paths. The cache shares paths by physical face and glyph
ID and holds up to 3,968 paths, 128 misses and 4 MiB of path strings. Metrics,
script alternates and outline commands reside in immutable tables.
