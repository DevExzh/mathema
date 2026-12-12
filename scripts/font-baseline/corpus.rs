//! Installed alongside the private versioned trace adapter in a disposable checkout.
use super::*;
use sha2::{Digest, Sha256};
use std::{io::Write as _, path::PathBuf, thread};

// capture.py installs this file in both v1 (infallible) and v2 (checked)
// revisions. A parsed fixture must pass the checked conversion and layout.
trait TraceValue<T> {
    fn trace_value(self) -> T;
}

impl<T> TraceValue<T> for T {
    fn trace_value(self) -> T {
        self
    }
}

impl<T> TraceValue<T> for crate::Result<T> {
    fn trace_value(self) -> T {
        self.unwrap()
    }
}

// Hash complete length-delimited results, including errors. Keep per-input
// columns so a mismatch can be located without distributing corpus contents.
fn field(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

fn svg(hash: &mut Sha256, value: crate::Result<String>) {
    match value {
        Ok(value) => {
            field(hash, b"svg");
            field(hash, value.as_bytes());
        },
        Err(error) => field(hash, format!("error {error:?}").as_bytes()),
    }
}

fn snapshot(path: &Path) -> String {
    let data = fs::read(path).unwrap();
    let name = path.file_name().unwrap().to_str().unwrap();
    let input = Sha256::digest(&data);
    let Ok(text) = std::str::from_utf8(&data) else {
        return format!("{name}\t{input:x}\tinvalid-utf8\n");
    };
    use crate::reader::{Reader, latex::LatexReader};
    let parsed = match LatexReader::parse_compact(text, &crate::error::Config::default()) {
        Ok(v) => v,
        Err(e) => {
            return format!(
                "{name}\t{input:x}\tparse-error\t{:x}\n",
                Sha256::digest(format!("{e:?}"))
            );
        },
    };
    let mut row = format!("{name}\t{input:x}\tparsed");
    let compact = &parsed.expr;
    let heap: crate::MathExpr = compact.to_math_expr().trace_value();
    for display in [false, true] {
        let options = RenderOptions {
            display_mode: Some(display),
            ..Default::default()
        };
        let style = if display {
            style::MathStyle::Display
        } else {
            style::MathStyle::Text
        };
        let mut trace = String::new();
        let root: LayoutBox = layout::layout_expr(&heap, style, &options).trace_value();
        heap_trace(&mut trace, &root);
        let mut arena = LayoutArena::new();
        let root: LayoutBoxId = layout::LayoutBuilder::new(style, &options)
            .layout(&mut arena, compact)
            .trace_value();
        trace.push_str("arena\n");
        arena_trace(&mut trace, &arena, root);
        write!(row, "\t{:x}", Sha256::digest(trace)).unwrap();

        let mut geometry = Sha256::new();
        let prepared = prepare_render_compact(compact, &options);
        match &prepared {
            Ok(p) => {
                let bits = p.geometry(&options).map(|g| {
                    [
                        g.width_px,
                        g.height_px,
                        g.baseline_px,
                        g.depth_px,
                        g.view_box_x_px,
                    ]
                    .map(f64::to_bits)
                });
                field(&mut geometry, format!("{bits:?}").as_bytes());
                field(
                    &mut geometry,
                    format!("{:?}", p.svg_diagnostic_records(&options)).as_bytes(),
                );
            },
            Err(e) => field(&mut geometry, format!("prepare {e:?}").as_bytes()),
        }
        write!(row, "\t{:x}", geometry.finalize()).unwrap();
        for mode in [SvgMode::Standalone, SvgMode::Text] {
            let mut hash = Sha256::new();
            let result = match mode {
                SvgMode::Standalone => render_to_svg_standalone_with_diagnostics(&heap, &options),
                SvgMode::Text => render_to_svg_text_with_diagnostics(&heap, &options),
            };
            match result {
                Ok((output, diagnostics)) => {
                    field(&mut hash, format!("{diagnostics:?}").as_bytes());
                    svg(&mut hash, Ok(output));
                },
                Err(e) => svg(&mut hash, Err(e)),
            }
            let opts = SvgOptions::new(options.clone()).with_mode(mode);
            svg(
                &mut hash,
                render_to_svg_compact_with_options(compact, &opts),
            );
            if let Ok(p) = &prepared {
                let control = crate::RequestControl::with_max_work(usize::MAX);
                svg(&mut hash, control.run(|| p.to_svg_with_svg_options(&opts)));
                field(&mut hash, &(control.work() as u64).to_le_bytes());
                let limit = SvgLimits::with_max_bytes(2048);
                svg(
                    &mut hash,
                    p.to_svg_with_svg_options_and_limits(&opts, &limit),
                );
            }
            write!(row, "\t{:x}", hash.finalize()).unwrap();
        }
    }
    row.push('\n');
    row
}

#[test]
fn corpus_comparison() {
    let dir = PathBuf::from(std::env::var_os("MATHEMA_FONT_CORPUS").unwrap());
    let out = std::env::var_os("MATHEMA_FONT_SNAPSHOT").unwrap();
    let mut paths: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    let jobs = thread::available_parallelism().unwrap().get().min(8);
    let mut out = std::io::BufWriter::new(fs::File::create(out).unwrap());
    thread::scope(|scope| {
        let workers: Vec<_> = paths
            .chunks(paths.len().div_ceil(jobs))
            .map(|chunk| {
                thread::Builder::new()
                    .stack_size(16 << 20)
                    .spawn_scoped(scope, || {
                        chunk.iter().map(|p| snapshot(p)).collect::<String>()
                    })
                    .unwrap()
            })
            .collect();
        for worker in workers {
            out.write_all(worker.join().unwrap().as_bytes()).unwrap();
        }
    });
    out.flush().unwrap();
}
