//! The default depth limit leaves room on a small stack.
//!
//! Every reader, at the deepest nesting it accepts and far past it, and every
//! writer and renderer of what it read, runs here on a thread with three
//! quarters of a small stack: 2 MiB (a spawned thread's default) in an
//! unoptimized build, 1 MiB (the WebAssembly default) in an optimized one.
//! The quarter left over is the margin. A change that makes a recursive
//! frame larger than the budget allows overflows one of these threads, and
//! the abort names it: `thread '<input> → <stage> on 1536 KiB' has
//! overflowed its stack`. Make the frame smaller (move code that does not
//! recurse out of the recursive function) rather than the budget larger.
//!
//! `cargo test --test stack_budget` checks the unoptimized budget;
//! `cargo test --release --features raster --test stack_budget` the optimized
//! one, with every renderer (CI runs both).

use mathema::error::{Config, Error, LimitKind};
use mathema::reader::Reader;
use mathema::{ConvertResult, Format, MathExpr};

/// Three quarters of 2 MiB in an unoptimized build, of 1 MiB otherwise.
const BUDGET: usize = if cfg!(debug_assertions) {
    3 << 19
} else {
    3 << 18
};

#[derive(Clone, Copy, Debug)]
enum Source {
    Latex,
    UnicodeMath,
    Mathml,
    Omml,
    /// Binary MTEF.
    Mtef,
}

fn nested(open: &str, core: &str, close: &str, depth: usize) -> String {
    format!("{}{core}{}", open.repeat(depth), close.repeat(depth))
}

fn mathml(body: String) -> String {
    format!(r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{body}</math>"#)
}

fn omml(body: String) -> String {
    format!(
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{body}</m:oMath>"#
    )
}

const RUN: &str = "<m:r><m:t>x</m:t></m:r>";

/// The deepest input of each shape a reader accepts.
fn accepted() -> Vec<(&'static str, Source, Vec<u8>)> {
    use Source::*;
    let text = |s: String| s.into_bytes();
    vec![
        (
            "LaTeX \\frac",
            Latex,
            text(nested(r"\frac{", "x", "}{y}", 127)),
        ),
        (
            "LaTeX \\left(",
            Latex,
            text(nested(r"\left(", "x", r"\right)", 127)),
        ),
        ("LaTeX x^{", Latex, text(nested("x^{", "x", "}", 127))),
        ("LaTeX \\hat{", Latex, text(nested(r"\hat{", "x", "}", 127))),
        (
            "LaTeX \\overbrace{",
            Latex,
            text(nested(r"\overbrace{", "x", "}", 64)),
        ),
        (
            "LaTeX matrix",
            Latex,
            text(nested(r"\begin{matrix}", "x", r"\end{matrix}", 64)),
        ),
        (
            "UnicodeMath (",
            UnicodeMath,
            text(nested("(", "x", ")", 128)),
        ),
        (
            "UnicodeMath √(",
            UnicodeMath,
            text(nested("\u{221A}(", "x", ")", 128)),
        ),
        (
            "UnicodeMath x^(",
            UnicodeMath,
            text(nested("x^(", "x", ")", 128)),
        ),
        (
            "UnicodeMath 1/(",
            UnicodeMath,
            text(nested("1/(", "x", ")", 128)),
        ),
        (
            "UnicodeMath (x)̂",
            UnicodeMath,
            text(nested("(", "x", ")\u{0302}", 128)),
        ),
        (
            "UnicodeMath ∑▒(",
            UnicodeMath,
            text(nested("\u{2211}\u{2592}(", "x", ")", 64)),
        ),
        // Parenthesized denominators and invisible groups are levels of
        // recursion but only the fractions are levels of the tree.
        (
            "UnicodeMath 1/(〖",
            UnicodeMath,
            text(nested("1/(\u{3016}", "x", "\u{3017})", 128)),
        ),
        (
            "UnicodeMath 1/(▭(",
            UnicodeMath,
            text(nested("1/(\u{25AD}(", "x", "))", 64)),
        ),
        (
            "MathML mfrac",
            Mathml,
            text(mathml(nested(
                "<mfrac><mn>1</mn>",
                "<mi>x</mi>",
                "</mfrac>",
                127,
            ))),
        ),
        (
            "MathML apply",
            Mathml,
            text(mathml(nested(
                "<apply><plus/><cn>1</cn>",
                "<ci>x</ci>",
                "</apply>",
                127,
            ))),
        ),
        (
            "MathML mstyle",
            Mathml,
            text(mathml(nested(
                r#"<mstyle mathcolor="red">"#,
                "<mi>x</mi>",
                "</mstyle>",
                127,
            ))),
        ),
        (
            "MathML mtable",
            Mathml,
            text(mathml(nested(
                "<mtable><mtr><mtd>",
                "<mi>x</mi>",
                "</mtd></mtr></mtable>",
                64,
            ))),
        ),
        (
            "OMML d",
            Omml,
            text(omml(nested("<m:d><m:e>", RUN, "</m:e></m:d>", 128))),
        ),
        (
            "OMML f",
            Omml,
            text(omml(nested(
                "<m:f><m:num>",
                RUN,
                &format!("</m:num><m:den>{RUN}</m:den></m:f>"),
                128,
            ))),
        ),
        (
            "OMML nary",
            Omml,
            text(omml(nested(
                "<m:nary><m:sub/><m:sup/><m:e>",
                RUN,
                "</m:e></m:nary>",
                128,
            ))),
        ),
        ("MTEF fraction", Mtef, deepest_mtef()),
    ]
}

/// Nesting far past every limit, which each reader must refuse within the
/// budget.
fn refused() -> Vec<(&'static str, Source, Vec<u8>)> {
    use Source::*;
    let text = |s: String| s.into_bytes();
    const DEEP: usize = 20_000;
    vec![
        (
            "LaTeX \\frac",
            Latex,
            text(nested(r"\frac{", "x", "}{y}", DEEP)),
        ),
        (
            "LaTeX \\left(",
            Latex,
            text(nested(r"\left(", "x", r"\right)", DEEP)),
        ),
        (
            "LaTeX matrix",
            Latex,
            text(nested(r"\begin{matrix}", "x", r"\end{matrix}", DEEP)),
        ),
        (
            "UnicodeMath √(",
            UnicodeMath,
            text(nested("\u{221A}(", "x", ")", DEEP)),
        ),
        (
            "UnicodeMath 1/(",
            UnicodeMath,
            text(nested("1/(", "x", ")", DEEP)),
        ),
        // Built in a loop, not by recursion.
        (
            "UnicodeMath ∑▒(",
            UnicodeMath,
            text(nested("\u{2211}\u{2592}(", "x", ")", DEEP)),
        ),
        (
            "UnicodeMath 1/(∑▒(",
            UnicodeMath,
            text(nested("1/(\u{2211}\u{2592}(", "x", "))", DEEP)),
        ),
        (
            "UnicodeMath 1/(〖",
            UnicodeMath,
            text(nested("1/(\u{3016}", "x", "\u{3017})", DEEP)),
        ),
        (
            "UnicodeMath 1/1/…",
            UnicodeMath,
            text(format!("{}x", "1/".repeat(DEEP))),
        ),
        (
            "UnicodeMath x̂̂…",
            UnicodeMath,
            text(format!("x{}", "\u{0302}".repeat(DEEP))),
        ),
        (
            "MathML mtable",
            Mathml,
            text(mathml(nested(
                "<mtable><mtr><mtd>",
                "<mi>x</mi>",
                "</mtd></mtr></mtable>",
                DEEP,
            ))),
        ),
        (
            "MathML mfrac",
            Mathml,
            text(mathml(nested(
                "<mfrac><mn>1</mn>",
                "<mi>x</mi>",
                "</mfrac>",
                DEEP,
            ))),
        ),
        (
            "OMML nary",
            Omml,
            text(omml(nested(
                "<m:nary><m:sub/><m:sup/><m:e>",
                RUN,
                "</m:e></m:nary>",
                DEEP,
            ))),
        ),
        ("MTEF fraction", Mtef, mtef_fractions(DEEP)),
    ]
}

/// MTEF of `\frac` nested as deep as the MTEF writer writes it.
fn deepest_mtef() -> Vec<u8> {
    let mut depth = 64;
    loop {
        let latex = nested(r"\frac{", "x", "}{y}", depth);
        if let Ok(bytes) = mathema::from_latex(&latex)
            .and_then(|parsed| parsed.to_mtef_bytes(&mathema::MtefWriteOptions::default()))
        {
            return bytes;
        }
        depth -= 1;
    }
}

/// MTEF 5 holding `depth` fractions, each in the numerator of the one before
/// and none ended: the header and first line of the equation `x` as the
/// writer writes it, then a fraction template and a line record per level.
fn mtef_fractions(depth: usize) -> Vec<u8> {
    let x = mathema::from_latex("x")
        .and_then(|parsed| parsed.to_mtef_bytes(&mathema::MtefWriteOptions::default()))
        .unwrap();
    // The first LINE record of the equation: tag 1, options 0.
    let line = x
        .windows(3)
        .position(|w| w == [0x0A, 0x01, 0x00])
        .expect("the equation's first line")
        + 3;
    let mut bytes = x[..line].to_vec();
    for _ in 0..depth {
        // TMPL (tag 3), options 0, fraction selector 11, variation 0,
        // template options 0, then the LINE of its numerator.
        bytes.extend_from_slice(&[0x03, 0x00, 0x0B, 0x00, 0x00, 0x01, 0x00]);
    }
    bytes
}

fn parse(source: Source, input: &[u8]) -> mathema::Result<ConvertResult> {
    let config = Config::default();
    let text = || std::str::from_utf8(input).unwrap();
    match source {
        Source::Latex => mathema::from_latex_with(text(), &config),
        Source::UnicodeMath => mathema::from_unicode_math_with(text(), &config),
        Source::Mathml => mathema::from_mathml_with(text(), &config),
        Source::Omml => mathema::from_omml_with(text(), &config),
        Source::Mtef => mathema::from_mtef_bytes_with(input, &config),
    }
}

/// The heap tree the reader of `source` builds (the [`Reader`] interface).
fn read_heap(source: Source, input: &[u8]) -> mathema::Result<MathExpr> {
    use mathema::reader::{
        latex::LatexReader, mathml::MathmlReader, mtef::MtefReader, omml::OmmlReader,
        unicode_math::UnicodeMathReader,
    };
    let config = Config::default();
    let text = || std::str::from_utf8(input).unwrap();
    match source {
        Source::Latex => LatexReader::parse(text(), &config),
        Source::UnicodeMath => UnicodeMathReader::parse(text(), &config),
        Source::Mathml => MathmlReader::parse(text(), &config),
        Source::Omml => OmmlReader::parse(text(), &config),
        Source::Mtef => MtefReader::parse_bytes(input, &config),
    }
    .map(|parsed| parsed.expr)
}

type Stage = Box<dyn Fn(Source, &[u8]) + Sync>;

/// Parse with the builder, then write with `write`.
fn convert(write: fn(&ConvertResult)) -> Stage {
    Box::new(move |source, input| write(&parse(source, input).unwrap()))
}

/// Read the heap tree, then write it as `format`.
fn heap(format: Format) -> Stage {
    Box::new(move |source, input| {
        let expr = read_heap(source, input).unwrap();
        let _ = mathema::write_expr(&expr, format, &Config::default());
    })
}

/// The renderers, in the builds that have them.
fn render_stages() -> Vec<(&'static str, Stage)> {
    #[cfg_attr(not(feature = "raster"), allow(unused_mut))]
    let mut stages: Vec<(&'static str, Stage)> = Vec::new();
    #[cfg(feature = "render")]
    stages.extend([
        ("heap tree → SVG", heap(Format::Svg)),
        ("SVG", convert(|parsed| drop(parsed.to_svg()))),
        ("SVG text", convert(|parsed| drop(parsed.to_svg_text()))),
    ]);
    #[cfg(feature = "raster")]
    stages.push(("PNG", convert(|parsed| drop(parsed.to_png()))));
    stages
}

/// What a caller may do with a parsed formula; each runs on its own thread.
fn stages() -> Vec<(&'static str, Stage)> {
    let mut stages: Vec<(&'static str, Stage)> = vec![
        (
            "parse",
            Box::new(|source, input| {
                let parsed = parse(source, input);
                assert!(parsed.is_ok(), "the deepest accepted nesting is refused");
            }),
        ),
        ("LaTeX", convert(|parsed| drop(parsed.to_latex()))),
        ("MathML", convert(|parsed| drop(parsed.to_mathml()))),
        ("OMML", convert(|parsed| drop(parsed.to_omml()))),
        (
            "UnicodeMath",
            convert(|parsed| drop(parsed.to_unicode_math())),
        ),
        ("MTEF", convert(|parsed| drop(parsed.to_mtef()))),
        (
            "heap tree normalized",
            Box::new(|source, input| {
                let mut expr = read_heap(source, input).unwrap();
                mathema::ast::normalize::normalize_expr(&mut expr).unwrap();
            }),
        ),
        ("heap tree → LaTeX", heap(Format::LaTeX)),
        ("heap tree → MathML", heap(Format::MathML)),
        ("heap tree → OMML", heap(Format::Omml)),
        ("heap tree → UnicodeMath", heap(Format::UnicodeMath)),
        ("heap tree → MTEF", heap(Format::Mtef)),
    ];
    stages.extend(render_stages());
    stages
}

/// Run `work` on a thread with [`BUDGET`] bytes of stack, named for the
/// overflow message.
fn on_budget(name: String, work: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name(name)
            .stack_size(BUDGET)
            .spawn_scoped(scope, work)
            .unwrap()
            .join()
            .unwrap();
    });
}

#[test]
fn accepted_nesting_fits_the_budget() {
    let budget = BUDGET >> 10;
    for (shape, source, input) in accepted() {
        for (stage, run) in stages() {
            on_budget(format!("{shape} → {stage} on {budget} KiB"), || {
                run(source, &input)
            });
        }
    }
}

#[test]
fn refused_nesting_fits_the_budget() {
    let budget = BUDGET >> 10;
    for (shape, source, input) in refused() {
        on_budget(
            format!("{shape} 20000 deep → parse on {budget} KiB"),
            || {
                let error = parse(source, &input).unwrap_err();
                let heap = read_heap(source, &input).unwrap_err();
                // A reader stops at the limit with its own error; the depth
                // check of the tree stops what nests without recursion.
                for error in [error, heap] {
                    if matches!(source, Source::Latex | Source::UnicodeMath | Source::Mtef) {
                        assert!(
                            matches!(
                                error,
                                Error::LimitExceeded {
                                    kind: LimitKind::Depth,
                                    ..
                                }
                            ),
                            "{shape}: {error:?}"
                        );
                    }
                }
            },
        );
    }
}
