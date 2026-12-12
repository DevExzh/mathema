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
