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

The LaTeX reader checks `max_depth` across the entire expression. Each
`\UnaryInfC` in a `prooftree` adds two levels (an array and a cell). With
single-letter premises and conclusions, 64 steps fit at the default limit.
Adding a 65th step or placing the 64-step proof inside `\frac` returns
`Error::LimitExceeded` with `LimitKind::Depth` in both `Strict` and `Lenient`
mode.

## Application-built ASTs

An application can build a compact arena (`AstArena`, `CompactExpr`) or a
heap tree (`MathExpr`, `MathNode`) itself. Every public operation that
follows its handles or recurses into it checks it first, once per call, and
returns an error instead of looping, panicking or exhausting the stack.

### Compact arenas

All stored nodes, including dead ones left by edits, must have valid node,
list and string handles, and the graph must be acyclic. Out-of-range handles
and cycles return `Error::Unsupported`. Handles are local indices: an
in-range index copied from another arena names the local entry.

A node may be shared: several handles may name it. Consumers visit and write
a shared node once per occurrence, as in the heap tree the arena expands to.
The check bounds that expansion against what is stored:

- Depth: only nodes reachable from the roots count, roots at depth 0, at
  most `Config::max_depth` (at most 128) levels below.
- Nodes: the occurrences reachable from the roots may number at most
  1,000,000 (or a smaller `Config::max_nodes`) or the stored size,
  whichever is larger. The stored size counts each node, fence separator and
  alignment descriptor once, plus one per child handle. A tree therefore
  always passes, and so does a node shared by handle only as a leaf (the
  readers' table padding is such a node): each of its occurrences is a stored
  handle. Only sharing an interior subtree can exceed the limit. A missing
  rectangular table slot is no node: every consumer pads a short row.
- Text: the occurrences' text may total at most 4 MiB or the stored text
  (each node's own text once), whichever is larger. `InputTooLarge`
  reports it.

Depth and node limits return `Error::LimitExceeded`. The same check accepts
every tree the readers return, so an expression `ConvertResult` writes can
also be passed to every public compact API; debug builds assert this for each
parse.

A check is one pass over the stored nodes. It charges a `RequestControl` a
quarter unit per stored node or per reachable occurrence, whichever are
more, plus one unit per occurrence beyond the stored size, which only
sharing creates. The result is kept with the arena until a mutable access to
a node or an append, so checking the same unchanged expression again skips
the pass. It still charges the same: a request costs the same whether or not
an earlier call checked its tree, so a prepared render and a direct one of the
same expression meet a work limit at the same unit.

Renderers check the graph for a compact expression and the depth for a heap
tree. When a renderer compacts a heap tree, it also checks the resulting
arena's depth before charging for layout. Compaction can add levels for
attributes and table cells.

`AstArena::add_attrs` follows only lists and table cells and checks only
that path. An operation on one node (`CompactVisitor::visit_root`,
`spacing::classify_node_c`) checks the arena and the subtree there.

### Heap trees

A heap tree is checked for depth with `validate_ast_depth` (at most 128
levels; an `Attributed` wrapper is no level of its own), iteratively, so even
a very deep tree is rejected on a small stack. `normalize_expr` normalizes
any tree within that depth, however wide its lists.

Outside a `RequestControl::scope`, direct PNG and JPEG rendering lays out
and paints a heap tree without compacting it if it has no node attributes.
Prepared renders, controlled renders and trees with node attributes use the
compact layout. This matters near the depth limit. For example, 65 nested
one-cell arrays around a letter have heap depth 65. Compaction adds a row
per cell, so the compact depth is 130 and exceeds the limit of 128.

`MathExpr` drops its nodes with bounded recursion at any depth, as does
`MathNode::drop_iteratively`. A `MathNode` dropped on its own, and the
derived `Clone`, `Debug` and `PartialEq`, recurse once per level. Every
reader and serde produce trees at most 128 deep, which is safe for each of
them on any thread with 64 KiB of stack or more. A deeper tree that an
application builds must stay within these measured depths, or be checked with
`validate_ast_depth` first (`Sqrt`/`Row` chain, x86-64, Rust 1.98):

| Operation | Release, 2 MiB | Release, 8 MiB | Debug, 2 MiB | Debug, 8 MiB |
| --- | ---: | ---: | ---: | ---: |
| `Clone` | 5,400 | 21,700 | 650 | 2,600 |
| `Debug` | 7,000 | 28,300 | 1,150 | 4,750 |
| `PartialEq` | 64,000 | 260,000 | 1,000 | 4,000 |
| `Drop` of a lone `MathNode` | 21,500 | 87,000 | 13,500 | 54,500 |
| `Drop` of a `MathExpr` | any | any | any | any |

### Visitors

A checked entry point (`visit_expr`, `visit_root`, or their `_mut` forms)
validates the tree once. Each node hook gets a single-use `Walk<'_>` that
borrows the state of that call. Pass it to the matching `walk_*` function
with the node and arena the hook received. A different node or arena skips
the descent and makes the entry point return `Error::Unsupported`. Start a
new checked walk to visit another tree, even inside a hook.

The token bounds recursion to `Walk::MAX_DEPTH` (260) levels. A
mutable walk whose edits deepen the tree past that does not descend further,
so it cannot overflow the stack, and its entry point returns
`Error::LimitExceeded` with `LimitKind::Depth` (limit `Walk::MAX_DEPTH`)
after visiting the rest of the tree. A compact edit that leaves a handle
naming no node or list returns `Error::Unsupported` the same way. Edits made
before the error are kept.

`CompactMutVisitor` checks the full expansion against the same node and
text limits before the first hook. It visits each occurrence, including
shared empty rows used for table padding. Read through `CompactEdit::node`
and `CompactEdit::arena` without copying. For a write, call
`edit.with_mut(|arena, id| …)` and use the handle supplied to the closure.
Edit children through their own hooks because they may still be shared.

On a shared graph the first write copies just that occurrence. The walker
updates the path back to it, storing a new list only where a handle changed.
`visit_root_mut` keeps the root handle in place. If the checked subtree is
a tree, edits to its nodes are visible to any references from outside it.
Fence separators are metadata and get a private handle on a write.

An edit can link in a subtree that the original roots never reached.
The walker counts the occurrences and text it visits against the limits
at entry, so copies cannot raise those limits during the walk. It stops
before a hook would exceed either limit. The next checked call validates
the edited graph.

### Public entry points

The following families include module paths and crate-root re-exports.
Each listed suffix applies to the corresponding base name.

| Surface | Operations accepting caller-owned data |
| --- | --- |
| `ast` | `validate_ast_depth`, `validate_ast_depth_with`, `validate_compact_depth`, `validate_compact_depth_with`, `AstArena::add_attrs`, `normalize::{normalize_expr, normalize_compact_expr}` |
| Bridges | `CompactExpr::{from_math_expr, to_math_expr}`, `error::CompactParseResult::{from_parse_result, to_parse_result}` |
| `ast::visit` | `Visitor::{visit_expr, visit_root}`, `MutVisitor::{visit_expr_mut, visit_root_mut}`, `CompactVisitor::{visit_expr, visit_root}`, `CompactMutVisitor::{visit_expr_mut, visit_root_mut}`, `walk_expr`, `walk_expr_mut`, `walk_compact_expr`, `walk_compact_expr_mut`. The per-node `visit_*` hooks and `walk_*` functions take a `Walk<'_>` scoped to the checked call |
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

The layout box arena and SVG emitters (`render::arena::LayoutArena`,
`render::emit::emit_svg*`, hidden from the API documentation) are not on
this list. They trust their box ids, child spans and graph shape. They do not
detect cycles, and they recurse once per box level. Pass them only layouts
that `layout_expr` or `LayoutBuilder::layout` produced. Use `prepare_render`
or a `render_to_*` function for application-built expressions.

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

For PNG and JPEG, put the render call inside `RequestControl::scope` to
apply its work ceiling. `RasterRequestLimits::with_request_control` shares
the cancellation flag alone. Direct rendering charges the AST before
layout, then the resulting boxes and child references before diagnostics
or painting. A prepared render pays the first charge during preparation
and the second for each output. Include preparation in the scope to
budget both. Layout itself runs as one step between checkpoints.

The first render of a `ConvertResult` with leading scripts such as `^2 x`
also pays for attaching those scripts to their base. Later renders reuse
the normalized tree.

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

The encoded-byte limit applies to the image file. Peak memory also includes
the layout, the four-byte-per-pixel canvas and encoder scratch space. PNG
and JPEG convert pixels in place in the canvas buffer.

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
